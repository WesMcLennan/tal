//! Artificial data, for testing the trainer. **Never for a real network.**
//!
//! The positions come from games in which both sides play random legal moves.
//! The scores come from Tal's own hand-typed evaluation. A network trained on
//! this can at best copy the evaluation it is supposed to replace, on
//! positions no sensible game would reach. That is useless for playing, but
//! useful for testing: the right answers are known exactly, and a file can be
//! made in seconds.
//!
//! So that nobody mistakes it for real data, every example is marked with
//! source value 0, the manifest next to the data file (see `manifest`) starts
//! with a warning, and `train`, `baseline`, `export` and `check-net` all point
//! it out. A network trained on it only gets a file whose name begins with
//! `ARTIFICIAL-`.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

use tal_core::eval::{Evaluator, PstEval};
use tal_core::movegen::legal_moves;
use tal_core::nnue::RunningChecksum;
use tal_core::position::Position;
use tal_data::record::{Record, RECORD_BYTES, RESULT_UNKNOWN, SOURCE_TEST_DATA};
use tal_data::rng::Rng;

use crate::manifest;

/// Shown and logged whenever artificial data is involved.
pub const ARTIFICIAL_WARNING: &str = "WARNING: this data includes ARTIFICIAL TEST DATA (source value 0). \
     A network trained on it is for testing the trainer only and must never play a recorded game.";

/// How the file name of a network has to begin if any artificial data went
/// into it. A network file has no room for remarks, and a warning on the
/// screen is lost once the program has ended.
pub const ARTIFICIAL_NAME: &str = "ARTIFICIAL-";

/// A random game is cut off after this many single moves.
const LONGEST_GAME: u32 = 200;

/// On average one in this many positions of a game is kept. Neighbouring
/// positions are nearly the same, so keeping all of them would add little.
const KEEP_ONE_IN: u64 = 8;

/// Makes `count` artificial examples and hands them to `save` one by one.
/// The same seed always gives the same examples.
pub fn make_examples(
    count: u64,
    seed: u64,
    mut save: impl FnMut(&Record) -> Result<(), String>,
) -> Result<(), String> {
    let mut rng = Rng::new(seed);
    let mut evaluation = PstEval::new();
    let mut made = 0;
    while made < count {
        let mut pos = Position::startpos();
        for _ in 0..LONGEST_GAME {
            let moves = legal_moves(&pos);
            if moves.is_empty() || pos.halfmove_clock() >= 100 || pos.is_insufficient_material() {
                break;
            }
            let mv = moves.get(rng.below(moves.len() as u64) as usize);
            pos = pos.play(mv).ok_or("the move generator listed an illegal move")?;
            if made < count && rng.below(KEEP_ONE_IN) == 0 {
                // Both the evaluation and the record count from the side to
                // move's point of view.
                let score = evaluation.evaluate(&pos);
                save(&Record::from_position(&pos, score, RESULT_UNKNOWN, 0, SOURCE_TEST_DATA)?)?;
                made += 1;
            }
        }
    }
    Ok(())
}

/// Writes an artificial data file, and next to it a manifest that says what
/// it is. Refuses to replace existing files.
pub fn write_file(path: &Path, count: u64, seed: u64) -> Result<String, String> {
    if count == 0 {
        return Err("a data file needs at least one example".to_string());
    }
    let manifest = manifest::path_for(path);
    for file in [path, &manifest] {
        if file.exists() {
            return Err(format!("{} already exists. Choose another name or delete it first", file.display()));
        }
    }
    let name = path
        .file_name()
        .ok_or_else(|| format!("{} is not the name of a file", path.display()))?
        .to_string_lossy()
        .into_owned();

    let cannot_write = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    let mut out = BufWriter::new(File::create_new(path).map_err(cannot_write)?);
    let mut checksum = RunningChecksum::new();
    make_examples(count, seed, |record| {
        let bytes = record.to_bytes();
        checksum.add(&bytes);
        out.write_all(&bytes).map_err(cannot_write)
    })?;
    out.flush().map_err(cannot_write)?;

    let text = format!(
        "# ARTIFICIAL TEST DATA. NEVER TRAIN A NETWORK THAT WILL PLAY ON THIS FILE.\n\
         #\n\
         # What it is: positions reached by playing random legal moves, scored by Tal's\n\
         # own hand-typed evaluation. It exists to test the trainer. Every example is\n\
         # marked with source value {SOURCE_TEST_DATA}.\n\
         \n\
         data_file = {name}\n\
         program = tal-train {} make-test-data\n\
         count = {count}\n\
         seed = {seed}\n\
         data_bytes = {}\n\
         data_checksum_fnv1a = {:016x}\n",
        env!("CARGO_PKG_VERSION"),
        count * RECORD_BYTES as u64,
        checksum.value()
    );
    fs::write(&manifest, &text).map_err(|e| format!("cannot write {}: {e}", manifest.display()))?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{DataFile, Split};
    use crate::testing::TempFolder;
    use tal_core::nnue::checksum;

    fn collect(count: u64, seed: u64) -> Vec<Record> {
        let mut records = Vec::new();
        make_examples(count, seed, |record| {
            records.push(*record);
            Ok(())
        })
        .unwrap();
        records
    }

    #[test]
    fn examples_are_legal_varied_and_marked_as_test_data() {
        let records = collect(2000, 3);
        assert_eq!(records.len(), 2000);
        let mut evaluation = PstEval::new();
        for record in &records {
            assert_eq!(record.source, SOURCE_TEST_DATA);
            assert_eq!(record.result, RESULT_UNKNOWN);
            // `to_position` refuses illegal positions.
            let pos = record.to_position().unwrap();
            assert_eq!(evaluation.evaluate(&pos), i32::from(record.score));
        }
        let count = |test: &dyn Fn(&Record) -> bool| records.iter().filter(|r| test(r)).count();
        assert!((700..1300).contains(&count(&|r| r.black_to_move)), "both sides to move");
        assert!(count(&|r| r.score > 100) > 300 && count(&|r| r.score < -100) > 300, "both signs");
        assert!(count(&|r| r.piece_count() < 16) > 100 && count(&|r| r.piece_count() > 28) > 100);
        let mut different: Vec<[u8; 32]> = records.iter().map(Record::to_bytes).collect();
        different.sort_unstable();
        different.dedup();
        assert!(different.len() > 1950, "only {} different examples", different.len());
    }

    #[test]
    fn the_seed_decides_everything() {
        assert_eq!(collect(300, 1), collect(300, 1));
        assert_ne!(collect(300, 1), collect(300, 2));
        // Asking for more continues the same row of examples.
        assert_eq!(collect(300, 1), collect(500, 1)[..300]);
    }

    #[test]
    fn the_file_comes_with_a_warning_and_nothing_is_overwritten() {
        let folder = TempFolder::new("artificial");
        let path = folder.path("try.bin");
        let text = write_file(&path, 500, 9).unwrap();
        assert_eq!(fs::read_to_string(folder.path("try.bin.manifest.txt")).unwrap(), text);
        assert!(text.starts_with("# ARTIFICIAL TEST DATA. NEVER"));
        assert!(text.contains("\ncount = 500\nseed = 9\n"));
        assert!(!text.contains(&folder.root().display().to_string()), "no folder names in the record");

        let bytes = fs::read(&path).unwrap();
        assert!(text.contains(&format!("{:016x}", checksum(&bytes))));
        let expected: Vec<u8> = collect(500, 9).iter().flat_map(|r| r.to_bytes()).collect();
        assert_eq!(bytes, expected);
        // The trainer accepts the file and knows it for what it is.
        let split = Split { train: 0..400, validation: 400..500 };
        let found = DataFile::open(&path).unwrap().check(&split, None).unwrap();
        assert_eq!((found.train.sources, found.validation.sources), ([400, 0, 0, 0], [100, 0, 0, 0]));

        assert!(write_file(&path, 10, 1).unwrap_err().contains("already exists"));
        fs::remove_file(&path).unwrap();
        assert!(write_file(&path, 10, 1).unwrap_err().contains("already exists"), "the manifest is still there");
        assert!(!path.exists());
        assert!(write_file(&folder.path("none.bin"), 0, 1).is_err());
        assert!(write_file(&folder.path("no-such-folder/x.bin"), 10, 1).is_err());
    }
}
