//! The 50-move counter of the positions in a batch, worked out from their
//! order.
//!
//! A game is drawn when both sides have made 50 moves without a capture and
//! without a pawn move. The 50-move counter counts towards that: it is the
//! number of half-moves since the last capture or pawn move (a half-move is one
//! turn of one player). At 100 the game is over.
//!
//! # Why anybody needs it
//!
//! As the counter rises, Stockfish moves its score towards 0, because the draw
//! comes nearer. In the batches made before the evening of 24 December 2026 it
//! was told the real counter. Tal's network cannot see the counter. To it, a
//! position late in the count simply has a wrong score. So `pool.rs` leaves
//! these positions out. In newer batches Stockfish was always told 0.
//!
//! # How it is worked out
//!
//! A record does not hold the counter. But the records of a batch stand in the
//! order in which they were played, and each has its move number and the side
//! to move. So it is known how many half-moves lie between two of them. Pawns
//! never go back, and pieces that were taken never return. So if the pawns
//! stand where they stood, and there are as many pieces as before, then nothing
//! was captured and no pawn moved in between. The counter has grown by exactly
//! the number of half-moves.
//!
//! If something has changed, the counter began again at 0 somewhere between the
//! two positions. Where, the batch does not say, because tal-gen saves only
//! some of the positions. Then the count begins again at 0 right here, and so
//! it does at the first saved position of a game.
//!
//! # In which direction this is wrong
//!
//! The number is never too high. It is too low by the half-moves between the
//! last capture or pawn move and the first position that was saved after it. So
//! no position is left out by mistake, and a few that are late in the count
//! stay in. Tests in `tal-gen` replay games and compare it with the real counter
//! (`tests/program/counter.rs`).
//!
//! In theory, two games in a row could be taken for one. The second would have
//! to begin with a later move than the first one ended with, and with the same
//! pawns and as many pieces.

use tal_core::types::PieceType;

use crate::record::Record;

/// Follows the records of one batch, from the first to the last.
#[derive(Default)]
pub struct HalfMoveCounter {
    last: Option<Seen>,
}

/// What must be remembered about the record before.
struct Seen {
    /// Where the pawns of White and of Black stand.
    pawns: [u64; 2],
    pieces: u32,
    /// How far the game had come, in half-moves.
    half_moves: u32,
    counter: u32,
}

impl HalfMoveCounter {
    /// Takes the next record of the batch. Answers with its 50-move counter, or
    /// with a lower number if the batch does not say when it began.
    pub fn next(&mut self, record: &Record) -> u32 {
        let mut pawns = [0; 2];
        record.for_each_piece(|color, kind, square| {
            if kind == PieceType::Pawn {
                pawns[color.idx()] |= 1u64 << square;
            }
        });
        let pieces = record.occupied.count_ones();
        let half_moves = 2 * u32::from(record.fullmove) + u32::from(record.black_to_move);
        let counter = match &self.last {
            // Nothing has changed, and this is later: the same game goes on.
            Some(last) if (last.pawns, last.pieces) == (pawns, pieces) && last.half_moves < half_moves => {
                last.counter + (half_moves - last.half_moves)
            }
            _ => 0,
        };
        self.last = Some(Seen { pawns, pieces, half_moves, counter });
        counter
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::game::Game;
    use tal_core::position::Position;

    /// Plays these moves from the position. The ones with a '-' in front lead
    /// to a position that is not saved. Answers with the real counter and the
    /// one worked out here, for every saved position.
    fn play(counter: &mut HalfMoveCounter, fen: &str, moves: &str) -> Vec<(u32, u32)> {
        let mut game = Game::new(Position::from_fen(fen).unwrap());
        let mut look = |game: &Game| {
            let record = Record::from_position(game.position(), 0, 1, 8, 3).unwrap();
            (u32::from(game.position().halfmove_clock()), counter.next(&record))
        };
        let mut found = vec![look(&game)];
        for mv in moves.split_whitespace() {
            game.play_uci(mv.trim_start_matches('-')).unwrap();
            if !mv.starts_with('-') {
                found.push(look(&game));
            }
        }
        found
    }

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn if_every_position_is_saved_the_counter_is_exact() {
        // Pawn moves, captures, castling (which does not begin a new count), a
        // capture en passant and a promotion.
        for (fen, moves) in [
            (START, "e2e4 e7e5 g1f3 b8c6 f1c4 f8c5 e1g1 g8f6 d2d4 e5d4 f3d4 e8g8 d4c6 b7c6 b1c3 a7a5"),
            ("4k3/3p4/8/4P3/8/8/6p1/R3K3 b Q - 0 40", "e8e7 a1b1 e7e6 b1b2 d7d5 e5d6 e6d6 b2a2 g2g1q e1d2 g1a7 a2a7"),
        ] {
            let found = play(&mut HalfMoveCounter::default(), fen, moves);
            assert!(found.iter().all(|(real, worked_out)| real == worked_out), "{moves}: {found:?}");
            assert!(found.iter().any(|(real, _)| *real >= 3));
        }
    }

    #[test]
    fn positions_that_were_not_saved_make_it_lower_but_never_higher() {
        // After 1.e4 the first two positions are missing, so 0 is really 2. The
        // difference stays until the next pawn move. Gaps between positions
        // with the same pawns do no harm.
        let moves = "-e2e4 -g8f6 b1c3 b8c6 -g1f3 -a8b8 -h1g1 b8a8 d2d4 a8b8";
        let found = play(&mut HalfMoveCounter::default(), START, moves);
        assert_eq!(found, [(0, 0), (2, 0), (3, 1), (7, 5), (0, 0), (1, 1)]);
    }

    #[test]
    fn a_game_does_not_carry_on_with_the_count_of_the_one_before() {
        let mut counter = HalfMoveCounter::default();
        let shuffling = "a1b1 g8h8 b1a1 h8g8";
        let first = play(&mut counter, "6k1/8/8/8/8/8/P7/R5K1 w - - 30 60", shuffling);
        // The count of this game had begun before its first saved position.
        assert_eq!(first, [(30, 0), (31, 1), (32, 2), (33, 3), (34, 4)]);
        // The next game: the same pawns and pieces, but earlier.
        let second = play(&mut counter, "6k1/8/8/8/8/8/P7/R5K1 w - - 0 50", shuffling);
        assert_eq!(second, [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);
        // And one that begins later, but has another pawn.
        let third = play(&mut counter, "6k1/8/8/8/8/8/1P6/R5K1 w - - 0 90", shuffling);
        assert_eq!(third, [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);
    }
}
