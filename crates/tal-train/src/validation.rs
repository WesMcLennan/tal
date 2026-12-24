//! Measuring how well something predicts the teacher.
//!
//! There are three things to measure: the network in decimals while it is
//! being trained, the finished network the way the engine runs it, and the
//! old hand-typed evaluation it is meant to replace. All three go through the
//! same function on the same examples, so their numbers can be compared. The
//! lower the loss, the closer to the teacher.
//!
//! A low loss does not prove that Tal plays better. Only games can show that.

use std::ops::Range;

use tal_core::eval::{Evaluator, PstEval};
use tal_core::nnue::{Network, HIDDEN, SCALE};
use tal_core::position::Position;
use tal_data::record::Record;

use crate::data::{DataFile, RawRecord};
use crate::network::{loss_and_slope, target, Inputs, Params};
use crate::parallel::in_order;

/// How many examples a thread takes at a time.
pub const PIECE: usize = 1024;

/// The average loss on a part of the data file.
///
/// `scorer` gives the raw answer for an example: its score in centipawns, from
/// the side to move's point of view, divided by 400 (which is what the
/// network puts out). `lambda` is explained at `network::target`.
pub fn average_loss(
    data: &mut DataFile,
    range: Range<u64>,
    lambda: f64,
    threads: usize,
    scorer: impl Fn(&Record) -> Result<f64, String> + Sync,
) -> Result<f64, String> {
    let examples = (range.end - range.start) as f64;
    let mut sum = 0.0;
    data.for_each_chunk(range, |first, records| {
        let pieces: Vec<(usize, &[RawRecord])> = records.chunks(PIECE).enumerate().collect();
        let losses = in_order(threads, pieces, |(piece, records)| {
            let mut loss = 0.0;
            for (i, raw) in records.iter().enumerate() {
                let score = || -> Result<f64, String> {
                    let record = Record::from_bytes(raw)?;
                    Ok(loss_and_slope(scorer(&record)?, target(&record, lambda)).0)
                };
                loss += score().map_err(|e| {
                    let number = first + (piece * PIECE + i) as u64;
                    format!("example number {number} (counted from 0): {e}")
                })?;
            }
            Ok::<f64, String>(loss)
        });
        for loss in losses {
            sum += loss?;
        }
        Ok(())
    })?;
    if !sum.is_finite() {
        return Err("the validation loss is not a normal number, so something has gone wrong".to_string());
    }
    Ok(sum / examples)
}

/// The network in decimals, exactly as it is used in training.
pub fn decimal_answer(weights: &Params<f32, HIDDEN>, record: &Record) -> f64 {
    f64::from(weights.forward(&Inputs::from_record(record)).out)
}

/// The network as the engine runs it, in whole numbers.
pub fn engine_answer(network: &Network, record: &Record) -> Result<f64, String> {
    Ok(f64::from(network.evaluate(&board(record)?)) / f64::from(SCALE))
}

/// The hand-typed evaluation that Tal has used so far.
pub fn hand_typed_answer(record: &Record) -> Result<f64, String> {
    Ok(f64::from(PstEval::new().evaluate(&board(record)?)) / f64::from(SCALE))
}

/// Sets up the board of an example. Refuses positions that break the rules
/// of chess, which training data must not contain.
pub fn board(record: &Record) -> Result<Position, String> {
    record.to_position().map_err(|e| format!("not a legal position ({e}): {}", record.to_fen()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artificial::make_examples;
    use crate::testing::TempFolder;
    use std::fs;
    use tal_data::record::{RESULT_LOSS, RESULT_UNKNOWN, RESULT_WIN};

    fn file_of(folder: &TempFolder, records: &[Record]) -> DataFile {
        let bytes: Vec<u8> = records.iter().flat_map(|r| r.to_bytes()).collect();
        let path = folder.path("data.bin");
        fs::write(&path, bytes).unwrap();
        DataFile::open(&path).unwrap()
    }

    fn record(fen: &str, score: i32, result: u8) -> Record {
        Record::from_position(&Position::from_fen(fen).unwrap(), score, result, 0, 0).unwrap()
    }

    #[test]
    fn the_average_is_the_one_worked_out_by_hand() {
        let folder = TempFolder::new("validation-hand");
        let fen = "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1";
        // Targets 0.5, 0.5 and, with lambda 0.5, 0.75 and 0.25.
        let mut data = file_of(
            &folder,
            &[
                record(fen, 0, RESULT_UNKNOWN),
                record(fen, 0, RESULT_UNKNOWN),
                record(fen, 0, RESULT_WIN),
                record(fen, 0, RESULT_LOSS),
            ],
        );
        // Someone who always answers "even" (0, so p = 0.5).
        let even = |_: &Record| Ok(0.0);
        assert_eq!(average_loss(&mut data, 0..4, 1.0, 1, even).unwrap(), 0.0);
        assert_eq!(average_loss(&mut data, 0..4, 0.5, 1, even).unwrap(), 0.125 / 4.0);
        // Only the part that was asked for.
        assert_eq!(average_loss(&mut data, 2..3, 0.5, 1, even).unwrap(), 0.0625);
        // Someone who always answers p = 0.75.
        let hopeful = |_: &Record| Ok(3.0f64.ln());
        let loss = average_loss(&mut data, 0..4, 0.5, 1, hopeful).unwrap();
        assert!((loss - (0.0625 + 0.0625 + 0.0 + 0.25) / 4.0).abs() < 1e-15);
    }

    #[test]
    fn the_hand_typed_evaluation_predicts_itself_perfectly() {
        // Artificial data is scored by the hand-typed evaluation. If its sign
        // or scale were off by anything, this could not come out as zero.
        let folder = TempFolder::new("validation-self");
        let mut records = Vec::new();
        make_examples(5000, 1, |r| {
            records.push(*r);
            Ok(())
        })
        .unwrap();
        let mut data = file_of(&folder, &records);
        assert_eq!(average_loss(&mut data, 0..5000, 1.0, 2, hand_typed_answer).unwrap(), 0.0);

        // And the check can fail: a flipped sign or a wrong scale is seen.
        let flipped = |r: &Record| hand_typed_answer(r).map(|x| -x);
        assert!(average_loss(&mut data, 0..5000, 1.0, 2, flipped).unwrap() > 0.05);
        let doubled = |r: &Record| hand_typed_answer(r).map(|x| 2.0 * x);
        assert!(average_loss(&mut data, 0..5000, 1.0, 2, doubled).unwrap() > 0.001);
    }

    #[test]
    fn the_number_of_threads_changes_nothing() {
        let folder = TempFolder::new("validation-threads");
        let mut records = Vec::new();
        make_examples(5000, 2, |r| {
            records.push(*r);
            Ok(())
        })
        .unwrap();
        let mut data = file_of(&folder, &records);
        let mut run = |threads| average_loss(&mut data, 100..4900, 1.0, threads, |r| Ok(f64::from(r.fullmove) / 100.0)).unwrap();
        let one = run(1);
        assert!(one > 0.0);
        assert_eq!(one.to_bits(), run(2).to_bits());
        assert_eq!(one.to_bits(), run(3).to_bits());
    }

    #[test]
    fn problems_name_the_example() {
        let folder = TempFolder::new("validation-errors");
        let good = record("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1", 0, RESULT_UNKNOWN);
        let mut records = vec![good; 3000];
        // White to move while the black king is in check: not a legal
        // position, although the 32 bytes are fine. (Packed with Black to
        // move and then changed.)
        records[2500] = record("4k3/8/8/8/8/8/4R3/4K3 b - - 0 1", 0, RESULT_UNKNOWN);
        records[2500].black_to_move = false;
        let mut data = file_of(&folder, &records);
        let error = average_loss(&mut data, 100..3000, 1.0, 2, hand_typed_answer).unwrap_err();
        assert!(error.contains("example number 2500 ") && error.contains("not a legal position"), "{error}");

        let broken = |_: &Record| Ok(f64::NAN);
        assert!(average_loss(&mut data, 0..10, 1.0, 1, broken).unwrap_err().contains("not a normal number"));
    }
}
