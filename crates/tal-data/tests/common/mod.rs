//! Help for the tests that run the real program: a folder to work in, and a
//! way to start `tal-data` and look at everything it answers.

// Each test file uses only some of this.
#![allow(dead_code)]

pub mod batches;
pub mod samples;

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// An empty folder for one test, deleted again afterwards.
pub struct Folder(PathBuf);

impl Folder {
    /// `name` must be different for every test, because tests run side by
    /// side.
    pub fn new(name: &str) -> Folder {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The same as text, for the command line.
    pub fn arg(&self, name: &str) -> String {
        self.path(name).to_str().unwrap().to_string()
    }

    /// Writes a file, making the folders it stands in.
    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    pub fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.path(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    pub fn read_text(&self, name: &str) -> String {
        String::from_utf8(self.read(name)).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What a run of the program answered.
#[derive(Debug)]
pub struct Answer {
    /// The exit code. `None` would mean it crashed.
    pub code: Option<i32>,
    pub out: String,
    pub err: String,
}

impl Answer {
    /// Checks that the run worked.
    #[track_caller]
    pub fn ok(self) -> Answer {
        assert_eq!(self.code, Some(0), "should have worked:\n{}{}", self.out, self.err);
        self
    }

    /// Checks that the run failed with this exit code and that the message
    /// contains `clue`.
    #[track_caller]
    pub fn failed(self, code: i32, clue: &str) -> Answer {
        assert_eq!(self.code, Some(code), "wrong exit code:\n{}{}", self.out, self.err);
        assert!(self.err.contains(clue), "the message should contain '{clue}':\n{}", self.err);
        self
    }
}

/// The command line of `filter-lichess` for sample lines, with the depth
/// cut-off 24. What it says about the file they come from is made up, except
/// for the number of lines.
pub fn filter_args(list: &str, out: &str, scores_from: &str, seed: &str, lines: usize) -> Vec<String> {
    [
        ["filter-lichess"].as_slice(),
        &["--blocklist", list, "--out", out],
        &["--min-depth", "24", "--point-of-view", scores_from, "--seed", seed],
        &["--input-name", "samples.jsonl.zst", "--input-date", "2026-12-02", "--input-bytes", "123456"],
        &["--input-sha256", INPUT_SHA256, "--expect-lines", &lines.to_string()],
    ]
    .concat()
    .into_iter()
    .map(String::from)
    .collect()
}

pub const INPUT_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

/// The mirror image of a position, made from text alone: the ranks in reverse
/// order, capital letters for small ones, the other side to move. Castling
/// rights and en passant are left out.
pub fn mirrored(fen: &str) -> String {
    let fields: Vec<&str> = fen.split(' ').collect();
    let swapped = |c: char| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() };
    let ranks: Vec<String> = fields[0].split('/').rev().map(|rank| rank.chars().map(swapped).collect()).collect();
    format!("{} {} - -", ranks.join("/"), if fields[1] == "w" { "b" } else { "w" })
}

/// The board as the player to move sees it, as text. If that is Black, it is
/// the board of the mirror image, in which White is to move.
pub fn as_the_mover_sees_it(fen: &str) -> String {
    let position = if fen.contains(" b ") { mirrored(fen) } else { fen.to_string() };
    position.split(' ').next().unwrap().to_string()
}

/// Checks that things are in random order. `order` says for each one where it
/// stood before, among `total` things.
#[track_caller]
pub fn check_random_order(order: &[usize], total: usize) {
    let count = order.len() as f64;
    assert!(count > 10_000.0, "{count} are too few to tell");
    // In a random order something stood later than the one before it about
    // half of the time. The limits below are five times the usual spread. In
    // the old order, or if piles had only been put one after the other, it
    // would be nearly always.
    let rising = order.windows(2).filter(|pair| pair[0] < pair[1]).count() as f64;
    assert!((rising - count / 2.0).abs() < 5.0 * (count / 12.0).sqrt(), "{rising} of {count}");
    // And the first half has as much from the old first half as from the
    // second.
    let half = order.len() / 2;
    let early = order[..half].iter().filter(|place| **place < total / 2).count() as f64;
    assert!((early - count / 4.0).abs() < 5.0 * count.sqrt() / 4.0, "{early} of {half}");
}

/// Takes a file of records apart.
pub fn records(bytes: &[u8]) -> Vec<[u8; 32]> {
    let (records, rest) = bytes.as_chunks::<32>();
    assert!(rest.is_empty(), "{} bytes are left over", rest.len());
    records.to_vec()
}

pub fn sorted(mut records: Vec<[u8; 32]>) -> Vec<[u8; 32]> {
    records.sort_unstable();
    records
}

/// How many lines there are, counting a last one without a line break.
pub fn count_lines(input: &[u8]) -> usize {
    input.split_inclusive(|byte| *byte == b'\n').count()
}

/// Runs `tal-data` with these arguments, with `input` piped in.
pub fn tal_data<S: AsRef<OsStr>>(args: &[S], input: &[u8]) -> Answer {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tal-data"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Feed the input from a second thread. Otherwise a large input and a
    // large answer could leave both programs waiting for each other.
    let mut pipe = child.stdin.take().unwrap();
    let input = input.to_vec();
    let feeder = std::thread::spawn(move || {
        // The program may stop reading early. That is its right.
        let _ = pipe.write_all(&input);
    });
    let output = child.wait_with_output().unwrap();
    feeder.join().unwrap();
    Answer {
        code: output.status.code(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}
