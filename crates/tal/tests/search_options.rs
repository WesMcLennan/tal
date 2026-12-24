//! Tests for the switches of the newest search techniques, from the outside:
//! the way a chess app or a match referee sets them.

mod common;

use common::*;
use tal_core::eval::AnyEval;
use tal_core::position::Position;
use tal_core::search::{Features, Limits, SearchControl, Searcher};

const NEWEST: [&str; 3] = ["UseHopelessMoves", "UseBetterHistory", "UseBetterClock"];

/// The number after this word in what Tal printed about its last pass.
fn last_pass(run: &Finished, word: &str) -> u64 {
    let line = run.out.lines().filter(|line| line.starts_with("info depth ")).last();
    let line = line.unwrap_or_else(|| panic!("no pass in:\n{}\n{}", run.out, run.err));
    line.split(' ').skip_while(|&found| found != word).nth(1).unwrap().parse().unwrap()
}

#[test]
fn the_newest_switches_are_announced_with_their_defaults() {
    let defaults = Features::default();
    let run = uci(&["uci", "quit"]);
    for (switch, on) in NEWEST.iter().zip([defaults.hopeless_moves, defaults.better_history, defaults.better_clock]) {
        let line = format!("option name {switch} type check default {on}");
        assert!(run.has_line(&line), "'{line}' is missing in:\n{}", run.out);
    }
}

#[test]
fn the_newest_switches_can_be_set_and_nonsense_is_refused() {
    for switch in NEWEST {
        for value in ["true", "false"] {
            let run = tal(&[&format!("setoption name {switch} value {value}")], "");
            assert_eq!(run.code, Some(0), "{switch} {value}: {}", run.err);
        }
        let run = tal(&[&format!("setoption name {switch} value maybe")], "");
        assert_eq!(run.code, Some(2), "{switch}");
        assert!(run.err.contains("'maybe'"), "{}", run.err);
    }
}

/// Each switch must turn on its own technique and not another one. So with a
/// switch set by its name, the program must visit exactly as many positions as
/// the search does when it is asked for that technique directly. (With a fixed
/// depth the clock changes nothing. Its switch has a test of its own below.)
#[test]
fn a_switch_turns_on_its_own_technique() {
    struct NoClock;
    impl SearchControl for NoClock {
        fn elapsed_ms(&self) -> u64 {
            0
        }
        fn stop_requested(&self) -> bool {
            false
        }
    }
    let visited = |features| {
        let mut searcher = Searcher::new(AnyEval::default(), 1);
        searcher.features = features;
        let limits = Limits { depth: Some(7), ..Limits::default() };
        searcher.search(&Position::startpos(), &[], &limits, &NoClock, &mut |_| {}).nodes
    };
    let reductions = Features { late_move_reductions: true, ..Features::default() };
    for (switch, technique) in [
        ("UseHopelessMoves", Features { hopeless_moves: true, ..reductions }),
        ("UseBetterHistory", Features { better_history: true, ..reductions }),
    ] {
        let on = format!("setoption name {switch} value true");
        let run = tal(
            &["setoption name Hash value 1", "setoption name UseLateMoveReductions value true", &on, "go depth 7"],
            "",
        );
        assert_eq!(run.code, Some(0), "{}", run.err);
        let nodes = last_pass(&run, "nodes");
        assert_eq!(nodes, visited(technique), "{switch}");
        assert_ne!(nodes, visited(reductions), "{switch} makes no difference here");
    }
}

#[test]
fn tal_plays_on_a_clock_with_all_of_them_on() {
    let mut commands: Vec<String> = ["UseNullMove", "UseLateMoveReductions", "UseReverseFutility", "UseSee"]
        .iter()
        .chain(&NEWEST)
        .map(|switch| format!("setoption name {switch} value true"))
        .collect();
    // Two moves of one game, so the second search starts with what is left of
    // the first one's history table.
    commands.push(String::from("position startpos moves e2e4"));
    commands.push(String::from("go wtime 2000 btime 2000 winc 100 binc 100"));
    commands.push(String::from("position startpos moves e2e4 e7e5 g1f3"));
    commands.push(String::from("go wtime 2000 btime 1900 winc 100 binc 100"));
    let run = tal(&commands.iter().map(String::as_str).collect::<Vec<_>>(), "");
    assert_eq!(run.code, Some(0), "{}", run.err);
    let answers: Vec<&str> = run.out.lines().filter(|line| line.starts_with("bestmove ")).collect();
    assert_eq!(answers.len(), 2, "{}", run.out);
    assert!(!answers.contains(&"bestmove 0000"), "{}", run.out);
}

/// Without an increment the better clock keeps back the delay of 30 moves.
/// Here one delay is a second and 30 seconds are left, so it plans with the
/// least it allows itself, a tenth: 100 ms for this move and never more than
/// 400. The old rule keeps back one delay and thinks for at least 483 ms.
#[test]
fn only_the_better_clock_keeps_time_back_for_later_moves() {
    for better in [true, false] {
        let switch = format!("setoption name UseBetterClock value {better}");
        let run = tal(&["setoption name Move Overhead value 1000", &switch, "go wtime 30000 btime 30000"], "");
        assert_eq!(run.code, Some(0), "{}", run.err);
        // When did the last pass end? The start position has no forced mate
        // and more than one move, so nothing but the clock ends the search.
        let time = last_pass(&run, "time");
        assert_eq!(time < 483, better, "{switch}: {time} ms");
        assert!(run.line("bestmove ").len() >= "bestmove e2e4".len());
    }
}
