//! From the filter's buckets to the finished pool, and looking into it:
//! `shuffle`, `stats` and `dump`, run as programs.

mod common;
use common::samples::{blocklist, Samples};
use common::{filter_args, mirrored, tal_data, Answer, Folder};

use std::collections::{HashMap, HashSet};
use std::fs;
use std::process::Command;

use tal_core::position::Position;
use tal_data::blocklist::{position_key, BlockList};
use tal_data::buckets::{bucket_path, BucketWriter};
use tal_data::manifest::{Manifest, Program, VALID};
use tal_data::mirror::mirror;
use tal_data::overlap::seen_before;
use tal_data::point_of_view::ScoresFrom;
use tal_data::record::{Record, RESULT_DRAW, RESULT_LOSS, RESULT_UNKNOWN, RESULT_WIN, SOURCE_LICHESS_EVALS};
use tal_data::sha256::sha256;

/// Fills the folder "buckets" from `lines` sample lines. Answers with the
/// records that must be in it, in the order they came in.
fn fill_buckets(folder: &Folder, lines: usize) -> Vec<[u8; 32]> {
    let mut samples = Samples::new(77, ScoresFrom::White);
    let samples: Vec<_> = (0..lines).map(|_| samples.next_sample()).collect();
    let input: String = samples.iter().map(|sample| sample.line.clone() + "\n").collect();
    blocklist().save(&folder.path("list.bin")).unwrap();
    let args = filter_args(&folder.arg("list.bin"), &folder.arg("buckets"), "white", "7", lines);
    tal_data(&args, input.as_bytes()).ok();
    samples.iter().filter_map(|sample| sample.answer.ok()).map(|record| record.to_bytes()).collect()
}

fn shuffle(folder: &Folder, seed: &str, out: &str) -> Answer {
    tal_data(&["shuffle", "--in", &folder.arg("buckets"), "--seed", seed, "--out", &folder.arg(out)], b"")
}

fn records(bytes: &[u8]) -> Vec<[u8; 32]> {
    let (records, rest) = bytes.as_chunks::<32>();
    assert!(rest.is_empty(), "{} bytes are left over", rest.len());
    records.to_vec()
}

fn sorted(mut records: Vec<[u8; 32]>) -> Vec<[u8; 32]> {
    records.sort_unstable();
    records
}

#[test]
fn every_record_is_in_the_pool_exactly_once() {
    let folder = Folder::new("shuffle-once");
    let expected = fill_buckets(&folder, 20_000);
    assert!(expected.len() > 10_000);
    shuffle(&folder, "3", "pool.bin").ok();
    let pool = records(&folder.read("pool.bin"));
    assert!(sorted(pool) == sorted(expected));
    assert!(!folder.path("pool.bin.partial").exists());
}

#[test]
fn the_pool_is_really_in_random_order() {
    let folder = Folder::new("shuffle-order");
    let expected = fill_buckets(&folder, 20_000);
    shuffle(&folder, "3", "pool.bin").ok();

    // Where in the input was each record of the pool? A few records occur
    // more than once, and for those nobody can tell, so they are left out.
    let mut places: HashMap<[u8; 32], Vec<usize>> = HashMap::new();
    for (place, record) in expected.iter().enumerate() {
        places.entry(*record).or_default().push(place);
    }
    let order: Vec<usize> = records(&folder.read("pool.bin"))
        .iter()
        .filter_map(|record| match places[record].as_slice() {
            [place] => Some(*place),
            _ => None,
        })
        .collect();
    let count = order.len() as f64;
    assert!(count > 10_000.0);

    // In a random order a record comes later in the input than the one before
    // it about half of the time. The limits below are five times the usual
    // spread. In the order of the input, or if the buckets had only been put
    // one after the other, it would be nearly always.
    let rising = order.windows(2).filter(|pair| pair[0] < pair[1]).count() as f64;
    assert!((rising - count / 2.0).abs() < 5.0 * (count / 12.0).sqrt(), "{rising} of {count}");
    // And the first half of the pool has as much from the first half of the
    // input as from the second.
    let half = order.len() / 2;
    let early = order[..half].iter().filter(|place| **place < expected.len() / 2).count() as f64;
    assert!((early - count / 4.0).abs() < 5.0 * count.sqrt() / 4.0, "{early} of {half}");
}

/// Puts these records into the folder "buckets", as the filter would.
fn deal(folder: &Folder, seed: u64, records: impl Iterator<Item = Record>) {
    fs::create_dir_all(folder.path("buckets")).unwrap();
    let mut writer = BucketWriter::create(&folder.path("buckets"), seed).unwrap();
    records.for_each(|record| writer.add(&record).unwrap());
    let mut manifest = Manifest::new("filter-lichess", VALID, &Program::running().unwrap());
    writer.finish().unwrap().describe(&mut manifest);
    manifest.save(&folder.path("buckets/manifest.txt")).unwrap();
}

/// The two tests above cannot see small faults, such as one record in every
/// bucket that never moves, or the same order in all buckets. So here is a
/// whole pool whose right answer was worked out by another program. That one
/// is in Python, was written from the text of the design and the published
/// recipes named in `rng.rs`, and shares no code with this one.
///
/// If this test fails after a change that was meant, old pools can no longer
/// be made again from their seeds. That has to be said wherever they are used.
#[test]
fn a_small_pool_comes_out_as_worked_out_elsewhere() {
    let folder = Folder::new("shuffle-known");
    // The starting position 1,000 times, with the scores 0 to 999.
    let numbered = (0..1_000).map(|score| {
        let pos = Position::startpos();
        let record = Record::from_position(&pos, score, RESULT_UNKNOWN, 30, SOURCE_LICHESS_EVALS).unwrap();
        Record { fullmove: 0, ..record }
    });
    deal(&folder, 11, numbered);
    shuffle(&folder, "5", "pool.bin").ok();
    let pool = folder.read("pool.bin");
    let scores: Vec<i16> = pool.chunks(32).take(10).map(|r| i16::from_le_bytes([r[24], r[25]])).collect();
    assert_eq!(scores, [135, 336, 292, 176, 134, 849, 751, 267, 178, 177]);
    assert_eq!(sha256(&pool), "4b4a99c237ac4e86d43dbeac11a6371b12243a0cb53d92b150ecca2bfaad34db");
}

#[test]
fn the_same_seed_gives_the_same_pool() {
    let folder = Folder::new("shuffle-seed");
    let expected = fill_buckets(&folder, 5_000);
    for (seed, out) in [("3", "a.bin"), ("3", "b.bin"), ("4", "c.bin")] {
        shuffle(&folder, seed, out).ok();
    }
    assert!(folder.read("a.bin") == folder.read("b.bin"));
    // Another seed: the same records in another order.
    assert!(folder.read("a.bin") != folder.read("c.bin"));
    assert!(sorted(records(&folder.read("c.bin"))) == sorted(expected));
}

#[test]
fn the_pools_manifest_tells_the_whole_story() {
    let folder = Folder::new("shuffle-manifest");
    let expected = fill_buckets(&folder, 5_000);
    let report = shuffle(&folder, "3", "pool.bin").ok().out;
    // Far fewer records than the 1,000,000 that are set aside.
    assert!(report.contains("Validation set: TOO FEW RECORDS."), "{report}");
    let text = folder.read_text("pool.bin.manifest.txt");
    let (filtered, shuffled) = text.split_once("\n\n").unwrap();
    assert_eq!(format!("{filtered}\n"), folder.read_text("buckets/manifest.txt"));
    assert!(shuffled.starts_with("[shuffle]\nstatus: VALID\n"), "{shuffled}");
    let sha256 = sha256(&folder.read("pool.bin"));
    for line in [
        "seed: 3".to_string(),
        "pool file: pool.bin".to_string(),
        format!("records: {}", expected.len()),
        format!("bytes: {}", expected.len() * 32),
        format!("sha256: {sha256}"),
        "validation set, records at the end: 1000000".to_string(),
        "positions in it that also occur before it: not counted, there is nothing before it".to_string(),
    ] {
        assert!(shuffled.lines().any(|l| l == line), "no line '{line}' in:\n{shuffled}");
    }
}

/// A record of this position with this score.
fn scored(fen: &str, score: i32) -> Record {
    Record::from_position(&Position::from_fen(fen).unwrap(), score, RESULT_UNKNOWN, 30, SOURCE_LICHESS_EVALS).unwrap()
}

#[test]
fn positions_that_are_not_new_are_counted() {
    let folder = Folder::new("overlap");
    let castling = "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R w KQkq - 0 1";
    let no_castling = "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R w - - 0 1";
    let rook_ahead = "4k3/8/8/8/8/8/8/R3K3 w - - 0 1";
    let mirrored = "r3k3/8/8/8/8/8/8/4K3 b - - 0 1";
    let rook_behind = "4k3/8/8/8/8/8/8/R3K3 b - - 0 1";
    let knight_ahead = "4k3/8/8/8/8/8/8/N3K3 w - - 0 1";
    let bytes: Vec<u8> = [
        scored(castling, 40),
        scored(rook_ahead, 480),
        scored(rook_ahead, 500),
        // The last six. The network has seen this one before: castling rights
        // are not among its inputs.
        scored(no_castling, 5),
        // And these two, because a mirror image is the same to it.
        scored(mirrored, 470),
        scored(mirrored, 471),
        // It has never seen the other side to move here.
        scored(rook_behind, -480),
        // Twice, but only among the last ones. So it is new.
        scored(knight_ahead, 300),
        scored(knight_ahead, 310),
    ]
    .iter()
    .flat_map(|record| record.to_bytes())
    .collect();
    folder.write("nine.bin", bytes);
    let count = |last| seen_before(&folder.path("nine.bin"), last);
    assert_eq!(count(6), Ok(3));
    // One fewer: the board with castling is not among the last ones any more.
    assert_eq!(count(5), Ok(2));
    // One more: the second record of the rook joins them. The first one is
    // still before the border, so that position is not new either.
    assert_eq!(count(7), Ok(4));
    // The two knights: both among the last ones, or one on each side.
    assert_eq!((count(2), count(1)), (Ok(0), Ok(1)));
    // Nothing at the end, and nothing before it.
    assert_eq!((count(0), count(9)), (Ok(0), Ok(0)));
    assert!(count(10).unwrap_err().contains("holds only 9 records"));
}

/// A position as the player to move sees it, as text. If that is Black, it is
/// the mirror image, in which White is to move.
fn as_the_mover_sees_it(fen: &str) -> String {
    let position = if fen.contains(" b ") { mirrored(fen) } else { fen.to_string() };
    position.split(' ').next().unwrap().to_string()
}

#[test]
fn the_manifest_says_how_new_the_validation_set_is() {
    let folder = Folder::new("shuffle-validation");
    // Positions of random games. Every fifth one is in the pool a second time,
    // as its mirror image and with another score.
    let mut samples = Samples::new(78, ScoresFrom::White);
    let once: Vec<Record> = (0..8_000).filter_map(|_| samples.next_sample().answer.ok()).collect();
    let again = once.iter().step_by(5).map(|record| Record { score: record.score / 2, ..mirror(record) });
    deal(&folder, 11, once.iter().copied().chain(again));
    let pool = folder.path("pool.bin");
    let report = tal_data::shuffle::run(&folder.path("buckets"), 5, &pool, 1_000).unwrap();

    // The same question answered with text instead of keys.
    let seen: Vec<String> = records(&folder.read("pool.bin"))
        .iter()
        .map(|bytes| as_the_mover_sees_it(&Record::from_bytes(bytes).unwrap().to_fen()))
        .collect();
    let (training, validation) = seen.split_at(seen.len() - 1_000);
    let training: HashSet<&String> = training.iter().collect();
    let expected = validation.iter().filter(|position| training.contains(position)).count();
    assert!((200..800).contains(&expected), "{expected} of 1,000 is not much of a test");

    let manifest = folder.read_text("pool.bin.manifest.txt");
    assert!(manifest.contains("\nvalidation set, records at the end: 1000\n"), "{manifest}");
    let line = format!("\npositions in it that also occur before it: {expected}\n");
    assert!(manifest.contains(&line), "no {line} in:\n{manifest}");
    assert!(report.contains(&format!("the last 1,000 records. {expected} of them")), "{report}");
}

/// Fills the buckets, lets `spoil` do something to them, and checks that
/// `shuffle` refuses them and leaves nothing behind.
#[track_caller]
fn refused(name: &str, spoil: impl Fn(&Folder), clue: &str) {
    let folder = Folder::new(name);
    fill_buckets(&folder, 5_000);
    spoil(&folder);
    shuffle(&folder, "3", "pool.bin").failed(1, clue);
    for file in ["pool.bin", "pool.bin.partial", "pool.bin.manifest.txt"] {
        assert!(!folder.path(file).exists(), "{file} was left behind");
    }
}

#[test]
fn data_that_failed_a_check_is_refused() {
    let with_status = |status: &str| {
        let line = format!("status: {status}\n");
        move |folder: &Folder| {
            let text = folder.read_text("buckets/manifest.txt");
            folder.write("buckets/manifest.txt", text.replace("status: VALID\n", &line));
        }
    };
    refused("shuffle-invalid", with_status("INVALID"), "says INVALID, not VALID");
    refused("shuffle-incomplete", with_status("INCOMPLETE"), "says INCOMPLETE, not VALID");
    refused("shuffle-odd-status", with_status("valid"), "says valid, not VALID");
    let without = |folder: &Folder| fs::remove_file(folder.path("buckets/manifest.txt")).unwrap();
    refused("shuffle-no-manifest", without, "cannot read");
}

#[test]
fn damaged_buckets_are_refused() {
    let bucket = |folder: &Folder| bucket_path(&folder.path("buckets"), 40);
    let missing = |folder: &Folder| fs::remove_file(bucket(folder)).unwrap();
    refused("shuffle-missing", missing, "cannot look at");
    let shorter = |folder: &Folder| {
        let bytes = fs::read(bucket(folder)).unwrap();
        fs::write(bucket(folder), &bytes[..bytes.len() - 32]).unwrap();
    };
    refused("shuffle-shorter", shorter, "bytes long, but its");
    // Right length, wrong content: a changed bit, and one record twice in
    // the place of another.
    let changed = |folder: &Folder| {
        let mut bytes = fs::read(bucket(folder)).unwrap();
        bytes[100] ^= 4;
        fs::write(bucket(folder), bytes).unwrap();
    };
    refused("shuffle-changed", changed, "are not what filter-lichess wrote");
    let doubled = |folder: &Folder| {
        let mut bytes = fs::read(bucket(folder)).unwrap();
        bytes.copy_within(0..32, 32);
        fs::write(bucket(folder), bytes).unwrap();
    };
    refused("shuffle-doubled", doubled, "are not what filter-lichess wrote");
}

#[test]
fn a_finished_pool_is_never_overwritten() {
    let folder = Folder::new("shuffle-overwrite");
    fill_buckets(&folder, 5_000);
    shuffle(&folder, "3", "pool.bin").ok();
    let before = folder.read("pool.bin");
    shuffle(&folder, "4", "pool.bin").failed(1, "already exists");
    assert!(folder.read("pool.bin") == before);
    // What an interrupted run left behind is not touched either.
    folder.write("other.bin.partial", "half a pool");
    shuffle(&folder, "3", "other.bin").failed(1, "delete this file and start again");
    assert_eq!(folder.read_text("other.bin.partial"), "half a pool");

    let buckets = folder.arg("buckets");
    tal_data(&["shuffle", "--in", &buckets, "--seed", "3"], b"").failed(2, "--out is required");
    tal_data(&["shuffle", "--in", &buckets, "--out", "x.bin"], b"").failed(2, "--seed is required");
    tal_data(&["shuffle", "--out", "x.bin", "--seed", "3"], b"").failed(2, "--in is required");
}

/// Four records whose every number is known.
fn four_records() -> Vec<u8> {
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1";
    let few = "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 b - - 0 60";
    [
        (start, 35, RESULT_UNKNOWN, 36, 1),
        (few, -2_000, RESULT_LOSS, 255, 2),
        (few, 0, RESULT_DRAW, 0, 2),
        (few, 1_500, RESULT_WIN, 36, 3),
    ]
    .iter()
    .flat_map(|&(fen, score, result, depth, source)| {
        Record::from_position(&Position::from_fen(fen).unwrap(), score, result, depth, source).unwrap().to_bytes()
    })
    .collect()
}

#[test]
fn stats_counts_everything() {
    let folder = Folder::new("stats");
    folder.write("four.bin", four_records());
    let out = tal_data(&["stats", &folder.arg("four.bin")], b"").ok().out;
    // The tables, without their bars and with single blanks.
    let rows: Vec<String> = out
        .lines()
        .map(|line| line.split_whitespace().filter(|word| !word.starts_with('#')).collect::<Vec<_>>().join(" "))
        .collect();
    for row in [
        "Records: 4",
        "-2000 to -1801 1 25.00%",
        "exactly 0 1 25.00%",
        "1 to 200 1 25.00%",
        "1401 to 1600 1 25.00%",
        // (35 - 2000 + 0 + 1500) / 4 and (35 + 2000 + 0 + 1500) / 4
        "Average -116.2. Average distance from 0: 883.8.",
        "10 3 75.00%",
        "32 1 25.00%",
        "unknown 1 25.00%",
        "36 2 50.00%",
        "255 or more 1 25.00%",
        "White 1 25.00%",
        "Black 3 75.00%",
        "Lichess file 1 25.00%",
        "Tal self-play 2 50.00%",
        "Stockfish labels 1 25.00%",
        "loss 1 25.00%",
        "draw 1 25.00%",
        "win 1 25.00%",
    ] {
        assert!(rows.iter().any(|r| r == row), "no row '{row}' in:\n{out}");
    }
    // 4 rows of scores, 2 of pieces, 3 of depths, 2 sides, 3 sources and 4
    // results. Nothing else has a bar.
    assert_eq!(out.lines().filter(|line| line.ends_with('#')).count(), 18, "{out}");

    folder.write("none.bin", "");
    assert_eq!(tal_data(&["stats", &folder.arg("none.bin")], b"").ok().out, "Records: 0\n");
}

#[test]
fn stats_names_every_source() {
    let folder = Folder::new("stats-sources");
    let from = |source| Record::from_position(&Position::startpos(), 35, RESULT_UNKNOWN, 36, source).unwrap();
    folder.write("five.bin", [0, 1, 2, 3, 4].map(|source| from(source).to_bytes()).as_flattened());
    let out = tal_data(&["stats", &folder.arg("five.bin")], b"").ok().out;
    let table = out.lines().skip_while(|line| *line != "Source").skip(1).take_while(|line| !line.is_empty());
    let names: Vec<&str> = table.map(|line| line.split("  ").find(|part| !part.is_empty()).unwrap().trim()).collect();
    assert_eq!(names, ["artificial data", "Lichess file", "Tal self-play", "Stockfish labels", "not defined: 4"]);
}

#[test]
fn a_failure_is_a_failure_even_if_nobody_reads_why() {
    // Standard error goes nowhere: it is a pipe (a connection between two
    // programs), and the reader at its other end has gone.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    for (words, code) in [(["stats", "no-such-file.bin"], 1), (["stats", "--bogus"], 2)] {
        let mut program = Command::new(env!("CARGO_BIN_EXE_tal-data"));
        let status = program.args(words).stderr(writer.try_clone().unwrap()).status().unwrap();
        assert_eq!(status.code(), Some(code), "{words:?}: {status}");
    }
}

#[test]
fn stats_finds_positions_that_are_on_the_block_list() {
    let folder = Folder::new("stats-blocked");
    folder.write("four.bin", four_records());
    let run = |list: &str| tal_data(&["stats", &folder.arg("four.bin"), "--blocklist", &folder.arg(list)], b"");
    // The samples' list holds the starting position, which is one of the four.
    blocklist().save(&folder.path("list.bin")).unwrap();
    let answer = run("list.bin").failed(1, "1 of 4 records (25.00%) hold a position that is on the block-list");
    assert!(answer.out.starts_with("Records: 4\nOn the block-list: 1\n"), "{}", answer.out);
    // Without that position on the list there is nothing wrong with the file.
    let start = position_key(&Position::startpos()).unwrap();
    let others = blocklist().keys().iter().copied().filter(|key| *key != start).collect();
    BlockList::from_keys(others).save(&folder.path("others.bin")).unwrap();
    let answer = run("others.bin").ok();
    assert!(answer.out.starts_with("Records: 4\nOn the block-list: 0\n"), "{}", answer.out);
    // The filter's own work passes this check.
    fill_buckets(&folder, 5_000);
    shuffle(&folder, "3", "pool.bin").ok();
    tal_data(&["stats", &folder.arg("pool.bin"), "--blocklist", &folder.arg("list.bin")], b"").ok();
    run("missing.bin").failed(1, "cannot read");
}

#[test]
fn dump_prints_the_first_records() {
    let folder = Folder::new("dump");
    folder.write("four.bin", four_records());
    let file = folder.arg("four.bin");
    let out = tal_data(&["dump", &file], b"").ok().out;
    let rows: Vec<&str> = out.lines().skip_while(|line| !line.contains("position")).skip(1).collect();
    assert_eq!(
        rows,
        [
            "    +35     36  rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1",
            "  -2000    255  8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 b - - 0 60",
            "     +0      0  8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 b - - 0 60",
            "  +1500     36  8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 b - - 0 60",
        ],
        "{out}"
    );
    let two = tal_data(&["dump", &file, "--count", "2"], b"").ok().out;
    assert!(two.starts_with("The first 2 of 4 records.") && two.ends_with("8/4P1P1/8 b - - 0 60\n"), "{two}");
    assert_eq!(two.lines().count(), out.lines().count() - 2);
    tal_data(&["dump", &file, "--count", "x"], b"").failed(2, "--count needs a whole number");
}

#[test]
fn files_that_are_not_records_are_refused() {
    let folder = Folder::new("stats-refused");
    folder.write("cut.bin", &four_records()[..100]);
    // A piece kind that does not exist, in the third record.
    let mut damaged = four_records();
    damaged[64 + 8] |= 0x07;
    folder.write("damaged.bin", damaged);
    for command in ["stats", "dump"] {
        tal_data(&[command, &folder.arg("cut.bin")], b"").failed(1, "not a whole number of 32-byte records");
        tal_data(&[command, &folder.arg("damaged.bin")], b"").failed(1, "record 3: record has an unknown piece kind");
        tal_data(&[command, &folder.arg("missing.bin")], b"").failed(1, "cannot read");
        tal_data(&[command], b"").failed(2, "missing: a file of training examples");
        tal_data(&[command, "a.bin", "--seed", "1"], b"").failed(2, "unknown option --seed");
    }
}
