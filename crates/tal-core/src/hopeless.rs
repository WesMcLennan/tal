//! Hopeless moves: what need not be searched near the end of the search.
//!
//! Most positions that a search visits are only a few plies from its end, and
//! most moves there change nothing. (A "ply" is one player's turn.) Three
//! rules pick out moves to skip. The search uses all of them or none (see
//! `Features::hopeless_moves`):
//!
//! * **Futility pruning**: we are so far behind that no quiet move can make up
//!   for it before the search ends. So skip all quiet moves. ("Quiet": no
//!   capture and no promotion.)
//! * **Late-move pruning**: moves are tried in order of promise. When a good
//!   number of quiet moves have failed, skip the rest.
//! * **Exchange pruning**: skip a capture that loses more material than we
//!   could hope to win back in the plies that are left.
//!
//! This is riskier than late-move reductions, which still give every move a
//! short look. So some moves are never skipped, whatever the rules say:
//!
//! * promotions, and pawn moves to the last square before promotion;
//! * moves that give check, because the opponent then has to react;
//! * if we are behind, moves that make a draw on the spot: by repeating a
//!   position, or by a capture after which nobody can give checkmate.
//!
//! The search adds conditions of its own: not in check, not near a checkmate
//! score, not close to a 50-move draw, not with only king and pawns, and never
//! before it has searched a move that does not lose by force. And the next
//! pass looks one ply deeper, so a move skipped here gets its look later.
//!
//! The numbers were chosen once, before any test, from what is usual in other
//! engines. `docs/v0.3-search-steps.md` gives the reason for each.

use crate::bitboard::*;
use crate::position::Position;
use crate::types::*;

/// The rules act only with this many plies left, or fewer.
pub const MAX_DEPTH: i32 = 4;

/// Futility pruning: we are too far behind if even this many centipawns for
/// every ply left, and as many again for the move itself, would not be enough.
/// That is 200 with one ply left, and 500 with four.
///
/// **This number depends on the size of the evaluation's scores.** The others
/// do not.
const FUTILITY_MARGIN: i32 = 100;

/// Late-move pruning: skip the rest after this many quiet moves, plus the
/// plies left times themselves. That is 4 with one ply left, then 7, 12, 19.
const LATE_MOVE_BASE: usize = 3;

/// Exchange pruning: skip a capture that loses more than this many centipawns
/// for every ply left. They are counted with the fixed piece values in `see`.
const LOSS_PER_PLY: i32 = 100;

/// The rules for one position. Worked out once, before its moves are tried.
pub struct SkipRules {
    /// Skip quiet moves once this many have been searched.
    quiet_limit: usize,
    /// Skip captures that lose more than this many centipawns.
    loss_limit: i32,
    /// For each kind of piece, the squares from which it would give check.
    check_squares: [Bitboard; 6],
    /// Pieces that may uncover a check by moving out of the way.
    may_uncover: Bitboard,
    /// Could a move repeat an earlier position, and would that be good news?
    may_repeat: bool,
    /// Could a capture leave too little for a checkmate, and would that be
    /// good news?
    may_leave_a_dead_draw: bool,
}

impl SkipRules {
    /// `depth` is the number of plies left, `static_eval` what the evaluation
    /// says about `pos`, and `alpha` the score that a move has to beat.
    pub fn new(pos: &Position, depth: i32, static_eval: i32, alpha: i32) -> SkipRules {
        let too_far_behind = static_eval + FUTILITY_MARGIN * (depth + 1) <= alpha;
        let quiet_limit = if too_far_behind { 0 } else { LATE_MOVE_BASE + (depth * depth) as usize };

        // A piece attacks the enemy king from exactly those squares that it
        // would attack itself if it stood where the king stands. Only for
        // pawns the direction matters: there it takes an enemy pawn.
        let us = pos.side_to_move();
        let king = pos.king_square(us.flip());
        let occupied = pos.occupancy();
        let straight = rook_attacks(king, occupied);
        let diagonal = bishop_attacks(king, occupied);
        let check_squares = [
            PAWN_ATTACKS[us.flip().idx()][king as usize],
            KNIGHT_ATTACKS[king as usize],
            diagonal,
            straight,
            diagonal | straight,
            0, // a king cannot give check
        ];

        // Look again from the enemy king, this time through the first of our
        // own pieces on each line. If one of our rooks, bishops or queens
        // comes into view, a piece in between may uncover a check.
        let own = pos.color_bb(us);
        let queens = pos.pieces_of_type(PieceType::Queen);
        let rooks = own & (pos.pieces_of_type(PieceType::Rook) | queens);
        let bishops = own & (pos.pieces_of_type(PieceType::Bishop) | queens);
        let mut may_uncover = 0;
        if rook_attacks(king, occupied & !(straight & own)) & rooks != 0 {
            may_uncover |= straight & own;
        }
        if bishop_attacks(king, occupied & !(diagonal & own)) & bishops != 0 {
            may_uncover |= diagonal & own;
        }

        // A draw only helps the side that is behind. With one ply left the
        // search ends before it looks for draws, so there it would not notice.
        let draw_helps = alpha < 0 && depth >= 2;
        // A repetition takes four moves in a row without a capture or a pawn
        // move, and this would be the fourth.
        let may_repeat = draw_helps && pos.halfmove_clock() >= 3;
        // With a pawn, a rook or a queen on the board somebody can still win.
        // So if there are two of them, one capture cannot make a dead draw.
        let winners = pos.pieces_of_type(PieceType::Pawn) | pos.pieces_of_type(PieceType::Rook) | queens;
        let may_leave_a_dead_draw = draw_helps && winners.count_ones() <= 1;

        SkipRules {
            quiet_limit,
            loss_limit: LOSS_PER_PLY * depth,
            check_squares,
            may_uncover,
            may_repeat,
            may_leave_a_dead_draw,
        }
    }

    /// Have enough quiet moves been searched to skip the rest?
    pub fn enough_quiet_moves(&self, searched: usize) -> bool {
        searched >= self.quiet_limit
    }

    /// The most that a capture may lose, in centipawns.
    pub fn loss_limit(&self) -> i32 {
        self.loss_limit
    }

    /// False means that no move here can save a draw by repeating a position.
    /// True means that one may, and only playing it can tell.
    pub fn may_repeat(&self) -> bool {
        self.may_repeat
    }

    /// False means that no capture here can save a draw by leaving too little
    /// for a checkmate. True means that one may, and only playing it can tell.
    pub fn may_leave_a_dead_draw(&self) -> bool {
        self.may_leave_a_dead_draw
    }

    /// False means that this move certainly does not give check. True means
    /// that it may, and only playing it can tell. Most moves get a "false",
    /// and that saves the time to play them.
    pub fn may_give_check(&self, pos: &Position, mv: Move) -> bool {
        // Castling moves a rook as well, an en passant capture takes a pawn
        // off a third square, and a promotion changes the piece on the way.
        // All of them are rare, so do not try to be clever.
        let castling = mv.flag() == FLAG_KING_CASTLE || mv.flag() == FLAG_QUEEN_CASTLE;
        if castling || mv.is_en_passant() || mv.is_promotion() {
            return true;
        }
        let Some(piece) = pos.piece_type_on(mv.from()) else { return true };
        self.check_squares[piece.idx()] & bit(mv.to()) != 0 || self.may_uncover & bit(mv.from()) != 0
    }
}

/// Does this move bring a pawn to the last square before it promotes? Then a
/// new queen is one move away, and the evaluation does not know that.
pub fn is_one_step_from_promoting(pos: &Position, mv: Move) -> bool {
    let last_step = if pos.side_to_move() == Color::White { 6 } else { 1 };
    rank_of(mv.to()) == last_step && pos.piece_type_on(mv.from()) == Some(PieceType::Pawn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movegen::{legal_moves, parse_uci_move};

    fn read(fen: &str) -> Position {
        Position::from_fen(fen).unwrap_or_else(|problem| panic!("{fen}: {problem}"))
    }

    /// The rules for a position in which only the checks matter.
    fn rules_for(pos: &Position) -> SkipRules {
        SkipRules::new(pos, 1, 0, 0)
    }

    #[test]
    fn the_limits_grow_with_the_plies_that_are_left() {
        let pos = Position::startpos();
        // Plies left, quiet moves searched before the rest are skipped, the
        // most that a capture may lose, and how far behind is too far.
        for (depth, quiet, loss, behind) in
            [(1, 4, 100, 200), (2, 7, 200, 300), (3, 12, 300, 400), (4, 19, 400, 500)]
        {
            for alpha in [-700, 0, 350] {
                // Just not too far behind: a number of quiet moves get a chance.
                let rules = SkipRules::new(&pos, depth, alpha - behind + 1, alpha);
                assert!(!rules.enough_quiet_moves(quiet - 1), "depth {depth}");
                assert!(rules.enough_quiet_moves(quiet), "depth {depth}");
                assert_eq!(rules.loss_limit(), loss, "depth {depth}");
                // One centipawn less, and no quiet move is worth a look.
                let rules = SkipRules::new(&pos, depth, alpha - behind, alpha);
                assert!(rules.enough_quiet_moves(0), "depth {depth}");
                assert_eq!(rules.loss_limit(), loss, "depth {depth}");
            }
        }
        assert_eq!(MAX_DEPTH, 4, "the numbers above stop at depth 4");
    }

    #[test]
    fn a_repetition_is_looked_for_only_where_it_can_help() {
        for (halfmove_clock, depth, alpha, expected) in [
            (3, 2, -1, true),
            (3, 4, -700, true),
            (50, 2, -1, true),
            (2, 2, -1, false), // too soon after a capture or a pawn move
            (3, 1, -1, false), // too close to the end of the search
            (3, 2, 0, false),  // a draw would be no improvement
        ] {
            let pos = read(&format!("n5k1/5pp1/7p/8/8/8/5PPP/3Q2K1 b - - {halfmove_clock} 40"));
            let rules = SkipRules::new(&pos, depth, 0, alpha);
            assert_eq!(rules.may_repeat(), expected, "clock {halfmove_clock}, depth {depth}, alpha {alpha}");
        }
    }

    #[test]
    fn a_dead_draw_is_looked_for_only_where_it_can_help() {
        // A bishop could take the last pawn. Then there are two bishops, both
        // on light squares, and nobody can give checkmate any more.
        let last_pawn = "8/7b/5k2/5B2/6K1/8/2p5/8 w - - 0 4";
        for (what, fen, depth, alpha, expected) in [
            ("the last pawn", last_pawn, 2, -1, true),
            ("the last pawn", last_pawn, 4, -700, true),
            ("too close to the end of the search", last_pawn, 1, -1, false),
            ("a draw would be no improvement", last_pawn, 2, 0, false),
            ("the last rook", "8/7b/5k2/5B2/6K1/8/2r5/8 w - - 0 4", 2, -1, true),
            ("the last queen", "8/7b/5k2/5B2/6K1/8/2q5/8 w - - 0 4", 2, -1, true),
            ("another pawn", "8/7b/5k2/5B2/6K1/8/2p4p/8 w - - 0 4", 2, -1, false),
            ("a pawn of our own", "8/7b/5k2/5B2/6K1/8/2p4P/8 w - - 0 4", 2, -1, false),
            ("another rook", "8/7b/5k2/5B2/6K1/8/2p4r/8 w - - 0 4", 2, -1, false),
            ("another queen", "8/7b/5k2/5B2/6K1/8/2p4q/8 w - - 0 4", 2, -1, false),
        ] {
            let rules = SkipRules::new(&read(fen), depth, 0, alpha);
            assert_eq!(rules.may_leave_a_dead_draw(), expected, "{what}: depth {depth}, alpha {alpha}, {fen}");
        }
    }

    #[test]
    fn every_kind_of_check_is_noticed() {
        for (what, fen, uci) in [
            ("a pawn", "8/8/3k4/8/4P3/8/8/4K3 w - - 0 1", "e4e5"),
            ("a black pawn", "4k3/8/8/4p3/8/3K4/8/8 b - - 0 1", "e5e4"),
            ("a knight", "4k3/8/8/8/4N3/8/8/4K3 w - - 0 1", "e4d6"),
            ("a bishop", "4k3/8/8/8/8/8/8/4KB2 w - - 0 1", "f1b5"),
            ("a rook", "4k3/8/8/8/8/8/8/R3K3 w - - 0 1", "a1a8"),
            ("a queen, diagonally", "4k3/8/8/8/8/8/8/Q3K3 w - - 0 1", "a1a4"),
            ("a piece stepping aside for a rook", "4k3/8/8/8/4N3/8/4R3/4K3 w - - 0 1", "e4c3"),
            ("a pawn stepping aside for a bishop", "6k1/8/8/8/2P5/1B6/8/4K3 w - - 0 1", "c4c5"),
            ("a king stepping aside for a queen", "4k3/8/8/8/4K3/8/4Q3/8 w - - 0 1", "e4d4"),
            ("castling", "5k2/8/8/8/8/8/8/4K2R w K - 0 1", "e1g1"),
            ("a capture", "3rk3/8/8/8/8/8/8/3RK3 w - - 0 1", "d1d8"),
            ("a promotion to a knight", "8/2k1P3/8/8/8/8/8/4K3 w - - 0 1", "e7e8n"),
            // The pawn walks away from the king and turns round as a queen.
            ("a promotion that opens its own line", "8/4P3/8/8/4k3/8/8/K7 w - - 0 1", "e7e8q"),
            // The captured pawn stood between the bishop and the king.
            ("en passant", "6k1/8/8/3pP3/8/1B6/8/4K3 w - d6 0 1", "e5d6"),
        ] {
            let pos = read(fen);
            let mv = parse_uci_move(&pos, uci).unwrap_or_else(|| panic!("{uci} is not legal in {fen}"));
            assert!(pos.play(mv).unwrap().in_check(), "{uci} is no check in {fen}: the test is wrong");
            assert!(rules_for(&pos).may_give_check(&pos, mv), "{what}: {uci} in {fen}");
        }
    }

    /// The important one: a move that gives check must never be ruled out.
    /// Tried on every legal move along many games of random moves.
    #[test]
    fn a_move_that_gives_check_is_never_ruled_out() {
        let starts = [
            crate::position::START_FEN,
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
            "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
            "3qk3/8/8/8/8/8/8/R2QK2R w KQ - 0 1",
        ];
        let (mut checks, mut others, mut ruled_out) = (0, 0, 0);
        // splitmix64, a published generator by Sebastiano Vigna.
        let mut state: u64 = 2026;
        let mut random = |below: usize| {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            ((z ^ (z >> 31)) % below as u64) as usize
        };
        for game in 0..200 {
            let mut pos = read(starts[game % starts.len()]);
            for _ in 0..80 {
                let moves = legal_moves(&pos);
                if moves.is_empty() {
                    break;
                }
                let rules = rules_for(&pos);
                for mv in moves.iter() {
                    let gives_check = pos.play(mv).unwrap().in_check();
                    let may_give_check = rules.may_give_check(&pos, mv);
                    assert!(may_give_check || !gives_check, "{mv} gives check in {}", pos.to_fen());
                    checks += u32::from(gives_check);
                    others += u32::from(!gives_check);
                    ruled_out += u32::from(!may_give_check);
                }
                pos = pos.play(moves.get(random(moves.len()))).unwrap();
            }
        }
        assert!(checks > 1_000, "only {checks} checks were tried");
        // It would be right, but no use, to say "may give check" every time.
        assert!(ruled_out * 100 > others * 95, "only {ruled_out} of {others} harmless moves were ruled out");
    }

    #[test]
    fn a_pawn_one_step_from_promoting_is_recognised() {
        for (fen, uci, expected) in [
            ("4k3/8/P7/8/8/8/8/4K3 w - - 0 1", "a6a7", true),
            ("4k3/8/8/P7/8/8/8/4K3 w - - 0 1", "a5a6", false),
            ("4k3/8/R7/8/8/8/8/4K3 w - - 0 1", "a6a7", false),
            ("4k3/8/8/8/8/7p/8/4K3 b - - 0 1", "h3h2", true),
            // The seventh rank for White is only the first step for Black.
            ("4k3/7p/8/8/8/8/8/4K3 b - - 0 1", "h7h6", false),
            ("4k3/8/7p/8/8/8/8/4K3 b - - 0 1", "h6h5", false),
        ] {
            let pos = read(fen);
            let mv = parse_uci_move(&pos, uci).unwrap();
            assert_eq!(is_one_step_from_promoting(&pos, mv), expected, "{uci} in {fen}");
        }
    }
}
