//! `tal-exam`: finds positions in which Tal's move is worse than the move a
//! grandmaster played.
//!
//! This file only reads the command line and starts the right command. The work
//! is done in the library next to it (`lib.rs` says what is where).

use std::fs::File;
use std::io::{stdin, BufReader, IsTerminal};
use std::path::PathBuf;
use std::process::exit;

use tal_data::args::{number, Args};
use tal_data::console::{print, remark};
use tal_exam::{pick, report, run};

const OVERVIEW: &str = "\
tal-exam: finds positions in which Tal's move is worse than a grandmaster's.

Usage:  tal-exam <command> [options]

Commands, in the order they are used:
  pick     take one position from each of many games between grandmasters
  run      let Tal choose a move in each, and let Stockfish score both moves
  report   say in plain words what came out

This is no measure of strength. Whether one version of Tal is better than
another is decided by a match, and by nothing else. And the positions must
never be used for training.

Every option takes a value. Unknown options are refused. Nothing is overwritten.
Exit code 0 means success, 1 means the job failed, 2 means the command line was
wrong.
";

const PICK_HELP: &str = "\
tal-exam pick --games FILE --seed N --out FILE [--blocklist FILE]

  Reads games in PGN, the usual text format, and takes one position from each
  game that fits: ordinary chess from the normal starting position, both players
  with the title GM (grandmaster), and at least 30 full moves. The position is
  drawn at random, after move 10 and at least 10 half-moves before the end. (A
  half-move is one turn of one player.) It is written down together with the
  move the grandmaster played and what identifies the game.

  The monthly files of Lichess (database.lichess.org, 'broadcasts') are packed.
  Unpack them on the way:

    zstd -dc FILE.pgn.zst | tal-exam pick --games - --seed 1 --out FILE

  Says how many games were read, kept and skipped, and why. The same seed and
  games always give the same positions.

  --games FILE       the games. A single - means: from standard input
  --seed N           decides which position is drawn from each game
  --out FILE         where to write the positions, as text, one line for each
  --blocklist FILE   the test openings, made by 'tal-data blocklist'. Positions
                     on it are left out (default: data/blocklist.bin)
";

const RUN_HELP: &str = "\
tal-exam run --positions FILE --out FILE [--nodes N] [--net FILE]
             [--engine PROGRAM] [--depth N] [--threads N] [--first N]

  In each position Tal chooses a move by searching a fixed number of positions,
  without a clock. Then the judge scores the position after Tal's move and the
  position after the grandmaster's move. The judge is another engine, normally
  Stockfish: a separate program, with one thread and 16 MB of memory, that
  searches to a fixed depth.

  The loss is the score after the grandmaster's move minus the score after Tal's
  move, from the side of the player to move, in centipawns (100 are about one
  pawn). Each score counts for at most 1000 in either direction, and a forced
  checkmate counts as 1000. If the grandmaster's move already scores more than
  300 in either direction, the position is marked as decided, and the report
  leaves it out of the averages.

  Can be stopped at any time. The same command goes on where it stopped, but
  only with the same settings and the same program. The number of threads may
  change. It makes no difference to the results.

  --positions FILE   made by 'tal-exam pick'
  --out FILE         where to write the results, as text, one line for each
                     position
  --nodes N          positions Tal searches for every move (default: 200000)
  --net FILE         evaluate with this network. Without it, Tal uses its
                     hand-typed evaluation
  --engine PROGRAM   the judge (default: stockfish)
  --depth N          how many half-moves deep the judge searches (default: 14)
  --threads N        positions to work on at the same time (default: 1). Every
                     thread keeps one processor core busy
  --first N          only the first N positions, for a trial. The full run can
                     go on from there
";

const REPORT_HELP: &str = "\
tal-exam report --results FILE --out FILE

  Writes a page in markdown (text with a few marks for headings and tables): how
  often Tal chose the grandmaster's move, the average and the median loss, how
  often Tal's move was much worse or better, the same split by stage of the game
  and by kind of move, the 50 worst cases, and winning positions that Tal gave
  away. If the run is not finished, the page is made from what there is, and
  says so.

  --results FILE   made by 'tal-exam run'
  --out FILE       where to write the page, for example exam.md
";

/// Every thread starts a judge of its own, which needs memory and a processor
/// core. More than this can only be a typing mistake.
const MOST_THREADS: usize = 256;

/// One command: its name, its options, its help and what it does.
struct Command {
    name: &'static str,
    options: &'static [&'static str],
    help: &'static str,
    run: fn(&Args) -> Result<String, Failure>,
}

const COMMANDS: [Command; 3] = [
    Command {
        name: "pick",
        options: &["--games", "--seed", "--out", "--blocklist"],
        help: PICK_HELP,
        run: pick,
    },
    Command {
        name: "run",
        options: &["--positions", "--out", "--nodes", "--net", "--engine", "--depth", "--threads", "--first"],
        help: RUN_HELP,
        run,
    },
    Command { name: "report", options: &["--results", "--out"], help: REPORT_HELP, run: report },
];

/// Why a command stopped. A wrong command line and a failed job get different
/// exit codes, so that scripts can tell them apart.
enum Failure {
    Usage(String),
    Job(String),
}

/// Marks a mistake in the command line.
fn usage(problem: String) -> Failure {
    Failure::Usage(problem)
}

fn pick(args: &Args) -> Result<String, Failure> {
    args.no_words().map_err(usage)?;
    let games = args.required("--games").map_err(usage)?;
    let settings = pick::Settings {
        seed: number("--seed", args.required("--seed").map_err(usage)?).map_err(usage)?,
        blocklist: args.optional("--blocklist").unwrap_or("data/blocklist.bin").into(),
        out: args.required("--out").map_err(usage)?.into(),
    };
    // Reading a megabyte at a time costs far less than many small reads.
    let summary = if games == "-" {
        if stdin().is_terminal() {
            // Waiting for input would look as if the program had frozen.
            return Err(usage(
                "nothing is piped in. Use: zstd -dc FILE | tal-exam pick --games - ...".to_string(),
            ));
        }
        pick::run(BufReader::with_capacity(1 << 20, stdin().lock()), &settings)
    } else {
        let file = File::open(games).map_err(|e| Failure::Job(format!("cannot open {games}: {e}")))?;
        pick::run(BufReader::with_capacity(1 << 20, file), &settings)
    };
    summary.map_err(Failure::Job)
}

fn run(args: &Args) -> Result<String, Failure> {
    args.no_words().map_err(usage)?;
    let or = |name: &str, default: &str| args.optional(name).unwrap_or(default).to_string();
    let settings = run::Settings {
        positions: args.required("--positions").map_err(usage)?.into(),
        out: args.required("--out").map_err(usage)?.into(),
        nodes: at_least_one("--nodes", &or("--nodes", "200000"))?,
        net: args.optional("--net").map(PathBuf::from),
        engine: or("--engine", "stockfish"),
        depth: at_least_one("--depth", &or("--depth", "14"))?,
        threads: at_least_one("--threads", &or("--threads", "1"))?,
        first: args.optional("--first").map(|text| at_least_one("--first", text)).transpose()?,
    };
    if settings.threads > MOST_THREADS {
        return Err(usage(format!("--threads must be at most {MOST_THREADS}")));
    }
    run::run(&settings).map_err(Failure::Job)
}

fn report(args: &Args) -> Result<String, Failure> {
    args.no_words().map_err(usage)?;
    let settings = report::Settings {
        results: args.required("--results").map_err(usage)?.into(),
        out: args.required("--out").map_err(usage)?.into(),
    };
    report::run(&settings).map_err(Failure::Job)
}

/// Reads a number for which 0 makes no sense.
fn at_least_one<T: std::str::FromStr + Default + PartialEq>(name: &str, text: &str) -> Result<T, Failure> {
    let value = number(name, text).map_err(usage)?;
    if value == T::default() {
        return Err(usage(format!("{name} must be at least 1")));
    }
    Ok(value)
}

fn answer(words: &[String]) -> Result<String, Failure> {
    let Some(name) = words.first() else {
        return Err(usage("no command given".to_string()));
    };
    if name == "--help" || name == "-h" || name == "help" {
        let helps: String = COMMANDS.iter().map(|command| format!("\n{}", command.help)).collect();
        return Ok(OVERVIEW.to_string() + &helps);
    }
    let Some(command) = COMMANDS.iter().find(|command| command.name == name) else {
        return Err(usage(format!("there is no command '{name}'")));
    };
    if words[1..].iter().any(|word| word == "--help" || word == "-h") {
        return Ok(command.help.to_string());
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
                remark(&format!("tal-exam: cannot read '{}' on the command line", word.to_string_lossy()));
                exit(2);
            }
        }
    }
    match answer(&words) {
        Ok(text) => print(&text),
        Err(Failure::Usage(problem)) => {
            remark(&format!("tal-exam: {problem}\nRun 'tal-exam --help' for all commands and options."));
            exit(2);
        }
        Err(Failure::Job(problem)) => {
            remark(&format!("tal-exam: FAILED: {problem}"));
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
            assert!(command.help.starts_with(&format!("tal-exam {} ", command.name)));
            for option in command.options {
                assert!(command.help.contains(&format!("\n  {option} ")), "{} {option}", command.name);
            }
            // Lines must fit a normal terminal window.
            assert!(command.help.lines().all(|line| line.chars().count() <= 80), "{}", command.name);
        }
    }
}
