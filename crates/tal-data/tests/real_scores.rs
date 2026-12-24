//! Does the point-of-view check reach the right answer on REAL scores?
//!
//! The Lichess file is too big to be part of the project. But the saved match
//! games are, and after every move they note the score of the engine that made
//! it: `{+2.92/8 1.024s}` means "2.92 pawns better, searched 8 deep". There
//! we know whose point of view it is: that of the side that moved. So the
//! check must find "mover". And if we turn Black's scores around, so that
//! they are all from White's point of view, it must find "white".
//!
//! The scores come from Tal and from Stockfish at two reduced strengths.
//! Those are far less reliable than the deep analyses in the Lichess file, so
//! this is the harder case.
//!
//! To see the percentages:
//! `cargo test -p tal-data --test real_scores -- --nocapture`

use std::fs::{self, File};
use std::io::BufReader;
use std::path::Path;

use tal_core::position::Position;
use tal_core::types::Color;
use tal_data::pgn::PgnReader;
use tal_data::point_of_view::{PointOfViewCheck, ScoresFrom};

/// One position with the score of the side to move in centipawns, and
/// whether it passes rules 3 to 5 of the design (score, check, quiet move).
struct Scored {
    pos: Position,
    mover: i64,
    passes: bool,
}

fn saved_scores() -> Vec<Scored> {
    let results = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../results");
    let mut scored = Vec::new();
    for entry in fs::read_dir(results).unwrap() {
        let Ok(file) = File::open(entry.unwrap().path().join("games.pgn")) else { continue };
        let mut reader = PgnReader::new(BufReader::new(file));
        while let Some(game) = reader.next_game().unwrap() {
            let played = game.replay().unwrap();
            for comment in game.comments.iter().filter(|comment| comment.after_moves > 0) {
                // Opening moves say "book" here, and mates "+M5". Neither is
                // a number, so they are left out.
                let Some((score, _)) = comment.text.split_once('/') else { continue };
                let Ok(pawns) = score.parse::<f64>() else { continue };
                let mover = (pawns * 100.0).round() as i64;
                // The score belongs to the position before the move.
                let (pos, mv) = (played.positions[comment.after_moves - 1], played.moves[comment.after_moves - 1]);
                let passes = mover.abs() <= 2_000 && !pos.in_check() && !mv.is_capture() && !mv.is_promotion();
                scored.push(Scored { pos, mover, passes });
            }
        }
    }
    scored
}

#[test]
fn the_check_finds_the_truth_about_real_scores() {
    let scores = saved_scores();
    assert!(scores.len() > 20_000, "too few scores to mean anything: {}", scores.len());
    let check = |only_passing: bool, from: ScoresFrom| {
        let mut check = PointOfViewCheck::default();
        for scored in scores.iter().filter(|scored| scored.passes || !only_passing) {
            let white = if scored.pos.side_to_move() == Color::White { scored.mover } else { -scored.mover };
            check.add(&scored.pos, if from == ScoresFrom::White { white } else { scored.mover });
        }
        check
    };
    println!("All positions:\n{}", check(false, ScoresFrom::Mover).report());
    println!("Only those that pass rules 3 to 5:\n{}", check(true, ScoresFrom::Mover).report());
    for truth in [ScoresFrom::White, ScoresFrom::Mover] {
        assert_eq!(check(true, truth).finding(), Ok(truth));
    }
}
