//! Positions that the network cannot tell apart.
//!
//! The network looks at every position from the side of the player to move
//! (design, 3.2). Now swap the colours of all pieces, turn the board upside
//! down and let the other side move. For the player to move, nothing has
//! changed: the same pieces stand in the same places, as seen from their side
//! of the board. This is the **mirror image** of the position. On a screen
//! the two look different. To the network they are one and the same.
//!
//! So a validation position is not new if its mirror image was trained on,
//! and a list of test positions is not complete without their mirror images.

use tal_data::blocklist::record_key;
use tal_data::record::Record;

/// The mirror image of an example. The score and the result are told from the
/// point of view of the player to move, so they stay as they are.
pub fn mirror(record: &Record) -> Record {
    /// The highest of the four bits that describe a piece is its colour.
    const COLOURS: u128 = u128::from_le_bytes([0x88; 16]);

    // The pieces are listed square by square, beginning with the first rank.
    // In the mirror image the eighth rank comes first. Within a rank the
    // order stays, because left and right are not swapped.
    let mut rest = u128::from_le_bytes(record.pieces);
    let mut pieces = 0;
    for rank in record.occupied.to_le_bytes() {
        let bits = 4 * rank.count_ones();
        let of_this_rank = (1 << bits) - 1;
        pieces = pieces << bits | (rest ^ COLOURS) & of_this_rank;
        rest >>= bits;
    }
    Record {
        // Each rank is one of the eight bytes of this number.
        occupied: record.occupied.swap_bytes(),
        pieces: pieces.to_le_bytes(),
        black_to_move: !record.black_to_move,
        ..*record
    }
}

/// A number that stands for what the network sees of a position. A position
/// and its mirror image have the same one, any other position has another. It
/// is the block-list key of whichever of the two has White to move.
pub fn seen_by_the_network(record: &Record) -> u64 {
    if record.black_to_move { record_key(&mirror(record)) } else { record_key(record) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artificial::make_examples;
    use crate::network::{Inputs, THEM, US};
    use tal_core::position::Position;
    use tal_data::record::RESULT_UNKNOWN;

    fn record(fen: &str) -> Record {
        Record::from_position(&Position::from_fen(fen).unwrap(), 0, RESULT_UNKNOWN, 0, 1).unwrap()
    }

    #[test]
    fn mirror_images_worked_out_by_hand() {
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
            // The two kings, and a rook and a pawn that are not in the middle.
            ("4k3/7p/8/8/8/8/8/R3K3 b - - 0 9", "r3k3/8/8/8/8/8/7P/4K3 w - - 0 9"),
        ] {
            assert_eq!(mirror(&record(fen)).to_fen(), other);
            assert_eq!(mirror(&record(other)).to_fen(), fen);
            assert_eq!(seen_by_the_network(&record(fen)), seen_by_the_network(&record(other)));
        }
        // The other side to move, a board that is turned without swapping the
        // colours, and colours swapped without turning the board: three
        // different things, and none of them is the first position.
        let keys = [
            "4k3/7p/8/8/8/8/8/R3K3 b - - 0 1",
            "4k3/7p/8/8/8/8/8/R3K3 w - - 0 1",
            "R3K3/8/8/8/8/8/7p/4k3 b - - 0 1",
            "4K3/7P/8/8/8/8/8/r3k3 b - - 0 1",
        ]
        .map(|fen| seen_by_the_network(&record(fen)));
        for (i, key) in keys.iter().enumerate() {
            assert!(!keys[..i].contains(key), "number {i} is taken for another position");
        }
    }

    #[test]
    fn the_network_gets_the_same_inputs() {
        let sorted = |record: &Record| {
            let inputs = Inputs::from_record(record);
            [US, THEM].map(|half| {
                let mut on = inputs.seen_by(half).to_vec();
                on.sort_unstable();
                on
            })
        };
        let mut black = 0;
        make_examples(2000, 5, |original| {
            let image = mirror(original);
            assert_eq!(sorted(&image), sorted(original), "{}", original.to_fen());
            assert_eq!((image.score, image.result, image.source), (original.score, original.result, original.source));
            assert_eq!(mirror(&image), *original, "twice is where it began");
            // It can be written down and read back like any other.
            assert_eq!(Record::from_bytes(&image.to_bytes()), Ok(image));
            black += u32::from(original.black_to_move);
            Ok(())
        })
        .unwrap();
        assert!((500..1500).contains(&black), "{black} of 2000 with Black to move");
    }
}
