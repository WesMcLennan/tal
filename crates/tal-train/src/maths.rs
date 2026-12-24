//! Two functions from school maths, worked out so that every computer gets
//! exactly the same digits.
//!
//! A computer rounds the result of every sum. For `+`, `-`, `*`, `/` and
//! square roots there is one official way to round, so the answer is the same
//! everywhere. The standard library's `exp` and `sin` come with no such
//! promise: their last digit may differ between computers, and even between
//! versions of Rust.
//!
//! One wrong last digit does no harm by itself. But training feeds each
//! result into the next step, tens of thousands of times, so a tiny
//! difference at the start gives a different network at the end. Then "same
//! data, same seed, same file" would no longer be true. So the trainer uses
//! its own versions, built from nothing but `+ - * /`.

use std::f64::consts::{FRAC_PI_2, LN_2};

/// How many terms of the series for `exp` are added up. Each term is smaller
/// than the one before; the first one left out is below 0.000000000000000005.
pub const EXP_TERMS: usize = 14;

/// 1, 1/1, 1/(1x2), 1/(1x2x3), ...: the factors in the series for `exp`.
const EXP_FACTORS: [f64; EXP_TERMS] = {
    let mut factors = [1.0; EXP_TERMS];
    let mut k = 1;
    while k < EXP_TERMS {
        factors[k] = factors[k - 1] / k as f64;
        k += 1;
    }
    factors
};

/// `e` (about 2.718) to the power `x`.
///
/// Inputs beyond 700 either way are treated as 700, because the true answer
/// would soon be too large or too small for a 64-bit decimal.
pub fn exp(x: f64) -> f64 {
    let x = x.clamp(-700.0, 700.0);
    // The series below works best for small numbers. So split off a whole
    // number of doublings first: e^x = 2^doublings * e^rest, where `rest` is
    // between -0.35 and 0.35.
    let doublings = (x / LN_2).round();
    let rest = x - doublings * LN_2;
    // The series: 1 + rest + rest^2 / 2 + rest^3 / 6 + ...
    let mut sum = 0.0;
    for factor in EXP_FACTORS.iter().rev() {
        sum = sum * rest + factor;
    }
    // A 64-bit decimal stores its power of two in its own group of bits, so
    // 2^doublings can be written down directly.
    let two_to_the_doublings = f64::from_bits(((doublings as i64 + 1023) as u64) << 52);
    sum * two_to_the_doublings
}

/// The sigmoid: an S-shaped curve that squeezes any number into 0..1.
///
/// The trainer uses it to turn a score into an expected result: 0 for a lost
/// game, 0.5 for an even one, 1 for a won one. A score of +4 pawns gives
/// 0.73, and +20 pawns gives 0.993. So being wrong about "much better or very
/// much better?" costs little, and being wrong about "better or worse?" costs
/// a lot.
pub fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + exp(-x))
}

/// A smooth slide from 1 down to 0 as `x` goes from 0 to 1, shaped like half
/// a wave: slow at first, fastest in the middle, slow again at the end.
/// As a formula: `(1 + cos(pi * x)) / 2`.
pub fn cosine_slide(x: f64) -> f64 {
    // The same thing written another way: 1 - sin(pi/2 * x)^2.
    let angle = FRAC_PI_2 * x;
    // The series for the sine: a - a^3/3! + a^5/5! - a^7/7! + ...
    let mut term = angle;
    let mut sine = angle;
    for k in 1..=13 {
        let n = f64::from(2 * k);
        term = -term * angle * angle / (n * (n + 1.0));
        sine += term;
    }
    1.0 - sine * sine
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_matches_the_standard_library() {
        // The standard library may differ in the last digit or two, not more.
        let mut x = -30.0;
        while x <= 30.0 {
            let (ours, theirs) = (exp(x), f64::exp(x));
            assert!((ours / theirs - 1.0).abs() < 1e-14, "exp({x}): {ours} against {theirs}");
            x += 0.0137;
        }
        for x in [-690.0, -300.5, 300.5, 690.0] {
            assert!((exp(x) / f64::exp(x) - 1.0).abs() < 1e-12, "exp({x})");
        }
        assert_eq!(exp(0.0), 1.0);
    }

    #[test]
    fn exp_copes_with_extreme_input() {
        assert!(exp(1e300).is_finite());
        assert!(exp(-1e300) >= 0.0 && exp(-1e300) < 1e-300);
        // "Not a number" must stay visible, not turn into a normal value.
        assert!(exp(f64::NAN).is_nan());
        assert!(sigmoid(f64::NAN).is_nan());
    }

    #[test]
    fn sigmoid_has_the_values_worked_out_by_hand() {
        assert_eq!(sigmoid(0.0), 0.5);
        // 1 / (1 + 1/3) = 0.75, and exp(-ln 3) = 1/3.
        assert!((sigmoid(3.0f64.ln()) - 0.75).abs() < 1e-15);
        assert!((sigmoid(-(3.0f64.ln())) - 0.25).abs() < 1e-15);
        // The two sides always add up to 1.
        for x in [0.1, 1.0, 5.0, 20.0] {
            assert!((sigmoid(x) + sigmoid(-x) - 1.0).abs() < 1e-15);
        }
        // The extremes.
        assert_eq!(sigmoid(1000.0), 1.0);
        assert!(sigmoid(-1000.0) < 1e-300);
    }

    #[test]
    fn the_cosine_slide_matches_the_formula() {
        for i in 0..=1000 {
            let x = f64::from(i) / 1000.0;
            let theirs = (1.0 + (std::f64::consts::PI * x).cos()) / 2.0;
            assert!((cosine_slide(x) - theirs).abs() < 1e-14, "at {x}");
        }
        assert_eq!(cosine_slide(0.0), 1.0);
        assert!((cosine_slide(0.5) - 0.5).abs() < 1e-15);
        assert!(cosine_slide(1.0).abs() < 1e-15);
    }
}
