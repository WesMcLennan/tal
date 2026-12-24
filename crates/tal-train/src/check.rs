//! Does the engine give the same scores as the trainer?
//!
//! The network exists in two forms: decimals in the trainer, whole numbers in
//! the engine. If one of them had a bug, the network would look fine in
//! training and play badly, and nothing else would show why. So three ways
//! of scoring the same positions are compared:
//!
//! * **(a) trained**: the trainer's decimal arithmetic with the trained
//!   weights;
//! * **(b) rounded**: the same decimal arithmetic, but with the weights
//!   rounded for the engine and turned back into decimals;
//! * **(c) engine**: the engine's whole-number arithmetic on the exported
//!   file.
//!
//! (b) and (c) use the same network, so they must agree almost exactly. The
//! engine drops the fraction in two divisions, which costs less than 1.03
//! centipawns together. Any more is a bug in one of the two.
//!
//! (a) against (c) is the price of rounding. It is reported, not judged.

use std::ops::Range;

use tal_core::nnue::{Network, EVAL_LIMIT, HIDDEN, SCALE};
use tal_data::record::Record;

use crate::data::{DataFile, RawRecord};
use crate::export::{back_to_decimals, round_weights};
use crate::network::{loss_and_slope, target, Params};
use crate::parallel::in_order;
use crate::validation::{decimal_answer, engine_answer, PIECE};

/// The most that (b) and (c) may differ, in centipawns.
///
/// The engine's first division drops less than 1 from a number that is worth
/// 400 / 16320 centipawns, its second less than 1 centipawn: together below
/// 1.0246. The rest is room for the rounding of 32-bit decimals.
pub const MOST_ALLOWED: f64 = 1.1;

/// How far two ways of scoring are apart, in centipawns.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Difference {
    pub largest: f64,
    pub average: f64,
    /// The position with the largest difference, as FEN text.
    pub position: String,
}

/// The outcome of a check.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub examples: u64,
    pub trained_against_rounded: Difference,
    pub rounded_against_engine: Difference,
    pub trained_against_engine: Difference,
    /// The validation loss of each way of scoring.
    pub loss_trained: f64,
    pub loss_rounded: f64,
    pub loss_engine: f64,
}

impl Report {
    /// Says that the trainer and the engine agree, or complains if (b) and (c)
    /// are further apart than dropped fractions can explain. The good news is
    /// only ever printed from here, so it cannot appear without the check.
    pub fn verdict(&self) -> Result<&'static str, String> {
        let found = &self.rounded_against_engine;
        if found.largest <= MOST_ALLOWED {
            return Ok("The trainer and the engine agree.");
        }
        Err(format!(
            "the trainer and the engine disagree about the same network by up to {:.3} centipawns; \
             more than {MOST_ALLOWED} cannot be explained by dropped fractions. One of the two has a \
             bug. Do not use this network. Position: {}",
            found.largest, found.position
        ))
    }
}

/// The three pairs that are compared: numbers of the scores in `(a, b, c)`.
const PAIRS: [(usize, usize); 3] = [(0, 1), (1, 2), (0, 2)];

/// What one thread adds up over its piece of the examples.
#[derive(Clone, Copy, Default)]
struct Sums {
    losses: [f64; 3],
    difference: [f64; 3],
    largest: [f64; 3],
    /// Which example had the largest difference.
    at: [usize; 3],
}

/// Whether a difference beats the largest one so far. "Not a number", the
/// result of a broken sum, counts as the worst of all. An ordinary comparison
/// would pass over it in silence.
fn is_worse(difference: f64, largest: f64) -> bool {
    difference > largest || difference.is_nan()
}

/// Compares the three ways of scoring on a part of the data file.
///
/// `weights` are the trained ones, `network` is the exported file. It must be
/// the rounded copy of exactly these weights.
pub fn compare(
    weights: &Params<f32, HIDDEN>,
    network: &Network,
    data: &mut DataFile,
    range: Range<u64>,
    lambda: f64,
    threads: usize,
) -> Result<Report, String> {
    if round_weights(weights)? != *network {
        return Err("the network file was not made from this checkpoint: its numbers are not the \
                    rounded weights"
            .to_string());
    }
    let rounded = back_to_decimals(network);

    let limit = f64::from(EVAL_LIMIT);
    let examples = range.end - range.start;
    let mut total = Sums::default();
    let mut positions = [const { String::new() }; 3];
    data.for_each_chunk(range, |first, records| {
        let pieces: Vec<&[RawRecord]> = records.chunks(PIECE).collect();
        let results = in_order(threads, pieces, |records| {
            let mut sums = Sums::default();
            for (i, raw) in records.iter().enumerate() {
                let record = Record::from_bytes(raw)?;
                let answers = [
                    decimal_answer(weights, &record),
                    decimal_answer(&rounded, &record),
                    engine_answer(network, &record)?,
                ];
                let target = target(&record, lambda);
                for (sum, answer) in sums.losses.iter_mut().zip(answers) {
                    *sum += loss_and_slope(answer, target).0;
                }
                // The engine caps its scores, so the others are capped too.
                let scores = answers.map(|x| (x * f64::from(SCALE)).clamp(-limit, limit));
                for (pair, (x, y)) in PAIRS.into_iter().enumerate() {
                    let difference = (scores[x] - scores[y]).abs();
                    sums.difference[pair] += difference;
                    if is_worse(difference, sums.largest[pair]) {
                        sums.largest[pair] = difference;
                        sums.at[pair] = i;
                    }
                }
            }
            Ok::<Sums, String>(sums)
        });
        for (piece, sums) in results.into_iter().enumerate() {
            let sums = sums.map_err(|e| format!("in examples {first} and up: {e}"))?;
            for k in 0..3 {
                total.losses[k] += sums.losses[k];
                total.difference[k] += sums.difference[k];
                if is_worse(sums.largest[k], total.largest[k]) {
                    total.largest[k] = sums.largest[k];
                    positions[k] = Record::from_bytes(&records[piece * PIECE + sums.at[k]])?.to_fen();
                }
            }
        }
        Ok(())
    })?;

    let average = |sum: f64| sum / examples as f64;
    let [ab, bc, ac] = std::array::from_fn(|k| Difference {
        largest: total.largest[k],
        average: average(total.difference[k]),
        position: std::mem::take(&mut positions[k]),
    });
    let [loss_trained, loss_rounded, loss_engine] = total.losses.map(average);
    if ![ab.largest, bc.largest, ac.largest, loss_trained, loss_rounded, loss_engine]
        .iter()
        .all(|x| x.is_finite())
    {
        return Err("the scores are not normal numbers".to_string());
    }
    Ok(Report {
        examples,
        trained_against_rounded: ab,
        rounded_against_engine: bc,
        trained_against_engine: ac,
        loss_trained,
        loss_rounded,
        loss_engine,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artificial::make_examples;
    use crate::network::{Inputs, THEM, US};
    use crate::testing::TempFolder;
    use crate::validation::average_loss;
    use std::fs;
    use tal_data::rng::Rng;

    fn data_file(folder: &TempFolder, count: u64) -> DataFile {
        let mut bytes = Vec::new();
        make_examples(count, 11, |r| {
            bytes.extend_from_slice(&r.to_bytes());
            Ok(())
        })
        .unwrap();
        let path = folder.path("data.bin");
        fs::write(&path, bytes).unwrap();
        DataFile::open(&path).unwrap()
    }

    /// Weights of the size a trained network has, so that scores spread over
    /// the whole range and many totals are clipped.
    fn lively_weights(seed: u64) -> Params<f32, HIDDEN> {
        let mut rng = Rng::new(seed);
        let mut weights = Params::zeros();
        let limits = [0.35, 1.0, 1.5, 0.3];
        for (section, limit) in weights.sections_mut().into_iter().zip(limits) {
            for x in section {
                *x = rng.range_f64(-limit, limit) as f32;
            }
        }
        weights
    }

    #[test]
    fn trainer_and_engine_agree_about_the_same_network() {
        // This is where swapping "us" and "them", a wrong factor or a wrong
        // order of weights in either program would show.
        let folder = TempFolder::new("check-agree");
        let mut data = data_file(&folder, 3000);
        for seed in 1..=5 {
            let weights = lively_weights(seed);
            let network = round_weights(&weights).unwrap();
            let report = compare(&weights, &network, &mut data, 0..3000, 1.0, 2).unwrap();
            assert_eq!(report.verdict(), Ok("The trainer and the engine agree."));
            let bc = &report.rounded_against_engine;
            assert!(bc.largest < 1.03 && bc.average < 0.7, "{bc:?}");
            // Dropping fractions does make a difference, so a comparison
            // that finds none is not comparing anything.
            assert!(bc.largest > 0.9 && bc.average > 0.3, "{bc:?}");
            // Rounding the weights costs more than that, but not wildly more.
            let ac = &report.trained_against_engine;
            assert!(ac.average > bc.average && ac.average < 60.0, "{ac:?}");
            assert!(!ac.position.is_empty());
        }
    }

    #[test]
    fn the_losses_are_the_ones_measured_elsewhere() {
        let folder = TempFolder::new("check-loss");
        let mut data = data_file(&folder, 2500);
        let weights = lively_weights(3);
        let network = round_weights(&weights).unwrap();
        let report = compare(&weights, &network, &mut data, 400..2500, 1.0, 3).unwrap();
        assert_eq!(report.examples, 2100);
        let trained = average_loss(&mut data, 400..2500, 1.0, 1, |r| Ok(decimal_answer(&weights, r))).unwrap();
        let engine = average_loss(&mut data, 400..2500, 1.0, 1, |r| engine_answer(&network, r)).unwrap();
        assert_eq!((report.loss_trained, report.loss_engine), (trained, engine));
    }

    #[test]
    fn the_largest_difference_is_found_wherever_it_is() {
        // Compare with a plain loop over all examples.
        let folder = TempFolder::new("check-largest");
        let mut data = data_file(&folder, 2300);
        let weights = lively_weights(4);
        let network = round_weights(&weights).unwrap();
        let mut raw = Vec::new();
        data.read(0..2300, &mut raw).unwrap();
        let (mut largest, mut sum, mut position) = (0.0, 0.0, String::new());
        for bytes in &raw {
            let record = Record::from_bytes(bytes).unwrap();
            let a = weights.centipawns(&Inputs::from_record(&record)).clamp(-20_000.0, 20_000.0);
            let c = f64::from(network.evaluate(&record.to_position().unwrap()));
            sum += (a - c).abs();
            if (a - c).abs() > largest {
                largest = (a - c).abs();
                position = record.to_fen();
            }
        }
        let found = compare(&weights, &network, &mut data, 0..2300, 1.0, 2).unwrap().trained_against_engine;
        assert_eq!(found.position, position);
        assert!((found.largest - largest).abs() < 1e-9 && (found.average - sum / 2300.0).abs() < 1e-9);
    }

    #[test]
    fn a_file_from_another_checkpoint_is_refused() {
        let folder = TempFolder::new("check-other");
        let mut data = data_file(&folder, 100);
        let weights = lively_weights(1);
        let mut network = round_weights(&weights).unwrap();
        network.output_weights[THEM][100] += 1;
        let error = compare(&weights, &network, &mut data, 0..100, 1.0, 1).unwrap_err();
        assert!(error.contains("not made from this checkpoint"), "{error}");
    }

    #[test]
    fn a_broken_number_is_never_passed_over() {
        assert!(is_worse(2.0, 1.0) && !is_worse(1.0, 2.0) && !is_worse(1.0, 1.0));
        assert!(is_worse(f64::NAN, 1e9) && !is_worse(1e9, f64::INFINITY));
    }

    #[test]
    fn a_disagreement_is_called_a_bug() {
        let folder = TempFolder::new("check-verdict");
        let mut data = data_file(&folder, 500);
        let weights = lively_weights(2);
        let network = round_weights(&weights).unwrap();
        let mut report = compare(&weights, &network, &mut data, 0..500, 1.0, 1).unwrap();
        assert!(report.verdict().is_ok());
        report.rounded_against_engine.largest = 1.11;
        assert!(report.verdict().unwrap_err().contains("Do not use this network"));

        // What a real bug would look like: the engine reading the two halves
        // of the output weights the wrong way round.
        let mut swapped = network.clone();
        swapped.output_weights.swap(US, THEM);
        let mut raw = Vec::new();
        data.read(0..500, &mut raw).unwrap();
        let rounded = back_to_decimals(&network);
        let largest = raw
            .iter()
            .map(|bytes| {
                let record = Record::from_bytes(bytes).unwrap();
                (400.0 * (decimal_answer(&rounded, &record) - engine_answer(&swapped, &record).unwrap())).abs()
            })
            .fold(0.0, f64::max);
        assert!(largest > 100.0 * MOST_ALLOWED, "only {largest}");
    }
}
