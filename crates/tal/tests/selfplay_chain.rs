//! Tests for `scripts/gen-selfplay-chain.sh`, which makes training positions in
//! batches with nobody watching.
//!
//! What these tests guard: every batch is played by those who its name says, no
//! seed is used twice, and a chain that is started again carries on as if it had
//! never stopped.
//!
//! No games are played here. Each test has a tiny copy of the project of its own
//! (see `common/project.rs`), with a stand-in for `tal-gen`.

// The script asks for the size of a file in the way of the Mac.
#![cfg(target_os = "macos")]

mod common;

use std::fs;

use common::project::Project;
use common::Finished;

/// Writes down how it was called and makes a file of two records. After as many
/// batches as the file `tools/stop-after` says, it asks the chain to stop.
const STAND_IN_GENERATOR: &str = r#"#!/bin/bash
if [ "$1" = --help ]; then echo "  --opponent hand-typed   the network plays one side only"; exit 0; fi
echo "$*" >>tools/generator-calls.txt
[ "$1 $2" = "selfplay --out" ] || exit 1
head -c 64 /dev/zero >"$3"
left=$(( $(cat tools/stop-after) - 1 ))
echo "$left" >tools/stop-after
if [ "$left" = 0 ]; then touch data/selfplay/STOP; fi
"#;

/// A tal-gen from before the setting `--opponent` existed.
fn older_generator() -> String {
    STAND_IN_GENERATOR.replace("--opponent hand-typed   the network plays one side only", "--net FILE")
}

const NET: &str = "nets/material.talnet";

struct Chain(Project);

impl Chain {
    fn new() -> Chain {
        let project = Project::new();
        project.copy_real("scripts/gen-selfplay-chain.sh");
        project.write_program("tools/tal-gen", STAND_IN_GENERATOR.as_bytes());
        project.write_program("tools/bin/stockfish", b"#!/bin/bash\n");
        project.write("data/blocklist.bin", b"a list");
        Chain(project)
    }

    /// Lets it make this many batches.
    fn run(&self, batches: u32, args: &[&str]) -> Finished {
        let _ = fs::remove_file(self.0.root.join("data/selfplay/STOP"));
        self.0.write("tools/stop-after", batches.to_string().as_bytes());
        self.0.run("gen-selfplay-chain.sh", &[&["tools/tal-gen"], args].concat(), "")
    }

    /// The same, and it must end well. Answers with how tal-gen was called.
    fn calls(&self, batches: u32, args: &[&str]) -> Vec<String> {
        let _ = fs::remove_file(self.0.root.join("tools/generator-calls.txt"));
        let run = self.run(batches, args);
        assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
        assert!(run.out.contains("STOP file found. Chain stopped cleanly."), "{}", run.out);
        self.0.read("tools/generator-calls.txt").lines().map(String::from).collect()
    }
}

/// How tal-gen has to be called for one batch.
fn call(name: &str, seed: u32, depth: u32, players: &str) -> String {
    format!(
        "selfplay --out data/selfplay/{name}.bin --games 3000 --seed {seed} --blocklist data/blocklist.bin \
         --label-engine stockfish --label-depth {depth} --threads 3{players}"
    )
}

#[test]
fn three_sorts_of_batches_are_made_in_turn() {
    let chain = Chain::new();
    let alone = format!(" --net {NET}");
    let mixed = format!(" --net {NET} --opponent hand-typed");
    let arguments = ["39", "6", NET, "in-turn"];
    let expected = [
        call("sf6-seed39", 39, 6, ""),
        call("sf6-mix-seed40", 40, 6, &mixed),
        call("sf6-net-seed41", 41, 6, &alone),
        call("sf6-seed42", 42, 6, ""),
        call("sf6-mix-seed43", 43, 6, &mixed),
    ];
    assert_eq!(chain.calls(5, &arguments), expected);

    // It can be started again in the same way at any time. 44 belongs to the
    // sort whose turn it is.
    assert_eq!(chain.calls(1, &arguments), [call("sf6-net-seed44", 44, 6, &alone)]);

    // A seed is used if any sort has it, also if the batch is not finished. A
    // seed that merely looks similar is not.
    for name in ["sf6-net-seed45.bin", "sf6-seed46.bin.part", "sf6-mix-seed47.bin", "sf6-seed480.bin"] {
        chain.0.write(&format!("data/selfplay/{name}"), b"");
    }
    let expected = [call("sf6-seed48", 48, 6, ""), call("sf6-mix-seed49", 49, 6, &mixed)];
    assert_eq!(chain.calls(2, &arguments), expected);
}

#[test]
fn the_log_says_who_played_every_batch() {
    let chain = Chain::new();
    let run = chain.run(3, &["39", "6", NET, "in-turn"]);
    let who = "three pairings in turn: hand-typed against itself, the network nets/material.talnet (sha256 ";
    assert!(run.out.contains(who), "{}", run.out);
    for line in [
        "seed 39 done (hand-typed against itself): 2 positions in ",
        "seed 40 done (network against hand-typed): 2 positions in ",
        "seed 41 done (network against itself): 2 positions in ",
        "Next unused seed: 42",
    ] {
        assert!(run.out.contains(line), "'{line}' is not in\n{}", run.out);
    }
}

#[test]
fn without_the_word_in_turn_all_batches_are_of_one_sort() {
    let chain = Chain::new();
    // They work with older versions of tal-gen, too.
    chain.0.write_program("tools/tal-gen", older_generator().as_bytes());
    let hand_typed = [call("sf6-seed7", 7, 6, ""), call("sf6-seed8", 8, 6, "")];
    assert_eq!(chain.calls(2, &["7", "6"]), hand_typed);
    assert_eq!(chain.calls(1, &["9"]), [call("sf8-seed9", 9, 8, "")]);
    let network = [20, 21, 22].map(|seed| call(&format!("sf6-net-seed{seed}"), seed, 6, &format!(" --net {NET}")));
    assert_eq!(chain.calls(3, &["20", "6", NET]), network);

    // No sort takes a seed that another one has.
    let expected = [call("sf6-seed19", 19, 6, ""), call("sf6-seed23", 23, 6, "")];
    assert_eq!(chain.calls(2, &["19", "6"]), expected);
}

/// The same seed makes the same games. Tried out with seed 1014 at depth 6: 98% of
/// the positions are in the batch with the same seed at depth 8, and the pool would
/// drop them as repeats. The other 2% are from the same games. But that batch is
/// one of the two by which networks are judged, so nobody may train on its games.
#[test]
fn a_seed_is_used_whatever_the_depth_of_the_scores() {
    let chain = Chain::new();
    // Also if somebody has moved the data away and only the manifest is left.
    for name in ["sf8-seed7.bin", "sf10-mix-seed8.bin.part", "sf8-net-seed9.bin.manifest.txt"] {
        chain.0.write(&format!("data/selfplay/{name}"), b"");
    }
    assert_eq!(chain.calls(1, &["7", "6"]), [call("sf6-seed10", 10, 6, "")]);
    assert_eq!(chain.calls(1, &["7"]), [call("sf8-seed11", 11, 8, "")]);
}

#[test]
fn it_waits_while_a_match_is_being_played() {
    let chain = Chain::new();
    // A match begins after the first batch. It is there when the chain looks for
    // the second and the third time.
    let is_there = "#!/bin/bash\n[ \"$*\" = \"-x fastchess\" ] || exit 2\necho >>tools/looks.txt\n\
                    case $(grep -c '' tools/looks.txt) in 2 | 3) exit 0 ;; *) exit 1 ;; esac\n";
    chain.0.write_program("tools/bin/pgrep", is_there.as_bytes());
    chain.0.write_program("tools/bin/sleep", b"#!/bin/bash\necho \"sleep $*\" >>tools/generator-calls.txt\n");
    let expected = [call("sf6-seed39", 39, 6, ""), "sleep 60".into(), "sleep 60".into(), call("sf6-seed40", 40, 6, "")];
    assert_eq!(chain.calls(2, &["39", "6"]), expected);
}

#[test]
fn the_number_of_games_at_once_is_read_before_every_batch() {
    let chain = Chain::new();
    // The generator leaves another number behind each time. The last two are none.
    let numbers = "case \"$left\" in 3) echo 12 ;; 2) echo 0 ;; 1) echo many ;; esac >data/selfplay/THREADS\n";
    chain.0.write_program("tools/tal-gen", format!("{STAND_IN_GENERATOR}{numbers}").as_bytes());
    chain.0.write("data/selfplay/THREADS", b"5\n");
    let calls = chain.calls(4, &["39", "6"]);
    let threads: Vec<&str> = calls.iter().map(|call| call.rsplit_once(" --threads ").unwrap().1).collect();
    assert_eq!(threads, ["5", "12", "3", "3"]);
}

#[test]
fn nothing_is_made_if_the_order_makes_no_sense() {
    let chain = Chain::new();
    let refuses = |args: &[&str], complaint: &str| {
        let run = chain.run(1, args);
        assert_eq!(run.code, Some(1), "{args:?}: {}{}", run.out, run.err);
        assert!(run.out.contains(complaint), "{args:?}: {}{}", run.out, run.err);
        assert!(!chain.0.exists("tools/generator-calls.txt"), "{args:?}: tal-gen was started");
    };
    refuses(&["7", "6", NET, "mixed"], "the fifth argument can only be the word in-turn, not 'mixed'");
    refuses(&["7", "6", "", "in-turn"], "in-turn needs a network");
    refuses(&["7", "6", "in-turn"], "the network must be given as nets/<name>.talnet, not as 'in-turn'");
    chain.0.write("nets/new.talnet", b"not in git yet");
    refuses(&["7", "6", "nets/new.talnet", "in-turn"], "must be in git first, unchanged");
    chain.0.write("nets/constant.talnet", b"changed since its commit");
    refuses(&["7", "6", "nets/constant.talnet"], "must be in git first, unchanged");
    // Bash would take 0040 for 32, and 008 for a mistake.
    for seed in ["008", "0040", "00", "x", "-1"] {
        refuses(&[seed, "6", NET, "in-turn"], &format!("the first seed must be a whole number, without a zero in front, not '{seed}'"));
    }
    for depth in ["06", "0", "six"] {
        refuses(&["7", depth], &format!("the label depth must be a whole number from 1 up, without a zero in front, not '{depth}'"));
    }
    chain.0.write_program("tools/tal-gen", older_generator().as_bytes());
    refuses(&["7", "6", NET, "in-turn"], "tools/tal-gen is too old for in-turn");
}

#[test]
fn a_batch_that_fails_stops_the_chain() {
    let chain = Chain::new();
    let broken = STAND_IN_GENERATOR.replace("head -c 64", "echo 'Stockfish gave up' >&2; exit 1; head -c 64");
    chain.0.write_program("tools/tal-gen", broken.as_bytes());
    let run = chain.run(1, &["40", "6", NET, "in-turn"]);
    assert_eq!(run.code, Some(1), "{}{}", run.out, run.err);
    assert!(run.out.contains("batch with seed 40 FAILED") && run.out.contains("Stockfish gave up"), "{}", run.out);
}

/// Some mistakes make bash leave the loop in the middle and go on after it. Here
/// tal-gen says that all went well, but there is no file whose size could be
/// looked up. Nobody asked the chain to stop, so it must not say so.
#[test]
fn a_chain_that_breaks_off_does_not_say_that_it_was_stopped() {
    let chain = Chain::new();
    let forgetful = STAND_IN_GENERATOR.replace("head -c 64 /dev/zero >\"$3\"", ":");
    chain.0.write_program("tools/tal-gen", forgetful.as_bytes());
    let run = chain.run(2, &["40", "6"]);
    assert_eq!(run.code, Some(1), "{}{}", run.out, run.err);
    assert!(run.out.contains("THE CHAIN BROKE OFF at seed 40") && !run.out.contains("STOP file found"), "{}", run.out);
}
