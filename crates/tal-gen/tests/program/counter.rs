//! `tal-data` works out the 50-move counter of a position from the order of the
//! records in a batch, because a record does not hold it. The games told in
//! `retell.rs` know the real counter. So here the two are compared.

use tal_core::eval::PstEval;
use tal_data::counter::HalfMoveCounter;
use tal_data::record::Record;
use tal_data::rng::Rng;

use crate::retell::{retell, Retold};
use crate::selfplay::{counting_network, Reference};

/// One saved position: its record, the number of the game, how many half-moves
/// were played before it, and the real 50-move counter.
struct Saved {
    record: Record,
    game: usize,
    half_moves: u32,
    real: u32,
}

fn saved_positions(games: &[Retold]) -> Vec<Saved> {
    let mut all = Vec::new();
    for (game, told) in games.iter().enumerate() {
        for (record, fen) in told.records.iter().zip(&told.fens) {
            // The last three parts of a FEN: whose move it is comes second, the
            // 50-move counter fifth, and the number of the move sixth.
            let parts: Vec<&str> = fen.split(' ').collect();
            let half_moves = 2 * (parts[5].parse::<u32>().unwrap() - 1) + u32::from(parts[1] == "b");
            all.push(Saved { record: *record, game, half_moves, real: parts[4].parse().unwrap() });
        }
    }
    all
}

/// Compares the two counters on a whole batch. Answers with how many positions
/// are really at 40 or later, and how many of those were found.
fn compare(batch: &[Saved]) -> (usize, usize) {
    let mut counter = HalfMoveCounter::default();
    // The game, the half-move at which the count began, and the real counter of
    // the first position that was saved after that.
    let mut count: Option<(usize, u32, u32)> = None;
    let (mut late, mut found) = (0, 0);
    for saved in batch {
        let began = saved.half_moves - saved.real;
        let missing = match count {
            Some((game, same, missing)) if (game, same) == (saved.game, began) => missing,
            _ => saved.real,
        };
        count = Some((saved.game, began, missing));

        // Too low by what is missing at the beginning, and by nothing else.
        let worked_out = counter.next(&saved.record);
        assert_eq!(worked_out + missing, saved.real, "game {}: {}", saved.game, saved.record.to_fen());
        late += usize::from(saved.real >= 40);
        found += usize::from(worked_out >= 40);
    }
    (late, found)
}

#[test]
fn the_50_move_counter_is_worked_out_as_it_was_in_the_games() {
    let network = counting_network();
    let batches = [
        ("hand-typed", retell(PstEval::new, 71, 80, 300)),
        ("network", retell(|| Reference::Net(network.clone()), 72, 40, 300)),
    ];
    for (who, games) in batches {
        let mut batch = saved_positions(&games);
        let (late, found) = compare(&batch);
        // The test only means something with enough positions late in the count.
        assert!(late > 100, "{who}: choose another seed, only {late} of {} are late", batch.len());
        assert!(found * 10 > late * 9, "{who}: only {found} of {late} late positions were found");

        // Stockfish and the block-list take more positions out of a batch. Here
        // chance takes one of three.
        let mut rng = Rng::new(5);
        batch.retain(|_| rng.below(3) > 0);
        let (late, found) = compare(&batch);
        assert!(found * 10 > late * 9, "{who}, thinned out: only {found} of {late} late positions were found");
    }
}
