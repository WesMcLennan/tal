//! Writing a move the way chess players do.
//!
//! Inside the engine a move is written with the square it leaves and the square
//! it reaches: `g1f3`. People write `Nf3`: a knight goes to f3. That is Standard
//! Algebraic Notation, "SAN" for short, and it is what the page's list of moves
//! shows.
//!
//! SAN only says where a piece came from when it has to. If both knights could go
//! to d2, `Nd2` is not enough. Then the file (column) of the right one is added,
//! `Nbd2`; or its rank (row) if both stand on the same file, `N1d2`; or both, if
//! neither is enough alone. Only legal moves count: a knight that may not move,
//! because its king would be in check, causes no confusion.

use tal_core::movegen::{has_legal_move, legal_moves};
use tal_core::position::Position;
use tal_core::types::*;

/// The SAN text of `mv`, which must be a legal move in `pos`.
pub fn write_san(pos: &Position, mv: Move) -> String {
    let piece = pos.piece_type_on(mv.from()).unwrap_or(PieceType::Pawn);
    let mut text = String::new();

    if mv.flag() == FLAG_KING_CASTLE {
        text.push_str("O-O");
    } else if mv.flag() == FLAG_QUEEN_CASTLE {
        text.push_str("O-O-O");
    } else {
        if piece != PieceType::Pawn {
            text.push(piece.to_char().to_ascii_uppercase());
            text.push_str(&where_from(pos, mv, piece));
        } else if mv.is_capture() {
            // A pawn has no letter. When it captures, its file takes that place.
            text.push(file_letter(mv.from()));
        }
        if mv.is_capture() {
            text.push('x');
        }
        text.push_str(&square_name(mv.to()));
        if let Some(new_piece) = mv.promotion_piece() {
            text.push('=');
            text.push(new_piece.to_char().to_ascii_uppercase());
        }
    }

    if let Some(after) = pos.play(mv) {
        if after.in_check() {
            text.push(if has_legal_move(&after) { '+' } else { '#' });
        }
    }
    text
}

/// As much about the square the piece comes from as is needed to tell it from
/// others of its kind that could go to the same place. Usually nothing.
fn where_from(pos: &Position, mv: Move, piece: PieceType) -> String {
    let from = mv.from();
    let mut rivals = 0;
    let mut same_file = false;
    let mut same_rank = false;
    for other in legal_moves(pos).iter() {
        if other.to() == mv.to() && other.from() != from && pos.piece_type_on(other.from()) == Some(piece) {
            rivals += 1;
            same_file |= file_of(other.from()) == file_of(from);
            same_rank |= rank_of(other.from()) == rank_of(from);
        }
    }
    if rivals == 0 {
        String::new()
    } else if !same_file {
        file_letter(from).to_string()
    } else if !same_rank {
        (rank_of(from) + 1).to_string()
    } else {
        square_name(from)
    }
}

fn file_letter(square: Square) -> char {
    (b'a' + file_of(square)) as char
}

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::movegen::parse_uci_move;

    /// Writes one move and compares it with what the rules of SAN say.
    fn check(fen: &str, uci: &str, expected: &str) {
        let pos = Position::from_fen(fen).unwrap();
        let mv = parse_uci_move(&pos, uci).unwrap_or_else(|| panic!("{uci} is not legal in {fen}"));
        assert_eq!(write_san(&pos, mv), expected, "{uci} in {fen}");
    }

    #[test]
    fn ordinary_moves() {
        let start = tal_core::position::START_FEN;
        check(start, "e2e4", "e4");
        check(start, "g1f3", "Nf3");
        // Captures: by a piece, by a pawn, and en passant.
        check("4k3/8/2n5/8/3N4/8/8/4K3 w - - 0 1", "d4c6", "Nxc6");
        check("4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1", "e4d5", "exd5");
        check("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", "e5d6", "exd6");
    }

    #[test]
    fn castling_promotion_check_and_checkmate() {
        check("4k3/8/8/8/8/8/8/R3K2R w KQ - 0 1", "e1g1", "O-O");
        check("4k3/8/8/8/8/8/8/R3K2R w KQ - 0 1", "e1c1", "O-O-O");
        // Castling can give check with the rook.
        check("5k2/8/8/8/8/8/8/4K2R w K - 0 1", "e1g1", "O-O+");
        check("8/P7/8/7k/8/8/8/4K3 w - - 0 1", "a7a8n", "a8=N");
        check("4k3/P7/8/8/8/8/8/4K3 w - - 0 1", "a7a8q", "a8=Q+");
        check("1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1", "a7b8r", "axb8=R+");
        check("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1", "a1a8", "Ra8#");
    }

    #[test]
    fn says_where_the_piece_came_from_only_when_it_must() {
        // Knights on b1 and f3 can both go to d2: the file tells them apart.
        check("4k3/8/8/8/8/5N2/8/1N2K3 w - - 0 1", "b1d2", "Nbd2");
        check("4k3/8/8/8/8/5N2/8/1N2K3 w - - 0 1", "f3d2", "Nfd2");
        // Rooks on a1 and a5 can both go to a3: same file, so the rank.
        check("4k3/8/8/R7/8/8/8/R3K3 w - - 0 1", "a1a3", "R1a3");
        check("4k3/8/8/R7/8/8/8/R3K3 w - - 0 1", "a5a3", "R5a3");
        // Queens on e4, h4 and h1 can all go to e1. The one on h4 shares its
        // rank with one and its file with the other, so it needs both.
        check("8/k7/8/8/4Q2Q/8/8/K6Q w - - 0 1", "h4e1", "Qh4e1");
        check("8/k7/8/8/4Q2Q/8/8/K6Q w - - 0 1", "e4e1", "Qee1");
        check("8/k7/8/8/4Q2Q/8/8/K6Q w - - 0 1", "h1e1", "Q1e1");
    }

    #[test]
    fn a_pinned_piece_causes_no_confusion() {
        // The knight on e2 may not move: the rook on e8 would check the king. So
        // only the knight on b1 can go to c3, and nothing has to be added.
        check("4r1k1/8/8/8/8/8/4N3/1N2K3 w - - 0 1", "b1c3", "Nc3");
    }

    #[test]
    fn no_two_moves_in_a_position_are_written_alike() {
        for fen in [
            tal_core::position::START_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            // Seven queens, so that many of them can reach the same squares.
            "7k/8/8/1Q1Q4/8/1Q1Q1Q2/8/1Q1Q3K w - - 0 1",
        ] {
            let pos = Position::from_fen(fen).unwrap();
            let mut texts: Vec<String> = legal_moves(&pos).iter().map(|mv| write_san(&pos, mv)).collect();
            let count = texts.len();
            texts.sort();
            texts.dedup();
            assert_eq!(texts.len(), count, "{fen}");
        }
    }
}
