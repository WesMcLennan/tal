//! Reading the command line, and the help text.
//!
//! Nothing is guessed. An unknown flag, a flag given twice, a missing value
//! or a number out of range stops the program before any work is done. A
//! typing mistake that was quietly ignored could cost days.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::PathBuf;

use crate::game::{MAX_HALF_MOVES, SCORE_LIMIT};
use crate::label::LABEL_HASH_MB;
use crate::opening::{OPENING_HALF_MOVES, OPENING_LIMIT};

pub const DEFAULT_NODES: u64 = 5_000;
pub const DEFAULT_THREADS: u64 = 1;
/// The same as the `tal` program's own default.
pub const DEFAULT_HASH_MB: u64 = 16;
pub const DEFAULT_LABEL_TIMEOUT: u64 = 60;

/// The flags that are followed by a value.
const FLAGS_WITH_VALUE: [&str; 12] = [
    "--out",
    "--games",
    "--seed",
    "--blocklist",
    "--nodes",
    "--threads",
    "--hash",
    "--net",
    "--opponent",
    "--label-engine",
    "--label-depth",
    "--label-timeout",
];

/// The flags that stand alone.
const FLAGS_ALONE: [&str; 1] = ["--no-blocklist"];

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Help,
    Selfplay(Settings),
}

/// Everything a run of self-play needs to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The file to write the positions to.
    pub out: PathBuf,
    pub games: u64,
    pub seed: u64,
    /// The list of positions that must not be saved. `None` only if the user
    /// said `--no-blocklist` in so many words.
    pub blocklist: Option<PathBuf>,
    /// Positions searched for every move.
    pub nodes: u64,
    /// Games played at the same time.
    pub threads: usize,
    /// Size of the search's memory in megabytes.
    pub hash_mb: usize,
    /// A network to evaluate with, instead of the hand-typed evaluation.
    pub net: Option<PathBuf>,
    /// Mixed games: the network plays only one side of every game, and the
    /// hand-typed evaluation the other. Never without a network.
    pub mixed: bool,
    /// Another engine to score the saved positions, if any.
    pub label: Option<LabelSettings>,
}

/// How to use a label engine: another program whose scores are stored
/// instead of Tal's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabelSettings {
    /// The program to start: a file, or a name to look for on the PATH (the
    /// list of folders the computer searches for programs).
    pub program: String,
    /// How many half-moves ahead it must search every position.
    pub depth: u8,
    /// Give up if it says nothing for this long. This cannot change any
    /// score, only end a run that would otherwise hang for ever.
    pub timeout_seconds: u64,
}

/// Reads the command line (without the program's own name).
pub fn read(args: &[String]) -> Result<Request, String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(Request::Help);
    }
    match args.first().map(String::as_str) {
        Some("help") => Ok(Request::Help),
        Some("selfplay") => read_settings(&args[1..]).map(Request::Selfplay),
        Some(other) => Err(format!("unknown command '{other}'. The only command is 'selfplay'")),
        None => Err(String::from("no command given. The only command is 'selfplay'")),
    }
}

fn read_settings(args: &[String]) -> Result<Settings, String> {
    let flags = split_flags(args)?;
    let required = |flag: &str| flags.get(flag).ok_or_else(|| format!("{flag} is missing. It has no default"));

    let blocklist = match (flags.get("--blocklist"), flags.contains_key("--no-blocklist")) {
        (Some(file), false) => Some(PathBuf::from(file)),
        (None, true) => None,
        (Some(_), true) => return Err(String::from("--blocklist and --no-blocklist contradict each other")),
        (None, false) => {
            return Err(String::from(
                "say which positions must be left out: --blocklist <file>. If you really want data that may \
                 contain positions from the test openings, say --no-blocklist",
            ))
        }
    };

    Ok(Settings {
        out: PathBuf::from(required("--out")?),
        games: whole_number("--games", required("--games")?, 1..=u64::MAX)?,
        seed: whole_number("--seed", required("--seed")?, 0..=u64::MAX)?,
        blocklist,
        nodes: number_or(&flags, "--nodes", 1..=u64::MAX, DEFAULT_NODES)?,
        threads: number_or(&flags, "--threads", 1..=256, DEFAULT_THREADS)? as usize,
        hash_mb: number_or(&flags, "--hash", 1..=1024, DEFAULT_HASH_MB)? as usize,
        net: flags.get("--net").map(PathBuf::from),
        mixed: wants_mixed_games(&flags)?,
        label: read_label_settings(&flags)?,
    })
}

/// Whether the network gets the hand-typed evaluation as its opponent.
fn wants_mixed_games(flags: &BTreeMap<String, String>) -> Result<bool, String> {
    let Some(opponent) = flags.get("--opponent") else { return Ok(false) };
    if opponent != "hand-typed" {
        return Err(format!("the only opponent there is for --opponent is 'hand-typed', got '{opponent}'"));
    }
    if !flags.contains_key("--net") {
        return Err(String::from("--opponent only makes sense together with --net"));
    }
    Ok(true)
}

fn read_label_settings(flags: &BTreeMap<String, String>) -> Result<Option<LabelSettings>, String> {
    let Some(program) = flags.get("--label-engine") else {
        // These would do nothing on their own. Whoever wrote them expects
        // labels, and would not get any.
        for flag in ["--label-depth", "--label-timeout"] {
            if flags.contains_key(flag) {
                return Err(format!("{flag} only makes sense together with --label-engine"));
            }
        }
        return Ok(None);
    };
    let Some(depth) = flags.get("--label-depth") else {
        return Err(String::from("--label-engine also needs --label-depth. It has no default"));
    };
    Ok(Some(LabelSettings {
        program: program.clone(),
        depth: whole_number("--label-depth", depth, 1..=255)? as u8,
        timeout_seconds: number_or(flags, "--label-timeout", 1..=86_400, DEFAULT_LABEL_TIMEOUT)?,
    }))
}

/// Sorts the arguments into flags and their values.
fn split_flags(args: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut flags = BTreeMap::new();
    let mut rest = args.iter();
    while let Some(flag) = rest.next() {
        let value = if FLAGS_ALONE.contains(&flag.as_str()) {
            String::new()
        } else if FLAGS_WITH_VALUE.contains(&flag.as_str()) {
            match rest.next() {
                Some(value) if !value.is_empty() && !value.starts_with("--") => value.clone(),
                _ => return Err(format!("{flag} needs a value after it")),
            }
        } else {
            return Err(format!("unknown setting '{flag}'"));
        };
        if flags.insert(flag.clone(), value).is_some() {
            return Err(format!("{flag} was given twice"));
        }
    }
    Ok(flags)
}

fn number_or(
    flags: &BTreeMap<String, String>,
    flag: &str,
    allowed: RangeInclusive<u64>,
    default: u64,
) -> Result<u64, String> {
    match flags.get(flag) {
        Some(text) => whole_number(flag, text, allowed),
        None => Ok(default),
    }
}

fn whole_number(flag: &str, text: &str, allowed: RangeInclusive<u64>) -> Result<u64, String> {
    let number: u64 = text
        .parse()
        .map_err(|_| format!("{flag} needs a whole number written in plain digits, got '{text}'"))?;
    if allowed.contains(&number) {
        Ok(number)
    } else {
        Err(format!("{flag} must be from {} to {}, got {number}", allowed.start(), allowed.end()))
    }
}

/// The text `tal-gen --help` prints. The numbers in it come from the code, so
/// they cannot go out of date.
pub fn help() -> String {
    format!(
        "\
tal-gen: makes training positions by having Tal play itself.

USAGE
  tal-gen selfplay --out <file> --games <number> --seed <number>
                   (--blocklist <file> | --no-blocklist) [more settings]
  tal-gen --help

WHAT IT DOES
  Plays many fast games of Tal against Tal. Each game starts with
  {OPENING_HALF_MOVES} random half-moves (a half-move is one turn of one player). An opening
  is redrawn if the game is already over, or if a quick search scores it more
  than {OPENING_LIMIT} centipawns from level (100 centipawns = one pawn). After that both
  sides search a fixed number of positions for every move. No clock is
  involved.

  A game ends by checkmate, stalemate, the 50-move rule, threefold
  repetition, too few pieces left to give checkmate, or after {MAX_HALF_MOVES}
  half-moves, which counts as a draw.

  A position is saved if the side to move is not in check, the move chosen is
  not a capture or a promotion, the search finished at least one depth, its
  score is not a forced checkmate and is within {SCORE_LIMIT} centipawns, and the
  position is not on the block-list. The random opening moves are never saved.

SETTINGS THAT MUST BE GIVEN
  --out <file>          Where to write the positions. Nothing is overwritten:
                        if the file is already there, the program stops.
  --games <number>      How many games to play.
  --seed <number>       The starting number for all random choices. The same
                        seed, settings and version of Tal always give the same
                        file. Use a new seed for every batch: the same seed
                        again makes the same games again.
  --blocklist <file>    The list of positions that must never be used for
                        training, because Tal is tested on them. Made with
                        'tal-data blocklist'. Their mirror images (colours
                        swapped, board flipped) are left out too: a network
                        cannot tell the two apart.
  --no-blocklist        Use no list. This has to be said out loud, so that it
                        cannot happen by accident.

SETTINGS THAT HAVE A DEFAULT
  --nodes <number>      Positions searched for every move, and for the quick
                        check of each opening. Default {DEFAULT_NODES}.
  --threads <number>    Games to play at the same time. Default {DEFAULT_THREADS}. The output
                        is the same whatever you choose.
  --hash <megabytes>    Size of the search's memory, per game. Default {DEFAULT_HASH_MB}.
                        Part of the settings: changing it changes the games.
  --net <file>          Evaluate with this network (.talnet file). Default:
                        the hand-typed evaluation.
  --opponent hand-typed
                        Mixed games: the network plays only one side, and the
                        hand-typed evaluation plays the other. The network has
                        White in the first game, Black in the second, White in
                        the third and so on. Each side has a memory of its own
                        (--hash megabytes each). An opening is played only if
                        both sides find it level. Without --label-engine, the
                        scores come from both evaluations: each is that of the
                        side to move. Must be given with --net.
                        Default: the network plays both sides.

SCORES FROM ANOTHER ENGINE (called a label engine)
  --label-engine <program>
                        Let this program, for example 'stockfish', score every
                        saved position again, and store its score and depth
                        instead of Tal's. It does not choose any moves.
                        Positions it scores as a forced checkmate or beyond
                        {SCORE_LIMIT} centipawns are dropped, and so are those where
                        its own best move is a capture or a promotion.
                        One copy is started per thread. It is spoken to in
                        UCI, told to use one thread and {LABEL_HASH_MB} MB of memory, and
                        to forget everything before each game. Its name and
                        version go into the manifest, because another version
                        gives other scores.
  --label-depth <number>
                        How many half-moves ahead it searches each position.
                        Must be given with --label-engine.
  --label-timeout <seconds>
                        Stop the run if the label engine says nothing for this
                        long. Default {DEFAULT_LABEL_TIMEOUT}. Does not change any score.

WHAT IT WRITES
  <file>                The positions, 32 bytes each, in the order the games
                        were played. They are not shuffled. The layout is in
                        docs/phase2-design.md, section 5.1.
  <file>.manifest.txt   Plain text: every setting, and counts of everything
                        that happened. Keep it with the data.
  <file>.part           The unfinished data while the program is running. If
                        a run is interrupted this is left behind. Do not
                        train on it. Delete it before running again.

BEFORE TRAINING ON IT
  Some of the data must be set aside, to check the network on positions it was
  not trained on. Set aside whole files, made with seeds of their own, and
  never single positions. Two positions of the same game are often only a move
  or two apart. A network that has merely memorised the games would do well on
  single positions taken from them, and the check would not notice.

EXIT CODES
  0 all went well, 1 something went wrong, 2 the command was not understood.

EXAMPLES
  tal-gen selfplay --out data/selfplay-1.bin --games 10000 --seed 1 \\
      --blocklist data/blocklist.bin --threads 5

  tal-gen selfplay --out data/labelled-2.bin --games 1000 --seed 2 \\
      --blocklist data/blocklist.bin --threads 5 \\
      --label-engine stockfish --label-depth 8

  tal-gen selfplay --out data/mixed-3.bin --games 1000 --seed 3 \\
      --blocklist data/blocklist.bin --threads 5 \\
      --net nets/tal-r1-a1.talnet --opponent hand-typed
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    fn settings(text: &str) -> Settings {
        match read(&words(text)) {
            Ok(Request::Selfplay(settings)) => settings,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn problem(text: &str) -> String {
        match read(&words(text)) {
            Err(problem) => problem,
            Ok(request) => panic!("accepted {text}: {request:?}"),
        }
    }

    const MINIMAL: &str = "selfplay --out a.bin --games 10 --seed 7 --no-blocklist";

    #[test]
    fn a_minimal_command_uses_the_defaults() {
        let expected = Settings {
            out: PathBuf::from("a.bin"),
            games: 10,
            seed: 7,
            blocklist: None,
            nodes: 5_000,
            threads: 1,
            hash_mb: 16,
            net: None,
            mixed: false,
            label: None,
        };
        assert_eq!(settings(MINIMAL), expected);
    }

    #[test]
    fn every_setting_is_read_in_any_order() {
        let read = settings(
            "selfplay --opponent hand-typed --net n.talnet --label-timeout 9 --hash 32 --label-depth 12 \
             --threads 3 --nodes 800 --label-engine stockfish --blocklist b.bin --seed 0 --games 2 --out c",
        );
        let expected = Settings {
            out: PathBuf::from("c"),
            games: 2,
            seed: 0,
            blocklist: Some(PathBuf::from("b.bin")),
            nodes: 800,
            threads: 3,
            hash_mb: 32,
            net: Some(PathBuf::from("n.talnet")),
            mixed: true,
            label: Some(LabelSettings {
                program: String::from("stockfish"),
                depth: 12,
                timeout_seconds: 9,
            }),
        };
        assert_eq!(read, expected);
    }

    #[test]
    fn an_opponent_is_only_for_a_network() {
        assert!(!settings(&format!("{MINIMAL} --net n.talnet")).mixed);
        assert!(settings(&format!("{MINIMAL} --net n.talnet --opponent hand-typed")).mixed);
        for (extra, clue) in [
            // The hand-typed evaluation would play itself, as it does anyway.
            ("--opponent hand-typed", "together with --net"),
            ("--net n.talnet --opponent other.talnet", "'hand-typed', got 'other.talnet'"),
            ("--net n.talnet --opponent", "--opponent needs a value"),
        ] {
            let found = problem(&format!("{MINIMAL} {extra}"));
            assert!(found.contains(clue), "'{extra}' gave: {found}");
        }
    }

    #[test]
    fn label_settings_only_come_together() {
        let label = settings(&format!("{MINIMAL} --label-engine sf --label-depth 8")).label.unwrap();
        assert_eq!((label.depth, label.timeout_seconds), (8, 60));
        for (extra, clue) in [
            ("--label-engine sf", "--label-depth"),
            ("--label-depth 8", "--label-engine"),
            ("--label-timeout 8", "--label-engine"),
            ("--label-engine sf --label-depth 0", "from 1 to 255"),
            ("--label-engine sf --label-depth 256", "from 1 to 255"),
            ("--label-engine --label-depth 8", "--label-engine needs a value"),
        ] {
            let found = problem(&format!("{MINIMAL} {extra}"));
            assert!(found.contains(clue), "'{extra}' gave: {found}");
        }
    }

    #[test]
    fn the_block_list_question_must_be_answered() {
        let without = "selfplay --out a.bin --games 10 --seed 7";
        assert!(problem(without).contains("--blocklist"));
        assert!(problem(&format!("{without} --blocklist b --no-blocklist")).contains("contradict"));
        assert!(settings(&format!("{without} --blocklist b")).blocklist.is_some());
    }

    #[test]
    fn settings_without_a_default_must_be_given() {
        for flag in ["--out a.bin", "--games 10", "--seed 7"] {
            let without = MINIMAL.replace(flag, "");
            let name = flag.split(' ').next().unwrap();
            assert!(problem(&without).contains(name), "{without}");
        }
    }

    #[test]
    fn mistakes_are_refused() {
        for (extra, clue) in [
            ("--node 5000", "unknown setting '--node'"),
            ("--nodes=5000", "unknown setting '--nodes=5000'"),
            ("extra", "unknown setting 'extra'"),
            ("--seed 8", "--seed was given twice"),
            ("--no-blocklist", "--no-blocklist was given twice"),
            ("--nodes", "--nodes needs a value"),
            ("--nodes --threads 2", "--nodes needs a value"),
            ("--nodes 5k", "plain digits"),
            ("--nodes -5", "plain digits"),
            ("--nodes 0", "--nodes must be from 1"),
            ("--threads 0", "--threads must be from 1 to 256"),
            ("--threads 257", "--threads must be from 1 to 256"),
            ("--hash 0", "--hash must be from 1 to 1024"),
            ("--nodes 99999999999999999999999", "plain digits"),
        ] {
            let found = problem(&format!("{MINIMAL} {extra}"));
            assert!(found.contains(clue), "'{extra}' gave: {found}");
        }
        assert!(problem("").contains("no command"));
        assert!(problem("selfpaly --out a").contains("unknown command"));
        assert!(problem(&MINIMAL.replace("10", "0")).contains("--games must be from 1"));
    }

    #[test]
    fn help_can_be_asked_for_in_the_usual_ways() {
        for text in ["--help", "-h", "help", "selfplay --help", "selfplay --out a --help"] {
            assert_eq!(read(&words(text)), Ok(Request::Help), "{text}");
        }
    }

    #[test]
    fn the_help_text_explains_every_flag() {
        let help = help();
        for flag in FLAGS_WITH_VALUE.iter().chain(&FLAGS_ALONE) {
            assert!(help.contains(&format!("\n  {flag} ")), "{flag} is not explained");
        }
        // Lines must fit a normal terminal window.
        assert!(help.lines().all(|line| line.chars().count() <= 80));
    }

    #[test]
    fn the_examples_in_the_help_text_are_understood() {
        let help = help();
        let (_, examples) = help.split_once("EXAMPLES\n").unwrap();
        // A backslash at the end of a line means that the command goes on.
        let examples = examples.replace("\\\n", " ");
        let commands: Vec<&str> = examples.lines().filter(|line| !line.is_empty()).collect();
        assert_eq!(commands.len(), 3);
        for command in commands {
            let arguments = command.trim().strip_prefix("tal-gen ").unwrap();
            assert!(settings(arguments).blocklist.is_some(), "{command}");
        }
    }
}
