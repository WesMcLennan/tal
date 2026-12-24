//! Evaluation: scoring a position without looking ahead.
//!
//! The search can only look so many moves deep. Where it stops, something has
//! to say "this looks good for White" or "this looks bad". That is the
//! evaluation. Scores are in centipawns: 100 = one pawn's worth of advantage.
//!
//! Everything the search needs from an evaluation is the `Evaluator` trait
//! below (a trait is Rust's word for an interface: a list of functions that
//! anything claiming to be an evaluator must provide). There are two:
//!
//! * `PstEval`, in this file: numbers a person typed in. This is the default.
//! * `NetEval`, in `net_eval.rs`: a small neural network, whose numbers come
//!   from training.
//!
//! `AnyEval` holds whichever of the two is in use, so the program can switch
//! between them while it runs, without touching the search.

use crate::bitboard::pop_lsb;
use crate::net_eval::NetEval;
use crate::position::Position;
use crate::types::{Color, PieceType};

pub trait Evaluator {
    /// Score of the position in centipawns, from the point of view of the
    /// side whose turn it is. Positive means the side to move is doing well.
    fn evaluate(&mut self, pos: &Position) -> i32;

    /// A short name for this evaluator, shown to the user.
    fn name(&self) -> &'static str;
}

/// What each piece is worth, in centipawns. The king has no value here
/// because it can never be captured; losing it is handled by the search.
pub const PIECE_VALUES: [i32; 6] = [100, 320, 330, 500, 900, 0];

// Piece-square tables: a bonus or penalty for each piece on each square.
// They encode simple chess wisdom, like "knights belong in the centre".
//
// Each table is drawn the way White sees the board: the top row is rank 8,
// the bottom row is rank 1, the a-file is on the left. For Black the table
// is flipped top to bottom.
//
// "MG" tables are for the middlegame, "EG" tables for the endgame. Pieces
// with only one table behave the same in both.

#[rustfmt::skip]
const PAWN_MG: [i32; 64] = [
      0,   0,   0,   0,   0,   0,   0,   0,
     60,  60,  60,  60,  60,  60,  60,  60,
     15,  15,  25,  35,  35,  25,  15,  15,
      5,   5,  12,  28,  28,  12,   5,   5,
      0,   0,   5,  24,  24,   5,   0,   0,
      4,  -2,  -6,   2,   2,  -6,  -2,   4,
      4,   8,   8, -22, -22,   8,   8,   4,
      0,   0,   0,   0,   0,   0,   0,   0,
];

// In the endgame all that matters for a pawn is how close it is to promoting.
#[rustfmt::skip]
const PAWN_EG: [i32; 64] = [
      0,   0,   0,   0,   0,   0,   0,   0,
     90,  90,  90,  90,  90,  90,  90,  90,
     55,  55,  55,  55,  55,  55,  55,  55,
     30,  30,  30,  30,  30,  30,  30,  30,
     15,  15,  15,  15,  15,  15,  15,  15,
      5,   5,   5,   5,   5,   5,   5,   5,
      0,   0,   0,   0,   0,   0,   0,   0,
      0,   0,   0,   0,   0,   0,   0,   0,
];

#[rustfmt::skip]
const KNIGHT: [i32; 64] = [
    -50, -35, -25, -25, -25, -25, -35, -50,
    -35, -15,   0,   5,   5,   0, -15, -35,
    -25,   5,  15,  20,  20,  15,   5, -25,
    -25,   5,  20,  25,  25,  20,   5, -25,
    -25,   0,  18,  22,  22,  18,   0, -25,
    -25,   5,  12,  15,  15,  12,   5, -25,
    -35, -15,   0,   4,   4,   0, -15, -35,
    -50, -30, -25, -25, -25, -25, -30, -50,
];

#[rustfmt::skip]
const BISHOP: [i32; 64] = [
    -18,  -8,  -8,  -8,  -8,  -8,  -8, -18,
     -8,   2,   2,   4,   4,   2,   2,  -8,
     -8,   2,   8,  10,  10,   8,   2,  -8,
     -8,   8,   8,  12,  12,   8,   8,  -8,
     -8,   4,  12,  12,  12,  12,   4,  -8,
     -8,  10,  10,   8,   8,  10,  10,  -8,
     -8,  12,   2,   4,   4,   2,  12,  -8,
    -18,  -8, -12,  -8,  -8, -12,  -8, -18,
];

#[rustfmt::skip]
const ROOK: [i32; 64] = [
      4,   4,   4,   6,   6,   4,   4,   4,
     12,  16,  16,  16,  16,  16,  16,  12,
     -4,   0,   0,   0,   0,   0,   0,  -4,
     -4,   0,   0,   0,   0,   0,   0,  -4,
     -4,   0,   0,   0,   0,   0,   0,  -4,
     -4,   0,   0,   0,   0,   0,   0,  -4,
     -4,   0,   0,   2,   2,   0,   0,  -4,
     -2,   0,   4,   8,   8,   4,   0,  -2,
];

#[rustfmt::skip]
const QUEEN: [i32; 64] = [
    -16,  -8,  -8,  -4,  -4,  -8,  -8, -16,
     -8,   0,   0,   0,   0,   0,   0,  -8,
     -8,   0,   4,   4,   4,   4,   0,  -8,
     -4,   0,   4,   6,   6,   4,   0,  -4,
     -4,   0,   4,   6,   6,   4,   0,  -4,
     -8,   2,   4,   4,   4,   4,   2,  -8,
     -8,   0,   2,   0,   0,   2,   0,  -8,
    -16,  -8,  -8,  -2,  -2,  -8,  -8, -16,
];

// Middlegame king: stay tucked away behind pawns, ideally castled.
#[rustfmt::skip]
const KING_MG: [i32; 64] = [
    -40, -45, -50, -60, -60, -50, -45, -40,
    -40, -45, -50, -60, -60, -50, -45, -40,
    -40, -45, -50, -60, -60, -50, -45, -40,
    -35, -40, -45, -55, -55, -45, -40, -35,
    -25, -30, -35, -45, -45, -35, -30, -25,
    -12, -20, -25, -30, -30, -25, -20, -12,
     15,  15,  -8, -20, -20,  -8,  15,  15,
     20,  32,  14,  -6,   0,  -6,  32,  20,
];

// Endgame king: with few pieces left the king is safe and should head for
// the centre, where it is strongest.
#[rustfmt::skip]
const KING_EG: [i32; 64] = [
    -45, -28, -20, -14, -14, -20, -28, -45,
    -28, -10,   0,   6,   6,   0, -10, -28,
    -20,   0,  16,  22,  22,  16,   0, -20,
    -14,   6,  22,  30,  30,  22,   6, -14,
    -14,   6,  22,  30,  30,  22,   6, -14,
    -20,   0,  16,  22,  22,  16,   0, -20,
    -28, -10,   0,   6,   6,   0, -10, -28,
    -45, -28, -20, -14, -14, -20, -28, -45,
];

const MG_SOURCE: [[i32; 64]; 6] = [PAWN_MG, KNIGHT, BISHOP, ROOK, QUEEN, KING_MG];
const EG_SOURCE: [[i32; 64]; 6] = [PAWN_EG, KNIGHT, BISHOP, ROOK, QUEEN, KING_EG];

/// Combines piece value and square bonus into one lookup table,
/// `table[colour][piece][square]`, so evaluating a piece is a single lookup.
const fn build_table(source: &[[i32; 64]; 6]) -> [[[i32; 64]; 6]; 2] {
    let mut table = [[[0i32; 64]; 6]; 2];
    let mut pt = 0;
    while pt < 6 {
        let mut sq = 0;
        while sq < 64 {
            // The source tables have rank 8 first, but square 0 is a1, so
            // White reads them flipped (sq ^ 56 swaps rank 1 with rank 8, etc).
            table[0][pt][sq] = PIECE_VALUES[pt] + source[pt][sq ^ 56];
            table[1][pt][sq] = PIECE_VALUES[pt] + source[pt][sq];
            sq += 1;
        }
        pt += 1;
    }
    table
}

static MG_TABLE: [[[i32; 64]; 6]; 2] = build_table(&MG_SOURCE);
static EG_TABLE: [[[i32; 64]; 6]; 2] = build_table(&EG_SOURCE);

/// How much each piece kind counts towards "this is still a middlegame".
/// A full board adds up to 24.
const PHASE_WEIGHT: [i32; 6] = [0, 1, 1, 2, 4, 0];
const MAX_PHASE: i32 = 24;

/// Tal's first evaluation: material plus piece-square tables ("PST").
#[derive(Copy, Clone, Debug, Default)]
pub struct PstEval;

impl PstEval {
    pub fn new() -> PstEval {
        PstEval
    }
}

impl Evaluator for PstEval {
    fn evaluate(&mut self, pos: &Position) -> i32 {
        let mut mg = 0;
        let mut eg = 0;
        let mut phase = 0;

        for color in [Color::White, Color::Black] {
            let sign = if color == Color::White { 1 } else { -1 };
            for pt in PieceType::ALL {
                let mut pieces = pos.pieces(color, pt);
                phase += PHASE_WEIGHT[pt.idx()] * pieces.count_ones() as i32;
                while pieces != 0 {
                    let sq = pop_lsb(&mut pieces) as usize;
                    mg += sign * MG_TABLE[color.idx()][pt.idx()][sq];
                    eg += sign * EG_TABLE[color.idx()][pt.idx()][sq];
                }
            }
        }

        // Blend the two scores: with all the pieces on, use the middlegame
        // score; as pieces come off, slide smoothly towards the endgame score.
        let phase = phase.min(MAX_PHASE);
        let white_score = (mg * phase + eg * (MAX_PHASE - phase)) / MAX_PHASE;

        if pos.side_to_move() == Color::White {
            white_score
        } else {
            -white_score
        }
    }

    fn name(&self) -> &'static str {
        "material + piece-square tables"
    }
}

/// Whichever evaluation is in use, chosen while the program runs.
///
/// The search is compiled for one kind of evaluator, so that asking for a
/// score is as fast as it can be. `AnyEval` is that one kind for the Tal
/// program: a thin wrapper that hands every request to the evaluation inside.
#[derive(Clone, Debug)]
pub enum AnyEval {
    /// The hand-typed numbers in this file.
    Pst(PstEval),
    /// A trained network. `Box` means it lives in its own piece of memory and
    /// only its address is kept here, because it is so much bigger than the
    /// other choice.
    Net(Box<NetEval>),
}

impl AnyEval {
    /// The same evaluation, remembering nothing about positions scored so far.
    pub fn fresh(&self) -> AnyEval {
        match self {
            AnyEval::Pst(eval) => AnyEval::Pst(*eval),
            AnyEval::Net(eval) => AnyEval::Net(Box::new(eval.fresh())),
        }
    }
}

/// The hand-typed evaluation, so nothing changes unless a network is asked for.
impl Default for AnyEval {
    fn default() -> AnyEval {
        AnyEval::Pst(PstEval::new())
    }
}

impl Evaluator for AnyEval {
    #[inline]
    fn evaluate(&mut self, pos: &Position) -> i32 {
        match self {
            AnyEval::Pst(eval) => eval.evaluate(pos),
            AnyEval::Net(eval) => eval.evaluate(pos),
        }
    }

    fn name(&self) -> &'static str {
        match self {
            AnyEval::Pst(eval) => eval.name(),
            AnyEval::Net(eval) => eval.name(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nnue::{Network, EVAL_LIMIT};

    fn eval(fen: &str) -> i32 {
        PstEval::new().evaluate(&Position::from_fen(fen).unwrap())
    }

    #[test]
    fn start_position_is_level() {
        assert_eq!(eval(crate::position::START_FEN), 0);
    }

    #[test]
    fn being_a_queen_up_is_good_for_whoever_has_it() {
        // White has an extra queen. Good for White to move, bad for Black to move.
        assert!(eval("4k3/8/8/8/8/8/8/3QK3 w - - 0 1") > 800);
        assert!(eval("4k3/8/8/8/8/8/8/3QK3 b - - 0 1") < -800);
    }

    #[test]
    fn mirrored_positions_score_the_same() {
        // Each pair is the same position with colours swapped and the board
        // flipped. The side to move should see exactly the same score.
        let pairs = [
            (
                "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3",
                "rnbqkb1r/pppp1ppp/5n2/4p3/4P3/2N5/PPPP1PPP/R1BQKBNR b KQkq - 2 3",
            ),
            (
                "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
                "8/4p1p1/8/1r3P1K/kp5R/3P4/2P5/8 b - - 0 1",
            ),
        ];
        for (a, b) in pairs {
            assert_eq!(eval(a), eval(b), "{a} vs {b}");
        }
    }

    #[test]
    fn castled_king_is_preferred_in_the_middlegame() {
        let castled = eval("r1bq1rk1/pppp1ppp/2n2n2/2b1p3/2B1P3/2N2N2/PPPP1PPP/R1BQ1RK1 w - - 0 1");
        let uncastled = eval("r1bq1rk1/pppp1ppp/2n2n2/2b1p3/2B1P3/2N2N2/PPPP1PPP/R1BQK2R w KQ - 0 1");
        assert!(castled > uncastled);
    }

    #[test]
    fn any_eval_is_the_hand_typed_evaluation_unless_told_otherwise() {
        let mut any = AnyEval::default();
        assert!(matches!(any, AnyEval::Pst(_)));
        assert_eq!(any.name(), PstEval::new().name());
        for fen in [
            crate::position::START_FEN,
            "4k3/8/8/8/8/8/8/3QK3 b - - 0 1",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        ] {
            assert_eq!(any.evaluate(&Position::from_fen(fen).unwrap()), eval(fen), "{fen}");
        }
    }

    #[test]
    fn any_eval_with_a_network_gives_the_network_s_score() {
        // Two networks that cannot be mistaken for the hand-typed evaluation
        // or for each other: whatever the position, one says +123 centipawns
        // and the other hits the limit. (123 centipawns = 123 x 255 x 64 / 400
        // = 5018.4 in the network's own units; 5019 is the first whole number
        // that comes out as 123.)
        for (output_bias, expected) in [(5_019, 123), (i32::MIN, -EVAL_LIMIT)] {
            let mut net = Network::zeroed();
            net.output_bias = output_bias;
            let mut any = AnyEval::Net(Box::new(NetEval::new(net).unwrap()));
            assert_eq!(any.name(), "neural network");
            assert_eq!(any.evaluate(&Position::startpos()), expected);
            assert_eq!(any.fresh().evaluate(&Position::startpos()), expected);
        }
    }

    #[test]
    fn a_fresh_evaluation_starts_with_an_empty_memory() {
        let mut any = AnyEval::Net(Box::new(NetEval::new(Network::zeroed()).unwrap()));
        any.evaluate(&Position::startpos());
        let AnyEval::Net(used) = &any else { panic!("this is a network") };
        assert_eq!(used.workload().recounts, 1);
        let AnyEval::Net(fresh) = any.fresh() else { panic!("still a network") };
        assert_eq!(fresh.workload(), Default::default());
        assert_eq!(fresh.network(), used.network());
    }
}
