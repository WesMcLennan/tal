//! The network in decimal numbers: working out a score, how wrong the score
//! is, and which way every weight should move to make it less wrong.
//!
//! The engine uses a rounded, whole-number copy of the network
//! (`tal_core::nnue`). Training needs decimals, because it makes very many
//! very small changes that rounding would swallow.
//!
//! # The three steps for one training example
//!
//! 1. **Forwards.** Work out the network's answer for the position.
//! 2. **Loss.** Compare it with the teacher's answer. The **loss** is a
//!    number that says how wrong the network was: 0 is perfect.
//! 3. **Backwards.** For every weight, work out the **slope** of the loss:
//!    how fast the loss would go up if this weight went up a little. A
//!    positive slope means "make this weight smaller", a negative one "make
//!    it bigger". The list of all the slopes is called the **gradient**.
//!    Working from the answer back towards the inputs lets each step reuse
//!    the one before. This is the published method called backpropagation; it
//!    is the chain rule from school maths, applied over and over.
//!
//! The formulas are in `docs/phase2-design.md`: 3.3 (forwards), 6.1 (loss)
//! and 6.2 (backwards).
//!
//! # Two sizes of decimal, two sizes of network
//!
//! The code is written once for any kind of decimal (`R`) and any number of
//! running totals (`H`). Training uses 32-bit decimals, which are fast, and
//! 128 totals. The tests run the very same code with 64-bit decimals, which
//! are precise enough to compare the slopes with measured ones, on a network
//! with 16 totals.

use std::fmt::Debug;
use std::ops::{Add, AddAssign, Mul};

use tal_core::nnue::{feature_index, INPUTS, MAX_PIECES, SCALE};
use tal_data::record::{Record, RESULT_UNKNOWN};

use crate::maths::sigmoid;

/// The two points of view. The network keeps one set of running totals for
/// the side to move ("us") and one for the other side ("them").
pub const US: usize = 0;
pub const THEM: usize = 1;

/// The sum in `forward` is split into this many separate sums, which are
/// added together at the end. The processor can then work on several at once.
/// The number of totals `H` has to be a multiple of it.
pub const LANES: usize = 16;

/// A kind of decimal number: `f32` (about 7 digits) or `f64` (about 16).
pub trait Real:
    Copy
    + Debug
    + PartialEq
    + PartialOrd
    + Add<Output = Self>
    + Mul<Output = Self>
    + AddAssign
    + Send
    + Sync
    + 'static
{
    const ZERO: Self;
    const ONE: Self;
    fn from_f64(x: f64) -> Self;
    fn to_f64(self) -> f64;
}

impl Real for f32 {
    const ZERO: f32 = 0.0;
    const ONE: f32 = 1.0;
    fn from_f64(x: f64) -> f32 {
        x as f32
    }
    fn to_f64(self) -> f64 {
        f64::from(self)
    }
}

impl Real for f64 {
    const ZERO: f64 = 0.0;
    const ONE: f64 = 1.0;
    fn from_f64(x: f64) -> f64 {
        x
    }
    fn to_f64(self) -> f64 {
        self
    }
}

/// One number for every weight of the network.
///
/// The same shape is used for the weights themselves, for the gradient (one
/// slope per weight) and for the optimiser's notes (see `optimizer`). The
/// names are the ones used in the design document.
#[derive(Clone, Debug, PartialEq)]
pub struct Params<R, const H: usize> {
    /// `W1`: one row of `H` numbers for each of the 768 inputs.
    pub w1: Vec<[R; H]>,
    /// `b1`: what each running total starts from.
    pub b1: [R; H],
    /// `W2`: the output weights, `[US]` for the side to move's totals and
    /// `[THEM]` for the other side's.
    pub w2: [[R; H]; 2],
    /// `b2`: added to the output at the end.
    pub b2: R,
}

impl<R: Real, const H: usize> Params<R, H> {
    /// How many numbers there are in total. With 128 totals: 98,689.
    pub const COUNT: usize = INPUTS * H + H + 2 * H + 1;

    pub fn zeros() -> Params<R, H> {
        Params {
            w1: vec![[R::ZERO; H]; INPUTS],
            b1: [R::ZERO; H],
            w2: [[R::ZERO; H]; 2],
            b2: R::ZERO,
        }
    }

    /// All the numbers as four plain lists, always in the order `W1`, `b1`,
    /// `W2`, `b2`. Handy for anything that treats every weight the same way.
    pub fn sections(&self) -> [&[R]; 4] {
        [
            self.w1.as_flattened(),
            &self.b1,
            self.w2.as_flattened(),
            std::slice::from_ref(&self.b2),
        ]
    }

    /// The same four lists, for changing the numbers.
    pub fn sections_mut(&mut self) -> [&mut [R]; 4] {
        [
            self.w1.as_flattened_mut(),
            &mut self.b1,
            self.w2.as_flattened_mut(),
            std::slice::from_mut(&mut self.b2),
        ]
    }

    /// Sets every number to zero, reusing the memory.
    pub fn clear(&mut self) {
        for section in self.sections_mut() {
            section.fill(R::ZERO);
        }
    }

    /// Adds another set of numbers to this one, each to its counterpart.
    pub fn add(&mut self, other: &Params<R, H>) {
        for (mine, theirs) in self.sections_mut().into_iter().zip(other.sections()) {
            for (a, b) in mine.iter_mut().zip(theirs) {
                *a += *b;
            }
        }
    }

    /// Multiplies every number by the same factor.
    pub fn scale(&mut self, factor: R) {
        for section in self.sections_mut() {
            for x in section {
                *x = *x * factor;
            }
        }
    }

    /// False if any number has become infinite or "not a number", which only
    /// happens when something has gone badly wrong.
    pub fn all_finite(&self) -> bool {
        self.sections()
            .into_iter()
            .all(|section| section.iter().all(|x| x.to_f64().is_finite()))
    }

    /// The running totals for one point of view: the starting values plus one
    /// row for every input that is on. The inputs that are off add nothing,
    /// so they are never looked at.
    fn totals(&self, inputs_on: &[u16]) -> [R; H] {
        let mut acc = self.b1;
        for input in inputs_on {
            let row = &self.w1[usize::from(*input)];
            for (total, weight) in acc.iter_mut().zip(row) {
                *total += *weight;
            }
        }
        acc
    }

    /// Step 1: works out the network's answer (design 3.3).
    pub fn forward(&self, inputs: &Inputs) -> Answer<R, H> {
        const { assert!(H.is_multiple_of(LANES), "H must be a multiple of LANES") }
        let totals = [self.totals(inputs.seen_by(US)), self.totals(inputs.seen_by(THEM))];
        let mut out = self.b2;
        for half in [US, THEM] {
            let (acc, _) = totals[half].as_chunks::<LANES>();
            let (weights, _) = self.w2[half].as_chunks::<LANES>();
            let mut sums = [R::ZERO; LANES];
            for (acc, weights) in acc.iter().zip(weights) {
                for lane in 0..LANES {
                    let a = clip(acc[lane]);
                    sums[lane] += weights[lane] * (a * a);
                }
            }
            for sum in sums {
                out += sum;
            }
        }
        Answer { totals, out }
    }

    /// The network's score in centipawns, from the side to move's point of
    /// view.
    pub fn centipawns(&self, inputs: &Inputs) -> f64 {
        self.forward(inputs).out.to_f64() * f64::from(SCALE)
    }

    /// Steps 1 to 3 for one example: works out the answer, compares it with
    /// `target`, **adds** the slope of the loss for every weight to
    /// `gradient`, and returns the loss (design 6.1 and 6.2).
    pub fn add_gradient(&self, inputs: &Inputs, target: f64, gradient: &mut Params<R, H>) -> f64 {
        let answer = self.forward(inputs);
        let (loss, slope_of_out) = loss_and_slope(answer.out.to_f64(), target);
        let d_out = R::from_f64(slope_of_out);

        gradient.b2 += d_out;
        for half in [US, THEM] {
            // d_acc: how fast the loss goes up when a running total goes up.
            let mut d_acc = [R::ZERO; H];
            let weights = &self.w2[half];
            let d_weights = &mut gradient.w2[half];
            for i in 0..H {
                let acc = answer.totals[half][i];
                let a = clip(acc);
                d_weights[i] += d_out * (a * a);
                // The slope of a*a is 2*a. A total outside 0..1 is clipped,
                // so nudging it changes nothing: slope 0.
                let slope = d_out * weights[i] * (a + a);
                d_acc[i] = if acc > R::ZERO && acc < R::ONE { slope } else { R::ZERO };
            }

            // A running total is the plain sum of its starting value and the
            // rows that are on, so each of them gets the total's slope.
            for (d_bias, d) in gradient.b1.iter_mut().zip(&d_acc) {
                *d_bias += *d;
            }
            for input in inputs.seen_by(half) {
                let d_row = &mut gradient.w1[usize::from(*input)];
                for (d_weight, d) in d_row.iter_mut().zip(&d_acc) {
                    *d_weight += *d;
                }
            }
        }
        loss
    }
}

/// What `forward` worked out for one position.
pub struct Answer<R, const H: usize> {
    /// The running totals, `[US]` and `[THEM]`, before clipping.
    pub totals: [[R; H]; 2],
    /// The network's raw output. Multiplied by 400 it is centipawns.
    pub out: R,
}

/// Cuts a running total off at 0 and 1.
///
/// Written as two comparisons on purpose. The usual `max` and `min` would
/// turn "not a number" (the result of a broken sum) into an innocent 0. Here
/// it stays visible and stops the run.
#[inline(always)]
fn clip<R: Real>(x: R) -> R {
    let x = if x < R::ZERO { R::ZERO } else { x };
    if x > R::ONE {
        R::ONE
    } else {
        x
    }
}

/// How wrong the network's raw output is, and how fast that changes when the
/// output goes up (design 6.1 and the first line of 6.2).
///
/// The output is first turned into an expected result `p` between 0 and 1.
/// The loss is the squared difference between `p` and the target. Squaring
/// makes every miss positive and big misses count extra.
pub fn loss_and_slope(out: f64, target: f64) -> (f64, f64) {
    let p = sigmoid(out);
    let miss = p - target;
    // The slope of miss*miss is 2*miss, and the slope of the sigmoid is
    // p*(1-p).
    (miss * miss, 2.0 * miss * p * (1.0 - p))
}

/// The answer the network should give for a training example: the expected
/// result for the side to move, between 0 (lost) and 1 (won).
///
/// `lambda` mixes two sources: 1 means only the teacher's score, 0 means only
/// how the game ended. If the ending is unknown, the score is all there is,
/// so it is used alone whatever `lambda` says.
pub fn target(record: &Record, lambda: f64) -> f64 {
    let from_score = sigmoid(f64::from(record.score) / f64::from(SCALE));
    if record.result == RESULT_UNKNOWN {
        return from_score;
    }
    // Loss, draw and win are stored as 0, 1 and 2, so half of that is 0, 0.5
    // or 1.
    let from_result = f64::from(record.result) / 2.0;
    lambda * from_score + (1.0 - lambda) * from_result
}

/// Which of the 768 inputs are on for one position, seen from both sides.
///
/// Every piece switches on exactly one input in each view, so there are at
/// most 32 per view. Only their numbers are kept, not 768 zeros and ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inputs {
    on: [[u16; MAX_PIECES]; 2],
    count: usize,
}

impl Inputs {
    /// Lists the inputs for a position. The numbering comes from the engine's
    /// own `feature_index`, so the engine and the trainer cannot disagree.
    pub fn from_record(record: &Record) -> Inputs {
        let us = record.side_to_move();
        let them = us.flip();
        let mut inputs = Inputs { on: [[0; MAX_PIECES]; 2], count: 0 };
        record.for_each_piece(|color, pt, sq| {
            inputs.on[US][inputs.count] = feature_index(us, color, pt, sq) as u16;
            inputs.on[THEM][inputs.count] = feature_index(them, color, pt, sq) as u16;
            inputs.count += 1;
        });
        inputs
    }

    /// The inputs that are on in one view, `US` or `THEM`.
    pub fn seen_by(&self, half: usize) -> &[u16] {
        &self.on[half][..self.count]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::position::Position;
    use tal_core::types::{Color, PieceType};
    use tal_data::record::{RESULT_DRAW, RESULT_LOSS, RESULT_WIN};

    fn record(fen: &str, score: i32, result: u8) -> Record {
        Record::from_position(&Position::from_fen(fen).unwrap(), score, result, 0, 0).unwrap()
    }

    #[test]
    fn the_network_has_the_size_the_plan_says() {
        assert_eq!(Params::<f32, 128>::COUNT, 98_689);
        let total: usize = Params::<f32, 128>::zeros().sections().iter().map(|s| s.len()).sum();
        assert_eq!(total, 98_689);
    }

    #[test]
    fn a_hand_worked_position_gives_the_hand_worked_score() {
        // White: king e1 (square 4), pawn e2 (square 12). Black: king e8
        // (square 60). White to move, so "us" is White.
        //
        // Total 0, us:   0.1 (start) + 0.4 (own pawn on e2)          = 0.5
        // Total 0, them: 0.1 (start) + 0.2 (enemy pawn, for Black it
        //                stands on e7, square 52)                    = 0.3
        // out = 0.05 + 2.0 * 0.5^2 - 1.0 * 0.3^2 = 0.05 + 0.5 - 0.09 = 0.46
        // score = 0.46 * 400 = 184 centipawns.
        let mut net = Params::<f64, 16>::zeros();
        net.b1[0] = 0.1;
        net.w1[12][0] = 0.4; // own pawn, e2: 0*384 + 0*64 + 12
        net.w1[384 + 52][0] = 0.2; // enemy pawn, e7: 1*384 + 0*64 + 52
        net.w2[US][0] = 2.0;
        net.w2[THEM][0] = -1.0;
        net.b2 = 0.05;
        let board = record("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1", 0, RESULT_UNKNOWN);
        let inputs = Inputs::from_record(&board);
        assert!((net.centipawns(&inputs) - 184.0).abs() < 1e-9);

        // Black to move: the two totals swap places.
        // out = 0.05 + 2.0 * 0.3^2 - 1.0 * 0.5^2 = 0.05 + 0.18 - 0.25 = -0.02
        let board = record("4k3/8/8/8/8/8/4P3/4K3 b - - 0 1", 0, RESULT_UNKNOWN);
        let inputs = Inputs::from_record(&board);
        assert!((net.centipawns(&inputs) + 8.0).abs() < 1e-9);
    }

    #[test]
    fn totals_are_clipped_at_both_ends_before_squaring() {
        let board = record("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1", 0, RESULT_UNKNOWN);
        let inputs = Inputs::from_record(&board);
        let score = |total: f64| {
            let mut net = Params::<f64, 16>::zeros();
            net.w1[12][3] = total;
            net.w2[US][3] = 1.0;
            net.forward(&inputs).out
        };
        assert_eq!(score(-0.5), 0.0);
        assert_eq!(score(0.5), 0.25);
        assert_eq!(score(1.0), 1.0);
        assert_eq!(score(7.0), 1.0);
        assert!(score(f64::NAN).is_nan(), "a broken sum must stay visible");
    }

    #[test]
    fn inputs_are_the_engine_s_own() {
        // Every position, both sides to move: the lists must hold exactly the
        // inputs found by asking the board square by square.
        for fen in [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1",
            "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R b - - 0 17",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 60",
            "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 b - - 0 60",
        ] {
            let pos = Position::from_fen(fen).unwrap();
            let inputs = Inputs::from_record(&record(fen, 0, RESULT_UNKNOWN));
            for (half, view) in [(US, pos.side_to_move()), (THEM, pos.side_to_move().flip())] {
                let mut expected: Vec<u16> = Vec::new();
                for color in [Color::White, Color::Black] {
                    for pt in PieceType::ALL {
                        for sq in 0..64u8 {
                            if pos.piece_on(sq) == Some((color, pt)) {
                                expected.push(feature_index(view, color, pt, sq) as u16);
                            }
                        }
                    }
                }
                let mut found = inputs.seen_by(half).to_vec();
                expected.sort_unstable();
                found.sort_unstable();
                assert_eq!(found, expected, "{fen}, half {half}");
            }
        }
    }

    #[test]
    fn a_full_board_fits() {
        let full = record("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b - - 0 1", 0, RESULT_UNKNOWN);
        assert_eq!(Inputs::from_record(&full).seen_by(US).len(), MAX_PIECES);
    }

    #[test]
    fn the_loss_and_its_slope_have_the_values_worked_out_by_hand() {
        // An output of 0 means p = 0.5. Against a target of 0.75 the miss is
        // -0.25, the loss 0.0625 and the slope 2 * -0.25 * 0.5 * 0.5 = -0.125.
        let (loss, slope) = loss_and_slope(0.0, 0.75);
        assert_eq!(loss, 0.0625);
        assert_eq!(slope, -0.125);
        // An output of ln 3 means p = 0.75: a perfect answer.
        let (loss, slope) = loss_and_slope(3.0f64.ln(), 0.75);
        assert!(loss < 1e-30 && slope.abs() < 1e-15);
    }

    #[test]
    fn the_target_mixes_score_and_result_as_the_design_says() {
        let fen = "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1";
        // A score of 0 is worth 0.5.
        assert_eq!(target(&record(fen, 0, RESULT_UNKNOWN), 1.0), 0.5);
        // +400 centipawns: 1 / (1 + 1/e) = 0.7310585786...
        assert!((target(&record(fen, 400, RESULT_UNKNOWN), 1.0) - 0.731_058_578_630_004_9).abs() < 1e-14);
        assert!((target(&record(fen, -400, RESULT_UNKNOWN), 1.0) - 0.268_941_421_369_995_1).abs() < 1e-14);

        // lambda 0.75 and a score of 0: 0.75 * 0.5 + 0.25 * result.
        assert_eq!(target(&record(fen, 0, RESULT_WIN), 0.75), 0.625);
        assert_eq!(target(&record(fen, 0, RESULT_DRAW), 0.75), 0.5);
        assert_eq!(target(&record(fen, 0, RESULT_LOSS), 0.75), 0.375);
        // lambda 0: only the result counts.
        assert_eq!(target(&record(fen, 1000, RESULT_LOSS), 0.0), 0.0);
        assert_eq!(target(&record(fen, -1000, RESULT_WIN), 0.0), 1.0);
        // lambda 1: the result plays no part.
        assert_eq!(target(&record(fen, 0, RESULT_WIN), 1.0), 0.5);
        // Result unknown: the score alone, whatever lambda is.
        assert_eq!(target(&record(fen, 0, RESULT_UNKNOWN), 0.0), 0.5);
        assert_eq!(
            target(&record(fen, 400, RESULT_UNKNOWN), 0.25),
            target(&record(fen, 400, RESULT_UNKNOWN), 1.0)
        );
    }

    #[test]
    fn clearing_adding_and_scaling_reach_every_number() {
        let mut one = Params::<f64, 16>::zeros();
        for section in one.sections_mut() {
            section.fill(1.0);
        }
        let mut sum = one.clone();
        sum.add(&one);
        sum.scale(1.5);
        for section in sum.sections() {
            assert!(section.iter().all(|x| *x == 3.0));
        }
        assert!(sum.all_finite());
        for section in 0..4 {
            let mut broken = sum.clone();
            *broken.sections_mut()[section].last_mut().unwrap() = f64::NAN;
            assert!(!broken.all_finite(), "section {section} is not looked at");
        }
        sum.clear();
        assert_eq!(sum, Params::zeros());
    }
}
