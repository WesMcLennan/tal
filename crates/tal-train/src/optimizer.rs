//! The optimiser: turning slopes into changes to the weights.
//!
//! The backward pass says in which direction each weight should move. The
//! optimiser decides how far. This one is AdamW, a published method (Adam by
//! Kingma and Ba, 2014; the W variant by Loshchilov and Hutter, 2017). For
//! every weight it keeps two notes:
//!
//! * the **recent average slope**. The slope from one batch is noisy; the
//!   average shows which way things have really been pointing.
//! * the **recent average squared slope**, which says how big this weight's
//!   slopes usually are. Dividing by its square root makes all weights move
//!   at a similar pace. Without it, a weight that is rarely used ("own queen
//!   on a8") would hardly ever move.
//!
//! On top of that, **weight decay** (the W) pulls every weight a tiny bit
//! towards zero at each step, so weights that are of no use fade away.
//!
//! The settings are in `docs/phase2-design.md`, section 6.3.

use crate::maths::cosine_slide;
use crate::network::Params;

/// How much of the old average slope is kept at each step.
pub const BETA1: f64 = 0.9;
/// How much of the old average squared slope is kept at each step.
pub const BETA2: f64 = 0.999;
/// Added below the division line, so that it never divides by zero.
pub const EPSILON: f32 = 1e-8;

/// `W1`, `b1` and `W2` are kept between minus and plus this number, so that
/// the engine's 16-bit arithmetic can never overflow (design 3.6).
pub const WEIGHT_LIMIT: f32 = 1.98;

/// Which of the four groups `W1`, `b1`, `W2`, `b2` are kept within the limit.
/// `b2` is stored in 32 bits and needs none.
pub const LIMITED: [bool; 4] = [true, true, true, false];

/// The optimiser's notes for a whole network.
#[derive(Clone, Debug, PartialEq)]
pub struct AdamW<const H: usize> {
    /// The recent average slope of every weight ("m" in the papers).
    pub average: Params<f32, H>,
    /// The recent average squared slope of every weight ("v" in the papers).
    pub average_square: Params<f32, H>,
    /// `BETA1` and `BETA2` multiplied by themselves once per step so far.
    /// Needed for the correction described in `step`.
    pub beta1_power: f64,
    pub beta2_power: f64,
}

impl<const H: usize> AdamW<H> {
    /// Notes for a network that has not been trained yet.
    pub fn new() -> AdamW<H> {
        AdamW {
            average: Params::zeros(),
            average_square: Params::zeros(),
            beta1_power: 1.0,
            beta2_power: 1.0,
        }
    }

    /// Changes every weight once.
    ///
    /// `gradient` holds the slopes averaged over the batch. `rate` is the
    /// learning rate: roughly how far a weight moves when its slopes all
    /// agree. `decay` is the weight decay.
    pub fn step(&mut self, weights: &mut Params<f32, H>, gradient: &Params<f32, H>, rate: f64, decay: f64) {
        // Both averages start from 0, so at first they are too small. After
        // one step the average slope is only a tenth of the real slope.
        // Dividing by (1 - beta^steps) corrects exactly for that.
        self.beta1_power *= BETA1;
        self.beta2_power *= BETA2;
        let average_fix = (1.0 / (1.0 - self.beta1_power)) as f32;
        let square_fix = (1.0 / (1.0 - self.beta2_power)) as f32;

        let (keep1, add1) = (BETA1 as f32, (1.0 - BETA1) as f32);
        let (keep2, add2) = (BETA2 as f32, (1.0 - BETA2) as f32);
        let shrink = (rate * decay) as f32;
        let rate = rate as f32;

        let groups = weights
            .sections_mut()
            .into_iter()
            .zip(gradient.sections())
            .zip(self.average.sections_mut())
            .zip(self.average_square.sections_mut())
            .zip(LIMITED);
        for ((((weights, slopes), averages), squares), limited) in groups {
            let limit = if limited { WEIGHT_LIMIT } else { f32::INFINITY };
            for (((w, slope), average), square) in weights.iter_mut().zip(slopes).zip(averages).zip(squares) {
                *average = keep1 * *average + add1 * slope;
                *square = keep2 * *square + add2 * (slope * slope);
                let usual_size = (*square * square_fix).sqrt();
                let change = rate * (*average * average_fix) / (usual_size + EPSILON);
                // `clamp` passes "not a number" through, so a broken sum
                // stays visible here too.
                *w = (*w - shrink * *w - change).clamp(-limit, limit);
            }
        }
    }
}

impl<const H: usize> Default for AdamW<H> {
    fn default() -> Self {
        AdamW::new()
    }
}

/// The learning rate for step number `step` (counted from 0) out of `steps`.
///
/// Big steps first, to get into the right area quickly, then smaller and
/// smaller ones to settle down. The curve is half a cosine wave (published as
/// "cosine annealing" by Loshchilov and Hutter, 2016). The first step uses
/// exactly `first`, the last one `last`.
pub fn learning_rate(step: u64, steps: u64, first: f64, last: f64) -> f64 {
    assert!(step < steps, "step {step} is past the end of the {steps}-step schedule");
    if steps == 1 {
        return first;
    }
    let how_far = step as f64 / (steps - 1) as f64;
    last + (first - last) * cosine_slide(how_far)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs AdamW on a single weight and returns it after every step. All
    /// other weights have slope 0. Every group has its turn at holding the
    /// weight, and all of them must give the same numbers.
    fn follow(start: f32, slopes: &[f32], rates: &[f64], decay: f64) -> Vec<f32> {
        let mut results: Vec<Vec<f32>> = Vec::new();
        for section in 0..4 {
            let mut weights = Params::<f32, 16>::zeros();
            weights.sections_mut()[section][0] = start;
            let mut optimizer = AdamW::<16>::new();
            let mut seen = Vec::new();
            for (slope, rate) in slopes.iter().zip(rates) {
                let mut gradient = Params::<f32, 16>::zeros();
                gradient.sections_mut()[section][0] = *slope;
                optimizer.step(&mut weights, &gradient, *rate, decay);
                seen.push(weights.sections()[section][0]);
            }
            // Nothing else may have moved.
            weights.sections_mut()[section][0] = 0.0;
            assert_eq!(weights, Params::zeros());
            results.push(seen);
        }
        assert!(results.windows(2).all(|pair| pair[0] == pair[1]));
        results.swap_remove(0)
    }

    fn assert_close(found: &[f32], expected: &[f64]) {
        assert_eq!(found.len(), expected.len());
        for (f, e) in found.iter().zip(expected) {
            assert!((f64::from(*f) - e).abs() < 3e-7, "{found:?} against {expected:?}");
        }
    }

    #[test]
    fn steps_match_values_worked_out_separately() {
        // The expected numbers come from a separate program with 40-digit
        // arithmetic, written straight from the published formulas.
        assert_close(
            &follow(0.5, &[0.5, -0.25, 0.1], &[0.1, 0.1, 0.1], 0.01),
            &[0.399_500_002_000, 0.372_466_798_706, 0.340_569_976_225],
        );
        assert_close(
            &follow(-1.2, &[0.001, 0.002, -0.004, 0.0], &[0.01, 0.02, 0.03, 0.04], 0.5),
            &[-1.203_999_900_001, -1.211_263_419_450, -1.187_280_656_474, -1.157_185_286_033],
        );
        // Without weight decay.
        assert_close(
            &follow(0.25, &[0.5, -0.25, 0.1], &[0.1, 0.1, 0.1], 0.0),
            &[0.150_000_002_000, 0.123_366_298_708, 0.091_841_943_026],
        );
    }

    #[test]
    fn the_first_step_moves_against_the_slope_by_the_learning_rate() {
        // Whatever the size of the slope, thanks to the division.
        for slope in [1e-4f32, 0.3, 50.0] {
            let up = follow(0.0, &[slope], &[0.01], 0.0)[0];
            let down = follow(0.0, &[-slope], &[0.01], 0.0)[0];
            assert!((up + 0.01).abs() < 2e-6 && (down - 0.01).abs() < 2e-6, "{slope}: {up} {down}");
        }
    }

    #[test]
    fn weights_stay_within_the_limit_except_the_last_one() {
        let mut weights = Params::<f32, 16>::zeros();
        let mut gradient = Params::<f32, 16>::zeros();
        for (w, g) in weights.sections_mut().into_iter().zip(gradient.sections_mut()) {
            w.fill(1.9);
            g.fill(-1.0); // pushes every weight up
            g[0] = 1.0; // except the first of each group (b2 has only this one)
        }
        *weights.sections_mut()[3].first_mut().unwrap() = -1.9;
        let mut optimizer = AdamW::<16>::new();
        for _ in 0..50 {
            optimizer.step(&mut weights, &gradient, 0.1, 0.0);
        }
        for section in 0..3 {
            let list = weights.sections()[section];
            assert_eq!(list[0], -WEIGHT_LIMIT, "section {section}");
            assert!(list[1..].iter().all(|w| *w == WEIGHT_LIMIT), "section {section}");
        }
        assert!(weights.b2 < -5.0, "b2 must be free to grow, it is {}", weights.b2);
    }

    #[test]
    fn a_broken_slope_is_not_hidden() {
        let mut weights = Params::<f32, 16>::zeros();
        let mut gradient = Params::<f32, 16>::zeros();
        gradient.b1[3] = f32::NAN;
        AdamW::<16>::new().step(&mut weights, &gradient, 0.001, 0.01);
        assert!(!weights.all_finite());
    }

    #[test]
    fn the_learning_rate_slides_from_first_to_last() {
        let rate = |step| learning_rate(step, 101, 0.001, 0.00001);
        assert_eq!(rate(0), 0.001);
        assert!((rate(100) - 0.00001).abs() < 1e-18);
        // Values from a separate calculation.
        assert!((rate(1) - 0.000_999_755_747_381_037_2).abs() < 1e-17);
        assert!((rate(25) - 0.000_855_017_856_687_341).abs() < 1e-17);
        assert!((rate(50) - 0.000_505).abs() < 1e-17);
        assert!((rate(75) - 0.000_154_982_143_312_659).abs() < 1e-17);
        assert!((0..100).all(|step| rate(step) > rate(step + 1)));
        assert_eq!(learning_rate(0, 1, 0.001, 0.00001), 0.001);
    }

    #[test]
    #[should_panic(expected = "past the end")]
    fn there_is_no_learning_rate_after_the_last_step() {
        learning_rate(5, 5, 0.001, 0.00001);
    }
}
