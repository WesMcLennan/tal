//! Checkpoints: saving everything a training run needs to go on later.
//!
//! Training takes long enough for something to get in the way: a flat
//! battery, a crash, or somebody who needs the laptop. So after every pass
//! over the data the whole state of the run is written to a file. A run that
//! is continued from there ends with exactly the same bytes as one that was
//! never interrupted. That only works if nothing is left out:
//!
//! * the weights,
//! * the optimiser's notes for every weight,
//! * how many passes and steps are done (this decides the learning rate),
//! * the state of the random-number generator (this decides the order of the
//!   examples in the passes still to come),
//! * the settings, a fingerprint of the fixed parts of the recipe (see
//!   `recipe`), and enough about the data to notice if the file changed.
//!
//! Nothing that depends on the clock or on the number of threads is saved.
//! That is why two checkpoints can be compared byte for byte.
//!
//! # The file
//!
//! All numbers are little-endian.
//!
//! | Bytes | Content |
//! |---|---|
//! | 8 | the text `TALTRN03` |
//! | 8 | fingerprint of the fixed parts of the recipe |
//! | 10 x 8 | the settings, in the order of `Settings` |
//! | 8 | size of the data file in bytes |
//! | 2 x 56 | what the training part and the validation part hold |
//! | 8, 8 | passes done, steps done |
//! | 4 x 8 | state of the random-number generator |
//! | 8 | validation loss after the last pass |
//! | 2 x 8 | the optimiser's two running products |
//! | 8 | number of weights |
//! | 3 x weights x 4 | the weights, then the optimiser's two notes for each |
//! | 8 | checksum of everything before it (FNV-1a, 64 bits) |

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use tal_core::nnue::{checksum, HIDDEN};

use crate::data::{Batches, PartSummary, SOURCES};
use crate::network::Params;
use crate::optimizer::AdamW;
use crate::settings::Settings;

/// The first bytes of every checkpoint. The number at the end must go up
/// whenever the file or the arithmetic of the training changes, so that an
/// old run is refused instead of being continued differently.
pub const MAGIC: [u8; 8] = *b"TALTRN03";

const WEIGHTS: usize = Params::<f32, HIDDEN>::COUNT;

/// Exact size of a checkpoint file.
const FILE_BYTES: usize = 8 + 8 + 10 * 8 + 8 + 2 * PART_BYTES + 2 * 8 + 4 * 8 + 8 + 2 * 8 + 8 + 3 * WEIGHTS * 4 + 8;
const PART_BYTES: usize = (3 + SOURCES) * 8;

/// The state of a training run between two passes.
#[derive(Clone, Debug, PartialEq)]
pub struct Checkpoint {
    /// `recipe::fingerprint` of the program that started the run.
    pub recipe: u64,
    pub settings: Settings,
    pub data_bytes: u64,
    pub train: PartSummary,
    pub validation: PartSummary,
    pub passes_done: u32,
    pub steps_done: u64,
    pub rng: [u64; 4],
    pub validation_loss: f64,
    pub weights: Params<f32, HIDDEN>,
    pub optimizer: AdamW<HIDDEN>,
}

impl Checkpoint {
    /// True once all the passes in the settings are done.
    pub fn is_finished(&self) -> bool {
        self.passes_done == self.settings.passes
    }

    /// How many of the examples, in both parts together, are artificial.
    pub fn artificial_examples(&self) -> u64 {
        self.train.sources[0] + self.validation.sources[0]
    }

    /// How many are not, so that a network that will play might be trained
    /// on them.
    pub fn real_examples(&self) -> u64 {
        self.train.examples + self.validation.examples - self.artificial_examples()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(FILE_BYTES);
        out.extend_from_slice(&MAGIC);
        let s = &self.settings;
        for number in [
            self.recipe,
            s.train,
            s.validation,
            u64::from(s.passes),
            u64::from(s.batch),
            s.block,
            s.first_rate.to_bits(),
            s.last_rate.to_bits(),
            s.decay.to_bits(),
            s.lambda.to_bits(),
            s.seed,
            self.data_bytes,
        ] {
            out.extend_from_slice(&number.to_le_bytes());
        }
        for part in [&self.train, &self.validation] {
            out.extend_from_slice(&part.examples.to_le_bytes());
            for count in part.sources {
                out.extend_from_slice(&count.to_le_bytes());
            }
            out.extend_from_slice(&part.unknown_results.to_le_bytes());
            out.extend_from_slice(&part.checksum.to_le_bytes());
        }
        out.extend_from_slice(&u64::from(self.passes_done).to_le_bytes());
        out.extend_from_slice(&self.steps_done.to_le_bytes());
        for number in self.rng {
            out.extend_from_slice(&number.to_le_bytes());
        }
        for number in [self.validation_loss, self.optimizer.beta1_power, self.optimizer.beta2_power] {
            out.extend_from_slice(&number.to_le_bytes());
        }
        out.extend_from_slice(&(WEIGHTS as u64).to_le_bytes());
        for numbers in [&self.weights, &self.optimizer.average, &self.optimizer.average_square] {
            for section in numbers.sections() {
                for x in section {
                    out.extend_from_slice(&x.to_le_bytes());
                }
            }
        }
        let sum = checksum(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        out
    }

    /// Reads a checkpoint back, refusing anything damaged or impossible.
    pub fn from_bytes(bytes: &[u8]) -> Result<Checkpoint, String> {
        if bytes.len() < 8 || bytes[..8] != MAGIC {
            return Err("this is not a checkpoint of this version of tal-train".to_string());
        }
        if bytes.len() != FILE_BYTES {
            return Err(format!("a checkpoint is {FILE_BYTES} bytes long, this one is {}", bytes.len()));
        }
        let (body, sum) = bytes.split_at(FILE_BYTES - 8);
        if (Reader { rest: sum }).u64() != checksum(body) {
            return Err("the checkpoint is damaged (its checksum does not match)".to_string());
        }

        let mut read = Reader { rest: &body[8..] };
        let recipe = read.u64();
        let settings = Settings {
            train: read.u64(),
            validation: read.u64(),
            passes: read.u32()?,
            batch: read.u32()?,
            block: read.u64(),
            first_rate: read.f64(),
            last_rate: read.f64(),
            decay: read.f64(),
            lambda: read.f64(),
            seed: read.u64(),
        };
        let data_bytes = read.u64();
        let mut part = || PartSummary {
            examples: read.u64(),
            sources: std::array::from_fn(|_| read.u64()),
            unknown_results: read.u64(),
            checksum: read.u64(),
        };
        let (train, validation) = (part(), part());
        let passes_done = read.u32()?;
        let steps_done = read.u64();
        let rng = std::array::from_fn(|_| read.u64());
        let validation_loss = read.f64();
        let (beta1_power, beta2_power) = (read.f64(), read.f64());
        let weights_in_file = read.u64();
        if weights_in_file != WEIGHTS as u64 {
            return Err(format!("the checkpoint holds {weights_in_file} weights, a network has {WEIGHTS}"));
        }
        let mut numbers = || {
            let mut params = Params::<f32, HIDDEN>::zeros();
            for section in params.sections_mut() {
                for x in section {
                    *x = read.f32();
                }
            }
            params
        };
        let (weights, average, average_square) = (numbers(), numbers(), numbers());
        assert!(read.rest.is_empty(), "the checkpoint reader left something unread");

        let checkpoint = Checkpoint {
            recipe,
            settings,
            data_bytes,
            train,
            validation,
            passes_done,
            steps_done,
            rng,
            validation_loss,
            weights,
            optimizer: AdamW { average, average_square, beta1_power, beta2_power },
        };
        checkpoint.check()?;
        Ok(checkpoint)
    }

    /// Refuses a state that cannot be right. A checkpoint is looked at before
    /// it is written and after it has been read, so training that has gone
    /// wrong stops at once and never becomes a network.
    fn check(&self) -> Result<(), String> {
        self.settings.check()?;
        if self.passes_done > self.settings.passes {
            return Err(format!("the checkpoint claims {} of {} passes", self.passes_done, self.settings.passes));
        }
        if self.train.examples == 0 {
            return Err("the checkpoint knows of no training examples".to_string());
        }
        // The learning rate follows from the number of steps, so a wrong one
        // would do harm without anybody noticing.
        let steps = Batches::new(self.train.examples, self.settings.batch).count();
        if steps.checked_mul(u64::from(self.passes_done)) != Some(self.steps_done) {
            return Err(format!(
                "the checkpoint does not add up: {} steps in {} passes of {steps} steps",
                self.steps_done, self.passes_done
            ));
        }
        if self.rng == [0; 4] {
            return Err("the checkpoint has no random-number state".to_string());
        }
        let notes = &self.optimizer;
        let weights = [&self.weights, &notes.average, &notes.average_square];
        if !(self.validation_loss.is_finite() && weights.iter().all(|numbers| numbers.all_finite())) {
            return Err("some weights or the loss are not normal numbers any more. The training went wrong".to_string());
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Checkpoint, String> {
        let bytes = fs::read(path).map_err(|e| format!("cannot read the checkpoint {}: {e}", path.display()))?;
        Checkpoint::from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes the checkpoint into the folder of its run.
    pub fn save(&self, run: &Path) -> Result<PathBuf, String> {
        self.check().map_err(|e| format!("the state after pass {} is not saved: {e}", self.passes_done))?;
        let path = run.join(file_name(self.passes_done));
        write_whole_file(&path, &run.join(UNFINISHED), &self.to_bytes())?;
        Ok(path)
    }
}

/// The name a checkpoint has while it is still being written.
pub const UNFINISHED: &str = "checkpoint.unfinished";

/// The name of the checkpoint after this many passes: `checkpoint-007.bin`.
pub fn file_name(passes_done: u32) -> String {
    format!("checkpoint-{passes_done:03}.bin")
}

/// Finds the checkpoint with the most passes in a run folder.
pub fn newest(run: &Path) -> Result<PathBuf, String> {
    let entries = fs::read_dir(run).map_err(|e| format!("cannot look into the run folder {}: {e}", run.display()))?;
    let mut best: Option<u32> = None;
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot look into the run folder {}: {e}", run.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let number = name.strip_prefix("checkpoint-").and_then(|rest| rest.strip_suffix(".bin"));
        if let Some(passes) = number.and_then(|digits| digits.parse::<u32>().ok()) {
            best = best.max(Some(passes));
        }
    }
    match best {
        Some(passes) => Ok(run.join(file_name(passes))),
        None => Err(format!("there is no checkpoint in {}, so there is nothing to go on from", run.display())),
    }
}

/// Writes a file so that a crash can never leave half of it behind.
///
/// The bytes go into a file with another name first. Only when all of them
/// are safely on the disk does it get its real name, which happens in a
/// single step. So the real name always stands for a complete file.
pub fn write_whole_file(path: &Path, unfinished: &Path, bytes: &[u8]) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        let mut file = File::create(unfinished)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(unfinished, path)
    };
    write().map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Reads little-endian numbers one after another. The length of the file is
/// checked beforehand, so it cannot run out.
struct Reader<'a> {
    rest: &'a [u8],
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (now, later) = self.rest.split_first_chunk::<N>().expect("the length was checked");
        self.rest = later;
        *now
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }

    /// A number that is stored in 64 bits but has to fit into 32.
    fn u32(&mut self) -> Result<u32, String> {
        let number = self.u64();
        u32::try_from(number).map_err(|_| format!("the checkpoint holds an impossible number, {number}"))
    }

    fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.take())
    }

    fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.take())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Given;
    use crate::testing::TempFolder;
    use crate::trainer::starting_weights;
    use tal_data::rng::Rng;

    /// A checkpoint in which every field has a value of its own, so that two
    /// fields swapped by mistake would be noticed. 100 examples in batches of
    /// at most 14 make 8 steps in each of the 7 passes.
    fn example() -> Checkpoint {
        let mut rng = Rng::new(3);
        let part = |start: u64| PartSummary {
            examples: start,
            sources: [start + 1, start + 2, start + 3, start + 4],
            unknown_results: start + 5,
            checksum: start + 6,
        };
        let given = Given {
            train: Some(11),
            validation: Some(12),
            passes: Some(13),
            batch: Some(14),
            block: Some(15),
            first_rate: Some(0.16),
            last_rate: Some(0.017),
            decay: Some(0.18),
            lambda: Some(0.19),
            seed: Some(20),
        };
        Checkpoint {
            recipe: 10,
            settings: given.for_new_run().unwrap(),
            data_bytes: 21,
            train: part(100),
            validation: part(200),
            passes_done: 7,
            steps_done: 56,
            rng: [24, 25, 26, 27],
            validation_loss: 0.28,
            weights: starting_weights(&mut rng),
            optimizer: AdamW {
                average: starting_weights(&mut rng),
                average_square: starting_weights(&mut rng),
                beta1_power: 0.29,
                beta2_power: 0.30,
            },
        }
    }

    #[test]
    fn a_checkpoint_reads_back_exactly() {
        let checkpoint = example();
        let bytes = checkpoint.to_bytes();
        assert_eq!(bytes.len(), FILE_BYTES);
        let back = Checkpoint::from_bytes(&bytes).unwrap();
        assert!(back == checkpoint, "something came back different");
        assert_eq!(back.to_bytes(), bytes);
        assert_eq!(back.artificial_examples(), 101 + 201);
        assert!(!back.is_finished());
    }

    #[test]
    fn damaged_checkpoints_are_refused() {
        let good = example().to_bytes();
        let error = |bytes: &[u8]| Checkpoint::from_bytes(bytes).expect_err("this should have been refused");

        assert!(error(&[]).contains("not a checkpoint"));
        assert!(error(b"TALNET01 and more").contains("not a checkpoint"));
        // A run of an older version, which went through the data differently.
        assert!(error(&[b"TALTRN02", &good[8..]].concat()).contains("this version"));
        assert!(error(&good[..good.len() - 1]).contains("bytes long"));
        for at in [8, 100, 5_000, good.len() / 2, good.len() - 9, good.len() - 1] {
            let mut bad = good.clone();
            bad[at] ^= 1;
            assert!(error(&bad).contains("damaged"), "a change at byte {at}");
        }

        // Undamaged files that say something impossible. The checksum is
        // right, so only the checks behind it can notice.
        let error_after = |change: &dyn Fn(&mut Checkpoint)| {
            let mut wrong = example();
            change(&mut wrong);
            error(&wrong.to_bytes())
        };
        for (change, message) in IMPOSSIBLE {
            assert!(error_after(change).contains(message), "{message}");
        }
    }

    type Change = fn(&mut Checkpoint);

    /// States that cannot be right, and what the refusal says about them.
    const IMPOSSIBLE: &[(Change, &str)] = &[
        (|c| c.settings.batch = 0, "--batch"),
        (|c| c.passes_done = 14, "14 of 13 passes"),
        (|c| c.train.examples = 0, "no training examples"),
        (|c| c.steps_done = 57, "57 steps in 7 passes of 8 steps"),
        (|c| c.passes_done = 6, "56 steps in 6 passes of 8 steps"),
        (|c| c.rng = [0; 4], "random-number"),
        (|c| c.validation_loss = f64::NAN, "not normal numbers"),
        (|c| c.weights.w1[767][127] = f32::NAN, "not normal numbers"),
        (|c| c.weights.b1[0] = f32::INFINITY, "not normal numbers"),
        (|c| c.weights.w2[1][127] = f32::NEG_INFINITY, "not normal numbers"),
        (|c| c.weights.b2 = f32::NAN, "not normal numbers"),
        (|c| c.optimizer.average.w1[5][5] = f32::NAN, "not normal numbers"),
        (|c| c.optimizer.average_square.b2 = f32::INFINITY, "not normal numbers"),
    ];

    #[test]
    fn a_state_that_cannot_be_right_is_never_saved() {
        let folder = TempFolder::new("checkpoint-broken");
        for (change, message) in IMPOSSIBLE {
            let mut wrong = example();
            change(&mut wrong);
            let error = wrong.save(folder.root()).expect_err(message);
            assert!(error.contains(message), "{error}");
            assert_eq!(fs::read_dir(folder.root()).unwrap().count(), 0, "a file was left behind");
        }
        example().save(folder.root()).unwrap();
    }

    #[test]
    fn saving_uses_the_number_of_passes_and_the_newest_one_is_found() {
        let folder = TempFolder::new("checkpoint");
        assert!(newest(folder.root()).unwrap_err().contains("no checkpoint"));
        assert!(newest(&folder.path("missing")).is_err());

        let after = |passes: u32| Checkpoint { passes_done: passes, steps_done: 8 * u64::from(passes), ..example() };
        for passes in [2, 10, 9] {
            after(passes).save(folder.root()).unwrap();
        }
        // Leftovers and strangers must not be mistaken for a checkpoint.
        for name in [UNFINISHED, "checkpoint-99.bin.old", "checkpoint-x.bin", "checkpoint-.bin", "11.bin"] {
            fs::write(folder.path(name), b"nonsense").unwrap();
        }
        let path = newest(folder.root()).unwrap();
        assert_eq!(path, folder.path("checkpoint-010.bin"));
        assert_eq!(Checkpoint::load(&path).unwrap().passes_done, 10);

        // Saving again goes through the leftover name and cleans it up.
        after(11).save(folder.root()).unwrap();
        assert!(!folder.path(UNFINISHED).exists());
        assert_eq!(newest(folder.root()).unwrap(), folder.path("checkpoint-011.bin"));
    }

    #[test]
    fn the_real_name_only_ever_belongs_to_a_complete_file() {
        // A folder is in the way of the unfinished file, so the writing has to
        // fail. If the bytes went straight to the real name, it would not.
        let folder = TempFolder::new("checkpoint-whole");
        fs::create_dir(folder.path(UNFINISHED)).unwrap();
        assert!(example().save(folder.root()).unwrap_err().contains("checkpoint-007.bin"));
        assert!(!folder.path("checkpoint-007.bin").exists());
        fs::remove_dir(folder.path(UNFINISHED)).unwrap();
        example().save(folder.root()).unwrap();
        assert_eq!(fs::read(folder.path("checkpoint-007.bin")).unwrap(), example().to_bytes());
    }

    #[test]
    fn problems_with_files_are_reported_with_their_name() {
        let folder = TempFolder::new("checkpoint-errors");
        assert!(Checkpoint::load(&folder.path("gone.bin")).unwrap_err().contains("gone.bin"));
        fs::write(folder.path("bad.bin"), MAGIC).unwrap();
        assert!(Checkpoint::load(&folder.path("bad.bin")).unwrap_err().contains("bad.bin"));
        assert!(example().save(&folder.path("missing")).unwrap_err().contains("cannot write"));
    }
}
