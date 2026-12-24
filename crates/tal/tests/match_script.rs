//! Tests for how `scripts/run-match.sh` treats neural networks and the other
//! engine options.
//!
//! The rule it has to enforce: a match never runs with the wrong evaluation or
//! with other settings than the ones on record, and the record says exactly
//! which network played.
//!
//! No games are played here. Each test has a tiny copy of the project of its
//! own, with a stand-in for fastchess, the referee (see `common/project.rs`).

#![cfg(unix)]

mod common;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use common::project::*;
use common::*;
use tal_core::nnue::Network;

/// Stands in for an engine with a mistake in it: it loads a network and says so,
/// but goes back to its old evaluation when it gets the command FORGETS_ON.
const FORGETFUL_ENGINE: &str = r#"#!/bin/bash
evaluation="hand-typed"
while read -r line; do
    case "$line" in
        uci) printf 'id name Forgetful\noption name EvalFile type string default <empty>\nuciok\n' ;;
        "setoption name EvalFile value "*)
            evaluation="network ${line#*value }, checksum 0000000000000000"
            echo "info string evaluation: $evaluation" ;;
        eval) echo "static evaluation ($evaluation): 0 centipawns for the side to move" ;;
        quit) exit 0 ;;
    esac
    case "$line" in FORGETS_ON*) evaluation="hand-typed" ;; esac
done
"#;

/// A command for bash.
fn shell(commands: &str) -> Command {
    let mut command = Command::new("bash");
    command.args(["-c", commands]);
    command
}

/// Runs a command that has to work. Returns what it printed.
fn output(command: Command) -> String {
    let run = finish(command, "");
    assert_eq!(run.code, Some(0), "{}", run.err);
    run.out
}

/// True if this is what Tal says while it uses exactly this network, whatever
/// the name of the file.
fn says_it_uses(line: &str, net: &Network) -> bool {
    line.starts_with("static evaluation (network ")
        && line.contains(&format!(", checksum {})", checksum_in(&net.to_bytes())))
}

#[test]
fn the_networks_are_recorded_copied_and_handed_to_the_referee() {
    let project = Project::new();
    project.settle(
        "nets",
        "builds/tal",
        "option.Hash=8 option.EvalFile=nets/constant.talnet",
        "option.EvalFile=nets/material.talnet option.Hash=8",
    );
    let run = project.play("nets", "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert!(project.exists("results/nets/DONE") && project.exists("results/nets/summary.md"));

    // Each network stands under its own engine, with the right fingerprint.
    let versions = project.read("results/nets/versions.txt");
    let (first, second) = versions.split_once("\nengine 2: ").expect("two engines");
    let line1 = format!("  network 1:  nets/constant.talnet sha256 {CONSTANT_SHA256}");
    let line2 = format!("  network 2:  nets/material.talnet sha256 {MATERIAL_SHA256}");
    assert!(first.lines().any(|line| line == line1), "{versions}");
    assert!(second.lines().any(|line| line == line2), "{versions}");
    assert_eq!(versions.matches("network").count(), 2, "{versions}");

    // The match has its own copies, so the exact bytes stay with the result.
    let copy1 = "results/nets/network-1.talnet";
    let copy2 = "results/nets/network-2.talnet";
    assert_eq!(fs::read(project.root.join(copy1)).unwrap(), constant_network().to_bytes());
    assert_eq!(fs::read(project.root.join(copy2)).unwrap(), material_network().to_bytes());
    // Nobody can write into them by accident.
    for copy in [copy1, copy2] {
        assert!(fs::metadata(project.root.join(copy)).unwrap().permissions().readonly(), "{copy}");
    }

    // The referee starts the engines in its own folder, so that must be the
    // project folder for the paths to work. It gets the paths of the copies,
    // and all the other options as they were.
    let calls = project.referee_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(Path::new(&calls[0][0]), project.root);
    let options: Vec<&str> =
        calls[0].iter().map(String::as_str).filter(|word| word.starts_with("option.")).collect();
    assert_eq!(
        options,
        [
            "option.Hash=8",
            &format!("option.EvalFile={copy1}"),
            &format!("option.EvalFile={copy2}"),
            "option.Hash=8",
        ]
    );

    // And in each of the two games each engine really used its own network.
    let used = project.evaluations_used();
    assert_eq!(used.len(), 4, "{used:?}");
    for game in used.chunks(2) {
        assert!(says_it_uses(&game[0], &constant_network()), "{used:?}");
        assert!(says_it_uses(&game[1], &material_network()), "{used:?}");
    }

    // A match that is finished stays as it is.
    let run = project.play("nets", "");
    assert_eq!(run.code, Some(0), "{}", run.err);
    assert!(run.out.contains("already finished"), "{}", run.out);
    assert_eq!(project.referee_calls().len(), 1);
}

#[test]
fn the_sizes_of_the_programs_and_networks_go_on_record() {
    // Tal is meant to be strong for its size, so a result is only half the story
    // without the sizes of the files that played.
    let project = Project::new();
    // Homebrew's stockfish is a link to the real file. The link itself is tiny.
    std::os::unix::fs::symlink("old", project.root.join("builds/linked")).unwrap();
    let bytes = |name: &str| fs::metadata(project.root.join(name)).unwrap().len();
    assert_eq!(bytes("builds/linked"), OLD_ENGINE.len() as u64);

    let network = "option.EvalFile=nets/constant.talnet";
    for (id, program, options) in [("one", "builds/tal", [network, ""]), ("two", "builds/linked", ["", network])] {
        project.settle(id, program, options[0], options[1]);
        let run = project.play(id, "");
        assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);

        // Each size stands under its own engine, and there is none for a network
        // that an engine does not have.
        let versions = project.read(&format!("results/{id}/versions.txt"));
        let (first, second) = versions.split_once("\nengine 2: ").expect("two engines");
        for (number, part, program) in [(1, first, program), (2, second, "builds/tal")] {
            let mut expected = vec![format!("  size:       {} bytes", bytes(program))];
            if !options[number - 1].is_empty() {
                let copy = format!("results/{id}/network-{number}.talnet");
                expected.push(format!("  net {number} size: {} bytes", bytes(&copy)));
            }
            let sizes: Vec<&str> = part.lines().filter(|line| line.contains("size:")).collect();
            assert_eq!(sizes, expected, "{versions}");
        }
    }
}

#[test]
fn a_result_counts_only_for_the_settings_it_was_played_with() {
    let project = Project::new();
    project.settle("nets", "builds/tal", "option.Hash=8", "");
    let settings = project.read("matches/nets.conf");
    let changed = settings.replace("SEED=1", "SEED=2");
    let change_to = |text: &str| {
        project.write("matches/nets.conf", text.as_bytes());
        project.commit("matches");
    };

    // Whether the match is under way or over, other settings do not get its games.
    for (referee_also, code) in [("exit 1", 1), ("", 0)] {
        assert_eq!(project.play("nets", referee_also).code, Some(code));
        let calls = project.referee_calls().len();
        change_to(&changed);
        let run = project.play("nets", "");
        assert_eq!((run.code, run.out.as_str()), (Some(1), ""), "{}", run.err);
        assert!(run.err.contains("results/nets was started with other settings"), "{}", run.err);
        assert_eq!(project.referee_calls().len(), calls);
        change_to(&settings);
    }
    assert!(project.play("nets", "").out.contains("already finished"));
}

#[test]
fn a_finished_match_is_not_played_again_in_a_fresh_copy_of_the_project() {
    // git keeps the result, but not the marker DONE, nor the referee's files.
    let project = Project::new();
    project.settle("nets", "builds/tal", "option.Hash=8", "");
    assert_eq!(project.play("nets", "").code, Some(0));
    for file in ["DONE", "log.txt", "fastchess-state.json"] {
        fs::remove_file(project.root.join("results/nets").join(file)).unwrap();
    }
    let run = project.play("nets", "");
    assert_eq!((run.code, run.out.as_str()), (Some(1), ""), "{}", run.err);
    assert!(run.err.contains("already holds a result") && run.err.contains("touch results/nets/DONE"), "{}", run.err);
    assert_eq!(project.referee_calls().len(), 1);
    project.write("results/nets/DONE", b"");
    assert!(project.play("nets", "").out.contains("already finished"));
}

#[test]
fn no_match_starts_while_something_else_needs_the_processor() {
    let project = Project::new();
    project.settle("nets", "builds/tal", "", "");
    for (busy, complaint) in [
        ("fastchess", "another match (fastchess) is already running"),
        ("gen-selfplay-chain", "training data is being made"),
    ] {
        // Here `pgrep` finds this one program and nothing else.
        project.write_program("tools/bin/pgrep", format!("#!/bin/bash\n[[ \"$*\" == *{busy}* ]]\n").as_bytes());
        project.expect_refusal("nets", complaint);
    }
}

#[test]
fn only_the_script_that_makes_data_holds_a_match_back() {
    // The test above only shows that the question is asked. Here the real `pgrep`
    // answers it, but it looks at the programs started by this test only, because
    // training data may really be being made on this computer.
    let project = Project::new();
    project.settle("nets", "builds/tal", "", "");
    let pgrep = format!("#!/bin/bash\n[ \"$2\" != fastchess ] || exit 1\nexec pgrep.real -P {} \"$@\"\n", std::process::id());
    let real = output(project.at_home(shell("command -v pgrep")));
    std::os::unix::fs::symlink(real.trim(), project.root.join("tools/bin/pgrep.real")).unwrap();
    project.write_program("tools/bin/pgrep", pgrep.as_bytes());

    // It waits until its input ends.
    let name = "scripts/gen-selfplay-chain.sh";
    project.write_program(name, b"#!/bin/bash\nread -r line\n");
    let directly = Command::new(project.root.join(name));
    let mut with_bash = Command::new("bash");
    with_bash.arg(name);
    let only_mentions_it = shell(&format!("read -r line; echo {name}"));
    for (mut command, holds_back) in [(directly, true), (with_bash, true), (only_mentions_it, false)] {
        let mut running = command.current_dir(&project.root).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        if holds_back {
            project.expect_refusal("nets", "training data is being made");
        } else {
            let run = project.play("nets", "");
            assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
        }
        drop(running.stdin.take());
        running.wait().unwrap();
    }
}

#[test]
fn a_frozen_build_is_the_program_that_was_just_built() {
    // This stand-in puts the new program where the real cargo would.
    let project = Project::new();
    let cargo = r#"#!/bin/bash
folder="${CARGO_TARGET_DIR:-target}"
while [ $# -gt 0 ]; do [ "$1" != --target-dir ] || folder="$2"; shift; done
mkdir -p "$folder/release" && echo new >"$folder/release/tal"
"#;
    project.write_program("tools/bin/cargo", cargo.as_bytes());
    project.write_program("target/release/tal", b"old\n");
    let run = project.run_with(&[("CARGO_TARGET_DIR", "elsewhere")], "build-release.sh", &["one"], "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(project.read("builds/tal-one"), "new\n");
    assert_eq!(project.read("builds/tal-one.commit"), output(project.at_home(shell("git rev-parse HEAD"))));

    // A label is used once, and only for code that is saved in git.
    for (label, complaint) in [("one", "already exists"), ("two", "uncommitted changes")] {
        if label == "two" {
            project.write("crates/new.rs", b"");
        }
        let run = project.run("build-release.sh", &[label], "");
        assert_eq!(run.code, Some(1), "{}", run.out);
        assert!(run.out.contains(complaint), "{}", run.out);
    }
    assert!(!project.exists("builds/tal-two"));
}

#[test]
fn a_match_without_networks_runs_as_before() {
    let project = Project::new();
    project.settle("plain", "builds/old", "option.Hash=8", "");
    assert_eq!(project.play("plain", "exit 1").code, Some(1));
    assert!(!project.exists("results/plain/DONE"));
    // It can be resumed, and nothing is said about networks.
    let run = project.play("plain", "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert!(project.exists("results/plain/DONE"));
    assert_eq!(project.referee_calls().len(), 2);
    assert!(!project.read("results/plain/versions.txt").contains("network"));
}

#[test]
fn a_match_is_resumed_only_with_the_networks_it_started_with() {
    let project = Project::new();
    let with_constant = "option.EvalFile=nets/constant.talnet";
    let constant = constant_network().to_bytes();
    let material = material_network().to_bytes();
    project.settle("nets", "builds/tal", with_constant, "");
    let run = project.play("nets", "exit 1");
    assert_eq!(run.code, Some(1));
    assert_eq!(project.referee_calls().len(), 1);

    let refused = |what: &str, complaint: &str| {
        let run = project.play("nets", "");
        assert_eq!(run.code, Some(1), "{what}: {}", run.out);
        assert!(run.err.contains(complaint), "{what}: {}", run.err);
        assert_eq!(project.referee_calls().len(), 1, "{what}: the referee was started");
        assert!(!project.exists("results/nets/DONE"), "{what}");
    };

    // Another network under the same name.
    project.write("nets/constant.talnet", &material);
    refused("another file", "not the ones it started with");
    let run = project.play("nets", "");
    assert!(run.err.contains(CONSTANT_SHA256) && run.err.contains(MATERIAL_SHA256), "{}", run.err);

    // No file at all.
    fs::remove_file(project.root.join("nets/constant.talnet")).unwrap();
    refused("no file", "there is no network file nets/constant.talnet");
    project.write("nets/constant.talnet", &constant);

    // The right file, but the settings now say something else.
    project.settle("nets", "builds/tal", "option.EvalFile=nets/material.talnet", "");
    refused("another path", "started with other settings");
    project.settle("nets", "builds/tal", "", "");
    refused("the network left out", "started with other settings");
    project.settle("nets", "builds/tal", "", with_constant);
    refused("the network given to the other engine", "started with other settings");
    project.settle("nets", "builds/tal", with_constant, with_constant);
    refused("a network for both engines", "started with other settings");

    // With everything as it was, it carries on from the saved state.
    project.settle("nets", "builds/tal", with_constant, "");
    let run = project.play("nets", "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    let calls = project.referee_calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1][1], "-config");
    assert!(project.exists("results/nets/DONE"));
}

#[test]
fn a_warning_about_a_network_goes_on_record() {
    // Such a network plays its right moves, but takes longer over them. Whoever
    // reads the result later has to know.
    let project = Project::new();
    let mut slow = constant_network();
    slow.output_weights[0][5] = 129;
    project.write("nets/slow.talnet", &slow.to_bytes());
    project.commit("nets");
    let options = ["option.EvalFile=nets/slow.talnet", "option.EvalFile=nets/constant.talnet"];
    for (id, first, second) in [("one", options[0], options[1]), ("two", options[1], options[0])] {
        project.settle(id, "builds/tal", first, second);
        let run = project.play(id, "");
        assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
        let versions = project.read(&format!("results/{id}/versions.txt"));
        let (before, after) = versions.split_once("\nengine 2: ").expect("two engines");
        let (slow, fine) = if id == "one" { (before, after) } else { (after, before) };
        assert!(slow.lines().any(|line| line.starts_with("  warning:    this network is slow")), "{versions}");
        assert!(!fine.contains("warning"), "{versions}");
    }
}

/// Ways in which the file in nets/ can change while a match is being played, for
/// example because someone trains again or goes to another version in git.
const WAYS_TO_CHANGE_THE_FILE: [&str; 3] = [
    "cp nets/material.talnet nets/constant.talnet",
    "rm nets/constant.talnet",
    "echo damaged >nets/constant.talnet",
];

#[test]
fn a_match_does_not_notice_when_its_network_file_changes_meanwhile() {
    // fastchess has the engines read their networks again before every game. If
    // that were the file in nets/, a change to it would change the player half
    // way through the match. If the file were gone, the engine would lose all
    // the games that are left within seconds. If it were put back in time, the
    // files would look right again when the match is over.
    for (number, change) in WAYS_TO_CHANGE_THE_FILE.into_iter().enumerate() {
        for (ending, games) in [("", 2), ("; game; cp nets/copy.talnet nets/constant.talnet", 3)] {
            let project = Project::new();
            project.write("nets/copy.talnet", &constant_network().to_bytes());
            let id = format!("changed-{number}-{games}");
            project.settle(&id, "builds/tal", "", "option.EvalFile=nets/constant.talnet");
            let change = format!("{change}{ending}");
            let run = project.play(&id, &change);
            assert_eq!(run.code, Some(0), "{change}: {}{}", run.out, run.err);
            assert!(project.exists(&format!("results/{id}/DONE")), "{change}");

            let used = project.evaluations_used();
            assert_eq!(used.len(), 2 * games, "{change}: {used:?}");
            for game in used.chunks(2) {
                assert!(game[0].contains(HAND_TYPED), "{change}: {used:?}");
                assert!(says_it_uses(&game[1], &constant_network()), "{change}: {used:?}");
            }
            assert!(project.read(&format!("results/{id}/versions.txt")).contains(CONSTANT_SHA256), "{change}");
        }
    }
}

#[test]
fn a_match_interrupted_while_the_wrong_file_was_there_still_played_the_right_one() {
    // The most treacherous order of events: the file is replaced, the match is
    // interrupted, the file is put back, the match is resumed. By then
    // everything looks right again.
    for (number, change) in WAYS_TO_CHANGE_THE_FILE.into_iter().enumerate() {
        let project = Project::new();
        let id = format!("interrupted-{number}");
        project.settle(&id, "builds/tal", "option.EvalFile=nets/constant.talnet", "");
        // One game, the change, a second game, and then the interruption.
        let run = project.play(&id, &format!("{change}; game; exit 130"));
        assert_eq!(run.code, Some(130), "{change}: {}", run.err);

        // As long as the wrong file is there, the match is not resumed.
        let run = project.play(&id, "");
        assert_eq!(run.code, Some(1), "{change}");
        assert_eq!(project.referee_calls().len(), 1, "{change}: the referee was started");

        // That refusal is not for ever, because nothing went wrong.
        project.git(&["checkout", "--", "nets"]);
        let run = project.play(&id, "");
        assert_eq!(run.code, Some(0), "{change}: {}{}", run.out, run.err);
        assert!(project.exists(&format!("results/{id}/DONE")), "{change}");

        let used = project.evaluations_used();
        assert_eq!(used.len(), 8, "{change}: {used:?}");
        for game in used.chunks(2) {
            assert!(says_it_uses(&game[0], &constant_network()), "{change}: {used:?}");
        }
    }
}

#[test]
fn a_match_cut_off_before_anything_was_saved_starts_again() {
    // fastchess saves how far it has got every ten games. If the power fails
    // before that, the same command starts from the beginning. Then the match is
    // played with the networks as they are now, and the record says so.
    let project = Project::new();
    project.settle("nets", "builds/tal", "option.EvalFile=nets/constant.talnet", "");
    assert_eq!(project.play("nets", "rm \"$state\"; exit 1").code, Some(1));
    project.write("nets/constant.talnet", &material_network().to_bytes());
    project.commit("nets");
    let run = project.play("nets", "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);

    let used = project.evaluations_used();
    assert_eq!(used.len(), 6, "{used:?}");
    assert!(says_it_uses(&used[0], &constant_network()), "{used:?}");
    assert!(says_it_uses(&used[2], &material_network()), "{used:?}");
    assert!(says_it_uses(&used[4], &material_network()), "{used:?}");
    let versions = project.read("results/nets/versions.txt");
    assert!(versions.contains(MATERIAL_SHA256) && !versions.contains(CONSTANT_SHA256), "{versions}");
}

#[test]
fn a_spoiled_match_stays_spoiled() {
    // The match's own copy is the one file that must not change. If it does,
    // nobody can say any more which games were played with what. Putting the
    // right file back does not repair the games, so there must never be a
    // result, however often the same command is given again.
    for (engine, interrupted, swapped) in [(1, false, false), (1, true, true), (2, false, true), (2, true, false)] {
        let project = Project::new();
        let same = "option.EvalFile=nets/constant.talnet";
        project.settle("nets", "builds/tal", same, same);
        let copy = format!("results/nets/network-{engine}.talnet");
        let (change, reason) = if swapped {
            (format!("rm -f {copy}; cp nets/material.talnet {copy}"), format!("{copy} is not the network"))
        } else {
            (format!("rm -f {copy}"), format!("{copy} is gone"))
        };

        let run = if interrupted {
            // Nobody notices yet. That happens when the match is resumed, and
            // then not one more game is played.
            assert_eq!(project.play("nets", &format!("{change}; exit 1")).code, Some(1), "{reason}");
            assert!(!project.exists("results/nets/SPOILED"), "{reason}");
            project.play("nets", "")
        } else {
            project.play("nets", &change)
        };
        assert_eq!(run.code, Some(1), "{reason}: {}{}", run.out, run.err);
        assert!(run.err.contains("spoiled") && run.err.contains(&reason), "{reason}: {}", run.err);
        assert!(project.read("results/nets/SPOILED").contains(&reason), "{reason}");
        assert_eq!(project.referee_calls().len(), 1, "{reason}: the referee was started again");

        // Put everything right again and ask for the result twice more.
        let mut restore = Command::new("/bin/bash");
        restore.args(["-c", &format!("rm -f {copy}; cp nets/constant.talnet {copy}")]);
        assert_eq!(finish(project.at_home(restore), "").code, Some(0));
        for _ in 0..2 {
            let run = project.play("nets", "");
            assert_eq!(run.code, Some(1), "{reason}, then: {}{}", run.out, run.err);
            assert!(run.err.contains("spoiled") && run.err.contains(&reason), "{reason}, then: {}", run.err);
        }
        assert_eq!(project.referee_calls().len(), 1, "{reason}: the referee was started again");
        assert!(!project.exists("results/nets/DONE"), "{reason}");
        assert!(!project.exists("results/nets/summary.md"), "{reason}");
    }
}

#[test]
fn the_record_may_say_more_about_a_network_than_its_fingerprint() {
    // For example the size of its file, at the end of the line. That is for people.
    // It must not look like another network, or a good match is spoiled for ever
    // after its last game.
    let rewrite = |fingerprint: &str| {
        let record = "results/nets/versions.txt";
        format!("sed -E 's/^(  network [12]: .* sha256 )([0-9a-f]*)$/\\1{fingerprint}/' {record} >changed; mv changed {record}")
    };
    let project = Project::new();
    project.settle("nets", "builds/tal", "option.EvalFile=nets/constant.talnet", "option.EvalFile=nets/material.talnet");
    // The match is interrupted, carries on and comes to its end.
    assert_eq!(project.play("nets", &format!("{}; exit 1", rewrite("\\2 (788864 bytes)"))).code, Some(1));
    let record = project.read("results/nets/versions.txt");
    assert!(record.contains(&format!("{CONSTANT_SHA256} (788864 bytes)\n")), "{record}");
    assert!(record.contains(&format!("{MATERIAL_SHA256} (788864 bytes)\n")), "{record}");
    let run = project.play("nets", "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert!(project.exists("results/nets/DONE") && !project.exists("results/nets/SPOILED"));

    // But without a fingerprint nobody knows what the match was played with.
    let project = Project::new();
    project.settle("nets", "builds/tal", "option.EvalFile=nets/constant.talnet", "");
    let run = project.play("nets", &rewrite("unknown"));
    assert_eq!(run.code, Some(1), "{}{}", run.out, run.err);
    assert!(project.read("results/nets/SPOILED").contains("network-1.talnet is not the network the match started with"));
}

#[test]
fn nothing_starts_if_something_is_wrong_with_a_network() {
    let project = Project::new();
    project.write("my nets/constant.talnet", &constant_network().to_bytes());
    let mut damaged = constant_network().to_bytes();
    damaged[1_000] ^= 1;
    project.write("nets/damaged.talnet", &damaged);
    project.commit("my nets");
    project.commit("nets");
    for command in ["ucinewgame", "position", "go"] {
        let program = FORGETFUL_ENGINE.replace("FORGETS_ON", command);
        project.write_program(&format!("builds/forgets-on-{command}"), program.as_bytes());
    }
    // This one lists the option, and then does nothing at all with it.
    let deaf = FORGETFUL_ENGINE.replace("FORGETS_ON", "setoption").replace("info string", "");
    project.write_program("builds/deaf", deaf.as_bytes());

    let absolute = format!("option.EvalFile={}", TAL.replace(' ', "_"));
    let good = "option.EvalFile=nets/constant.talnet";
    let twice = format!("{good} option.Hash=8 {good}");
    let elsewhere = format!("dir=/tmp {good}");
    let cases = [
        ("missing", "builds/tal", "option.EvalFile=nets/missing.talnet", "there is no network file nets/missing.talnet"),
        ("folder", "builds/tal", "option.EvalFile=nets", "there is no network file nets"),
        ("damaged", "builds/tal", "option.EvalFile=nets/damaged.talnet", "the network file is damaged"),
        ("space", "builds/tal", "option.EvalFile=my nets/constant.talnet", "nor a path can contain a space"),
        ("absolute", "builds/tal", &absolute, "must be relative to the project folder"),
        ("no-value", "builds/tal", "option.EvalFile=", "has no value"),
        ("empty", "builds/tal", "option.EvalFile=<empty>", "has no value"),
        ("twice", "builds/tal", &twice, "is there twice"),
        ("elsewhere", "builds/tal", &elsewhere, "in another folder"),
        // The most dangerous ones: these would play the whole match with their
        // old evaluation and never say a word, or even say the right word first.
        ("old-engine", "builds/old", good, "builds/old has no option called 'EvalFile'"),
        ("deaf", "builds/deaf", good, "builds/deaf does not use the network nets/constant.talnet"),
        ("forgets-1", "builds/forgets-on-ucinewgame", good, "does not use the network nets/constant.talnet"),
        ("forgets-2", "builds/forgets-on-position", good, "does not use the network nets/constant.talnet"),
        ("forgets-3", "builds/forgets-on-go", good, "does not use the network nets/constant.talnet"),
    ];
    for (id, program1, options1, complaint) in cases {
        project.settle(id, program1, options1, "option.Hash=8");
        project.expect_refusal(id, complaint);
    }

    // The second engine is checked in the same way.
    for (id, options2, complaint) in [
        ("second-missing", "option.EvalFile=nets/missing.talnet", "there is no network file nets/missing.talnet"),
        ("second-damaged", "option.EvalFile=nets/damaged.talnet", "the network file is damaged"),
        ("second-no-value", "option.EvalFile=", "has no value"),
    ] {
        project.settle(id, "builds/tal", good, options2);
        project.expect_refusal(id, complaint);
    }
}

#[test]
fn a_network_must_be_in_git_before_it_plays() {
    // A result is worth nothing if nobody can find out what was playing. So the
    // file must be committed, exactly as it is, like the settings of the match.
    let project = Project::new();
    let constant = constant_network().to_bytes();
    project.write("nets/new.talnet", &constant);
    project.write("../outside.talnet", &constant);
    let refused = |id: &str, path: &str| {
        for (number, options) in [("1", [path, ""]), ("2", ["", path])] {
            let id = format!("{id}-{number}");
            let options = options.map(|path| if path.is_empty() { String::new() } else { format!("option.EvalFile={path}") });
            project.settle(&id, "builds/tal", &options[0], &options[1]);
            project.expect_refusal(&id, &format!("the network {path} must be committed to git first, unchanged"));
        }
    };
    refused("not-in-git", "nets/new.talnet");
    refused("outside", "../outside.talnet");

    // Announced to git ("staged"), but not saved in a commit yet.
    project.settle("announced", "builds/tal", "option.EvalFile=nets/new.talnet", "");
    project.git(&["add", "nets/new.talnet"]);
    project.expect_refusal("announced", "the network nets/new.talnet must be committed to git first, unchanged");
    project.git(&["reset", "-q"]);

    project.write("nets/constant.talnet", &material_network().to_bytes());
    refused("changed", "nets/constant.talnet");
    project.git(&["checkout", "--", "nets/constant.talnet"]);

    // A link in git is only the name of another file. What that file holds, git
    // does not know.
    std::os::unix::fs::symlink("../../outside.talnet", project.root.join("nets/link.talnet")).unwrap();
    project.commit("nets/link.talnet");
    refused("link", "nets/link.talnet");

    // Once it is saved, it may play.
    project.commit("nets");
    project.settle("saved", "builds/tal", "option.EvalFile=nets/new.talnet", "");
    let run = project.play("saved", "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert!(project.exists("results/saved/DONE"));
}

#[test]
fn every_option_must_reach_the_engine() {
    // fastchess leaves out an option that the engine does not have, or whose
    // value it does not allow. It puts a warning in its log and plays on. If the
    // option was the thing to be tested, two equal engines play each other.
    let project = Project::new();
    let file = "nets/constant.talnet";
    let cases = [
        // Misspelt: without a check, these run with the hand-typed evaluation.
        ("builds/tal", format!("option.EvlaFile={file}"), "builds/tal has no option called 'EvlaFile'"),
        ("builds/tal", format!("option.evalfile={file}"), "builds/tal has no option called 'evalfile'"),
        ("builds/tal", format!("option.NetFile={file}"), "builds/tal has no option called 'NetFile'"),
        ("builds/tal", format!("EvalFile={file}"), "'EvalFile' does not belong in the engine options"),
        ("builds/tal", "option.EvalFile".into(), "'option.EvalFile' in the engine options has no '='"),
        // The same for the switches of the search, and for everything else.
        ("builds/tal", "option.UseNulMove=true".into(), "no option called 'UseNulMove'"),
        ("builds/tal", "option.hash=32".into(), "no option called 'hash'"),
        ("builds/tal", "option.Hash=32 option.Move=5".into(), "no option called 'Move'"),
        ("builds/tal", "option.UseNullMove=yes".into(), "wants 'true' or 'false' for UseNullMove, not 'yes'"),
        ("builds/tal", "option.UseNullMove=True".into(), "wants 'true' or 'false' for UseNullMove, not 'True'"),
        ("builds/tal", "option.UseNullMove=".into(), "wants 'true' or 'false' for UseNullMove, not ''"),
        ("builds/tal", "option.Hash=0".into(), "wants a whole number from 1 to 1024 for Hash, not '0'"),
        ("builds/tal", "option.Hash=1025".into(), "wants a whole number from 1 to 1024 for Hash, not '1025'"),
        ("builds/tal", "option.Hash=32MB".into(), "wants a whole number from 1 to 1024 for Hash, not '32MB'"),
        ("builds/tal", "option.Hash=".into(), "wants a whole number from 1 to 1024 for Hash, not ''"),
        ("builds/tal", "option.Threads=2".into(), "wants a whole number from 1 to 1 for Threads, not '2'"),
        ("builds/old", "option.UseNullMove=false".into(), "builds/old has no option called 'UseNullMove'"),
        ("builds/odd", "option.Contempt=-101".into(), "a whole number from -100 to 100"),
        ("builds/odd", "option.Skill.Level=21".into(), "a whole number from 0 to 20"),
        ("builds/odd", "option.SkillxLevel=3".into(), "no option called 'SkillxLevel'"),
        ("builds/odd", "option.Style=Normal".into(), "does not allow 'Normal' for Style"),
        ("builds/odd", "option.Style=Soli".into(), "does not allow 'Soli' for Style"),
        ("builds/odd", "option.Book=x".into(), "no option called 'Book'"),
        ("builds/odd", "option.Clear=yes".into(), "write option.Clear=true"),
        // An option of a kind that UCI does not have: fastchess forgets it.
        ("builds/odd", "option.Colour=red".into(), "no option called 'Colour'"),
        // Which of the two would count?
        ("builds/tal", "option.Hash=8 option.Threads=1 option.Hash=16".into(), "option.Hash is there twice"),
        // fastchess overwrites these with TC, the time for both engines.
        ("builds/tal", "tc=5+0.05".into(), "'tc' in the options of one engine has no effect"),
        ("builds/tal", "option.Hash=8 st=1".into(), "'st' in the options of one engine has no effect"),
        ("builds/tal", "timemargin=100".into(), "'timemargin' in the options of one engine has no effect"),
        // These two would play with another program or name than the record says.
        ("builds/tal", "cmd=builds/old".into(), "'cmd' does not belong in the engine options"),
        ("builds/tal", "name=Other".into(), "'name' does not belong in the engine options"),
    ];
    for (number, (program1, options1, complaint)) in cases.into_iter().enumerate() {
        let id = format!("bad-{number}");
        project.settle(&id, program1, &options1, "option.Hash=8");
        project.expect_refusal(&id, complaint);
    }
    project.settle("bad-second", "builds/tal", "option.Hash=8", "option.UseNulMove=true");
    project.expect_refusal("bad-second", "no option called 'UseNulMove'");

    // Good ones reach the referee exactly as they were written.
    for (id, program1, options1) in [
        ("good-tal", "builds/tal", "option.Hash=1 option.UseNullMove=true option.UseSee=false option.Threads=1 nodes=5000"),
        ("good-old", "builds/old", "option.Hash=1024 depth=3 dir=/tmp restart=on"),
        ("good-odd", "builds/odd", "option.Contempt=-100 option.Skill.Level=20 option.Style=Risky option.Note=any=thing option.Clear=true"),
    ] {
        project.settle(id, program1, options1, "option.Hash=8");
        let run = project.play(id, "");
        assert_eq!(run.code, Some(0), "{id}: {}{}", run.out, run.err);
        let calls = project.referee_calls();
        let words: Vec<&str> = options1.split(' ').collect();
        assert!(calls.last().unwrap().windows(words.len()).any(|part| part == words), "{id}: {calls:?}");
    }
}

#[test]
fn every_refusal_can_be_seen_when_the_normal_output_is_thrown_away() {
    // The scripts that play several matches in a row run this one with its
    // normal output thrown away. A refusal has to be visible all the same.
    let project = Project::new();
    project.settle("nets", "builds/tal", "option.EvalFile=nets/constant.talnet", "");
    let settings = project.read("matches/nets.conf");

    project.write("matches/nets.conf", settings.replace("SEED=1", "SEED=2").as_bytes());
    project.expect_refusal("nets", "its settings must be committed to git first");
    for (old, new, complaint) in [
        ("SEED=1\n", "", "the setting SEED is missing"),
        // Without a check, these two would play without the network.
        ("ENGINE1_OPTIONS=", "ENGINE1_OPTION=", "ENGINE1_OPTION is not a setting of a match"),
        ("ENGINE2_NAME=Two\n", "ENGINE2_NAME=Two\nENGINE1_OPTIONS=\"\"\n", "ENGINE1_OPTIONS is there twice"),
        ("MATCH_ID=nets", "MATCH_ID=\"my nets\"", "a MATCH_ID cannot contain a space"),
        ("ENGINE1_CMD=builds/tal", "ENGINE1_CMD=builds/none", "engine program not found"),
        ("BOOK=openings/book.pgn", "BOOK=openings/none.pgn", "opening file not found"),
    ] {
        project.write("matches/nets.conf", settings.replace(old, new).as_bytes());
        project.commit("matches");
        project.expect_refusal("nets", complaint);
    }
    project.write("matches/nets.conf", settings.as_bytes());
    project.commit("matches");

    project.write_program("tools/bin/pgrep", b"#!/bin/bash\nexit 0\n");
    project.expect_refusal("nets", "another match (fastchess) is already running");
    project.write_program("tools/bin/pgrep", b"#!/bin/bash\nexit 1\n");

    // A match that was interrupted, and then the program changed.
    assert_eq!(project.play("nets", "exit 1").code, Some(1));
    let program = fs::read(project.root.join("builds/tal")).unwrap();
    project.write_program("builds/tal", OLD_ENGINE.as_bytes());
    let run = project.play("nets", "");
    assert_eq!((run.code, run.out.as_str()), (Some(1), ""), "{}", run.err);
    assert!(run.err.contains("is not the program this match started with"), "{}", run.err);
    project.write_program("builds/tal", &program);
    assert_eq!(project.play("nets", "").code, Some(0));
}
