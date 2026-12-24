//! Tests for the scripts that play several matches in a row: `run-ladder.sh`,
//! `run-overnight.sh`, `run-v02-steps.sh` and `run-net-experiment.sh`.
//!
//! They run for hours with nobody watching. What they print is saved in a log,
//! and that is all anybody will know about the night. So when one of them stops,
//! the log has to say why.
//!
//! No games are played here, as in `match_script.rs`.

#![cfg(unix)]

mod common;

use std::fs;
use std::path::Path;

use common::project::*;
use common::*;

/// What `bench` says in a build that searches exactly like v0.1.0.
const RIGHT_BENCH: &str = "echo 'total 236965677 nodes'";

/// A project with everything `run-net-experiment.sh` needs for the first attempt:
/// a network in git, its row in nets/README.md, and a build. The build is Tal,
/// except that its `bench`, which would take half a minute, runs these bash
/// commands instead.
fn ready_for_an_experiment(bench: &str) -> Project {
    let project = Project::new();
    list_attempts(&project, &[(1, "constant", CONSTANT_SHA256)]);
    project.write("matches/README.md", b"the rules\n");
    project.write("openings/8moves_v3.pgn", b"");
    let program = format!("#!/bin/bash\n[ \"$1\" != bench ] || {{ {bench}; exit; }}\nexec builds/tal \"$@\"\n");
    project.write_program("builds/frozen", program.as_bytes());
    project.write("builds/frozen.commit", b"0123456789abcdef\n");
    project
}

/// Writes and commits the table in nets/README.md: attempt, name of the network
/// and its fingerprint.
fn list_attempts(project: &Project, rows: &[(u32, &str, &str)]) {
    let mut text = String::from("| Attempt | File | sha256 |\n|---|---|---|\n");
    for (number, name, sha256) in rows {
        text += &format!("| {number} | `nets/{name}.talnet` | `{sha256}` |\n");
    }
    project.write("nets/README.md", text.as_bytes());
    project.commit("nets");
}

/// How `run-net-experiment.sh` is started for that attempt.
const EXPERIMENT: [&str; 3] = ["1", "nets/constant.talnet", "builds/frozen"];

/// The matches the referee was asked to play so far, in order. (It is told where
/// to write the games of each.)
fn matches_played(project: &Project) -> Vec<String> {
    let games = |call: &Vec<String>| {
        let file = call.iter().find_map(|word| word.strip_prefix("file=").filter(|file| file.ends_with("/games.pgn")));
        let folder = Path::new(file.expect("no file for the games")).parent().unwrap();
        folder.file_name().unwrap().to_str().unwrap().to_string()
    };
    project.referee_calls().iter().map(games).collect()
}

/// The lines of a log without the date and time in front.
fn without_times(log: &str) -> Vec<&str> {
    log.lines().map(|line| if line.starts_with("20") { &line[21..] } else { line }).collect()
}

#[test]
fn when_a_match_cannot_go_on_the_log_says_why_and_everything_stops() {
    // Every script, what it is started with, and the settings of its first match.
    let scripts = [
        ("run-overnight.sh", "ladder-sf1600-fast-replay"),
        ("run-ladder.sh", "ladder-sf1320-fast"),
        ("run-v02-steps.sh", "v0.2-step0-selfcheck"),
    ];
    let args = &[];
    for (script, id) in scripts {
        let project = Project::new();
        project.write_program("builds/tal-v0.2-dev", b"it only has to be there\n");
        let networks = ["constant", "material"].map(|name| format!("option.EvalFile=nets/{name}.talnet"));
        project.settle(id, "builds/tal", &networks[0], &networks[1]);

        // The referee stops in the middle of the match.
        let run = project.run(script, args, "exit 3");
        assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{script}: {}", run.out);
        assert!(run.out.contains(&format!("could not play matches/{id}.conf to the end")), "{script}: {}", run.out);
        assert!(run.out.contains("fastchess, the referee, stopped with exit code 3"), "{script}: {}", run.out);
        assert!(run.out.contains(&format!("results/{id}/log.txt")), "{script}: {}", run.out);

        // Then a network changes, and the match may not go on. This refusal is a
        // long one, with the most important part at the start.
        project.write("nets/material.talnet", &constant_network().to_bytes());
        let refusal = project.play(id, "").err;
        assert!(refusal.starts_with("Refusing to run ") && refusal.lines().count() == 7, "{refusal}");
        let run = project.run(script, args, "");
        assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{script}: {}", run.out);
        assert!(run.out.contains(&refusal), "{script}: {}", run.out);

        assert_eq!(matches_played(&project), [id], "{script} went on playing");
    }
}

#[test]
fn the_experiment_says_why_a_match_cannot_go_on() {
    let project = ready_for_an_experiment(RIGHT_BENCH);
    let run = project.run("run-net-experiment.sh", &EXPERIMENT, "exit 3");
    assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{}", run.out);
    assert!(run.out.contains("could not play matches/net-a1-trial.conf to the end"), "{}", run.out);
    assert!(run.out.contains("fastchess, the referee, stopped with exit code 3"), "{}", run.out);
    assert!(run.out.contains("results/net-a1-trial/log.txt"), "{}", run.out);

    // The match's own copy of the network gets lost, so it may not go on.
    fs::remove_file(project.root.join("results/net-a1-trial/network-1.talnet")).unwrap();
    let run = project.run("run-net-experiment.sh", &EXPERIMENT, "");
    assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{}", run.out);
    assert!(run.out.contains("This match is spoiled.") && run.out.contains("It can never have a result."), "{}", run.out);
    assert_eq!(matches_played(&project), ["net-a1-trial"]);
}

/// Starts the experiment, and checks that it refuses to play anything and says why.
fn expect_no_experiment(project: &Project, args: &[&str], complaint: &str) {
    let played = matches_played(project);
    let run = project.run("run-net-experiment.sh", args, "");
    assert!(matches!(run.code, Some(1 | 4)), "{args:?}: {:?} {}", run.code, run.out);
    assert!(run.out.contains(complaint), "{args:?}: {}", run.out);
    assert_eq!(matches_played(project), played, "{args:?}: {}", run.out);
}

#[test]
fn an_attempt_stays_with_the_network_the_build_and_the_settings_it_started_with() {
    // The trial is under way. From now on the same number means the same players.
    let start = || {
        let project = ready_for_an_experiment(RIGHT_BENCH);
        assert_eq!(project.run("run-net-experiment.sh", &EXPERIMENT, "exit 3").code, Some(4));
        assert_eq!(matches_played(&project), ["net-a1-trial"]);
        project
    };
    let other_network = ["1", "nets/material.talnet", "builds/frozen"];
    let conf = "matches/net-a1-trial.conf";

    // Another network. The list still names the first one.
    let project = start();
    expect_no_experiment(&project, &other_network, "must have a row for attempt 1 that names material.talnet");
    // The list has been changed as well.
    list_attempts(&project, &[(1, "material", MATERIAL_SHA256)]);
    expect_no_experiment(&project, &other_network, "matches/net-a1-trial.conf is there already");
    // The settings are gone, or say what the new network needs. The result is
    // still that of the first network.
    let settings = project.read(conf);
    fs::remove_file(project.root.join(conf)).unwrap();
    project.commit("matches");
    expect_no_experiment(&project, &other_network, "results/net-a1-trial was started with other settings");
    // Everything as it was: now it can go on.
    list_attempts(&project, &[(1, "constant", CONSTANT_SHA256)]);
    project.write(conf, settings.as_bytes());
    project.commit("matches");
    assert_eq!(project.run("run-net-experiment.sh", &EXPERIMENT, "exit 3").code, Some(4));
    assert_eq!(project.referee_calls().len(), 2);

    // Other bytes in the file of the first network.
    let project = start();
    project.write("nets/constant.talnet", &material_network().to_bytes());
    project.commit("nets");
    list_attempts(&project, &[(1, "constant", MATERIAL_SHA256)]);
    expect_no_experiment(&project, &EXPERIMENT, "matches/net-a1-trial.conf is there already");

    // Another build under another name, and under the same name.
    let project = start();
    let program = project.read("builds/frozen") + "# another program\n";
    project.write_program("builds/frozen2", program.as_bytes());
    project.write("builds/frozen2.commit", b"0123456789abcdef\n");
    expect_no_experiment(&project, &["1", "nets/constant.talnet", "builds/frozen2"], "matches/net-a1-trial.conf is there already");
    project.write_program("builds/frozen", program.as_bytes());
    expect_no_experiment(&project, &EXPERIMENT, "matches/net-a1-trial.conf is there already");

    // Settings that are not the plan's, committed before the attempt starts.
    let project = ready_for_an_experiment(RIGHT_BENCH);
    project.write(conf, settings.replace("TC=10+0.1", "TC=1+0.01").as_bytes());
    project.commit("matches");
    expect_no_experiment(&project, &EXPERIMENT, "< TC=1+0.01\n> TC=10+0.1");
}

#[test]
fn a_network_and_a_build_changed_during_the_experiment_do_not_play() {
    // The test can take many hours, and what comes after it starts with whatever
    // is in the files by then.
    for (change, file) in [
        ("cp nets/material.talnet nets/constant.talnet; git add nets; git commit -qm changed", "nets/constant.talnet"),
        ("echo '# changed' >>builds/frozen", "builds/frozen"),
    ] {
        let project = ready_for_an_experiment(RIGHT_BENCH);
        // The trial has to be clean, so the referee must report the two games.
        // (Their players are not called like the ones of the trial, so the
        // summary takes the network's side for the loser of the first one.)
        let referee_also = format!("{change}; echo 'Games: 2, Wins: 0, Losses: 1, Draws: 1'");
        let run = project.run("run-net-experiment.sh", &EXPERIMENT, &referee_also);
        assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{file}: {}", run.out);
        assert!(run.out.contains("Stopping before matches/net-a1-sprt.conf") && run.out.contains(file), "{file}: {}", run.out);
        assert_eq!(matches_played(&project), ["net-a1-trial"], "{file}");
    }
}

#[test]
fn a_network_that_has_played_before_is_not_tested_again() {
    let second = ["2", "nets/constant.talnet", "builds/frozen"];
    let project = ready_for_an_experiment(RIGHT_BENCH);
    assert_eq!(project.run("run-net-experiment.sh", &EXPERIMENT, "exit 3").code, Some(4));
    expect_no_experiment(&project, &second, "must have a row for attempt 2 that names constant.talnet");
    list_attempts(&project, &[(1, "constant", CONSTANT_SHA256), (2, "constant", CONSTANT_SHA256)]);
    expect_no_experiment(&project, &second, "already played, see results/net-a1-trial/versions.txt");
    // Without the results, the settings still know.
    fs::remove_dir_all(project.root.join("results")).unwrap();
    expect_no_experiment(&project, &second, "already played, see matches/net-a1-trial.conf");

    // It makes no difference what the other match was called.
    let project = ready_for_an_experiment(RIGHT_BENCH);
    project.settle("a-quick-look", "builds/tal", "option.EvalFile=nets/constant.talnet", "");
    assert_eq!(project.play("a-quick-look", "").code, Some(0));
    expect_no_experiment(&project, &EXPERIMENT, "already played, see results/a-quick-look/versions.txt");
}

#[test]
fn the_experiment_wants_a_network_and_a_frozen_build_by_their_names() {
    let project = ready_for_an_experiment(RIGHT_BENCH);
    let absolute = project.root.join("builds/frozen").display().to_string();
    for (args, complaint) in [
        (["1", "nets/constant.talnet", absolute.as_str()], "must be a frozen one, given as builds/tal-<label>"),
        (["1", "nets/constant.talnet", "target/release/tal"], "must be a frozen one, given as builds/tal-<label>"),
        // It has no note of the commit it was built from.
        (["1", "nets/constant.talnet", "builds/tal"], "Frozen build not found: builds/tal "),
        (["1", "./nets/constant.talnet", "builds/frozen"], "must be given as nets/<name>.talnet"),
        (["1", "nets/no such.talnet", "builds/frozen"], "must be given as nets/<name>.talnet"),
    ] {
        expect_no_experiment(&project, &args, complaint);
        assert!(!project.exists("matches/net-a1-trial.conf"), "{args:?}: it wrote settings all the same");
    }
}

#[test]
fn the_ladder_is_played_in_order_and_its_log_stays_short() {
    let project = Project::new();
    let levels = ["1320", "1600", "1800", "2000"];
    for level in levels {
        project.settle(&format!("ladder-sf{level}-fast"), "builds/tal", "", "");
        project.settle(&format!("slow-sf{level}"), "builds/tal", "", "");
    }
    // The stand-in referee gives Tal one win and one draw in every match. That
    // is more than 70%, so the ladder goes on to the top.
    let run = project.run("run-ladder.sh", &[], "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let mut order: Vec<String> = levels.iter().map(|level| format!("ladder-sf{level}-fast")).collect();
    order.push("slow-sf2000".to_string());
    assert_eq!(matches_played(&project), order);
    let mut log: Vec<String> = levels.iter().map(|level| format!("level {level} finished: Tal scored 0.75")).collect();
    log.push("starting the slow confirmation match at level 2000".to_string());
    log.push("ladder complete".to_string());
    assert_eq!(without_times(&run.out), log);

    // With two draws it stops at the first level.
    let project = Project::new();
    let draws = project.read("tools/two-games.pgn").replace("1-0", "1/2-1/2").replace("White mates", "Draw by stalemate");
    project.write("tools/two-games.pgn", draws.as_bytes());
    project.settle("ladder-sf1320-fast", "builds/tal", "", "");
    project.settle("slow-sf1320", "builds/tal", "", "");
    let run = project.run("run-ladder.sh", &[], "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(matches_played(&project), ["ladder-sf1320-fast", "slow-sf1320"]);
    assert!(run.out.contains("Score is not above 0.70, so the ladder stops at 1320."), "{}", run.out);
}

#[test]
fn a_network_is_tested_only_with_a_build_that_searches_like_v0_1_0() {
    // Without a network, the build must be the engine that was measured before.
    // `bench` visits a fixed number of positions, and any change to the search
    // changes that number.
    for (bench, complaint) in [
        ("echo 'total 236965678 nodes'", "It gave 'total 236965678 nodes'."),
        // The right digits are in these, but it is not the right number.
        ("echo 'total 2369656770 nodes'", "It gave 'total 2369656770 nodes'."),
        ("echo 'total 236965677 nodes in depth 7'", "It gave 'total 236965677 nodes in depth 7'."),
        ("echo 'subtotal 236965677 nodes'", "It gave ''."),
        ("true", "It gave ''."),
        // The right number, but then it breaks.
        ("echo 'total 236965677 nodes'; echo 'out of memory' >&2; exit 1", "bench failed. It said: total 236965677 nodes\nout of memory\n"),
    ] {
        let project = ready_for_an_experiment(bench);
        let run = project.run("run-net-experiment.sh", &EXPERIMENT, "");
        assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{bench}: {}", run.out);
        assert!(run.out.contains("Refusing to run: ") && run.out.contains(complaint), "{bench}: {}", run.out);
        assert!(!project.exists("matches/net-a1-trial.conf"), "{bench}: it wrote settings all the same");
        assert_eq!(matches_played(&project), [""; 0], "{bench}");
    }

    // The right build gets as far as the first match.
    let project = ready_for_an_experiment(RIGHT_BENCH);
    let run = project.run("run-net-experiment.sh", &EXPERIMENT, "exit 3");
    assert_eq!(run.code, Some(4), "{}{}", run.out, run.err);
    assert_eq!(matches_played(&project), ["net-a1-trial"]);
}

#[test]
fn the_build_is_not_checked_while_a_match_is_being_played() {
    // `bench` keeps the processor busy for half a minute, which would spoil the
    // other match.
    let project = ready_for_an_experiment("touch tools/bench-was-run");
    project.write_program("tools/bin/pgrep", b"#!/bin/bash\nexit 0\n");
    let run = project.run("run-net-experiment.sh", &EXPERIMENT, "");
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    assert!(run.out.contains("another match (fastchess) is already running"), "{}", run.out);
    assert!(!project.exists("tools/bench-was-run"));
}
