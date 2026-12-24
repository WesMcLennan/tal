//! Static exchange evaluation ("SEE"): who comes out ahead if both sides keep
//! capturing on one square?
//!
//! Example: a queen takes a pawn that is defended by another pawn. The queen
//! wins 1 pawn, then is taken: a loss of 9 for a gain of 1. SEE works this
//! out by arithmetic alone, without searching any positions, so it is cheap.
//!
//! The search uses it to spot captures that simply lose material. Those are
//! skipped in quiescence search and tried last in the main search.
//!
//! How it works: pretend the capture is made. Then each side in turn retakes
//! on the same square with its least valuable piece. That gives a list of
//! running totals. Finally walk the list backwards, letting each side stop
//! capturing whenever going on would cost it material.
//!
//! What it ignores, on purpose (it is an estimate, and the search checks the
//! important lines properly): pieces that are pinned, and pawns that would
//! promote while recapturing.

use crate::bitboard::*;
use crate::position::Position;
use crate::types::*;

/// Piece values used only for this arithmetic. Knight and bishop count the
/// same, so that swapping one for the other is "even" and not a tiny loss.
/// The king's value is huge so that "capturing" with it last is fine, but
/// letting it be captured never is.
pub const SEE_VALUES: [i32; 6] = [100, 325, 325, 500, 900, 20_000];

/// Every piece of either colour that attacks `sq`, given which squares are
/// occupied. Passing a changed `occupied` is how pieces lined up behind one
/// another (a rook behind a rook, say) come into view once the front one
/// has captured.
fn attackers_to(pos: &Position, sq: Square, occupied: Bitboard) -> Bitboard {
    let s = sq as usize;
    let queens = pos.pieces_of_type(PieceType::Queen);
    let diagonal = pos.pieces_of_type(PieceType::Bishop) | queens;
    let straight = pos.pieces_of_type(PieceType::Rook) | queens;
    // A white pawn attacks `sq` exactly when a black pawn standing on `sq`
    // would attack the white pawn's square, and the other way round.
    (PAWN_ATTACKS[Color::Black.idx()][s] & pos.pieces(Color::White, PieceType::Pawn))
        | (PAWN_ATTACKS[Color::White.idx()][s] & pos.pieces(Color::Black, PieceType::Pawn))
        | (KNIGHT_ATTACKS[s] & pos.pieces_of_type(PieceType::Knight))
        | (KING_ATTACKS[s] & pos.pieces_of_type(PieceType::King))
        | (bishop_attacks(sq, occupied) & diagonal)
        | (rook_attacks(sq, occupied) & straight)
}

/// The material the side to move expects to win (positive) or lose
/// (negative) by playing `mv`, in centipawns, if both sides then capture on
/// the destination square as long as it pays.
///
/// `mv` must be a move produced by the move generator for `pos`.
pub fn see(pos: &Position, mv: Move) -> i32 {
    let from = mv.from();
    let to = mv.to();
    let us = pos.side_to_move();
    let Some(moving) = pos.piece_type_on(from) else { return 0 };

    let mut occupied = pos.occupancy() & !bit(from);

    // gains[n] is the running total, from the point of view of whoever made
    // capture number n, if the exchange stopped right after that capture.
    let mut gains = [0i32; 32];
    let mut count = 0;

    gains[0] = if mv.is_en_passant() {
        // The captured pawn is not on the destination square: it is one rank
        // behind it. Take it off the board so pieces behind it can see through.
        let captured_sq = if us == Color::White { to - 8 } else { to + 8 };
        occupied &= !bit(captured_sq);
        SEE_VALUES[PieceType::Pawn.idx()]
    } else {
        pos.piece_type_on(to).map_or(0, |pt| SEE_VALUES[pt.idx()])
    };

    // The piece now standing on the square, which the other side may take.
    let mut on_square = moving;
    if let Some(promoted) = mv.promotion_piece() {
        gains[0] += SEE_VALUES[promoted.idx()] - SEE_VALUES[PieceType::Pawn.idx()];
        on_square = promoted;
    }

    let queens = pos.pieces_of_type(PieceType::Queen);
    let diagonal = pos.pieces_of_type(PieceType::Bishop) | queens;
    let straight = pos.pieces_of_type(PieceType::Rook) | queens;

    let mut attackers = attackers_to(pos, to, occupied) & occupied;
    let mut side = us.flip();

    while count < gains.len() - 1 {
        // The side to capture next uses its least valuable attacker.
        let mine = attackers & pos.color_bb(side);
        if mine == 0 {
            break;
        }
        let mut capturer = PieceType::King;
        let mut capturer_bb = 0;
        for pt in PieceType::ALL {
            let candidates = mine & pos.pieces_of_type(pt);
            if candidates != 0 {
                capturer = pt;
                capturer_bb = candidates & candidates.wrapping_neg(); // lowest set bit
                break;
            }
        }

        // The capturer leaves its square, which may uncover a rook, bishop or
        // queen lined up behind it.
        occupied &= !capturer_bb;
        attackers |= (bishop_attacks(to, occupied) & diagonal) | (rook_attacks(to, occupied) & straight);
        attackers &= occupied;

        // A king may not capture onto a square the other side still attacks.
        if capturer == PieceType::King && attackers & pos.color_bb(side.flip()) != 0 {
            break;
        }

        count += 1;
        gains[count] = SEE_VALUES[on_square.idx()] - gains[count - 1];
        on_square = capturer;
        side = side.flip();
    }

    // Walk backwards. At each step the side that would make capture `count`
    // only does so if it gains from it; otherwise it stops, and the exchange
    // ended one capture earlier.
    while count > 0 {
        gains[count - 1] = -((-gains[count - 1]).max(gains[count]));
        count -= 1;
    }
    gains[0]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movegen::parse_uci_move;

    fn see_of(fen: &str, uci: &str) -> i32 {
        let pos = Position::from_fen(fen).unwrap();
        let mv = parse_uci_move(&pos, uci).unwrap_or_else(|| panic!("{uci} is not legal in {fen}"));
        see(&pos, mv)
    }

    #[test]
    fn taking_an_undefended_pawn_wins_a_pawn() {
        assert_eq!(see_of("4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1", "e4d5"), 100);
    }

    #[test]
    fn queen_takes_defended_pawn_loses_the_queen() {
        // Qxd5, exd5: one pawn won, queen lost.
        assert_eq!(see_of("4k3/8/4p3/3p4/8/8/3Q4/4K3 w - - 0 1", "d2d5"), 100 - 900);
    }

    #[test]
    fn knight_takes_defended_pawn_loses_material() {
        assert_eq!(see_of("4k3/8/4p3/3p4/8/2N5/8/4K3 w - - 0 1", "c3d5"), 100 - 325);
    }

    #[test]
    fn bishop_for_knight_is_an_even_trade() {
        // Bxd5, exd5.
        assert_eq!(see_of("4k3/8/4p3/3n4/8/8/6B1/4K3 w - - 0 1", "g2d5"), 0);
    }

    #[test]
    fn a_rook_lined_up_behind_another_rook_is_counted() {
        // Rxd5, exd5, Rxd5: white gets two pawns for a rook.
        assert_eq!(see_of("4k3/8/4p3/3p4/8/8/3R4/3RK3 w - - 0 1", "d2d5"), 100 - 500 + 100);
    }

    #[test]
    fn the_defender_may_decline_to_recapture() {
        // Pawn takes pawn; Black's queen could retake but would then be lost
        // to the second white pawn. So Black does not, and White is a pawn up.
        assert_eq!(see_of("4k3/8/3q4/4p3/3P1P2/8/8/4K3 w - - 0 1", "d4e5"), 100);
    }

    #[test]
    fn en_passant_wins_a_pawn() {
        assert_eq!(see_of("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", "e5d6"), 100);
    }

    #[test]
    fn king_recaptures_when_it_is_safe() {
        // Rxd2+, Kxd2: Black gave a rook for a pawn.
        assert_eq!(see_of("3rk3/8/8/8/8/8/3P4/3K4 b - - 0 1", "d8d2"), 100 - 500);
    }

    #[test]
    fn king_cannot_recapture_onto_an_attacked_square() {
        // Rxd2+, and the king may not take back because the second rook,
        // lined up behind the first, now guards d2.
        assert_eq!(see_of("3rk3/3r4/8/8/8/8/3P4/3K4 b - - 0 1", "d7d2"), 100);
    }

    #[test]
    fn a_quiet_move_to_an_attacked_square_loses_the_piece() {
        // The knight steps to a square guarded by a pawn.
        assert_eq!(see_of("4k3/8/4p3/8/8/2N5/8/4K3 w - - 0 1", "c3d5"), -325);
    }

    #[test]
    fn queen_promotion_on_a_safe_square_gains_a_queen_for_a_pawn() {
        assert_eq!(see_of("8/4P3/8/8/8/8/k7/4K3 w - - 0 1", "e7e8q"), 900 - 100);
    }

    #[test]
    fn many_pieces_on_one_square() {
        // Nxe5 (wins a pawn), Nxe5 (wins a knight), Bxe5 (wins a knight),
        // Bxe5 (wins a bishop). White ends up a minor piece down for a pawn,
        // and stopping after the first recapture comes to the same thing.
        let fen = "4k3/6b1/2n5/4p3/8/5N2/1B6/4K3 w - - 0 1";
        assert_eq!(see_of(fen, "f3e5"), 100 - 325);
    }
}
