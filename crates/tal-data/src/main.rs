//! `tal-data`: prepares training data for Tal's neural network.
//!
//! This file only reads the command line and starts the right command. The
//! work is done in the library next to it. What the commands must do is
//! fixed in `docs/phase2-design.md`, section 5.

use std::io::{stdin, BufRead, BufReader, ErrorKind, IsTerminal, Write};
use std::path::Path;
use std::process::exit;

use tal_data::args::{number, Args};
use tal_data::blocklist::BlockList;
use tal_data::console::remark;
use tal_data::filter::{self, Settings};
use tal_data::input::InputFile;
use tal_data::point_of_view::ScoresFrom;
use tal_data::shuffle::VALIDATION_SET;
use tal_data::stream::Report;
use tal_data::{openings, pool, shuffle, stats, survey};

const OVERVIEW: &str = "\
tal-data: prepares training data for Tal's neural network.

Usage:  tal-data <command> [options]

Commands:
  blocklist        list the test-opening positions that training must skip
  survey-lichess   describe the Lichess evaluations file, without writing data
  filter-lichess   turn the Lichess evaluations file into training examples
  shuffle          put the filtered examples into one file, in random order
  pool             put Tal's games against itself into one file, in random order
  stats            describe a file of training examples
  dump             print the first examples of a file, to check them by eye

They are listed in the order they are used. The Lichess file and Tal's own games
are two separate sources: 'pool' does for the games what the three commands
before it do for the Lichess file. Every option takes a value.
Unknown options are refused. No command ever overwrites a file. Exit code 0
means success, 1 means the job failed, 2 means the command line was wrong.
";

const BLOCKLIST_HELP: &str = "\
tal-data blocklist <openings.pgn> [--out FILE] [--results FOLDER]

  Plays through every game of the test opening file and writes the key of
  every position reached, so that training can skip those positions. The key
  of each position's mirror image (colours swapped, board flipped top to
  bottom) is written too, because the network cannot tell the two apart.
  Every move must fit exactly one legal move. The openings of all saved match
  games must turn out to be on the list. Otherwise nothing is written.

  <openings.pgn>     the test openings, openings/8moves_v3.pgn
  --out FILE         where to write the list (default: data/blocklist.bin)
  --results FOLDER   where the saved matches are: every games.pgn one folder
                     below this one is checked (default: results)
";

const SURVEY_HELP: &str = "\
tal-data survey-lichess [--stop-after N] [--blocklist FILE]

  Reads the Lichess evaluations file, unpacked, from standard input:

    zstd -dc lichess_db_eval.jsonl.zst | tal-data survey-lichess

  Prints the number of lines, how many positions each rule for keeping them
  would drop, how deep the positions were searched, and whose point of view
  the scores are from. Writes no files. Fails if more than 1% of the lines
  cannot be read, if the input ends in the middle of a line, or if the point
  of view is not clear. Do not run filter-lichess on a file that fails here.

  A damaged download makes zstd stop early. That is noticed unless the cut
  falls exactly between two lines. So compare the number of lines read with
  the number of positions given on the download page.

  --stop-after N     read only the first N lines
  --blocklist FILE   the list made by 'tal-data blocklist'. Without it the
                     positions on it are not counted, and the report says so
";

const FILTER_HELP: &str = "\
tal-data filter-lichess --blocklist FILE --min-depth N --point-of-view WHOSE
                        --seed N --out FOLDER
                        --input-name TEXT --input-date DAY --input-bytes N
                        --input-sha256 HEX --expect-lines N

  Reads the Lichess evaluations file, unpacked, from standard input:

    zstd -dc lichess_db_eval.jsonl.zst | tal-data filter-lichess ...

  Keeps the positions that pass every rule of section 5.3 of
  docs/phase2-design.md and deals them at random into 64 bucket files of
  32-byte records. FOLDER/manifest.txt says how they were made. Run
  'tal-data shuffle' next.

  While reading, the point of view of the scores is checked against the data.
  If it contradicts the setting or is not clear, if more than 1% of the lines
  cannot be read, if the input ends in the middle of a line, or if the number
  of lines is not the expected one, the command fails and the manifest says
  INVALID. A wrong point of view and too many unreadable lines are looked for
  after every million lines, and end the run right there.

  Only the unpacked text arrives here, not the file itself. So you have to say
  which file it is. All of it goes into the manifest.

  --blocklist FILE       the list made by 'tal-data blocklist'
  --min-depth N          drop positions searched less than N deep (0 to 255)
  --point-of-view WHOSE  'white' or 'mover', as found by survey-lichess
  --seed N               decides the random choice of bucket
  --out FOLDER           where the buckets go; must be empty or not exist yet
  --input-name TEXT      name of the downloaded file, without folders
  --input-date DAY       when it was last updated, as the download page says,
                         written like 2026-12-02
  --input-bytes N        its size in bytes, still packed (ls -l)
  --input-sha256 HEX     its SHA-256 fingerprint, still packed (shasum -a 256)
  --expect-lines N       how many lines it must have. There is one for each
                         position, and the download page gives their number
";

const SHUFFLE_HELP: &str = "\
tal-data shuffle --in FOLDER --seed N --out FILE

  Loads the 64 buckets made by filter-lichess one at a time, shuffles each one
  and writes them all into one file, the pool. The pool is then in random order
  as a whole. Needs as much memory as the largest bucket and 10 MB more.

  The last 1,000,000 records of a pool are the validation set, which is never
  trained on. The report and the manifest say how many of its positions also
  occur in the rest of the pool, with other castling rights for example, or
  mirrored. The network is not really tested on those.

  Refuses buckets whose manifest does not say VALID or that are not exactly
  what the filter wrote. FILE.manifest.txt tells the whole story of the data,
  with the settings of the filter and the SHA-256 fingerprint of the pool.

  --in FOLDER   the folder filled by 'tal-data filter-lichess'
  --seed N      decides the order
  --out FILE    the pool, for example data/lichess-pool.bin
";

const POOL_HELP: &str = "\
tal-data pool --out FILE --seed N --blocklist FILE [--validation-files N]
              [--counter-limit N] BATCH...

  Turns batches of Tal's games against itself, as written by tal-gen, into one
  file in random order, the pool that tal-train reads. All batches have to be
  given at once. Their order does not matter: the program puts them in order.

  * Every batch must fit the manifest next to it. Files that are not finished
    (.part), damaged, or given twice are refused. So are scores that make no
    sense: from another depth than the manifest says, beyond its limit, or not in
    line with how the games ended.
  * Positions on the block-list are dropped. A batch may be older than the list.
  * Positions close to the 50-move rule are dropped from old batches. A game is
    drawn when both sides have made 50 moves without a capture or a pawn move.
    Stockfish moves its scores towards 0 as that comes nearer. The network does
    not see the count, so to it these scores are simply wrong. Since the evening
    of 24 December 2026 tal-gen always tells Stockfish that the count is 0, and
    says so in the manifest. Nothing is dropped from batches with that line, nor
    from the batches that are kept apart (see below).
  * Repeated positions are dropped, all but the first. A position and its
    mirror image count as the same, because the network cannot tell them apart.
    Batches that are kept apart come first, then those with the line about the
    count, because their scores are better, then the old ones. Within each group
    the names decide. The report says how many repeats had a score more than 100
    centipawns (one pawn) away from the one that was kept. This shows how much
    the scores can be trusted.
  * The rest is shuffled. The same batches, options and block-list always give
    the same pool, byte for byte.

  The trainer judges the network by the last records of the pool, which it does
  not train on. They mean little if they come from the same games as the rest.
  With --validation-files, whole batches are kept apart and put at the end. The
  manifest says how many records that are, and tal-train goes by it. Pools that
  keep the same batches apart, with the same block-list and seed, end with
  exactly the same records. So networks trained on them can be compared by their
  loss there.

  FILE.manifest.txt says how the pool was made. 30 million records take about
  250 MB of memory. The batches that are kept apart need their size on top.

  BATCH...               the files, for example data/selfplay/*.bin
  --out FILE             the pool, for example data/selfplay-pool.bin
  --seed N               decides the order
  --blocklist FILE       the list made by 'tal-data blocklist'
  --validation-files N   keep this many batches apart, the last ones by name
                         (default: 0). Names are compared letter by letter, so
                         sf10-seed1.bin comes before sf8-seed1.bin
  --counter-limit N      where the count matters, drop positions that came N or
                         more half-moves after the last capture or pawn move
                         (default: 40). A half-move is one turn of one player.
                         The count is worked out from the order of the batch.
                         With 'none' nothing is dropped. That is how pools were
                         made before the evening of 24 December 2026
";

const STATS_HELP: &str = "\
tal-data stats <records.bin> [--blocklist FILE]

  Describes a file of 32-byte training examples: how many there are, and how
  their scores, numbers of pieces, depths, sides to move, sources and results
  are spread. Works on buckets, pools and self-play files.

  --blocklist FILE   the list made by 'tal-data blocklist'. Fails if a position
                     in the file is on it. Such a file must not be used for
                     training
";

const DUMP_HELP: &str = "\
tal-data dump <records.bin> [--count N]

  Prints the first examples of a file as score, depth and position (in FEN
  notation), to check them by eye.

  --count N   how many to print (default: 10)
";

/// One command: its name, its options, its help and what it does.
struct Command {
    name: &'static str,
    options: &'static [&'static str],
    help: &'static str,
    run: fn(&Args) -> Result<(), Failure>,
}

const COMMANDS: [Command; 7] = [
    Command { name: "blocklist", options: &["--out", "--results"], help: BLOCKLIST_HELP, run: blocklist },
    Command {
        name: "survey-lichess",
        options: &["--stop-after", "--blocklist"],
        help: SURVEY_HELP,
        run: survey_lichess,
    },
    Command {
        name: "filter-lichess",
        options: &[
            "--blocklist",
            "--min-depth",
            "--point-of-view",
            "--seed",
            "--out",
            "--input-name",
            "--input-date",
            "--input-bytes",
            "--input-sha256",
            "--expect-lines",
        ],
        help: FILTER_HELP,
        run: filter_lichess,
    },
    Command { name: "shuffle", options: &["--in", "--seed", "--out"], help: SHUFFLE_HELP, run: shuffle },
    Command {
        name: "pool",
        options: &["--out", "--seed", "--blocklist", "--validation-files", "--counter-limit"],
        help: POOL_HELP,
        run: pool,
    },
    Command { name: "stats", options: &["--blocklist"], help: STATS_HELP, run: stats },
    Command { name: "dump", options: &["--count"], help: DUMP_HELP, run: dump },
];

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

fn survey_lichess(args: &Args) -> Result<(), Failure> {
    args.no_words().map_err(usage)?;
    let stop_after = match args.optional("--stop-after") {
        Some(text) => Some(number("--stop-after", text).map_err(usage)?),
        None => None,
    };
    let blocklist = optional_blocklist(args)?;
    let report = survey::run(piped_input()?, stop_after, blocklist.as_ref()).map_err(Failure::Job)?;
    conclude(report)
}

fn filter_lichess(args: &Args) -> Result<(), Failure> {
    args.no_words().map_err(usage)?;
    let settings = Settings {
        blocklist: args.required("--blocklist").map_err(usage)?.into(),
        min_depth: number("--min-depth", args.required("--min-depth").map_err(usage)?).map_err(usage)?,
        scores_from: ScoresFrom::from_word(args.required("--point-of-view").map_err(usage)?).map_err(usage)?,
        seed: number("--seed", args.required("--seed").map_err(usage)?).map_err(usage)?,
        out: args.required("--out").map_err(usage)?.into(),
        input: InputFile::from_args(args).map_err(usage)?,
    };
    conclude(filter::run(piped_input()?, &settings).map_err(Failure::Job)?)
}

fn shuffle(args: &Args) -> Result<(), Failure> {
    args.no_words().map_err(usage)?;
    let folder = args.required("--in").map_err(usage)?;
    let seed = number("--seed", args.required("--seed").map_err(usage)?).map_err(usage)?;
    let out = args.required("--out").map_err(usage)?;
    show(&shuffle::run(Path::new(folder), seed, Path::new(out), VALIDATION_SET).map_err(Failure::Job)?)
}

fn pool(args: &Args) -> Result<(), Failure> {
    let batches = args.one_or_more_words("the batch files made by tal-gen").map_err(usage)?;
    let validation_files = args.optional("--validation-files").unwrap_or("0");
    let counter_limit = match args.optional("--counter-limit") {
        None => Some(pool::COUNTER_LIMIT),
        Some("none") => None,
        // Somebody who writes 0 may well mean "no limit", and would get the
        // opposite.
        Some("0") => {
            return Err(usage(
                "--counter-limit 0 would drop every position of the old batches. To drop none, say 'none'".to_string(),
            ))
        }
        Some(text) => Some(number("--counter-limit", text).map_err(usage)?),
    };
    let settings = pool::Settings {
        out: args.required("--out").map_err(usage)?.into(),
        seed: number("--seed", args.required("--seed").map_err(usage)?).map_err(usage)?,
        blocklist: args.required("--blocklist").map_err(usage)?.into(),
        validation_files: number("--validation-files", validation_files).map_err(usage)?,
        counter_limit,
        pile_size: pool::PILE_SIZE,
    };
    show(&pool::run(batches, &settings).map_err(Failure::Job)?)
}

fn stats(args: &Args) -> Result<(), Failure> {
    let file = args.one_word("a file of training examples").map_err(usage)?;
    let blocklist = optional_blocklist(args)?;
    conclude(stats::stats(Path::new(file), blocklist.as_ref()).map_err(Failure::Job)?)
}

fn dump(args: &Args) -> Result<(), Failure> {
    let file = args.one_word("a file of training examples").map_err(usage)?;
    let count = number("--count", args.optional("--count").unwrap_or("10")).map_err(usage)?;
    stats::dump(Path::new(file), count, print).map_err(Failure::Job)
}

/// The block-list, for the commands that can do without one.
fn optional_blocklist(args: &Args) -> Result<Option<BlockList>, Failure> {
    args.optional("--blocklist").map(|path| openings::load_list(Path::new(path))).transpose().map_err(Failure::Job)
}

/// The text another program pipes in. If nobody does, waiting for it would
/// look as if this program had frozen.
fn piped_input() -> Result<impl BufRead, Failure> {
    if stdin().is_terminal() {
        return Err(usage("nothing is piped in. Use: zstd -dc FILE | tal-data ...".to_string()));
    }
    // Reading a megabyte at a time costs far less than many small reads.
    Ok(BufReader::with_capacity(1 << 20, stdin().lock()))
}

/// Shows a report, then fails if it lists problems.
fn conclude(report: Report) -> Result<(), Failure> {
    show(&report.text)?;
    if report.problems.is_empty() {
        Ok(())
    } else {
        Err(Failure::Job(report.problems.join("\ntal-data: FAILED: ")))
    }
}

/// Prints a piece of text. Answers `false` if whoever was reading has stopped
/// (as `head` does after a few lines). That is not an error.
fn print(text: &str) -> Result<bool, String> {
    match std::io::stdout().lock().write_all(text.as_bytes()) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Ok(false),
        Err(e) => Err(format!("cannot print the report: {e}")),
    }
}

/// Prints a finished report.
fn show(text: &str) -> Result<(), Failure> {
    print(text).map(drop).map_err(Failure::Job)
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
                remark(&format!("tal-data: cannot read '{}' on the command line", word.to_string_lossy()));
                exit(2);
            }
        }
    }
    match run(&words) {
        Ok(()) => {}
        Err(Failure::Usage(problem)) => {
            remark(&format!("tal-data: {problem}\nRun 'tal-data --help' for all commands and options."));
            exit(2);
        }
        Err(Failure::Job(problem)) => {
            remark(&format!("tal-data: FAILED: {problem}"));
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
