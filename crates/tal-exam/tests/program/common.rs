//! Running the program, and the made-up games and positions for it.

use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tal_core::position::Position;
use tal_data::blocklist::{position_key, BlockList};

/// An empty folder for one test, where the program is run. It is removed when
/// the test succeeds. After a failure it stays, so one can look inside.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tal-exam-{name}"));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.path(name), content).unwrap();
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// The names of all files in the folder, in alphabetical order.
    pub fn files(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<String> =
            entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    /// `tal-exam` with these arguments, ready to be run inside this folder.
    pub fn tal_exam(&self, arguments: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tal-exam"));
        command.current_dir(&self.0).args(arguments.split_whitespace());
        command
    }

    /// The rows of a table, taken apart into their columns.
    pub fn rows(&self, name: &str) -> Vec<Vec<String>> {
        let text = self.read(name);
        let table = text.lines().skip_while(|line| line.starts_with('#')).skip(1);
        table.map(|row| row.split('\t').map(String::from).collect()).collect()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

/// Runs a command with this text on its standard input.
pub fn feed(mut command: Command, input: &[u8]) -> Output {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    // The program may stop reading early. That is its right.
    let _ = child.stdin.take().unwrap().write_all(input);
    child.wait_with_output().unwrap()
}

/// Checks that a run went well. Returns what the program printed.
#[track_caller]
pub fn succeeded(done: Output) -> String {
    assert!(done.status.success(), "it failed:\n{}", String::from_utf8_lossy(&done.stderr));
    String::from_utf8(done.stdout).unwrap()
}

/// Checks that a run failed with this exit code. Returns its complaint.
#[track_caller]
pub fn failed(done: Output, exit_code: i32) -> String {
    let complaint = String::from_utf8(done.stderr).unwrap();
    assert_eq!(done.status.code(), Some(exit_code), "it said:\n{complaint}");
    complaint
}

#[track_caller]
pub fn succeed(mut command: Command) -> String {
    succeeded(command.output().unwrap())
}

#[track_caller]
pub fn fail(mut command: Command, exit_code: i32) -> String {
    failed(command.output().unwrap(), exit_code)
}

/// A block-list with exactly these positions on it.
pub fn block_list(fens: &[&str]) -> Vec<u8> {
    let keys = fens.iter().map(|fen| position_key(&Position::from_fen(fen).unwrap()).unwrap());
    BlockList::from_keys(keys.collect()).to_bytes()
}

/// The pretend judge, `examples/fake_judge.rs`.
pub fn fake_judge() -> PathBuf {
    let programs = Path::new(env!("CARGO_BIN_EXE_tal-exam")).parent().unwrap();
    let program = programs.join("examples").join(format!("fake_judge{EXE_SUFFIX}"));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fake_judge.rs");
    let changed = |file: &Path| fs::metadata(file).and_then(|about| about.modified()).ok();
    // Cargo builds it for "cargo test", but not when only some of the tests
    // are asked for, by "--test" or by name. A name after "--" is fine.
    assert!(
        changed(&program) >= changed(&source),
        "{} is missing or out of date. Run 'cargo test -p tal-exam', or 'cargo test -p tal-exam -- <part of a name>'",
        program.display()
    );
    program
}
