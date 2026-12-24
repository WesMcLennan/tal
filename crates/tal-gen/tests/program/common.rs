//! Running the program and reading what it wrote.

use std::collections::BTreeMap;
use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tal_data::record::{Record, RECORD_BYTES};

/// An empty folder for one test, where the program is run. It is removed when
/// the test succeeds. After a failure it stays, so one can look inside.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tal-gen-{name}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The names of all files in the folder, in alphabetical order.
    pub fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<String> =
            entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// `tal-gen` with these arguments, ready to be run inside this folder.
    pub fn tal_gen(&self, arguments: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tal-gen"));
        command.current_dir(&self.0).args(arguments.split_whitespace());
        command
    }

    /// The `name = value` lines of a data file's manifest.
    pub fn manifest(&self, data: &str) -> BTreeMap<String, String> {
        let text = fs::read_to_string(self.path(&format!("{data}.manifest.txt"))).unwrap();
        text.lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| line.split_once(" = ").expect("every line is 'name = value'"))
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    /// All the records in a data file. Every one must be well-formed.
    pub fn records(&self, data: &str) -> Vec<Record> {
        let bytes = fs::read(self.path(data)).unwrap();
        assert_eq!(bytes.len() % RECORD_BYTES, 0, "not a whole number of records");
        bytes.chunks(RECORD_BYTES).map(|chunk| Record::from_bytes(chunk).unwrap()).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

/// Runs a command that must succeed. Returns what it printed.
pub fn succeed(mut command: Command) -> String {
    let done = command.output().unwrap();
    assert!(done.status.success(), "{command:?} failed:\n{}", String::from_utf8_lossy(&done.stderr));
    String::from_utf8(done.stdout).unwrap()
}

/// Runs a command that must fail with this exit code. Returns its complaint.
pub fn fail(mut command: Command, exit_code: i32) -> String {
    let done = command.output().unwrap();
    let complaint = String::from_utf8(done.stderr).unwrap();
    assert_eq!(done.status.code(), Some(exit_code), "{command:?} said:\n{complaint}");
    complaint
}

/// The pretend label engine, `examples/fake_engine.rs`.
pub fn fake_engine() -> PathBuf {
    let programs = Path::new(env!("CARGO_BIN_EXE_tal-gen")).parent().unwrap();
    let program = programs.join("examples").join(format!("fake_engine{EXE_SUFFIX}"));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fake_engine.rs");
    let changed = |file: &Path| fs::metadata(file).and_then(|about| about.modified()).ok();
    // Cargo builds it for "cargo test", but not when only some of the tests
    // are asked for, by "--test" or by name. A name after "--" is fine.
    assert!(
        changed(&program) >= changed(&source),
        "{} is missing or out of date. Run 'cargo test -p tal-gen', or 'cargo test -p tal-gen -- <part of a name>'",
        program.display()
    );
    program
}
