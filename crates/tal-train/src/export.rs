//! Turning trained decimal weights into the network file the engine reads.
//!
//! The engine works with whole numbers. So every weight is multiplied by a
//! fixed factor and rounded (design 3.4):
//!
//! | Weights | Factor | Stored in |
//! |---|---|---|
//! | `W1`, `b1` | 255 | 16 bits |
//! | `W2` | 64 | 16 bits |
//! | `b2` | 255 x 64 | 32 bits |
//!
//! Rounding costs a little accuracy; `check` measures how much. What must
//! never happen is that a number is cut down to fit, because that would change
//! the network without anyone noticing. A weight that does not fit is an
//! error, and so is a network that the engine would refuse to load.

use std::fs;
use std::path::{Path, PathBuf};

use tal_core::nnue::{Network, HIDDEN, QA, QB};

use crate::artificial::ARTIFICIAL_NAME;
use crate::checkpoint::{write_whole_file, Checkpoint};
use crate::network::Params;

/// Multiplies a weight by its factor and rounds to the nearest whole number.
/// Exactly half way counts as the number further from zero. Refuses anything
/// outside `low..=high`, and "not a number".
fn to_whole(weight: f32, factor: i32, low: i32, high: i32, name: impl Fn() -> String) -> Result<i32, String> {
    // The product of a 32-bit decimal and a small whole number is exact in
    // 64-bit decimals, so nothing is rounded twice.
    let rounded = (f64::from(weight) * f64::from(factor)).round();
    if rounded >= f64::from(low) && rounded <= f64::from(high) {
        Ok(rounded as i32)
    } else {
        Err(format!(
            "{} is {weight}. Times {factor} that does not fit between {low} and {high}, so this network \
             cannot be exported without changing it",
            name()
        ))
    }
}

/// The same, for the numbers that are stored in 16 bits.
fn to_i16(weight: f32, factor: i32, name: impl Fn() -> String) -> Result<i16, String> {
    let whole = to_whole(weight, factor, i32::from(i16::MIN), i32::from(i16::MAX), name)?;
    Ok(i16::try_from(whole).expect("the range was checked"))
}

/// Rounds a trained network to the engine's whole numbers.
pub fn round_weights(weights: &Params<f32, HIDDEN>) -> Result<Network, String> {
    let mut network = Network::zeroed();
    for (f, (out, row)) in network.feature_weights.iter_mut().zip(&weights.w1).enumerate() {
        for (i, (out, x)) in out.iter_mut().zip(row).enumerate() {
            *out = to_i16(*x, QA, || format!("W1[{f}][{i}]"))?;
        }
    }
    for (i, (out, x)) in network.feature_bias.iter_mut().zip(&weights.b1).enumerate() {
        *out = to_i16(*x, QA, || format!("b1[{i}]"))?;
    }
    // Both sides store the "us" half first.
    for (half, (out, row)) in network.output_weights.iter_mut().zip(&weights.w2).enumerate() {
        for (i, (out, x)) in out.iter_mut().zip(row).enumerate() {
            *out = to_i16(*x, QB, || format!("W2[{half}][{i}]"))?;
        }
    }
    network.output_bias = to_whole(weights.b2, QA * QB, i32::MIN, i32::MAX, || "b2".to_string())?;
    Ok(network)
}

/// The way back: the whole numbers divided by their factors. This is the
/// network the engine really plays with, written as decimals. It is used to
/// check the engine's arithmetic against the trainer's.
pub fn back_to_decimals(network: &Network) -> Params<f32, HIDDEN> {
    let (qa, qb) = (f64::from(QA), f64::from(QB));
    let mut weights = Params::zeros();
    for (out, row) in weights.w1.iter_mut().zip(&network.feature_weights) {
        *out = row.map(|x| (f64::from(x) / qa) as f32);
    }
    weights.b1 = network.feature_bias.map(|x| (f64::from(x) / qa) as f32);
    weights.w2 = network.output_weights.map(|half| half.map(|x| (f64::from(x) / qb) as f32));
    weights.b2 = (f64::from(network.output_bias) / (qa * qb)) as f32;
    weights
}

/// Writes the network of a checkpoint as a `.talnet` file and returns it as
/// read back from the disk.
pub fn write_network(checkpoint: &Checkpoint, path: &Path) -> Result<Network, String> {
    write_network_file(&round_weights(&checkpoint.weights)?, checkpoint.artificial_examples() > 0, path)
}

/// Whether a network file is called `ARTIFICIAL-...`.
pub fn is_marked_as_artificial(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(ARTIFICIAL_NAME))
}

/// Writes a `.talnet` file and returns the network as read back from the disk.
/// If the network was trained with artificial data, the file has to be called
/// `ARTIFICIAL-...`.
///
/// Before anything is written, the bytes go through the engine's own reader,
/// so a file the engine would refuse is never made.
pub fn write_network_file(network: &Network, artificial: bool, path: &Path) -> Result<Network, String> {
    if path.extension().is_none_or(|ending| ending != "talnet") {
        return Err(format!("the name of a network file must end in .talnet, not {}", path.display()));
    }
    if artificial && !is_marked_as_artificial(path) {
        return Err(format!(
            "this network was trained with artificial test data, so it must never play a recorded game. To make that \
             plain to everybody who comes across the file, its name must begin with {ARTIFICIAL_NAME}"
        ));
    }
    if path.exists() {
        return Err(format!(
            "{} already exists. Networks that have played are part of the record, so nothing is \
             overwritten. Choose another name",
            path.display()
        ));
    }
    let bytes = network.to_bytes();
    let read_back = |bytes: &[u8]| {
        let back = Network::from_bytes(bytes).map_err(|e| format!("the engine would refuse this network: {e}"))?;
        if back != *network {
            return Err("the network changed while being written and read back".to_string());
        }
        Ok(back)
    };
    read_back(&bytes)?;

    let mut unfinished = path.as_os_str().to_owned();
    unfinished.push(".unfinished");
    write_whole_file(path, &PathBuf::from(unfinished), &bytes)?;
    read_back(&fs::read(path).map_err(|e| format!("cannot read {} back: {e}", path.display()))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::{THEM, US};
    use crate::settings::Given;
    use crate::testing::TempFolder;
    use crate::trainer::starting_weights;
    use crate::{data::PartSummary, optimizer::AdamW};
    use tal_core::nnue::{feature_index, FILE_BYTES, HEADER_BYTES, INPUTS};
    use tal_core::position::Position;
    use tal_core::types::{Color, PieceType};
    use tal_data::rng::Rng;

    fn checkpoint_with(weights: Params<f32, HIDDEN>) -> Checkpoint {
        let part = PartSummary { examples: 1, sources: [0, 1, 0, 0], unknown_results: 1, checksum: 1 };
        Checkpoint {
            recipe: 1,
            settings: Given { seed: Some(1), ..Given::default() }.for_new_run().unwrap(),
            data_bytes: 64,
            train: part,
            validation: part,
            passes_done: 1,
            steps_done: 1,
            rng: [1, 2, 3, 4],
            validation_loss: 0.5,
            weights,
            optimizer: AdamW::new(),
        }
    }

    /// A small network whose numbers are easy to follow by hand.
    fn hand_made() -> Params<f32, HIDDEN> {
        let mut weights = Params::zeros();
        // Seen by the side to move: its own pawn on e2 is input 12, the enemy
        // pawn on e7 is input 384 + 52.
        weights.w1[12][0] = 0.4; // 0.4 * 255 = 102
        weights.w1[384 + 52][0] = -0.3; // -76.5000..., see below
        weights.w1[384 + 52][127] = 0.7; // 178.5 minus a hair: 178
        weights.b1[0] = 0.2; // 51
        weights.b1[127] = 0.1; // 25.5 and a hair: 26
        weights.w2[US][0] = 1.5; // 96
        weights.w2[THEM][0] = -0.75; // -48
        weights.w2[US][127] = -0.51; // -32.64: -33
        weights.w2[THEM][127] = 0.02; // 1.28: 1
        weights.b2 = 0.25; // 0.25 * 255 * 64 = 4080
        weights
    }

    #[test]
    fn known_weights_become_exactly_the_expected_whole_numbers() {
        // The expected numbers were worked out separately. As a 32-bit
        // decimal, 0.3 is really 0.300000011920929 (times 255: 76.50000304),
        // 0.7 is 0.699999988079071 (178.49999696) and 0.1 is
        // 0.100000001490116 (25.50000038).
        let network = round_weights(&hand_made()).unwrap();
        let mut expected = Network::zeroed();
        expected.feature_weights[12][0] = 102;
        expected.feature_weights[436][0] = -77;
        expected.feature_weights[436][127] = 178;
        expected.feature_bias[0] = 51;
        expected.feature_bias[127] = 26;
        expected.output_weights[0][0] = 96;
        expected.output_weights[1][0] = -48;
        expected.output_weights[0][127] = -33;
        expected.output_weights[1][127] = 1;
        expected.output_bias = 4080;
        assert_eq!(network, expected);
    }

    #[test]
    fn the_numbers_land_in_the_right_bytes_of_the_file() {
        // Checked against the table in the design (3.5), byte by byte, without
        // using the engine's reader.
        let folder = TempFolder::new("export-bytes");
        let path = folder.path("hand.talnet");
        write_network(&checkpoint_with(hand_made()), &path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len(), FILE_BYTES);
        let i16_at = |at: usize| i16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let w1 = 8 + 24;
        let b1 = w1 + 768 * 128 * 2;
        let w2 = b1 + 128 * 2;
        let b2 = w2 + 2 * 128 * 2;
        assert_eq!(w1, HEADER_BYTES);
        assert_eq!(i16_at(w1 + 12 * 128 * 2), 102);
        assert_eq!(i16_at(w1 + 436 * 128 * 2), -77);
        assert_eq!(i16_at(w1 + 436 * 128 * 2 + 127 * 2), 178);
        assert_eq!((i16_at(b1), i16_at(b1 + 127 * 2)), (51, 26));
        assert_eq!((i16_at(w2), i16_at(w2 + 127 * 2)), (96, -33));
        assert_eq!((i16_at(w2 + 128 * 2), i16_at(w2 + 255 * 2)), (-48, 1));
        assert_eq!(bytes[b2..b2 + 4], 4080i32.to_le_bytes());
        // Everything else is zero.
        let set = bytes[w1..b2].chunks(2).filter(|pair| pair != &[0, 0]).count();
        assert_eq!(set, 9);
    }

    #[test]
    fn the_exported_file_scores_a_position_as_worked_out_by_hand() {
        let folder = TempFolder::new("export-score");
        let path = folder.path("hand.talnet");
        write_network(&checkpoint_with(hand_made()), &path).unwrap();
        let network = Network::from_bytes(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(feature_index(Color::White, Color::White, PieceType::Pawn, 12), 12);
        assert_eq!(feature_index(Color::Black, Color::White, PieceType::Pawn, 12), 436);

        // Kings on e1 and e8, a white pawn on e2.
        //
        // White's view: total 0 = 51 + 102 = 153, total 127 = 26.
        // Black's view: total 0 = 51 - 77 = -26, clipped to 0;
        //               total 127 = 26 + 178 = 204.
        //
        // White to move (us = White):
        //   153^2 * 96 + 26^2 * -33 + 0 + 204^2 * 1
        //     = 2247264 - 22308 + 41616 = 2266572
        //   / 255 = 8888 (.5 dropped), + 4080 = 12968
        //   * 400 / 16320 = 317 (.84 dropped)
        let board = |side: &str| Position::from_fen(&format!("4k3/8/8/8/8/8/4P3/4K3 {side} - - 0 1")).unwrap();
        assert_eq!(network.evaluate(&board("w")), 317);
        // Black to move (us = Black):
        //   0 + 204^2 * -33 + 153^2 * -48 + 26^2 * 1
        //     = -1373328 - 1123632 + 676 = -2496284
        //   / 255 = -9789 (.35 dropped), + 4080 = -5709
        //   * 400 / 16320 = -139 (.93 dropped)
        assert_eq!(network.evaluate(&board("b")), -139);
    }

    #[test]
    fn exactly_half_way_rounds_away_from_zero() {
        // 1/128 * 64 is exactly 0.5.
        let mut weights = Params::<f32, HIDDEN>::zeros();
        weights.w2[US][0] = 1.0 / 128.0;
        weights.w2[US][1] = -1.0 / 128.0;
        weights.w2[US][2] = 3.0 / 128.0;
        weights.w2[US][3] = 0.99 / 128.0;
        let network = round_weights(&weights).unwrap();
        assert_eq!(network.output_weights[US][..4], [1, -1, 2, 0]);
    }

    #[test]
    fn weights_that_do_not_fit_are_refused_not_cut() {
        let error = |change: &dyn Fn(&mut Params<f32, HIDDEN>)| {
            let mut weights = Params::zeros();
            change(&mut weights);
            round_weights(&weights).err().expect("this should have been refused")
        };
        // The limits: 32767 / 255 = 128.498, 32767 / 64 = 511.98 and
        // 2147483647 / (255 * 64) = 131586.008.
        assert!(error(&|w| w.w1[700][3] = 128.51).contains("W1[700][3]"));
        assert!(error(&|w| w.w1[0][0] = -128.51).contains("W1[0][0]"));
        assert!(error(&|w| w.b1[9] = 1000.0).contains("b1[9]"));
        assert!(error(&|w| w.w2[THEM][5] = 512.0).contains("W2[1][5]"));
        assert!(error(&|w| w.b2 = 131_587.0).contains("b2"));
        assert!(error(&|w| w.b2 = -1e30).contains("b2"));
        assert!(error(&|w| w.w1[1][1] = f32::NAN).contains("W1[1][1]"));
        assert!(error(&|w| w.w2[US][1] = f32::INFINITY).contains("W2[0][1]"));

        // Just inside the limits is fine.
        let mut weights = Params::<f32, HIDDEN>::zeros();
        weights.w2[US][0] = 511.0;
        weights.w1[0][0] = -128.49;
        weights.b2 = 131_586.0;
        let network = round_weights(&weights).unwrap();
        assert_eq!(network.output_weights[0][0], 32_704);
        assert_eq!(network.feature_weights[0][0], -32_765);
        assert_eq!(network.output_bias, 2_147_483_520);
    }

    #[test]
    fn a_network_the_engine_would_refuse_is_never_written() {
        // Every single weight fits into 16 bits, but 32 of them together
        // could overflow a running total (design 3.6).
        let mut weights = Params::<f32, HIDDEN>::zeros();
        for row in weights.w1.iter_mut() {
            row[0] = 10.0;
        }
        assert!(round_weights(&weights).is_ok());
        let folder = TempFolder::new("export-refused");
        let path = folder.path("bad.talnet");
        let error = write_network(&checkpoint_with(weights), &path).unwrap_err();
        assert!(error.contains("engine would refuse"), "{error}");
        assert_eq!(fs::read_dir(folder.root()).unwrap().count(), 0, "a file was left behind");
    }

    #[test]
    fn the_largest_weights_the_trainer_allows_are_always_accepted() {
        let mut weights = Params::<f32, HIDDEN>::zeros();
        for section in weights.sections_mut().into_iter().take(3) {
            section.fill(crate::optimizer::WEIGHT_LIMIT);
        }
        let network = round_weights(&weights).unwrap();
        assert!(network.check_ranges().is_ok());
        assert_eq!((network.feature_bias[0], network.output_weights[1][7]), (505, 127));
    }

    #[test]
    fn existing_files_and_odd_names_are_refused() {
        let folder = TempFolder::new("export-names");
        let checkpoint = checkpoint_with(hand_made());
        let path = folder.path("a.talnet");
        write_network(&checkpoint, &path).unwrap();
        assert!(write_network(&checkpoint, &path).unwrap_err().contains("already exists"));
        assert!(write_network(&checkpoint, &folder.path("a.bin")).unwrap_err().contains(".talnet"));
        assert!(write_network(&checkpoint, &folder.path("missing/a.talnet")).unwrap_err().contains("cannot write"));
        assert_eq!(fs::read_dir(folder.root()).unwrap().count(), 1);
    }

    #[test]
    fn going_back_to_decimals_undoes_everything_but_the_rounding() {
        let weights: Params<f32, HIDDEN> = starting_weights(&mut Rng::new(8));
        let network = round_weights(&weights).unwrap();
        let back = back_to_decimals(&network);
        assert_eq!(round_weights(&back).unwrap(), network);
        let half_a_step = [0.5 / 255.0, 0.5 / 255.0, 0.5 / 64.0, 0.5 / (255.0 * 64.0)];
        for ((a, b), most) in weights.sections().into_iter().zip(back.sections()).zip(half_a_step) {
            assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() <= most + 1e-6));
        }
        assert_eq!(back.w1.len(), INPUTS);
    }
}
