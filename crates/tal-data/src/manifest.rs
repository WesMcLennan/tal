//! The note that goes with every data file: its manifest.
//!
//! A file of training examples is just numbers. Nothing in it says where it
//! came from, or whether the run that made it went well. So every command
//! that writes data also writes a small text file next to it, the manifest,
//! that says how the data was made:
//!
//! ```text
//! [filter-lichess]
//! status: VALID
//! seed: 7
//! kept: 120034
//! ```
//!
//! There is one `name: value` pair on each line, so a person can read it
//! and a program can check it. The status is one of three words:
//!
//! * `VALID` - finished, and every check passed;
//! * `INVALID` - finished, but a check failed. The data must not be used;
//! * `INCOMPLETE` - written at the start of a long job. If it is still there
//!   afterwards, the job was interrupted. The data must not be used.
//!
//! When one command works on the output of another, it copies that manifest
//! and adds its own part below. The final file then carries its whole history.
//!
//! Two things are left out on purpose. The time of the run, because the same
//! input and seed must give the same bytes. And folder names, because these
//! notes end up in a public repository and folder names can hold a person's
//! name. Files are identified by name, size and fingerprint instead.

use std::fmt::Display;
use std::fs;
use std::path::{Path, PathBuf};

use crate::sha256::sha256;

pub const VALID: &str = "VALID";
pub const INVALID: &str = "INVALID";
pub const INCOMPLETE: &str = "INCOMPLETE";

/// The name of the line in a pool's manifest that says how many records are its
/// validation set. They are the last ones. `tal-train` looks for this line, so
/// that nobody has to copy the number by hand.
pub const VALIDATION_LINE: &str = "validation set, records at the end";

/// The name of the line with the fingerprint of exactly these records. With it
/// `tal-train` finds out if the number is wrong.
pub const VALIDATION_SHA256_LINE: &str = "validation set, sha256 of these records";

/// The program that is running, to say in a manifest what made the data.
///
/// The version number is not enough for that. It only changes with a release,
/// and many builds with different source code carry the same one. So the
/// manifest also names the commit (the saved state of the source code in git)
/// that the program was built from, as found by `crates/build-commit.rs`, and
/// the fingerprint of the program file, which is another one for every build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    file: String,
    sha256: String,
}

impl Program {
    /// Looks at the file this program was started from. To be called when a
    /// command starts: by the time a long one ends, a newer build may have
    /// taken the place of the file.
    pub fn running() -> Result<Program, String> {
        let trouble = |e: std::io::Error| format!("cannot read the file of this program itself: {e}");
        let path = std::env::current_exe().map_err(trouble)?;
        let bytes = fs::read(&path).map_err(trouble)?;
        Ok(Program { file: bare_name(&path), sha256: sha256(&bytes) })
    }
}

/// One command's part of a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    command: String,
    entries: Vec<(String, String)>,
}

impl Manifest {
    pub fn new(command: &str, status: &str, program: &Program) -> Manifest {
        let mut manifest = Manifest { command: command.to_string(), entries: Vec::new() };
        manifest.add("status", status);
        manifest.add("program", concat!("tal-data ", env!("CARGO_PKG_VERSION")));
        manifest.add("program commit", env!("TAL_COMMIT"));
        manifest.add("program file", &program.file);
        manifest.add("program sha256", &program.sha256);
        manifest
    }

    /// Adds one line. A line break inside the value would break the format,
    /// so it becomes a space.
    pub fn add(&mut self, name: &str, value: impl Display) {
        self.entries.push((name.to_string(), value.to_string().replace(['\n', '\r'], " ")));
    }

    pub fn command(&self) -> &str {
        &self.command
    }

    /// The value on the line called `name`.
    pub fn get(&self, name: &str) -> Result<&str, String> {
        self.entries
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .ok_or_else(|| format!("the manifest has no line '{name}'"))
    }

    /// The value on the line called `name`, which must be a whole number.
    pub fn number(&self, name: &str) -> Result<u64, String> {
        let value = self.get(name)?;
        value.parse().map_err(|_| format!("the manifest says '{name}: {value}', which is not a number"))
    }

    pub fn to_text(&self) -> String {
        let mut text = format!("[{}]\n", self.command);
        for (name, value) in &self.entries {
            text.push_str(&format!("{name}: {value}\n"));
        }
        text
    }

    /// Reads a manifest that has exactly one part.
    pub fn from_text(text: &str) -> Result<Manifest, String> {
        let mut lines = text.lines();
        let command = lines
            .next()
            .and_then(|line| line.strip_prefix('[')?.strip_suffix(']'))
            .ok_or("this is not a tal-data manifest (it does not start with [command])")?;
        let mut manifest = Manifest { command: command.to_string(), entries: Vec::new() };
        for line in lines {
            let (name, value) =
                line.split_once(": ").ok_or_else(|| format!("the manifest line '{line}' has no 'name: value'"))?;
            if manifest.get(name).is_ok() {
                return Err(format!("the manifest has two lines called '{name}'"));
            }
            manifest.entries.push((name.to_string(), value.to_string()));
        }
        Ok(manifest)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        fs::write(path, self.to_text()).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    pub fn load(path: &Path) -> Result<Manifest, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Manifest::from_text(&text).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// The manifest of a single file stands next to it: the one for `pool.bin`
/// is `pool.bin.manifest.txt`.
pub fn beside(file: &Path) -> PathBuf {
    with_ending(file, ".manifest.txt")
}

/// `pool.bin` with ".partial" added is `pool.bin.partial`.
pub fn with_ending(file: &Path, ending: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(ending);
    PathBuf::from(name)
}

/// A file's name without its folders.
pub fn bare_name(file: &Path) -> String {
    file.file_name().map_or_else(|| "?".to_string(), |name| name.to_string_lossy().into_owned())
}

/// Gets ready to write `file`: makes its folder if needed, and refuses if
/// the file or its manifest is already there. Nothing is ever overwritten:
/// some of these files take long to make.
pub fn prepare_output(file: &Path) -> Result<(), String> {
    for path in [file.to_path_buf(), beside(file)] {
        if path.exists() {
            return Err(format!(
                "{} already exists. Nothing is overwritten: move it away or choose another name",
                path.display()
            ));
        }
    }
    match file.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => {
            fs::create_dir_all(folder).map_err(|e| format!("cannot make the folder {}: {e}", folder.display()))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_reads_back_the_same() {
        let program = Program::running().unwrap();
        let mut manifest = Manifest::new("filter-lichess", VALID, &program);
        manifest.add("seed", 7u64);
        manifest.add("input name", "a: strange, name");
        manifest.add("two lines", "one\ntwo");
        let back = Manifest::from_text(&manifest.to_text()).unwrap();
        assert_eq!(back, manifest);
        assert_eq!(back.command(), "filter-lichess");
        assert_eq!(back.get("status"), Ok(VALID));
        assert_eq!(back.number("seed"), Ok(7));
        assert_eq!(back.get("input name"), Ok("a: strange, name"));
        assert_eq!(back.get("two lines"), Ok("one two"));
        assert!(back.get("depth").unwrap_err().contains("'depth'"));
        assert!(back.number("status").is_err());
    }

    #[test]
    fn a_manifest_says_which_build_of_the_program_made_the_data() {
        let program = Program::running().unwrap();
        let manifest = Manifest::new("shuffle", VALID, &program);
        // Here the running program is the one that holds these tests.
        let path = std::env::current_exe().unwrap();
        assert_eq!(manifest.get("program file").unwrap(), path.file_name().unwrap().to_str().unwrap());
        assert_eq!(manifest.get("program sha256").unwrap(), sha256(&fs::read(&path).unwrap()));
        assert!(manifest.get("program").unwrap().starts_with("tal-data 0."));
    }

    #[test]
    fn damaged_manifests_are_refused() {
        for text in ["", "status: VALID\n", "[a]\nno value\n", "[a]\nx: 1\nx: 2\n", "[a]\nx: 1\n\n[b]\ny: 2\n"] {
            assert!(Manifest::from_text(text).is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn the_manifest_stands_next_to_its_file() {
        assert_eq!(beside(Path::new("data/pool.bin")), Path::new("data/pool.bin.manifest.txt"));
        assert_eq!(bare_name(Path::new("/home/ann/data/pool.bin")), "pool.bin");
    }
}
