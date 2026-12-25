//! Tests for the `bench` command and the rest of the command line.
//!
//! `bench` searches twelve fixed positions and counts how many positions the
//! search visits in total. That number is a fingerprint: it changes if the
//! search or the evaluation behaves differently in any way.

mod common;

use common::*;

/// With no network loaded, Tal must search exactly as it did before networks
/// existed. This is number 13 on the list in section 7 of
/// `docs/phase2-design.md`.
///
/// These totals come from the program as it was before the first line of
/// network code went into it. Its full `bench`, at depth 9, gives 236,965,677:
/// the number of version 0.1.0. That takes half a minute, so it is checked
/// by `scripts/check.sh`, and these smaller ones are checked here.
#[test]
fn without_a_network_the_search_is_exactly_the_old_one() {
    let totals =
        [(1, 4_103), (2, 10_167), (3, 36_208), (4, 134_211), (5, 594_203), (6, 2_168_915)];
    for (depth, total) in totals {
        let run = tal(&["bench", &depth.to_string()], "");
        assert_eq!(run.code, Some(0), "{}", run.err);
        assert_eq!(run.line("total "), format!("total {total} nodes"), "at depth {depth}");
        assert_eq!(run.line("evaluation: "), format!("evaluation: {HAND_TYPED}"));
        assert!(!run.out.contains("network"), "{}", run.out);
    }
}

/// The same for every search switch that the program has. These totals also come
/// from the program as it was before networks, so this shows two things: `bench`
/// really uses the switches that are set, and each of them does what it did.
#[test]
fn bench_with_a_switch_changed_is_exactly_the_old_one_too() {
    // Each total differs from the one with all switches at their defaults:
    // 4,103 at depth 1, 134,211 at depth 4 and 594,203 at depth 5.
    for (switch, value, depth, total) in [
        ("UseNullMove", "true", 5, 385_365),
        ("UseLateMoveReductions", "true", 5, 244_452),
        ("UseReverseFutility", "true", 5, 591_679),
        ("UseAspiration", "true", 5, 544_379),
        ("UseSee", "true", 5, 389_799),
        ("UseQuiescence", "false", 5, 417_216),
        ("UseHashTable", "false", 4, 162_067),
        // Without move ordering even the shallowest search is huge.
        ("UseMoveOrdering", "false", 1, 6_972_177),
    ] {
        let run = tal(&[&format!("setoption name {switch} value {value}"), &format!("bench {depth}")], "");
        assert_eq!(run.code, Some(0), "{}", run.err);
        assert_eq!(run.line("total "), format!("total {total} nodes"), "{switch} {value}, depth {depth}");
    }
}

const NULL: &str = "UseNullMove";
const REDUCTIONS: &str = "UseLateMoveReductions";
const REVERSE_FUTILITY: &str = "UseReverseFutility";
const ASPIRATION: &str = "UseAspiration";
const SEE: &str = "UseSee";
const HOPELESS: &str = "UseHopelessMoves";
const HISTORY: &str = "UseBetterHistory";
const CLOCK: &str = "UseBetterClock";
const NEWER_SWITCHES: [&str; 8] =
    [NULL, REDUCTIONS, REVERSE_FUTILITY, ASPIRATION, SEE, HOPELESS, HISTORY, CLOCK];

/// The bench total with this evaluation (a network file, or `<empty>` for the
/// hand-typed one) and these switches on. All other newer switches are set to
/// off, so the result does not depend on the defaults.
fn total(net: &str, on: &[&str], depth: u32) -> u64 {
    let mut commands = vec![format!("setoption name EvalFile value {net}")];
    commands
        .extend(NEWER_SWITCHES.map(|switch| format!("setoption name {switch} value {}", on.contains(&switch))));
    commands.push(format!("bench {depth}"));
    let run = tal(&commands.iter().map(String::as_str).collect::<Vec<_>>(), "");
    assert_eq!(run.code, Some(0), "{}", run.err);
    run.line("total ").split(' ').nth(1).unwrap().parse().unwrap()
}

/// Switches that act together, with the hand-typed evaluation and with a
/// network. All these totals come from the program as it was before the
/// techniques of `docs/v0.3-search-steps.md` went into it (commit 13f53b7).
/// So with those switched off, Tal still visits exactly the same positions,
/// whichever of the older techniques are on.
#[test]
fn without_the_v03_switches_every_combination_is_exactly_the_old_one() {
    check_totals(&[
        (&[NULL], 3_130_608, 503_401),
        (&[REDUCTIONS], 1_330_627, 475_362),
        (&[NULL, REDUCTIONS], 877_176, 293_847),
        (&[NULL, REDUCTIONS, REVERSE_FUTILITY], 555_890, 222_536),
        (&[NULL, REDUCTIONS, SEE], 656_404, 160_203),
        (&[NULL, REDUCTIONS, ASPIRATION], 863_124, 290_994),
        (&[NULL, REDUCTIONS, REVERSE_FUTILITY, ASPIRATION, SEE], 415_747, 101_638),
    ]);
}

/// Fingerprints of the techniques in `docs/v0.3-search-steps.md` as they were
/// when they were written. A match tests one exact behaviour. If one of these
/// numbers changes, that is not what was tested any more.
#[test]
fn the_v03_switches_still_do_what_they_did_when_they_were_written() {
    check_totals(&[
        (&[REDUCTIONS, HOPELESS], 411_359, 132_132),
        (&[REDUCTIONS, HISTORY], 1_234_252, 498_576),
        (&[NULL, REDUCTIONS, HOPELESS], 348_334, 175_701),
        (&[NULL, REDUCTIONS, HISTORY], 871_883, 293_550),
        (&[NULL, REDUCTIONS, REVERSE_FUTILITY, SEE, HOPELESS, HISTORY], 145_550, 47_657),
        (&[NULL, REDUCTIONS, REVERSE_FUTILITY, ASPIRATION, SEE, HOPELESS, HISTORY], 157_543, 47_613),
        // `bench` searches to a fixed depth, without a clock. So the clock
        // switch must not make a difference: neither with everything else on
        // nor with everything else off.
        (&NEWER_SWITCHES, 157_543, 47_613),
        (&[CLOCK], 9_653_702, 1_703_795),
        (&[], 9_653_702, 1_703_795),
    ]);
}

/// Each line: the switches that are on, the bench total at depth 7 with the
/// hand-typed evaluation, and the one at depth 6 with a small network.
fn check_totals(lines: &[(&[&str], u64, u64)]) {
    let folder = TemporaryFolder::new();
    let net = folder.write("material.talnet", &material_network().to_bytes());
    for &(on, hand_typed, network) in lines {
        assert_eq!(total("<empty>", on, 7), hand_typed, "{on:?}, hand-typed");
        assert_eq!(total(&net, on, 6), network, "{on:?}, with a network");
    }
}

#[test]
fn bench_uses_the_network_that_is_loaded_and_says_so() {
    let folder = TemporaryFolder::new();
    let bytes = material_network().to_bytes();
    let path = folder.write("material.talnet", &bytes);
    let load = format!("setoption name EvalFile value {path}");
    let label = format!("evaluation: network {path}, checksum {}", checksum_in(&bytes));

    // Three ways to ask for the same thing.
    let runs = [
        uci(&[&load, "bench 3", "quit"]),
        tal(&["bench", "3", "--net", &path], ""),
        tal(&[&load, "bench 3"], ""),
        tal(&["bench", "--net", &path, "3"], ""),
    ];
    for run in &runs {
        assert_eq!(run.code, Some(0), "{}", run.err);
        assert_eq!(run.line("evaluation: "), label);
        assert_eq!(run.line("depth "), "depth 3");
        assert_eq!(run.line("total "), runs[0].line("total "));
        assert_eq!(run.line("network scores "), runs[0].line("network scores "));
    }
    // A different evaluation leads the search to different positions.
    assert_ne!(runs[0].line("total "), "total 36208 nodes");
}

/// The small form of a network file is only another way to store the same
/// network. So a search with it has to visit exactly the same positions. The
/// checksums differ, and that is how to see which of the two files was used.
///
/// The totals at depth 9 are 186,210,678 for the first network and 193,121,326 for
/// the second one, with either file. That takes too long for a test that runs
/// every time, so these are smaller. They come from the program as it was
/// before it knew the small form (commit e61564b).
#[test]
fn the_small_file_of_a_network_is_searched_exactly_like_the_big_one() {
    // The newer switches of that program, by name. `NEWER_SWITCHES` grows with
    // every new technique, and then its totals are others.
    let the_newer_ones = [NULL, REDUCTIONS, REVERSE_FUTILITY, ASPIRATION, SEE, HOPELESS, HISTORY, CLOCK];
    let folder = TemporaryFolder::new();
    for (name, bytes, only_the_old_switches, with_the_newer_ones) in [
        ("tal-r1-a1", [197_420, 95_420], 1_782_392, 226_987),
        ("tal-r2-a2", [197_420, 97_102], 1_835_183, 205_516),
    ] {
        let files = network_of_the_project(name);
        assert_eq!(files.each_ref().map(|file| file.len()), bytes);
        let paths = [("big", &files[0]), ("small", &files[1])]
            .map(|(form, file)| folder.write(&format!("{name}-{form}.talnet"), file));
        let labels = [0, 1].map(|form| {
            let run = tal(&["bench", "1", "--net", &paths[form]], "");
            let expected = format!("evaluation: network {}, checksum {}", paths[form], checksum_in(&files[form]));
            assert_eq!(run.line("evaluation: "), expected);
            checksum_in(&files[form])
        });
        assert_ne!(labels[0], labels[1]);
        for path in &paths {
            assert_eq!(total(path, &[], 6), only_the_old_switches, "{path}");
            assert_eq!(total(path, &the_newer_ones, 8), with_the_newer_ones, "{path}");
        }
    }
}

#[test]
fn bench_warns_about_a_network_that_is_slower_than_it_has_to_be() {
    // `bench` is where people look for the speed, so it has to say so if a
    // network is slow for a reason that could be avoided.
    let folder = TemporaryFolder::new();
    let fine = folder.write("fine.talnet", &material_network().to_bytes());
    let mut net = material_network();
    net.output_weights[1][77] = -129;
    let slow = folder.write("slow.talnet", &net.to_bytes());

    let run = tal(&["bench", "2", "--net", &fine], "");
    assert!(!run.out.contains("WARNING"), "{}", run.out);
    for run in [
        tal(&["bench", "2", "--net", &slow], ""),
        // Loaded before, so only what comes after the first line counts.
        uci(&[&format!("setoption name EvalFile value {slow}"), "bench 2", "quit"]),
    ] {
        assert_eq!(run.code, Some(0), "{}", run.err);
        let (_, bench) = run.out.split_once("\nevaluation: network ").expect("the first line of the bench");
        assert!(bench.lines().any(|line| line.starts_with("WARNING: this network is slow")), "{}", run.out);
    }
    let run = tal(&["bench", "2"], "");
    assert!(!run.out.contains("WARNING"), "{}", run.out);
}

#[test]
fn bench_goes_back_to_the_old_count_when_the_network_is_gone() {
    let folder = TemporaryFolder::new();
    let path = folder.write("material.talnet", &material_network().to_bytes());
    let load = format!("setoption name EvalFile value {path}");
    let run = uci(&[&load, "setoption name EvalFile value <empty>", "bench 4", "quit"]);
    assert_eq!(run.line("evaluation: "), format!("evaluation: {HAND_TYPED}"));
    assert_eq!(run.line("total "), "total 134211 nodes");
}

#[test]
fn a_command_line_that_makes_no_sense_is_refused() {
    let folder = TemporaryFolder::new();
    let path = folder.write("material.talnet", &material_network().to_bytes());
    let bench_with_net = format!("bench 2 --net {path}");
    let cases: [(&[&str], &str); 22] = [
        (&["--help"], "'--help'"),
        (&["benhc"], "'benhc'"),
        (&["bench", "abc"], "'abc'"),
        (&["bench", "0"], "'0'"),
        (&["bench", "-3"], "'-3'"),
        (&["bench", "2", "3"], "'3'"),
        (&["bench", "2", "--nett", &path], "'--nett'"),
        (&["bench", "2", "--net"], "--net needs"),
        (&["bench", "2", "--net", ""], "--net needs"),
        (&["bench", "2", "--net", &path, "--net", &path], "'--net'"),
        // This is how to ask for no network. After --net it makes no sense, and
        // it must not lead to a bench of the hand-typed evaluation.
        (&["bench", "2", "--net", "<empty>"], "--net needs"),
        (&["bench abc"], "'abc'"),
        // Written as one command there is no --net. Ignoring it would bench the
        // hand-typed evaluation and look like a success.
        (&[&bench_with_net], "'--net'"),
        (&["bench 2 --net no-such-file.talnet"], "'--net'"),
        (&["bench 2 3"], "'3'"),
        (&["perft", "abc"], "'abc'"),
        (&["perft", "2", "3"], "'3'"),
        // A misspelt option must not lead to a run with the wrong evaluation.
        (&["setoption name EvalFiel value x", "bench 2"], "'evalfiel'"),
        (&["setoption EvalFile x", "bench 2"], "setoption name <name> value <value>"),
        // Nor must a value that means nothing: the bench would run without the
        // setting that was asked for.
        (&["setoption name UseNullMove value yes", "bench 2"], "'yes'"),
        (&["setoption name Hash value 8MB", "bench 2"], "'8MB'"),
        (&["setoption name Move Overhead value", "bench 2"], "whole number"),
    ];
    for (args, complaint) in cases {
        let run = tal(args, "");
        assert_eq!(run.code, Some(2), "{args:?} gave:\n{}{}", run.out, run.err);
        assert!(run.err.contains(complaint), "{args:?} complained: {}", run.err);
        assert!(run.err.contains("usage:"), "{args:?} complained: {}", run.err);
        assert!(!run.out.contains("total"), "{args:?} ran a bench anyway:\n{}", run.out);
    }
}

#[test]
fn bench_with_a_network_that_is_not_there_fails() {
    let run = tal(&["bench", "2", "--net", "no-such-file.talnet"], "");
    assert_eq!(run.code, Some(1));
    assert!(run.line("info string ERROR: ").contains("no-such-file.talnet"));
    assert!(!run.out.contains("total"), "{}", run.out);
}

#[test]
fn the_other_command_line_forms_still_work() {
    // 8,902 positions after three half-moves: a published number.
    assert_eq!(tal(&["perft", "3"], "").line("Nodes searched"), "Nodes searched: 8902");
    let run = tal(&["position startpos moves e2e4", "go depth 2"], "");
    assert_eq!(run.code, Some(0));
    assert!(run.line("bestmove ").len() >= "bestmove e7e5".len());
}
