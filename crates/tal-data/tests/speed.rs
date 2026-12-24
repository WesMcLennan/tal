//! How fast is the Lichess file read? And ways to get sample files for trying
//! out the commands by hand: a Lichess file, or batches of self-play positions
//! for `pool`.
//!
//! None of this runs with the normal tests. A measurement means nothing unless
//! the program was built with all optimisations and the computer is quiet:
//!
//! ```text
//! cargo test --release -p tal-data --test speed measure -- --ignored --nocapture
//! SAMPLE_FILE=/tmp/samples.jsonl SAMPLE_LINES=100000 \
//!     cargo test --release -p tal-data --test speed write_a_sample_file -- --ignored
//! SAMPLE_FOLDER=/tmp/batches SAMPLE_RECORDS=30000000 \
//!     cargo test --release -p tal-data --test speed write_sample_batches -- --ignored
//! ```

mod common;
use common::batches::write_batch;
use common::samples::{blocklist, Samples};
use common::{filter_args, Folder};

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use tal_core::movegen::legal_moves;
use tal_core::position::Position;
use tal_data::manifest::Manifest;
use tal_data::point_of_view::ScoresFrom;
use tal_data::pretty::with_commas;
use tal_data::record::{Record, SOURCE_STOCKFISH_LABELLED};
use tal_data::rng::Rng;

/// Writes sample lines and answers how many must be kept.
fn write_samples(path: &Path, lines: usize, long: bool) -> u64 {
    let mut samples = Samples::new(1, ScoresFrom::White);
    samples.long = long;
    let mut file = BufWriter::new(File::create(path).unwrap());
    let mut kept = 0;
    for _ in 0..lines {
        let sample = samples.next_sample();
        kept += u64::from(sample.answer.is_ok());
        writeln!(file, "{}", sample.line).unwrap();
    }
    file.flush().unwrap();
    kept
}

#[test]
#[ignore = "a measurement, see the top of this file"]
fn measure() {
    let folder = Folder::new("speed");
    blocklist().save(&folder.path("list.bin")).unwrap();
    for (kind, lines, long) in [("short", 1_000_000, false), ("long", 200_000, true)] {
        let kept = write_samples(&folder.path("samples.jsonl"), lines, long);
        let bytes = std::fs::metadata(folder.path("samples.jsonl")).unwrap().len();
        println!("{} {kind} lines, {} bytes each on average", with_commas(lines as u64), bytes / lines as u64);
        for round in 1..=3 {
            let out = folder.arg(&format!("{kind}-{round}"));
            let list = folder.arg("list.bin");
            let survey = ["survey-lichess", "--blocklist", &list].map(String::from).to_vec();
            for args in [survey, filter_args(&list, &out, "white", "1", lines)] {
                let started = Instant::now();
                let status = Command::new(env!("CARGO_BIN_EXE_tal-data"))
                    .args(&args)
                    .stdin(File::open(folder.path("samples.jsonl")).unwrap())
                    .stdout(Stdio::null())
                    .status()
                    .unwrap();
                let seconds = started.elapsed().as_secs_f64();
                assert!(status.success());
                println!(
                    "  {}: {} lines a second, {} MB a second",
                    args[0],
                    with_commas((lines as f64 / seconds) as u64),
                    (bytes as f64 / seconds / 1e6) as u64
                );
            }
            // Fast but wrong would be worth nothing.
            let manifest = Manifest::load(&folder.path(&format!("{kind}-{round}/manifest.txt"))).unwrap();
            assert_eq!(manifest.number("kept"), Ok(kept));
        }
    }
}

#[test]
#[ignore = "writes a file for trying things out, see the top of this file"]
fn write_a_sample_file() {
    let path = std::env::var("SAMPLE_FILE").expect("say where in SAMPLE_FILE");
    let lines = std::env::var("SAMPLE_LINES").expect("say how many in SAMPLE_LINES").parse().unwrap();
    let kept = write_samples(Path::new(&path), lines, false);
    blocklist().save(Path::new(&format!("{path}.blocklist.bin"))).unwrap();
    println!("With the depth cut-off 24, {} of them must be kept", with_commas(kept));
}

#[test]
#[ignore = "writes files for trying things out, see the top of this file"]
fn write_sample_batches() {
    let folder = std::env::var("SAMPLE_FOLDER").expect("say where in SAMPLE_FOLDER");
    let folder = Path::new(&folder);
    let records: usize = std::env::var("SAMPLE_RECORDS").expect("say how many in SAMPLE_RECORDS").parse().unwrap();
    // Positions of random games. The first ten half-moves are left out,
    // because there the same positions would come up again and again.
    let mut rng = Rng::new(1);
    let (mut game, mut half_moves) = (Position::startpos(), 0);
    let mut next_record = || loop {
        let moves = legal_moves(&game);
        if moves.is_empty() || half_moves == 150 {
            (game, half_moves) = (Position::startpos(), 0);
            continue;
        }
        game = game.play(moves.as_slice()[rng.below(moves.len() as u64) as usize]).unwrap();
        half_moves += 1;
        if half_moves > 10 {
            let (score, result) = (rng.below(1_001) as i32 - 500, rng.below(3) as u8);
            return Record::from_position(&game, score, result, 8, SOURCE_STOCKFISH_LABELLED).unwrap();
        }
    };
    for (number, first) in (1..).zip((0..records).step_by(1_000_000)) {
        let batch: Vec<Record> = (first..records.min(first + 1_000_000)).map(|_| next_record()).collect();
        write_batch(&folder.join(format!("batch-{number:03}.bin")), number, &batch);
    }
    blocklist().save(&folder.join("list.bin")).unwrap();
}
