//! The mirror image of a position, and why the block-list needs it.
//!
//! Take a position, swap the colours of all pieces, flip the board top to
//! bottom, and let the other side move. The player whose turn it is now sees
//! exactly what the player whose turn it was saw before.
//!
//! The network looks at every position from the side of the player to move
//! (`docs/phase2-design.md`, section 3.2). So it cannot tell a position and
//! its mirror image apart, and training on the mirror image of a test
//! position is training on the test position itself.
//!
//! The first block-lists that were made hold only the test positions, later
//! ones hold their mirror images as well. This program looks for both by
//! itself, so either kind of list protects.
//!
//! # WHEN MERGING
//!
//! `tal-data` has a function that does the same, written at the same time in
//! another copy of the project: `tal_data::mirror::mirror`. When the two come
//! together, delete this file and use that one in `game.rs`.

use tal_data::record::Record;

/// The mirror image of a record. Its score and result are from the point of
/// view of the player to move, so they stay the same.
pub fn mirror_image(record: &Record) -> Record {
    // Squares are numbered from a1 along the ranks, so `square ^ 56` is the
    // square on the same file as far from the other edge of the board.
    let mut pieces = Vec::with_capacity(32);
    record.for_each_piece(|color, piece, square| pieces.push((square ^ 56, color.flip(), piece)));
    // A record lists the pieces in the order of their squares.
    pieces.sort_unstable_by_key(|&(square, _, _)| square);

    let mut image = Record { occupied: 0, pieces: [0; 16], black_to_move: !record.black_to_move, ..*record };
    for (k, (square, color, piece)) in pieces.into_iter().enumerate() {
        // Two pieces to a byte: the kind of piece, plus 8 if it is Black.
        let half_byte = piece.idx() as u8 + 8 * color.idx() as u8;
        image.occupied |= 1 << square;
        image.pieces[k / 2] |= half_byte << (4 * (k % 2));
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use tal_core::game::{Game, GameStatus};
    use tal_core::movegen::legal_moves;
    use tal_core::nnue::feature_index;
    use tal_core::position::Position;
    use tal_data::rng::Rng;

    #[test]
    fn mirror_images_worked_out_by_hand() {
        for (fen, image) in [
            (
                "rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w - - 0 2",
                "rnbqkbnr/ppppp1pp/5p2/8/4P3/8/PPPP1PPP/RNBQKBNR b - - 0 2",
            ),
            ("6k1/5ppp/3r4/8/2B5/8/PP6/1K5R b - - 0 30", "1k5r/pp6/8/2b5/8/3R4/5PPP/6K1 w - - 0 30"),
        ] {
            let pos = Position::from_fen(fen).unwrap();
            let record = Record::from_position(&pos, -480, 0, 17, 2).unwrap();
            let found = mirror_image(&record);
            assert_eq!(found.to_fen(), image);
            // Nothing but the board has changed, and the image of the image
            // is the position itself.
            assert_eq!((found.score, found.result, found.fullmove), (-480, 0, record.fullmove));
            assert_eq!((found.depth, found.source), (17, 2));
            assert_eq!(mirror_image(&found), record);
        }
    }

    /// The network's inputs for a position: how it looks to the player to
    /// move, and how it looks to the other player.
    fn inputs(record: &Record) -> [BTreeSet<usize>; 2] {
        [record.side_to_move(), record.side_to_move().flip()].map(|viewer| {
            let mut inputs = BTreeSet::new();
            record.for_each_piece(|color, piece, square| {
                inputs.insert(feature_index(viewer, color, piece, square));
            });
            inputs
        })
    }

    #[test]
    fn the_network_cannot_tell_a_position_from_its_mirror_image() {
        let mut rng = Rng::new(21);
        let mut positions = 0;
        for _ in 0..30 {
            let mut game = Game::startpos();
            while game.status() == GameStatus::Ongoing {
                let record = Record::from_position(game.position(), 0, 1, 0, 0).unwrap();
                let image = mirror_image(&record);
                assert_eq!(inputs(&image), inputs(&record), "{}", record.to_fen());
                // A well-formed record, which reads back as what it is.
                assert_eq!(Record::from_bytes(&image.to_bytes()), Ok(image));
                positions += 1;
                let moves = legal_moves(game.position());
                game.play(moves.get(rng.below(moves.len() as u64) as usize));
            }
        }
        assert!(positions > 3_000, "only {positions} positions");
    }
}
