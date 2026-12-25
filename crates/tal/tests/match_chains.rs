//! Tests for the scripts that play several matches in a row: `run-ladder.sh`,
//! `run-overnight.sh`, `run-v02-steps.sh`, `run-net-experiment.sh`,
//! `run-v02-net.sh`, `run-net-round2.sh` and `run-evening-queue.sh`. Those for
//! `run-v03-steps.sh` are in `v03_steps/mod.rs`.
//!
//! They run for hours with nobody watching. What they print is saved in a log,
//! and that is all anybody will know about the night. So when one of them stops,
//! the log has to say why.
//!
//! No games are played here, as in `match_script.rs`.

#![cfg(unix)]

mod common;
mod v03_steps;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::project::*;
use common::*;
use tal_core::nnue::{FileForm, Network};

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

/// Writes and commits the tables in nets/README.md: the files of the networks,
/// and the attempts with number, name of the network and its fingerprint.
fn list_attempts(project: &Project, rows: &[(u32, &str, &str)]) {
    let mut text = String::from("| Attempt | File | sha256 |\n|---|---|---|\n");
    for (number, name, sha256) in rows {
        text += &format!("| {number} | `nets/{name}.talnet` | `{sha256}` |\n");
    }
    let files: Vec<_> = rows.iter().map(|(_, name, sha256)| (format!("nets/{name}.talnet"), *sha256)).collect();
    text = big_and_small_files(project, &files) + "\n" + &text;
    project.write("nets/README.md", text.as_bytes());
    project.commit("nets");
}

/// The table in nets/README.md that says which files hold the same network. For
/// every big file among these (name and fingerprint) it names the small one, too.
fn big_and_small_files(project: &Project, files: &[(String, &str)]) -> String {
    let real = fs::read_to_string(in_real_project("nets/README.md")).unwrap();
    let title = real.lines().find(|line| line.starts_with("| Network |")).unwrap();
    let mut table = format!("{title}\n|---|---|---|---|---|---|\n");
    for (file, sha256) in files {
        let network = Network::from_bytes(&fs::read(project.root.join(file)).unwrap()).unwrap();
        if network.file_form() == FileForm::Big {
            let name = Path::new(file).file_stem().unwrap().to_str().unwrap();
            let small = small_file(project, &network);
            table += &format!("| `{name}` | big, in this folder | bytes | checksum | {sha256} | positions |\n");
            table += &format!("| `{name}` | small | bytes | checksum | {small} | positions |\n");
        }
    }
    table
}

/// Writes the small file of a network to `SMALL_FILE` and returns its fingerprint.
fn small_file(project: &Project, network: &Network) -> String {
    project.write(SMALL_FILE, &network.in_small_form().to_bytes());
    fingerprint(&project.root.join(SMALL_FILE))
}

/// Not in `nets/`, so it is no network that could play.
const SMALL_FILE: &str = "tools/small.talnet";

/// How `run-net-experiment.sh` is started for that attempt.
const EXPERIMENT: [&str; 3] = ["1", "nets/constant.talnet", "builds/frozen"];

/// The matches the referee was asked to play or to carry on with so far, in
/// order. (It is told where to save how far it has got with each.)
fn matches_played(project: &Project) -> Vec<String> {
    let id = |call: &Vec<String>| {
        let state = call.iter().find_map(|word| word.strip_prefix("outname="));
        let folder = Path::new(state.expect("no file for the state of the match")).parent().unwrap();
        folder.file_name().unwrap().to_str().unwrap().to_string()
    };
    project.referee_calls().iter().map(id).collect()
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
        make_up(&project, "net-a1-trial", "WDL", 20, 0, None);
        let run = project.run("run-net-experiment.sh", &EXPERIMENT, &format!("{change}; {AS_MADE_UP}"));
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

/// One network can be stored in a big and in a small file. The bytes differ, the
/// moves do not. So the other file of a network that has played is no new attempt.
#[test]
fn the_other_file_of_a_network_that_has_played_is_not_tested_either() {
    let (big, small) = (constant_network().to_bytes(), constant_network().in_small_form().to_bytes());
    for (first, other) in [(&big, &small), (&small, &big)] {
        let project = ready_for_an_experiment(RIGHT_BENCH);
        project.write("nets/constant.talnet", first);
        project.write("nets/other.talnet", other);
        let [sum, other_sum] = ["constant", "other"].map(|name| fingerprint(&project.root.join(format!("nets/{name}.talnet"))));
        list_attempts(&project, &[(1, "constant", &sum), (2, "other", &other_sum)]);
        assert_eq!(project.run("run-net-experiment.sh", &EXPERIMENT, "exit 3").code, Some(4));
        assert_eq!(matches_played(&project), ["net-a1-trial"]);
        let second = ["2", "nets/other.talnet", "builds/frozen"];
        expect_no_experiment(&project, &second, "this network already played, see results/net-a1-trial/versions.txt");
        // Without the results, the settings still know.
        fs::remove_dir_all(project.root.join("results")).unwrap();
        expect_no_experiment(&project, &second, "this network already played, see matches/net-a1-trial.conf");
    }

    // If the list does not say what the other file is, nobody can know. Neither
    // file is enough alone, and it is no help to have the same one twice.
    let rows = |project: &Project| project.read("nets/README.md").lines().filter(|line| line.starts_with("| `constant` |")).count();
    for change in ["/| big,/d", "/| small |/d", "/| small |/d; /| big,/p"] {
        let project = ready_for_an_experiment(RIGHT_BENCH);
        assert_eq!(rows(&project), 2);
        shell(&project, &format!("sed -i.old -e '{change}' nets/README.md; git add nets; git commit -qm changed"));
        assert_eq!(rows(&project), if change.ends_with('p') { 2 } else { 1 });
        expect_no_experiment(&project, &EXPERIMENT, "does not list both files of nets/constant.talnet");
    }
    // One file is enough if the list says that there is no other.
    let project = ready_for_an_experiment(RIGHT_BENCH);
    shell(&project, "sed -i.old -e '/| small |/d; s/| big, /| big, the only form, /' nets/README.md; git add nets; git commit -qm changed");
    assert_eq!(rows(&project), 1);
    assert_eq!(project.run("run-net-experiment.sh", &EXPERIMENT, "exit 3").code, Some(4));
    assert_eq!(matches_played(&project), ["net-a1-trial"]);
}

/// The same with the real list and the real settings of a match. The network of
/// attempt 1 has played, but its small file never has.
#[test]
fn the_real_list_knows_both_files_of_attempt_1() {
    let project = Project::new();
    for file in ["nets/README.md", "matches/net-a1-trial.conf"] {
        project.write(file, &fs::read(in_real_project(file)).unwrap());
    }
    let ask = |attempt: u32, sha256: &str| {
        let command = format!("source scripts/play.sh; stop_if_it_has_played {attempt} some.talnet {sha256}; echo new");
        shell(&project, &format!("set -euo pipefail; ({command}) || true"))
    };
    let both_files = |name: &str| {
        let big = in_real_project(&format!("nets/{name}.talnet"));
        let network = Network::from_bytes(&fs::read(&big).unwrap()).unwrap();
        [fingerprint(&big), small_file(&project, &network)]
    };
    for sha256 in both_files("tal-r1-a1") {
        let answer = ask(9, &sha256);
        assert!(answer.contains("this network already played, see matches/net-a1-trial.conf"), "{sha256}: {answer}");
        // An attempt that is carried on finds its own settings, of course.
        assert_eq!(ask(1, &sha256), "new");
    }
    for sha256 in both_files("tal-r2-a2") {
        assert_eq!(ask(2, &sha256), "new");
    }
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

/// Makes up how a match ends. `games` are the results from the side of engine 1
/// (W, D or L), repeated until there are `count` games. The other side crashes in
/// the first `crashes` games that it loses. `score` is the evidence score that the
/// referee prints, if there is one. The players are called as in the first
/// attempt of the experiment; `AS_MADE_UP` gives them their right names.
fn make_up(project: &Project, id: &str, games: &str, count: usize, crashes: usize, score: Option<&str>) {
    let (mut pgn, mut crashes) = (String::new(), crashes);
    let mut totals = [0; 3];
    for (i, result) in games.chars().cycle().take(count).enumerate() {
        let network_is_white = i % 2 == 0;
        let (white, black) =
            if network_is_white { ("Tal-net-a1", "Tal-handtyped") } else { ("Tal-handtyped", "Tal-net-a1") };
        let (column, points) = match (result, network_is_white) {
            ('W', true) => (0, "1-0"),
            ('W', false) => (0, "0-1"),
            ('L', true) => (1, "0-1"),
            ('L', false) => (1, "1-0"),
            _ => (2, "1/2-1/2"),
        };
        totals[column] += 1;
        let crashed = result == 'W' && crashes > 0;
        crashes -= usize::from(crashed);
        let ending = if crashed { "abandoned" } else { "normal" };
        pgn += &format!(
            "[Event \"?\"]\n[Round \"{}\"]\n[White \"{white}\"]\n[Black \"{black}\"]\n\
             [Result \"{points}\"]\n[Termination \"{ending}\"]\n\n1. e4 {{book}} {points}\n\n",
            i / 2 + 1
        );
    }
    let [wins, losses, draws] = totals;
    let mut report = format!("Games: {count}, Wins: {wins}, Losses: {losses}, Draws: {draws}, Points: 0.0 (0.00 %)\n");
    if let Some(score) = score {
        report += &format!("LLR: {score} (0.0%) (-2.94, 2.94) [0.00, 10.00]\n");
    }
    project.write(&format!("tools/{id}.pgn"), pgn.as_bytes());
    project.write(&format!("tools/{id}.txt"), report.as_bytes());
}

/// Makes the stand-in referee end every match in the way that was made up for it.
/// Like the real one, it writes down the names of the players that it was told.
/// A match for which nothing was made up breaks off.
const AS_MADE_UP: &str = r#"
id="$(basename "$(dirname "$state")")"
names=()
for word in "${words[@]}"; do case "$word" in name=*) names+=("${word#name=}") ;; esac; done
[ -f "tools/$id.txt" ] || { echo "nothing was made up for $id"; exit 9; }
sed -e "s/\"Tal-net-a1\"/\"${names[0]}\"/" -e "s/\"Tal-handtyped\"/\"${names[1]}\"/" "tools/$id.pgn" >tools/two-games.pgn
cat "tools/$id.txt"
"#;

/// Stands in for Stockfish: it has the options that the settings of the matches
/// against it use, with the limits of the real one.
const STOCKFISH: &str = "#!/bin/bash\nwhile read -r line; do case \"$line\" in uci) echo 'id name Stockfish'\n\
                         echo 'option name Hash type spin default 16 min 1 max 33554432'\n\
                         echo 'option name Threads type spin default 1 min 1 max 1024'\n\
                         echo 'option name UCI_LimitStrength type check default false'\n\
                         echo 'option name UCI_Elo type spin default 1320 min 1320 max 3190'\n\
                         echo uciok ;; quit) exit ;; esac; done\n";

#[test]
fn every_way_an_attempt_can_end_has_its_own_verdict() {
    struct Case {
        trial: usize,                        // games played, of 20
        test: (&'static str, usize, usize), // results, games played, crashes
        score: Option<&'static str>,
        confirmation: (&'static str, usize), // results, crashes
        code: i32,
        verdict: &'static [&'static str],
        not: &'static str,
    }
    let good = Case {
        trial: 20,
        test: ("WWDL", 300, 0),
        score: Some("2.95"),
        confirmation: ("WWDL", 0),
        code: 3, // the ladder is not finished in this project
        verdict: &["KEPT: ", "(attempt 1 of 2 listed in nets/README.md", "400 of 400 games", "allows the sentence 'training made Tal stronger': the whole 95% interval is above zero.\n"],
        not: "NOT",
    };
    let cases = [
        // The gain has to be clear in the confirmation match, not only in the test.
        Case {
            confirmation: ("WDLWDLWDLWDLWDLWDLWLWLWLW", 0),
            verdict: &["KEPT: ", "Elo +13.9 (95% interval -15.8 to +43.8)", "does NOT allow the sentence"],
            not: "NOT KEPT",
            ..good
        },
        Case {
            confirmation: ("WWDL", 1),
            verdict: &["KEPT: ", "allows the sentence", "But the match was not clean. Find the cause"],
            ..good
        },
        Case { trial: 6, code: 2, verdict: &["STOPPED AFTER TRIAL: "], not: "KEPT", ..good },
        Case { score: Some("-2.94"), code: 0, verdict: &["NOT KEPT: the test said FAIL."], not: "CONFIRMATION", ..good },
        // Running out of games is an answer. Stopping before that is none.
        Case { score: Some("2.93"), test: ("WDL", 4000, 0), code: 0, verdict: &["NOT KEPT: the test said NO DECISION."], not: "CONFIRMATION", ..good },
        Case { score: Some("2.93"), code: 2, verdict: &["NO VERDICT: the test ended after 300 of 4000 games"], not: "KEPT", ..good },
        Case { score: None, code: 2, verdict: &["NO VERDICT: the test ended after 300 of 4000 games"], not: "KEPT", ..good },
        Case { test: ("WWDL", 300, 1), code: 2, verdict: &["HELD: ", "crashes or illegal moves: 1"], not: "KEPT", ..good },
        good,
    ];
    for (number, case) in cases.iter().enumerate() {
        let project = ready_for_an_experiment(RIGHT_BENCH);
        list_attempts(&project, &[(1, "constant", CONSTANT_SHA256), (2, "material", MATERIAL_SHA256)]);
        make_up(&project, "net-a1-trial", "WDL", case.trial, 0, None);
        make_up(&project, "net-a1-sprt", case.test.0, case.test.1, case.test.2, case.score);
        make_up(&project, "net-a1-confirm", case.confirmation.0, 400, case.confirmation.1, None);
        // Asked again after a PASS (the last case), the script says the same and
        // plays nothing more.
        for time in 1..=(if number + 1 == cases.len() { 2 } else { 1 }) {
            let run = project.run("run-net-experiment.sh", &EXPERIMENT, AS_MADE_UP);
            assert_eq!((run.code, run.err.as_str()), (Some(case.code), ""), "case {number}, {time}: {}", run.out);
            let verdict = project.read("results/net-a1-verdict.txt");
            assert!(case.verdict.iter().all(|part| verdict.contains(part)), "case {number}, {time}: {verdict}");
            assert!(!verdict.contains(case.not), "case {number}, {time}: {verdict}");
        }
        let played = matches_played(&project).len();
        let expected = if case.trial < 20 { 1 } else if case.code == 3 { 3 } else { 2 };
        assert_eq!(played, expected, "case {number}");
    }
}

#[test]
fn the_outside_check_uses_the_stockfish_of_the_ladder() {
    let project = ready_for_an_experiment(RIGHT_BENCH);
    project.write_program("tools/bin/stockfish", STOCKFISH.as_bytes());
    make_up(&project, "net-a1-trial", "WDL", 20, 0, None);
    make_up(&project, "net-a1-sprt", "WWDL", 300, 0, Some("2.95"));
    make_up(&project, "net-a1-confirm", "WWDL", 400, 0, None);
    make_up(&project, "net-a1-vs-sf19-elo1320-fast", "WD", 200, 0, None);

    // The last level of the ladder, played with another Stockfish.
    let ladder = "results/v0.1.0-vs-sf19-elo1320-fast";
    project.write(&format!("{ladder}/DONE"), b"");
    project.write(&format!("{ladder}/summary.json"), b"{\"score\": 0.5}");
    let openings = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"; // of an empty file
    let versions = |stockfish: &str| format!("  sha256:     {stockfish}\nopenings:     x sha256 {openings}\n");
    project.write(&format!("{ladder}/versions.txt"), versions(&"0".repeat(64)).as_bytes());
    let run = project.run("run-net-experiment.sh", &EXPERIMENT, AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    assert!(run.out.contains("stockfish is not the one that results/v0.1.0-vs-sf19-elo1320-fast was played with"), "{}", run.out);
    assert!(!project.exists("matches/net-a1-vs-sf1320-fast.conf"));

    // With the same one, the two results are put side by side.
    let sum = fingerprint(&project.root.join("tools/bin/stockfish"));
    project.write(&format!("{ladder}/versions.txt"), versions(&sum).as_bytes());
    let run = project.run("run-net-experiment.sh", &EXPERIMENT, AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let verdict = project.read("results/net-a1-verdict.txt");
    assert!(verdict.contains("OUTSIDE CHECK: scored 0.75 against Stockfish 19 set to 1320 (200 of 200 games); v0.1.0 scored 0.5"), "{verdict}");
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
fn the_slow_match_of_the_ladder_can_be_left_for_later() {
    let project = Project::new();
    let levels = ["1320", "1600", "1800", "2000"];
    for level in levels {
        project.settle(&format!("ladder-sf{level}-fast"), "builds/tal", "", "");
        project.settle(&format!("slow-sf{level}"), "builds/tal", "", "");
    }
    let run = project.run_with(&[("TAL_LADDER_FAST_ONLY", "1")], "run-ladder.sh", &[], "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let mut order: Vec<String> = levels.iter().map(|level| format!("ladder-sf{level}-fast")).collect();
    assert_eq!(matches_played(&project), order);
    assert!(run.out.contains("The slow match at level 2000 is left for later"), "{}", run.out);
    assert!(!run.out.contains("complete"), "{}", run.out);

    // Later, the same script without that plays the slow match and nothing else.
    let run = project.run("run-ladder.sh", &[], "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    order.push("slow-sf2000".to_string());
    assert_eq!(matches_played(&project), order);
}

/// Step 0 of the v0.2 plan: the same program on both sides.
const V0_2_CHECK: &str = "v0.2-step0-selfcheck";

/// A project in which `run-v02-steps.sh` can play, and the names of its steps 1 to
/// 5. Step 0 comes out level, and then every technique passes.
fn ready_for_the_v0_2_steps() -> (Project, [String; 5]) {
    let project = Project::new();
    project.write_program("builds/tal-v0.2-dev", &fs::read(TAL).unwrap());
    project.write("openings/8moves_v3.pgn", b"");
    let check = V0_2_CHECK;
    project.settle(check, "builds/tal", "", "");
    let settings = project.read(&format!("matches/{check}.conf")).replace("ROUNDS=1\n", "ROUNDS=100\n");
    project.write(&format!("matches/{check}.conf"), settings.as_bytes());
    project.commit("matches");

    let steps = ["1-nullmove", "2-lmr", "3-rfp", "4-aspiration", "5-see"].map(|step| format!("v0.2-step{step}"));
    make_up(&project, check, "WDL", 198, 0, None);
    for id in &steps {
        make_up(&project, id, "WWDL", 300, 0, Some("2.95"));
    }
    (project, steps)
}

#[test]
fn the_v0_2_steps_can_stop_early_and_go_on_later() {
    let (project, steps) = ready_for_the_v0_2_steps();
    let check = V0_2_CHECK;

    let run = project.run_with(&[("TAL_V02_LAST_STEP", "two")], "run-v02-steps.sh", &[], AS_MADE_UP);
    assert_eq!(run.code, Some(1), "{}", run.out);
    assert!(run.out.contains("must be a step from 0 to 5, not 'two'"), "{}", run.out);
    assert_eq!(matches_played(&project), [""; 0]);

    let run = project.run_with(&[("TAL_V02_LAST_STEP", "2")], "run-v02-steps.sh", &[], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(matches_played(&project), [check, &steps[0], &steps[1]]);
    assert!(run.out.contains("stopping before step 3."), "{}", run.out);
    // What passed is not final yet, so it is not written down as final.
    assert!(!project.exists("results/v0.2-accepted.txt"));
    assert!(!project.exists(&format!("matches/{}.conf", steps[2])));

    // The plan was amended on 24 December 2026 (matches/README.md): steps 3 to 5
    // are played with the network on both sides, by run-v02-net.sh. This script
    // ends after step 2 even when nothing tells it to, or something tells it to
    // go on.
    for last_step in ["", "3", "5"] {
        let run = project.run_with(&[("TAL_V02_LAST_STEP", last_step)], "run-v02-steps.sh", &[], AS_MADE_UP);
        assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{last_step}: {}", run.out);
        assert_eq!(matches_played(&project), [check, &steps[0], &steps[1]], "{last_step}");
        assert!(run.out.contains("stopping before step 3: steps 3 to 5 are played with the network"), "{last_step}: {}", run.out);
        assert!(!project.exists("results/v0.2-accepted.txt"), "{last_step}");
        for moved in &steps[2..] {
            assert!(!project.exists(&format!("matches/{moved}.conf")), "{last_step}: {moved}");
        }
    }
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

// ---- The search steps on top of the network: `run-v02-net.sh`, and
// `run-evening-queue.sh`, which plays them in one night.
//
// What these tests expect is written down from the plan (matches/README.md, "The
// plan for the search steps on top of the network"), not from the scripts.

/// The program and the network that the plan names, with their fingerprints in
/// the record of the match that kept the network
/// (results/net-a1-sprt/versions.txt).
const PLANNED_BUILD: &str = "builds/tal-p2r1";
const PLANNED_BUILD_SHA256: &str = "75eb144b2c9bccf0035f0477229b4a6c89d7a95577d7917185a6221d3d6de372";
const PLANNED_NETWORK: &str = "nets/tal-r1-a1.talnet";
const PLANNED_NETWORK_SHA256: &str = "4ea51de0d1c4f9ef76fc315e28a54b46328e01e2ca952d8e111ba7f455b940e0";

/// The last match of the v0.1.0 ladder, and the Stockfish and the openings in its
/// versions.txt. The candidate's ladder has to use the same.
const LADDER_MATCH: &str = "v0.1.0-vs-sf19-elo2000-fast";
const STOCKFISH_SHA256: &str = "4f75fb47deaa8a29ddaaae206ab5edc6ebdfa9441e0e0fca3f15b95d9dae1c0f";
const OPENINGS: &str = "openings/8moves_v3.pgn";
const OPENINGS_SHA256: &str = "5835239f88cc2c7511b177c32392a69f3ede21819cf0616f80a7f907cd21d17e";

/// The slow match that the v0.1.0 plan still owes, and the program that has to
/// play it: the one that played the ladder, with its fingerprint from there.
const SLOW_MATCH: &str = "v0.1.0-vs-sf19-elo2000-slow";
const SLOW_BUILD: &str = "builds/tal-v0.1.0";
const SLOW_BUILD_SHA256: &str = "32a1a45c7e8c80e196b2bddb4f7cf4654ac99bffe6de9695a4f030a368854c7b";

const JOIN: &str = "v0.2-net-join";
const JOINED: [&str; 2] = ["UseNullMove", "UseLateMoveReductions"];

/// The settings of the join by the plan: the network on both sides, the two
/// techniques on for engine 1 only, all five switches named on both sides.
const JOIN_SETTINGS: &str = r#"
MATCH_ID=v0.2-net-join
ENGINE1_NAME=Tal-net-with-nullmove-lmr
ENGINE1_CMD=builds/tal-p2r1
ENGINE1_OPTIONS="option.Hash=32 option.EvalFile=nets/tal-r1-a1.talnet option.UseNullMove=true option.UseLateMoveReductions=true option.UseReverseFutility=false option.UseAspiration=false option.UseSee=false"
ENGINE2_NAME=Tal-net-without-nullmove-lmr
ENGINE2_CMD=builds/tal-p2r1
ENGINE2_OPTIONS="option.Hash=32 option.EvalFile=nets/tal-r1-a1.talnet option.UseNullMove=false option.UseLateMoveReductions=false option.UseReverseFutility=false option.UseAspiration=false option.UseSee=false"
TC=8+0.08
ROUNDS=2000
CONCURRENCY=2
SEED=306
BOOK=openings/8moves_v3.pgn
SPRT="elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic"
"#;

struct Step {
    name: &'static str,
    id: &'static str,
    switch: &'static str,
    seed: &'static str,
}

/// The three steps in the plan's order of play: 3, 5, 4.
const STEPS: [Step; 3] = [
    Step { name: "rfp", id: "v0.2-net-step3-rfp", switch: "UseReverseFutility", seed: "303" },
    Step { name: "see", id: "v0.2-net-step5-see", switch: "UseSee", seed: "305" },
    Step { name: "aspiration", id: "v0.2-net-step4-aspiration", switch: "UseAspiration", seed: "304" },
];

/// Every part that `run-v02-net.sh` can play.
const ALL_PARTS: [&str; 6] = ["join", "ladder", "pair", "rfp", "see", "aspiration"];

/// Runs a command for bash in the project's folder. It has to work. Returns what
/// it printed.
fn shell(project: &Project, command: &str) -> String {
    let mut bash = Command::new("bash");
    bash.args(["-c", command]);
    let run = finish(project.at_home(bash), "");
    assert_eq!(run.code, Some(0), "{command}: {}", run.err);
    run.out.trim_end().to_string()
}

/// The fingerprint (sha256) of a file.
fn fingerprint(file: &Path) -> String {
    let mut command = Command::new("shasum");
    command.args(["-a", "256"]).arg(file);
    let run = finish(command, "");
    assert_eq!(run.code, Some(0), "{}", run.err);
    run.out[..64].to_string()
}

/// A project in which `run-v02-net.sh` can play.
///
/// That script plays with one exact program and one exact network only. It knows
/// them by their fingerprints (sha256), which are written in the script. The
/// program is not in git, and neither are Stockfish and the openings, so a test
/// has to make do with stand-ins. The script is not changed for that: a way to
/// give it other fingerprints would be a way around its check in the real
/// project, too. So the script and the records that it reads are the real ones
/// here, byte for byte. Only `shasum` is replaced. It gives each stand-in the
/// fingerprint of the file it stands in for, and every other file its own. That
/// holds for exactly these bytes: as soon as a stand-in changes, it is just
/// another file.
fn ready_for_the_steps() -> Project {
    let project = Project::new();
    project.write_program(PLANNED_BUILD, &fs::read(TAL).unwrap());
    project.write(PLANNED_NETWORK, &constant_network().to_bytes());
    project.write(OPENINGS, b"[Event \"they stand in for the test openings\"]\n");
    project.write_program("tools/bin/stockfish", STOCKFISH.as_bytes());

    let real = shell(&project, "command -v shasum");
    let shasum = format!("#!/bin/bash\n{real} \"$@\" | sed -f tools/fingerprints.sed\nexit \"${{PIPESTATUS[0]}}\"\n");
    project.write_program("tools/bin/shasum", shasum.as_bytes());
    stands_in_for(&project, PLANNED_BUILD, PLANNED_BUILD_SHA256);
    stands_in_for(&project, PLANNED_NETWORK, PLANNED_NETWORK_SHA256);
    stands_in_for(&project, OPENINGS, OPENINGS_SHA256);
    stands_in_for(&project, "tools/bin/stockfish", STOCKFISH_SHA256);

    project.copy_real("results/net-a1-verdict.txt");
    project.copy_real(&format!("results/{LADDER_MATCH}/versions.txt"));
    project.write("matches/README.md", b"the rules\n");
    project.commit("nets");
    project.commit("matches");
    project
}

/// Gives a stand-in the fingerprint of the file that it stands in for.
fn stands_in_for(project: &Project, stand_in: &str, planned: &str) {
    let table = "tools/fingerprints.sed";
    let line = format!("s/^{}/{planned}/\n", fingerprint(&project.root.join(stand_in)));
    project.write(table, (project.read(table) + &line).as_bytes());
}

/// The same with the v0.1.0 ladder as it stands: the project's own settings and
/// results of its fast matches. Its slow match has not been played. The laptop is
/// on its power cable, and the time goes by at once when a script sleeps. The
/// program of the v0.3 steps is not there yet.
fn ready_for_the_evening() -> Project {
    let project = ready_for_the_steps();
    v03_steps::fill_in_the_fingerprint(&project, "");
    // Other bytes than those of the other program, for another fingerprint.
    project.write_program(SLOW_BUILD, b"#!/bin/bash\nexec builds/tal \"$@\"\n");
    stands_in_for(&project, SLOW_BUILD, SLOW_BUILD_SHA256);
    project.write_program("tools/bin/pmset", b"#!/bin/bash\necho \"Now drawing from 'AC Power'\"\n");
    project.write_program("tools/bin/sleep", SLEEP.as_bytes());
    for level in ["1320", "1600", "1800", "2000"] {
        let results = format!("results/v0.1.0-vs-sf19-elo{level}-fast");
        project.copy_real(&format!("matches/ladder-sf{level}-fast.conf"));
        project.copy_real(&format!("matches/slow-sf{level}.conf"));
        project.copy_real(&format!("{results}/match.conf"));
        project.copy_real(&format!("{results}/summary.json"));
        // The marker of a finished match. git does not keep it.
        project.write(&format!("{results}/DONE"), b"");
    }
    project.commit("matches");
    project
}

/// How a made-up sequential test ends.
#[derive(Clone, Copy, Debug)]
enum End {
    Pass,
    Fail,
    /// All 4,000 games are played, and the evidence is not strong either way.
    NoDecision,
    /// The same evidence, but the match is over after 300 of the 4,000 games.
    TooEarly,
    /// The evidence says PASS, but engine 2 crashed in one game.
    Crash,
    /// The evidence says PASS, but engine 1 made an illegal move in one game.
    IllegalMove,
    /// The evidence says PASS, and engine 2 ran out of time in one game.
    LossOnTime,
    /// The evidence says PASS, but the referee counted other results than there
    /// are in the saved games.
    WrongCount,
}

/// Makes up how a sequential test ends, in the words of the real referee.
fn make_up_test(project: &Project, id: &str, end: End) {
    let (games, count, crashes, score) = match end {
        End::Fail => ("LLDW", 300, 0, "-2.95"),
        End::NoDecision => ("WDL", 4000, 0, "1.20"),
        End::TooEarly => ("WDL", 300, 0, "1.20"),
        End::Crash | End::LossOnTime => ("WWDL", 300, 1, "2.95"),
        End::Pass | End::IllegalMove | End::WrongCount => ("WWDL", 300, 0, "2.95"),
    };
    make_up(project, id, games, count, crashes, Some(score));

    let lost_by_engine_1 = "[White \"Tal-handtyped\"]\n[Black \"Tal-net-a1\"]\n[Result \"1-0\"]\n[Termination ";
    let (file, old, new) = match end {
        End::IllegalMove => ("pgn", format!("{lost_by_engine_1}\"normal\""), format!("{lost_by_engine_1}\"illegal move\"")),
        End::LossOnTime => ("pgn", "\"abandoned\"".to_string(), "\"time forfeit\"".to_string()),
        End::WrongCount => ("txt", "Games: 300, Wins: 150".to_string(), "Games: 298, Wins: 148".to_string()),
        _ => return,
    };
    let file = format!("tools/{id}.{file}");
    let text = project.read(&file);
    assert!(text.contains(&old), "{text}");
    project.write(&file, text.replacen(&old, &new, 1).as_bytes());
}

/// The match of the candidate's ladder at this level.
fn candidate_match(level: u32) -> String {
    format!("v0.2c-vs-sf19-elo{level}-fast")
}

/// Makes up how that match ends. It has 200 games.
fn make_up_level(project: &Project, level: u32, wins: usize, draws: usize) {
    make_up_score(project, &candidate_match(level), wins, draws);
}

/// The same for any match of 200 games.
fn make_up_score(project: &Project, id: &str, wins: usize, draws: usize) {
    let games = "W".repeat(wins) + &"D".repeat(draws) + &"L".repeat(200 - wins - draws);
    make_up(project, id, &games, 200, 0, None);
}

/// The settings in the text of a settings file, without the comments.
fn settings_in(text: &str) -> BTreeMap<String, String> {
    let lines = text.lines().filter(|line| !line.starts_with('#')).filter_map(|line| line.split_once('='));
    lines.map(|(name, value)| (name.to_string(), value.trim_matches('"').to_string())).collect()
}

/// The settings that the script wrote for a match.
fn settings_of(project: &Project, conf: &str) -> BTreeMap<String, String> {
    settings_in(&project.read(&format!("matches/{conf}.conf")))
}

/// These settings, but with other values for some.
fn with(mut settings: BTreeMap<String, String>, changes: &[(&str, &str)]) -> BTreeMap<String, String> {
    for (name, value) in changes {
        assert!(settings.insert(name.to_string(), value.to_string()).is_some(), "{name} is new");
    }
    settings
}

/// The options that the plan gives Tal in all of these matches: the network, and
/// each of the five switches by its name, on if it is in the list.
fn options(on: &[&str]) -> String {
    options_with(PLANNED_NETWORK, on)
}

/// The same with another network.
fn options_with(network: &str, on: &[&str]) -> String {
    let mut options = format!("option.Hash=32 option.EvalFile={network}");
    for switch in ["UseNullMove", "UseLateMoveReductions", "UseReverseFutility", "UseAspiration", "UseSee"] {
        options += &format!(" option.{switch}={}", on.contains(&switch));
    }
    options
}

/// The settings of a step by the plan, with these switches on for both sides: all
/// as in the join, but for the technique under test and the seed.
fn step_settings(step: &Step, on: &[&str]) -> BTreeMap<String, String> {
    with(
        settings_in(JOIN_SETTINGS),
        &[
            ("MATCH_ID", step.id),
            ("ENGINE1_NAME", &format!("Tal-net-with-{}", step.name)),
            ("ENGINE1_OPTIONS", &options(&[on, &[step.switch]].concat())),
            ("ENGINE2_NAME", &format!("Tal-net-without-{}", step.name)),
            ("ENGINE2_OPTIONS", &options(on)),
            ("SEED", step.seed),
        ],
    )
}

/// The settings of the candidate's ladder at this level by the plan, with these
/// switches on: those of the v0.1.0 ladder, but for the player and the level.
/// The candidate has the name that the same player had in the join.
fn ladder_settings(level: u32, on: &[&str]) -> BTreeMap<String, String> {
    let name = if on.is_empty() { "Tal-net-without-nullmove-lmr" } else { "Tal-net-with-nullmove-lmr" };
    let v0_1_0 = settings_in(&fs::read_to_string(in_real_project("matches/ladder-sf2000-fast.conf")).unwrap());
    let stockfish = v0_1_0["ENGINE2_OPTIONS"].replace("UCI_Elo=2000", &format!("UCI_Elo={level}"));
    with(
        v0_1_0,
        &[
            ("MATCH_ID", &candidate_match(level)),
            ("ENGINE1_NAME", name),
            ("ENGINE1_CMD", PLANNED_BUILD),
            ("ENGINE1_OPTIONS", &options(on)),
            ("ENGINE2_NAME", &format!("Stockfish19-Elo{level}")),
            ("ENGINE2_OPTIONS", &stockfish),
        ],
    )
}

/// Every file in a folder of the project and in the folders inside it.
fn files_in(project: &Project, folder: &str) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut folders = vec![project.root.join(folder)];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.insert(path.clone(), fs::read(path).unwrap());
            }
        }
    }
    files
}

/// Plays these parts of the plan. That has to work. Returns the log.
fn play_parts(project: &Project, parts: &[&str]) -> String {
    let run = project.run("run-v02-net.sh", parts, AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{parts:?}: {}", run.out);
    run.out
}

/// Asks for these parts of the plan, and checks that no game is played, that no
/// settings are written, and that the log says why.
fn expect_no_part(project: &Project, parts: &[&str], complaint: &str) {
    expect_no_part_with(project, &[], parts, complaint);
}

/// The same, with these variables set in front of the command.
fn expect_no_part_with(project: &Project, variables: &[(&str, &str)], parts: &[&str], complaint: &str) {
    let state = || (matches_played(project), files_in(project, "matches"));
    let before = state();
    let run = project.run_with(variables, "run-v02-net.sh", parts, AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{parts:?}, {complaint}: {}", run.out);
    assert!(run.out.contains(complaint), "{parts:?}, {complaint}: {}", run.out);
    assert!(state() == before, "{parts:?}, {complaint}: it played or wrote settings all the same. {}", run.out);
}

#[test]
fn the_plan_names_the_program_and_the_network_that_were_kept() {
    // The other tests show that run-v02-net.sh plays with these two only. Here
    // they are looked up in the record of the match that kept the network.
    let record = fs::read_to_string(in_real_project("results/net-a1-sprt/versions.txt")).unwrap();
    let build = format!("  sha256:     {PLANNED_BUILD_SHA256}");
    assert_eq!(record.lines().filter(|line| *line == build).count(), 2, "{record}");
    let network = format!("  network 1:  {PLANNED_NETWORK} sha256 {PLANNED_NETWORK_SHA256}");
    assert!(record.lines().any(|line| line == network), "{record}");
    // And the network is still the same file.
    assert_eq!(fingerprint(&in_real_project(PLANNED_NETWORK)), PLANNED_NETWORK_SHA256);
}

#[test]
fn the_join_is_played_as_the_plan_says() {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    // Other work is under way in the project. The script must not commit that.
    project.write("nets/README.md", b"half written\n");
    project.git(&["add", "nets/README.md"]);

    let log = play_parts(&project, &["join"]);
    assert_eq!(matches_played(&project), [JOIN]);
    let result = "the join finished: PASS after 300 of at most 4000 games, crashes or illegal moves: 0, \
                  losses on time: 0, count agrees with referee: True";
    assert_eq!(without_times(&log), [result, "the join is accepted: on for both sides from here on.", "run-v02-net.sh finished: join"]);

    // The settings are the plan's, and they name exactly what plays.
    let conf = format!("matches/{JOIN}.conf");
    let text = project.read(&conf);
    assert_eq!(settings_in(&text), settings_in(JOIN_SETTINGS), "{text}");
    assert!(text.contains(PLANNED_BUILD_SHA256) && text.contains(PLANNED_NETWORK_SHA256), "{text}");
    // They were in git before the first game, saved on their own.
    let versions = project.read(&format!("results/{JOIN}/versions.txt"));
    let commit = versions.lines().find_map(|line| line.strip_prefix(&format!("settings:     {conf} at git commit ")));
    let commit = commit.unwrap_or_else(|| panic!("{versions}"));
    assert_eq!(shell(&project, &format!("git show --format= --name-only {commit}")), conf);
    assert_eq!(shell(&project, &format!("git show {commit}:{conf}")), text.trim_end());

    // The referee was told the same. Each side has its own copy of the network.
    let call = &project.referee_calls()[0];
    let program = format!("cmd={}", project.root.join(PLANNED_BUILD).display());
    let engine = |number: u32, name: &str, on: &[&str]| {
        let options = options(on).replace(PLANNED_NETWORK, &format!("results/{JOIN}/network-{number}.talnet"));
        format!("-engine\n{program}\nname={name}\n{}", options.replace(' ', "\n"))
    };
    for told in [
        &engine(1, "Tal-net-with-nullmove-lmr", &JOINED),
        &engine(2, "Tal-net-without-nullmove-lmr", &[]),
        "-each\ntc=8+0.08\nproto=uci",
        "-srand\n306\n-rounds\n2000\n-repeat\n-sprt\nelo0=0\nelo1=20\nalpha=0.05\nbeta=0.05\nmodel=logistic\n-concurrency\n2",
    ] {
        assert!(call.join("\n").contains(&format!("\n{told}\n")), "{told}\nis not in\n{call:#?}");
    }
    // And in both "games" both engines used the network.
    let used = project.evaluations_used();
    assert_eq!(used.len(), 4, "{used:?}");
    for (index, evaluation) in used.iter().enumerate() {
        let copy = format!("static evaluation (network results/{JOIN}/network-{}.talnet, checksum ", index % 2 + 1);
        assert!(evaluation.starts_with(&copy), "{used:?}");
    }
}

/// Plays a join that ends in this way. Then checks what the plan says about a
/// join without a clean pass: none of the steps is played, and the candidate for
/// the ladder is the network alone.
fn expect_nothing_from_the_join(end: End, verdict: &str, log: [&str; 2]) {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, end);
    make_up_level(&project, 2200, 100, 0);
    assert_eq!(without_times(&play_parts(&project, &["join"]))[..2], log, "{end:?}");
    for step in &STEPS {
        expect_no_part(&project, &[step.name], &format!("The join did not pass (it says: {verdict})"));
    }
    play_parts(&project, &["ladder"]);
    assert_eq!(settings_of(&project, "v0.2c-ladder-sf2200-fast"), ladder_settings(2200, &[]), "{end:?}");
    assert_eq!(matches_played(&project), [JOIN, &candidate_match(2200)], "{end:?}");
}

#[test]
fn without_a_pass_of_the_join_no_step_is_played() {
    let off = "the join is not accepted and stays off.";
    let clean = "crashes or illegal moves: 0, losses on time: 0, count agrees with referee: True";
    let result = format!("the join finished: FAIL after 300 of at most 4000 games, {clean}");
    expect_nothing_from_the_join(End::Fail, "FAIL", [&result, off]);
    let result = format!("the join finished: NO DECISION after 4000 of at most 4000 games, {clean}");
    expect_nothing_from_the_join(End::NoDecision, "NO DECISION", [&result, off]);
}

#[test]
fn a_pass_that_was_not_clean_is_held_and_switches_nothing_on() {
    // A crash or an illegal move, by either side. The log says by which.
    let held = "the join passed on the evidence score but is HELD, not accepted: there was a crash or an illegal move. Needs a look.";
    for (end, engine) in [(End::Crash, "Tal-net-without-nullmove-lmr"), (End::IllegalMove, "Tal-net-with-nullmove-lmr")] {
        let result = format!(
            "the join finished: HELD (crash or illegal move) after 300 of at most 4000 games, \
             crashes or illegal moves: 1 (1 by {engine}), losses on time: 0, count agrees with referee: True"
        );
        expect_nothing_from_the_join(end, "HELD (crash or illegal move)", [&result, held]);
    }
}

#[test]
fn a_pass_with_a_count_that_does_not_agree_waits_until_somebody_has_looked() {
    // The plan does not say what such a pass is worth. So nobody knows whether
    // the candidate has the two techniques, and no part that depends on it is
    // played: neither the ladder nor the steps.
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::WrongCount);
    make_up_level(&project, 2200, 100, 0);
    let expected = [
        "the join finished: HELD (count of games disagrees) after 300 of at most 4000 games, \
         crashes or illegal moves: 0, losses on time: 0, count agrees with referee: False",
        "the join passed on the evidence score but is HELD, neither accepted nor off: \
         our count of the games does not agree with the referee's. Needs a look.",
    ];
    assert_eq!(without_times(&play_parts(&project, &["join"]))[..2], expected);
    expect_no_part(&project, &["ladder"], "The join says: HELD (count of games disagrees). Until somebody has looked at that match,");
    for step in &STEPS {
        expect_no_part(&project, &[step.name], "The join did not pass (it says: HELD (count of games disagrees))");
    }

    // The same in a step holds up the steps after it.
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    make_up_test(&project, STEPS[0].id, End::WrongCount);
    play_parts(&project, &["join", "rfp"]);
    for part in ["see", "aspiration"] {
        let complaint = format!(
            "Step 3 (rfp) comes before '{part}' in the plan, and it says: HELD (count of games disagrees). \
             Until somebody has looked at that match, nobody knows whether UseReverseFutility is on in '{part}'."
        );
        expect_no_part(&project, &[part], &complaint);
    }
}

#[test]
fn the_steps_are_played_in_the_order_of_the_plan() {
    let project = ready_for_the_steps();
    for id in [JOIN, STEPS[0].id, STEPS[1].id, STEPS[2].id] {
        make_up_test(&project, id, End::Pass);
    }
    make_up_level(&project, 2200, 100, 0);
    make_up_score(&project, PAIR, 100, 0);

    // The join comes first, and then step 3, step 5 and step 4.
    for part in ["ladder", "rfp", "see", "aspiration"] {
        expect_no_part(&project, &[part], "The join has no result yet");
    }
    play_parts(&project, &["join"]);
    expect_no_part(&project, &["see"], "Step 3 (rfp) comes before 'see' in the plan and has no result yet");
    expect_no_part(&project, &["aspiration"], "Step 3 (rfp) comes before 'aspiration' in the plan and has no result yet");
    let log = play_parts(&project, &["rfp"]);
    assert!(log.contains("step 3 (rfp) finished: PASS after 300 of at most 4000 games"), "{log}");
    expect_no_part(&project, &["aspiration"], "Step 5 (see) comes before 'aspiration' in the plan and has no result yet");
    play_parts(&project, &["see", "aspiration"]);
    assert_eq!(matches_played(&project), [JOIN, STEPS[0].id, STEPS[1].id, STEPS[2].id]);

    // Everything passed, so it is all on for both sides in the steps after it.
    let mut on = JOINED.to_vec();
    for step in &STEPS {
        assert_eq!(settings_of(&project, step.id), step_settings(step, &on));
        on.push(step.switch);
    }

    // Asked for everything again, the script plays what is missing. After that
    // it plays nothing, changes nothing and gives the same answers.
    let first = play_parts(&project, &ALL_PARTS);
    let state = || {
        let git = shell(&project, "git rev-parse HEAD && git status --short");
        (matches_played(&project), git, files_in(&project, "matches"), files_in(&project, "results"))
    };
    let before = state();
    assert_eq!(before.0.len(), 6);
    let second = play_parts(&project, &ALL_PARTS);
    assert_eq!(without_times(&second), without_times(&first));
    assert!(state() == before, "the second run changed something");
}

#[test]
fn a_step_that_did_not_pass_stays_off_for_the_later_ones() {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    play_parts(&project, &["join"]);
    project.git(&["tag", "joined"]);

    for (rfp, see, later) in [
        // A loss on time is an ordinary loss, and does not spoil a pass.
        (End::NoDecision, End::LossOnTime, &["UseNullMove", "UseLateMoveReductions", "UseSee"][..]),
        (End::Crash, End::Fail, &JOINED),
    ] {
        for (step, end) in STEPS.iter().zip([rfp, see, End::Fail]) {
            make_up_test(&project, step.id, end);
        }
        let log = play_parts(&project, &["rfp", "see", "aspiration"]);
        for (step, on) in STEPS.iter().zip([&JOINED[..], &JOINED, later]) {
            assert_eq!(settings_of(&project, step.id), step_settings(step, on), "{rfp:?}, {see:?}: {log}");
        }
        assert_eq!(log.contains("step 3 (rfp) passed on the evidence score but is HELD, not accepted"), matches!(rfp, End::Crash), "{log}");
        assert_eq!(log.contains("losses on time: 1"), matches!(see, End::LossOnTime), "{log}");

        // Back to the moment after the join.
        project.git(&["reset", "-q", "--hard", "joined"]);
        for step in &STEPS {
            fs::remove_dir_all(project.root.join("results").join(step.id)).unwrap();
        }
    }
}

#[test]
fn the_candidates_ladder_goes_up_only_after_more_than_70_percent() {
    // 140.5 points from 200 games are more than 70%, and 140 points are not.
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    make_up_test(&project, STEPS[0].id, End::Pass);
    make_up_level(&project, 2200, 140, 1);
    make_up_level(&project, 2400, 130, 20);
    // The candidate has the joined techniques on and nothing else, even if a
    // step has passed by then.
    let log = play_parts(&project, &["join", "rfp", "ladder"]);
    assert_eq!(matches_played(&project)[2..], [candidate_match(2200), candidate_match(2400)]);
    for level in [2200, 2400] {
        assert_eq!(settings_of(&project, &format!("v0.2c-ladder-sf{level}-fast")), ladder_settings(level, &JOINED));
    }
    let clean = "in 200 games, crashes or illegal moves: 0, losses on time: 0, count agrees with referee: True";
    let expected: [&str; 4] = [
        &format!("candidate's ladder, level 2200 finished: scored 0.7025 {clean}"),
        &format!("candidate's ladder, level 2400 finished: scored 0.7 {clean}"),
        "Score is not above 0.70, so the candidate's ladder stops at 2400.",
        "run-v02-net.sh finished: join rfp ladder",
    ];
    assert!(without_times(&log).ends_with(&expected), "{log}");

    // It cannot go up for ever. (The join failed here, so the network plays alone.)
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Fail);
    let levels = [2200, 2400, 2600, 2800, 3000];
    for level in levels {
        make_up_level(&project, level, 180, 10);
    }
    let log = play_parts(&project, &["join", "ladder"]);
    assert_eq!(matches_played(&project)[1..], levels.map(candidate_match));
    for level in levels {
        assert_eq!(settings_of(&project, &format!("v0.2c-ladder-sf{level}-fast")), ladder_settings(level, &[]));
    }
    assert!(log.contains("The ladder ends at 3000: the plan has no higher level."), "{log}");
}

#[test]
fn the_candidates_ladder_needs_the_stockfish_and_the_openings_of_the_v0_1_0_ladder() {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    make_up_level(&project, 2200, 100, 0);
    play_parts(&project, &["join"]);

    let record = format!("results/{LADDER_MATCH}/versions.txt");
    let another = format!("is not the one that results/{LADDER_MATCH} was played with");
    for (file, change, complaint) in [
        ("tools/bin/stockfish", "echo '# another version' >>", format!("tools/bin/stockfish {another}")),
        (OPENINGS, "echo >>", format!("{OPENINGS} {another}")),
        (OPENINGS, "rm", format!("Not found: {OPENINGS}")),
        (&record, "rm", format!("Not found: {record}")),
    ] {
        shell(&project, &format!("cp -p {file} tools/saved && {change} {file}"));
        expect_no_part(&project, &["ladder"], &complaint);
        expect_no_part(&project, &["check"], &complaint);
        shell(&project, &format!("mv tools/saved {file}"));
    }

    // No Stockfish at all, not even the one of whoever runs the tests.
    shell(&project, "mv tools/bin/stockfish tools/saved");
    let path = std::env::var_os("PATH").unwrap();
    let elsewhere = std::env::split_paths(&path).filter(|folder| !folder.join("stockfish").exists());
    let path = std::env::join_paths([project.root.join("tools/bin")].into_iter().chain(elsewhere)).unwrap();
    expect_no_part_with(&project, &[("PATH", path.to_str().unwrap())], &["ladder"], "Not found: the program stockfish");
    shell(&project, "mv tools/saved tools/bin/stockfish");

    // With everything as it was, it is played.
    play_parts(&project, &["ladder"]);
    assert_eq!(matches_played(&project), [JOIN, &candidate_match(2200)]);
}

/// Changes how this engine (1 or 2) loses in a made-up match: the first `count` of
/// the games that it lost now end with "time forfeit", "abandoned" (it crashed) or
/// "illegal move".
fn lose_by(project: &Project, id: &str, engine: usize, ending: &str, count: usize) {
    let (file, name) = (format!("tools/{id}.pgn"), ["Tal-net-a1", "Tal-handtyped"][engine - 1]);
    let (mut text, mut left) = (String::new(), count);
    for game in project.read(&file).split("[Event ").skip(1) {
        let lost = [("White", "0-1"), ("Black", "1-0")].iter().any(|(colour, result)| {
            game.contains(&format!("[{colour} \"{name}\"]")) && game.contains(&format!("[Result \"{result}\"]"))
        });
        let change = lost && left > 0 && game.contains("\"normal\"");
        left -= usize::from(change);
        text += "[Event ";
        text += &if change { game.replace("\"normal\"", &format!("\"{ending}\"")) } else { game.to_string() };
    }
    assert_eq!(left, 0, "{id}: engine {engine} does not lose so many games");
    project.write(&file, text.as_bytes());
}

/// Checks that the settings of this match were in git before its first game: the
/// match has written down their file, and the commit that it started from.
fn expect_saved_before_the_match(project: &Project, id: &str) {
    let versions = project.read(&format!("results/{id}/versions.txt"));
    let line = versions.lines().find_map(|line| line.strip_prefix("settings:     "));
    let (conf, commit) = line.and_then(|line| line.split_once(" at git commit ")).unwrap_or_else(|| panic!("{id}: {versions}"));
    let saved = shell(project, &format!("git show {commit}:{conf}"));
    assert!(saved.contains(&format!("MATCH_ID={id}\n")), "{saved}");
    assert_eq!(saved, project.read(conf).trim_end());
    assert_eq!(saved, project.read(&format!("results/{id}/match.conf")).trim_end());
}

/// A project in which the join has been played and ended in this way.
fn after_the_join(end: End) -> Project {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, end);
    play_parts(&project, &["join"]);
    project
}

/// Nothing went wrong in a match, in the words of the log.
const CLEAN: &str = "crashes or illegal moves: 0, losses on time: 0, count agrees with referee: True";

/// In a match against Stockfish, Stockfish is engine 2. If it loses more than 4
/// games on time, the match is disturbed: its score decides nothing. The match is
/// played once more, and that score decides, whatever it is.
#[test]
fn after_a_disturbed_match_the_replay_decides() {
    let joined = after_the_join(End::Pass);
    let id = &candidate_match(2200);
    let replay = &format!("{id}-replay");
    // The first match says "go up" and the replay says "stop", and the other way
    // round.
    for (first, second, goes_up) in [(180, 100, false), (100, 180, true)] {
        let project = joined.copy();
        make_up_level(&project, 2200, first, 0);
        lose_by(&project, id, 2, "time forfeit", 5);
        make_up_score(&project, replay, second, 0);
        make_up_level(&project, 2400, 60, 0);
        let log = play_parts(&project, &["ladder"]);

        let mut played = vec![JOIN.to_string(), id.clone(), replay.clone()];
        let first = first as f64 / 200.0;
        let mut expected = vec![
            format!(
                "candidate's ladder, level 2200 finished: scored {first} in 200 games, crashes or illegal moves: 0, \
                 losses on time: 5 (5 by Stockfish19-Elo2200), count agrees with referee: True"
            ),
            format!(
                "DISTURBED: {id}. Stockfish lost 5 games on time (more than 4). By the plan its score of {first} decides \
                 nothing. The match is played once more, with the same settings and seed, as {replay}. That one counts, \
                 whatever its score."
            ),
            format!("candidate's ladder, level 2200, replay finished: scored {} in 200 games, {CLEAN}", second as f64 / 200.0),
        ];
        let mut last = 2200;
        if goes_up {
            played.push(candidate_match(2400));
            expected.push(format!("candidate's ladder, level 2400 finished: scored 0.3 in 200 games, {CLEAN}"));
            last = 2400;
        }
        expected.push(format!("Score is not above 0.70, so the candidate's ladder stops at {last}."));
        expected.push("run-v02-net.sh finished: ladder".to_string());
        assert_eq!(matches_played(&project), played);
        assert_eq!(without_times(&log), expected);

        // The replay is the same match, but for its name. Its own settings say
        // what it is, and they were saved before its first game.
        let conf = "v0.2c-ladder-sf2200-fast-replay";
        assert_eq!(settings_of(&project, conf), with(ladder_settings(2200, &JOINED), &[("MATCH_ID", replay)]));
        let text = project.read(&format!("matches/{conf}.conf"));
        let header = format!(
            "# REPLAY of {id} (matches/v0.2c-ladder-sf2200-fast.conf).\n\
             # Same engines, options, time, seed and openings. Only the name differs.\n\
             # Why: that match was disturbed. Stockfish lost 5 games on time (more than 4).\n"
        );
        assert!(text.starts_with(&header) && text.contains(PLANNED_BUILD_SHA256) && text.contains(PLANNED_NETWORK_SHA256), "{text}");
        expect_saved_before_the_match(&project, replay);
        let seed = |call: &Vec<String>| call.join("\n").split("-srand\n").nth(1).unwrap().lines().next().unwrap().to_string();
        assert_eq!(project.referee_calls()[1..3].iter().map(seed).collect::<Vec<_>>(), ["20261224"; 2]);

        // Asked again, it plays nothing and says the same.
        assert_eq!(without_times(&play_parts(&project, &["ladder"])), without_times(&log));
        assert_eq!(matches_played(&project), played);
    }
}

#[test]
fn only_what_goes_wrong_with_stockfish_makes_a_match_disturbed() {
    let joined = after_the_join(End::Pass);
    let id = &candidate_match(2200);
    let replay = &format!("{id}-replay");
    let (tal, stockfish) = (1, 2);
    for (problems, reason) in [
        // Up to 4 losses on time are what Stockfish does on a quiet laptop.
        (&[(stockfish, "time forfeit", 4)][..], None),
        (&[(stockfish, "time forfeit", 5)], Some("Stockfish lost 5 games on time (more than 4).")),
        (&[(stockfish, "abandoned", 1)], Some("Stockfish crashed or made an illegal move (1 in all).")),
        (&[(stockfish, "illegal move", 1)], Some("Stockfish crashed or made an illegal move (1 in all).")),
        // What Tal does wrong is Tal's loss, however often it happens.
        (&[(tal, "time forfeit", 30), (stockfish, "time forfeit", 4)], None),
        (&[(tal, "abandoned", 2), (tal, "illegal move", 1)], None),
    ] {
        let project = joined.copy();
        make_up_level(&project, 2200, 100, 0);
        for (engine, ending, count) in problems {
            lose_by(&project, id, *engine, ending, *count);
        }
        make_up_score(&project, replay, 100, 0);
        let log = play_parts(&project, &["ladder"]);
        assert_eq!(log.contains("DISTURBED"), reason.is_some(), "{problems:?}: {log}");
        assert!(log.contains(&format!("DISTURBED: {id}. {}", reason.unwrap_or_default())) || reason.is_none(), "{log}");
        let expected = if reason.is_some() { vec![JOIN, id, replay] } else { vec![JOIN, id] };
        assert_eq!(matches_played(&project), expected, "{problems:?}: {log}");
        // A crash or an illegal move by Tal is a loss like any other. The log says
        // so in plain words, besides who it was.
        let by_tal: usize = problems.iter().filter(|(engine, ending, _)| *engine == tal && *ending != "time forfeit").map(|p| p.2).sum();
        let plainly = format!(
            "Crashes or illegal moves by Tal in {id}: {by_tal}. By the plan each of them is a loss, as the referee scored it, \
             and the match counts."
        );
        let about_tal = without_times(&log).into_iter().filter(|line| line.starts_with("Crashes or illegal moves by Tal"));
        let expected = if by_tal > 0 { vec![plainly] } else { vec![] };
        assert_eq!(about_tal.collect::<Vec<_>>(), expected, "{problems:?}: {log}");
        assert!(by_tal == 0 || log.contains("crashes or illegal moves: 3 (3 by Tal-net-with-nullmove-lmr)"), "{log}");
    }
}

#[test]
fn a_replay_that_is_disturbed_too_stops_until_the_cause_is_found() {
    let project = after_the_join(End::Pass);
    let id = &candidate_match(2200);
    let replay = &format!("{id}-replay");
    make_up_level(&project, 2200, 180, 0);
    lose_by(&project, id, 2, "abandoned", 1);
    make_up_score(&project, replay, 180, 0);
    lose_by(&project, replay, 2, "time forfeit", 9);
    make_up_level(&project, 2400, 100, 0);

    // It does not go up, does not play a third time, and says so with the exit
    // code for a reason not to go on. Asked again, it is the same.
    let both = format!("{id} was disturbed, and so was its replay. Neither decides anything, and the cause has to be found.");
    for _ in 0..2 {
        let run = project.run("run-v02-net.sh", &["ladder"], AS_MADE_UP);
        assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
        let too = format!(
            "DISTURBED: {replay} too. Stockfish lost 9 games on time (more than 4). By the plan its score of 0.9 decides nothing either."
        );
        assert!(without_times(&run.out).ends_with(&[&too, &format!("Stopping: {both}")]), "{}", run.out);
        assert_eq!(matches_played(&project), [JOIN, id, replay]);
    }
    // And what needs a result at this level has to wait.
    expect_no_part(&project, &["pair"], &format!("the ladder has no result at 2200 yet: {both}"));

    // A replay that is not complete decides nothing either.
    let project = after_the_join(End::Pass);
    make_up_level(&project, 2200, 180, 0);
    lose_by(&project, id, 2, "abandoned", 1);
    make_up(&project, replay, "WWWD", 150, 0, None);
    let run = project.run("run-v02-net.sh", &["ladder"], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    assert!(run.out.contains(&format!("Stopping: not all games of {replay} were played")), "{}", run.out);
    expect_no_part(&project, &["pair"], &format!("the ladder has no result at 2200 yet: not all games of {replay} were played"));
}

/// The match of the plan's "pair at 2200", and its settings: the network alone
/// plays the candidate's match at 2200. It has the name that the same player had
/// in the join.
const PAIR: &str = "net-a1-vs-sf19-elo2200-fast";
const PAIR_CONF: &str = "net-a1-vs-sf2200-fast";

fn pair_settings() -> BTreeMap<String, String> {
    with(
        ladder_settings(2200, &JOINED),
        &[("MATCH_ID", PAIR), ("ENGINE1_NAME", "Tal-net-without-nullmove-lmr"), ("ENGINE1_OPTIONS", &options(&[]))],
    )
}

#[test]
fn the_pair_at_2200_differs_from_the_ladder_only_in_the_two_techniques() {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    let (id, replay) = (&candidate_match(2200), &format!("{}-replay", candidate_match(2200)));
    make_up_level(&project, 2200, 180, 0);
    lose_by(&project, id, 2, "time forfeit", 5);
    make_up_score(&project, replay, 120, 0);
    make_up_score(&project, PAIR, 90, 0);

    // It is played after the join and after the ladder.
    expect_no_part(&project, &["pair"], "The join has no result yet, so the candidate is not known.");
    play_parts(&project, &["join"]);
    expect_no_part(&project, &["pair"], &format!("the ladder has no result at 2200 yet: {id} has not been played to the end."));
    play_parts(&project, &["ladder"]);

    // With another Stockfish it would not be the same match.
    shell(&project, "cp -p tools/bin/stockfish tools/saved; echo '# another version' >>tools/bin/stockfish");
    expect_no_part(&project, &["pair"], &format!("tools/bin/stockfish is not the one that results/{replay} was played with"));
    shell(&project, "mv tools/saved tools/bin/stockfish");

    // The ladder's match at 2200 was disturbed, so its replay is the one that the
    // pair belongs to.
    let log = play_parts(&project, &["pair"]);
    assert_eq!(matches_played(&project), [JOIN, id, replay, PAIR]);
    let expected = [
        &format!("the pair at 2200 (the network alone) finished: scored 0.45 in 200 games, {CLEAN}"),
        "At 2200, the two results that differ only in the two joined techniques: \
         Tal-net-with-nullmove-lmr scored 0.6 in 200 games, Elo +70.4 (95% interval +22.3 to +121.4); \
         Tal-net-without-nullmove-lmr scored 0.45 in 200 games, Elo -34.9 (95% interval -84.3 to +13.2). \
         Nothing is claimed beyond these intervals.",
        "run-v02-net.sh finished: pair",
    ];
    assert_eq!(without_times(&log), expected);
    assert_eq!(settings_of(&project, PAIR_CONF), pair_settings());
    expect_saved_before_the_match(&project, PAIR);

    // Line by line, without the comments, only these three are different.
    let lines = |conf: &str| -> Vec<String> {
        let text = project.read(&format!("matches/{conf}.conf"));
        text.lines().filter(|line| !line.starts_with('#')).map(String::from).collect()
    };
    let (ladder, pair) = (lines("v0.2c-ladder-sf2200-fast"), lines(PAIR_CONF));
    assert_eq!(ladder.len(), pair.len());
    let different: Vec<_> = ladder.iter().zip(&pair).filter(|(a, b)| a != b).map(|(a, _)| a.split_once('=').unwrap().0).collect();
    assert_eq!(different, ["MATCH_ID", "ENGINE1_NAME", "ENGINE1_OPTIONS"]);

    // Asked again, it plays nothing and says the same.
    assert_eq!(without_times(&play_parts(&project, &["pair"])), without_times(&log));
    assert_eq!(matches_played(&project).len(), 4);
}

#[test]
fn a_disturbed_pair_is_played_once_more() {
    // The ladder goes up, and its next match breaks off. The pair needs only the
    // result at 2200.
    let project = after_the_join(End::Pass);
    make_up_level(&project, 2200, 180, 0);
    assert_eq!(project.run("run-v02-net.sh", &["ladder"], AS_MADE_UP).code, Some(4));
    let record = format!("results/{}/match.conf", candidate_match(2200));

    // The result at 2200 has to be the candidate's, with the techniques on.
    let right = project.read(&record);
    project.write(&record, right.replace("UseNullMove=true", "UseNullMove=false").as_bytes());
    expect_no_part(&project, &["pair"], "was not played with the settings that the plan gives the candidate now");
    project.write(&record, right.as_bytes());
    // And it has to be the planned network's.
    let record = format!("results/{}/versions.txt", candidate_match(2200));
    let right = project.read(&record);
    project.write(&record, right.replace(PLANNED_NETWORK_SHA256, MATERIAL_SHA256).as_bytes());
    expect_no_part(&project, &["pair"], &format!("by {record}, {} was not played by builds/tal-p2r1", candidate_match(2200)));
    project.write(&record, right.as_bytes());

    let replay = &format!("{PAIR}-replay");
    make_up_score(&project, PAIR, 180, 0);
    lose_by(&project, PAIR, 2, "time forfeit", 5);
    make_up_score(&project, replay, 60, 0);
    let twice = project.copy();
    let log = play_parts(&project, &["pair"]);
    assert_eq!(matches_played(&project), [JOIN, &candidate_match(2200), &candidate_match(2400), PAIR, replay]);
    assert!(log.contains(&format!("DISTURBED: {PAIR}. Stockfish lost 5 games on time")), "{log}");
    assert!(log.contains("Tal-net-without-nullmove-lmr scored 0.3 in 200 games"), "{log}");
    assert_eq!(settings_of(&project, &format!("{PAIR_CONF}-replay")), with(pair_settings(), &[("MATCH_ID", replay)]));

    // If the replay is disturbed too, there is no result to put beside the
    // ladder's.
    lose_by(&twice, replay, 2, "abandoned", 1);
    let run = twice.run("run-v02-net.sh", &["pair"], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    let both = format!("Stopping: {PAIR} was disturbed, and so was its replay. Neither decides anything, and the cause has to be found.");
    assert_eq!(without_times(&run.out).last(), Some(&both.as_str()), "{}", run.out);
}

/// If the join did not pass, the candidate is the network alone. Then the match of
/// the ladder at 2200 is the one that the pair would be.
#[test]
fn without_a_pass_of_the_join_there_is_no_pair() {
    for (end, verdict) in [(End::Fail, "FAIL"), (End::NoDecision, "NO DECISION"), (End::Crash, "HELD (crash or illegal move)")] {
        let project = after_the_join(end);
        let before = files_in(&project, "matches");
        let log = play_parts(&project, &["pair"]);
        let why = format!(
            "The pair at 2200 is not played: the join did not pass (it says: {verdict}). So the candidate is the network alone, \
             and the ladder's own match at 2200 is that match."
        );
        assert_eq!(without_times(&log), [why.as_str(), "run-v02-net.sh finished: pair"]);
        assert_eq!(matches_played(&project), [JOIN]);
        assert!(files_in(&project, "matches") == before, "{end:?}: it wrote settings all the same");
    }
    // But a join that has no result yet stops the pair as it stops the ladder.
    for (end, says) in [(End::WrongCount, "HELD (count of games disagrees)"), (End::TooEarly, "ENDED TOO EARLY")] {
        let project = ready_for_the_steps();
        make_up_test(&project, JOIN, end);
        project.run("run-v02-net.sh", &["join"], AS_MADE_UP);
        assert_eq!(matches_played(&project), [JOIN]);
        expect_no_part(&project, &["pair"], &format!("The join says: {says}. Until somebody has looked at that match,"));
    }
}

/// The settings that the script writes for the join, the ladder and the three
/// steps are, byte for byte, those that were reviewed on 24 December 2026, before
/// any of these matches. The script of commit 80b88c1 wrote them then, and these
/// are the fingerprints of its files. If this test fails, somebody has changed
/// what these matches play or what their settings say.
#[test]
fn the_settings_are_byte_for_byte_the_reviewed_ones() {
    let expect = |project: &Project, files: &[(&str, &str)]| {
        for (name, reviewed) in files {
            let conf = format!("matches/{name}.conf");
            assert_eq!(fingerprint(&project.root.join(&conf)), *reviewed, "{conf}:\n{}", project.read(&conf));
        }
    };
    let play_all_levels = |project: &Project| {
        for level in [2200, 2400, 2600, 2800, 3000] {
            make_up_level(project, level, 150, 0);
        }
        play_parts(project, &["ladder"]);
    };
    let join = ("v0.2-net-join", "96c56e06d6d3c489be1e9de284bbd528c2f168e98d62d251b0eb462fc4a6ffe4");
    let step_3 = ("v0.2-net-step3-rfp", "ce17aaf99cf6b938cc340456969cf09282103689c117307ac4a6d2938766a438");

    // Everything passes, and the ladder goes to the end.
    let project = after_the_join(End::Pass);
    let other = project.copy();
    play_all_levels(&project);
    for step in &STEPS {
        make_up_test(&project, step.id, End::Pass);
    }
    play_parts(&project, &["rfp", "see", "aspiration"]);
    expect(
        &project,
        &[
            join,
            ("v0.2c-ladder-sf2200-fast", "a078af4a41269aff394688c3a025efadaa5525625b388ad9447b4640ae27b0c9"),
            ("v0.2c-ladder-sf2400-fast", "6f79239b9eb3ed9dcd0dbc1a87b1427e6a893e76e823d7f5c8c61afadfccba21"),
            ("v0.2c-ladder-sf2600-fast", "46178e8574e9143395924d94e75e99ad4ed6378634df68b0387f67a60ec20506"),
            ("v0.2c-ladder-sf2800-fast", "76a276127a73e63d724c2fb39f892155bfd01ba4ae3acde2b803977f71611bca"),
            ("v0.2c-ladder-sf3000-fast", "32949ee59f3fea7264a32ee01b4c528dd1906c484ec3eaa1ffa85131e396c689"),
            step_3,
            ("v0.2-net-step5-see", "e43b6686d965676a6d05c605e26a71a473320bb0183d263111305b5320080abb"),
            ("v0.2-net-step4-aspiration", "397007b9f890799ef81b1d786cf65e3d78cbfed9a086e0161164c91186f55703"),
        ],
    );

    // Step 3 fails, and step 5 passes.
    for (step, end) in STEPS.iter().zip([End::Fail, End::Pass, End::Fail]) {
        make_up_test(&other, step.id, end);
    }
    play_parts(&other, &["rfp", "see", "aspiration"]);
    expect(
        &other,
        &[
            step_3,
            ("v0.2-net-step5-see", "b70e228251ffe50aabd39583de2b563808d65890c505c14fc2256cb74b539141"),
            ("v0.2-net-step4-aspiration", "f6a069864094b2b01b5430c5000aef193e5548923ae843aafcbd855338ce04b4"),
        ],
    );

    // The join fails, so the ladder is that of the network alone.
    let project = after_the_join(End::Fail);
    play_all_levels(&project);
    expect(
        &project,
        &[
            join,
            ("v0.2c-ladder-sf2200-fast", "e806bb53ed65518515d6a71b9349ac425d32d3431bb27f9cdfbd278e1f76328f"),
            ("v0.2c-ladder-sf2400-fast", "b028fcc136ffcb32148d7f12414ad98ad44c907e7e32af8672ebaeb50ccfbe09"),
            ("v0.2c-ladder-sf2600-fast", "0306395636b9b7ecbcade4bcec06d7ed1a03d9578b52a2092b83429d2ec02432"),
            ("v0.2c-ladder-sf2800-fast", "0a484de3e057ab17b6fca5fb7a106fcf7ef097aa6611d71d7f23f07d061a8cfd"),
            ("v0.2c-ladder-sf3000-fast", "6784246fa73a88395f1762b10e356c3fbd46c04a56cac553ab48501b9d0c29d1"),
        ],
    );
}

#[test]
fn settings_that_are_not_the_plans_are_refused() {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    make_up_test(&project, STEPS[0].id, End::Pass);
    play_parts(&project, &["join", "rfp"]);
    let conf = format!("matches/{JOIN}.conf");
    let planned = project.read(&conf);

    // In another project the settings are there before the first game, but one
    // line is not the plan's.
    let other = ready_for_the_steps();
    make_up_test(&other, JOIN, End::Pass);
    for (old, new) in [("SEED=306", "SEED=307"), ("TC=8+0.08", "TC=1+0.01"), ("elo1=20", "elo1=5"), ("UseSee=false", "UseSee=true")] {
        let line = planned.lines().find(|line| line.contains(old)).unwrap();
        other.write(&conf, planned.replacen(old, new, 1).as_bytes());
        other.commit("matches");
        let difference = format!(
            "Refusing to run: {conf} is there already and does not say what the plan would play now. \
             The lines that differ:\n< {}\n> {line}\n",
            line.replacen(old, new, 1)
        );
        expect_no_part(&other, &["join"], &difference);
    }
    // With the plan's settings the match is played.
    other.write(&conf, planned.as_bytes());
    other.commit("matches");
    play_parts(&other, &["join"]);

    // Step 5 breaks off after it has begun with step 3 on for both sides. Then
    // the result of step 3 changes. The games that are left cannot be played
    // with other settings under the same name.
    let run = project.run("run-v02-net.sh", &["see"], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{}", run.out);
    assert!(run.out.contains(&format!("could not play matches/{}.conf to the end (exit code 9)", STEPS[1].id)), "{}", run.out);
    let summary = format!("results/{}/summary.json", STEPS[0].id);
    project.write(&summary, project.read(&summary).replace("\"PASS\"", "\"FAIL\"").as_bytes());
    let on = "# Switches that passed before this step are on for both sides: UseNullMove UseLateMoveReductions";
    expect_no_part(&project, &["see"], &format!("\n< {on} UseReverseFutility\n"));
    expect_no_part(&project, &["see"], &format!("\n> {on}\n"));
}

#[test]
fn nothing_is_played_with_another_program_or_network() {
    let another_build = format!("{PLANNED_BUILD} is not the frozen program that the plan names (sha256 {PLANNED_BUILD_SHA256})");
    let another_network = format!("{PLANNED_NETWORK} is not the network of attempt 1 (sha256 {PLANNED_NETWORK_SHA256})");
    let not_in_git = format!("{PLANNED_NETWORK} must be in git, unchanged");
    let not_kept = "results/net-a1-verdict.txt does not say that the network of attempt 1 was kept";
    for (change, complaint) in [
        ("cp builds/old builds/tal-p2r1", another_build.as_str()),
        ("echo >>builds/tal-p2r1", &another_build),
        ("rm builds/tal-p2r1", "Frozen build not found: builds/tal-p2r1"),
        ("chmod a-x builds/tal-p2r1", "Frozen build not found: builds/tal-p2r1"),
        ("cp nets/material.talnet nets/tal-r1-a1.talnet; git commit -qam changed", &another_network),
        ("rm nets/tal-r1-a1.talnet", "Network file not found: nets/tal-r1-a1.talnet"),
        // Here the file is the right one, but git does not have it: not at all,
        // only announced, or git has other bytes under this name.
        ("git rm -q --cached nets/tal-r1-a1.talnet; git commit -qm removed", &not_in_git),
        ("git rm -q --cached nets/tal-r1-a1.talnet; git commit -qm removed; git add nets", &not_in_git),
        ("cp nets/tal-r1-a1.talnet right; echo >>nets/tal-r1-a1.talnet; git commit -qam changed; mv right nets/tal-r1-a1.talnet", &not_in_git),
        // The verdict is the first line of its file.
        ("rm results/net-a1-verdict.txt", not_kept),
        (": >results/net-a1-verdict.txt", not_kept),
        ("echo 'NOT KEPT: the test said FAIL.' >results/net-a1-verdict.txt", not_kept),
        ("echo 'HELD: the test said PASS but was not clean.' >results/net-a1-verdict.txt", not_kept),
        ("printf 'NO VERDICT: the test ended early.\\nKEPT: no\\n' >results/net-a1-verdict.txt", not_kept),
        ("printf '#!/bin/bash\\nexit 0\\n' >tools/bin/pgrep", "another match (fastchess) is already running"),
    ] {
        let project = ready_for_the_steps();
        make_up_test(&project, JOIN, End::Pass);
        shell(&project, change);
        expect_no_part(&project, &ALL_PARTS, complaint);
        expect_no_part(&project, &["check"], complaint);
    }

    // The part "check" plays nothing, and says so if everything is there.
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    assert_eq!(without_times(&play_parts(&project, &["check"])), ["run-v02-net.sh finished: check"]);
    assert_eq!((matches_played(&project), project.exists("matches/v0.2-net-join.conf")), (vec![], false));

    // A part that does not exist is noticed before the first one is played.
    for parts in [&[][..], &["join", "lader"], &["join", "step3"]] {
        let run = project.run("run-v02-net.sh", parts, AS_MADE_UP);
        assert_eq!((run.code, run.out.as_str()), (Some(2), ""), "{parts:?}: {}", run.err);
        assert!(run.err.contains("usage: scripts/run-v02-net.sh <part>"), "{parts:?}: {}", run.err);
        assert_eq!(matches_played(&project), [""; 0], "{parts:?}");
    }
}

#[test]
fn a_program_or_network_that_changes_during_the_night_does_not_play_on() {
    for (change, file) in [
        ("cp nets/material.talnet nets/tal-r1-a1.talnet; git commit -qam changed", PLANNED_NETWORK),
        ("cp builds/old builds/tal-p2r1", PLANNED_BUILD),
    ] {
        // It happens while the join is being played.
        let project = ready_for_the_steps();
        make_up_test(&project, JOIN, End::Pass);
        let run = project.run("run-v02-net.sh", &["join", "rfp"], &format!("{change}; {AS_MADE_UP}"));
        assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{file}: {}", run.out);
        let complaint = format!("Stopping before matches/{}.conf: {PLANNED_NETWORK} or {PLANNED_BUILD} has changed", STEPS[0].id);
        assert!(run.out.contains(&complaint), "{file}: {}", run.out);
        assert_eq!(matches_played(&project), [JOIN], "{file}");
    }

    // A finished match counts only if its record names this program and this
    // network, the network on both sides.
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    play_parts(&project, &["join"]);
    let record = format!("results/{JOIN}/versions.txt");
    let right = project.read(&record);
    for (old, new, complaint) in [
        (PLANNED_BUILD_SHA256, CONSTANT_SHA256, "that match was not played by builds/tal-p2r1"),
        ("  network 1:  nets/tal-r1-a1", "  network 1:  nets/other", "that match was not played by builds/tal-p2r1"),
        ("  network 2:  nets/tal-r1-a1", "  network 2:  nets/other", "the second engine did not play with nets/tal-r1-a1.talnet"),
    ] {
        assert!(right.contains(old), "{right}");
        project.write(&record, right.replace(old, new).as_bytes());
        expect_no_part(&project, &["join", "rfp"], complaint);
    }
}

/// Stands in for `sleep`: the time goes by at once. It writes down how long it
/// was asked to wait. What happens in the meantime is in `MEANWHILE`.
const SLEEP: &str = "#!/bin/bash\necho \"$*\" >>tools/naps.txt\neval \"$MEANWHILE\"\n";

#[test]
fn settings_that_cannot_be_saved_in_git_are_not_played() {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    project.write_program("tools/bin/sleep", SLEEP.as_bytes());
    let hook = ".git/hooks/pre-commit";

    // git refuses every time. The script tries again a few times and gives up. Its
    // exit code says that this may work later: the evening queue tries again.
    project.write_program(hook, b"#!/bin/bash\nexit 1\n");
    let run = project.run("run-v02-net.sh", &["join"], AS_MADE_UP);
    assert_eq!(run.code, Some(3), "{}{}", run.out, run.err);
    assert!(run.out.contains(&format!("could not commit matches/{JOIN}.conf")), "{}", run.out);
    assert_eq!(project.read("tools/naps.txt"), "5\n".repeat(4));
    assert_eq!(matches_played(&project), [""; 0]);

    // git refuses only once, and then the match is played.
    project.write_program(hook, b"#!/bin/bash\nrm \"$0\"\nexit 1\n");
    play_parts(&project, &["join"]);
    assert_eq!(project.read("tools/naps.txt"), "5\n".repeat(5));
    assert_eq!(matches_played(&project), [JOIN]);
    assert_eq!(shell(&project, "git status --short matches"), "");
}

// ---- Round 2, a new network against the kept one: `run-net-round2.sh`.
//
// What these tests expect is written down from the plan (matches/README.md, "The
// plan for Phase 2, round 2"), not from the script. Where the plan says "as in
// round 1", it is taken from the settings files that round 1 was played with.

/// The network of attempt 2, where `train-round2.sh` writes it.
const NEW_NETWORK: &str = "nets/tal-r2-a2.talnet";

/// A row in the list of networks: attempt, file, fingerprint, validation loss.
type Row<'a> = (u32, &'a str, &'a str, &'a str);
const KEPT_ROW: Row = (1, PLANNED_NETWORK, PLANNED_NETWORK_SHA256, "0.00584 / 0.01516");
/// The loss of a new network has to be lower than that of attempt 1. This is.
const NEW_ROW: Row = (2, NEW_NETWORK, MATERIAL_SHA256, "0.00550 / 0.01500");

/// What `run-net-round2.sh` says if it cannot read the loss in the row of attempt 2.
const CANNOT_READ_THE_LOSS: &str = "Refusing to run: the validation loss in the row of attempt 2 in nets/README.md does not read like \
                                    0.00584 / 0.01516, so nobody can tell whether the network may play by the loss rule.";

/// Writes and commits the list of networks, with the columns of the real one.
fn list_networks(project: &Project, rows: &[Row]) {
    let real = fs::read_to_string(in_real_project("nets/README.md")).unwrap();
    let title = real.lines().find(|line| line.starts_with("| Attempt |")).unwrap();
    let files: Vec<_> = rows.iter().map(|(_, file, sha256, _)| (file.to_string(), *sha256)).collect();
    let mut text = big_and_small_files(project, &files);
    text += &format!("\n{title}\n|---|---|---|---|---|---|---|---|\n");
    for (number, file, sha256, loss) in rows {
        text += &format!("| {number} | {file} | {sha256} | 6,921,668 positions | learning rate 0.001, seed 1 | {loss} | not played yet | |\n");
    }
    project.write("nets/README.md", text.as_bytes());
    project.commit("nets");
}

/// Adds the network of attempt 2 and its row in the list, both in git.
fn add_the_new_network(project: &Project) {
    project.write(NEW_NETWORK, &material_network().to_bytes());
    list_networks(project, &[KEPT_ROW, NEW_ROW]);
}

/// The outside check of attempt 2 at this level.
fn outside_match(level: u32) -> String {
    format!("net-a2-vs-sf19-elo{level}-fast")
}

/// Makes up the matches of attempt 2: it passes, and plays its outside check at
/// this level.
fn make_up_attempt_2(project: &Project, level: u32) {
    make_up(project, "net-a2-trial", "WDL", 20, 0, None);
    make_up_test(project, "net-a2-sprt", End::Pass);
    make_up(project, "net-a2-confirm", "WWDL", 400, 0, None);
    make_up_score(project, &outside_match(level), 110, 0);
}

/// A project in which the join ended in this way and attempt 2 can play. Its
/// matches are made up, with an outside check at 2200.
fn ready_for_attempt_2(join: End) -> Project {
    let project = after_the_join(join);
    add_the_new_network(&project);
    make_up_attempt_2(&project, 2200);
    project
}

/// The settings of a match of attempt 2 against the kept network by the plan:
/// those of the same match of round 1, but for the names, the seed, the kept
/// network on the other side, and the switches of the candidate on both sides.
fn attempt_2_settings(kind: &str, seed: &str, on: &[&str]) -> BTreeMap<String, String> {
    let round_1 = fs::read_to_string(in_real_project(&format!("matches/net-a1-{kind}.conf"))).unwrap();
    with(
        settings_in(&round_1),
        &[
            ("MATCH_ID", &format!("net-a2-{kind}")),
            ("ENGINE1_NAME", "Tal-net-a2"),
            ("ENGINE1_OPTIONS", &options_with(NEW_NETWORK, on)),
            ("ENGINE2_NAME", "Tal-net-a1"),
            ("ENGINE2_OPTIONS", &options_with(PLANNED_NETWORK, on)),
            ("SEED", seed),
        ],
    )
}

/// The settings of its outside check by the plan: those of the candidate's ladder
/// at this level, but for the name and the network.
fn outside_settings(level: u32, on: &[&str]) -> BTreeMap<String, String> {
    with(
        ladder_settings(level, on),
        &[("MATCH_ID", &outside_match(level)), ("ENGINE1_NAME", "Tal-net-a2"), ("ENGINE1_OPTIONS", &options_with(NEW_NETWORK, on))],
    )
}

/// Runs `run-net-round2.sh`. It has to end with this code. Returns the log.
fn play_attempt(project: &Project, args: &[&str], code: i32) -> String {
    let run = project.run("run-net-round2.sh", args, AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(code), ""), "{args:?}: {}", run.out);
    run.out
}

/// The same, and checks that no game is played, that neither settings nor a
/// verdict are written, and that the log says why.
fn expect_no_attempt(project: &Project, args: &[&str], code: i32, complaint: &str) {
    let state = || (matches_played(project), files_in(project, "matches"), files_in(project, "results"));
    let before = state();
    let log = play_attempt(project, args, code);
    assert!(log.contains(complaint), "{args:?}, {complaint}: {log}");
    assert!(state() == before, "{args:?}, {complaint}: it played or wrote something all the same. {log}");
}

fn verdict_of_attempt_2(project: &Project) -> String {
    project.read("results/net-a2-verdict.txt")
}

/// Stockfish is replaced by another version.
const ANOTHER_STOCKFISH: &str = "echo '# another version' >>tools/bin/stockfish";

#[test]
fn a_new_network_plays_the_kept_one_as_the_plan_says() {
    let project = ready_for_attempt_2(End::Pass);
    make_up_level(&project, 2200, 180, 0);
    make_up_level(&project, 2400, 100, 0);
    play_parts(&project, &["ladder"]);
    make_up_attempt_2(&project, 2400);
    // The side with the kept network loses on time. That is a loss like any other,
    // and is written down: each of them is a win for the new network.
    lose_by(&project, "net-a2-trial", 2, "time forfeit", 1);
    lose_by(&project, "net-a2-sprt", 2, "time forfeit", 2);
    lose_by(&project, "net-a2-confirm", 2, "time forfeit", 12);
    // In one drawn game a clock ran out as well. That was nobody's loss. And one
    // more game was lost on time as the test stopped. The other game of its pair
    // was not over, so it did not count, and it was nobody's win.
    let draw = |ending: &str| format!("[Result \"1/2-1/2\"]\n[Termination \"{ending}\"]");
    let half_a_pair = "[Event \"?\"]\n[Round \"151\"]\n[White \"Tal-net-a1\"]\n[Black \"Tal-handtyped\"]\n\
                       [Result \"1-0\"]\n[Termination \"time forfeit\"]\n\n1. e4 {book} 1-0\n\n";
    let games = project.read("tools/net-a2-sprt.pgn");
    assert!(games.contains(&draw("normal")));
    let games = games.replacen(&draw("normal"), &draw("time forfeit"), 1) + half_a_pair;
    project.write("tools/net-a2-sprt.pgn", games.as_bytes());
    let log = play_attempt(&project, &["2"], 0);

    // The four matches, with the settings of the plan, saved before the first game.
    let outside = &outside_match(2400);
    let ids = ["net-a2-trial", "net-a2-sprt", "net-a2-confirm", outside];
    assert_eq!(matches_played(&project)[3..], ids);
    for (kind, seed) in [("trial", "2001"), ("sprt", "2002"), ("confirm", "2003")] {
        let name = &format!("net-a2-{kind}");
        assert_eq!(settings_of(&project, name), attempt_2_settings(kind, seed, &JOINED));
        expect_saved_before_the_match(&project, name);
        let text = project.read(&format!("matches/{name}.conf"));
        for named in [PLANNED_BUILD_SHA256, PLANNED_NETWORK_SHA256, MATERIAL_SHA256] {
            assert!(text.contains(named), "{text}");
        }
    }
    assert_eq!(settings_of(&project, "net-a2-vs-sf2400-fast"), outside_settings(2400, &JOINED));
    expect_saved_before_the_match(&project, outside);

    // Who really played, by what the engines said in both "games" of each match:
    // engine 1 had the new network, and engine 2 the kept one.
    let used = project.evaluations_used();
    let (new, kept) = (checksum_in(&material_network().to_bytes()), checksum_in(&constant_network().to_bytes()));
    for (id, number, checksum) in
        ids[..3].iter().flat_map(|id| [(id, 1, &new), (id, 2, &kept)]).chain([(&outside.as_str(), 1, &new)])
    {
        let said = format!("static evaluation (network results/{id}/network-{number}.talnet, checksum {checksum}):");
        assert_eq!(used.iter().filter(|line| line.starts_with(&said)).count(), 2, "{said}\n{used:#?}");
    }

    let at_2400 = candidate_match(2400);
    let measured = format!(
        "scored 0.55 against Stockfish 19 set to 2400 (200 of 200 games); the candidate, with the network of attempt 1, \
         scored 0.5 in the same match ({at_2400}). {CLEAN}"
    );
    let claim = "The confirmation match allows the sentence 'the new network made Tal stronger': the whole 95% interval is \
                 above zero (the more cautious one in its summary, ours or the referee's, begins at +59.19).";
    let expected = [
        "Attempt 2: nets/tal-r2-a2.talnet against the kept network, nets/tal-r1-a1.talnet (attempt 1).",
        "Both sides have the search of the candidate. Switches that are on: UseNullMove UseLateMoveReductions.",
        "trial finished: 20 of 20 games, crashes or illegal moves: 0, losses on time: 1 (1 by Tal-net-a1), count agrees with referee: True",
        "test finished: PASS after 300 of at most 4000 games, crashes or illegal moves: 0, losses on time: 4 (3 by Tal-net-a1, \
         1 by unknown), count agrees with referee: True",
        "Kept: attempt 2 of 2 listed in nets/README.md. Playing the two confirmation matches.",
        "confirmation finished: 400 of 400 games, score 0.625, Elo +88.7 (95% interval +59.2 to +119.6), crashes or illegal \
         moves: 0, losses on time: 12 (12 by Tal-net-a1), count agrees with referee: True",
        claim,
        &format!("outside check finished: scored 0.55 in 200 games, {CLEAN}"),
        &format!("outside check: {measured}"),
        "network attempt 2 complete",
    ];
    assert_eq!(without_times(&log), expected);
    // The verdict, in the words of round 1. Beside the Elo figure it also says how
    // many of the wins were losses on time by the other side.
    let verdict = format!(
        "KEPT: the test said PASS and was clean (attempt 2 of 2 listed in nets/README.md; at a 5% error rate about one useless \
         network in twenty passes). Losses on time by the other side, which counted as wins: 2.\n\
         CONFIRMATION: Elo +88.7 (95% interval +59.2 to +119.6), 400 of 400 games. Losses on time by the other side, which \
         counted as wins: 12. {claim}\n\
         OUTSIDE CHECK: {measured}\n"
    );
    assert_eq!(verdict_of_attempt_2(&project), verdict);

    // Asked again, it plays nothing and says the same. That still holds after the
    // new network has played somewhere else, and after Stockfish has changed and the
    // openings are gone: there is no game left to play with them.
    project.settle("later", "builds/tal", &format!("option.EvalFile={NEW_NETWORK}"), "");
    assert_eq!(project.play("later", "").code, Some(0));
    shell(&project, &format!("{ANOTHER_STOCKFISH}; rm {OPENINGS}"));
    assert_eq!(without_times(&play_attempt(&project, &["2"], 0)), without_times(&log));
    assert_eq!((matches_played(&project).len(), verdict_of_attempt_2(&project)), (8, verdict));
}

/// The candidate is then the network alone, and that holds for both sides of
/// round 2. Its ladder went up to the last level that there is.
#[test]
fn after_a_failed_join_both_networks_play_without_the_techniques() {
    let project = ready_for_attempt_2(End::Fail);
    let levels = [2200, 2400, 2600, 2800, 3000];
    for level in levels {
        make_up_level(&project, level, 150, 0);
    }
    play_parts(&project, &["ladder"]);
    make_up_attempt_2(&project, 3000);
    let log = play_attempt(&project, &["2"], 0);
    assert_eq!(matches_played(&project)[6..], ["net-a2-trial", "net-a2-sprt", "net-a2-confirm", &outside_match(3000)]);
    for (kind, seed) in [("trial", "2001"), ("sprt", "2002"), ("confirm", "2003")] {
        assert_eq!(settings_of(&project, &format!("net-a2-{kind}")), attempt_2_settings(kind, seed, &[]));
    }
    assert_eq!(settings_of(&project, "net-a2-vs-sf3000-fast"), outside_settings(3000, &[]));
    assert!(log.contains("Switches that are on: none."), "{log}");

    // The same if the join passed nothing for another reason. (The trial goes
    // wrong here, only to end the attempt early.)
    for end in [End::NoDecision, End::Crash] {
        let project = ready_for_attempt_2(end);
        lose_by(&project, "net-a2-trial", 1, "abandoned", 1);
        play_attempt(&project, &["2"], 1);
        assert_eq!(settings_of(&project, "net-a2-trial"), attempt_2_settings("trial", "2001", &[]), "{end:?}");
    }
}

#[test]
fn without_a_network_there_is_nothing_to_play() {
    // It was not trained, or it was and does not fit the teacher better than
    // attempt 1's: then its file is not in nets/.
    let project = after_the_join(End::Pass);
    let nothing = "Attempt 2 has no network (there is no nets/tal-r2-a2.talnet): it was not trained, or it does not play by the \
                   loss rule. Nothing to play.";
    for args in [&["2"][..], &["2", "check"]] {
        expect_no_attempt(&project, args, 0, nothing);
        assert_eq!(without_times(&play_attempt(&project, args, 0)), [nothing]);
    }

    // If the file is there although its loss is not lower, no game is spent on it.
    // The figure of attempt 1 is 0.00584.
    add_the_new_network(&project);
    for (loss, plays) in [
        ("0.00583 / 0.01516", true),
        ("**0.00584** / 0.01516", false),
        ("0.0061 / 0.01516", false),
        ("0.00599", false),
        ("`0.00571`", true),
        // The words of the real row.
        ("0.00543 / 0.01516 (attempt 1 on the same positions: 0.00584)", true),
        ("0.00590 / 0.01516 (attempt 1 on the same positions: 0.00584)", false),
    ] {
        list_networks(&project, &[KEPT_ROW, (2, NEW_NETWORK, MATERIAL_SHA256, loss)]);
        if plays {
            let log = play_attempt(&project, &["2", "check"], 0);
            let expected = [
                "Attempt 2: nets/tal-r2-a2.talnet against the kept network, nets/tal-r1-a1.talnet (attempt 1).",
                "run-net-round2.sh finished: attempt 2 has everything it needs",
            ];
            assert_eq!(without_times(&log), expected, "{loss}");
        } else {
            let figure = loss.split(' ').next().unwrap().trim_matches('*');
            let why = format!("Attempt 2 does not play by the loss rule: by nets/README.md its validation loss is {figure}, not lower than");
            expect_no_attempt(&project, &["2"], 0, &why);
            expect_no_attempt(&project, &["2", "check"], 0, &why);
        }
    }

    // If the row says something else there, the script does not guess: it could be
    // the figures of all three training runs, for example. Then nobody can tell
    // whether the network may play, so no game is spent on it either. That is a
    // reason not to go on, and somebody has to put the row right.
    for other in ["see below", "0.00591, 0.00577, 0.00583 / 0.01516", "0.00591 / 0.00577 / 0.00583", "0,00591 / 0.01516", "0.6 %", ""] {
        list_networks(&project, &[KEPT_ROW, (2, NEW_NETWORK, MATERIAL_SHA256, other)]);
        for args in [&["2"][..], &["2", "check"]] {
            expect_no_attempt(&project, args, 1, CANNOT_READ_THE_LOSS);
        }
    }

    // If the file has only gone missing, the log does not say that it was never
    // there.
    fs::remove_file(project.root.join(NEW_NETWORK)).unwrap();
    expect_no_attempt(&project, &["2"], 0, "the file is in git, but it is gone from this folder");

    // Attempt 1 was round 1. A wrong word is noticed at once.
    for args in [&[][..], &["1"], &["0"], &["02"], &["two"], &["2", "chek"], &["check", "2"], &["2", ""], &["2", "check", "3"]] {
        let run = project.run("run-net-round2.sh", args, AS_MADE_UP);
        assert_eq!((run.code, run.out.as_str()), (Some(2), ""), "{args:?}: {}", run.err);
        assert!(run.err.contains("usage: scripts/run-net-round2.sh <attempt number, 2 or more> [check]"), "{args:?}: {}", run.err);
    }
    assert_eq!(matches_played(&project), [JOIN]);
}

/// Nobody knows the search of the candidate before the join has a result.
#[test]
fn a_new_network_waits_for_the_join() {
    let project = ready_for_the_steps();
    add_the_new_network(&project);
    make_up_attempt_2(&project, 2200);
    expect_no_attempt(&project, &["2"], 1, "The join has no result yet, so the candidate is not known.");
    // The check at the beginning of the evening comes before the join.
    expect_no_attempt(&project, &["2", "check"], 0, "attempt 2 has everything it needs");

    make_up_test(&project, JOIN, End::WrongCount);
    play_parts(&project, &["join"]);
    expect_no_attempt(&project, &["2"], 1, "The join says: HELD (count of games disagrees). Until somebody has looked at that match,");
    make_up_test(&project, JOIN, End::TooEarly);
    fs::remove_dir_all(project.root.join("results").join(JOIN)).unwrap();
    assert_eq!(project.run("run-v02-net.sh", &["join"], AS_MADE_UP).code, Some(1));
    expect_no_attempt(&project, &["2"], 1, "The join says: ENDED TOO EARLY. Until somebody has looked at that match,");
}

/// The score of the trial decides nothing, but it has to run cleanly.
#[test]
fn the_trial_of_a_new_network_stops_when_something_goes_wrong() {
    let ready = ready_for_attempt_2(End::Pass);
    let trial = "net-a2-trial";
    let (new, kept) = (1, 2);
    let losing = |engine, ending| move |project: &Project| lose_by(project, trial, engine, ending, 1);
    let cases: [(&dyn Fn(&Project), &str); 7] = [
        (&losing(new, "abandoned"), "crashes or illegal moves: 1 (1 by Tal-net-a2)"),
        (&losing(new, "illegal move"), "crashes or illegal moves: 1 (1 by Tal-net-a2)"),
        (&losing(new, "time forfeit"), "losses on time: 1 (1 by Tal-net-a2)"),
        (&losing(kept, "abandoned"), "crashes or illegal moves: 1 (1 by Tal-net-a1)"),
        (&losing(kept, "illegal move"), "crashes or illegal moves: 1 (1 by Tal-net-a1)"),
        (&|project| make_up(project, trial, "WDL", 6, 0, None), "trial finished: 6 of 20 games"),
        (
            &|project| {
                let report = project.read(&format!("tools/{trial}.txt")).replace("Wins: 7", "Wins: 6");
                project.write(&format!("tools/{trial}.txt"), report.as_bytes());
            },
            "count agrees with referee: False",
        ),
    ];
    for (change, reason) in cases {
        let project = ready.copy();
        change(&project);
        // The test and all the rest are made up. They would be played now.
        for _ in 0..2 {
            let log = play_attempt(&project, &["2"], 1);
            assert!(log.contains(reason) && log.contains("The trial was not clean."), "{reason}: {log}");
            assert_eq!(matches_played(&project), [JOIN, trial], "{reason}");
            assert_eq!(verdict_of_attempt_2(&project), "STOPPED AFTER TRIAL: the trial was not clean. Find the cause before any test.\n");
        }
    }
}

/// Neither the confirmation nor the outside check is played without a PASS.
#[test]
fn a_new_network_that_is_not_shown_to_be_better_is_not_kept() {
    let ready = ready_for_attempt_2(End::Pass);
    for (end, verdict) in [
        (End::Fail, "NOT KEPT: the test said FAIL. The kept network stays.\n"),
        (End::NoDecision, "NOT KEPT: the test said NO DECISION, not shown to be better. The kept network stays.\n"),
    ] {
        let project = ready.copy();
        make_up_test(&project, "net-a2-sprt", end);
        let log = play_attempt(&project, &["2"], 0);
        assert_eq!(matches_played(&project), [JOIN, "net-a2-trial", "net-a2-sprt"], "{log}");
        assert_eq!(verdict_of_attempt_2(&project), verdict);
        assert!(!project.exists("matches/net-a2-confirm.conf"));
    }
}

/// A pass has to be clean: the plan does not count it otherwise. And a test that
/// ended too early has no result at all. Both need a look, so the exit code says
/// that there is a reason not to go on.
#[test]
fn a_pass_of_a_new_network_that_was_not_clean_is_held() {
    let ready = ready_for_attempt_2(End::Pass);
    let test = "net-a2-sprt";
    let because = "The test passed on the evidence score but is HELD,";
    for (end, on_time, words, log_says) in [
        (End::Crash, 0, "crashes or illegal moves: 1 (1 by Tal-net-a1)", "not kept: there was a crash or an illegal move."),
        (End::IllegalMove, 0, "crashes or illegal moves: 1 (1 by Tal-net-a2)", "not kept: there was a crash or an illegal move."),
        (End::Pass, 1, "losses on time: 1 (1 by Tal-net-a2)", "not kept: the side with the new network lost on time."),
        (End::WrongCount, 0, "count agrees with referee: False", "neither kept nor discarded: our count of the games does not agree"),
    ] {
        let project = ready.copy();
        make_up_test(&project, test, end);
        lose_by(&project, test, 1, "time forfeit", on_time);
        for _ in 0..2 {
            let log = play_attempt(&project, &["2"], 1);
            assert!(log.contains(&format!("{because} {log_says}")), "{end:?}: {log}");
            let verdict = verdict_of_attempt_2(&project);
            let held = "HELD: the test said PASS but was not clean (attempt 2 of 2 listed in nets/README.md). Nothing is switched on \
                        until the cause is found.";
            assert!(verdict.starts_with(held) && verdict.contains(words) && verdict.lines().count() == 1, "{end:?}: {verdict}");
            assert_eq!(matches_played(&project), [JOIN, "net-a2-trial", test], "{end:?}");
        }
    }

    let project = ready.copy();
    make_up_test(&project, test, End::TooEarly);
    let log = play_attempt(&project, &["2"], 1);
    assert!(log.contains("The test ended without a decision, but not all its games were played. That is no result."), "{log}");
    let verdict = "NO VERDICT: the test ended after 300 of at most 4000 games without a decision. Find the cause.\n";
    assert_eq!(verdict_of_attempt_2(&project), verdict);
    assert_eq!(matches_played(&project), [JOIN, "net-a2-trial", test]);
}

/// "The new network made Tal stronger" may be said only if the whole 95% interval
/// of the confirmation is above zero, and of the two intervals that are printed
/// the more cautious one counts.
#[test]
fn the_confirmation_says_what_may_be_said() {
    let ready = ready_for_attempt_2(End::Pass);
    make_up(&ready, "net-a2-confirm", "", 0, 0, None);
    fs::remove_file(ready.root.join("tools/net-a2-confirm.txt")).unwrap();
    assert!(play_attempt(&ready, &["2"], 4).contains("could not play matches/net-a2-confirm.conf to the end"));

    let (clear, unclear) = ("WWDL", "WDLWDLWDLWDLWDLWDLWLWLWLW");
    for (games, referee, crashes, allowed, begins) in [
        // Ours is +59.2 to +119.6 here.
        (clear, "88.74 +/- 60.00", 0, true, "begins at +28.74"),
        (clear, "88.74 +/- 88.74", 0, false, "begins at +0.00"),
        (clear, "88.74 +/- 20.00", 1, true, "begins at +59.19"),
        // And -15.8 to +43.8 here.
        (unclear, "13.90 +/- 10.00", 0, false, "begins at -15.77"),
        // The referee's words when every game was won.
        ("W", "inf +/- nan", 0, true, "cannot be measured"),
    ] {
        let project = ready.copy();
        make_up(&project, "net-a2-confirm", games, 400, crashes, None);
        let report = format!("Results of Tal-net-a2 vs Tal-net-a1:\nElo: {referee}, nElo: {referee}\n");
        let report = report + &project.read("tools/net-a2-confirm.txt");
        project.write("tools/net-a2-confirm.txt", report.as_bytes());
        // The ladder has not been played, so the outside check has to wait.
        let log = play_attempt(&project, &["2"], 1);
        let verdict = verdict_of_attempt_2(&project);
        let line = verdict.lines().find(|line| line.starts_with("CONFIRMATION: ")).unwrap_or_else(|| panic!("{log}"));
        let sentence = "the sentence 'the new network made Tal stronger'";
        assert_eq!(line.contains(&format!("does NOT allow {sentence}")), !allowed, "{games}, {referee}: {line}");
        assert_eq!(line.contains(&format!("match allows {sentence}")), allowed, "{games}, {referee}: {line}");
        assert!(line.contains(&format!("(the more cautious one in its summary, ours or the referee's, {begins}).")), "{referee}: {line}");
        assert_eq!(line.ends_with("But the match was not clean. Find the cause before anybody uses its result."), crashes > 0, "{line}");
        // It is kept all the same: the test decides that.
        assert!(verdict.starts_with("KEPT: "), "{verdict}");
    }
}

/// The outside check is played at the last level of the candidate's ladder. That
/// is the first one where it did not score above 70%. Until the ladder has one,
/// the outside check waits, and everything before it has been played.
#[test]
fn the_outside_check_waits_for_the_last_level_of_the_ladder() {
    let project = ready_for_attempt_2(End::Pass);
    let (id, replay, next) = (&candidate_match(2200), &format!("{}-replay", candidate_match(2200)), &candidate_match(2400));
    let before = [JOIN, "net-a2-trial", "net-a2-sprt", "net-a2-confirm"];
    let expect_waiting = |project: &Project, why: &str| {
        let played = matches_played(project);
        let log = play_attempt(project, &["2"], 1);
        let waits = format!("The outside check waits, because the candidate's ladder has no last level yet: {why}.");
        assert!(log.contains(&waits), "{why}: {log}");
        let verdict = verdict_of_attempt_2(project);
        let line = format!("OUTSIDE CHECK: not played yet, because the candidate's ladder has no last level yet: {why}.");
        assert_eq!(verdict.lines().nth(2), Some(line.as_str()), "{verdict}");
        assert!(verdict.starts_with("KEPT: "), "{verdict}");
        assert!(!files_in(project, "matches").keys().any(|file| file.to_str().unwrap().contains("net-a2-vs-")), "{why}");
        played
    };

    // The ladder has not been played.
    expect_waiting(&project, &format!("{id} has not been played to the end"));
    assert_eq!(matches_played(&project), before);

    // Its first match was disturbed, and the replay breaks off.
    make_up_level(&project, 2200, 180, 0);
    lose_by(&project, id, 2, "time forfeit", 5);
    let run = project.run("run-v02-net.sh", &["ladder"], AS_MADE_UP);
    assert_eq!(run.code, Some(4), "{}", run.out);
    expect_waiting(&project, &format!("{id} was disturbed, and its replay has not been played to the end"));

    // The replay is disturbed as well.
    let twice = project.copy();
    make_up_score(&twice, replay, 100, 0);
    lose_by(&twice, replay, 2, "abandoned", 1);
    assert_eq!(twice.run("run-v02-net.sh", &["ladder"], AS_MADE_UP).code, Some(1));
    let both = format!("{id} was disturbed, and so was its replay. Neither decides anything, and the cause has to be found");
    expect_waiting(&twice, &both);

    // The replay says that the ladder goes up, and the next match breaks off.
    let up = project.copy();
    make_up_score(&up, replay, 180, 0);
    assert_eq!(up.run("run-v02-net.sh", &["ladder"], AS_MADE_UP).code, Some(4));
    expect_waiting(&up, &format!("{next} has not been played to the end"));
    // It is played, but somebody has to look at it.
    make_up(&up, next, "WWD", 150, 0, None);
    assert_eq!(up.run("run-v02-net.sh", &["ladder"], AS_MADE_UP).code, Some(1));
    expect_waiting(
        &up,
        &format!(
            "not all games of {next} were played, or our count of them does not agree with the referee's. Its score decides \
             nothing until somebody has looked"
        ),
    );

    // The replay says that the ladder ends here. So this is the level, and the
    // replay is what the outside check is compared with. Only that is played now.
    make_up_score(&project, replay, 100, 0);
    play_parts(&project, &["ladder"]);
    assert_eq!(project.referee_calls().last().unwrap()[1], "-config", "the replay did not go on where it was");
    let played = matches_played(&project).len();
    shell(&project, "cp -p tools/bin/stockfish tools/saved; echo '# another version' >>tools/bin/stockfish");
    let other = format!("tools/bin/stockfish is not the one that results/{replay} was played with");
    assert!(play_attempt(&project, &["2"], 1).contains(&other));
    assert_eq!(matches_played(&project).len(), played);
    shell(&project, "mv tools/saved tools/bin/stockfish");
    let log = play_attempt(&project, &["2"], 0);
    assert_eq!(matches_played(&project)[played..], [outside_match(2200)]);
    assert_eq!(settings_of(&project, "net-a2-vs-sf2200-fast"), outside_settings(2200, &JOINED));
    assert!(log.contains(&format!("the candidate, with the network of attempt 1, scored 0.5 in the same match ({replay}).")), "{log}");
}

/// The rule for disturbed matches holds for the outside check as well. What went
/// wrong in a match that does not count is on record all the same, on both sides.
#[test]
fn a_disturbed_outside_check_is_played_once_more() {
    let ready = ready_for_attempt_2(End::Pass);
    make_up_level(&ready, 2200, 100, 0);
    play_parts(&ready, &["ladder"]);
    let (outside, replay) = (&outside_match(2200), &format!("{}-replay", outside_match(2200)));
    lose_by(&ready, outside, 2, "time forfeit", 5);
    lose_by(&ready, outside, 1, "time forfeit", 3);
    lose_by(&ready, outside, 1, "abandoned", 2);
    let in_the_first = "crashes or illegal moves: 2 (2 by Tal-net-a2), losses on time: 8 (5 by Stockfish19-Elo2200, 3 by Tal-net-a2), \
                        count agrees with referee: True";

    // The replay breaks off, and then Stockfish changes. What is left of it is not
    // played with another version.
    let broken_off = ready.copy();
    assert!(play_attempt(&broken_off, &["2"], 4).contains("could not play matches/net-a2-vs-sf2200-fast-replay.conf to the end"));
    shell(&broken_off, ANOTHER_STOCKFISH);
    let other = format!("tools/bin/stockfish is not the one that results/{} was played with", candidate_match(2200));
    assert!(play_attempt(&broken_off, &["2"], 1).contains(&other));
    assert_eq!(matches_played(&broken_off)[5..], [outside.clone(), replay.clone()]);

    make_up_score(&ready, replay, 60, 0);
    let (twice, too_few) = (ready.copy(), ready.copy());
    let log = play_attempt(&ready, &["2"], 0);
    assert_eq!(matches_played(&ready)[5..], [outside.clone(), replay.clone()]);
    assert_eq!(
        settings_of(&ready, "net-a2-vs-sf2200-fast-replay"),
        with(outside_settings(2200, &JOINED), &[("MATCH_ID", replay)])
    );
    assert!(log.contains(&format!("DISTURBED: {outside}. Stockfish lost 5 games on time (more than 4).")), "{log}");
    let verdict = verdict_of_attempt_2(&ready);
    let line = verdict.lines().last().unwrap();
    assert!(line.starts_with("OUTSIDE CHECK: scored 0.3 against Stockfish 19 set to 2200 (200 of 200 games);"), "{line}");
    let end = format!(
        "{CLEAN}. This is the replay, {replay}. The first match was disturbed: its score of 0.55 decides nothing. In it: {in_the_first}"
    );
    assert!(line.ends_with(&end), "{line}");
    // Asked again, it says the same, also with another Stockfish: there is no game
    // left to play with it.
    shell(&ready, ANOTHER_STOCKFISH);
    assert_eq!(without_times(&play_attempt(&ready, &["2"], 0)), without_times(&log));
    assert_eq!(verdict_of_attempt_2(&ready), verdict);

    // If that one is disturbed too, there is no result. If not all games were
    // played, there is none either. The verdict says why, and lists what was played.
    lose_by(&twice, replay, 2, "abandoned", 1);
    let both = format!("{outside} was disturbed, and so was its replay. Neither decides anything, and the cause has to be found.");
    let listed = format!(
        "{outside} scored 0.55 in 200 games, {in_the_first}. {replay} scored 0.3 in 200 games, \
         crashes or illegal moves: 1 (1 by Stockfish19-Elo2200), losses on time: 0, count agrees with referee: True."
    );
    make_up(&too_few, outside, "WDL", 150, 0, None);
    lose_by(&too_few, outside, 1, "illegal move", 1);
    let not_all = format!(
        "not all games of {outside} were played, or our count of them does not agree with the referee's. Its score decides \
         nothing until somebody has looked."
    );
    let its_score = format!(
        "{outside} scored 0.5 in 150 games, crashes or illegal moves: 1 (1 by Tal-net-a2), losses on time: 0, \
         count agrees with referee: True."
    );
    for (project, why, listed) in [(twice, both, listed), (too_few, not_all, its_score)] {
        for _ in 0..2 {
            let log = play_attempt(&project, &["2"], 1);
            assert_eq!(without_times(&log).last(), Some(&format!("Stopping: {why}").as_str()), "{log}");
            let verdict = verdict_of_attempt_2(&project);
            let lines: Vec<_> = verdict.lines().collect();
            assert_eq!((lines.len(), lines[2]), (3, format!("OUTSIDE CHECK: no result yet: {why} {listed}").as_str()), "{verdict}");
            shell(&project, ANOTHER_STOCKFISH);
        }
    }
}

#[test]
fn a_new_network_plays_only_if_everything_is_as_it_is_on_record() {
    let ready = ready_for_the_steps();
    add_the_new_network(&ready);
    make_up_attempt_2(&ready, 2200);
    let row = "must have a row for attempt 2 that names tal-r2-a2.talnet and its sha256";
    let kept_row = "must have a row for attempt 1 that names tal-r1-a1.talnet and its sha256";
    let list = "nets/README.md, the list of networks, must be in git, unchanged";
    let commit = "git add nets; git commit -qm changed";
    let another = "sed -i.old -e";
    let small_file_of_the_kept_one = small_file(&ready, &constant_network());
    for (change, complaint) in [
        // The new network and its row.
        (format!("cp nets/constant.talnet {NEW_NETWORK}"), format!("{NEW_NETWORK} must be in git, unchanged")),
        (format!("git rm -q --cached {NEW_NETWORK}; git commit -qm removed"), format!("{NEW_NETWORK} must be in git, unchanged")),
        (format!("cp nets/constant.talnet {NEW_NETWORK}; {commit}"), format!("{row} {PLANNED_NETWORK_SHA256}")),
        (format!("{another} '/^[|] 2 /d' nets/README.md; {commit}"), row.to_string()),
        (format!("{another} 's/^[|] 2 /| 3 /' nets/README.md; {commit}"), row.to_string()),
        (format!("{another} 's/tal-r2-a2/tal-r2-a2x/' nets/README.md; {commit}"), row.to_string()),
        (format!("{another} 's/{MATERIAL_SHA256}/{MATERIAL_SHA256}0/' nets/README.md; {commit}"), row.to_string()),
        (format!("{another} '/^[|] 2 /p' nets/README.md; {commit}"), "nets/README.md has more than one row for attempt 2".to_string()),
        ("echo >>nets/README.md".to_string(), list.to_string()),
        ("git rm -q --cached nets/README.md; git commit -qm removed".to_string(), list.to_string()),
        // The kept network, its row and its verdict.
        (format!("cp nets/constant.talnet {PLANNED_NETWORK}; echo >>{PLANNED_NETWORK}; {commit}"), "is not the network of attempt 1".to_string()),
        (format!("{another} '/^[|] 1 /d' nets/README.md; {commit}"), kept_row.to_string()),
        (format!("{another} '/^[|] 1 /p' nets/README.md; {commit}"), "nets/README.md has more than one row for attempt 1".to_string()),
        (
            "echo 'NOT KEPT: the test said FAIL.' >results/net-a1-verdict.txt".to_string(),
            "no attempt before 2 has a verdict (results/net-a<number>-verdict.txt) that says its network was kept".to_string(),
        ),
        // The program, and the laptop.
        (format!("echo >>{PLANNED_BUILD}"), "is not the frozen program that the plan names".to_string()),
        ("printf '#!/bin/bash\\nexit 0\\n' >tools/bin/pgrep".to_string(), "another match (fastchess) is already running".to_string()),
        // The same network is never tested twice, whatever it was called before.
        (
            format!("mkdir results/a-quick-look; echo 'x sha256 {MATERIAL_SHA256}' >results/a-quick-look/versions.txt"),
            "this network already played, see results/a-quick-look/versions.txt".to_string(),
        ),
        (
            format!("echo '# Network sha256: {MATERIAL_SHA256}' >matches/net-a9-trial.conf"),
            "this network already played, see matches/net-a9-trial.conf".to_string(),
        ),
        // The small file of the kept network is not a new network. Here the list is
        // even wrong and has it under two names.
        (
            format!(
                "cp {SMALL_FILE} {NEW_NETWORK}; {another} 's/{MATERIAL_SHA256}/{small_file_of_the_kept_one}/' nets/README.md; {commit}; \
                 mkdir results/an-old-match; echo 'x sha256 {PLANNED_NETWORK_SHA256}' >results/an-old-match/versions.txt"
            ),
            "this network already played, see results/an-old-match/versions.txt".to_string(),
        ),
        (
            format!("{another} '/^[|] `tal-r2-a2` [|] small/d' nets/README.md; {commit}"),
            format!("does not list both files of {NEW_NETWORK} (sha256 {MATERIAL_SHA256})"),
        ),
    ] {
        let project = ready.copy();
        shell(&project, &change);
        for args in [&["2"][..], &["2", "check"]] {
            expect_no_attempt(&project, args, 1, &complaint);
        }
    }

    // The check at the beginning of the evening also looks at what is needed only
    // at the end: the referee, Stockfish and the openings of the ladder. And at
    // whether the program can read the networks.
    let damaged = format!("head -c 5000 nets/material.talnet >{NEW_NETWORK}");
    let its_row = format!("{another} \"s/{MATERIAL_SHA256}/$(shasum -a 256 {NEW_NETWORK} | cut -d' ' -f1)/\" nets/README.md");
    for (change, complaint) in [
        ("rm tools/fastchess".to_string(), "/tools/fastchess, the referee."),
        ("echo '# another version' >>tools/bin/stockfish".to_string(), "tools/bin/stockfish is not the one that"),
        (format!("rm {OPENINGS}"), "Not found: openings/8moves_v3.pgn"),
        (format!("{damaged}; {its_row}; {commit}"), "builds/tal-p2r1 does not use the network nets/tal-r2-a2.talnet."),
    ] {
        let project = ready.copy();
        shell(&project, &change);
        expect_no_attempt(&project, &["2", "check"], 1, complaint);
    }
    expect_no_attempt(&ready, &["2", "check"], 0, "attempt 2 has everything it needs");
}

#[test]
fn a_network_that_changes_during_the_attempt_does_not_play_on() {
    let ready = ready_for_attempt_2(End::Pass);
    for file in [NEW_NETWORK, PLANNED_NETWORK, PLANNED_BUILD] {
        let project = ready.copy();
        // It happens while the trial is being played.
        let change = format!("cp builds/old {file}; git commit -qam changed");
        let run = project.run("run-net-round2.sh", &["2"], &format!("{change}; {AS_MADE_UP}"));
        assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{file}: {}", run.out);
        let complaint = format!(
            "Stopping before matches/net-a2-sprt.conf: {NEW_NETWORK} or {PLANNED_NETWORK} or {PLANNED_BUILD} has changed since this script started."
        );
        assert!(run.out.contains(&complaint), "{file}: {}", run.out);
        assert_eq!(matches_played(&project), [JOIN, "net-a2-trial"], "{file}");
    }

    // The record of a match has to name the program, and the right network on the
    // right side.
    let project = ready.copy();
    fs::remove_file(project.root.join("tools/net-a2-sprt.txt")).unwrap();
    assert!(play_attempt(&project, &["2"], 4).contains("could not play matches/net-a2-sprt.conf to the end"));
    let record = "results/net-a2-trial/versions.txt";
    let right = project.read(record);
    let played = matches_played(&project);
    for (old, new, complaint) in [
        (PLANNED_BUILD_SHA256, CONSTANT_SHA256, "that match was not played by builds/tal-p2r1"),
        (MATERIAL_SHA256, CONSTANT_SHA256, "with nets/tal-r2-a2.talnet"),
        (PLANNED_NETWORK_SHA256, CONSTANT_SHA256, "the second engine did not play with nets/tal-r1-a1.talnet"),
    ] {
        assert!(right.contains(old), "{right}");
        project.write(record, right.replace(old, new).as_bytes());
        let log = play_attempt(&project, &["2"], 1);
        assert!(log.contains(complaint) && log.contains(&format!("by {record}")), "{complaint}: {log}");
        assert_eq!(matches_played(&project), played, "{complaint}");
    }
}

/// The exit codes are for the evening queue. It asks again after 3 and 4 only.
#[test]
fn the_exit_code_of_an_attempt_says_whether_asking_again_can_help() {
    let project = ready_for_attempt_2(End::Pass);
    project.write_program("tools/bin/sleep", SLEEP.as_bytes());
    // git cannot save the settings.
    let hook = ".git/hooks/pre-commit";
    project.write_program(hook, b"#!/bin/bash\nexit 1\n");
    let run = project.run("run-net-round2.sh", &["2"], AS_MADE_UP);
    assert_eq!(run.code, Some(3), "{}{}", run.out, run.err);
    assert!(run.out.contains("could not commit matches/net-a2-trial.conf"), "{}", run.out);
    assert_eq!(matches_played(&project), [JOIN]);
    fs::remove_file(project.root.join(hook)).unwrap();

    // The referee breaks off. The next time the match goes on where it was.
    let run = project.run("run-net-round2.sh", &["2"], "exit 1");
    assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{}", run.out);
    make_up_test(&project, "net-a2-sprt", End::Fail);
    play_attempt(&project, &["2"], 0);
    assert_eq!(matches_played(&project), [JOIN, "net-a2-trial", "net-a2-trial", "net-a2-sprt"]);
    assert_eq!(project.referee_calls()[2][1], "-config");
}

/// Not for tonight, but it must not go wrong later without anybody noticing.
#[test]
fn a_later_attempt_plays_against_the_newest_network_that_was_kept() {
    let project = after_the_join(End::Pass);
    let third = "nets/tal-r2-a3.talnet";
    let mut network = material_network();
    network.output_bias = 100;
    project.write(third, &network.to_bytes());
    let sha256 = fingerprint(&project.root.join(third));
    add_the_new_network(&project);
    list_networks(&project, &[KEPT_ROW, NEW_ROW, (3, third, &sha256, "0.00550 / 0.01516")]);

    let verdict = "results/net-a2-verdict.txt";
    let against = |network: &str, attempt: u32| format!("Attempt 3: {third} against the kept network, {network} (attempt {attempt}).");
    for (words, kept) in [
        ("NOT KEPT: the test said FAIL. The kept network stays.", against(PLANNED_NETWORK, 1)),
        ("STOPPED AFTER TRIAL: the trial was not clean.", against(PLANNED_NETWORK, 1)),
        ("KEPT: the test said PASS and was clean.", against(NEW_NETWORK, 2)),
    ] {
        project.write(verdict, format!("{words}\n").as_bytes());
        expect_no_attempt(&project, &["3", "check"], 0, &kept);
    }
    // Attempt 2 was kept, so attempt 3 plays against it, with seeds of its own.
    make_up(&project, "net-a3-trial", "WDL", 20, 1, None);
    play_attempt(&project, &["3"], 1);
    let settings = with(
        attempt_2_settings("trial", "3001", &JOINED),
        &[
            ("MATCH_ID", "net-a3-trial"),
            ("ENGINE1_NAME", "Tal-net-a3"),
            ("ENGINE1_OPTIONS", &options_with(third, &JOINED)),
            ("ENGINE2_NAME", "Tal-net-a2"),
            ("ENGINE2_OPTIONS", &options_with(NEW_NETWORK, &JOINED)),
        ],
    );
    assert_eq!(settings_of(&project, "net-a3-trial"), settings);

    // While nobody knows whether attempt 2 will be kept, attempt 3 waits.
    let waits = "attempt 2 has begun and has no final verdict yet (results/net-a2-verdict.txt), so nobody knows which network is the kept one.";
    for words in ["HELD: the test said PASS but was not clean.", "NO VERDICT: the test ended after 300 of at most 4000 games"] {
        project.write(verdict, format!("{words}\n").as_bytes());
        expect_no_attempt(&project, &["3", "check"], 1, waits);
    }
    fs::remove_file(project.root.join(verdict)).unwrap();
    project.write("results/net-a2-trial/match.conf", b"it has begun\n");
    expect_no_attempt(&project, &["3", "check"], 1, waits);
}

// ---- The whole evening: `run-evening-queue.sh`.

/// The eight parts of the evening queue, in the order of the plan.
const EVENING: [&str; 8] = [
    "the join",
    "the candidate's ladder",
    "the pair at 2200",
    "network attempt 2",
    "step 3, reverse futility pruning",
    "step 5, static exchange evaluation",
    "the slow ladder match of v0.1.0",
    "step 4, aspiration windows",
];

/// Makes up an evening on which nothing goes wrong. Returns its matches, in the
/// order of the plan. There is no new network, so attempt 2 plays none.
fn make_up_the_evening(project: &Project) -> Vec<String> {
    for id in [JOIN, STEPS[0].id, STEPS[1].id, STEPS[2].id] {
        make_up_test(project, id, End::Pass);
    }
    make_up_level(project, 2200, 100, 0);
    make_up_score(project, PAIR, 90, 0);
    make_up(project, SLOW_MATCH, "WDL", 60, 0, None);
    [JOIN, &candidate_match(2200), PAIR, STEPS[0].id, STEPS[1].id, SLOW_MATCH, STEPS[2].id].map(String::from).to_vec()
}

/// What the queue should say about itself in the log if the tries of its parts
/// end with these exit codes.
fn evening_log(tries: [&[i32]; 8]) -> Vec<String> {
    let mut log = vec!["started".to_string()];
    let (mut finished, mut stopped) = (0, Vec::new());
    for (part, codes) in EVENING.into_iter().zip(tries) {
        let (last, cut_short) = codes.split_last().unwrap();
        for (code, seconds) in cut_short.iter().zip([60, 600]) {
            log.push(format!("START {part}"));
            log.push(format!("{part} was cut short with exit code {code} (see the lines above). Trying again in {seconds} seconds."));
        }
        log.push(format!("START {part}"));
        if *last == 0 {
            finished += 1;
            log.push(format!("END   {part}: finished"));
        } else {
            stopped.push(part);
            log.push(format!("END   {part}: STOPPED with exit code {last} (see the lines above)"));
        }
    }
    let names = if stopped.is_empty() { String::new() } else { format!(" ({})", stopped.join("; ")) };
    log.push(format!("complete. Parts finished: {finished}. Parts that stopped: {}{names}.", stopped.len()));
    log
}

/// What the queue does say about itself in the log. How busy the laptop was is
/// left out, and so are the lines about the v0.3 steps, which have their own tests
/// (`v03_steps/mod.rs`).
fn queue_lines(log: &str) -> Vec<&str> {
    let lines = without_times(log).into_iter().filter_map(|line| line.strip_prefix("evening queue: "));
    let lines = lines.filter(|line| !line.contains("the v0.3 steps") && !line.contains("the three v0.3 steps"));
    lines.map(|line| line.split(" (load averages: ").next().unwrap()).collect()
}

/// Somebody asks the queue to stop.
const ASK_TO_STOP: &str = "touch results/evening-queue.STOP";

/// What the queue says when it stops for that reason.
fn asked_to_stop(finished: u32) -> String {
    format!(
        "results/evening-queue.STOP is there, so the queue ends here. Parts finished: {finished}. \
         Parts that stopped: 0. To carry on, start the queue again."
    )
}

#[test]
fn the_evening_queue_plays_its_eight_parts_in_the_order_of_the_plan() {
    let project = ready_for_the_evening();
    let mut evening = make_up_the_evening(&project);
    // Tonight there is a new network. Its matches come after the pair at 2200.
    add_the_new_network(&project);
    make_up_attempt_2(&project, 2200);
    let attempt_2 = ["net-a2-trial", "net-a2-sprt", "net-a2-confirm", &outside_match(2200)].map(String::from);
    evening.splice(3..3, attempt_2);

    // The way it is started for the night: it has to see to it itself that the
    // Mac stays awake. (This `caffeinate` only writes down what it is told.)
    let caffeinate = "#!/bin/bash\nprintf '%s\\n' \"$@\" >>tools/awake.txt\nshift\nexec \"$@\"\n";
    project.write_program("tools/bin/caffeinate", caffeinate.as_bytes());
    let run = project.run_with(&[("TAL_AWAKE", "")], "run-evening-queue.sh", &[], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let this_script = project.root.join("scripts/run-evening-queue.sh");
    assert_eq!(project.read("tools/awake.txt"), format!("-i\n{}\n", this_script.display()));

    assert_eq!(queue_lines(&run.out), evening_log([&[0]; 8]), "{}", run.out);
    assert_eq!(matches_played(&project), evening);
    for id in &evening {
        expect_saved_before_the_match(&project, id);
    }
    // The slow match is the one that was planned for v0.1.0, unchanged.
    let slow = fs::read_to_string(in_real_project("matches/slow-sf2000.conf")).unwrap();
    assert_eq!(project.read(&format!("results/{SLOW_MATCH}/match.conf")), slow);
    // The queue's own files are not for git.
    project.copy_real(".gitignore");
    let own = "results/evening-queue.STOP\nresults/evening-queue.lock\nresults/evening-queue.log";
    assert_eq!(shell(&project, &format!("git check-ignore {}", own.replace('\n', " "))), own);

    // Started again, it plays nothing, and every part still ends well.
    let run = project.run("run-evening-queue.sh", &[], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(queue_lines(&run.out), evening_log([&[0]; 8]), "{}", run.out);
    assert_eq!(matches_played(&project), evening);
}

#[test]
fn a_part_that_stops_does_not_stop_the_rest_of_the_evening() {
    let project = ready_for_the_evening();
    make_up(&project, SLOW_MATCH, "WDL", 60, 0, None);
    let evening = |tries: [&[i32]; 8], reasons: &[&str]| {
        let run = project.run("run-evening-queue.sh", &[], AS_MADE_UP);
        assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
        assert_eq!(queue_lines(&run.out), evening_log(tries), "{}", run.out);
        for reason in reasons {
            assert!(run.out.contains(reason), "{reason}: {}", run.out);
        }
    };

    // The referee breaks off the join, three times. The ladder, the pair and the
    // steps depend on its result, so they are not played. They say why, and are
    // not asked again. The slow match does not depend on it, so it is played. And
    // there is no new network, which is no fault.
    let reasons = [
        "could not play matches/v0.2-net-join.conf to the end (exit code 9)",
        "The join has no result yet, so the candidate is not known.",
        "Attempt 2 has no network",
        "The join has no result yet. Play it first: scripts/run-v02-net.sh join",
    ];
    evening([&[4, 4, 4], &[1], &[1], &[0], &[1], &[1], &[0], &[1]], &reasons);
    assert_eq!(matches_played(&project), [JOIN, JOIN, JOIN, SLOW_MATCH]);
    // It looks twice more, a minute apart, whether the laptop is still quiet,
    // each time before it plays. And it leaves the join alone for a minute, and
    // then for ten.
    assert_eq!(project.read("tools/naps.txt"), "60\n".repeat(2 + 1 + 2) + "600\n" + &"60\n".repeat(8 * 2));

    // The next evening the join goes on where it was. Its pass is held, so the
    // ladder is played but the steps are not. The pair at 2200 is then the same
    // match as the ladder's, so there is nothing left to play for it.
    make_up_test(&project, JOIN, End::Crash);
    make_up_level(&project, 2200, 100, 0);
    let reasons = ["The pair at 2200 is not played", "The join did not pass (it says: HELD (crash or illegal move))."];
    evening([&[0], &[0], &[0], &[0], &[1], &[1], &[0], &[1]], &reasons);
    assert_eq!(matches_played(&project), [JOIN, JOIN, JOIN, SLOW_MATCH, JOIN, &candidate_match(2200)]);
}

/// A new network needs the result of the join, and only its last match needs the
/// ladder. The steps need neither the ladder nor the new network.
#[test]
fn a_ladder_that_is_disturbed_twice_does_not_stop_the_rest_of_the_evening() {
    let project = ready_for_the_evening();
    make_up_the_evening(&project);
    add_the_new_network(&project);
    make_up_attempt_2(&project, 2200);
    let (id, replay) = (&candidate_match(2200), &format!("{}-replay", candidate_match(2200)));
    lose_by(&project, id, 2, "time forfeit", 5);
    make_up_score(&project, replay, 100, 0);
    lose_by(&project, replay, 2, "abandoned", 1);

    // Besides, the referee ends in the middle of the new network's test. That may
    // pass, so the queue asks again, and the test goes on where it was.
    let fault = "case \"$state\" in */net-a2-sprt/*) [ -e tools/once ] || { touch tools/once; exit 1; } ;; esac";
    let run = project.run("run-evening-queue.sh", &[], &format!("{fault}\n{AS_MADE_UP}"));
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(queue_lines(&run.out), evening_log([&[0], &[1], &[1], &[4, 1], &[0], &[0], &[0], &[0]]), "{}", run.out);
    let new_network = ["net-a2-trial", "net-a2-sprt", "net-a2-sprt", "net-a2-confirm"];
    let expected = [&[JOIN, id, replay], &new_network[..], &[STEPS[0].id, STEPS[1].id, SLOW_MATCH, STEPS[2].id]].concat();
    assert_eq!(matches_played(&project), expected);
}

#[test]
fn a_fault_that_passes_does_not_cost_the_evening() {
    let project = ready_for_the_evening();
    let evening = make_up_the_evening(&project);
    // Once, the referee ends in the middle of the join. And when the settings of
    // the ladder are to be saved, another git command is at work, for longer than
    // that script waits. (It asks five times, with four pauses of 5 seconds. Here
    // the other command is over in the first pause after that.)
    let faults = "[ -e tools/first ] || { touch tools/first; exit 1; }\n\
                  [ -e tools/second ] || touch tools/second .git/index.lock\n";
    let over = "[ \"$1\" = 5 ] || [ \"$(grep -cx 5 tools/naps.txt)\" -lt 4 ] || rm -f .git/index.lock";
    let run = project.run_with(&[("MEANWHILE", over)], "run-evening-queue.sh", &[], &format!("{faults}{AS_MADE_UP}"));
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert_eq!(queue_lines(&run.out), evening_log([&[4, 0], &[3, 0], &[0], &[0], &[0], &[0], &[0], &[0]]), "{}", run.out);
    for reason in ["could not play matches/v0.2-net-join.conf to the end", "could not commit matches/v0.2c-ladder-sf2200-fast.conf"] {
        assert!(run.out.contains(reason), "{reason}: {}", run.out);
    }

    // Everything was played, and the join carried on where it was.
    assert_eq!(matches_played(&project)[0], JOIN);
    assert_eq!(matches_played(&project)[1..], evening);
    assert_eq!(project.referee_calls()[1][1], "-config");
}

#[test]
fn the_evening_ends_when_somebody_asks_for_it() {
    let project = ready_for_the_evening();
    let evening = make_up_the_evening(&project);

    // To stop at once, somebody asks for it and then ends the referee. The queue
    // does not take that for a fault and play on.
    let run = project.run("run-evening-queue.sh", &[], &format!("{ASK_TO_STOP}; exit 1"));
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert_eq!(queue_lines(&run.out), ["started", "START the join", &asked_to_stop(0)], "{}", run.out);

    // Started again, it goes on: that request was for the last time. This time
    // the referee is left alone, so the queue ends after the part that is playing.
    let run = project.run("run-evening-queue.sh", &[], &format!("{ASK_TO_STOP}; {AS_MADE_UP}"));
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    let expected = ["started", "START the join", "END   the join: finished", &asked_to_stop(1)];
    assert_eq!(queue_lines(&run.out), expected, "{}", run.out);
    assert_eq!(matches_played(&project), [JOIN, JOIN]);
    assert_eq!(project.referee_calls()[1][1], "-config");

    // And then the rest.
    let run = project.run("run-evening-queue.sh", &[], AS_MADE_UP);
    assert_eq!(queue_lines(&run.out), evening_log([&[0]; 8]), "{}", run.out);
    assert_eq!(matches_played(&project)[1..], evening);
}

/// A project for an evening that begins while these programs are running: one
/// command line for each. The join is made up.
///
/// The real `pgrep` must not answer here, because training data may really be
/// being made on this computer. The stand-in answers from the list in the same
/// way: `-f` looks for the pattern anywhere in a command line, and `-x` wants a
/// program with exactly this name.
fn evening_beside(running: &str) -> Project {
    let project = ready_for_the_evening();
    make_up_test(&project, JOIN, End::Pass);
    let pgrep = "#!/bin/bash\n[ \"$1\" != -x ] || set -- -f \"^([^ ]*/)?$2( |$)\"\ngrep -qE -- \"$2\" tools/running.txt\n";
    project.write_program("tools/bin/pgrep", pgrep.as_bytes());
    project.write("tools/running.txt", running.as_bytes());
    project.write("data/selfplay/THREADS", b"3\n");
    project
}

/// Starts the queue. `meanwhile` is what happens whenever it sleeps. During the
/// join somebody asks it to stop, so nothing else is played.
fn start_the_evening(project: &Project, meanwhile: &str) -> Finished {
    let referee_also = format!("{ASK_TO_STOP}; {AS_MADE_UP}");
    project.run_with(&[("MEANWHILE", meanwhile)], "run-evening-queue.sh", &[], &referee_also)
}

/// The training-data chain in a list of running programs.
const CHAIN: &str = "/bin/bash /home/tal/scripts/gen-selfplay-chain.sh data/bin/tal-gen 2021 6\n\
                     caffeinate -i /home/tal/scripts/gen-selfplay-chain.sh data/bin/tal-gen 2021 6\n";

#[test]
fn the_evening_begins_only_when_no_training_data_is_being_made() {
    // The chain looks for the file STOP after every batch. This batch is finished
    // a minute after the queue has started.
    let project = evening_beside(CHAIN);
    let ends = "[ ! -s tools/running.txt ] || [ ! -f data/selfplay/STOP ] || [ \"$(wc -l <tools/naps.txt)\" -lt 3 ] || \
                { echo 'the chain ends'; : >tools/running.txt; }";
    let run = start_the_evening(&project, ends);
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    let log = without_times(&run.out);
    let checks = [
        "run-v02-net.sh finished: check",
        "Attempt 2 has no network (there is no nets/tal-r2-a2.talnet): it was not trained, or it does not play by the loss rule. \
         Nothing to play.",
    ];
    // Then come the lines about the v0.3 steps.
    let beginning = [
        "evening queue: the training-data chain is running: asking it to stop after its current batch",
        "the chain ends",
        "evening queue: the training-data chain has stopped. Before it can be started again: rm data/selfplay/STOP",
        "evening queue: started",
    ];
    let at = log.iter().position(|line| *line == beginning[0]).unwrap_or_else(|| panic!("{}", run.out));
    assert!(log.starts_with(&checks) && log[at..].starts_with(&beginning), "{}", run.out);
    // Two more minutes go by, until it is clear that the laptop is quiet.
    assert_eq!(project.read("tools/naps.txt"), "60\n".repeat(3 + 2));
    assert_eq!(matches_played(&project), [JOIN], "{}", run.out);

    // One that does not end all night, whatever the reason. Nothing is played
    // beside it.
    let project = evening_beside(CHAIN);
    let run = start_the_evening(&project, "");
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    assert_eq!(queue_lines(&run.out)[1..], ["the training-data chain did not stop within eight hours. Not starting."]);
    assert_eq!(project.read("tools/naps.txt"), "60\n".repeat(8 * 60));
    assert_eq!(matches_played(&project), [""; 0]);

    // While a match is being played nothing is started, and nothing is stopped.
    let project = evening_beside(&format!("/home/tal/tools/fastchess -engine cmd=builds/tal\n{CHAIN}"));
    let run = start_the_evening(&project, "");
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    assert_eq!(queue_lines(&run.out), ["refusing to start: a match (fastchess) is already running."]);
    assert!(!project.exists("data/selfplay/STOP") && !project.exists("tools/naps.txt"));
    assert_eq!(matches_played(&project), [""; 0]);
}

/// A shell that follows the log of the chain, or waits for it to end, has its
/// name in its command line, too. It does not care about the file STOP, so the
/// queue would wait for it all night. (The real `pgrep` answers in the same way as
/// the stand-in.)
#[test]
fn a_program_that_only_mentions_the_chain_does_not_cost_the_evening() {
    let project = evening_beside("/bin/zsh -c tail -f chain.log # scripts/gen-selfplay-chain.sh\n");
    let run = start_the_evening(&project, "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(queue_lines(&run.out)[0], "started", "{}", run.out);
    assert!(!project.exists("data/selfplay/STOP"));
    assert_eq!(matches_played(&project), [JOIN]);
}

#[test]
fn the_queue_runs_only_once_at_a_time() {
    // While the first copy waits for the training data, somebody starts a second
    // one. That does not play, and does not take back the request to stop.
    let project = evening_beside(CHAIN);
    let once = format!("[ -e tools/second.txt ] || {{ {ASK_TO_STOP}; scripts/run-evening-queue.sh >tools/second.txt 2>&1; }}");
    let run = start_the_evening(&project, &once);
    let second = project.read("tools/second.txt");
    assert_eq!(queue_lines(&second), ["refusing to start: another copy of this queue is running already."]);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(queue_lines(&run.out)[1..], [asked_to_stop(0)], "{}", run.out);
    assert_eq!(matches_played(&project), [""; 0]);

    // The queue is killed in the middle of the join. The scripts and the referee
    // that it started live on for a while. They do not keep the next copy from
    // starting, and it carries on with the join.
    let project = ready_for_the_evening();
    make_up_test(&project, JOIN, End::Pass);
    let killed = r#"
        if [ ! -e tools/killed ]; then
            touch tools/killed
            queue=$$
            until /bin/ps -o command= -p "$queue" | grep -q run-evening-queue; do
                [ "$queue" -gt 1 ] || exit 99
                queue=$(($(/bin/ps -o ppid= -p "$queue")))
            done
            kill -9 "$queue"
            scripts/run-evening-queue.sh >tools/second.txt 2>&1
            exit 1
        fi"#;
    let run = project.run("run-evening-queue.sh", &[], &format!("{killed}\n{ASK_TO_STOP}; {AS_MADE_UP}"));
    assert_eq!((run.code, queue_lines(&run.out)), (None, vec!["started", "START the join"]), "{}{}", run.out, run.err);
    let second = project.read("tools/second.txt");
    let expected = ["started", "START the join", "END   the join: finished", &asked_to_stop(1)];
    assert_eq!(queue_lines(&second), expected, "{second}");
    assert_eq!(matches_played(&project), [JOIN, JOIN]);
}

#[test]
fn the_evening_does_not_start_if_something_is_not_in_order() {
    // Every one of these would stop a part in the middle of the night. The queue
    // finds it at once, and before it stops the training-data chain.
    let two_branches = "git checkout -qb other; echo a >x; git add x; git commit -qm a; \
                        git checkout -q main; echo b >x; git add x; git commit -qm b;";
    let slow_settings = "the settings of the slow match, matches/slow-sf2000.conf, must be in git, unchanged.";
    let above = "the line above says why.";
    for (change, complaint, line_above) in [
        ("git checkout -qb other", "git is not on the branch main here", ""),
        ("git checkout -q --detach", "git is not on the branch main here", ""),
        (&format!("{two_branches} ! git merge -q other"), "git has an unfinished merge, cherry-pick or revert here (MERGE_HEAD).", ""),
        (&format!("{two_branches} ! git cherry-pick other"), "git has an unfinished merge, cherry-pick or revert here (CHERRY_PICK_HEAD).", ""),
        ("touch .git/index.lock", "git cannot save anything while .git/index.lock is there.", ""),
        ("echo >>nets/tal-r1-a1.talnet", above, "nets/tal-r1-a1.talnet is not the network of attempt 1"),
        ("echo '# another version' >>tools/bin/stockfish", above, "tools/bin/stockfish is not the one that"),
        ("rm openings/8moves_v3.pgn", above, "Not found: openings/8moves_v3.pgn"),
        ("rm tools/fastchess", above, "/tools/fastchess, the referee."),
        // A new network that is not in git yet, or not in the list of networks, or
        // whose loss cannot be read there.
        ("cp nets/material.talnet nets/tal-r2-a2.talnet", above, "nets/tal-r2-a2.talnet must be in git, unchanged"),
        (
            "cp nets/material.talnet nets/tal-r2-a2.talnet; echo '| 1 | the kept one |' >nets/README.md; git add nets; git commit -qm new",
            above,
            "the table in nets/README.md must have a row for attempt 2",
        ),
        (
            &format!(
                "cp nets/material.talnet {NEW_NETWORK}; echo '| 1 | {PLANNED_NETWORK} | {PLANNED_NETWORK_SHA256} |' >nets/README.md; \
                 echo '| 2 | {NEW_NETWORK} | {MATERIAL_SHA256} | | | 0.6 % |' >>nets/README.md; git add nets; git commit -qm new"
            ),
            above,
            CANNOT_READ_THE_LOSS,
        ),
        ("echo '# changed' >>matches/slow-sf2000.conf", slow_settings, ""),
        ("git rm -q --cached matches/slow-sf2000.conf; git commit -qm removed", slow_settings, ""),
        ("rm builds/tal-v0.1.0", "the program of the slow match is missing: builds/tal-v0.1.0", ""),
        ("cp builds/tal-p2r1 builds/tal-v0.1.0", "builds/tal-v0.1.0 is not the program that played the v0.1.0 ladder.", ""),
        (
            "printf '#!/bin/bash\\necho head\\necho disk 9 9 4999999 9%% /\\n' >tools/bin/df; chmod +x tools/bin/df",
            "less than 5 GB of the disk is free.",
            "",
        ),
        ("printf '#!/bin/bash\\necho Now drawing from Battery Power\\n' >tools/bin/pmset", "the laptop runs on its battery", ""),
    ] {
        let project = evening_beside(CHAIN);
        shell(&project, change);
        let head = shell(&project, "git rev-parse HEAD");
        let run = start_the_evening(&project, "");
        assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{change}: {}", run.out);
        let lines = queue_lines(&run.out);
        assert!(lines.len() == 1 && lines[0].starts_with(&format!("refusing to start: {complaint}")), "{change}: {}", run.out);
        assert!(run.out.contains(line_above), "{change}: {}", run.out);
        assert!(!project.exists("data/selfplay/STOP"), "{change}: it stopped the training data");
        assert_eq!(matches_played(&project), [""; 0], "{change}");
        assert_eq!(shell(&project, "git rev-parse HEAD"), head, "{change}");
    }

    // Another git command that is over after a moment does no harm.
    let project = evening_beside("");
    project.write(".git/index.lock", b"");
    let run = start_the_evening(&project, "rm -f .git/index.lock");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(matches_played(&project), [JOIN]);
}

#[test]
fn no_part_begins_while_the_laptop_is_busy() {
    let project = evening_beside("");
    project.write_program("tools/bin/ps", b"#!/bin/bash\ncat tools/ps.txt\n");
    // Somebody compiles while an engine is still running, stops for a moment, and
    // then runs the tests. The match begins when all of that has been over for two
    // minutes.
    let busy = " 97.3 /Users/tal/.rustup/toolchains/stable/bin/rustc\n 88.0 stockfish\n 87.0 stockfish\n";
    project.write("tools/ps.txt", busy.as_bytes());
    let meanwhile = "case $(($(wc -l <tools/naps.txt))) in 2 | 4) : >tools/ps.txt ;; \
                     3) echo ' 95.0 target/debug/deps/perft-0a1b' >tools/ps.txt ;; esac";
    let run = start_the_evening(&project, meanwhile);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let expected = ["started", "waiting for a quiet laptop. Busy now: rustc, stockfish", "START the join"];
    assert_eq!(queue_lines(&run.out)[..3], expected, "{}", run.out);
    assert_eq!(project.read("tools/naps.txt"), "60\n".repeat(6));
    assert_eq!(matches_played(&project), [JOIN]);

    // The programs of macOS and the apps do not hold a match up, and neither do
    // ours when they only wait. But the log says what was busy.
    let project = evening_beside("");
    project.write_program("tools/bin/ps", b"#!/bin/bash\ncat tools/ps.txt\n");
    let harmless = "250.4 /System/Library/Frameworks/Metadata.framework/Support/mds_stores\n \
                    90.0 /Applications/Claude.app/Contents/MacOS/Claude\n  \
                    8.0 talagentd\n  4.9 /opt/homebrew/bin/stockfish\n  \
                    1.4 /Users/tal/claude.app/Contents/MacOS/claude\n  0.0 cargo\n";
    project.write("tools/ps.txt", harmless.as_bytes());
    let run = start_the_evening(&project, "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(project.read("tools/naps.txt"), "60\n".repeat(2));
    for line in ["START the join (load averages: ", "END   the join: finished (load averages: "] {
        let line = without_times(&run.out).into_iter().find(|l| l.contains(line)).unwrap_or_else(|| panic!("{}", run.out));
        assert!(line.ends_with("; busiest programs: mds_stores 250%, Claude 90%, talagentd 8%)"), "{line}");
    }

    // If it never gets quiet, nothing is played, and after eight hours the queue
    // says so and ends.
    let project = evening_beside("");
    project.write_program("tools/bin/ps", b"#!/bin/bash\ncat tools/ps.txt\n");
    let ours = " 99.0 cargo\n 98.0 /usr/bin/clang\n 97.0 /Library/Developer/Python.app/Contents/MacOS/Python\n 96.0 fastchess\n \
                95.0 builds/tal-p2r1\n 94.0 data/bin/tal-train-0fd8a81\n 93.0 ./passes\n \
                92.0 /Users/tal/my project/target/release/deps/net_eval-1\n 91.0 /private/tmp/a trial/smaller\n \
                90.0 /opt/homebrew/bin/deno\n  5.7 /Users/tal/claude.app/Contents/MacOS/claude\n  5.0 tal\n";
    project.write("tools/ps.txt", ours.as_bytes());
    let run = start_the_evening(&project, "");
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    let names = "cargo, clang, Python, fastchess, tal-p2r1, tal-train-0fd8a81, passes, net_eval-1, smaller, deno, claude, tal";
    let waiting = format!("waiting for a quiet laptop. Busy now: {names}");
    let gives_up = format!(
        "the laptop has been busy for eight hours, now with: {names}. A match would be worth nothing like this, so the queue \
         ends here. Parts finished: 0. Parts that stopped: 0."
    );
    // Every half hour it says that it is still waiting.
    let mut expected = vec!["started"];
    expected.extend([waiting.as_str(); 16]);
    expected.push(&gives_up);
    assert_eq!(queue_lines(&run.out), expected, "{}", run.out);
    assert_eq!(project.read("tools/naps.txt"), "60\n".repeat(8 * 60));
    assert_eq!(matches_played(&project), [""; 0]);
}

/// Running out of games is an answer: the evidence is not strong either way.
/// Stopping before that is none, and nobody knows what the answer would be.
#[test]
fn a_test_that_ended_too_early_is_not_an_answer() {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::TooEarly);
    make_up_level(&project, 2200, 100, 0);
    let run = project.run("run-v02-net.sh", &["join", "ladder"], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    let expected = [
        "the join finished: ENDED TOO EARLY after 300 of at most 4000 games, \
         crashes or illegal moves: 0, losses on time: 0, count agrees with referee: True",
        "the join ended without a decision, but not all its games were played. That is no result. Needs a look.",
    ];
    assert_eq!(without_times(&run.out), expected);
    expect_no_part(&project, &["ladder"], "The join says: ENDED TOO EARLY. Until somebody has looked at that match,");
    expect_no_part(&project, &["rfp"], "The join did not pass (it says: ENDED TOO EARLY)");
    assert_eq!(matches_played(&project), [JOIN]);

    // The same in a step holds up the steps after it.
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    make_up_test(&project, STEPS[0].id, End::TooEarly);
    let run = project.run("run-v02-net.sh", &["join", "rfp", "see"], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    expect_no_part(&project, &["see"], "Step 3 (rfp) comes before 'see' in the plan, and it says: ENDED TOO EARLY.");
    assert_eq!(matches_played(&project), [JOIN, STEPS[0].id]);
}

#[test]
fn the_ladder_does_not_go_on_from_a_match_that_is_not_complete() {
    let id = &candidate_match(2200);
    let ready = || {
        let project = ready_for_the_steps();
        make_up_test(&project, JOIN, End::Pass);
        make_up_level(&project, 2200, 180, 10);
        make_up_level(&project, 2400, 100, 0);
        project
    };
    let complaint = format!(
        "Stopping: not all games of {id} were played, or our count of them does not agree with the referee's. \
         Its score decides nothing until somebody has looked."
    );

    // Not all the games were played, or the referee counted other results.
    let too_few = ready();
    make_up(&too_few, id, "WWWD", 150, 0, None);
    let miscounted = ready();
    let report = format!("tools/{id}.txt");
    let other = miscounted.read(&report).replace("Games: 200, Wins: 180", "Games: 198, Wins: 178");
    miscounted.write(&report, other.as_bytes());
    for project in [too_few, miscounted] {
        let run = project.run("run-v02-net.sh", &["join", "ladder"], AS_MADE_UP);
        assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
        assert!(run.out.contains(&complaint), "{}", run.out);
        assert_eq!(matches_played(&project), [JOIN, id]);
    }

    // The summary of a finished match is gone. A score that cannot be read is not
    // a score of 70% or less.
    let project = ready();
    play_parts(&project, &["join", "ladder"]);
    fs::remove_file(project.root.join(format!("results/{id}/summary.json"))).unwrap();
    let run = project.run("run-v02-net.sh", &["ladder"], AS_MADE_UP);
    assert_eq!(run.code, Some(1), "{}{}", run.out, run.err);
    assert!(run.out.contains(&complaint) && !run.out.contains("Score is not above"), "{}", run.out);
}

/// A loss on time by one side is a win for the other. So the log says by whom.
#[test]
fn the_log_says_who_lost_on_time() {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::LossOnTime);
    let id = candidate_match(2200);
    make_up(&project, &id, "WDLL", 200, 3, None);
    // Stockfish loses three games on time, and Tal one.
    let pgn = format!("tools/{id}.pgn");
    let lost = "[Result \"0-1\"]\n[Termination \"";
    let games = project.read(&pgn).replace("\"abandoned\"", "\"time forfeit\"");
    let games = games.replacen(&format!("{lost}normal\""), &format!("{lost}time forfeit\""), 1);
    project.write(&pgn, games.as_bytes());

    let log = play_parts(&project, &["join", "ladder"]);
    for line in [
        "the join finished: PASS after 300 of at most 4000 games, crashes or illegal moves: 0, \
         losses on time: 1 (1 by Tal-net-without-nullmove-lmr), count agrees with referee: True",
        "candidate's ladder, level 2200 finished: scored 0.375 in 200 games, crashes or illegal moves: 0, \
         losses on time: 4 (3 by Stockfish19-Elo2200, 1 by Tal-net-with-nullmove-lmr), count agrees with referee: True",
    ] {
        assert!(without_times(&log).contains(&line), "{line}\n{log}");
    }
}

/// "Saved before the match" stands in the message of the commit. That would not
/// be true of settings that are written and saved again after the match has
/// begun.
#[test]
fn the_settings_of_a_match_that_has_begun_are_not_saved_again() {
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    play_parts(&project, &["join"]);
    let conf = format!("matches/{JOIN}.conf");
    let complaint = format!("Refusing to run: the match {JOIN} has begun, but its settings, {conf}, are missing from git here, or were changed.");
    let saved = shell(&project, "git rev-parse HEAD");
    for change in [
        format!("rm {conf}"),
        format!("git rm -q {conf}; git commit -qm lost"),
        format!("git rm -q --cached {conf}; git commit -qm lost"),
        format!("echo '# a note' >>{conf}"),
    ] {
        shell(&project, &change);
        let head = shell(&project, "git rev-parse HEAD");
        expect_no_part(&project, &["join"], &complaint);
        assert_eq!(shell(&project, "git rev-parse HEAD"), head, "{change}: it saved them again");
        shell(&project, &format!("git reset -q --hard {saved}"));
    }
    // With the right file back in its place, the result counts again.
    play_parts(&project, &["join"]);
    assert_eq!(matches_played(&project), [JOIN]);
}

/// The record of a match (versions.txt) names a program or a network by its
/// fingerprint. Something for people may follow in the same line, for example
/// the size of the file.
#[test]
fn what_follows_a_fingerprint_in_the_record_makes_no_difference() {
    // The same record, with these lines in place of the original ones.
    let rewrite = |project: &Project, record: &str, [build, network]: [&str; 2], [new_build, new_network]: [String; 2]| {
        let text = project.read(record);
        assert!(text.contains(build) && text.contains(network), "{text}");
        project.write(record, text.replace(build, &new_build).replace(network, &new_network).as_bytes());
        text
    };
    let with_sizes = |[build, network]: [&str; 2]| {
        let (name, sha256) = network.split_once(" sha256 ").unwrap();
        [
            [format!("{build} (1234567 bytes)"), format!("{network} (788864 bytes)")],
            [format!("{build}, 1234567 bytes"), format!("{name} (788864 bytes) sha256 {sha256}")],
            [format!("{build}\n  size:       1234567 bytes"), format!("{name}, 788864 bytes, sha256 {sha256}")],
        ]
    };

    // run-v02-net.sh, after the join.
    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    play_parts(&project, &["join"]);
    let record = &format!("results/{JOIN}/versions.txt");
    let network = format!("{PLANNED_NETWORK} sha256 {PLANNED_NETWORK_SHA256}");
    let named = [PLANNED_BUILD_SHA256, network.as_str()];
    for new in with_sizes(named) {
        let original = rewrite(&project, record, named, new);
        play_parts(&project, &["join"]);
        project.write(record, original.as_bytes());
    }
    // But a longer fingerprint or name is another one.
    let not_ours = "that match was not played by builds/tal-p2r1";
    for new in [
        [format!("{PLANNED_BUILD_SHA256}0"), network.clone()],
        [PLANNED_BUILD_SHA256.to_string(), format!("{network}0")],
        [PLANNED_BUILD_SHA256.to_string(), network.replace(".talnet", ".talnet2")],
        [PLANNED_BUILD_SHA256.to_string(), network.replace(".talnet", "-talnet")],
    ] {
        let original = rewrite(&project, record, named, new);
        expect_no_part(&project, &["join"], not_ours);
        project.write(record, original.as_bytes());
    }

    // run-net-experiment.sh, after the trial. The test itself is not made up here,
    // so that is where it stops if the record of the trial is accepted.
    let project = ready_for_an_experiment(RIGHT_BENCH);
    make_up(&project, "net-a1-trial", "WDL", 20, 0, None);
    assert_eq!(project.run("run-net-experiment.sh", &EXPERIMENT, AS_MADE_UP).code, Some(4));
    let record = "results/net-a1-trial/versions.txt";
    let build = fingerprint(&project.root.join("builds/frozen"));
    let network = format!("nets/constant.talnet sha256 {CONSTANT_SHA256}");
    let named = [build.as_str(), network.as_str()];
    for new in with_sizes(named) {
        let original = rewrite(&project, record, named, new);
        let run = project.run("run-net-experiment.sh", &EXPERIMENT, AS_MADE_UP);
        assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{}", run.out);
        assert!(run.out.contains("could not play matches/net-a1-sprt.conf to the end"), "{}", run.out);
        project.write(record, original.as_bytes());
    }
    let original = rewrite(&project, record, named, [build.clone(), format!("{network}0")]);
    expect_no_experiment(&project, &EXPERIMENT, "that match was not played by nets/constant.talnet");
    project.write(record, original.as_bytes());
}

/// Only one git command at a time can change what is going to be saved. It keeps
/// the others out with the file index.lock, for a moment. Then neither `git add`
/// nor `git commit` can do anything, and the scripts have to try both again.
#[test]
fn another_git_command_does_not_cost_the_evening() {
    let over = ("MEANWHILE", "rm .git/index.lock");

    let project = ready_for_the_steps();
    make_up_test(&project, JOIN, End::Pass);
    project.write_program("tools/bin/sleep", SLEEP.as_bytes());
    project.write(".git/index.lock", b"");
    let run = project.run_with(&[over], "run-v02-net.sh", &["join"], AS_MADE_UP);
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert_eq!((matches_played(&project), project.read("tools/naps.txt")), (vec![JOIN.to_string()], "5\n".to_string()));

    // The older scripts save their settings in the same way. (The referee breaks
    // off the first match here.)
    let project = ready_for_an_experiment(RIGHT_BENCH);
    project.write_program("tools/bin/sleep", SLEEP.as_bytes());
    project.write(".git/index.lock", b"");
    let run = project.run_with(&[over], "run-net-experiment.sh", &EXPERIMENT, "exit 3");
    assert_eq!(run.code, Some(4), "{}{}", run.out, run.err);
    assert_eq!((matches_played(&project), project.read("tools/naps.txt")), (vec!["net-a1-trial".to_string()], "5\n".to_string()));

    // The settings of step 0 of v0.2 are in git from the start. The other command
    // is at work when those of step 1 are to be saved.
    let (project, steps) = ready_for_the_v0_2_steps();
    project.write_program("tools/bin/sleep", SLEEP.as_bytes());
    let variables = [over, ("TAL_V02_LAST_STEP", "1")];
    let referee_also = format!("[ -e tools/once ] || touch tools/once .git/index.lock; {AS_MADE_UP}");
    let run = project.run_with(&variables, "run-v02-steps.sh", &[], &referee_also);
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert_eq!((matches_played(&project), project.read("tools/naps.txt")), (vec![V0_2_CHECK.to_string(), steps[0].clone()], "5\n".to_string()));
}
