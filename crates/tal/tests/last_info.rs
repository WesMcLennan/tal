//! Tests for the last `info` line of a search, the one before `bestmove`.
//!
//! When a limit cuts a search short, Tal may play a move that it found in the
//! unfinished step. It used to keep quiet about that. The referee of our
//! matches warned about once a game that the move played was not the one Tal
//! had announced, and it never got to see the full count of positions.
//!
//! What these tests guard: the last line is about the move that is played, its
//! numbers are the search's own, and it has no say in which move that is.

mod common;

use common::*;
use tal_core::eval::{AnyEval, Evaluator};
use tal_core::game::{Game, GameStatus};
use tal_core::position::Position;
use tal_core::search::{Features, Limits, Score, SearchControl, SearchResult, Searcher};

/// Positions from Tal's own matches. In all of them the move often changes in
/// the unfinished step.
const POSITIONS: [&str; 6] = [
    "8/p4k2/2pr2p1/2p2p2/5N1p/5K2/P1P2P2/6R1 w - - 6 33",
    "r1bqkb1r/p2n1ppp/2p1pn2/8/2B5/5NN1/PPP2PPP/R1BQK2R b KQkq - 1 9",
    "8/2r3k1/5bp1/7p/7P/Q4P2/3qnPK1/5R1R b - - 17 52",
    "3r2k1/1p1r1pp1/8/2n1p2p/pB2n2P/P4NP1/1PP1R1K1/1R6 w - - 0 31",
    "3r2k1/ppq5/2p1R3/3p1BpQ/8/2P5/PP6/K7 w - - 3 42",
    "8/2k3q1/8/3B4/1p6/5K2/5P2/3Q4 b - - 14 73",
];

/// How many positions the searches may look at.
const LIMITS: [u64; 6] = [1_500, 3_000, 6_000, 12_000, 20_000, 40_000];

/// One `info` line, taken apart.
struct Line {
    depth: u32,
    /// The deepest line of play looked at. Only finished steps report it.
    seldepth: Option<u32>,
    /// For example "cp 31" or "mate 2".
    score: String,
    nodes: u64,
    time: u64,
    moves: Vec<String>,
}

impl Line {
    fn read(text: &str) -> Line {
        let words: Vec<&str> = text.split(' ').collect();
        let place = |name: &str| words.iter().position(|word| *word == name);
        let number = |name: &str| place(name).map(|at| words[at + 1].parse::<u64>().unwrap());
        let must = |name: &str| number(name).unwrap_or_else(|| panic!("no '{name}' in: {text}"));
        let score = place("score").unwrap();
        Line {
            depth: must("depth") as u32,
            seldepth: number("seldepth").map(|n| n as u32),
            score: words[score + 1..=score + 2].join(" "),
            nodes: must("nodes"),
            time: must("time"),
            moves: words[place("pv").unwrap() + 1..].iter().map(|word| word.to_string()).collect(),
        }
    }
}

/// What Tal printed about one search.
struct Printed {
    lines: Vec<Line>,
    best_move: String,
}

impl Printed {
    fn last(&self) -> &Line {
        self.lines.last().expect("no info line at all")
    }

    /// The finished steps. Every line but the last must be one.
    fn finished_steps(&self) -> &[Line] {
        let cut_short = self.lines.last().is_some_and(|line| line.seldepth.is_none());
        let finished = &self.lines[..self.lines.len() - cut_short as usize];
        assert!(finished.iter().all(|line| line.seldepth.is_some()));
        finished
    }

    fn was_cut_short(&self) -> bool {
        self.finished_steps().len() < self.lines.len()
    }

    /// Did Tal play a move that no finished step had announced?
    fn move_is_from_the_unfinished_step(&self) -> bool {
        self.finished_steps().last().is_some_and(|line| line.moves[0] != self.best_move)
    }
}

/// Takes the output of Tal apart, search by search.
fn searches_in(out: &str) -> Vec<Printed> {
    let mut searches = Vec::new();
    let mut lines = Vec::new();
    for text in out.lines() {
        if text.starts_with("info depth ") {
            lines.push(Line::read(text));
        } else if let Some(best_move) = text.strip_prefix("bestmove ") {
            let lines = std::mem::take(&mut lines);
            searches.push(Printed { lines, best_move: best_move.to_string() });
        }
    }
    searches
}

/// Runs a new Tal for these searches: a position (as in the UCI command) and a
/// limit each. Tal forgets everything between them. What must be true of every
/// search is checked here.
fn search_all(options: &[&str], searches: &[(String, String)]) -> Vec<Printed> {
    let mut commands: Vec<String> = options.iter().map(|option| option.to_string()).collect();
    for (position, limit) in searches {
        commands.extend([String::from("ucinewgame"), format!("position {position}"), format!("go {limit}")]);
    }
    // Commands on the command line: Tal finishes each search before the next.
    let run = tal(&commands.iter().map(String::as_str).collect::<Vec<_>>(), "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let printed = searches_in(&run.out);
    assert_eq!(printed.len(), searches.len(), "{}", run.out);
    for ((position, limit), printed) in searches.iter().zip(&printed) {
        check(&format!("position {position}, go {limit}"), &game_in(position), printed);
    }
    printed
}

/// What must be true of every search, whatever ended it.
fn check(what: &str, game: &Game, printed: &Printed) {
    // The last line is about the move that is played.
    assert_eq!(printed.last().moves[0], printed.best_move, "{what}");
    for pair in printed.lines.windows(2) {
        assert!(pair[0].nodes < pair[1].nodes && pair[0].time <= pair[1].time, "{what}");
    }
    // Every line of moves can be played, and none goes on when the game is over.
    for line in &printed.lines {
        assert!(line.moves.len() <= line.depth.max(1) as usize, "{what}: {:?}", line.moves);
        let mut game = game.clone();
        for text in &line.moves {
            assert_eq!(game.status(), GameStatus::Ongoing, "{what}: over before {text} in {:?}", line.moves);
            game.play_uci(text).unwrap_or_else(|problem| panic!("{what}: {problem}"));
        }
    }
}

/// The game that a UCI `position` command describes.
fn game_in(position: &str) -> Game {
    let (start, moves) = position.split_once(" moves ").unwrap_or((position, ""));
    let mut game = match start.strip_prefix("fen ") {
        Some(fen) => Game::new(Position::from_fen(fen).unwrap()),
        None => Game::startpos(),
    };
    for text in moves.split_whitespace() {
        game.play_uci(text).unwrap();
    }
    game
}

/// Every position above with every limit above.
fn all_searches() -> Vec<(String, String)> {
    let pairs = POSITIONS.iter().flat_map(|fen| LIMITS.iter().map(move |limit| (fen, limit)));
    pairs.map(|(fen, limit)| (format!("fen {fen}"), format!("nodes {limit}"))).collect()
}

/// Asks the search itself, without the program around it.
fn ask_the_search(fen: &str, limit: u64, features: Features) -> SearchResult {
    struct NoClock;
    impl SearchControl for NoClock {
        fn elapsed_ms(&self) -> u64 {
            0
        }
        fn stop_requested(&self) -> bool {
            false
        }
    }
    let mut searcher = Searcher::new(AnyEval::default(), 16);
    searcher.features = features;
    let limits = Limits { nodes: Some(limit), ..Limits::default() };
    searcher.search(&Position::from_fen(fen).unwrap(), &[], &limits, &NoClock, &mut |_| {})
}

fn in_words(score: Score) -> String {
    match score {
        Score::Centipawns(cp) => format!("cp {cp}"),
        Score::Mate(moves) => format!("mate {moves}"),
    }
}

#[test]
fn the_last_line_says_what_the_search_found_and_does_not_change_it() {
    let plain = Features::default();
    let newer = Features { null_move: true, late_move_reductions: true, ..plain };
    let no_table = Features { hash_table: false, ..plain };
    let switch = |name, value| format!("setoption name {name} value {value}");
    for (options, features) in [
        (vec![], plain),
        (vec![switch("UseNullMove", true), switch("UseLateMoveReductions", true)], newer),
        // Without the table the rest of the line of moves is not known. The
        // move that is played is.
        (vec![switch("UseHashTable", false)], no_table),
    ] {
        let options: Vec<&str> = options.iter().map(String::as_str).collect();
        let printed = search_all(&options, &all_searches());
        let asked = POSITIONS.iter().flat_map(|fen| LIMITS.iter().map(move |limit| (fen, limit)));
        for ((fen, &limit), printed) in asked.zip(&printed) {
            let what = format!("{options:?} {fen}, {limit} positions");
            let found = ask_the_search(fen, limit, features);
            let last = printed.last();
            assert_eq!(printed.best_move, found.best_move.unwrap().to_uci(), "{what}");
            assert_eq!(last.score, in_words(found.score), "{what}");
            // The full count, and not the count when the last step was finished.
            assert_eq!((last.nodes, found.nodes), (limit, limit), "{what}");

            // A new answer comes from the unfinished step, one move deeper. If the
            // answer is still the old one, so is the rest of the line.
            assert!(printed.was_cut_short(), "{what}");
            let before = printed.finished_steps().last().unwrap();
            assert_eq!(before.depth, found.depth, "{what}");
            if (&before.moves[0], &before.score) == (&last.moves[0], &last.score) {
                assert_eq!((last.depth, &last.moves), (before.depth, &before.moves), "{what}");
            } else {
                assert_eq!(last.depth, before.depth + 1, "{what}");
            }
        }

        // If the unfinished step never changed the move, all of this would
        // prove nothing.
        let changed = printed.iter().filter(|search| search.move_is_from_the_unfinished_step()).count();
        assert!(changed >= 3, "{options:?}: only {changed} of {} searches changed their move", printed.len());
    }
}

#[test]
fn a_search_that_ends_by_itself_gets_no_extra_line() {
    let searches: Vec<(String, String)> =
        POSITIONS.iter().map(|fen| (format!("fen {fen}"), String::from("depth 4"))).collect();
    for printed in search_all(&[], &searches) {
        let depths: Vec<u32> = printed.lines.iter().map(|line| line.depth).collect();
        assert_eq!(depths, [1, 2, 3, 4]);
        assert!(!printed.was_cut_short());
    }

    // Mate in one. Tal stops when it has seen it, long before the limit.
    let mate = (String::from("fen 6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1"), String::from("nodes 100000"));
    let printed = &search_all(&[], &[mate])[0];
    assert!(!printed.was_cut_short());
    assert_eq!((printed.best_move.as_str(), printed.last().score.as_str()), ("d1d8", "mate 1"));

    // No legal move: nothing was searched, so there is nothing to say.
    let run = tal(&["position fen 7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", "go nodes 1000"], "");
    assert_eq!(run.out, "bestmove 0000\n");
}

#[test]
fn a_search_that_the_clock_or_the_app_cuts_short_gets_its_last_line() {
    // How far these get depends on how busy the computer is, so only what must
    // be true every time is checked (in `search_all`).
    let mut searches = Vec::new();
    for fen in POSITIONS {
        for limit in ["movetime 40", "wtime 600 btime 600", "wtime 300 btime 300 winc 50 binc 50"] {
            searches.push((format!("fen {fen}"), String::from(limit)));
        }
    }
    let printed = search_all(&[], &searches);
    // Of these, only a mate can end a search with `movetime` before its time.
    assert!(printed.iter().step_by(3).any(Printed::was_cut_short));

    // `go infinite` never ends by itself here. The app says "stop".
    let position = format!("fen {}", POSITIONS[0]);
    let run = uci(&[&format!("position {position}"), "go infinite", "stop", "quit"]);
    let printed = searches_in(&run.out);
    assert_eq!(printed.len(), 1, "{}", run.out);
    check("go infinite, stop", &game_in(&position), &printed[0]);
    assert!(printed[0].was_cut_short(), "{}", run.out);
}

#[test]
fn without_a_finished_step_the_last_line_is_the_only_one() {
    // One position is not enough to look even one move deep. The search has no
    // score then, and Tal must not make one up.
    let searches: Vec<(String, String)> =
        POSITIONS.iter().map(|fen| (format!("fen {fen}"), String::from("nodes 1"))).collect();
    for (fen, printed) in POSITIONS.iter().zip(search_all(&[], &searches)) {
        assert_eq!(printed.lines.len(), 1);
        let line = printed.last();
        let evaluation = AnyEval::default().evaluate(&Position::from_fen(fen).unwrap());
        assert_eq!((line.depth, line.nodes, &line.score), (0, 1, &format!("cp {evaluation}")));
        assert_eq!(line.moves, [printed.best_move.as_str()]);
    }
}

#[test]
fn no_line_goes_on_after_a_draw() {
    // The checks are in `search_all`. In these positions a draw is close: by
    // repetition, by the 50-move rule, or because too few pieces are left.
    let shuffle = "e3e4 h1h4 e4e3 h4h1 e3e4 h1h4 e4e3";
    let mut searches = Vec::new();
    for position in [
        format!("fen 8/8/4k3/8/8/4K3/P7/R6r w - - 10 60 moves {shuffle}"),
        String::from("startpos moves g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1"),
        String::from("fen 8/8/4k3/8/8/4K3/8/R7 w - - 95 100"),
        String::from("fen 8/8/4k2p/8/8/4K3/7P/R6r w - - 97 100"),
        String::from("fen 8/8/4k3/7p/8/4K3/5N2/8 w - - 0 60"),
    ] {
        for limit in [200, 700, 2_500, 9_000, 30_000] {
            searches.push((position.clone(), format!("nodes {limit}")));
        }
    }
    let printed = search_all(&[], &searches);
    assert!(printed.iter().filter(|search| search.was_cut_short()).count() >= 10);
}
