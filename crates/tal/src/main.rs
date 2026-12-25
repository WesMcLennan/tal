//! The Tal program: what a chess app actually starts and talks to.
//!
//! Chess apps and engines talk in a simple text language called UCI
//! (Universal Chess Interface). The app writes lines such as
//! `position startpos moves e2e4` and `go wtime 60000 btime 60000`, and the
//! engine answers with lines such as `bestmove e7e5`.
//!
//! All the chess thinking lives in the `tal-core` crate. This file only does
//! what the core is not allowed to do: read and write text, run the search on
//! a second thread (so we can still hear "stop" while thinking), read the
//! clock, and read a neural network from a file.

use std::fs::File;
use std::io::{self, BufRead, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tal_core::eval::{AnyEval, Evaluator};
use tal_core::game::Game;
use tal_core::net_eval::{NetEval, Workload};
use tal_core::nnue::{Network, LONGEST_FILE_BYTES};
use tal_core::perft::perft_divide;
use tal_core::position::Position;
use tal_core::search::{Features, Limits, Score, SearchControl, SearchReport, Searcher};
use tal_core::timeman::{allocate, allocate_better, Clock};
use tal_core::types::Color;

mod last_info;
use last_info::{print_last_info, Printed};

const NAME: &str = concat!("Tal ", env!("CARGO_PKG_VERSION"));
const AUTHOR: &str = "The Tal authors";
const DEFAULT_HASH_MB: usize = 16;
const DEFAULT_OVERHEAD_MS: u64 = 20;

/// Printed when the command line makes no sense.
const USAGE: &str = "\
usage:
  tal                                      talk UCI (this is what chess apps do)
  tal bench [depth] [--net <file.talnet>]  search fixed positions, count and time them
  tal perft [depth]                        count the positions reachable from the start
  tal \"<command>\" \"<command>\" ...        run UCI commands, then exit";

/// Gives the search its clock and its "please stop" signal.
struct Control {
    start: Instant,
    stop: Arc<AtomicBool>,
}

impl SearchControl for Control {
    fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// What became of one line of input.
enum Outcome {
    Done,
    Quit,
    /// Nothing was done, because the line made no sense. The text says why.
    NotUnderstood(String),
}

struct Engine {
    game: Game,
    searcher: Arc<Mutex<Searcher<AnyEval>>>,
    /// The file that the network in use came from. Means nothing while the
    /// hand-typed evaluation is in use.
    net_path: String,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    overhead_ms: u64,
    /// False after a `position` command we could not understand. Until a good
    /// one arrives, `go` answers "no move" instead of thinking about some
    /// other, stale position.
    position_ok: bool,
}

impl Engine {
    fn new() -> Engine {
        Engine {
            game: Game::startpos(),
            searcher: Arc::new(Mutex::new(Searcher::new(AnyEval::default(), DEFAULT_HASH_MB))),
            net_path: String::new(),
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
            overhead_ms: DEFAULT_OVERHEAD_MS,
            position_ok: true,
        }
    }

    /// Stops any search in progress and waits for it to finish.
    fn finish_search(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.stop.store(true, Ordering::Relaxed);
            let _ = worker.join();
        }
    }

    fn handle(&mut self, line: &str, received: Instant) -> Outcome {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some(&command) = tokens.first() else { return Outcome::Done };
        match command {
            "uci" => {
                println!("id name {NAME}");
                println!("id author {AUTHOR}");
                println!("option name Hash type spin default {DEFAULT_HASH_MB} min 1 max 1024");
                println!("option name Threads type spin default 1 min 1 max 1");
                println!("option name Move Overhead type spin default {DEFAULT_OVERHEAD_MS} min 0 max 1000");
                // The path of a neural network file. Empty: the hand-typed
                // evaluation.
                println!("option name EvalFile type string default <empty>");
                println!("option name UseQuiescence type check default true");
                println!("option name UseHashTable type check default true");
                println!("option name UseMoveOrdering type check default true");
                // Candidate techniques. Each default follows `Features::default()`.
                let defaults = tal_core::search::Features::default();
                println!("option name UseNullMove type check default {}", defaults.null_move);
                println!(
                    "option name UseLateMoveReductions type check default {}",
                    defaults.late_move_reductions
                );
                // Note: UseReverseFutility does next to nothing unless
                // UseLateMoveReductions is on as well.
                println!("option name UseReverseFutility type check default {}", defaults.reverse_futility);
                println!("option name UseAspiration type check default {}", defaults.aspiration);
                println!("option name UseSee type check default {}", defaults.see);
                // Like UseReverseFutility, UseHopelessMoves needs
                // UseLateMoveReductions, and so does UseBetterClock.
                println!("option name UseHopelessMoves type check default {}", defaults.hopeless_moves);
                println!("option name UseBetterHistory type check default {}", defaults.better_history);
                println!("option name UseBetterClock type check default {}", defaults.better_clock);
                println!("uciok");
            }
            "isready" => println!("readyok"),
            "ucinewgame" => {
                self.finish_search();
                self.searcher.lock().unwrap().new_game();
                self.game = Game::startpos();
                self.position_ok = true;
            }
            "setoption" => {
                if let Err(problem) = self.set_option(line) {
                    return Outcome::NotUnderstood(problem);
                }
            }
            "position" => self.set_position(&tokens),
            "go" => self.go(&tokens, received),
            "stop" => self.stop.store(true, Ordering::Relaxed),
            "quit" => {
                self.finish_search();
                return Outcome::Quit;
            }
            // Two extras that are not part of UCI but help when debugging.
            "d" => {
                let pos = self.game.position();
                print!("{}", pos.diagram());
                println!("fen {}", pos.to_fen());
                println!("hash {:016x}", pos.hash());
            }
            "eval" => {
                // A running search is using the evaluation, so end it first.
                self.finish_search();
                let mut searcher = self.searcher.lock().unwrap();
                let which = describe_evaluation(&searcher.eval, &self.net_path);
                let score = searcher.eval.evaluate(self.game.position());
                println!("static evaluation ({which}): {score} centipawns for the side to move");
            }
            "bench" => match read_bench_command(&tokens[1..]) {
                Ok(depth) => self.bench(depth),
                Err(problem) => return Outcome::NotUnderstood(format!("bench not run: {problem}")),
            },
            _ => return Outcome::NotUnderstood(format!("unknown command '{command}'")),
        }
        Outcome::Done
    }

    /// Carries out a `setoption` line. An error means that nothing was changed,
    /// and says why.
    fn set_option(&mut self, line: &str) -> Result<(), String> {
        let (name, value) = parse_set_option(line)
            .ok_or_else(|| format!("'{line}' does not have the form 'setoption name <name> value <value>'"))?;

        // An option never changes in the middle of a search: end it first.
        self.finish_search();
        if name == "evalfile" {
            self.choose_evaluation(value);
            return Ok(());
        }

        let explain = |problem: String| format!("option '{name}' not changed: {problem}");
        let switch = || read_switch(value).map_err(explain);
        // An app may send the same number to all its engines. If it is outside
        // the range that `uci` announces, Tal takes the nearest one that is
        // allowed, and says so.
        let number = |min: u64, max: u64| {
            let asked = read_number(value).map_err(explain)?;
            let used = asked.clamp(min, max);
            if used != asked {
                println!("info string option '{name}': {asked} is not from {min} to {max}, so Tal uses {used}");
            }
            Ok::<u64, String>(used)
        };
        let mut searcher = self.searcher.lock().unwrap();
        match name.as_str() {
            "hash" => searcher.tt.resize(number(1, 1024)? as usize),
            "move overhead" => self.overhead_ms = number(0, 1000)?,
            "usequiescence" => searcher.features.quiescence = switch()?,
            "usehashtable" => searcher.features.hash_table = switch()?,
            "usemoveordering" => searcher.features.move_ordering = switch()?,
            "usenullmove" => searcher.features.null_move = switch()?,
            "uselatemovereductions" => searcher.features.late_move_reductions = switch()?,
            "usereversefutility" => searcher.features.reverse_futility = switch()?,
            "useaspiration" => searcher.features.aspiration = switch()?,
            "usesee" => searcher.features.see = switch()?,
            "usehopelessmoves" => searcher.features.hopeless_moves = switch()?,
            "usebetterhistory" => searcher.features.better_history = switch()?,
            "usebetterclock" => searcher.features.better_clock = switch()?,
            // Listed because chess apps expect it. 1 is the only choice.
            "threads" if value == "1" => {}
            "threads" => return Err(explain(String::from("Tal searches with one thread"))),
            _ => return Err(format!("there is no option called '{name}'")),
        }
        Ok(())
    }

    /// Switches to the network in the file at `path`, or back to the
    /// hand-typed evaluation if `path` is empty or the word `<empty>`.
    ///
    /// If the file is missing or no good, the whole program stops, loudly and
    /// on purpose. Carrying on with the other evaluation would be much worse:
    /// a match would be played, look normal, and say nothing about the
    /// network it was meant to test.
    ///
    /// No search may be running when this is called.
    fn choose_evaluation(&mut self, path: &str) {
        let eval = if asks_for_hand_typed(path) {
            AnyEval::default()
        } else {
            match load_network(path) {
                Ok(net_eval) => AnyEval::Net(Box::new(net_eval)),
                Err(problem) => give_up(&format!("cannot use the network {path}: {problem}")),
            }
        };

        self.net_path = path.to_string();
        let mut searcher = self.searcher.lock().unwrap();
        searcher.eval = eval;
        // The hash table is full of scores the old evaluation gave. Mixed with
        // scores from the new one they would be nonsense, so forget them all.
        // (The rest of what a search remembers is forgotten too.)
        searcher.new_game();
        println!("info string evaluation: {}", describe_evaluation(&searcher.eval, &self.net_path));
        if let Some(warning) = warning_about(&searcher.eval) {
            println!("info string {warning}");
        }
    }

    /// Runs `bench` with the switches and the evaluation now in use.
    fn bench(&mut self, depth: u32) {
        self.finish_search();
        let searcher = self.searcher.lock().unwrap();
        let eval_label = describe_evaluation(&searcher.eval, &self.net_path);
        run_bench(depth, searcher.features, searcher.eval.fresh(), eval_label);
    }

    fn set_position(&mut self, tokens: &[&str]) {
        // Forms: position startpos [moves ...]
        //        position fen <fen text> [moves ...]
        self.finish_search();
        self.position_ok = false;
        let moves_at = tokens.iter().position(|&t| t == "moves").unwrap_or(tokens.len());
        let start = match tokens.get(1) {
            Some(&"startpos") => Position::startpos(),
            Some(&"fen") if moves_at >= 2 => match Position::from_fen(&tokens[2..moves_at].join(" ")) {
                Ok(pos) => pos,
                Err(problem) => {
                    println!("info string could not read position: {problem}");
                    return;
                }
            },
            _ => {
                println!("info string could not read position: expected 'startpos' or 'fen'");
                return;
            }
        };
        let mut game = Game::new(start);
        for text in tokens.iter().skip(moves_at + 1) {
            if let Err(problem) = game.play_uci(text) {
                println!("info string {problem}");
                return;
            }
        }
        self.game = game;
        self.position_ok = true;
    }

    fn go(&mut self, tokens: &[&str], received: Instant) {
        self.finish_search();

        let mut wtime: Option<u64> = None;
        let mut btime: Option<u64> = None;
        let mut winc = 0u64;
        let mut binc = 0u64;
        let mut moves_to_go: Option<u64> = None;
        let mut movetime: Option<u64> = None;
        let mut depth: Option<u32> = None;
        let mut nodes: Option<u64> = None;
        let mut perft_depth: Option<u32> = None;
        let mut infinite = false;
        let mut clock_mentioned = false;

        if !self.position_ok {
            println!("info string no valid position has been set");
            println!("bestmove 0000");
            return;
        }

        // Some apps send a negative clock when time has run out; treat as zero.
        let number = |i: usize| -> Option<u64> {
            tokens.get(i + 1).and_then(|t| t.parse::<i64>().ok()).map(|n| n.max(0) as u64)
        };
        for (i, &token) in tokens.iter().enumerate() {
            if matches!(token, "wtime" | "btime" | "winc" | "binc" | "movestogo" | "movetime") {
                clock_mentioned = true;
            }
            match token {
                "wtime" => wtime = number(i),
                "btime" => btime = number(i),
                "winc" => winc = number(i).unwrap_or(0),
                "binc" => binc = number(i).unwrap_or(0),
                "movestogo" => moves_to_go = number(i).filter(|&n| n > 0),
                "movetime" => movetime = number(i),
                "depth" => depth = number(i).map(|n| n as u32),
                "nodes" => nodes = number(i),
                "perft" => perft_depth = number(i).map(|n| n as u32),
                "infinite" => infinite = true,
                _ => {}
            }
        }

        let pos = *self.game.position();

        if let Some(depth) = perft_depth {
            let started = Instant::now();
            let mut total = 0;
            for (mv, count) in perft_divide(&pos, depth) {
                println!("{mv}: {count}");
                total += count;
            }
            let ms = started.elapsed().as_millis().max(1);
            println!("\nNodes searched: {total}");
            println!("info string perft took {ms} ms ({} positions per second)", total as u128 * 1000 / ms);
            return;
        }

        let mut limits = Limits { depth, nodes, soft_ms: None, hard_ms: None };
        let (time_left, increment) =
            if pos.side_to_move() == Color::White { (wtime, winc) } else { (btime, binc) };
        if let Some(ms) = movetime {
            limits.hard_ms = Some(ms.saturating_sub(self.overhead_ms).max(1));
        } else if let Some(time_left_ms) = time_left {
            let clock = Clock {
                time_left_ms,
                increment_ms: increment,
                moves_to_go,
                overhead_ms: self.overhead_ms,
            };
            // No search is running, so nobody else holds the searcher now.
            let better_clock = self.searcher.lock().unwrap().features.better_clock;
            let (soft, hard) = if better_clock { allocate_better(&clock) } else { allocate(&clock) };
            limits.soft_ms = Some(soft);
            limits.hard_ms = Some(hard);
        }
        // A clock was mentioned but we could not get a time limit out of it
        // (our own clock missing, or a number we could not read). Thinking
        // with no limit would lose on time, so answer quickly instead.
        if clock_mentioned && !infinite && limits.hard_ms.is_none() && depth.is_none() && nodes.is_none() {
            println!("info string no usable clock for the side to move; using 100 ms");
            limits.hard_ms = Some(100);
        }

        self.stop.store(false, Ordering::Relaxed);
        let stop = Arc::clone(&self.stop);
        let searcher = Arc::clone(&self.searcher);
        let game = self.game.clone();

        // The search calls itself once per move it looks ahead, so give its
        // thread plenty of stack space.
        let worker = thread::Builder::new()
            .name(String::from("search"))
            .stack_size(32 * 1024 * 1024)
            .spawn(move || {
                let control = Control { start: received, stop: Arc::clone(&stop) };
                let mut searcher = searcher.lock().unwrap();
                let mut printed = None;
                let result = searcher.search(&pos, game.past_hashes(), &limits, &control, &mut |report| {
                    print_info(report);
                    printed = Some(Printed::new(report));
                });
                print_last_info(&mut searcher, game, result, printed, control.elapsed_ms());

                // "go infinite" means: keep the answer until told to stop.
                while infinite && !stop.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(2));
                }
                match result.best_move {
                    Some(mv) => println!("bestmove {mv}"),
                    None => println!("bestmove 0000"),
                }
            })
            .expect("could not start the search thread");
        self.worker = Some(worker);
    }
}

/// Splits a text after its first word. What follows the word comes back
/// exactly as it was written, spaces included.
fn split_first_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    text.split_at(text.find(char::is_whitespace).unwrap_or(text.len()))
}

/// Takes `setoption name <name> value <value>` apart. `None` if the line does
/// not have that form.
///
/// The name comes back in lower case, because in UCI upper and lower case mean
/// the same in option names. The value comes back exactly as written, apart
/// from spaces before and after it. It may be the path of a file, and a path
/// can contain spaces, even two in a row.
fn parse_set_option(line: &str) -> Option<(String, &str)> {
    let (_setoption, rest) = split_first_word(line);
    let (keyword, mut rest) = split_first_word(rest);
    if keyword != "name" {
        return None;
    }
    let mut name: Vec<String> = Vec::new();
    loop {
        let (word, after) = split_first_word(rest);
        rest = after;
        if word.is_empty() || word == "value" {
            break;
        }
        name.push(word.to_ascii_lowercase());
    }
    if name.is_empty() {
        return None;
    }
    Some((name.join(" "), rest.trim()))
}

/// Reads what follows `bench` when it is given as a UCI command: a depth, or
/// nothing at all.
///
/// Anything more is refused. Someone who types `bench 5 --net <file>` here wants
/// to measure that network. Doing the bench without it would measure the wrong
/// evaluation and look like a success.
fn read_bench_command(words: &[&str]) -> Result<u32, String> {
    match words {
        [] => Ok(BENCH_DEPTH),
        [depth] => read_depth(depth),
        [_, extra, ..] => Err(format!(
            "after the depth there is nothing else to say here, but there was '{extra}'. To bench a network, \
             first give 'setoption name EvalFile value <file>', or start Tal as: tal bench <depth> --net <file>"
        )),
    }
}

/// Reads a search depth: a whole number, 1 or more.
fn read_depth(text: &str) -> Result<u32, String> {
    match text.parse() {
        Ok(depth) if depth >= 1 => Ok(depth),
        _ => Err(format!("'{text}' is not a depth (a whole number, 1 or more)")),
    }
}

/// Reads the value of an option that is a whole number.
fn read_number(text: &str) -> Result<u64, String> {
    text.parse().map_err(|_| format!("'{text}' is not a whole number, 0 or more"))
}

/// Reads the value of an option that is either on or off.
fn read_switch(text: &str) -> Result<bool, String> {
    match text.to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("'{text}' is neither 'true' nor 'false'")),
    }
}

/// True if this value of the option `EvalFile` means "no network, please". UCI
/// has no way to send an empty text, so apps send the word `<empty>` instead.
fn asks_for_hand_typed(path: &str) -> bool {
    path.is_empty() || path == "<empty>"
}

/// Says in words which evaluation this is. For a network: its file, and the
/// checksum at the end of that file, which tells it from every other network
/// file. (One network can be stored in two forms, a big and a small file. Their
/// checksums are different, so this also says which of the two was loaded.)
///
/// This looks at the evaluation itself every time, instead of remembering what
/// was asked for. So if the two ever differed, Tal's own output would show it.
fn describe_evaluation(eval: &AnyEval, net_path: &str) -> String {
    match eval {
        AnyEval::Pst(hand_typed) => hand_typed.name().to_string(),
        AnyEval::Net(net_eval) => {
            format!("network {net_path}, checksum {:016x}", net_eval.network().file_checksum())
        }
    }
}

/// What people have to know about this evaluation before they judge its speed or
/// its results. `None` if there is nothing.
fn warning_about(eval: &AnyEval) -> Option<String> {
    match eval {
        AnyEval::Pst(_) => None,
        AnyEval::Net(net_eval) => {
            net_eval.slow_because().map(|reason| format!("WARNING: this network is slow, because {reason}"))
        }
    }
}

/// Reads a network file and gets the network ready for play.
fn load_network(path: &str) -> Result<NetEval, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    // Read at most one byte more than the longest network file can have. That
    // is enough to notice a file that is too long, and it means that a wrong
    // path (say, 20 GB of training data) cannot fill the computer's memory.
    let mut bytes = Vec::new();
    file.take(LONGEST_FILE_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() > LONGEST_FILE_BYTES {
        return Err(format!("no network file has more than {LONGEST_FILE_BYTES} bytes, and this one has"));
    }
    NetEval::new(Network::from_bytes(&bytes)?)
}

/// Says what is wrong and ends the program with a failure code.
///
/// The message goes out twice: as a UCI line, where a chess app or referee
/// looks, and on standard error, where people and scripts look.
fn give_up(problem: &str) -> ! {
    println!("info string ERROR: {problem}");
    // Text for standard output can wait in a buffer. Push it out now, because
    // nothing else will be printed after it.
    let _ = io::stdout().flush();
    eprintln!("tal: ERROR: {problem}");
    std::process::exit(1);
}

/// Prints an `info` line: what the search has found so far.
///
/// A `seldepth` of 0 means "not known". Then the line does not mention it. (UCI
/// lets an engine leave out what it cannot tell.)
fn print_info(report: &SearchReport) {
    let score = match report.score {
        Score::Centipawns(cp) => format!("cp {cp}"),
        Score::Mate(moves) => format!("mate {moves}"),
    };
    let seldepth = if report.seldepth == 0 { String::new() } else { format!(" seldepth {}", report.seldepth) };
    let nps = report.nodes * 1000 / report.time_ms.max(1);
    let pv: Vec<String> = report.pv.iter().map(|mv| mv.to_uci()).collect();
    println!(
        "info depth {}{} score {} nodes {} nps {} time {} hashfull {} pv {}",
        report.depth,
        seldepth,
        score,
        report.nodes,
        nps,
        report.time_ms,
        report.hashfull,
        pv.join(" ")
    );
}

/// Positions for the `bench` command: the opening, busy middlegames and a
/// few endgames. Standard test positions plus some of our own.
const BENCH_POSITIONS: [&str; 12] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
    "r1bqkbnr/pppp1ppp/2n5/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3",
    "r2q1rk1/pp2bppp/2n1bn2/2pp4/3P4/2N1PN2/PPQ1BPPP/R1B2RK1 w - - 0 10",
    "8/k7/3p4/p2P1p2/P2P1P2/8/8/K7 w - - 0 1",
    "8/8/8/3k4/8/8/4P3/R3K3 w - - 0 1",
    "6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1",
    "8/5pk1/6p1/8/3n4/6P1/3B1PK1/8 w - - 0 1",
];
const BENCH_DEPTH: u32 = 9;

/// A control for `bench`: has a clock (to report speed) but never stops.
struct BenchControl {
    start: Instant,
}

impl SearchControl for BenchControl {
    fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
    fn stop_requested(&self) -> bool {
        false
    }
}

/// Searches a fixed list of positions to a fixed depth and prints how many
/// positions were visited.
///
/// The total is a fingerprint of the search. A change that is only meant to
/// make Tal faster must leave it exactly the same. A change to how Tal
/// thinks will alter it, and the new number goes in the commit message, so
/// anyone can check they built the same engine.
///
/// The total also depends on the evaluation, because the scores decide which
/// lines get skipped. So the first line says which evaluation was used.
/// `eval_label` is what to call it.
fn run_bench(depth: u32, features: Features, eval: AnyEval, eval_label: String) {
    let worker = thread::Builder::new()
        .name(String::from("bench"))
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            println!("evaluation: {eval_label}");
            if let Some(warning) = warning_about(&eval) {
                println!("{warning}");
            }
            let started = Instant::now();
            let mut total: u64 = 0;
            let mut workload = Workload::default();
            for fen in BENCH_POSITIONS {
                let pos = match Position::from_fen(fen) {
                    Ok(pos) => pos,
                    Err(problem) => {
                        println!("bench position skipped ({problem}): {fen}");
                        continue;
                    }
                };
                // A fresh searcher each time, so one position cannot help
                // or hinder the next and the count never depends on order.
                let mut searcher = Searcher::new(eval.fresh(), DEFAULT_HASH_MB);
                searcher.features = features;
                let limits = Limits { depth: Some(depth), ..Limits::default() };
                let control = BenchControl { start: Instant::now() };
                let result = searcher.search(&pos, &[], &limits, &control, &mut |_| {});
                let best = result.best_move.map_or(String::from("none"), |mv| mv.to_string());
                println!("{:>12} nodes  best {best:<6} {fen}", result.nodes);
                total += result.nodes;
                if let AnyEval::Net(net_eval) = &searcher.eval {
                    let part = net_eval.workload();
                    workload.updates += part.updates;
                    workload.recounts += part.recounts;
                    workload.changed_inputs += part.changed_inputs;
                }
            }
            let ms = started.elapsed().as_millis().max(1) as u64;
            if let AnyEval::Net(_) = &eval {
                println!("{}", describe_workload(&workload));
            }
            println!("depth {depth}");
            println!("total {total} nodes");
            println!("time {ms} ms, {} nodes per second", total * 1000 / ms);
        })
        .expect("could not start the bench thread");
    worker.join().expect("the bench thread crashed");
}

/// How much work the network did, for the end of `bench`: how often it could
/// update the last position's totals, and how often it had to start again.
fn describe_workload(workload: &Workload) -> String {
    let scores = workload.updates + workload.recounts;
    format!(
        "network scores {scores}: {}% by updating ({} inputs changed on average), {}% counted from scratch",
        divide(100 * workload.updates, scores, 3),
        divide(workload.changed_inputs, workload.updates, 2),
        divide(100 * workload.recounts, scores, 3),
    )
}

/// `number / by` with this many digits after the point, rounded.
///
/// Rust can print decimal numbers by itself. But nothing else in this program
/// does, and that one line made it more than 12,000 bytes bigger
/// (`docs/size-trials.md`, section 4). So this stays with whole numbers: for
/// three digits it works out how many thousandths there are.
fn divide(number: u64, by: u64, digits: u32) -> String {
    let by = by.max(1);
    let one = 10u64.pow(digits);
    let parts = (number * one + by / 2) / by;
    format!("{}.{:0width$}", parts / one, parts % one, width = digits as usize)
}

/// Does what the command line asks, without waiting for typed input. See
/// `USAGE`. An error means the command line made no sense.
fn run_arguments(engine: &mut Engine, args: &[String]) -> Result<(), String> {
    let commands: Vec<String> = match args[0].as_str() {
        "bench" => {
            let mut depth = None;
            let mut net = None;
            let mut rest = args[1..].iter();
            while let Some(arg) = rest.next() {
                if arg == "--net" && net.is_none() {
                    let path = rest.next().filter(|path| !asks_for_hand_typed(path.trim()));
                    net = Some(path.ok_or("--net needs the path of a network file after it")?);
                } else if depth.is_none() && !arg.starts_with('-') {
                    depth = Some(read_depth(arg)?);
                } else {
                    return Err(format!("bench does not know what to do with '{arg}'"));
                }
            }
            if let Some(path) = net {
                engine.choose_evaluation(path);
            }
            engine.bench(depth.unwrap_or(BENCH_DEPTH));
            return Ok(());
        }
        "perft" => {
            if let Some(extra) = args.get(2) {
                return Err(format!("perft does not know what to do with '{extra}'"));
            }
            let depth = args.get(1).map_or(Ok(5), |text| read_depth(text))?;
            vec![format!("go perft {depth}")]
        }
        _ => args.to_vec(),
    };

    for command in commands {
        match engine.handle(&command, Instant::now()) {
            Outcome::Done => {}
            Outcome::Quit => break,
            Outcome::NotUnderstood(problem) => return Err(problem),
        }
        // Let a search started by this command finish on its own.
        if let Some(worker) = engine.worker.take() {
            let _ = worker.join();
        }
    }
    Ok(())
}

fn main() {
    let mut engine = Engine::new();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        if let Err(problem) = run_arguments(&mut engine, &args) {
            eprintln!("tal: {problem}\n{USAGE}");
            std::process::exit(2);
        }
        return;
    }

    // Read raw bytes and convert leniently, so one line of garbage cannot
    // shut the engine down.
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match input.read_until(b'\n', &mut bytes) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let received = Instant::now();
        let line = String::from_utf8_lossy(&bytes);
        match engine.handle(line.trim(), received) {
            Outcome::Done => {}
            Outcome::Quit => return,
            // UCI says to carry on after a line we do not understand. Saying
            // so helps whoever is looking for a typing mistake.
            Outcome::NotUnderstood(problem) => println!("info string {problem}"),
        }
    }
    // The app closed our input without saying "quit": shut down cleanly.
    engine.finish_search();
}

#[cfg(test)]
mod tests {
    use super::divide;

    #[test]
    fn dividing_whole_numbers_prints_what_decimal_numbers_would() {
        assert_eq!(divide(100 * 2, 3, 3), "66.667");
        assert_eq!(divide(100, 100_000, 3), "0.001");
        assert_eq!(divide(100, 1, 3), "100.000");
        assert_eq!(divide(7, 2, 2), "3.50");
        // With no positions at all there is nothing to divide by.
        assert_eq!(divide(0, 0, 3), "0.000");
        // The same text as Rust's own. (Only a number exactly half way between
        // two results could differ, and with these there is none.)
        for (part, whole) in (1..2_000).map(|i| (i * 104_729, i * 7_919 + 150_000_000)) {
            let percent = 100.0 * part as f64 / whole as f64;
            assert_eq!(divide(100 * part, whole, 3), format!("{percent:.3}"), "{part} of {whole}");
            let average = whole as f64 / part as f64;
            assert_eq!(divide(whole, part, 2), format!("{average:.2}"), "{whole} by {part}");
        }
    }
}
