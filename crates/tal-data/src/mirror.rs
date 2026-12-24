//! The mirror image of a position.
//!
//! Take a position, swap the colours of all pieces, flip the board top to
//! bottom and let the other side move. For the player whose turn it is,
//! nothing has changed. The same pieces, their own and the enemy's, stand in
//! the same places as seen from their side of the board.
//!
//! The network looks at every position from the side of the player to move
//! (section 3.2 of `docs/phase2-design.md`). So it gets exactly the same
//! inputs for a position and for its mirror image. To the network they are
//! one and the same. That matters in two places:
//!
//! * The mirror image of a test position gives the test away just as the
//!   position itself does. So both go on the block-list (`openings.rs`).
//! * Two examples that are mirror images of each other show the network the
//!   same thing twice (`overlap.rs` looks for that).

use tal_core::bitboard::pop_lsb;

use crate::blocklist::record_key;
use crate::record::Record;

/// The mirror image of an example. The score and the result are told from the
/// point of view of the player to move, so they stay as they are.
pub fn mirror(record: &Record) -> Record {
    // What stands on each square of the mirror image, written as in a record:
    // the kind of piece, plus 8 if it is Black.
    let mut board = [0u8; 64];
    record.for_each_piece(|color, pt, sq| {
        // Squares are counted from a1 along the ranks. `sq ^ 56` keeps the
        // file and turns rank 1 into rank 8, rank 2 into rank 7 and so on.
        board[usize::from(sq ^ 56)] = pt.idx() as u8 | (color.flip().idx() as u8) << 3;
    });

    // Each rank is one byte of this number, so turning the order of its bytes
    // around flips the board in the same way.
    let occupied = record.occupied.swap_bytes();
    // The pieces are listed in the order of their squares, which is a new one.
    let mut pieces = [0u8; 16];
    let mut rest = occupied;
    let mut k = 0;
    while rest != 0 {
        let sq = pop_lsb(&mut rest);
        pieces[k / 2] |= board[usize::from(sq)] << (4 * (k % 2));
        k += 1;
    }
    Record { occupied, pieces, black_to_move: !record.black_to_move, ..*record }
}

/// A key for what the network sees: two examples share it exactly if the
/// network cannot tell their positions apart. It is the block-list key of
/// whichever of the two mirror images has White to move.
pub fn seen_by_the_network(record: &Record) -> u64 {
    if record.black_to_move {
        record_key(&mirror(record))
    } else {
        record_key(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::{RESULT_LOSS, RESULT_UNKNOWN, SOURCE_TAL_SELFPLAY};
    use crate::rng::Rng;
    use tal_core::movegen::legal_moves;
    use tal_core::nnue::feature_index;
    use tal_core::position::Position;

    fn record(pos: &Position) -> Record {
        Record::from_position(pos, 0, RESULT_UNKNOWN, 0, 0).unwrap()
    }

    /// The mirror image made from text alone: the ranks of a FEN in reverse
    /// order, capital letters for small ones, "b" for "w".
    fn mirrored_text(fen: &str) -> String {
        let (board, rest) = fen.split_once(' ').unwrap();
        let swapped = |c: char| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() };
        let ranks: Vec<String> = board.split('/').rev().map(|rank| rank.chars().map(swapped).collect()).collect();
        let (side, rest) = rest.split_once(' ').unwrap();
        format!("{} {} {rest}", ranks.join("/"), if side == "w" { "b" } else { "w" })
    }

    /// The network's inputs that are switched on: seen from the player to
    /// move, and seen from the other one.
    fn inputs(record: &Record) -> [Vec<usize>; 2] {
        [record.side_to_move(), record.side_to_move().flip()].map(|perspective| {
            let mut on = Vec::new();
            record.for_each_piece(|color, pt, sq| on.push(feature_index(perspective, color, pt, sq)));
            on.sort_unstable();
            on
        })
    }

    /// Positions from games of random moves.
    fn positions(count: usize) -> Vec<Position> {
        let mut rng = Rng::new(11);
        let mut pos = Position::startpos();
        (0..count)
            .map(|_| {
                let moves = legal_moves(&pos);
                pos = match moves.as_slice() {
                    [] => Position::startpos(),
                    moves => pos.play(moves[rng.below(moves.len() as u64) as usize]).unwrap(),
                };
                pos
            })
            .collect()
    }

    #[test]
    fn a_position_and_its_mirror_image_worked_out_by_hand() {
        for (fen, other) in [
            // All 32 pieces. The start looks the same from both sides.
            (
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1",
                "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b - - 0 1",
            ),
            // White has moved a pawn to e4, or Black one to e5.
            (
                "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b - - 0 1",
                "rnbqkbnr/pppp1ppp/8/4p3/8/8/PPPPPPPP/RNBQKBNR w - - 0 1",
            ),
            (
                "rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w - - 0 2",
                "rnbqkbnr/ppppp1pp/5p2/8/4P3/8/PPPP1PPP/RNBQKBNR b - - 0 2",
            ),
            (
                "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w - - 0 3",
                "rnbqkb1r/pppp1ppp/5n2/4p3/4P3/2N5/PPPP1PPP/R1BQKBNR b - - 0 3",
            ),
            ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", "8/4p1p1/8/1r3P1K/kp5R/3P4/2P5/8 b - - 0 1"),
            ("6k1/5ppp/3r4/8/2B5/8/PP6/1K5R b - - 0 30", "1k5r/pp6/8/2b5/8/3R4/5PPP/6K1 w - - 0 30"),
            // The two kings, and a rook and a pawn that are not in the middle.
            ("4k3/7p/8/8/8/8/8/R3K3 b - - 0 9", "r3k3/8/8/8/8/8/7P/4K3 w - - 0 9"),
        ] {
            let (one, two) = (Position::from_fen(fen).unwrap(), Position::from_fen(other).unwrap());
            assert_eq!(mirror(&record(&one)).to_fen(), other);
            assert_eq!(mirror(&record(&two)).to_fen(), fen);
        }
    }

    #[test]
    fn the_network_cannot_tell_the_two_apart() {
        let mut both_sides = [0, 0];
        for pos in positions(3_000) {
            let original = record(&pos);
            let image = mirror(&original);
            assert_eq!(image.to_fen(), mirrored_text(&original.to_fen()));
            assert_eq!(inputs(&image), inputs(&original), "{}", original.to_fen());
            assert_eq!(mirror(&image), original);
            // A proper record, which can be written to a file and read back.
            assert_eq!(Record::from_bytes(&image.to_bytes()), Ok(image));
            both_sides[pos.side_to_move().idx()] += 1;
        }
        assert!(both_sides.iter().all(|&count| count > 1_000), "{both_sides:?}");
    }

    #[test]
    fn everything_but_the_board_stays_the_same() {
        let pos = Position::from_fen("4k3/8/8/8/8/8/8/R3K3 b - - 0 41").unwrap();
        let original = Record::from_position(&pos, -480, RESULT_LOSS, 17, SOURCE_TAL_SELFPLAY).unwrap();
        let image = mirror(&original);
        assert_eq!(image.to_fen(), "r3k3/8/8/8/8/8/8/4K3 w - - 0 41");
        assert_eq!((image.score, image.result), (-480, RESULT_LOSS));
        assert_eq!((image.fullmove, image.depth, image.source), (41, 17, SOURCE_TAL_SELFPLAY));
    }

    #[test]
    fn the_key_of_what_the_network_sees() {
        let key = |fen: &str| seen_by_the_network(&record(&Position::from_fen(fen).unwrap()));
        let rook_ahead = key("4k3/8/8/8/8/8/8/R3K3 w - - 0 1");
        // The mirror image, and other numbers in the record: the same.
        assert_eq!(rook_ahead, key("r3k3/8/8/8/8/8/8/4K3 b - - 0 9"));
        // The other side to move, on either board: something else. The player
        // to move is a rook behind now.
        let rook_behind = key("4k3/8/8/8/8/8/8/R3K3 b - - 0 1");
        assert_ne!(rook_ahead, rook_behind);
        assert_eq!(rook_behind, key("r3k3/8/8/8/8/8/8/4K3 w - - 0 1"));
        // Swapping the colours without flipping the board is not enough, and
        // neither is flipping the board without swapping the colours.
        assert_ne!(rook_ahead, key("4K3/8/8/8/8/8/8/r3k3 b - - 0 1"));
        assert_ne!(rook_ahead, key("R3K3/8/8/8/8/8/8/4k3 b - - 0 1"));
    }
}
