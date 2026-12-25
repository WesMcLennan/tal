//! Tests for `scripts/train-round2.sh`, which makes one pool of all batches, trains
//! three networks on it and says which one plays.
//!
//! What these tests guard: from attempt 3 on, positions close to the 50-move rule
//! stay out of the pool if their scores were lowered because of it. That is a rule
//! of `tal-data pool`, and older builds of `tal-data` do not know it. They would
//! make a pool without a word of warning.
//!
//! The script, `tal-data` and the pools are the real ones. Nothing is trained: a
//! small script stands in for `tal-train`.

// The script asks for the size of a file in the way of the Mac.
#![cfg(target_os = "macos")]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use common::batches::{long_games, told_0, write_batch};
use common::samples::blocklist;
use common::{Answer, Folder};
use tal_data::manifest::Manifest;
use tal_data::record::Record;

/// Where the script looks for `tal-data` if it is not told otherwise. That build
/// is older than the rule. This one lets today's `tal-data` do the work without
/// the rule, and then leaves out every word about it.
const OLDER: &str = "data/bin/tal-data-0fd8a81";
const STAND_IN_FOR_OLDER: &str = r#"#!/bin/bash
if [ "$*" = "pool --help" ]; then data/bin/tal-data-new pool --help | grep -v -e --counter-limit; exit 0; fi
data/bin/tal-data-new "$@" --counter-limit none || exit 1
grep -v '50-move' "$3.manifest.txt" >"$3.old" && mv "$3.old" "$3.manifest.txt"
"#;
const NEWER: &str = "data/bin/tal-data-new";

/// Writes down how it was called, and leaves behind what the script looks for.
const STAND_IN_TRAINER: &str = r#"#!/bin/bash
echo "$*" >>trainer-calls.txt
case "$1" in
    train) mkdir "$5" && printf '1 0.0200 0.0060\n# Finished after 1 pass\n' >"$5/log.txt" ;;
    export) echo "a network" >"$5" ;;
    check-net) echo "the engine gives the same scores" ;;
esac
"#;

/// A tiny copy of the project with five batches: two old ones and a new one to
/// train on, and the two that are always kept apart.
struct Project(Folder);

impl Project {
    fn new(name: &str) -> Project {
        let project = Project(Folder::new(name));
        let folder = &project.0;
        for script in ["train-round2.sh", "env.sh"] {
            let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts").join(script);
            folder.write(&format!("scripts/{script}"), fs::read(real).unwrap());
        }
        for made_by_the_script in ["nets", "training"] {
            fs::create_dir(folder.path(made_by_the_script)).unwrap();
        }
        project.write_program(NEWER, &fs::read(env!("CARGO_BIN_EXE_tal-data")).unwrap());
        project.write_program(OLDER, STAND_IN_FOR_OLDER.as_bytes());
        project.write_program("data/bin/tal-train-0fd8a81", STAND_IN_TRAINER.as_bytes());
        // The script does not start while a match is played on this computer.
        project.write_program("tools/bin/pgrep", b"#!/bin/bash\nexit 1\n");

        blocklist().save(&folder.path("data/blocklist.bin")).unwrap();
        for (name, seed) in [("sf6-net-seed3001", 1), ("sf6-seed2001", 2), ("sf6-seed2031", 3), ("sf8-seed1014", 4), ("sf8-seed1015", 5)] {
            write_batch(&folder.path(&format!("data/selfplay/{name}.bin")), seed, &long_games(seed).0);
        }
        let new = "data/selfplay/sf6-seed2031.bin.manifest.txt";
        folder.write(new, told_0(&folder.read_text(new)));
        project
    }

    fn write_program(&self, name: &str, bytes: &[u8]) {
        self.0.write(name, bytes);
        fs::set_permissions(self.0.path(name), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Runs the script for this attempt. `data_tool` is what somebody writes in
    /// front of the command.
    fn train(&self, attempt: &str, data_tool: Option<&str>) -> Answer {
        let path = format!("{}:{}", self.0.arg("tools/bin"), std::env::var("PATH").unwrap());
        let mut command = Command::new("/bin/bash");
        command.arg(self.0.path("scripts/train-round2.sh")).arg(attempt).env("PATH", path);
        // Whoever runs the tests may have set these, and they lead out of this folder.
        for name in ["DATA_TOOL", "TRAIN_TOOL", "BATCHES", "BLOCKLIST", "POOL", "RUNS", "NET"] {
            command.env_remove(format!("TAL_R2_{name}"));
        }
        command.envs(data_tool.map(|tool| ("TAL_R2_DATA_TOOL", tool)));
        let run = command.output().unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        Answer { code: run.status.code(), out: text(run.stdout), err: text(run.stderr) }
    }

    /// How often the trainer was called.
    fn trainer_calls(&self) -> usize {
        fs::read_to_string(self.0.path("trainer-calls.txt")).unwrap_or_default().lines().count()
    }
}

/// Three trainings, the file of the network, and the check of this file.
const WHOLE_ATTEMPT: usize = 5;

#[test]
fn from_attempt_3_on_a_data_tool_without_the_50_move_rule_is_refused() {
    let project = Project::new("training-older-tool");
    // The trap: nobody remembers that another data tool has to be named.
    let run = project.train("3", None);
    assert_eq!(run.code, Some(1), "{}{}", run.out, run.err);
    assert!(run.out.contains(&format!("{OLDER} is too old for attempt 3")), "{}", run.out);
    assert!(run.out.contains("TAL_R2_DATA_TOOL="), "it should say what to do: {}", run.out);
    assert!(!project.0.path("data/pool-r2-a3.bin").exists() && project.trainer_calls() == 0);

    // Attempt 2 is older than the rule. It can still be made as it was.
    let run = project.train("2", None).ok();
    assert!(run.out.contains("network written and checked: nets/tal-r2-a2.talnet"), "{}", run.out);
    assert_eq!(project.trainer_calls(), WHOLE_ATTEMPT);

    // Its pool is no good for attempt 3, even if it is there already.
    let pool = project.0.read("data/pool-r2-a2.bin");
    project.0.write("data/pool-r2-a3.bin", &pool);
    project.0.write("data/pool-r2-a3.bin.manifest.txt", project.0.read("data/pool-r2-a2.bin.manifest.txt"));
    let run = project.train("3", Some(NEWER));
    assert_eq!(run.code, Some(1), "{}{}", run.out, run.err);
    assert!(run.out.contains("data/pool-r2-a3.bin was made without a limit for the 50-move counter"), "{}", run.out);
    // Networks that were trained on it must not be taken for those of the new pool.
    assert!(run.out.contains("Move this file, its manifest and all of training/r2-a3-* away"), "{}", run.out);
    assert_eq!(project.trainer_calls(), WHOLE_ATTEMPT);
    assert!(project.0.read("data/pool-r2-a3.bin") == pool, "the pool should be left to the person at the keyboard");
}

#[test]
fn the_last_lines_say_how_many_positions_were_too_close_to_the_50_move_rule() {
    let project = Project::new("training-last-lines");
    let run = project.train("3", Some(NEWER)).ok();
    assert_eq!(project.trainer_calls(), WHOLE_ATTEMPT);
    let (_, last_lines) = run.out.split_once("For nets/README.md, before any game:").unwrap();
    // What the script copies there from the pool's manifest.
    let lines: Vec<&str> = last_lines.lines().filter_map(|line| line.strip_prefix("  pool manifest: ")).collect();
    let copied = Manifest::from_text(&format!("[pool]\n{}\n", lines.join("\n"))).unwrap();
    let limit = "40 half-moves, where the teacher was told the real counter";
    assert_eq!(copied.get("limit for the 50-move counter"), Ok(limit), "{last_lines}");

    // Only the two old batches lose anything: they are the first and the second.
    let number = |name: &str| copied.number(name).unwrap_or_else(|problem| panic!("{problem}\n{last_lines}"));
    let late = [1, 2].map(|seed| long_games(seed).1.iter().filter(|count| **count >= 40).count()).iter().sum::<usize>();
    assert!(late > 100, "choose other seeds: {late}");
    assert_eq!(number("dropped in all, too close to the 50-move rule"), late as u64);
    // The numbers add up, so that a reader can see where every position went.
    let left = number("dropped in all, on the block-list") + number("dropped in all, repeats") + number("records");
    assert_eq!(number("records in all inputs"), left + late as u64);
    let all: Vec<Record> = (1..=5).flat_map(|seed| long_games(seed).0).collect();
    assert_eq!(number("records in all inputs"), all.len() as u64);
    assert_eq!(number("input files"), 5);
    assert_eq!(copied.get("validation set, inputs kept apart for it"), Ok("sf8-seed1014.bin, sf8-seed1015.bin"));
    assert!(number("validation set, records at the end") > 0);
}
