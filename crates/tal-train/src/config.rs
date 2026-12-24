//! `config.txt`: everything that is needed to do a training run again.
//!
//! It is written once, at the start of the run, and published with the
//! results. So no folder names go into it, only the names of files.
//!
//! It has two parts. The first one holds everything that decides what network
//! comes out: the settings, the fixed parts of the recipe and the contents of
//! the data file. The second one tells how the run was started: by which
//! version of the program, with how many threads, and where the data came
//! from.

use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use tal_data::record::RECORD_BYTES;

use crate::artificial::ARTIFICIAL_WARNING;
use crate::checkpoint::Checkpoint;
use crate::data::{Batches, SOURCE_NAMES};
use crate::recipe::{fixed_parts, Program};

/// How a run was started. None of this changes the result.
pub struct Start<'a> {
    pub program: &'a Program,
    pub threads: usize,
    /// The name of the data file, without its folder.
    pub data_name: &'a str,
    /// What came of comparing the data with the block-list.
    pub blocklist: &'a str,
    /// The text of the manifest next to the data file.
    pub manifest: Option<&'a str>,
}

/// The text of `config.txt` for a new run.
pub fn config_text(state: &Checkpoint, start: &Start) -> String {
    let mut text = String::from(
        "# One training run of tal-train.\n\
         # The settings, the fixed parts of the recipe and the data together decide the\n\
         # network, byte for byte. How the run was started, at the end, does not.\n",
    );
    if state.artificial_examples() > 0 {
        let _ = writeln!(text, "# {ARTIFICIAL_WARNING}");
    }
    text + &deciding_part(state) + &starting_part(start)
}

/// Adds a title and lines of the form `name = value`.
fn section(text: &mut String, title: &str, lines: &[(&str, String)]) {
    let _ = write!(text, "\n# {title}\n");
    for (name, value) in lines {
        let _ = writeln!(text, "{name} = {value}");
    }
}

/// The part that decides what network comes out. It follows from the
/// checkpoint and the program alone.
pub fn deciding_part(state: &Checkpoint) -> String {
    let mut text = String::new();
    let s = &state.settings;
    let batches = Batches::new(state.train.examples, s.batch);
    section(
        &mut text,
        "Settings",
        &[
            ("seed", s.seed.to_string()),
            ("training_examples_asked_for", s.train.to_string()),
            ("training_examples", state.train.examples.to_string()),
            ("validation_examples", s.validation.to_string()),
            ("passes", s.passes.to_string()),
            ("batch", s.batch.to_string()),
            ("batches_are_between", format!("{} and {} examples", batches.smallest(), batches.largest())),
            ("block", s.block.to_string()),
            ("learning_rate_first", s.first_rate.to_string()),
            ("learning_rate_last", s.last_rate.to_string()),
            ("weight_decay", s.decay.to_string()),
            ("lambda", s.lambda.to_string()),
            ("steps_per_pass", batches.count().to_string()),
            ("steps", (batches.count() * u64::from(s.passes)).to_string()),
        ],
    );
    section(&mut text, "Fixed parts of the recipe. They can only be changed in the program itself", &fixed_parts());

    let examples = state.data_bytes / RECORD_BYTES as u64;
    let not_used = examples - state.train.examples - state.validation.examples;
    section(
        &mut text,
        "The data",
        &[
            ("data_bytes", state.data_bytes.to_string()),
            ("data_examples", examples.to_string()),
            ("data_examples_not_used", not_used.to_string()),
        ],
    );
    for (title, name, part) in [
        ("The training part, from the start of the data file", "training", &state.train),
        ("The validation part, from the end of the data file", "validation", &state.validation),
    ] {
        let mut lines = vec![(format!("{name}_checksum"), format!("{:016x} (FNV-1a, 64 bits)", part.checksum))];
        for ((value, meaning), count) in SOURCE_NAMES.iter().zip(part.sources) {
            lines.push((format!("{name}_source_{value}"), format!("{count} ({meaning})")));
        }
        lines.push((format!("{name}_result_unknown"), part.unknown_results.to_string()));
        let lines: Vec<(&str, String)> = lines.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        section(&mut text, title, &lines);
    }
    text
}

/// Makes sure that the record of a run still tells the truth before the run
/// goes on. `config` is what `config.txt` holds now. Every line that decides
/// the network must still be in it. More lines, such as a remark, do no harm.
///
/// The run itself does not need this file: everything is in the checkpoint
/// too. But the file is what gets published, and nobody could tell later that
/// it describes something else.
pub fn check_config(config: &str, state: &Checkpoint) -> Result<(), String> {
    // Titles and empty lines say nothing about the run.
    let needed = deciding_part(state);
    let mut needed = needed.lines().filter(|line| line.contains(" = "));
    match needed.find(|line| !config.lines().any(|old| old == *line)) {
        None => Ok(()),
        Some(missing) => Err(format!(
            "config.txt no longer says what this run is: it should have the line '{missing}'. It is the public \
             record of the run, so the run does not go on without it. Put the file back as it was, or start a new \
             run in another folder"
        )),
    }
}

/// The part about how the run was started.
fn starting_part(start: &Start) -> String {
    let mut text = String::new();
    let mut lines = start.program.parts().to_vec();
    lines.push(("threads", start.threads.to_string()));
    lines.push(("data_file", start.data_name.to_string()));
    lines.push(("block_list", start.blocklist.to_string()));
    section(&mut text, "How the run was started", &lines);
    match start.manifest {
        None => text.push_str(&format!("\n# There is no {MANIFEST} in the folder of the data file\n")),
        Some(manifest) => {
            let _ = write!(text, "\n# Copy of {MANIFEST} from the folder of the data file (~ is the home folder)\n");
            for line in manifest.lines() {
                let _ = writeln!(text, "{}", format!("| {line}").trim_end());
            }
        }
    }
    text
}

/// The notes about where the data came from, written by the tools that made
/// it (design 5.2).
const MANIFEST: &str = "MANIFEST.txt";

/// Reads the manifest next to the data file, if there is one. `home` is the
/// user's home folder. Its name is replaced by `~`, because the text is going
/// to be published and the folder is usually named after a person.
pub fn read_manifest(data: &Path, home: Option<&str>) -> Result<Option<String>, String> {
    let path = data.with_file_name(MANIFEST);
    match fs::read_to_string(&path) {
        Ok(text) => Ok(Some(match home {
            Some(home) if home.len() > 1 => text.replace(home.trim_end_matches('/'), "~"),
            _ => text,
        })),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;

    #[test]
    fn the_manifest_is_read_without_the_name_of_the_home_folder() {
        let folder = TempFolder::new("manifest");
        let data = folder.path("data.bin");
        assert_eq!(read_manifest(&data, Some("/Users/somebody")), Ok(None));
        fs::write(folder.path(MANIFEST), "from /Users/somebody/tal/x.zst\nsha256 abc\n").unwrap();
        for home in ["/Users/somebody", "/Users/somebody/"] {
            let text = read_manifest(&data, Some(home)).unwrap().unwrap();
            assert_eq!(text, "from ~/tal/x.zst\nsha256 abc\n");
        }
        // Without a home folder, or with the top folder as home, the text
        // stays as it is.
        for home in [None, Some("/"), Some("")] {
            let text = read_manifest(&data, home).unwrap().unwrap();
            assert_eq!(text, "from /Users/somebody/tal/x.zst\nsha256 abc\n");
        }
        fs::write(folder.path(MANIFEST), [0xff, 0xfe]).unwrap();
        assert!(read_manifest(&data, None).unwrap_err().contains(MANIFEST), "not text");
    }
}
