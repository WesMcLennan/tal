//! Tests that start the real `tal-train` program, the way a person would, and
//! look at what it prints and writes.
//!
//! They cover test 9 of the design document (same seed, same bytes; an
//! interrupted run ends like an uninterrupted one), the whole way from data
//! to a network file, and the many ways in which the program has to refuse.
//!
//! All data here is artificial (see `artificial.rs`).

use std::collections::HashSet;
use std::fs;
use std::io::{pipe, Seek, SeekFrom, Write};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tal_core::eval::{Evaluator, PstEval};
use tal_core::movegen::legal_moves;
use tal_core::nnue::{checksum, Network};
use tal_core::position::Position;
use tal_data::blocklist::{record_key, BlockList};
use tal_data::input::InputFile;
use tal_data::mirror::seen_by_the_network;
use tal_data::point_of_view::ScoresFrom;
use tal_data::record::{
    Record, RECORD_BYTES, RESULT_LOSS, RESULT_UNKNOWN, RESULT_WIN, SOURCE_STOCKFISH_LABELLED,
};
use tal_data::rng::Rng;
use tal_data::sha256::sha256;
use tal_data::{filter, pool, shuffle};
use tal_train::checkpoint::{self, Checkpoint};
use tal_train::data::DataFile;
use tal_train::log::grouped;
use tal_train::recipe;
use tal_train::validation::{average_loss, decimal_answer};

/// Batches like those of `tal-gen`. The tests of `tal-data pool` use more of
/// this file than the ones here.
#[path = "../../tal-data/tests/common/batches.rs"]
#[allow(dead_code)]
mod batches;
#[path = "../src/testing.rs"]
mod testing;
use batches::write_batch;
use testing::TempFolder;

/// These tests start programs that use up to three threads each. Taking turns
/// keeps them from filling the whole computer.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    // A failed test must not make the others fail too.
    TURN.lock().unwrap_or_else(|failed| failed.into_inner())
}

struct Outcome {
    code: Option<i32>,
    out: String,
    err: String,
}

fn command(folder: &TempFolder, line: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tal-train"));
    command.current_dir(folder.root()).args(line.split_whitespace());
    command
}

/// Runs the program inside `folder` with the words of `line`.
fn run(folder: &TempFolder, line: &str) -> Outcome {
    let output = command(folder, line).output().expect("cannot start tal-train");
    Outcome {
        code: output.status.code(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

/// Runs a command that has to succeed and returns what it printed.
fn succeeds(folder: &TempFolder, line: &str) -> String {
    let outcome = run(folder, line);
    assert_eq!(outcome.code, Some(0), "tal-train {line}\n{}\n{}", outcome.out, outcome.err);
    outcome.out
}

/// Runs a command that has to fail with this exit code and returns the error
/// message.
fn fails(folder: &TempFolder, code: i32, line: &str) -> String {
    let outcome = run(folder, line);
    assert_eq!(outcome.code, Some(code), "tal-train {line}\n{}\n{}", outcome.out, outcome.err);
    assert!(outcome.err.contains("tal-train: "), "no message for: tal-train {line}");
    outcome.err
}

/// Makes `data.bin` with this many artificial examples.
fn make_data(folder: &TempFolder, count: u64) {
    succeeds(folder, &format!("make-test-data --out data.bin --count {count} --seed 1"));
}

fn read_records(folder: &TempFolder, name: &str) -> Vec<Record> {
    let bytes = fs::read(folder.path(name)).unwrap();
    bytes.chunks(RECORD_BYTES).map(|raw| Record::from_bytes(raw).unwrap()).collect()
}

/// Writes a data file. If the old one had a manifest, that goes, because it
/// does not fit any more.
fn write_records(folder: &TempFolder, name: &str, records: &[Record]) {
    let bytes: Vec<u8> = records.iter().flat_map(|r| r.to_bytes()).collect();
    write_data(folder, name, &bytes);
}

fn write_data(folder: &TempFolder, name: &str, bytes: &[u8]) {
    fs::write(folder.path(name), bytes).unwrap();
    let manifest = folder.path(&format!("{name}.manifest.txt"));
    if manifest.exists() {
        fs::remove_file(manifest).unwrap();
    }
}

fn load(folder: &TempFolder, run: &str, passes: u32) -> Checkpoint {
    Checkpoint::load(&folder.path(run).join(checkpoint::file_name(passes))).unwrap()
}

/// The lines of the table in a log, taken apart into columns.
fn table(folder: &TempFolder, run: &str) -> Vec<Vec<String>> {
    fs::read_to_string(folder.path(run).join("log.txt"))
        .unwrap()
        .lines()
        .filter(|line| line.trim_start().starts_with(|c: char| c.is_ascii_digit()))
        .map(|line| line.split_whitespace().map(String::from).collect())
        .collect()
}

/// What the `baseline` command says about the hand-typed evaluation.
fn hand_typed_loss(folder: &TempFolder, line: &str) -> f64 {
    let out = succeeds(folder, line);
    let line = out.lines().find(|line| line.contains("the hand-typed evaluation")).expect(&out);
    line.split_whitespace().nth(3).unwrap().parse().unwrap()
}

/// Compares the checkpoints of two runs byte for byte, pass by pass.
fn assert_same_checkpoints(folder: &TempFolder, a: &str, b: &str, passes: u32) {
    for pass in 0..=passes {
        let name = checkpoint::file_name(pass);
        let bytes = |run: &str| fs::read(folder.path(run).join(&name)).unwrap();
        assert!(bytes(a) == bytes(b), "{name} differs between {a} and {b}");
    }
}

/// Settings for quick runs. With the 2,300 training examples most tests use,
/// that is three blocks and 8 batches of 287 or 288 examples in every pass, so
/// batches and blocks do not end together.
const QUICK: &str =
    "--data data.bin --seed 7 --val 500 --batch 300 --block 1000 --passes 4 --threads 2 --no-blocklist";

/// The same with a block-list.
fn quick_with(blocklist: &str) -> String {
    QUICK.replace("--no-blocklist", &format!("--blocklist {blocklist}"))
}

#[test]
fn a_wrong_command_line_is_refused_with_code_2() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("usage");
    let help = succeeds(&folder, "help");
    for command in ["train", "export", "check-net", "shrink", "baseline", "make-test-data"] {
        assert!(help.contains(&format!("tal-train {command} ")), "{command} is not in the help");
    }
    assert_eq!(succeeds(&folder, "--help"), help);
    assert_eq!(succeeds(&folder, "train --help"), help);

    for (line, message) in [
        ("", "no command"),
        ("trian --data data.bin", "'trian'"),
        ("train --data d --run r --seed 1 --epochs 5", "'--epochs' is not known"),
        ("train --data d --run r --seed 1 extra", "'extra' is not known"),
        ("train --data d --run r --no-blocklist", "--seed"),
        ("train --run r --seed 1 --no-blocklist", "--data is missing"),
        ("train --data d --seed 1 --no-blocklist", "--run is missing"),
        ("train --data d --run r --seed one --no-blocklist", "--seed cannot be 'one'"),
        ("train --data d --run r --seed 1 --no-blocklist --batch 0", "--batch"),
        ("train --data d --run r --seed 1 --no-blocklist --lambda 1.5", "--lambda"),
        ("train --data d --run r --seed 1 --no-blocklist --threads 0", "--threads"),
        // Training without the block-list check has to be asked for.
        ("train --data d --run r --seed 1", "needs --blocklist <file>"),
        ("train --data d --run r --seed 1 --blocklist b --no-blocklist", "contradict each other"),
        ("export --out ARTIFICIAL-a.talnet", "either --run <folder> or --checkpoint"),
        ("export --run r --checkpoint c --out ARTIFICIAL-a.talnet", "either --run <folder> or --checkpoint"),
        ("export --run r", "--out is missing"),
        ("check-net --run r --data d", "--net is missing"),
        ("check-net --run r --net ARTIFICIAL-a.talnet", "--data is missing"),
        ("shrink --net ARTIFICIAL-a.talnet", "--out is missing"),
        ("shrink --out ARTIFICIAL-a.talnet", "--net is missing"),
        ("shrink --net a.talnet --out b.talnet --run r", "'--run' is not known"),
        ("baseline", "--data is missing"),
        ("baseline --data d --val 0", "--val"),
        ("make-test-data --out d --count 5", "--seed is missing"),
        ("make-test-data --out d --seed 5", "--count is missing"),
    ] {
        let error = fails(&folder, 2, line);
        assert!(error.contains(message), "tal-train {line}: {error}");
    }
    assert_eq!(fs::read_dir(folder.root()).unwrap().count(), 0, "a refused command left files behind");
}

#[test]
fn a_network_can_be_trained_to_copy_the_hand_typed_evaluation() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("whole-way");
    make_data(&folder, 33_000);

    // The teacher is the hand-typed evaluation, so its own loss is zero. A
    // wrong sign, a wrong scale or a mixed-up point of view would show.
    assert_eq!(hand_typed_loss(&folder, "baseline --data data.bin --val 3000 --threads 2"), 0.0);

    let settings = "--seed 1 --val 3000 --batch 512 --passes 6 --threads 3 --no-blocklist";
    succeeds(&folder, &format!("train --data data.bin --run run {settings}"));
    let table = table(&folder, "run");
    assert_eq!(table.len(), 7);
    let validation: Vec<f64> = table.iter().map(|line| line[2].parse().unwrap()).collect();
    let (start, end) = (validation[0], validation[6]);
    assert!(start > 0.05, "nothing left to train: the loss starts at {start}");
    assert!(end < start / 50.0, "the validation loss only fell from {start} to {end}");
    let training: Vec<f64> = table[1..].iter().map(|line| line[1].parse().unwrap()).collect();
    assert!(training[5] < training[0] / 20.0, "{training:?}");
    // With this much data the network does about as well on examples it was
    // not trained on, so the two numbers must have the same size. A sum
    // divided by the wrong count would not.
    assert!(training[5] > end / 3.0 && training[5] < end * 1.5, "{} against {end}", training[5]);

    let export = succeeds(&folder, "export --run run --out ARTIFICIAL-run.talnet");
    let bytes = fs::read(folder.path("ARTIFICIAL-run.talnet")).unwrap();
    let network = Network::from_bytes(&bytes).unwrap();
    assert!(export.contains(&format!("{:016x}", network.file_checksum())), "{export}");
    assert!(export.contains(&sha256(&bytes)), "{export}");

    // The three-way check: the numbers it prints must be plausible.
    let check = succeeds(&folder, "check-net --run run --net ARTIFICIAL-run.talnet --data data.bin --threads 2");
    let good_news = "\n\nAll 98,689 numbers in the file are the trained weights, rounded.\n\
                     The trainer and the engine agree.\n";
    assert!(check.ends_with(good_news), "{check}");
    let number = |start: &str, column: usize| -> f64 {
        let line = check.lines().find(|line| line.trim_start().starts_with(start)).expect(start);
        line[start.len()..].split_whitespace().rev().nth(column).unwrap().parse().unwrap()
    };
    let (average, largest) = (number("(b) against (c)", 0), number("(b) against (c)", 1));
    assert!(largest > 0.9 && largest < 1.1 && average > 0.4 && average < 0.6, "{check}");
    let price = number("(a) against (c)", 0);
    assert!(price > 0.5 && price < 40.0, "{check}");
    // The loss of (a) is the one the log gives for the last pass.
    assert!(check.contains(&format!("(a) {end:.8}\n")), "{check}");
    let engine = check.lines().find(|line| line.contains("this is what will play")).unwrap();
    let engine: f64 = engine.split_whitespace().nth(1).unwrap().parse().unwrap();
    assert!(engine < start / 25.0, "the exported network has a loss of {engine}");

    // The small form of the file: the same network, so the same scores and the
    // same losses in every digit.
    let shrink = succeeds(&folder, "shrink --net ARTIFICIAL-run.talnet --out ARTIFICIAL-small.talnet");
    let small_bytes = fs::read(folder.path("ARTIFICIAL-small.talnet")).unwrap();
    let small = Network::from_bytes(&small_bytes).unwrap();
    assert_eq!(small, network.in_small_form());
    for file in [&bytes, &small_bytes] {
        let label = checksum(&file[..file.len() - 8]);
        let facts = [sha256(file), format!("{label:016x}"), format!("({} bytes)", grouped(file.len() as u64))];
        assert!(facts.iter().all(|fact| shrink.contains(fact)), "{facts:?} should all be in {shrink}");
    }
    assert!(shrink.contains("All 94,593 numbers that a position can use"), "{shrink}");
    let line = "check-net --run run --net ARTIFICIAL-small.talnet --data data.bin --threads 2";
    let the_big_one = "All 98,689 numbers in the file";
    assert_eq!(succeeds(&folder, line), check.replace(the_big_one, "All 94,593 numbers in the file"));
    // What is there already is never overwritten.
    let error = fails(&folder, 1, "shrink --net ARTIFICIAL-run.talnet --out ARTIFICIAL-small.talnet");
    assert!(error.contains("already exists"), "{error}");
    assert_eq!(fs::read(folder.path("ARTIFICIAL-small.talnet")).unwrap(), small_bytes);

    // And the engine, using nothing but the file, sees who is a queen up.
    let score = |fen: &str| network.evaluate(&Position::from_fen(fen).unwrap());
    let queen_up = "rnb1kbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR";
    let queen_down = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNB1KBNR";
    assert!(score(&format!("{queen_up} w - - 0 1")) > 500);
    assert!(score(&format!("{queen_up} b - - 0 1")) < -500);
    assert!(score(&format!("{queen_down} w - - 0 1")) < -500);
    assert!(score(&format!("{queen_down} b - - 0 1")) > 500);
}

#[test]
fn the_same_seed_gives_the_same_bytes_with_any_number_of_threads() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("same-bytes");
    make_data(&folder, 2800);
    let train = |run: &str, seed: u32, threads: u32| {
        succeeds(
            &folder,
            &format!(
                "train --data data.bin --run {run} --seed {seed} --val 500 --batch 700 --block 1000 --passes 3 \
                 --threads {threads} --no-blocklist"
            ),
        );
        succeeds(&folder, &format!("export --run {run} --out ARTIFICIAL-{run}.talnet"));
        fs::read(folder.path(&format!("ARTIFICIAL-{run}.talnet"))).unwrap()
    };
    let first = train("first", 7, 3);
    assert!(train("again", 7, 3) == first, "the same command gave another network");
    assert!(train("one-thread", 7, 1) == first, "one thread gave another network than three");
    assert!(train("two-threads", 7, 2) == first, "two threads gave another network than three");
    assert_same_checkpoints(&folder, "first", "again", 3);
    assert_same_checkpoints(&folder, "first", "one-thread", 3);
    assert_same_checkpoints(&folder, "first", "two-threads", 3);
    assert!(train("other-seed", 8, 3) != first, "the seed changes nothing");
}

#[test]
fn every_pass_of_a_run_has_its_own_order() {
    // The order of a pass follows from the state of the random numbers before
    // it, which is in the checkpoint. If two passes began in the same state,
    // the network would see the examples in the same order twice.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("orders");
    make_data(&folder, 2800);
    succeeds(&folder, &format!("train --run run {QUICK}"));
    let states: Vec<_> = (0..=4).map(|pass| load(&folder, "run", pass).rng).collect();
    for (pass, state) in states.iter().enumerate() {
        assert!(!states[..pass].contains(state), "the state after pass {pass} was there before: {states:?}");
    }
}

#[test]
fn the_log_tells_the_time_of_the_training_alone() {
    // Few examples to train on and many for validation, so that nearly all
    // the time goes into the validation. The log promises to leave that out.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("times");
    make_data(&folder, 30_000);
    let started = Instant::now();
    let settings = "--seed 1 --train 2000 --val 28000 --batch 500 --passes 20 --threads 2 --no-blocklist";
    succeeds(&folder, &format!("train --data data.bin --run run {settings}"));
    let whole = started.elapsed().as_secs_f64();
    let mut training = 0.0;
    for line in &table(&folder, "run")[1..] {
        let (speed, seconds): (f64, f64) = (line[3].parse().unwrap(), line[4].parse().unwrap());
        // The two columns tell the same story. Seconds are rounded to tenths.
        let exact = 2000.0 / speed;
        assert!((seconds - exact).abs() < 0.051, "{line:?}");
        training += exact;
    }
    assert!(training < whole / 2.0, "{training} of {whole} seconds are said to be training");
    assert!(training > whole / 1000.0, "{training} of {whole} seconds are said to be training");
}

#[test]
fn a_run_stopped_on_purpose_ends_like_one_without_a_break() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("stopped");
    make_data(&folder, 2800);
    succeeds(&folder, &format!("train --run whole {QUICK}"));

    let out = succeeds(&folder, &format!("train --run parts {QUICK} --stop-after 1"));
    assert!(out.contains("--resume"), "{out}");
    assert!(!folder.path("parts").join(checkpoint::file_name(2)).exists());
    // Settings may be repeated, or left out, and the threads may change.
    succeeds(&folder, &format!("train --run parts {QUICK} --resume --stop-after 3"));
    succeeds(&folder, "train --run parts --data data.bin --resume --threads 1");
    assert_same_checkpoints(&folder, "whole", "parts", 4);

    // Both logs tell the same story, apart from the timing.
    let losses = |run: &str| -> Vec<[String; 4]> {
        table(&folder, run).iter().map(|line| [0, 1, 2, 5].map(|column| line[column].clone())).collect()
    };
    assert_eq!(losses("whole"), losses("parts"));
    assert_eq!(losses("whole").len(), 5);
    let read = |run: &str| fs::read_to_string(folder.path(run).join("log.txt")).unwrap();
    let last_two = |run: &str| read(run).lines().rev().take(2).map(String::from).collect::<Vec<_>>();
    assert_eq!(last_two("whole"), last_two("parts"));
    let log = read("parts");
    assert_eq!(log.matches("# Stopped after pass").count(), 2);
    assert!(log.contains("# Going on after pass 1 with 2 threads"), "{log}");
    assert!(log.contains("# Going on after pass 3 with 1 threads"), "{log}");

    // Nothing is left to do, and nothing is done.
    let out = succeeds(&folder, "train --run parts --data data.bin --resume --threads 1");
    assert!(out.contains("Nothing to do"), "{out}");
    assert_eq!(fs::read_to_string(folder.path("parts/log.txt")).unwrap(), log);

    for (line, message) in [
        (format!("train --run new {QUICK} --stop-after 0"), "--stop-after 0"),
        (format!("train --run new {QUICK} --stop-after 5"), "only 4 passes"),
    ] {
        assert!(fails(&folder, 1, &line).contains(message));
    }
}

#[test]
fn the_log_names_the_pass_with_the_lowest_validation_loss() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("lowest");
    make_data(&folder, 3000);
    // With only 100 examples the network soon learns them by heart. From then on
    // it gets worse at all others, so the last pass is not the best one.
    let settings = "--data data.bin --seed 7 --train 100 --val 500 --batch 20 --passes 20 --threads 2 --no-blocklist";
    let out = succeeds(&folder, &format!("train --run few {settings}"));
    let losses: Vec<f64> = (0..=20).map(|pass| load(&folder, "few", pass).validation_loss).collect();
    let lowest = (0..=20).min_by(|a, b| losses[*a].total_cmp(&losses[*b])).unwrap();
    assert!((1..20).contains(&lowest), "this test needs another example: {losses:?}");

    let log = fs::read_to_string(folder.path("few/log.txt")).unwrap();
    let end = format!(
        "\n# Lowest validation loss: {:.8} after pass {lowest}\n# Finished after 20 passes\n",
        losses[lowest]
    );
    assert!(log.ends_with(&end), "{log}");
    let place = format!("The state with the lowest validation loss is in few/checkpoint-{lowest:03}.bin\n");
    assert!(out.ends_with(&place), "{out}");
}

#[test]
fn a_run_killed_in_the_middle_ends_like_one_without_a_break() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("killed");
    make_data(&folder, 40_500);
    // Enough passes that the run cannot be over before it is killed.
    let settings =
        "--data data.bin --seed 3 --val 500 --batch 500 --block 10000 --passes 30 --threads 2 --no-blocklist";
    succeeds(&folder, &format!("train --run whole {settings}"));

    // Start the same run again, wait until it has finished a few passes, and
    // kill it at once, wherever it is. It gets no chance to tidy up, as in a
    // crash. (A flat battery is worse, because it also takes what the system
    // has not put on the disk yet. No test can show that. The program waits
    // for the disk at the moments that matter.)
    let mut program = command(&folder, &format!("train --run killed {settings}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let third = folder.path("killed").join(checkpoint::file_name(3));
    let started = Instant::now();
    while !third.exists() {
        assert!(started.elapsed() < Duration::from_secs(60), "the third pass never finished");
        assert!(program.try_wait().unwrap().is_none(), "the program ended by itself");
        std::thread::sleep(Duration::from_millis(1));
    }
    // While it is running, nobody else may touch its folder.
    let error = fails(&folder, 1, "train --run killed --data data.bin --resume --threads 1");
    assert!(error.contains("another tal-train is working in killed"), "{error}");
    std::thread::sleep(Duration::from_millis(20));
    program.kill().unwrap();
    program.wait().unwrap();
    let newest = Checkpoint::load(&checkpoint::newest(&folder.path("killed")).unwrap()).unwrap();
    assert!((3..30).contains(&newest.passes_done), "killed too late: {} passes were done", newest.passes_done);

    // The worst a crash can leave behind, on top of that: half a checkpoint
    // under its unfinished name, and half a line in the log.
    fs::write(folder.path("killed").join(checkpoint::UNFINISHED), b"half a checkp").unwrap();
    let log = folder.path("killed/log.txt");
    let mut text = fs::read_to_string(&log).unwrap();
    text.push_str("   9     0.0");
    fs::write(&log, text).unwrap();

    succeeds(&folder, "train --run killed --data data.bin --resume --threads 2");
    assert_same_checkpoints(&folder, "whole", "killed", 30);
    assert!(!folder.path("killed").join(checkpoint::UNFINISHED).exists());
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.contains(&format!("\n# Going on after pass {} ", newest.passes_done)), "{text}");
    assert!(text.trim_end().ends_with("# Finished after 30 passes"), "{text}");
}

#[test]
fn data_that_changes_during_a_run_stops_it() {
    // Some other program writes into the data file while the run is going.
    // Without a check every pass that follows would use other data than the
    // one the records describe.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("changed-data");
    make_data(&folder, 40_500);
    let settings =
        "--data data.bin --seed 3 --val 500 --batch 500 --block 10000 --passes 30 --threads 2 --no-blocklist";
    succeeds(&folder, &format!("train --run whole {settings}"));

    let good = fs::read(folder.path("data.bin")).unwrap();
    // One score in the training part, one in the validation part.
    for (run, example) in [("training", 12_345), ("validation", 40_400)] {
        let mut program = command(&folder, &format!("train --run {run} {settings}"))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let second = folder.path(run).join(checkpoint::file_name(2));
        let started = Instant::now();
        while !second.exists() {
            assert!(started.elapsed() < Duration::from_secs(60), "the second pass never finished");
            assert!(program.try_wait().unwrap().is_none(), "the program ended by itself");
            std::thread::sleep(Duration::from_millis(1));
        }
        let mut file = fs::OpenOptions::new().write(true).open(folder.path("data.bin")).unwrap();
        file.seek(SeekFrom::Start(example * RECORD_BYTES as u64 + 24)).unwrap();
        file.write_all(&[!good[example as usize * RECORD_BYTES + 24]]).unwrap();
        drop(file);
        let outcome = program.wait_with_output().unwrap();
        let error = String::from_utf8(outcome.stderr).unwrap();
        assert_eq!(outcome.status.code(), Some(1), "{run}: {error}");
        assert!(error.contains("changed while the program was using it"), "{run}: {error}");
        let newest = Checkpoint::load(&checkpoint::newest(&folder.path(run)).unwrap()).unwrap();
        assert!((2..30).contains(&newest.passes_done), "{run}: stopped after {} passes", newest.passes_done);

        // With the right data back in place the run goes on, and ends as if
        // nothing had happened.
        fs::write(folder.path("data.bin"), &good).unwrap();
        succeeds(&folder, &format!("train --run {run} --data data.bin --resume --threads 2"));
        assert_same_checkpoints(&folder, "whole", run, 30);
    }
}

#[test]
fn validation_positions_that_are_also_trained_on_are_counted() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("shared");
    make_data(&folder, 2800);
    let all = read_records(&folder, "data.bin");
    // The training part is 0..2300, the validation part 2300..2800. By nature
    // they have no position in common here (looked up the slow way).
    let key = |record: &Record| (record.occupied, record.pieces, record.black_to_move);
    assert!(!all[2300..].iter().any(|v| all[..2300].iter().any(|t| key(t) == key(v))), "a poor example");

    // Copies of training positions, as if the same data had been joined into
    // the file twice. Another score does not make it another position. Up to
    // a tenth is taken for natural, more gets a warning.
    let warning = "are not new to the network";
    for (copies, share, is_warned) in [(0, "0.0", false), (50, "10.0", false), (51, "10.2", true), (500, "100.0", true)]
    {
        let mut records = all.clone();
        for i in 0..copies {
            records[2300 + i] = Record { score: 1, ..records[4 * i] };
        }
        write_records(&folder, "data.bin", &records);
        let name = format!("copies-{copies}");
        let outcome = run(&folder, &format!("train --run {name} {}", QUICK.replace("--passes 4", "--passes 1")));
        assert_eq!(outcome.code, Some(0), "{}", outcome.err);
        let read = |file: &str| fs::read_to_string(folder.path(&name).join(file)).unwrap();
        let (config, log) = (read("config.txt"), read("log.txt"));
        let line = format!("\nvalidation_positions_also_trained_on = {copies} of 500\n");
        assert!(config.contains(&line), "{config}");
        let line = format!(
            "\n# Of the 500 validation examples, {copies} ({share}%) show the network a position that is in the \
             training part too\n"
        );
        assert!(log.contains(&line), "{log}");
        assert_eq!((outcome.err.contains(warning), log.contains(warning)), (is_warned, is_warned), "{copies} copies");
    }
}

/// Random games, 60 single moves each. Every position after the first eight
/// moves is kept, so neighbours in the list are neighbours in a game.
///
/// Nobody castles or captures en passant in them. A record does not say
/// whether that is allowed, so the trainer cannot see such a move coming.
fn whole_games(count: usize) -> Vec<Vec<Record>> {
    let mut rng = Rng::new(4);
    let mut evaluation = PstEval::new();
    let mut game = || {
        let mut pos = Position::startpos();
        let mut records = Vec::new();
        for number in 0..60 {
            let moves = legal_moves(&pos);
            if moves.is_empty() {
                break;
            }
            let next = pos.play(moves.get(rng.below(moves.len() as u64) as usize)).unwrap();
            let score = evaluation.evaluate(&next);
            let record = Record::from_position(&next, score, RESULT_UNKNOWN, 0, 2).unwrap();
            // Back from the record, which drops both rights.
            pos = record.to_position().unwrap();
            if number >= 8 {
                records.push(record);
            }
        }
        records
    };
    (0..count).map(|_| game()).collect()
}

#[test]
fn validation_positions_from_games_that_are_trained_on_are_noticed() {
    // Positions from one game are nearly copies of each other. A network that
    // has been trained on some of them does well on the others without having
    // found any pattern, and the validation loss would not show it.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("same-games");
    let games = whole_games(60);
    let in_order = games.concat();
    // Trains on the records and returns whether there was a warning, and how
    // many validation positions are one move away from a training position.
    let train = |name: &str, records: &[Record]| -> (bool, u64) {
        write_records(&folder, "data.bin", records);
        let outcome = run(&folder, &format!("train --run {name} {}", QUICK.replace("--passes 4", "--passes 1")));
        assert_eq!(outcome.code, Some(0), "{}", outcome.err);
        let read = |file: &str| fs::read_to_string(folder.path(name).join(file)).unwrap();
        let (config, log) = (read("config.txt"), read("log.txt"));
        let start = "validation_positions_one_move_before_trained_ones = ";
        let line = config.lines().find_map(|line| line.strip_prefix(start)).expect(&config);
        let found: u64 = line.strip_suffix(" of 500 looked at").expect(line).parse().unwrap();
        let share = found as f64 / 5.0;
        let line = format!(
            "\n# Of 500 that were looked at more closely, {found} ({share:.1}%) are one move away from a position in \
             the training part\n"
        );
        assert!(log.contains(&line), "{log}");
        let warning = "come from the same games as training examples";
        assert_eq!(outcome.err.contains(warning), log.contains(warning));
        (log.contains(warning), found)
    };

    // One game after the other: the last 500 positions are from the last ten
    // games or so, and only one game can be in both parts.
    let (warned, found) = train("in-order", &in_order);
    assert!(!warned && found <= 2, "{found}");

    // All positions shuffled one by one, so that every game is in both parts.
    let mut order: Vec<usize> = (0..in_order.len()).collect();
    Rng::new(5).shuffle(&mut order);
    let shuffled: Vec<Record> = order.iter().map(|i| in_order[*i]).collect();
    let (warned, found) = train("shuffled", &shuffled);
    // Counted another way: whose successor in the list of games is not among
    // the validation positions? (The last position of a game has none.)
    let ends: Vec<usize> = games.iter().scan(0, |end, game| Some({ *end += game.len(); *end - 1 })).collect();
    let validation = &order[order.len() - 500..];
    let followed = validation.iter().filter(|i| !ends.contains(i) && !validation.contains(&(**i + 1)));
    let expected = followed.count() as u64;
    // By chance, different games may come together once in a while.
    assert!(warned && (expected..=expected + 3).contains(&found), "{found} found, {expected} expected");
}

#[test]
fn a_run_can_only_go_on_as_it_began() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("resume-refused");
    make_data(&folder, 2800);
    succeeds(&folder, &format!("train --run whole {QUICK}"));
    succeeds(&folder, &format!("train --run run {QUICK} --stop-after 2"));
    let before = fs::read_to_string(folder.path("run/log.txt")).unwrap();
    let resume = "train --run run --data data.bin --threads 1 --resume";

    // A new run must not be mixed into an old one.
    assert!(fails(&folder, 1, &format!("train --run run {QUICK}")).contains("already holds a training run"));
    // Other settings.
    assert!(fails(&folder, 1, &format!("{resume} --batch 301")).contains("started with --batch 300"));
    assert!(fails(&folder, 1, &format!("{resume} --seed 8")).contains("started with --seed 7"));
    assert!(fails(&folder, 1, &format!("{resume} --stop-after 2")).contains("already done"));
    // No such run.
    assert!(fails(&folder, 1, "train --run nowhere --data data.bin --resume").contains("nowhere"));

    // Data of another size, and data of the same size with one other byte: in
    // the training part, then in the validation part.
    let good = fs::read(folder.path("data.bin")).unwrap();
    fs::write(folder.path("data.bin"), &good[32..]).unwrap();
    assert!(fails(&folder, 1, resume).contains("bytes long"));
    for example in [0, 2799] {
        let mut changed = good.clone();
        changed[example * RECORD_BYTES + 24] ^= 1; // the lowest bit of its score
        fs::write(folder.path("data.bin"), &changed).unwrap();
        assert!(fails(&folder, 1, resume).contains("have changed"), "example {example}");
    }
    fs::write(folder.path("data.bin"), &good).unwrap();

    // A run folder without its record of settings.
    let config = fs::read(folder.path("run/config.txt")).unwrap();
    fs::remove_file(folder.path("run/config.txt")).unwrap();
    assert!(fails(&folder, 1, resume).contains("cannot open run/config.txt"));
    fs::write(folder.path("run/config.txt"), config).unwrap();

    // None of these refusals may have touched the run.
    assert_eq!(fs::read_to_string(folder.path("run/log.txt")).unwrap(), before);

    // A damaged checkpoint is not skipped quietly. The message says what to
    // do, and doing it works.
    let newest = folder.path("run").join(checkpoint::file_name(2));
    let mut bytes = fs::read(&newest).unwrap();
    bytes[5000] ^= 1;
    fs::write(&newest, bytes).unwrap();
    let error = fails(&folder, 1, resume);
    for part in ["checkpoint-002.bin", "damaged", "delete that file"] {
        assert!(error.contains(part), "{error}");
    }
    fs::remove_file(&newest).unwrap();
    succeeds(&folder, resume);
    assert_same_checkpoints(&folder, "whole", "run", 4);
}

#[test]
fn examples_set_aside_for_validation_are_never_trained_on() {
    // The proof: put completely different examples into the validation part,
    // and into the part that is not used at all. The trained weights must not
    // change by a single bit, and the validation loss must.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("validation-apart");
    make_data(&folder, 3000);
    succeeds(&folder, &format!("train --run a {QUICK} --train 2000"));
    let mut records = read_records(&folder, "data.bin");
    succeeds(&folder, "make-test-data --out other.bin --count 1000 --seed 99");
    records.splice(2000..3000, read_records(&folder, "other.bin"));
    write_records(&folder, "data.bin", &records);
    succeeds(&folder, &format!("train --run b {QUICK} --train 2000"));
    let (a, b) = (load(&folder, "a", 4), load(&folder, "b", 4));
    assert!(a.weights == b.weights && a.optimizer == b.optimizer, "examples outside the training part were used");
    assert_ne!(a.validation_loss, b.validation_loss);
    assert_ne!(a.validation.checksum, b.validation.checksum);

    // The same trick on the last training example does change the weights, so
    // the comparison above can fail.
    records[1999] = records[2999];
    write_records(&folder, "data.bin", &records);
    succeeds(&folder, &format!("train --run c {QUICK} --train 2000"));
    assert!(load(&folder, "c", 4).weights != b.weights, "the last training example was not used");
}

#[test]
fn the_run_folder_says_exactly_what_was_done() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("records");
    make_data(&folder, 3000);
    // Mark some examples as coming from other sources, and give some a
    // result. The training part is 0..2000, the validation part 2500..3000.
    let mut records = read_records(&folder, "data.bin");
    for record in &mut records[0..1500] {
        record.source = 1;
    }
    records[1500].source = 2;
    records[1501].source = 3;
    for record in &mut records[0..100] {
        record.result = RESULT_WIN;
    }
    records[2999].result = RESULT_LOSS;
    write_records(&folder, "data.bin", &records);
    // The notes of the tool that made the file, and notes about the folder.
    let sum = checksum(&fs::read(folder.path("data.bin")).unwrap());
    let manifest = format!("made from = /Users/somebody/data/lichess.zst\ndata_checksum_fnv1a = {sum:016x}\n");
    fs::write(folder.path("data.bin.manifest.txt"), &manifest).unwrap();
    fs::write(folder.path("MANIFEST.txt"), "downloaded: on a Monday\n").unwrap();

    let line = "train --data data.bin --run records --seed 7 --train 2000 --val 500 --batch 300 --block 1000 \
                --passes 2 --lambda 0.75 --threads 2 --no-blocklist";
    let output = command(&folder, line).env("HOME", "/Users/somebody").output().unwrap();
    assert!(output.status.success());
    let warning = String::from_utf8(output.stderr).unwrap();
    assert!(warning.contains("ARTIFICIAL TEST DATA"), "{warning}");

    let config = fs::read_to_string(folder.path("records/config.txt")).unwrap();
    let bytes = fs::read(folder.path("data.bin")).unwrap();
    for expected in [
        "seed = 7",
        "training_examples_asked_for = 2000",
        "training_examples = 2000",
        "validation_examples = 500",
        "passes = 2",
        "batch = 300",
        "batches_are_between = 285 and 286 examples",
        "block = 1000",
        "learning_rate_first = 0.001",
        "learning_rate_last = 0.00001",
        "weight_decay = 0.01",
        "lambda = 0.75",
        "steps_per_pass = 7",
        "steps = 14",
        // The numbers that are written in the program itself. `recipe` has a
        // test that compares all of them with the design.
        "start_w1 = random between -0.035 and 0.035",
        "beta2 = 0.999",
        "epsilon = 0.00000001",
        "weight_limit = 1.98 either way for W1, b1, W2",
        "learning_rate_curve = half a cosine wave, from the first step to the last",
        "threads = 2",
        "data_file = data.bin",
        "data_bytes = 96000",
        "data_examples = 3000",
        "data_examples_not_used = 500",
        "training_source_0 = 498 (artificial test data)",
        "training_source_1 = 1500 (Lichess evaluations)",
        "training_source_2 = 1 (Tal self-play)",
        "training_source_3 = 1 (Stockfish-labelled)",
        "training_result_unknown = 1900",
        "validation_source_0 = 500 (artificial test data)",
        "validation_source_1 = 0 (Lichess evaluations)",
        "validation_result_unknown = 499",
        &format!("training_checksum = {:016x} (FNV-1a, 64 bits)", checksum(&bytes[..64_000])),
        &format!("validation_checksum = {:016x} (FNV-1a, 64 bits)", checksum(&bytes[80_000..])),
        "manifest = data.bin.manifest.txt gives the same FNV-1a checksum as the data file has",
        "| made from = ~/data/lichess.zst",
        &format!("| data_checksum_fnv1a = {sum:016x}"),
        "| downloaded: on a Monday",
        "block_list = not compared (--no-blocklist)",
    ] {
        assert!(config.lines().any(|line| line == expected), "'{expected}' is not in config.txt:\n{config}");
    }
    assert!(config.contains("ARTIFICIAL TEST DATA"));
    // Notes about a whole folder must not pass for notes about this file.
    assert!(config.contains("\n# Copy of MANIFEST.txt: notes about the whole folder"), "{config}");
    for (name, value) in recipe::fixed_parts() {
        assert!(config.contains(&format!("\n{name} = {value}\n")), "{name} is not in config.txt");
    }

    let log = fs::read_to_string(folder.path("records/log.txt")).unwrap();
    assert!(log.contains("ARTIFICIAL TEST DATA"));
    assert!(log.contains("1,900 of 2,000 for training, 499 of 500 for validation"), "{log}");
    assert!(log.contains("500 examples between the training and the validation part are not used"), "{log}");
    let hand_typed = log.lines().find(|line| line.starts_with("#   the hand-typed evaluation ")).unwrap();
    let hand_typed: f64 = hand_typed.split_whitespace().nth(4).unwrap().parse().unwrap();
    // 499 of its 500 answers are the teacher's own. The last example has a
    // result too, so its target is not the score alone.
    assert!(hand_typed > 0.0 && hand_typed < 0.001, "{log}");
    assert!(log.contains("#   always answering \"equal\" "), "{log}");
    let table = table(&folder, "records");
    assert_eq!(table.len(), 3);
    for (pass, line) in table.iter().enumerate() {
        // The seventh column is there because lambda is below 1.
        assert_eq!((line.len(), line[0].clone()), (7, pass.to_string()));
    }
    // The learning rate slides down once over the whole run, not once in
    // every pass. The first pass ends with step 6 of 0 to 13. The value comes
    // from a separate calculation with the formula of `learning_rate`.
    assert_eq!(table[1][5], "0.000564666");
    assert_eq!(table[2][5], "0.000010000");

    // Neither file names a folder.
    for text in [&config, &log] {
        assert!(!text.contains(&folder.root().display().to_string()) && !text.contains("somebody"), "{text}");
    }

    // The checkpoint agrees with the log.
    let end = load(&folder, "records", 2);
    assert_eq!(format!("{:.8}", end.validation_loss), table[2][2]);
    assert_eq!((end.steps_done, end.train.unknown_results), (14, 1900));
}

#[test]
fn a_run_does_not_go_on_if_its_records_are_damaged() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("records-damaged");
    make_data(&folder, 2800);
    succeeds(&folder, &format!("train --run whole {QUICK}"));
    succeeds(&folder, &format!("train --run run {QUICK} --stop-after 3"));
    let resume = "train --run run --data data.bin --threads 1 --resume";
    let (config_path, log_path) = (folder.path("run/config.txt"), folder.path("run/log.txt"));
    let config = fs::read_to_string(&config_path).unwrap();
    let log = fs::read_to_string(&log_path).unwrap();

    // A checkpoint under the name of another pass.
    let [second, fourth] = [2, 4].map(|pass| folder.path("run").join(checkpoint::file_name(pass)));
    fs::copy(&second, &fourth).unwrap();
    let error = fails(&folder, 1, resume);
    assert!(error.contains("checkpoint-004.bin holds the state after pass 2"), "{error}");
    fs::remove_file(&fourth).unwrap();

    // config.txt emptied (what a flat battery can leave behind), cut off half
    // way, or saying something that is not true of this run.
    let cut = &config[..config.find("validation_checksum").unwrap()];
    for (damaged, message) in [
        ("", "seed = 7"),
        (cut, "validation_checksum = "),
        (&config.replace("\nseed = 7\n", "\nseed = 8\n"), "'seed = 7'"),
        (&config.replace("\npasses = 4\n", "\npasses = 5\n"), "'passes = 4'"),
        (&config.replace("\nbeta1 = 0.9\n", "\nbeta1 = 0.8\n"), "'beta1 = 0.9'"),
    ] {
        fs::write(&config_path, damaged).unwrap();
        let error = fails(&folder, 1, resume);
        assert!(error.contains("config.txt no longer") && error.contains(message), "{message}: {error}");
    }
    // A remark added by hand takes nothing away.
    fs::write(&config_path, format!("# my first run\n{config}")).unwrap();

    // log.txt without the lines of finished passes, in several ways.
    let without = |start: &str| -> String {
        log.lines().filter(|line| !line.starts_with(start)).map(|line| format!("{line}\n")).collect()
    };
    let last = log.lines().find(|line| line.starts_with("   3 ")).unwrap();
    for (damaged, pass) in [
        (String::new(), 0),
        (without("   0 "), 0),
        (without("   1 "), 1),
        (without("   3 "), 3),
        // The last line cut off in the middle, and one with another loss.
        (log[..log.find(last).unwrap() + 40].to_string(), 3),
        (log.replace(last, &last.replace("  0.0", "  0.1")), 3),
    ] {
        fs::write(&log_path, &damaged).unwrap();
        let error = fails(&folder, 1, resume);
        assert!(error.contains("log.txt") && error.contains(&format!("pass {pass}")), "pass {pass}: {error}");
        assert_eq!(fs::read_to_string(&log_path).unwrap(), damaged, "a refused run changed the log");
    }
    assert!(!folder.path("run").join(checkpoint::file_name(4)).exists());

    // The way out that the message names works, and leads to the same end.
    fs::write(&log_path, without("   2 ")).unwrap();
    let error = fails(&folder, 1, resume);
    assert!(error.contains("no line for pass 2") && error.contains("delete checkpoint-002.bin"), "{error}");
    for pass in [2, 3] {
        fs::remove_file(folder.path("run").join(checkpoint::file_name(pass))).unwrap();
    }
    succeeds(&folder, resume);
    assert_same_checkpoints(&folder, "whole", "run", 4);
}

#[test]
fn a_pass_is_in_the_log_before_its_checkpoint_exists() {
    // The other way round, a crash at the wrong moment would leave a pass
    // that no line in the log tells about. Here a folder stands in the way of
    // the checkpoint, so saving it must fail, and the line has to be there.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("log-first");
    make_data(&folder, 2800);
    succeeds(&folder, &format!("train --run whole {QUICK}"));
    succeeds(&folder, &format!("train --run run {QUICK} --stop-after 1"));
    let in_the_way = folder.path("run").join(checkpoint::UNFINISHED);
    fs::create_dir(&in_the_way).unwrap();
    let resume = "train --run run --data data.bin --threads 1 --resume";
    assert!(fails(&folder, 1, resume).contains("checkpoint-002.bin"));
    assert!(!folder.path("run").join(checkpoint::file_name(2)).exists());
    let passes = |run: &str| -> Vec<String> { table(&folder, run).iter().map(|line| line[0].clone()).collect() };
    assert_eq!(passes("run"), ["0", "1", "2"]);

    // Doing that pass again is no problem, and the log shows that it was.
    fs::remove_dir(&in_the_way).unwrap();
    succeeds(&folder, resume);
    assert_same_checkpoints(&folder, "whole", "run", 4);
    assert_eq!(passes("run"), ["0", "1", "2", "2", "3", "4"]);
}

/// Examples that depend on nothing but the shared record format and random
/// numbers. The usual artificial data would not do for the test below: it
/// changes whenever the engine's evaluation or the order of its move list
/// does.
fn unchanging_records(count: usize) -> Vec<Record> {
    let boards = [
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w - - 0 1",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R b - - 0 1",
        "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
        "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 b - - 0 10",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        "2r3k1/pp3ppp/8/3p4/3P4/8/PP3PPP/2R3K1 b - - 0 25",
        "4k3/8/8/8/8/8/4P3/4K3 b - - 0 60",
    ];
    let mut rng = Rng::new(20);
    (0..count)
        .map(|_| {
            let board = Position::from_fen(boards[rng.below(8) as usize]).unwrap();
            let score = rng.below(4001) as i32 - 2000;
            let result = [RESULT_LOSS, 1, RESULT_WIN, RESULT_UNKNOWN][rng.below(4) as usize];
            Record::from_position(&board, score, result, 0, 0).unwrap()
        })
        .collect()
}

/// The version number of checkpoints, and the checksum of what a certain
/// small training run gives with that version.
const PINNED: ([u8; 8], u64) = (*b"TALTRN03", 0x24e7_edac_856d_2413);

#[test]
fn a_run_gives_the_same_bytes_as_it_did_when_this_version_was_made() {
    // If this fails, the trainer does its sums differently than before, or
    // stores them differently. That may be intended. But then a run that was
    // started with the old version must not be continued with the new one:
    // raise the number at the end of `checkpoint::MAGIC`, and write down that
    // number and the new checksum together.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("pinned");
    write_records(&folder, "data.bin", &unchanging_records(2800));
    // Batches of 767 or 766 examples. That makes three pieces for the threads
    // (see `trainer::PIECE`), so the order in which they are added up counts.
    let settings = QUICK.replace("--batch 300", "--batch 900");
    succeeds(&folder, &format!("train --run run {settings} --lambda 0.75"));
    let bytes = fs::read(folder.path("run").join(checkpoint::file_name(4))).unwrap();
    let found = (checkpoint::MAGIC, checksum(&bytes));
    assert!(found == PINNED, "the run gave ({:?}, {:#018x})", String::from_utf8_lossy(&found.0), found.1);
}

#[test]
fn a_run_only_goes_on_with_the_recipe_it_began_with() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("recipe");
    make_data(&folder, 2800);
    succeeds(&folder, &format!("train --run run {QUICK} --stop-after 1"));
    let resume = "train --run run --data data.bin --threads 1 --resume --stop-after 2";

    // A checkpoint as a program with other fixed numbers would have made it,
    // together with that program's record.
    let good = load(&folder, "run", 1);
    let other = Checkpoint { recipe: good.recipe ^ 1, ..good.clone() };
    other.save(&folder.path("run")).unwrap();
    let path = folder.path("run/config.txt");
    let config = fs::read_to_string(&path).unwrap();
    fs::write(&path, config.replace("\nbeta2 = 0.999\n", "\nbeta2 = 0.99\n")).unwrap();
    let error = fails(&folder, 1, resume);
    assert!(error.contains("other fixed parts of the recipe") && error.contains("beta2 = 0.999"), "{error}");
    assert!(!error.contains("beta1"), "only what differs should be named: {error}");
    assert!(!folder.path("run").join(checkpoint::file_name(2)).exists());

    // Everything back as it was: the run goes on.
    good.save(&folder.path("run")).unwrap();
    fs::write(&path, &config).unwrap();
    assert!(!run(&folder, resume).err.contains("another build"));

    // The records name the program at every start. If it is not the one that
    // started the run, that is no reason to stop, but it must not go unsaid.
    let line = config.lines().find(|line| line.starts_with("program_checksum = ")).unwrap();
    fs::write(&path, config.replace(line, "program_checksum = 0123456789abcdef (FNV-1a, 64 bits)")).unwrap();
    let outcome = run(&folder, "train --run run --data data.bin --threads 1 --resume");
    assert_eq!(outcome.code, Some(0), "{}", outcome.err);
    assert!(outcome.err.contains("started by another build of tal-train"), "{}", outcome.err);
    let log = fs::read_to_string(folder.path("run/log.txt")).unwrap();
    assert_eq!(log.matches("# Program: tal-train ").count(), 3, "{log}");
    assert_eq!(log.matches("started by another build of tal-train").count(), 1, "{log}");
    assert!(config.contains("\nprogram_commit = "), "{config}");
}

#[test]
fn a_file_that_is_too_small_is_used_up_and_the_log_says_so() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("too-small");
    make_data(&folder, 2000);
    // The default of 50 million training examples is far more than there are.
    let out = succeeds(&folder, &format!("train --run run {QUICK}"));
    assert!(out.contains("Training on 1,500 examples") && out.contains("50,000,000 were asked for"), "{out}");
    let config = fs::read_to_string(folder.path("run/config.txt")).unwrap();
    assert!(config.contains("\ntraining_examples_asked_for = 50000000\ntraining_examples = 1500\n"), "{config}");

    // But if nothing would be left to train on, that is an error.
    let error = fails(&folder, 1, "train --data data.bin --run other --seed 1 --no-blocklist");
    assert!(error.contains("2000 examples") && error.contains("nothing to train on"), "{error}");
    assert!(!folder.path("other").exists(), "a refused run left a folder behind");
}

#[test]
fn lambda_mixes_in_the_game_results() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("lambda");
    make_data(&folder, 9000);
    // Results that say the opposite of the scores.
    let mut records = read_records(&folder, "data.bin");
    for record in &mut records {
        record.result = if record.score > 0 { RESULT_LOSS } else { RESULT_WIN };
    }
    write_records(&folder, "data.bin", &records);
    let settings = "--data data.bin --seed 1 --val 1000 --batch 200 --passes 10 --threads 2 --no-blocklist";
    succeeds(&folder, &format!("train --run by-score {settings}"));
    succeeds(&folder, &format!("train --run by-result {settings} --lambda 0"));
    let queen_up = Position::from_fen("rnb1kbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1").unwrap();
    let score = |run: &str| {
        let file = format!("ARTIFICIAL-{run}.talnet");
        succeeds(&folder, &format!("export --run {run} --out {file}"));
        Network::from_bytes(&fs::read(folder.path(&file)).unwrap()).unwrap().evaluate(&queen_up)
    };
    assert!(score("by-score") > 300, "trained on scores: a queen up is good");
    assert!(score("by-result") < -300, "trained on these results: a queen up is bad");

    // With all results unknown, lambda has no effect at all.
    for record in &mut records {
        record.result = RESULT_UNKNOWN;
    }
    write_records(&folder, "data.bin", &records);
    succeeds(&folder, &format!("train --run unknown {settings} --lambda 0"));
    assert!(load(&folder, "unknown", 10).weights == load(&folder, "by-score", 10).weights);

    // The baseline uses the same mix. Here the scores are its own, so all of
    // its loss comes from the results.
    let baseline = "baseline --data data.bin --val 1000 --lambda 0 --threads 1";
    assert_eq!(hand_typed_loss(&folder, baseline), 0.0);
    records[8999].result = if records[8999].score > 0 { RESULT_LOSS } else { RESULT_WIN };
    write_records(&folder, "data.bin", &records);
    assert!(hand_typed_loss(&folder, baseline) > 0.0);
}

#[test]
fn losses_with_different_lambdas_are_not_mixed_up() {
    // Lambda decides what counts as the right answer. So the validation
    // losses of runs with different lambdas measure different things.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("lambda-losses");
    make_data(&folder, 2800);
    let mut records = read_records(&folder, "data.bin");
    for record in &mut records {
        record.result = if record.score > 0 { RESULT_WIN } else { RESULT_LOSS };
    }
    write_records(&folder, "data.bin", &records);
    succeeds(&folder, &format!("train --run mix {QUICK} --lambda 0.5"));
    succeeds(&folder, &format!("train --run score {QUICK}"));

    // A run with a mix also gets the loss against the score alone. Both
    // numbers are worked out here again from the checkpoints.
    let mut data = DataFile::open(&folder.path("data.bin")).unwrap();
    let mut loss = |run: &str, pass: u32, lambda: f64| {
        let weights = load(&folder, run, pass).weights;
        format!("{:.8}", average_loss(&mut data, 2300..2800, lambda, 1, |r| Ok(decimal_answer(&weights, r))).unwrap())
    };
    let (mix, score) = (table(&folder, "mix"), table(&folder, "score"));
    for pass in 0..=4 {
        let (mix, score) = (&mix[pass as usize], &score[pass as usize]);
        assert_eq!((mix.len(), score.len()), (7, 6));
        assert_eq!((&mix[2], &mix[6]), (&loss("mix", pass, 0.5), &loss("mix", pass, 1.0)));
        assert_eq!(score[2], loss("score", pass, 1.0));
        assert_ne!(mix[2], mix[6]);
    }
    let log = |run: &str| fs::read_to_string(folder.path(run).join("log.txt")).unwrap();
    let header = |run: &str| log(run).lines().find(|line| line.starts_with("pass ")).unwrap().to_string();
    assert!(header("mix").ends_with("  score_only_loss") && header("score").ends_with("  learning_rate"));
    // The hand-typed evaluation is the teacher here, so against the score
    // alone it is perfect, and only against the mix it is not.
    let hand_typed = |text: &str| -> Vec<f64> {
        let line = text.lines().find(|line| line.contains("the hand-typed evaluation ")).unwrap();
        line.split_whitespace().filter_map(|word| word.parse().ok()).collect()
    };
    let numbers = hand_typed(&log("mix"));
    assert!(numbers.len() == 2 && numbers[0] > 0.01 && numbers[1] == 0.0, "{numbers:?}");
    assert_eq!(hand_typed(&log("score")), [0.0]);

    // Every loss that is printed says which lambda it belongs to.
    let warning = |lambda: &str| format!("only with losses for the same examples and the same lambda ({lambda})");
    assert!(log("mix").contains(&warning("0.5")) && log("score").contains(&warning("1")), "{}", log("mix"));
    let out = succeeds(&folder, "baseline --data data.bin --val 500 --lambda 0.5 --threads 1");
    assert!(out.contains(&warning("0.5")), "{out}");
    assert_eq!(hand_typed(&out), numbers, "the same examples and lambda as in the run");
    assert_eq!(hand_typed(&succeeds(&folder, "baseline --data data.bin --val 500 --threads 1")), [0.0]);
    let out = succeeds(&folder, "export --run mix --out ARTIFICIAL-mix.talnet");
    assert!(out.contains(&format!("{} before rounding (lambda 0.5)", mix[4][2])), "{out}");
    let out = succeeds(&folder, "check-net --run mix --net ARTIFICIAL-mix.talnet --data data.bin --threads 1");
    assert!(out.contains("\nvalidation loss (lambda 0.5)\n"), "{out}");

    // The extra column does not get in the way of going on with a run.
    succeeds(&folder, &format!("train --run parts {QUICK} --lambda 0.5 --stop-after 3"));
    succeeds(&folder, "train --run parts --data data.bin --threads 1 --resume");
    assert_same_checkpoints(&folder, "mix", "parts", 4);
}

#[test]
fn scores_from_the_wrong_point_of_view_are_noticed_at_the_start() {
    // Without this warning such a run would look perfectly healthy: the
    // network copies the wrong scores and its loss goes down nicely.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("wrong-view");
    make_data(&folder, 2800);
    let good = command(&folder, &format!("train --run good {QUICK}")).output().unwrap();
    assert!(!String::from_utf8(good.stderr).unwrap().contains("wrong side's point of view"));

    let mut records = read_records(&folder, "data.bin");
    for record in &mut records {
        record.score = if record.black_to_move { -record.score } else { record.score };
    }
    write_records(&folder, "data.bin", &records);
    for line in [format!("train --run bad {QUICK}"), "baseline --data data.bin --val 500 --threads 1".to_string()] {
        let outcome = run(&folder, &line);
        assert_eq!(outcome.code, Some(0));
        assert!(outcome.err.contains("wrong side's point of view"), "{}", outcome.err);
    }
    let log = |run: &str| fs::read_to_string(folder.path(run).join("log.txt")).unwrap();
    assert!(log("bad").contains("wrong side's point of view") && !log("good").contains("wrong side's point of view"));
}

/// A block-list with one position that is not in the artificial data.
fn harmless_blocklist(folder: &TempFolder, name: &str) {
    let elsewhere = Position::from_fen("4k3/8/8/8/8/8/8/3QK3 w - - 0 1").unwrap();
    let elsewhere = Record::from_position(&elsewhere, 0, RESULT_UNKNOWN, 0, 0).unwrap();
    BlockList::from_keys(vec![record_key(&elsewhere)]).save(&folder.path(name)).unwrap();
}

#[test]
fn test_positions_are_kept_out_at_the_start_and_when_a_run_goes_on() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("block-list");
    make_data(&folder, 2800);
    let good = read_records(&folder, "data.bin");
    let save = |number: usize, name: &str| {
        BlockList::from_keys(vec![record_key(&good[number])]).save(&folder.path(name)).unwrap();
    };
    // One position in the middle of the training part (0 to 2299), and one
    // in the validation part. The network never sees the second one, but it
    // is chosen by its loss there.
    save(1234, "training.bin");
    save(2790, "validation.bin");
    for (list, number) in [("training.bin", 1234), ("validation.bin", 2790)] {
        let error = fails(&folder, 1, &format!("train --run run {}", quick_with(list)));
        assert!(error.contains("block-list") && error.contains(&good[number].to_fen()), "{list}: {error}");
    }
    // An empty list, or a file that is not one, is not a check.
    BlockList::empty().save(&folder.path("empty.bin")).unwrap();
    assert!(fails(&folder, 1, &format!("train --run run {}", quick_with("empty.bin"))).contains("empty"));
    assert!(fails(&folder, 1, &format!("train --run run {}", quick_with("data.bin"))).contains("data.bin"));
    // Neither is a list without the mirror images of the test positions. The
    // starting position shows it, whose mirror image is the same board with
    // Black to move.
    let key = |fen: &str| {
        let record = Record::from_position(&Position::from_fen(fen).unwrap(), 0, RESULT_UNKNOWN, 0, 0).unwrap();
        record_key(&record)
    };
    let start = ["w", "b"].map(|side| key(&format!("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR {side} - - 0 1")));
    let other = key("4k3/8/8/8/8/8/8/3QK3 w - - 0 1");
    BlockList::from_keys(vec![start[0], other]).save(&folder.path("old.bin")).unwrap();
    let error = fails(&folder, 1, &format!("train --run run {}", quick_with("old.bin")));
    assert!(error.contains("old.bin lacks the mirror images") && error.contains("tal-data blocklist"), "{error}");
    assert!(!folder.path("run").exists(), "a refused run left a folder behind");
    BlockList::from_keys(vec![start[0], start[1], other]).save(&folder.path("new.bin")).unwrap();
    succeeds(&folder, &format!("train --run with-new-list {} --stop-after 1", quick_with("new.bin")));

    // A list of other positions is fine, and both records say which list it
    // was.
    harmless_blocklist(&folder, "fine.bin");
    let bytes = fs::read(folder.path("fine.bin")).unwrap();
    let sum = checksum(&bytes[..bytes.len() - 8]);
    let expected = format!("fine.bin (1 positions, checksum {sum:016x}): none of them is in the data");
    succeeds(&folder, &format!("train --run run {} --stop-after 1", quick_with("fine.bin")));
    let read = |name: &str| fs::read_to_string(folder.path("run").join(name)).unwrap();
    assert!(read("config.txt").contains(&format!("\nblock_list = {expected}\n")), "{}", read("config.txt"));
    assert_eq!(read("log.txt").matches(&format!("\n# Block-list: {expected}\n")).count(), 1, "{}", read("log.txt"));

    // The list may be given again when the run goes on. It is looked at again
    // and that is on record too.
    let resume = "train --run run --data data.bin --threads 1 --resume";
    for (list, number) in [("training.bin", 1234), ("validation.bin", 2790)] {
        let error = fails(&folder, 1, &format!("{resume} --blocklist {list}"));
        assert!(error.contains("block-list") && error.contains(&good[number].to_fen()), "{list}: {error}");
    }
    succeeds(&folder, &format!("{resume} --blocklist fine.bin --stop-after 2"));
    assert_eq!(read("log.txt").matches(&format!("\n# Block-list: {expected}\n")).count(), 2, "{}", read("log.txt"));
    succeeds(&folder, resume);
}

#[test]
fn data_has_to_fit_its_manifest() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("manifests");
    make_data(&folder, 3000);
    let good = fs::read(folder.path("data.bin")).unwrap();
    let train = |run: &str| format!("train --run {run} {QUICK} --train 2000");
    let baseline = "baseline --data data.bin --val 500";

    // `make-test-data` writes a manifest in the style of `tal-gen`. One other
    // bit anywhere in the file is noticed: in the training part (0 to 1999),
    // in the part that is not used, and in the validation part.
    for number in [0, 1999, 2222, 2999] {
        let mut changed = good.clone();
        changed[number * RECORD_BYTES + 24] ^= 1; // the lowest bit of its score
        fs::write(folder.path("data.bin"), &changed).unwrap();
        for command in [&train("run"), baseline] {
            let error = fails(&folder, 1, command);
            assert!(error.contains("not the file that data.bin.manifest.txt describes"), "example {number}: {error}");
        }
    }
    fs::write(folder.path("data.bin"), &good).unwrap();
    succeeds(&folder, &train("by-gen"));
    let out = succeeds(&folder, baseline);
    assert!(out.contains("Manifest: data.bin.manifest.txt gives the same FNV-1a checksum as "), "{out}");

    // The style of `tal-data`, which uses another checksum.
    let manifest = format!("[shuffle]\nstatus: VALID\nbytes: 96000\nsha256: {}\n", sha256(&good));
    let path = folder.path("data.bin.manifest.txt");
    fs::write(&path, &manifest).unwrap();
    succeeds(&folder, &train("by-data"));
    let config = fs::read_to_string(folder.path("by-data/config.txt")).unwrap();
    assert!(config.contains("\nmanifest = data.bin.manifest.txt gives the same SHA-256 checksum as "), "{config}");
    // Data that its own maker has not finished is refused.
    fs::write(&path, manifest.replace("VALID", "INCOMPLETE")).unwrap();
    assert!(fails(&folder, 1, &train("run")).contains("status is INCOMPLETE"));
    assert!(!folder.path("run").exists(), "a refused run left a folder behind");
}

/// `tal-data` and the trainer were written separately, each with its own tests.
/// This one shows that they fit together: lines like those of the Lichess file go
/// in, and a run comes out whose record says where its data came from.
#[test]
fn a_pool_made_by_tal_data_can_be_trained_on() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("pool");
    make_data(&folder, 12_000);
    harmless_blocklist(&folder, "list.bin");

    // Every quiet position becomes a line: the board without the two move
    // counters, the score from White's point of view, and some quiet move.
    let mut text = String::new();
    for record in read_records(&folder, "data.bin") {
        let pos = record.to_position().unwrap();
        let quiet = legal_moves(&pos).iter().find(|mv| !mv.is_capture() && !mv.is_promotion());
        let Some(mv) = quiet.filter(|_| !pos.in_check()) else { continue };
        let fen = pos.to_fen();
        let board = fen.rsplitn(3, ' ').last().unwrap();
        let cp = if record.black_to_move { -record.score } else { record.score };
        text += &format!(r#"{{"fen":"{board}","evals":[{{"pvs":[{{"cp":{cp},"line":"{mv}"}}],"knodes":1,"depth":30}}]}}"#);
        text += "\n";
    }
    let input = InputFile {
        name: "lichess.jsonl.zst".to_string(),
        date: "2026-12-24".to_string(),
        bytes: 1,
        sha256: "0".repeat(64),
        lines: text.lines().count() as u64,
    };
    let settings = filter::Settings {
        blocklist: folder.path("list.bin"),
        min_depth: 20,
        scores_from: ScoresFrom::White,
        seed: 1,
        out: folder.path("buckets"),
        input,
    };
    let report = filter::run(text.as_bytes(), &settings).unwrap();
    assert!(report.problems.is_empty(), "{}", report.text);
    shuffle::run(&folder.path("buckets"), 2, &folder.path("pool.bin"), 500).unwrap();
    let kept = read_records(&folder, "pool.bin").len();
    assert!(kept > 9_000, "{kept}");

    let settings = "--seed 1 --blocklist list.bin --batch 500 --passes 1 --threads 2";
    succeeds(&folder, &format!("train --data pool.bin --run run {settings}"));
    let config = fs::read_to_string(folder.path("run/config.txt")).unwrap();
    for line in [
        "manifest = pool.bin.manifest.txt gives the same SHA-256 checksum as the data file has",
        "validation_examples = 500",
        &format!("training_source_1 = {} (Lichess evaluations)", kept - 500),
        "| [filter-lichess]",
        "| input name: lichess.jsonl.zst",
        "| [shuffle]",
        &format!("| records: {kept}"),
    ] {
        assert!(config.lines().any(|found| found == line), "no line '{line}' in:\n{config}");
    }
}

/// The same for self-play. Such a pool ends with the positions of whole batches
/// that were kept apart, so their games are nowhere else in it. Its manifest
/// says how many positions that are, and the trainer goes by it.
#[test]
fn a_pool_of_self_play_is_divided_where_its_manifest_says() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("batches");
    harmless_blocklist(&folder, "list.bin");
    let names = ["a.bin", "b.bin", "c.bin"];
    for ((name, games), seed) in names.iter().zip(whole_games(60).chunks(20)).zip(1001..) {
        let labelled = |record| Record { result: RESULT_WIN, depth: 8, source: SOURCE_STOCKFISH_LABELLED, ..record };
        let records: Vec<Record> = games.concat().into_iter().map(labelled).collect();
        write_batch(&folder.path(name), seed, &records);
    }
    let settings = pool::Settings {
        out: folder.path("pool.bin"),
        seed: 1,
        blocklist: folder.path("list.bin"),
        validation_files: 1,
        counter_limit: None,
        pile_size: pool::PILE_SIZE,
    };
    pool::run(&names.map(|name| folder.path(name)), &settings).unwrap();
    // The last batch was kept apart, all of it, except that a position comes
    // only once.
    let apart = read_records(&folder, "c.bin").iter().map(seen_by_the_network).collect::<HashSet<u64>>().len();
    let others = read_records(&folder, "pool.bin").len() - apart;
    assert!(apart > 900 && others > 1800, "{apart} and {others}");

    // Nobody has to give the number.
    let settings = "--data pool.bin --seed 1 --blocklist list.bin --batch 100 --passes 1 --threads 2";
    let read = |name: &str| fs::read_to_string(folder.path(name)).unwrap();
    succeeds(&folder, &format!("train --run run {settings}"));
    let config = read("run/config.txt");
    for line in [
        "manifest = pool.bin.manifest.txt gives the same SHA-256 checksum as the data file has",
        &format!("training_examples = {others}"),
        &format!("training_source_3 = {others} (Stockfish-labelled)"),
        "training_result_unknown = 0",
        &format!("validation_examples = {apart}"),
        &format!("validation_positions_also_trained_on = 0 of {apart}"),
        "| [pool]",
        "| validation set, inputs kept apart for it: c.bin",
    ] {
        assert!(config.lines().any(|found| found == line), "no line '{line}' in:\n{config}");
    }
    let log = read("run/log.txt");
    let whole = format!("# Validation on {} examples from the end of the data file. ", grouped(apart as u64));
    assert!(log.contains(&(whole + "They are the validation set that its manifest names.\n")), "{log}");
    assert!(!log.contains("come from the same games"), "{log}");
    let out = succeeds(&folder, "baseline --data pool.bin --threads 2");
    assert!(out.contains(&format!("on the last {} examples of pool.bin", grouped(apart as u64))), "{out}");

    // A number that is wrong by one already mixes the two parts.
    for (wrong, problem) in [(apart + 1, "would be used for validation"), (apart - 1, "would be trained on")] {
        let error = fails(&folder, 1, &format!("train --run wrong {settings} --val {wrong}"));
        assert!(error.contains("does not fit the manifest of pool.bin: 1 of the examples"), "{error}");
        assert!(error.contains(problem) && error.contains(&format!("or use --val {apart}\n")), "{error}");
        assert!(!folder.path("wrong").exists(), "a refused run left a folder behind");
    }
    // The same if the wrong number is in the manifest itself.
    let manifest = read("pool.bin.manifest.txt");
    let number = |count: usize| format!("\nvalidation set, records at the end: {count}\n");
    assert!(manifest.contains(&number(apart)), "{manifest}");
    fs::write(folder.path("pool.bin.manifest.txt"), manifest.replace(&number(apart), &number(apart - 1))).unwrap();
    for line in [format!("train --run wrong {settings}"), "baseline --data pool.bin --threads 2".to_string()] {
        let error = fails(&folder, 1, &line);
        let problem = format!("the last {} examples of pool.bin are its validation set, but they are not", apart - 1);
        assert!(error.contains(&problem), "{error}");
    }
    assert!(!folder.path("wrong").exists(), "a refused run left a folder behind");
    fs::write(folder.path("pool.bin.manifest.txt"), manifest).unwrap();
    // The right number may be given, and so may less of both parts.
    succeeds(&folder, &format!("train --run right {settings} --val {apart}"));
    assert_same_checkpoints(&folder, "run", "right", 1);
    succeeds(&folder, &format!("train --run less {settings} --train 500 --val 100"));
    assert!(read("less/log.txt").contains("They are a part of the validation set that its manifest names.\n"));
}

#[test]
fn real_data_without_proof_of_its_origin_gets_warnings() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("origin");
    make_data(&folder, 2800);
    harmless_blocklist(&folder, "list.bin");
    let no_origin = "no manifest proves where this data came from";
    let no_list = "was not compared with the block-list";
    let warnings = |run: &str, settings: &str| -> (bool, bool) {
        let outcome = self::run(&folder, &format!("train --run {run} {settings}"));
        assert_eq!(outcome.code, Some(0), "{}", outcome.err);
        let log = fs::read_to_string(folder.path(run).join("log.txt")).unwrap();
        for text in [no_origin, no_list] {
            assert_eq!(outcome.err.contains(text), log.contains(text), "screen and log differ about '{text}'");
        }
        (log.contains(no_origin), log.contains(no_list))
    };
    // Artificial data needs neither.
    assert_eq!(warnings("artificial", QUICK), (false, false));

    // The same positions, marked as coming from real games.
    let mut records = read_records(&folder, "data.bin");
    for record in &mut records {
        record.source = 1;
    }
    write_records(&folder, "data.bin", &records);
    assert_eq!(warnings("nothing", QUICK), (true, true));
    assert_eq!(warnings("list", &quick_with("list.bin")), (true, false));
    // Notes about the folder, or a manifest without a checksum, prove nothing.
    fs::write(folder.path("MANIFEST.txt"), "sha256: 0123\n").unwrap();
    assert_eq!(warnings("folder", &quick_with("list.bin")), (true, false));
    let manifest = folder.path("data.bin.manifest.txt");
    fs::write(&manifest, "made by hand\n").unwrap();
    assert_eq!(warnings("by-hand", &quick_with("list.bin")), (true, false));
    let sum = checksum(&fs::read(folder.path("data.bin")).unwrap());
    fs::write(&manifest, format!("data_checksum_fnv1a = {sum:016x}\n")).unwrap();
    assert_eq!(warnings("everything", &quick_with("list.bin")), (false, false));
    assert_eq!(warnings("no-list", QUICK), (false, true));
}

/// Runs the program with its standard output, or its standard error, going
/// nowhere: it is a pipe (a connection between two programs), and the reader at
/// its other end has gone. That happens when the program that shows or saves the
/// messages is closed before the run is over. Returns the exit code.
fn with_nobody_reading(folder: &TempFolder, line: &str, standard_output: bool) -> Option<i32> {
    let (reader, writer) = pipe().unwrap();
    drop(reader);
    let mut command = command(folder, line);
    if standard_output {
        command.stdout(writer).stderr(Stdio::null());
    } else {
        command.stderr(writer).stdout(Stdio::null());
    }
    command.status().unwrap().code()
}

#[test]
fn a_run_does_not_end_because_nobody_reads_its_messages() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("nobody-reads");
    make_data(&folder, 2800);
    succeeds(&folder, &format!("train --run read {QUICK}"));
    for (run, standard_output) in [("no-output", true), ("no-errors", false)] {
        for line in [
            format!("train --run {run} {QUICK}"),
            format!("export --run {run} --out ARTIFICIAL-{run}.talnet"),
            format!("check-net --run {run} --net ARTIFICIAL-{run}.talnet --data data.bin"),
            "baseline --data data.bin --val 500".to_string(),
            "help".to_string(),
        ] {
            assert_eq!(with_nobody_reading(&folder, &line, standard_output), Some(0), "{run}: {line}");
        }
        assert_same_checkpoints(&folder, "read", run, 4);
    }
    // A failure is still a failure, even if nobody reads why.
    assert_eq!(with_nobody_reading(&folder, "baseline --data missing.bin", false), Some(1));
    assert_eq!(with_nobody_reading(&folder, "train --bogus", false), Some(2));
}

#[test]
fn damaged_data_stops_a_run_before_it_starts() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("bad-data");
    make_data(&folder, 2800);
    let good = read_records(&folder, "data.bin");

    // A damaged example in the training part and one in the validation part.
    for number in [777, 2790] {
        let mut bytes: Vec<u8> = good.iter().flat_map(|r| r.to_bytes()).collect();
        bytes[number * RECORD_BYTES + 27] = 0x80; // unknown flags
        write_data(&folder, "data.bin", &bytes);
        let error = fails(&folder, 1, &format!("train --run run {QUICK}"));
        assert!(error.contains(&format!("example number {number} ")), "{error}");
    }
    // A position that breaks the rules of chess, in good order otherwise:
    // White to move, although Black is in check.
    let mut records = good.clone();
    let check = Position::from_fen("4k3/8/8/8/8/8/4R3/4K3 b - - 0 1").unwrap();
    records[2795] = Record::from_position(&check, 0, RESULT_UNKNOWN, 0, 0).unwrap();
    records[2795].black_to_move = false;
    write_records(&folder, "data.bin", &records);
    let error = fails(&folder, 1, &format!("train --run run {QUICK}"));
    assert!(error.contains("example number 2795 ") && error.contains("not a legal position"), "{error}");
    // A file cut off in the middle of an example.
    write_data(&folder, "data.bin", &good[0].to_bytes()[..31]);
    assert!(fails(&folder, 1, &format!("train --run run {QUICK}")).contains("31 bytes"));

    assert!(!folder.path("run").exists(), "a refused run left a folder behind");
}

#[test]
fn a_network_from_artificial_data_cannot_be_taken_for_a_real_one() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("artificial");
    make_data(&folder, 2800);
    let warning = "ARTIFICIAL TEST DATA (source value 0)";
    // Runs a command that has to succeed. Says whether it gave the warning.
    let warns = |line: &str| {
        let outcome = run(&folder, line);
        assert_eq!(outcome.code, Some(0), "{line}: {}", outcome.err);
        outcome.err.contains(warning)
    };
    let check = |name: &str| format!("check-net --run {name} --data data.bin --threads 1 --net");

    // Every command that touches such data says so, on standard error.
    assert!(warns(&format!("train --run test {QUICK} --stop-after 1")));
    assert!(warns("train --run test --data data.bin --threads 2 --resume"));
    assert!(warns("baseline --data data.bin --val 500 --threads 1"));
    // Standard error is easy to miss, and a script sees only the exit code.
    // So the network has to carry the warning in its own name.
    for name in ["tal-1.talnet", "artificial-1.talnet"] {
        let error = fails(&folder, 1, &format!("export --run test --out {name}"));
        assert!(error.contains("must begin with ARTIFICIAL-"), "{error}");
        assert!(!folder.path(name).exists());
    }
    fs::create_dir(folder.path("ARTIFICIAL-folder")).unwrap();
    fails(&folder, 1, "export --run test --out ARTIFICIAL-folder/tal-1.talnet");
    assert!(warns("export --run test --out ARTIFICIAL-1.talnet"));
    assert!(warns(&format!("{} ARTIFICIAL-1.talnet", check("test"))));

    // One artificial example is enough, even if it is only for validation.
    let mut records = read_records(&folder, "data.bin");
    for record in &mut records[..2799] {
        record.source = 2;
    }
    write_records(&folder, "data.bin", &records);
    assert!(warns(&format!("train --run mixed {QUICK}")));
    assert!(warns("baseline --data data.bin --val 500 --threads 1"));
    fails(&folder, 1, "export --run mixed --out tal-1.talnet");

    // Without any, there is nothing to warn about.
    records[2799].source = 2;
    write_records(&folder, "data.bin", &records);
    assert!(!warns(&format!("train --run real {QUICK}")));
    assert!(!warns("baseline --data data.bin --val 500 --threads 1"));
    assert!(!warns("export --run real --out tal-1.talnet"));
    assert!(!warns(&format!("{} tal-1.talnet", check("real"))));
}

#[test]
fn check_net_fails_whenever_something_is_wrong() {
    // `check-net` stands between training and playing, and scripts only see
    // its exit code. So each thing it can find is shown to it once.
    let _turn = one_at_a_time();
    let folder = TempFolder::new("check-net");
    make_data(&folder, 2800);
    succeeds(&folder, &format!("train --run run {QUICK}"));
    succeeds(&folder, "export --run run --out ARTIFICIAL-good.talnet");
    let good_news = "The trainer and the engine agree.";
    let check = "check-net --data data.bin --threads 1";
    assert!(succeeds(&folder, &format!("{check} --run run --net ARTIFICIAL-good.talnet")).contains(good_news));
    let refused = |rest: &str| {
        let outcome = run(&folder, &format!("{check} {rest}"));
        assert_eq!(outcome.code, Some(1), "{rest}: {}", outcome.err);
        assert!(!outcome.out.contains(good_news), "{rest}: {}", outcome.out);
        outcome.err
    };

    // A mistake in the export: the two halves of the output weights swapped.
    // The file is in order, the engine reads it without complaint, and the
    // trainer agrees with the engine about what it says. It just is not the
    // network that was trained.
    let mut network = Network::from_bytes(&fs::read(folder.path("ARTIFICIAL-good.talnet")).unwrap()).unwrap();
    network.output_weights.swap(0, 1);
    fs::write(folder.path("ARTIFICIAL-swapped.talnet"), network.to_bytes()).unwrap();
    let error = refused("--run run --net ARTIFICIAL-swapped.talnet");
    assert!(error.contains("numbers in the network file are not the trained weights"), "{error}");
    assert!(error.contains("The first: W2[0][0]"), "{error}");

    // The scores are not the ones that were measured during training.
    let mut state = load(&folder, "run", 4);
    state.validation_loss += 0.000_001;
    fs::create_dir(folder.path("altered")).unwrap();
    let altered = state.save(&folder.path("altered")).unwrap();
    let error = refused(&format!("--checkpoint {} --net ARTIFICIAL-good.talnet", altered.display()));
    assert!(error.contains("saved with the checkpoint"), "{error}");

    // Training that went wrong: far too large steps push the weights to
    // their limits, and most scores to the engine's highest or lowest.
    // Trainer and engine agree about them, but that says nothing.
    succeeds(&folder, &format!("train --run ruined {QUICK} --lr 0.9 --final-lr 0.9"));
    succeeds(&folder, "export --run ruined --out ARTIFICIAL-ruined.talnet");
    let error = refused("--run ruined --net ARTIFICIAL-ruined.talnet");
    assert!(error.contains("20000 centipawns"), "{error}");

    // No training at all: the random starting weights.
    succeeds(&folder, "export --checkpoint run/checkpoint-000.bin --out ARTIFICIAL-random.talnet");
    let error = refused("--checkpoint run/checkpoint-000.bin --net ARTIFICIAL-random.talnet");
    assert!(error.contains("always answering \"equal\""), "{error}");
}

#[test]
fn export_and_check_refuse_what_does_not_belong_together() {
    let _turn = one_at_a_time();
    let folder = TempFolder::new("refusals");
    make_data(&folder, 2800);
    succeeds(&folder, &format!("train --run half {QUICK} --stop-after 2"));
    let net = "ARTIFICIAL-2.talnet";
    let check = |checkpoint: u32, net: &str, data: &str| {
        let name = checkpoint::file_name(checkpoint);
        format!("check-net --checkpoint half/{name} --net {net} --data {data} --threads 1")
    };

    // An unfinished run has to be asked for by name.
    let error = fails(&folder, 1, &format!("export --run half --out {net}"));
    assert!(error.contains("2 of 4 passes") && error.contains("--checkpoint"), "{error}");
    assert!(!folder.path(net).exists());
    let out = succeeds(&folder, &format!("export --checkpoint half/checkpoint-002.bin --out {net}"));
    assert!(out.contains("2 of 4 passes"), "{out}");
    succeeds(&folder, &check(2, net, "data.bin"));

    // Nothing is overwritten.
    let error = fails(&folder, 1, &format!("export --checkpoint half/checkpoint-001.bin --out {net}"));
    assert!(error.contains("already exists"), "{error}");

    // The network of another checkpoint, a damaged file, other data.
    let error = fails(&folder, 1, &check(1, net, "data.bin"));
    assert!(error.contains("not made from this checkpoint"), "{error}");
    let mut bytes = fs::read(folder.path(net)).unwrap();
    bytes[1000] ^= 1;
    fs::write(folder.path("damaged.talnet"), bytes).unwrap();
    let error = fails(&folder, 1, &check(2, "damaged.talnet", "data.bin"));
    assert!(error.contains("the engine refuses the network file") && error.contains("damaged"), "{error}");
    succeeds(&folder, "make-test-data --out other.bin --count 2800 --seed 2");
    let error = fails(&folder, 1, &check(2, net, "other.bin"));
    assert!(error.contains("not the data this network was trained with"), "{error}");
}
