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
