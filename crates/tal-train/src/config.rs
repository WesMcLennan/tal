//! `config.txt`: everything that is needed to do a training run again.
//!
//! It is written once, at the start of the run, and published with the
//! results. So no folder names go into it, only the names of files.

use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::artificial::ARTIFICIAL_WARNING;
use crate::checkpoint::Checkpoint;
use crate::data::{Batches, DataFile, Split, SOURCE_NAMES};

/// Everything that is needed to do this run again.
pub fn config_text(
    state: &Checkpoint,
    data: &DataFile,
    split: &Split,
    threads: usize,
    blocklist: &str,
    manifest: Option<&str>,
) -> String {
    let s = &state.settings;
    let batches = Batches::new(state.train.examples, s.batch);
    let mut text = String::from("# One training run of tal-train: every setting, the seed and the data.\n");
    if state.artificial_examples() > 0 {
        let _ = writeln!(text, "# {ARTIFICIAL_WARNING}");
    }
    let mut section = |title: &str, lines: &[(&str, String)]| {
        let _ = write!(text, "\n# {title}\n");
        for (key, value) in lines {
            let _ = writeln!(text, "{key} = {value}");
        }
    };
    section(
        "Settings. Together with the data they decide the network, byte for byte",
        &[
            ("program", format!("tal-train {}", env!("CARGO_PKG_VERSION"))),
            ("network", "(768 -> 128) x 2 -> 1".to_string()),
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
    section(
        "The number of threads when the run was started. It changes the speed, not the result",
        &[("threads", threads.to_string())],
    );
    section(
        "The data file",
        &[
            ("data_file", data.name().to_string()),
            ("data_bytes", data.bytes().to_string()),
            ("data_examples", data.examples().to_string()),
            ("data_examples_not_used", (split.validation.start - split.train.end).to_string()),
            ("block_list", blocklist.to_string()),
        ],
    );
    for (title, name, part) in [
        ("The training part, from the start of the file", "training", &state.train),
        ("The validation part, from the end of the file", "validation", &state.validation),
    ] {
        let mut lines = vec![(format!("{name}_checksum"), format!("{:016x} (FNV-1a, 64 bits)", part.checksum))];
        for ((value, meaning), count) in SOURCE_NAMES.iter().zip(part.sources) {
            lines.push((format!("{name}_source_{value}"), format!("{count} ({meaning})")));
        }
        lines.push((format!("{name}_result_unknown"), part.unknown_results.to_string()));
        let lines: Vec<(&str, String)> = lines.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        section(title, &lines);
    }
    match manifest {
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
