//! Tests for the scripts that turn saved games into the numbers of `RESULTS.md`.
//!
//! A mistake in one of them would become a mistake in the public record. Each
//! has a self-test that tries it on tiny made-up matches. Here those are run, so
//! that `scripts/check.sh` runs them too.

#![cfg(unix)]

mod common;

use std::path::Path;
use std::process::Command;

use common::{finish, Finished};

/// Runs a script of this project that has to work.
fn run(script: &str, words: &[&str]) -> Finished {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts").join(script);
    let mut command = Command::new("python3");
    // -B: leave no files of Python's own beside the scripts.
    command.args(["-I", "-B"]).arg(script).args(words);
    let run = finish(command, "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    run
}

#[test]
fn the_report_on_one_match_passes_its_self_test() {
    run("report-match.py", &["--self-test"]);
}

#[test]
fn the_comparison_of_matches_passes_its_self_test() {
    run("compare-matches.py", &["--self-test"]);
}

/// `RESULTS.md`, `LEARNING.md` and `JOURNAL.md` quote these figures. They have to
/// be what the script works out from the games that are saved in git.
#[test]
fn the_comparisons_that_the_documents_quote_come_from_the_saved_games() {
    // How much the first network gained against the same opponent.
    let step = run("compare-matches.py", &["v0.1.0-vs-sf19-elo2000-fast", "net-a1-vs-sf19-elo2000-fast"]).out;
    let step = step.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(step.contains("changes by +248 (95% interval +162 to +358)."), "{step}");

    // How much slower Tal 0.1.0 was on the evening of 23 December than on the
    // morning after, when it played the match that is named last here.
    let ladder = [
        "v0.1.0-vs-sf19-elo1320-fast",
        "v0.1.0-vs-sf19-elo1600-fast-replay",
        "v0.1.0-vs-sf19-elo1800-fast",
        "v0.1.0-vs-sf19-elo2000-fast",
    ];
    let run = run("compare-matches.py", &ladder);
    for (name, slower) in ladder.into_iter().zip(["15.0% slower", "24.3% slower", "0.7% slower"]) {
        assert!(run.line(&format!("| `{name}`")).contains(slower), "{}", run.out);
    }
}
