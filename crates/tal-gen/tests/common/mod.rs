//! Helpers shared by the tests that run the finished program.

use std::collections::BTreeMap;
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

    pub fn is_empty(&self) -> bool {
        fs::read_dir(&self.0).unwrap().next().is_none()
    }

    /// The `tal-gen` program, ready to be run inside this folder.
    pub fn program(&self) -> Command {
        let mut program = Command::new(env!("CARGO_BIN_EXE_tal-gen"));
        program.current_dir(&self.0);
        program
    }

    /// Runs `tal-gen selfplay` with these settings. It must succeed.
    pub fn run_ok(&self, settings: &str) {
        let done = self.program().arg("selfplay").args(settings.split_whitespace()).output().unwrap();
        let messages = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success(), "tal-gen selfplay {settings}\n{messages}");
    }

    /// Runs `tal-gen selfplay` with these settings. It must fail with this
    /// exit code. Returns what it said.
    pub fn run_fail(&self, code: i32, settings: &str) -> String {
        let done = self.program().arg("selfplay").args(settings.split_whitespace()).output().unwrap();
        let messages = String::from_utf8_lossy(&done.stderr).into_owned();
        assert_eq!(done.status.code(), Some(code), "tal-gen selfplay {settings}\n{messages}");
        messages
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
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

/// All the records in a data file. Every one must be well-formed.
pub fn read_records(path: &Path) -> Vec<Record> {
    let bytes = fs::read(path).unwrap();
    assert_eq!(bytes.len() % RECORD_BYTES, 0, "not a whole number of records");
    bytes.chunks(RECORD_BYTES).map(|chunk| Record::from_bytes(chunk).unwrap()).collect()
}
