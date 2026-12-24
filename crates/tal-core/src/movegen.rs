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
///
/// The order never changes: pawns, knights, bishops, rooks, queens, king,
/// castling, and among pieces of one kind the lower square number first. The
/// search tries moves that look equally good in this order, so a different
/// order would make Tal play differently.
pub fn generate_pseudo_legal(pos: &Position, list: &mut MoveList, captures_only: bool) {
    // The compiler makes two copies of `list_moves`, one for each case. So
    // "captures only?" is asked once, here, and not again for every pawn.
    if captures_only {
        list_moves::<true>(pos, list);
    } else {
        list_moves::<false>(pos, list);
    }
}

fn list_moves<const CAPTURES_ONLY: bool>(pos: &Position, list: &mut MoveList) {
    let mut out = MoveWriter::new(list);
    let us = pos.side_to_move();
    let them = us.flip();
    let occupied = pos.occupancy();
    let own = pos.color_bb(us);
    let enemies = pos.color_bb(them);

    // ---- Pawns ----
    // What can each pawn do? Every question is answered for all pawns at once,
    // by moving a whole bitboard one rank or one file. Each answer is a set of
    // pawns, given by the squares they stand on now.
    let (forward, start_rank, last_rank_before_promotion): (i8, Bitboard, Bitboard) =
        if us == Color::White { (8, RANK_2, RANK_7) } else { (-8, RANK_7, RANK_2) };
    // One rank back, seen from the side to move.
    let back = |squares: Bitboard| if us == Color::White { squares >> 8 } else { squares << 8 };

    let pawns = pos.pieces(us, PieceType::Pawn);
    let promoting = pawns & last_rank_before_promotion;
    // Straight ahead, only onto an empty square. Two squares from the starting
    // rank, if both are empty.
    let can_step = pawns & back(!occupied);
    let can_step_twice = can_step & start_rank & back(back(!occupied));
    // Captures go one file to the left or right. An enemy on the h-file cannot
    // be reached by going left, nor one on the a-file by going right.
    let can_take_left = pawns & back((enemies & !FILE_H) << 1);
    let can_take_right = pawns & back((enemies & !FILE_A) >> 1);
    // En passant: capturing a pawn that just moved two squares past us.
    let ep = pos.ep_square();
    let can_take_en_passant =
        if ep == NO_SQUARE { 0 } else { pawns & PAWN_ATTACKS[them.idx()][ep as usize] };

    let can_take = can_take_left | can_take_right | can_take_en_passant;
    let mut movers = can_take | if CAPTURES_ONLY { can_step & promoting } else { can_step };
    while movers != 0 {
        let from = pop_lsb(&mut movers);
        let is_in = |pawns: Bitboard| pawns & bit(from) != 0;
        let ahead = (from as i8 + forward) as Square;

        if is_in(promoting) {
            if is_in(can_step) {
                out.push(Move::new(from, ahead, FLAG_PROMO_QUEEN));
                if !CAPTURES_ONLY {
                    out.push(Move::new(from, ahead, FLAG_PROMO_ROOK));
                    out.push(Move::new(from, ahead, FLAG_PROMO_BISHOP));
                    out.push(Move::new(from, ahead, FLAG_PROMO_KNIGHT));
                }
            }
            let (left, right) = (ahead.wrapping_sub(1), ahead + 1);
            for (to, possible) in [(left, is_in(can_take_left)), (right, is_in(can_take_right))] {
                if possible {
                    out.push(Move::new(from, to, FLAG_PROMO_QUEEN | FLAG_CAPTURE));
                    out.push(Move::new(from, to, FLAG_PROMO_ROOK | FLAG_CAPTURE));
                    out.push(Move::new(from, to, FLAG_PROMO_BISHOP | FLAG_CAPTURE));
                    out.push(Move::new(from, to, FLAG_PROMO_KNIGHT | FLAG_CAPTURE));
                }
            }
            continue;
        }

        if !CAPTURES_ONLY {
            let two_ahead = (ahead as i8 + forward) as Square;
            out.push_if(is_in(can_step), Move::new(from, ahead, FLAG_QUIET));
            out.push_if(is_in(can_step_twice), Move::new(from, two_ahead, FLAG_DOUBLE_PUSH));
        }
        // Most pawns have nothing to take, so this one question pays.
        if is_in(can_take) {
            out.push_if(is_in(can_take_left), Move::new(from, ahead - 1, FLAG_CAPTURE));
            out.push_if(is_in(can_take_right), Move::new(from, ahead + 1, FLAG_CAPTURE));
            if is_in(can_take_en_passant) {
                out.push(Move::new(from, ep, FLAG_EN_PASSANT));
            }
        }
    }

    // ---- Knights, bishops, rooks, queens, king ----
    // All work the same way: look up where the piece attacks, drop squares
    // holding our own pieces, and what is left are its moves.
    let allowed = if CAPTURES_ONLY { enemies } else { !own };
    let pieces = |pt: PieceType| pos.pieces(us, pt);
    add_piece_moves(&mut out, pieces(PieceType::Knight), enemies, |from| KNIGHT_ATTACKS[from as usize] & allowed);
    add_piece_moves(&mut out, pieces(PieceType::Bishop), enemies, |from| bishop_attacks(from, occupied) & allowed);
    add_piece_moves(&mut out, pieces(PieceType::Rook), enemies, |from| rook_attacks(from, occupied) & allowed);
    add_piece_moves(&mut out, pieces(PieceType::Queen), enemies, |from| queen_attacks(from, occupied) & allowed);
    add_piece_moves(&mut out, pieces(PieceType::King), enemies, |from| KING_ATTACKS[from as usize] & allowed);

    // ---- Castling ----
    // Allowed when: the right has not been lost, the squares between king and
    // rook are empty, the king is not in check, and the king does not pass
    // through or land on an attacked square.
    if !CAPTURES_ONLY {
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
            out.push(Move::new(king_sq, king_sq + 2, FLAG_KING_CASTLE));
        }
        if rights & queen_side != 0
            && occupied & (bit(king_sq - 1) | bit(king_sq - 2) | bit(king_sq - 3)) == 0
            && !pos.is_square_attacked(king_sq, them)
            && !pos.is_square_attacked(king_sq - 1, them)
            && !pos.is_square_attacked(king_sq - 2, them)
        {
            out.push(Move::new(king_sq, king_sq - 2, FLAG_QUEEN_CASTLE));
        }
    }

    out.finish();
}

/// Lists the moves of `pieces`, which are all of one kind. `targets` is a small
/// function that says where such a piece can go from a given square.
#[inline(always)]
fn add_piece_moves(
    out: &mut MoveWriter,
    mut pieces: Bitboard,
    enemies: Bitboard,
    targets: impl Fn(Square) -> Bitboard,
) {
    while pieces != 0 {
        let from = pop_lsb(&mut pieces);
        let mut targets = targets(from);
        while targets != 0 {
            let to = pop_lsb(&mut targets);
            let flag = if enemies & bit(to) != 0 { FLAG_CAPTURE } else { FLAG_QUIET };
            out.push(Move::new(from, to, flag));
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

    /// The slow and obvious way to list the moves: look at every square in
    /// turn, ask what stands there, and ask of every other square whether that
    /// piece can go there. The fast way must give the same list in the same
    /// order.
    fn list_square_by_square(pos: &Position, captures_only: bool) -> Vec<Move> {
        let us = pos.side_to_move();
        let them = us.flip();
        let empty = |sq: Square| pos.piece_on(sq).is_none();
        let enemy = |sq: Square| pos.piece_on(sq).is_some_and(|(color, _)| color == them);
        let mine = |sq: Square, pt: PieceType| pos.piece_on(sq) == Some((us, pt));
        let mut list = Vec::new();

        for from in (0..64).filter(|&sq| mine(sq, PieceType::Pawn)) {
            let (file, rank) = (file_of(from) as i8, rank_of(from) as i8);
            let (up, start, last) = if us == Color::White { (1, 1, 7) } else { (-1, 6, 0) };
            let promotes = rank + up == last;
            let square = |file: i8, rank: i8| make_square(file as u8, rank as u8);
            let one = square(file, rank + up);
            if empty(one) && promotes {
                list.push(Move::new(from, one, FLAG_PROMO_QUEEN));
                if !captures_only {
                    for flag in [FLAG_PROMO_ROOK, FLAG_PROMO_BISHOP, FLAG_PROMO_KNIGHT] {
                        list.push(Move::new(from, one, flag));
                    }
                }
            } else if empty(one) && !captures_only {
                list.push(Move::new(from, one, FLAG_QUIET));
                if rank == start && empty(square(file, rank + 2 * up)) {
                    list.push(Move::new(from, square(file, rank + 2 * up), FLAG_DOUBLE_PUSH));
                }
            }
            let sides = [file - 1, file + 1].into_iter().filter(|file| (0..8).contains(file));
            for to in sides.clone().map(|file| square(file, rank + up)).filter(|&to| enemy(to)) {
                if promotes {
                    for flag in [FLAG_PROMO_QUEEN, FLAG_PROMO_ROOK, FLAG_PROMO_BISHOP, FLAG_PROMO_KNIGHT] {
                        list.push(Move::new(from, to, flag | FLAG_CAPTURE));
                    }
                } else {
                    list.push(Move::new(from, to, FLAG_CAPTURE));
                }
            }
            for to in sides.map(|file| square(file, rank + up)).filter(|&to| to == pos.ep_square()) {
                list.push(Move::new(from, to, FLAG_EN_PASSANT));
            }
        }

        for pt in [PieceType::Knight, PieceType::Bishop, PieceType::Rook, PieceType::Queen, PieceType::King] {
            for from in (0..64).filter(|&sq| mine(sq, pt)) {
                let reach = match pt {
                    PieceType::Knight => KNIGHT_ATTACKS[from as usize],
                    PieceType::Bishop => bishop_attacks(from, pos.occupancy()),
                    PieceType::Rook => rook_attacks(from, pos.occupancy()),
                    PieceType::Queen => queen_attacks(from, pos.occupancy()),
                    _ => KING_ATTACKS[from as usize],
                };
                for to in (0..64).filter(|&to| reach & bit(to) != 0) {
                    if enemy(to) {
                        list.push(Move::new(from, to, FLAG_CAPTURE));
                    } else if empty(to) && !captures_only {
                        list.push(Move::new(from, to, FLAG_QUIET));
                    }
                }
            }
        }

        if !captures_only {
            let (king_side, queen_side, king) =
                if us == Color::White { (CASTLE_WK, CASTLE_WQ, E1) } else { (CASTLE_BK, CASTLE_BQ, E8) };
            let safe = |sq: Square| !pos.is_square_attacked(sq, them);
            if pos.castling_rights() & king_side != 0
                && [king + 1, king + 2].into_iter().all(empty)
                && [king, king + 1, king + 2].into_iter().all(safe)
            {
                list.push(Move::new(king, king + 2, FLAG_KING_CASTLE));
            }
            if pos.castling_rights() & queen_side != 0
                && [king - 1, king - 2, king - 3].into_iter().all(empty)
                && [king, king - 1, king - 2].into_iter().all(safe)
            {
                list.push(Move::new(king, king - 2, FLAG_QUEEN_CASTLE));
            }
        }
        list
    }

    /// Compares the two ways in `pos` and in every position up to `depth` moves
    /// later. `seen` counts the kinds of moves met, by side and by flag.
    fn check_lists(pos: &Position, depth: u32, seen: &mut [[u32; 16]; 2]) {
        for captures_only in [false, true] {
            let mut list = MoveList::new();
            generate_pseudo_legal(pos, &mut list, captures_only);
            let expected = list_square_by_square(pos, captures_only);
            assert_eq!(list.as_slice(), expected, "captures only: {captures_only}, {}", pos.to_fen());
        }
        for mv in legal_moves(pos).iter() {
            seen[pos.side_to_move().idx()][mv.flag() as usize] += 1;
            if depth > 0 {
                check_lists(&pos.play(mv).unwrap(), depth - 1, seen);
            }
        }
    }

    #[test]
    fn the_list_and_its_order_agree_with_looking_square_by_square() {
        let mut seen = [[0; 16]; 2];
        for fen in [
            START_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "r3k2r/pppbbppp/2n2q1P/1P2p3/3pn3/BN2PNP1/P1PPQPB1/R3K2R b KQkq - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
            // Pawns a step away from capturing en passant, for either side.
            "4k3/pppppppp/8/PPPPPPPP/8/8/8/4K3 b - - 0 1",
            "4k3/8/8/8/pppppppp/8/PPPPPPPP/4K3 w - - 0 1",
        ] {
            check_lists(&Position::from_fen(fen).unwrap(), 2, &mut seen);
        }
        // Every kind of move there is must have come up, for both sides.
        // (Flags 6 and 7 stand for nothing.)
        for side in seen {
            for flag in (0..16).filter(|flag| !(6..8).contains(flag)) {
                assert!(side[flag] > 0, "no move with flag {flag} was tested");
            }
        }
    }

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
