//! Move generation: listing the moves available in a position.
//!
//! `generate_pseudo_legal` lists every move that follows how the pieces move.
//! Some of those may leave the mover's own king in check, which is illegal.
//! `Position::play` rejects those, so "generate, then play" gives exactly the
//! legal moves. Castling is the exception: its special conditions (not in
//! check, not passing through an attacked square) are checked right here.

use crate::bitboard::*;
use crate::position::*;
use crate::types::*;

/// Adds every pseudo-legal move in `pos` to `list`.
///
/// With `captures_only` set, only captures and queen promotions are listed.
/// The search uses that to keep looking until the position is "quiet".
pub fn generate_pseudo_legal(pos: &Position, list: &mut MoveList, captures_only: bool) {
    let us = pos.side_to_move();
    let them = us.flip();
    let occupied = pos.occupancy();
    let own = pos.color_bb(us);
    let enemies = pos.color_bb(them);

    // ---- Pawns ----
    let (forward, start_rank, last_rank_before_promotion): (i8, u8, u8) =
        if us == Color::White { (8, 1, 6) } else { (-8, 6, 1) };
    let ep = pos.ep_square();

    let mut pawns = pos.pieces(us, PieceType::Pawn);
    while pawns != 0 {
        let from = pop_lsb(&mut pawns);
        let rank = rank_of(from);
        let promoting = rank == last_rank_before_promotion;
        let to = (from as i8 + forward) as Square;

        // Straight ahead, only onto an empty square.
        if occupied & bit(to) == 0 {
            if promoting {
                list.push(Move::new(from, to, FLAG_PROMO_QUEEN));
                if !captures_only {
                    list.push(Move::new(from, to, FLAG_PROMO_ROOK));
                    list.push(Move::new(from, to, FLAG_PROMO_BISHOP));
                    list.push(Move::new(from, to, FLAG_PROMO_KNIGHT));
                }
            } else if !captures_only {
                list.push(Move::new(from, to, FLAG_QUIET));
                // Two squares from the starting rank, if both are empty.
                if rank == start_rank {
                    let to2 = (to as i8 + forward) as Square;
                    if occupied & bit(to2) == 0 {
                        list.push(Move::new(from, to2, FLAG_DOUBLE_PUSH));
                    }
                }
            }
        }

        // Diagonal captures.
        let attacks = PAWN_ATTACKS[us.idx()][from as usize];
        let mut targets = attacks & enemies;
        while targets != 0 {
            let to = pop_lsb(&mut targets);
            if promoting {
                list.push(Move::new(from, to, FLAG_PROMO_QUEEN | FLAG_CAPTURE));
                list.push(Move::new(from, to, FLAG_PROMO_ROOK | FLAG_CAPTURE));
                list.push(Move::new(from, to, FLAG_PROMO_BISHOP | FLAG_CAPTURE));
                list.push(Move::new(from, to, FLAG_PROMO_KNIGHT | FLAG_CAPTURE));
            } else {
                list.push(Move::new(from, to, FLAG_CAPTURE));
            }
        }

        // En passant: capturing a pawn that just moved two squares past us.
        if ep != NO_SQUARE && attacks & bit(ep) != 0 {
            list.push(Move::new(from, ep, FLAG_EN_PASSANT));
        }
    }

    // ---- Knights, bishops, rooks, queens, king ----
    // All work the same way: look up where the piece attacks, drop squares
    // holding our own pieces, and what is left are its moves.
    let allowed = if captures_only { enemies } else { !own };

    for pt in [PieceType::Knight, PieceType::Bishop, PieceType::Rook, PieceType::Queen, PieceType::King]
    {
        let mut pieces = pos.pieces(us, pt);
        while pieces != 0 {
            let from = pop_lsb(&mut pieces);
            let attacks = match pt {
                PieceType::Knight => KNIGHT_ATTACKS[from as usize],
                PieceType::Bishop => bishop_attacks(from, occupied),
                PieceType::Rook => rook_attacks(from, occupied),
                PieceType::Queen => queen_attacks(from, occupied),
                _ => KING_ATTACKS[from as usize],
            };
            let mut targets = attacks & allowed;
            while targets != 0 {
                let to = pop_lsb(&mut targets);
                let flag = if enemies & bit(to) != 0 { FLAG_CAPTURE } else { FLAG_QUIET };
                list.push(Move::new(from, to, flag));
            }
        }
    }

    // ---- Castling ----
    // Allowed when: the right has not been lost, the squares between king and
    // rook are empty, the king is not in check, and the king does not pass
    // through or land on an attacked square.
    if !captures_only {
        let rights = pos.castling_rights();
        let (king_side, queen_side, king_sq) = if us == Color::White {
            (CASTLE_WK, CASTLE_WQ, E1)
        } else {
            (CASTLE_BK, CASTLE_BQ, E8)
        };
        if rights & king_side != 0
            && occupied & (bit(king_sq + 1) | bit(king_sq + 2)) == 0
            && !pos.is_square_attacked(king_sq, them)
            && !pos.is_square_attacked(king_sq + 1, them)
            && !pos.is_square_attacked(king_sq + 2, them)
        {
            list.push(Move::new(king_sq, king_sq + 2, FLAG_KING_CASTLE));
        }
        if rights & queen_side != 0
            && occupied & (bit(king_sq - 1) | bit(king_sq - 2) | bit(king_sq - 3)) == 0
            && !pos.is_square_attacked(king_sq, them)
            && !pos.is_square_attacked(king_sq - 1, them)
            && !pos.is_square_attacked(king_sq - 2, them)
        {
            list.push(Move::new(king_sq, king_sq - 2, FLAG_QUEEN_CASTLE));
        }
    }
}

/// Every fully legal move in the position.
pub fn legal_moves(pos: &Position) -> MoveList {
    let mut pseudo = MoveList::new();
    generate_pseudo_legal(pos, &mut pseudo, false);
    let mut legal = MoveList::new();
    for mv in pseudo.iter() {
        if pos.play(mv).is_some() {
            legal.push(mv);
        }
    }
    legal
}

/// True if the side to move has at least one legal move.
pub fn has_legal_move(pos: &Position) -> bool {
    let mut pseudo = MoveList::new();
    generate_pseudo_legal(pos, &mut pseudo, false);
    for mv in pseudo.iter() {
        if pos.play(mv).is_some() {
            return true;
        }
    }
    false
}

/// Finds the legal move written as text like "e2e4" or "e7e8q".
/// Returns `None` if no legal move matches, so bad input can never put an
/// illegal move on the board.
pub fn parse_uci_move(pos: &Position, text: &str) -> Option<Move> {
    legal_moves(pos).iter().find(|mv| mv.to_uci() == text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_position_has_twenty_moves() {
        assert_eq!(legal_moves(&Position::startpos()).len(), 20);
    }

    #[test]
    fn cannot_castle_out_of_through_or_into_check() {
        // Black rook on e8 gives check: no castling at all.
        let pos = Position::from_fen("4r1k1/8/8/8/8/8/8/R3K2R w KQ - 0 1").unwrap();
        let moves = legal_moves(&pos);
        assert!(!moves.iter().any(|m| m.flag() == FLAG_KING_CASTLE || m.flag() == FLAG_QUEEN_CASTLE));

        // Black rook on f8 covers f1: king-side is out, queen-side is fine.
        let pos = Position::from_fen("5rk1/8/8/8/8/8/8/R3K2R w KQ - 0 1").unwrap();
        let moves = legal_moves(&pos);
        assert!(!moves.iter().any(|m| m.flag() == FLAG_KING_CASTLE));
        assert!(moves.iter().any(|m| m.flag() == FLAG_QUEEN_CASTLE));

        // Black rook on b8 only attacks b1, which the king never crosses.
        let pos = Position::from_fen("1r4k1/8/8/8/8/8/8/R3K2R w KQ - 0 1").unwrap();
        assert!(legal_moves(&pos).iter().any(|m| m.flag() == FLAG_QUEEN_CASTLE));
    }

    #[test]
    fn pinned_piece_cannot_move_away() {
        // The white knight on e2 is pinned to the king by the rook on e8.
        let pos = Position::from_fen("4r1k1/8/8/8/8/8/4N3/4K3 w - - 0 1").unwrap();
        let e2 = parse_square("e2").unwrap();
        assert!(!legal_moves(&pos).iter().any(|m| m.from() == e2));
    }

    #[test]
    fn en_passant_that_exposes_the_king_is_illegal() {
        // Capturing en passant would remove both pawns from the fifth rank and
        // open the line from the black rook to the white king.
        let pos = Position::from_fen("8/8/8/K2pP2r/8/8/8/4k3 w - d6 0 1").unwrap();
        assert!(!legal_moves(&pos).iter().any(|m| m.is_en_passant()));
    }

    #[test]
    fn promotion_gives_four_choices() {
        let pos = Position::from_fen("8/P7/8/8/8/8/8/k1K5 w - - 0 1").unwrap();
        let promotions = legal_moves(&pos).iter().filter(|m| m.is_promotion()).count();
        assert_eq!(promotions, 4);
    }

    #[test]
    fn parse_uci_move_only_accepts_legal_moves() {
        let pos = Position::startpos();
        assert!(parse_uci_move(&pos, "e2e4").is_some());
        assert!(parse_uci_move(&pos, "e2e5").is_none());
        assert!(parse_uci_move(&pos, "nonsense").is_none());
    }
}
