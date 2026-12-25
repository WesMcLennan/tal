//! Helpers for the tests that run the real `tal` program.
//!
//! These tests start the program as a child process, type UCI commands into
//! it and read what it prints, exactly as a chess app or a match referee
//! would. ("Child process" means a program started by another program.)

// Every test file is compiled separately and uses only some of these.
#![allow(dead_code)]

// The scripts need bash, git and python3, as the project itself does.
#[cfg(unix)]
pub mod project;

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tal_core::nnue::{feature_index, Network};
use tal_core::types::{Color, PieceType};

/// The program under test. Cargo builds it just before the tests run.
pub const TAL: &str = env!("CARGO_BIN_EXE_tal");

/// What the hand-typed evaluation is called in Tal's messages.
pub const HAND_TYPED: &str = "material + piece-square tables";

/// Everything a program left behind when it ended.
pub struct Finished {
    /// The exit code: 0 means all went well. `None` means it crashed.
    pub code: Option<i32>,
    /// What it printed on standard output, where UCI happens.
    pub out: String,
    /// What it printed on standard error, where complaints go.
    pub err: String,
}

impl Finished {
    /// The first line of output that starts with `start`.
    pub fn line(&self, start: &str) -> &str {
        self.out
            .lines()
            .find(|line| line.starts_with(start))
            .unwrap_or_else(|| panic!("no line starts with '{start}' in:\n{}\n{}", self.out, self.err))
    }

    pub fn has_line(&self, wanted: &str) -> bool {
        self.out.lines().any(|line| line == wanted)
    }
}

/// Runs `tal` with these command-line arguments, types `input` into it, closes
/// its input and waits for it to end.
pub fn tal(args: &[&str], input: &str) -> Finished {
    let mut command = Command::new(TAL);
    command.args(args);
    finish(command, input)
}

/// Talks UCI to `tal`: one command per line.
pub fn uci(commands: &[&str]) -> Finished {
    tal(&[], &(commands.join("\n") + "\n"))
}

/// Starts any program, types `input` into it and waits for it to end.
pub fn finish(mut command: Command, input: &str) -> Finished {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap_or_else(|problem| panic!("cannot start {command:?}: {problem}"));

    // Read both outputs while the program runs, so that it never has to wait
    // for us to make room.
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).unwrap();
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let err = thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).unwrap();
        String::from_utf8_lossy(&bytes).into_owned()
    });

    // A program that has already given up does not read its input any more, and
    // writing to it fails. That is fine here: the exit code tells the story.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        // Much longer than anything here takes. The longest is a whole evening of
        // made-up matches, on a computer that is busy with other work as well.
        if started.elapsed() > Duration::from_secs(300) {
            let _ = child.kill();
            panic!("{command:?} was still running after five minutes");
        }
        thread::sleep(Duration::from_millis(2));
    };
    Finished { code: status.code(), out: out.join().unwrap(), err: err.join().unwrap() }
}

/// A new, empty folder that is deleted again when the test is over.
pub struct TemporaryFolder(PathBuf);

impl TemporaryFolder {
    pub fn new() -> TemporaryFolder {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("tal-test-{}-{number}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        // The real name, without shortcuts ("symbolic links") in it, so that
        // it can be compared with what other programs report.
        TemporaryFolder(path.canonicalize().unwrap())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Writes a file, making its folder first if need be. Returns its path.
    pub fn write(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_string()
    }
}

impl Drop for TemporaryFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The checksum as it stands in a network file: the last eight bytes, lowest
/// byte first (contract 3.5). Written the way Tal prints it.
pub fn checksum_in(file: &[u8]) -> String {
    file[file.len() - 8..].iter().rev().map(|byte| format!("{byte:02x}")).collect()
}

/// One of the project's own networks, in the big and in the small form.
pub fn network_of_the_project(name: &str) -> [Vec<u8>; 2] {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nets").join(format!("{name}.talnet"));
    let big = fs::read(&path).unwrap_or_else(|problem| panic!("{}: {problem}", path.display()));
    let small = Network::from_bytes(&big).unwrap().in_small_form().to_bytes();
    [big, small]
}

/// A network full of arbitrary but repeatable numbers. Its scores are wild, so
/// a search that uses it can grow without end. Ask it only for single scores.
pub fn random_network(seed: u64) -> Network {
    // splitmix64, a published generator by Sebastiano Vigna.
    let mut state = seed;
    let mut small = |limit: i32| {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % (2 * limit as u64 + 1)) as i32 - limit
    };
    let mut net = Network::zeroed();
    for weight in net.feature_weights.iter_mut().flatten() {
        *weight = small(300) as i16;
    }
    for bias in net.feature_bias.iter_mut() {
        *bias = small(200) as i16;
    }
    for weight in net.output_weights.iter_mut().flatten() {
        *weight = small(120) as i16;
    }
    net.output_bias = small(5_000);
    net
}

/// A network made by hand that says the same thing about every position: 123
/// centipawns for the side to move. (5,019 x 400 / 16,320 = 123.01.)
pub fn constant_network() -> Network {
    let mut net = Network::zeroed();
    net.output_bias = 5_019;
    net
}

/// A network made by hand that counts material and nothing else, so searches
/// that use it behave sensibly.
///
/// Every running total starts at 128. Own pieces push it up and enemy pieces
/// push it down, by about their value in centipawns divided by 32. So if one
/// side is `d` ahead, its totals are 128 + d and the other side's 128 - d.
/// The network squares them, but the difference of the squares is plain again:
/// (128 + d)^2 - (128 - d)^2 = 512 x d. With output weights of 5 and -5 that
/// comes to 31.5 centipawns for each unit of `d`.
pub fn material_network() -> Network {
    let mut net = Network::zeroed();
    net.feature_bias = [128; tal_core::nnue::HIDDEN];
    let values = [3, 10, 10, 16, 28, 0]; // pawn, knight, bishop, rook, queen, king
    for (kind, value) in PieceType::ALL.into_iter().zip(values) {
        for sq in 0..64 {
            let own = feature_index(Color::White, Color::White, kind, sq);
            let enemy = feature_index(Color::White, Color::Black, kind, sq);
            net.feature_weights[own] = [value; tal_core::nnue::HIDDEN];
            net.feature_weights[enemy] = [-value; tal_core::nnue::HIDDEN];
        }
    }
    net.output_weights = [[5; tal_core::nnue::HIDDEN], [-5; tal_core::nnue::HIDDEN]];
    net
}
