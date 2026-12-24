//! How fast is the Lichess file read? And a way to get a sample file for
//! trying out the commands by hand.
//!
//! Neither runs with the normal tests. A measurement means nothing unless
//! the program was built with all optimisations and the computer is quiet:
//!
//! ```text
//! cargo test --release -p tal-data --test speed measure -- --ignored --nocapture
//! SAMPLE_FILE=/tmp/samples.jsonl SAMPLE_LINES=100000 \
//!     cargo test --release -p tal-data --test speed write_a_sample_file -- --ignored
//! ```

mod common;
use common::samples::{blocklist, Samples};
use common::Folder;

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use tal_data::manifest::Manifest;
use tal_data::point_of_view::ScoresFrom;
use tal_data::pretty::with_commas;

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
            let filter = [
                "filter-lichess",
                "--blocklist",
                &list,
                "--min-depth",
                "24",
                "--point-of-view",
                "white",
                "--seed",
                "1",
                "--out",
                &out,
            ]
            .map(String::from)
            .to_vec();
            for args in [survey, filter] {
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
