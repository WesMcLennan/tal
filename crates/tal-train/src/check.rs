//! Is the network in the file the one that was trained, and does the engine
//! give the scores the trainer expects?
//!
//! The network exists in two forms: decimals in the trainer, whole numbers in
//! the engine. If there were a bug in one of them, or in the step from one to
//! the other, the network would look fine in training and play badly, and
//! nothing else would show why. So there are three checks.
//!
//! **1. The numbers.** Every number in the network file must be the trained
//! weight that belongs in that place, rounded. This check reads the file by
//! itself. The engine's reader would not do: it takes the order of the numbers
//! from the same few lines as the code that writes the file, so it could not
//! find a mistake in them.
//!
//! **2. The scores.** Three ways of scoring the same positions are compared:
//!
//! * **(a) trained**: the trainer's decimal arithmetic with the trained
//!   weights;
//! * **(b) rounded**: the same decimal arithmetic, but with the numbers from
//!   the file turned back into decimals;
//! * **(c) engine**: the engine's whole-number arithmetic on the file.
//!
//! (b) and (c) use the same network, so they must agree almost exactly. The
//! engine drops the fraction in two divisions, which costs less than 1.03
//! centipawns together. Any more is a bug in one of the two.
//!
//! (a) against (c) is the price of rounding. In centipawns it is only
//! reported, because it depends on the network. It is judged by the loss.
//!
//! **3. The network itself.** If training went wrong, all three can agree
//! perfectly and still mean nothing.
//!
//! None of these can stand in for another. The numbers alone do not show
//! whether the engine uses them in the right way. And (b) and (c) are both
//! made from the finished file: if the export had put weights in the wrong
//! place, both would be wrong in the same way and agree.

use std::ops::Range;

use tal_core::nnue::{Network, EVAL_LIMIT, HIDDEN, SCALE};
use tal_data::record::Record;

use crate::data::{DataFile, RawRecord};
use crate::export::back_to_decimals;
use crate::log::grouped;
use crate::network::{loss_and_slope, target, Params, THEM, US};
use crate::parallel::in_order;
use crate::validation::{decimal_answer, engine_answer, PIECE};

/// The most that (b) and (c) may differ, in centipawns.
///
/// The engine's first division drops less than 1 from a number that is worth
/// 400 / 16320 centipawns, its second less than 1 centipawn: together below
/// 1.0246. The rest is room for the rounding of 32-bit decimals.
pub const MOST_ALLOWED: f64 = 1.1;

/// The largest share of the examples that may have the highest or lowest
/// score the engine can give, 20,000 centipawns. The teacher's scores end at
/// 2,000 (design 5.3), so a network that goes there has been ruined, for
/// example by a learning rate that was far too large.
const MOST_AT_THE_LIMIT: f64 = 0.01;

/// Training must have removed at least this part of the loss that always
/// answering "equal" has. Small networks trained on self-play removed four
/// fifths of it. With nothing but the results of the games as a target, which
/// nobody can predict well, it was still a quarter. Random weights remove
/// nothing.
const LEAST_GAINED: f64 = 0.05;

/// The largest part of that gain that rounding may take away again. For good
/// networks it was always less than a thousandth.
const MOST_LOST: f64 = 0.02;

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
    /// How many numbers of the file were compared with the trained weights.
    pub numbers: u64,
    pub examples: u64,
    pub trained_against_rounded: Difference,
    pub rounded_against_engine: Difference,
    pub trained_against_engine: Difference,
    /// The validation loss of each way of scoring.
    pub loss_trained: f64,
    pub loss_rounded: f64,
    pub loss_engine: f64,
    /// The loss of always answering "equal".
    pub loss_equal: f64,
    /// How many examples have the engine's highest or lowest score.
    pub at_the_limit: u64,
}

impl Report {
    /// Says that all is well, or what is wrong. The good news is only ever
    /// printed from here, so it cannot appear without the checks.
    pub fn verdict(&self) -> Result<String, String> {
        let found = &self.rounded_against_engine;
        if found.largest > MOST_ALLOWED {
            return Err(format!(
                "the trainer and the engine disagree about the same network by up to {:.3} centipawns; \
                 more than {MOST_ALLOWED} cannot be explained by dropped fractions. One of the two has a \
                 bug. Do not use this network. Position: {}",
                found.largest, found.position
            ));
        }
        if self.at_the_limit as f64 > MOST_AT_THE_LIMIT * self.examples as f64 {
            return Err(format!(
                "{} of {} scores are {EVAL_LIMIT} centipawns, the most the engine can give. No position is worth \
                 that much, so something went wrong in training. Do not use this network",
                grouped(self.at_the_limit),
                grouped(self.examples)
            ));
        }
        let gained = self.loss_equal - self.loss_trained;
        if gained < LEAST_GAINED * self.loss_equal {
            return Err(format!(
                "this network predicts the teacher hardly better than always answering \"equal\" (loss {:.8} against \
                 {:.8}), so there is nothing in it that could be compared. Do not use this network",
                self.loss_trained, self.loss_equal
            ));
        }
        let lost = self.loss_engine - self.loss_trained;
        if lost > MOST_LOST * gained {
            return Err(format!(
                "rounding raises the loss from {:.8} to {:.8}, which takes away {:.1}% of what training had gained. \
                 The network that would play is not the one that was trained. Do not use it",
                self.loss_trained,
                self.loss_engine,
                100.0 * lost / gained
            ));
        }
        Ok(format!(
            "All {} numbers in the file are the trained weights, rounded.\nThe trainer and the engine agree.",
            grouped(self.numbers)
        ))
    }
}

/// Makes sure that a network file holds the trained weights: every number in
/// it must be the right weight times the factor for its place, rounded to the
/// nearest whole number, so at most half a step away. Returns how many numbers
/// there are.
///
/// This is a second look at the work of `export` and `shrink`, so it shares no
/// code with them, and none with the engine's reader. A mistake in shared code
/// would be made twice, and nobody would notice. It goes through the bytes in
/// the order of the tables in the design (3.5), one for each form of the file,
/// and the factors are typed in again from the table in 3.4.
fn check_numbers(weights: &Params<f32, HIDDEN>, file: &[u8]) -> Result<u64, String> {
    /// The next bytes from the front of what is left.
    fn take<const N: usize>(rest: &mut &[u8]) -> [u8; N] {
        let (bytes, later) = rest.split_first_chunk().expect("the length was checked");
        *rest = later;
        *bytes
    }
    let small = file.starts_with(b"TALNET02");
    // The numbers begin after the text of 8 bytes and 6 header numbers of 4.
    let mut rest = &file[8 + 6 * 4..];
    // The list of a small file comes after 736 rows of W1, b1, the two halves of
    // W2, with one byte for each of their numbers, and the 4 bytes of b2.
    let mut list = if small { &rest[(736 + 1 + 2) * 128 + 4..] } else { &[] };
    let mut next = || {
        if !small {
            return i32::from(i16::from_le_bytes(take(&mut rest)));
        }
        match i8::from_le_bytes(take(&mut rest)) {
            // The mark for "this one is in the list".
            -128 => i32::from(i16::from_le_bytes(take(&mut list))),
            number => i32::from(number),
        }
    };

    let (mut checked, mut wrong, mut first) = (0, 0, String::new());
    let mut compare = |stored: i32, weight: f32, factor: f64, name: &dyn Fn() -> String| {
        let exact = f64::from(weight) * factor;
        checked += 1;
        if (f64::from(stored) - exact).abs() <= 0.5 {
            return;
        }
        if wrong == 0 {
            first = format!("{} is {weight}, and times {factor} that is {exact:.2}, not {stored}", name());
        }
        wrong += 1;
    };
    for (input, row) in weights.w1.iter().enumerate() {
        // Each side has 384 inputs, and the first 64 are its pawns, from a1 to h8.
        // A small file has no rows for pawns on the first and last rank.
        if small && matches!(input % 384, 0..8 | 56..64) {
            continue;
        }
        for (total, weight) in row.iter().enumerate() {
            compare(next(), *weight, 255.0, &|| format!("W1[{input}][{total}]"));
        }
    }
    for (total, weight) in weights.b1.iter().enumerate() {
        compare(next(), *weight, 255.0, &|| format!("b1[{total}]"));
    }
    for half in [US, THEM] {
        for (total, weight) in weights.w2[half].iter().enumerate() {
            compare(next(), *weight, 64.0, &|| format!("W2[{half}][{total}]"));
        }
    }
    compare(i32::from_le_bytes(take(&mut rest)), weights.b2, 255.0 * 64.0, &|| "b2".to_string());
    let left = if small { list } else { rest };
    assert_eq!(left.len(), 8, "only the checksum may be left");

    if wrong > 0 {
        return Err(format!(
            "{} of the {} numbers in the network file are not the trained weights, rounded. The first: {first}. \
             Either the file was not made from this checkpoint, or the export has a bug. Do not use this network",
            grouped(wrong),
            grouped(checked)
        ));
    }
    Ok(checked)
}

/// The three pairs that are compared: numbers of the scores in `(a, b, c)`.
const PAIRS: [(usize, usize); 3] = [(0, 1), (1, 2), (0, 2)];

/// What one thread adds up over its piece of the examples.
#[derive(Clone, Copy, Default)]
struct Sums {
    /// Of (a), (b), (c), and of always answering "equal".
    losses: [f64; 4],
    at_the_limit: u64,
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

/// Does the first check, and gathers everything for the other two, which are
/// up to `Report::verdict`.
///
/// `weights` are the trained ones, `file` is the content of the exported file.
/// The positions come from the part `range` of the data file.
pub fn compare(
    weights: &Params<f32, HIDDEN>,
    file: &[u8],
    data: &mut DataFile,
    range: Range<u64>,
    lambda: f64,
    threads: usize,
) -> Result<Report, String> {
    let network = Network::from_bytes(file).map_err(|e| format!("the engine refuses the network file: {e}"))?;
    let numbers = check_numbers(weights, file)?;
    let rounded = back_to_decimals(&network);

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
                    engine_answer(&network, &record)?,
                    0.0,
                ];
                let target = target(&record, lambda);
                for (sum, answer) in sums.losses.iter_mut().zip(answers) {
                    *sum += loss_and_slope(answer, target).0;
                }
                // The engine caps its scores, so the others are capped too.
                let scores = answers.map(|x| (x * f64::from(SCALE)).clamp(-limit, limit));
                sums.at_the_limit += u64::from(scores[2].abs() == limit);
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
            total.at_the_limit += sums.at_the_limit;
            for (total, loss) in total.losses.iter_mut().zip(sums.losses) {
                *total += loss;
            }
            for k in 0..3 {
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
    let [loss_trained, loss_rounded, loss_engine, loss_equal] = total.losses.map(average);
    if ![ab.largest, bc.largest, ac.largest, loss_trained, loss_rounded, loss_engine, loss_equal]
        .iter()
        .all(|x| x.is_finite())
    {
        return Err("the scores are not normal numbers".to_string());
    }
    Ok(Report {
        numbers,
        examples,
        trained_against_rounded: ab,
        rounded_against_engine: bc,
        trained_against_engine: ac,
        loss_trained,
        loss_rounded,
        loss_engine,
        loss_equal,
        at_the_limit: total.at_the_limit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artificial::make_examples;
    use crate::export::round_weights;
    use crate::network::Inputs;
    use crate::testing::TempFolder;
    use crate::validation::average_loss;
    use std::fs;
    use tal_data::rng::Rng;

    /// Artificial positions, scored by `teacher`. The same network is then a
    /// perfect pupil: its loss is next to nothing.
    fn data_file(folder: &TempFolder, count: u64, teacher: &Params<f32, HIDDEN>) -> DataFile {
        let mut bytes = Vec::new();
        make_examples(count, 11, |r| {
            let score = teacher.centipawns(&Inputs::from_record(r)).round().clamp(-32_000.0, 32_000.0);
            bytes.extend_from_slice(&Record { score: score as i16, ..*r }.to_bytes());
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
        for seed in 1..=5 {
            let weights = lively_weights(seed);
            let mut data = data_file(&folder, 3000, &weights);
            let file = round_weights(&weights).unwrap().to_bytes();
            let report = compare(&weights, &file, &mut data, 0..3000, 1.0, 2).unwrap();
            // 768 x 128 + 128 + 2 x 128 + 1 numbers.
            let good = "All 98,689 numbers in the file are the trained weights, rounded.\n\
                        The trainer and the engine agree.";
            assert_eq!(report.verdict(), Ok(good.to_string()));
            assert!(report.loss_trained < 1e-6 && report.loss_equal > 0.05, "{report:?}");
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
    fn a_small_file_is_checked_in_the_same_way() {
        let folder = TempFolder::new("check-small");
        let weights = lively_weights(1);
        let mut data = data_file(&folder, 500, &weights);
        let big = round_weights(&weights).unwrap();
        let small = big.in_small_form();
        let report = compare(&weights, &small.to_bytes(), &mut data, 0..500, 1.0, 1).unwrap();
        // 736 x 128 + 128 + 2 x 128 + 1 numbers. The 32 rows for pawns on the
        // first and last rank are not in the file.
        assert_eq!(report.numbers, 94_593);
        assert!(report.verdict().unwrap().starts_with("All 94,593 numbers in the file are the trained weights"));
        // Nothing else in the report is different.
        let report_on_big = compare(&weights, &big.to_bytes(), &mut data, 0..500, 1.0, 1).unwrap();
        assert_eq!(report, Report { numbers: 94_593, ..report_on_big });

        type Mistake = fn(&mut Network);
        let mistakes: [(Mistake, &str); 4] = [
            (|n| n.feature_weights[8][0] += 1, "1 of the 94,593 numbers in the network file"),
            (|n| n.feature_weights[767][127] += 200, "The first: W1[767][127]"),
            (|n| n.feature_bias[127] = 0, "The first: b1[127]"),
            (|n| n.output_weights.swap(0, 1), "The first: W2[0][0]"),
        ];
        for (mistake, message) in mistakes {
            let mut broken = small.clone();
            mistake(&mut broken);
            let error = compare(&weights, &broken.to_bytes(), &mut data, 0..500, 1.0, 1).unwrap_err();
            assert!(error.contains("not the trained weights") && error.contains(message), "{error}");
        }
    }

    #[test]
    fn numbers_in_the_wrong_places_are_found_without_the_engines_reader() {
        // The engine writes and reads a file by one and the same list of rows. If
        // the list were in the wrong order, it would write the numbers to the wrong
        // places and find them there again. So `check_numbers` has to see it from
        // the bytes alone. These files are what a wrong list would lead to.
        let weights = lively_weights(1);
        let network = round_weights(&weights).unwrap();
        for (file, rows, bytes_each) in [(network.to_bytes(), 768, 2), (network.in_small_form().to_bytes(), 736, 1)] {
            assert_eq!(check_numbers(&weights, &file), Ok(rows as u64 * 128 + 3 * 128 + 1));
            // Where each row begins: first those of W1, then b1 and the halves of W2.
            let row = |number: usize| 32 + number * 128 * bytes_each;
            // In each of these parts of the file, the first row moves to the end.
            for (what, part, message) in [
                ("W1 begins with the second input", row(0)..row(rows), "The first: W1["),
                ("b1 comes after W2", row(rows)..row(rows + 3), "The first: b1[0]"),
                ("the halves of W2 are swapped", row(rows + 1)..row(rows + 3), "The first: W2[0][0]"),
            ] {
                let mut wrong = file.clone();
                wrong[part].rotate_left(128 * bytes_each);
                let error = check_numbers(&weights, &wrong).unwrap_err();
                assert!(error.contains("not the trained weights") && error.contains(message), "{what}: {error}");
            }
        }
    }

    #[test]
    fn mistakes_in_the_export_are_found() {
        let folder = TempFolder::new("check-export");
        let weights = lively_weights(1);
        let mut data = data_file(&folder, 500, &weights);
        let good = round_weights(&weights).unwrap();
        type Mistake = fn(&mut Network, &Params<f32, HIDDEN>);
        let mistakes: [(&str, Mistake, &str); 7] = [
            ("the halves swapped", |n, _| n.output_weights.swap(0, 1), "The first: W2[0][0]"),
            ("the inputs in the opposite order", |n, _| n.feature_weights.reverse(), "The first: W1[0][0]"),
            ("b1 with the factor of W2", |n, w| n.feature_bias = w.b1.map(|x| (x * 64.0).round() as i16), "b1[0]"),
            ("b2 with the factor of b1", |n, w| n.output_bias = (w.b2 * 255.0).round() as i32, "1 of the 98,689"),
            ("one number off by one", |n, _| n.feature_weights[767][127] += 1, "The first: W1[767][127]"),
            ("one number that is just missing", |n, _| n.feature_bias[127] = 0, "The first: b1[127]"),
            (
                "fractions cut off instead of rounded",
                |n, w| {
                    for (row, exact) in n.feature_weights.iter_mut().zip(&w.w1) {
                        *row = exact.map(|x| (x * 255.0) as i16);
                    }
                },
                "W1[",
            ),
        ];
        for (what, mistake, message) in mistakes {
            let mut broken = good.clone();
            mistake(&mut broken, &weights);
            let file = broken.to_bytes();
            let error = compare(&weights, &file, &mut data, 0..500, 1.0, 1).unwrap_err();
            assert!(error.contains("not the trained weights") && error.contains(message), "{what}: {error}");

            // Comparing scores (b) and (c) alone would not have shown it: the
            // file is in order, and trainer and engine agree on what it says.
            let as_written = back_to_decimals(&broken);
            let report = compare(&as_written, &file, &mut data, 0..500, 1.0, 1).unwrap();
            assert!(report.rounded_against_engine.largest <= MOST_ALLOWED, "{what}: {report:?}");
        }
        // A weight that is not a number fits nothing.
        let mut broken = weights.clone();
        broken.w2[THEM][5] = f32::NAN;
        let error = compare(&broken, &good.to_bytes(), &mut data, 0..500, 1.0, 1).unwrap_err();
        assert!(error.contains("1 of the 98,689") && error.contains("W2[1][5] is NaN"), "{error}");
        // The engine's own reader goes first.
        let mut damaged = good.to_bytes();
        damaged[5000] ^= 1;
        let error = compare(&weights, &damaged, &mut data, 0..500, 1.0, 1).unwrap_err();
        assert!(error.contains("the engine refuses the network file"), "{error}");
    }

    #[test]
    fn the_losses_are_the_ones_measured_elsewhere() {
        let folder = TempFolder::new("check-loss");
        // The scores come from another network, so that none of the losses
        // is close to zero.
        let mut data = data_file(&folder, 2500, &lively_weights(6));
        let weights = lively_weights(3);
        let network = round_weights(&weights).unwrap();
        let report = compare(&weights, &network.to_bytes(), &mut data, 400..2500, 1.0, 3).unwrap();
        assert_eq!(report.examples, 2100);
        let mut loss = |scorer: &(dyn Fn(&Record) -> Result<f64, String> + Sync)| {
            average_loss(&mut data, 400..2500, 1.0, 1, scorer).unwrap()
        };
        assert_eq!(report.loss_trained, loss(&|r| Ok(decimal_answer(&weights, r))));
        assert_eq!(report.loss_engine, loss(&|r| engine_answer(&network, r)));
        assert_eq!(report.loss_equal, loss(&|_| Ok(0.0)));
        // A network that has nothing to do with the teacher is found out,
        // although trainer and engine agree about it.
        assert!(report.rounded_against_engine.largest <= MOST_ALLOWED);
        assert!(report.verdict().unwrap_err().contains("hardly better than always answering"));
    }

    #[test]
    fn the_largest_difference_and_the_limit_are_found_wherever_they_are() {
        // Compare with a plain loop over all examples. The network is twice
        // too sure of itself, so that some scores reach the limit.
        let folder = TempFolder::new("check-largest");
        let mut weights = lively_weights(4);
        for half in &mut weights.w2 {
            *half = half.map(|x| x * 6.0);
        }
        let mut data = data_file(&folder, 3000, &weights);
        let network = round_weights(&weights).unwrap();
        // Different parts of the file, so that the largest difference is not
        // always in the first of the pieces that the threads work on.
        let mut pieces = [0; 3];
        for start in [0, 300, 600, 900] {
            let examples = 3000 - start;
            let mut raw = Vec::new();
            data.read(start..3000, &mut raw).unwrap();
            let (mut largest, mut sum, mut position, mut at_the_limit) = ((0.0, 0), 0.0, String::new(), 0);
            for (i, bytes) in raw.iter().enumerate() {
                let record = Record::from_bytes(bytes).unwrap();
                let a = weights.centipawns(&Inputs::from_record(&record)).clamp(-20_000.0, 20_000.0);
                let c = f64::from(network.evaluate(&record.to_position().unwrap()));
                at_the_limit += u64::from(c == 20_000.0 || c == -20_000.0);
                sum += (a - c).abs();
                if (a - c).abs() > largest.0 {
                    largest = ((a - c).abs(), i);
                    position = record.to_fen();
                }
            }
            pieces[largest.1 / PIECE] += 1;
            let report = compare(&weights, &network.to_bytes(), &mut data, start..3000, 1.0, 2).unwrap();
            let found = &report.trained_against_engine;
            assert_eq!(found.position, position);
            assert!((found.largest - largest.0).abs() < 1e-9);
            assert!((found.average - sum / examples as f64).abs() < 1e-9);
            assert!((100..examples - 100).contains(&at_the_limit), "{at_the_limit} of {examples} is a poor example");
            assert_eq!(report.at_the_limit, at_the_limit);
            assert!(report.verdict().unwrap_err().contains("20000 centipawns"));
        }
        assert!(pieces.iter().filter(|count| **count > 0).count() >= 2, "always the same piece: {pieces:?}");
    }

    #[test]
    fn a_broken_number_is_never_passed_over() {
        assert!(is_worse(2.0, 1.0) && !is_worse(1.0, 2.0) && !is_worse(1.0, 1.0));
        assert!(is_worse(f64::NAN, 1e9) && !is_worse(1e9, f64::INFINITY));
    }

    #[test]
    fn the_verdict_is_good_only_if_everything_is() {
        let difference = |largest| Difference { largest, average: 0.5, position: "here".to_string() };
        let good = Report {
            numbers: 98_689,
            examples: 1000,
            trained_against_rounded: difference(30.0),
            rounded_against_engine: difference(1.02),
            trained_against_engine: difference(30.0),
            loss_trained: 0.01,
            loss_rounded: 0.0101,
            loss_engine: 0.0101,
            loss_equal: 0.07,
            at_the_limit: 0,
        };
        assert!(good.verdict().is_ok());
        // Each limit from both sides. Training gained 0.06 here, of which
        // rounding may take away 0.0012.
        type Change = fn(&mut Report);
        let limits: [(Change, Change, &str); 4] = [
            (
                |r| r.rounded_against_engine.largest = 1.1,
                |r| r.rounded_against_engine.largest = 1.11,
                "One of the two has a bug",
            ),
            (|r| r.at_the_limit = 10, |r| r.at_the_limit = 11, "11 of 1,000 scores are 20000 centipawns"),
            (|r| r.loss_engine = 0.01119, |r| r.loss_engine = 0.01121, "rounding raises the loss"),
            (
                |r| (r.loss_trained, r.loss_engine) = (0.0664, 0.0664),
                |r| (r.loss_trained, r.loss_engine) = (0.0666, 0.0666),
                "hardly better than always answering",
            ),
        ];
        for (fine, too_much, message) in limits {
            let mut report = good.clone();
            fine(&mut report);
            assert!(report.verdict().is_ok(), "{message}: {report:?}");
            let mut report = good.clone();
            too_much(&mut report);
            let error = report.verdict().unwrap_err();
            assert!(error.contains(message) && error.contains("Do not use"), "{error}");
        }
    }

    #[test]
    fn a_bug_in_the_engine_would_be_far_beyond_the_limit() {
        // What a real bug would look like: the engine reading the two halves
        // of the output weights the wrong way round.
        let folder = TempFolder::new("check-engine");
        let weights = lively_weights(2);
        let mut data = data_file(&folder, 500, &weights);
        let network = round_weights(&weights).unwrap();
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
