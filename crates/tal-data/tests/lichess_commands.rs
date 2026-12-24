//! `survey-lichess` and `filter-lichess`, run as programs on thousands of
//! sample lines whose right answers are known (see `common/samples.rs`).

mod common;
use common::samples::{blocklist, Sample, Samples};
use common::{count_lines, filter_args, tal_data, Answer, Folder, INPUT_SHA256};

use std::io::{BufRead, Read};

use tal_core::position::Position;
use tal_data::blocklist::{position_key, BlockList};
use tal_data::buckets::bucket_path;
use tal_data::filter::{self, Settings};
use tal_data::input::InputFile;
use tal_data::lichess::Reason;
use tal_data::manifest::Manifest;
use tal_data::point_of_view::ScoresFrom;
use tal_data::pretty::with_commas;

/// Sample lines, tidy and untidy ones, from one point of view.
fn samples(count: usize, scores_from: ScoresFrom) -> Vec<Sample> {
    let mut samples = Samples::new(2026, scores_from);
    samples.untidy = true;
    (0..count).map(|_| samples.next_sample()).collect()
}

fn text(samples: &[Sample]) -> Vec<u8> {
    samples.iter().map(|sample| sample.line.clone() + "\n").collect::<String>().into_bytes()
}

/// How many of the samples must be dropped for this reason.
fn expected(samples: &[Sample], reason: Reason) -> u64 {
    samples.iter().filter(|sample| sample.answer == Err(reason)).count() as u64
}

/// The records that must come out, sorted, because their order is random.
fn expected_records(samples: &[Sample]) -> Vec<[u8; 32]> {
    let mut records: Vec<[u8; 32]> =
        samples.iter().filter_map(|sample| sample.answer.ok()).map(|record| record.to_bytes()).collect();
    records.sort_unstable();
    records
}

/// Runs the filter with the block-list the samples expect.
fn filter(folder: &Folder, out: &str, scores_from: &str, seed: &str, input: &[u8]) -> Answer {
    filter_expecting(count_lines(input).max(1), folder, out, scores_from, seed, input)
}

/// The same, told that the file has this many lines.
fn filter_expecting(
    lines: usize,
    folder: &Folder,
    out: &str,
    scores_from: &str,
    seed: &str,
    input: &[u8],
) -> Answer {
    if !folder.path("list.bin").exists() {
        blocklist().save(&folder.path("list.bin")).unwrap();
    }
    tal_data(&filter_args(&folder.arg("list.bin"), &folder.arg(out), scores_from, seed, lines), input)
}

/// All 64 bucket files.
fn buckets(folder: &Folder, out: &str) -> Vec<Vec<u8>> {
    (0..64).map(|i| std::fs::read(bucket_path(&folder.path(out), i)).unwrap()).collect()
}

fn manifest(folder: &Folder, out: &str) -> Manifest {
    Manifest::load(&folder.path(out).join("manifest.txt")).unwrap()
}

#[test]
fn the_filter_keeps_exactly_what_it_should() {
    for scores_from in [ScoresFrom::White, ScoresFrom::Mover] {
        let folder = Folder::new(&format!("filter-{}", scores_from.word()));
        let samples = samples(20_000, scores_from);
        let answer = filter(&folder, "buckets", scores_from.word(), "7", &text(&samples)).ok();

        // Every record that should be there is, once, and nothing else.
        let buckets = buckets(&folder, "buckets");
        let mut records: Vec<[u8; 32]> =
            buckets.concat().chunks(32).map(|bytes| bytes.try_into().unwrap()).collect();
        records.sort_unstable();
        let expected_records = expected_records(&samples);
        assert!(expected_records.len() > 5_000, "too few to mean anything: {}", expected_records.len());
        assert!(records == expected_records, "{} records, not {}", records.len(), expected_records.len());

        // Every drop is counted under the right reason.
        let manifest = manifest(&folder, "buckets");
        assert_eq!(manifest.get("status"), Ok("VALID"));
        assert_eq!(manifest.number("lines read"), Ok(20_000));
        assert_eq!(manifest.number("kept"), Ok(expected_records.len() as u64));
        for reason in Reason::ALL {
            let count = expected(&samples, reason);
            assert!(count > 0, "the samples have no case of {}", reason.label());
            assert_eq!(manifest.number(&format!("dropped by {}", reason.label())), Ok(count), "{}", reason.label());
            assert!(answer.out.contains(&with_commas(count)));
        }
        assert_eq!(manifest.get("point of view found in the data"), Ok(scores_from.word()));

        // About the same number in every bucket. The limits are five times
        // the usual spread away from the average.
        let average = expected_records.len() as f64 / 64.0;
        for (i, bucket) in buckets.iter().enumerate() {
            let count = bucket.len() / 32;
            assert_eq!(manifest.number(&format!("records in bucket {i:02}")), Ok(count as u64));
            assert!((count as f64 - average).abs() < 5.0 * average.sqrt(), "bucket {i} holds {count}, not {average}");
        }
    }
}

#[test]
fn the_manifest_says_how_the_data_was_made() {
    let folder = Folder::new("filter-manifest");
    let input = text(&samples(5_000, ScoresFrom::White));
    filter(&folder, "buckets", "white", "7", &input).ok();
    let text = folder.read_text("buckets/manifest.txt");
    let list_sha = tal_data::sha256::sha256(&folder.read("list.bin"));
    let program_sha = tal_data::sha256::sha256(&std::fs::read(env!("CARGO_BIN_EXE_tal-data")).unwrap());
    for line in [
        "[filter-lichess]",
        "input name: samples.jsonl.zst",
        "input date: 2026-12-02",
        "input bytes: 123456",
        &format!("input sha256: {INPUT_SHA256}"),
        "input lines, expected: 5000",
        "lines read: 5000",
        &format!("program file: tal-data{}", std::env::consts::EXE_SUFFIX),
        &format!("program sha256: {program_sha}"),
        "block-list file: list.bin",
        "block-list keys: 42",
        &format!("block-list sha256: {list_sha}"),
        "depth cut-off: 24",
        "score cut-off: 2000",
        "point of view of the scores, as set: white",
        "point of view found in the data: white",
        "seed: 7",
    ] {
        assert!(text.lines().any(|l| l == line), "no line '{line}' in:\n{text}");
    }
    // The commit it was built from, unless these files are a copy without git.
    // (tal-gen, which asks the same build script, tests that it is the right one.)
    let commit = manifest(&folder, "buckets").get("program commit").unwrap().to_string();
    let hash = commit.split(' ').next().unwrap();
    assert!(commit == "unknown" || hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()), "{commit}");
    assert_eq!(text.lines().filter(|line| line.starts_with("score sign, ")).count(), 5, "{text}");
    assert!(!text.contains(folder.path("").to_str().unwrap()), "a folder name got in:\n{text}");
}

#[test]
fn the_same_seed_gives_the_same_bytes() {
    let folder = Folder::new("filter-seed");
    let input = text(&samples(5_000, ScoresFrom::White));
    for (out, seed) in [("a", "7"), ("b", "7"), ("c", "8")] {
        filter(&folder, out, "white", seed, &input).ok();
    }
    assert!(buckets(&folder, "a") == buckets(&folder, "b"));
    assert_eq!(folder.read("a/manifest.txt"), folder.read("b/manifest.txt"));
    // Another seed deals the same records differently.
    assert!(buckets(&folder, "a") != buckets(&folder, "c"));
    let fingerprint = |out| manifest(&folder, out).get("fingerprint of all records in any order").unwrap().to_string();
    assert_eq!(fingerprint("a"), fingerprint("c"));
}

/// Runs both commands on input that must be refused, and checks that both
/// say so and that the filter's manifest warns everyone.
#[track_caller]
fn both_refuse(name: &str, input: &[u8], clue: &str) {
    let folder = Folder::new(name);
    filter(&folder, "buckets", "white", "7", input).failed(1, clue);
    let manifest = manifest(&folder, "buckets");
    assert_eq!(manifest.get("status"), Ok("INVALID"));
    assert!(manifest.to_text().contains(clue), "{}", manifest.to_text());
    tal_data(&["survey-lichess"], input).failed(1, clue);
}

#[test]
fn a_wrong_point_of_view_makes_the_data_invalid() {
    for (truth, setting) in [(ScoresFrom::White, "mover"), (ScoresFrom::Mover, "white")] {
        let folder = Folder::new(&format!("filter-wrong-{setting}"));
        let input = text(&samples(8_000, truth));
        let clue = format!("the setting says '{setting}', but the data says the scores are from '{}'", truth.word());
        filter(&folder, "buckets", setting, "7", &input).failed(1, &clue);
        let manifest = manifest(&folder, "buckets");
        assert_eq!(manifest.get("status"), Ok("INVALID"));
        assert!(manifest.get("problem 1").unwrap().contains(&clue));
        assert_eq!(manifest.get("point of view found in the data"), Ok(truth.word()));
    }
}

#[test]
fn a_wrong_point_of_view_is_noticed_early() {
    // Lines that show clearly whose point of view the scores are from, and
    // many more lines with a forced mate, which say nothing about it.
    let evidence = text(&samples(8_000, ScoresFrom::White));
    let mate = r#"{"fen":"7k/5Q2/5K2/8/8/8/8/8 w - -","evals":[{"pvs":[{"mate":1,"line":"f7g7"}],"knodes":1,"depth":9}]}"#;
    let block = format!("{mate}\n").repeat(100_000).into_bytes();
    let total = 8_000 + 11 * 100_000;
    let run = |scores_from: ScoresFrom, evidence_first: bool| {
        let folder = Folder::new(&format!("filter-early-{}", scores_from.word()));
        blocklist().save(&folder.path("list.bin")).unwrap();
        let settings = Settings {
            blocklist: folder.path("list.bin"),
            min_depth: 24,
            scores_from,
            seed: 7,
            out: folder.path("buckets"),
            input: InputFile {
                name: "samples.jsonl.zst".to_string(),
                date: "2026-12-02".to_string(),
                bytes: 123_456,
                sha256: INPUT_SHA256.to_string(),
                lines: total,
            },
        };
        // One block after the other, without holding them all in memory.
        let mut parts = vec![block.as_slice(); 11];
        parts.insert(if evidence_first { 0 } else { 11 }, &evidence);
        let nothing: Box<dyn BufRead> = Box::new(std::io::empty());
        let input = parts.into_iter().fold(nothing, |input, part| Box::new(input.chain(part)));
        let report = filter::run(input, &settings).unwrap();
        (report.problems, manifest(&folder, "buckets").number("lines read").unwrap())
    };
    // Nothing is clear yet after a million lines. That is no reason to stop.
    assert_eq!(run(ScoresFrom::White, false), (vec![], total));
    // The opposite of the setting is clear after a million lines. That is.
    let (problems, lines) = run(ScoresFrom::Mover, true);
    assert_eq!(lines, 1_000_000, "it should have stopped at the first look: {problems:?}");
    // One problem, not two: that lines are missing is no news after this.
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("WRONG POINT OF VIEW"), "{problems:?}");
    assert!(problems[0].ends_with("broken off after 1,000,000 lines"), "{problems:?}");
}

#[test]
fn an_unclear_point_of_view_makes_the_data_invalid() {
    // Half the lines from each point of view: no reading fits.
    let mut mixed = samples(8_000, ScoresFrom::White);
    mixed.extend(samples(8_000, ScoresFrom::Mover));
    both_refuse("unclear", &text(&mixed), "fit neither White's point of view nor the mover's");
    // Too few lines to tell anything.
    both_refuse("too-few", &text(&samples(50, ScoresFrom::White)), "too few positions to tell");
}

#[test]
fn unreadable_input_makes_the_data_invalid() {
    let good = text(&samples(8_000, ScoresFrom::White));
    let mut rubbish = good.clone();
    rubbish.extend("what is this?\n".repeat(100).bytes());
    both_refuse("rubbish", &rubbish, "More than 1% means the file is not in the format we expect");
    // Cut off in the middle of the last line.
    both_refuse("cut-short", &good[..good.len() - 30], "it was cut short");
    both_refuse("nothing", b"", "there was nothing to read");
}

#[test]
fn missing_lines_make_the_data_invalid() {
    // A damaged download can end exactly between two lines. Then every line
    // that did arrive is in order, and only their number gives it away.
    let folder = Folder::new("filter-lines");
    let all = text(&samples(8_000, ScoresFrom::White));
    let part: Vec<u8> = all.split_inclusive(|byte| *byte == b'\n').take(7_000).flatten().copied().collect();
    let clue = "7,000 lines were read, but the file must have 8,000";
    filter_expecting(8_000, &folder, "cut", "white", "7", &part).failed(1, clue);
    let cut = manifest(&folder, "cut");
    assert_eq!(cut.get("status"), Ok("INVALID"));
    assert!(cut.get("problem 1").unwrap().contains(clue));
    assert_eq!((cut.number("lines read"), cut.number("input lines, expected")), (Ok(7_000), Ok(8_000)));
    // One line more than there should be is no better than one less.
    filter_expecting(7_999, &folder, "longer", "white", "7", &all).failed(1, "8,000 lines were read");
    filter_expecting(8_000, &folder, "whole", "white", "7", &all).ok();
}

#[test]
fn the_filter_needs_every_setting() {
    let folder = Folder::new("filter-usage");
    blocklist().save(&folder.path("list.bin")).unwrap();
    let all = filter_args(&folder.arg("list.bin"), &folder.arg("buckets"), "white", "7", 100);
    let options: Vec<&str> = all[1..].iter().step_by(2).map(String::as_str).collect();
    for option in [
        "--blocklist",
        "--min-depth",
        "--point-of-view",
        "--seed",
        "--out",
        "--input-name",
        "--input-date",
        "--input-bytes",
        "--input-sha256",
        "--expect-lines",
    ] {
        let place = 1 + 2 * options.iter().position(|o| *o == option).unwrap();
        let without = [&all[..place], &all[place + 2..]].concat();
        tal_data(&without, b"").failed(2, &format!("the option {option} is required"));
    }
    for (option, wrong, clue) in [
        ("--min-depth", "256", "--min-depth needs a whole number"),
        ("--min-depth", "-1", "--min-depth needs a whole number"),
        ("--point-of-view", "black", "the point of view must be 'white' or 'mover'"),
        ("--seed", "x", "--seed needs a whole number"),
        ("--input-name", "/home/ann/evals.zst", "without folders"),
        ("--input-date", "yesterday", "must be a date like 2026-12-02"),
        ("--input-bytes", "22.6GB", "--input-bytes needs a whole number"),
        ("--input-sha256", "abc", "64 hexadecimal digits"),
        ("--expect-lines", "all", "--expect-lines needs a whole number"),
    ] {
        let mut args = all.clone();
        args[2 + 2 * options.iter().position(|o| *o == option).unwrap()] = wrong.to_string();
        tal_data(&args, b"").failed(2, clue);
    }
    let unknown = [all.as_slice(), &["--depth".to_string(), "24".to_string()]].concat();
    tal_data(&unknown, b"").failed(2, "unknown option --depth");
    assert!(!folder.path("buckets").exists(), "a wrong command line must not leave anything behind");
}

#[test]
fn the_filter_refuses_a_used_folder() {
    let folder = Folder::new("filter-refuses");
    let input = text(&samples(100, ScoresFrom::White));
    folder.write("buckets/notes.txt", "something of value");
    filter(&folder, "buckets", "white", "7", &input).failed(1, "is not empty");
    assert_eq!(folder.read_text("buckets/notes.txt"), "something of value");
}

#[test]
fn no_command_works_with_a_bad_block_list() {
    let folder = Folder::new("bad-list");
    let input = text(&samples(100, ScoresFrom::White));
    folder.write("records.bin", "");
    let (list, records) = (folder.arg("list.bin"), folder.arg("records.bin"));
    let all_refuse = |clue: &str| {
        filter(&folder, "buckets", "white", "7", &input).failed(1, clue);
        tal_data(&["survey-lichess", "--blocklist", &list], &input).failed(1, clue);
        tal_data(&["stats", &records, "--blocklist", &list], b"").failed(1, clue);
        assert!(!folder.path("buckets").exists(), "it should not even have started");
    };

    let mut damaged = blocklist().to_bytes();
    damaged[20] ^= 1;
    folder.write("list.bin", damaged);
    all_refuse("damaged");
    // Nothing is on it, so everything would seem to be fine.
    folder.write("list.bin", BlockList::empty().to_bytes());
    all_refuse("empty block-list");
    // From before mirror images were added: the starting position is there,
    // the same with Black to move is not.
    let start = position_key(&Position::startpos()).unwrap();
    folder.write("list.bin", BlockList::from_keys(vec![start]).to_bytes());
    all_refuse("lacks the mirror images");
    // Not there at all. (The filter's helper above would make a new one.)
    std::fs::remove_file(folder.path("list.bin")).unwrap();
    tal_data(&["survey-lichess", "--blocklist", &list], &input).failed(1, "cannot read");
    tal_data(&["stats", &records, "--blocklist", &list], b"").failed(1, "cannot read");
}

#[test]
fn an_interrupted_run_leaves_a_manifest_that_says_so() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let folder = Folder::new("filter-interrupted");
    blocklist().save(&folder.path("list.bin")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tal-data"))
        .args(filter_args(&folder.arg("list.bin"), &folder.arg("buckets"), "white", "7", 200))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // It waits for more input after these lines, and is stopped there.
    child.stdin.as_mut().unwrap().write_all(&text(&samples(100, ScoresFrom::White))).unwrap();
    let last_bucket = bucket_path(&folder.path("buckets"), 63);
    for _ in 0..1_000 {
        if last_bucket.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(manifest(&folder, "buckets").get("status"), Ok("INCOMPLETE"));
}

#[test]
fn the_survey_counts_the_same_as_the_filter() {
    let folder = Folder::new("survey");
    let samples = samples(20_000, ScoresFrom::Mover);
    let input = text(&samples);
    blocklist().save(&folder.path("list.bin")).unwrap();
    let out = tal_data(&["survey-lichess", "--blocklist", &folder.arg("list.bin")], &input).ok().out;

    // The number in a row of one of the tables.
    let number = |row: &str, column: usize| -> u64 {
        let line = out.lines().find(|line| line.trim_start().starts_with(row)).unwrap_or_else(|| panic!("{row}: {out}"));
        let rest: Vec<&str> = line.trim_start()[row.len()..].split_whitespace().collect();
        rest[column].replace(',', "").parse().unwrap_or_else(|_| panic!("{row}: {line}"))
    };
    assert_eq!(number("Lines read:", 0), 20_000);
    for reason in Reason::ALL {
        // These two depend on the cut-off, which a survey does not have.
        if !matches!(reason, Reason::TooShallow | Reason::Blocked) {
            assert_eq!(number(reason.label(), 0), expected(&samples, reason), "{}", reason.label());
        }
    }
    assert!(number(Reason::Blocked.label(), 0) >= expected(&samples, Reason::Blocked));

    // The table of depths must say what a cut-off at 24 keeps, which is what
    // the filter keeps with that setting. And one at 0 keeps those as well
    // that the filter drops for being too shallow, minus the blocked ones.
    let kept = expected_records(&samples).len() as u64;
    assert_eq!(number("24 ", 3), kept, "{out}");
    let blocked_and_shallow = number(Reason::Blocked.label(), 0) - expected(&samples, Reason::Blocked);
    assert_eq!(number("0 ", 3), kept + expected(&samples, Reason::TooShallow) - blocked_and_shallow, "{out}");
    assert!(out.contains("Finding: the scores are from the point of view of the side TO MOVE."), "{out}");
}

#[test]
fn a_survey_of_the_first_lines_only() {
    let input = text(&samples(9_000, ScoresFrom::White));
    let out = tal_data(&["survey-lichess", "--stop-after", "8000"], &input).ok().out;
    assert!(out.starts_with("Lines read: 8,000  (stopped there because of --stop-after)\n"), "{out}");
    assert!(out.contains("Finding: the scores are from WHITE's point of view."), "{out}");
    // Without a block-list it must not look as if nothing were blocked.
    assert!(out.contains("NOT COUNTED: no --blocklist was given"), "{out}");
    tal_data(&["survey-lichess", "--stop-after", "many"], b"").failed(2, "--stop-after needs a whole number");
    tal_data(&["survey-lichess", "file.jsonl"], b"").failed(2, "'file.jsonl' is not expected here");
}
