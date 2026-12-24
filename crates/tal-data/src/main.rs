//! `tal-data`: prepares training data for Tal's neural network.
//!
//! This file only reads the command line and starts the right command. The
//! work is done in the library next to it. What the commands must do is
//! fixed in `docs/phase2-design.md`, section 5.

use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::exit;

use tal_data::args::Args;
use tal_data::openings;

const OVERVIEW: &str = "\
tal-data: prepares training data for Tal's neural network.

Usage:  tal-data <command> [options]

Commands:
  blocklist        list the test-opening positions that training must skip

Every option takes a value. Unknown options are refused. No command ever
overwrites a file. Exit code 0 means success, 1 means the job failed, 2 means
the command line was wrong.
";

const BLOCKLIST_HELP: &str = "\
tal-data blocklist <openings.pgn> [--out FILE] [--results FOLDER]

  Plays through every game of the test opening file and writes the key of
  every position reached, so that training can skip those positions. Every
  move must fit exactly one legal move. The openings of all saved match games
  must turn out to be on the list. Otherwise nothing is written.

  <openings.pgn>     the test openings, openings/8moves_v3.pgn
  --out FILE         where to write the list (default: data/blocklist.bin)
  --results FOLDER   where the saved matches are: every games.pgn one folder
                     below this one is checked (default: results)
";

/// One command: its name, its options, its help and what it does.
struct Command {
    name: &'static str,
    options: &'static [&'static str],
    help: &'static str,
    run: fn(&Args) -> Result<(), Failure>,
}

const COMMANDS: [Command; 1] =
    [Command { name: "blocklist", options: &["--out", "--results"], help: BLOCKLIST_HELP, run: blocklist }];

/// Why a command stopped. A wrong command line and a failed job get
/// different exit codes, so that scripts can tell them apart.
enum Failure {
    Usage(String),
    Job(String),
}

/// Marks a mistake in the command line.
fn usage(problem: String) -> Failure {
    Failure::Usage(problem)
}

fn blocklist(args: &Args) -> Result<(), Failure> {
    let opening_file = args.one_word("the opening file, for example openings/8moves_v3.pgn").map_err(usage)?;
    let out = args.optional("--out").unwrap_or("data/blocklist.bin");
    let results = args.optional("--results").unwrap_or("results");
    show(&openings::run(Path::new(opening_file), Path::new(results), Path::new(out)).map_err(Failure::Job)?)
}

/// Prints a finished report. If whoever is reading stops early (as `head`
/// does), that is not an error.
fn show(text: &str) -> Result<(), Failure> {
    match std::io::stdout().lock().write_all(text.as_bytes()) {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => Err(Failure::Job(format!("cannot print the report: {e}"))),
        _ => Ok(()),
    }
}

fn full_help() -> String {
    let mut text = String::from(OVERVIEW);
    for command in &COMMANDS {
        text.push('\n');
        text.push_str(command.help);
    }
    text
}

fn run(words: &[String]) -> Result<(), Failure> {
    let Some(name) = words.first() else {
        return Err(usage("no command given".to_string()));
    };
    if name == "--help" || name == "-h" || name == "help" {
        return show(&full_help());
    }
    let Some(command) = COMMANDS.iter().find(|command| command.name == name) else {
        return Err(usage(format!("there is no command '{name}'")));
    };
    if words[1..].iter().any(|word| word == "--help" || word == "-h") {
        return show(command.help);
    }
    let args = Args::parse(&words[1..], command.options).map_err(|e| usage(format!("{name}: {e}")))?;
    (command.run)(&args)
}

fn main() {
    let mut words = Vec::new();
    for word in std::env::args_os().skip(1) {
        match word.into_string() {
            Ok(word) => words.push(word),
            Err(word) => {
                eprintln!("tal-data: cannot read '{}' on the command line", word.to_string_lossy());
                exit(2);
            }
        }
    }
    match run(&words) {
        Ok(()) => {}
        Err(Failure::Usage(problem)) => {
            eprintln!("tal-data: {problem}");
            eprintln!("Run 'tal-data --help' for all commands and options.");
            exit(2);
        }
        Err(Failure::Job(problem)) => {
            eprintln!("tal-data: FAILED: {problem}");
            exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_and_option_is_in_the_help() {
        for command in &COMMANDS {
            assert!(OVERVIEW.contains(&format!("\n  {} ", command.name)), "{}", command.name);
            assert!(command.help.starts_with(&format!("tal-data {} ", command.name)));
            for option in command.options {
                assert!(command.help.contains(&format!("\n  {option} ")), "{} {option}", command.name);
            }
        }
    }
}
