//! A level of the play page as a program, so that it can play test matches.
//!
//! On the page (`web/play.html`) Tal can be weakened on purpose: Beginner, Easy,
//! Medium and Hard. How strong is that? Only matches can tell, and the referee of
//! a match can only talk to programs that speak UCI, the text language between
//! chess programs. This is such a program, and it does nothing else. Tal itself is
//! another program (`crates/tal`) and knows nothing about these levels.
//!
//! **It plays exactly like the page, because it runs the page's own code.** For
//! every move it does what the page does: put up the position the game began
//! with, play all the moves since, and ask `Level::choose` for the next one. Like
//! the page it plays with the neural network, and refuses to play without one.
//! It takes no notice of the clock: a weakened level never thinks for long.
//!
//! # Where the random numbers come from
//!
//! A weakened level needs a random number for its deliberate mistakes. The page
//! takes a fresh one for every move. A match has to be repeatable, so here the
//! number is worked out from two things: the option `Seed`, and the game so far
//! (how it began and every move since). The same game with the same Seed always
//! gets the same answer. The program says which number it used, and with that
//! number the page's own function gives the same move.
//!
//! To count games and moves instead would not do. The referee plays two games at
//! once and therefore starts every player twice. Which of the two gets the next
//! game depends on which is free first, and after an interruption both would count
//! from one again. So a repeated match would be another match.
//!
//! For whoever sets up a match:
//!
//! * Two levels that play each other should have different Seeds. With the same one
//!   they would make up their mistakes from the same numbers whenever they face the
//!   same game so far, and that happens once for every opening, because each is
//!   played twice with colours swapped.
//! * Only a match between two levels repeats move by move. An opponent that looks
//!   at the clock, such as Stockfish, can play differently every time.

use std::fs::File;
use std::io::{self, BufRead, Read, Write};

use tal_core::nnue::Network;
use tal_core::position::START_FEN;
use tal_core::search::Score;
use tal_web::levels::{Level, LEVELS};
use tal_web::session::Session;

/// It does not begin with "Tal", so that no report can take it for Tal itself.
const NAME: &str = concat!("Weakened Tal ", env!("CARGO_PKG_VERSION"), " (a level of the play page)");
const AUTHOR: &str = "The Tal authors";

/// Much more than any network file has. It only keeps a wrong path (say, 20 GB of
/// training data) from filling the computer's memory.
const MOST_BYTES: u64 = 10_000_000;

/// The largest Seed. fastchess, the referee, reads the limits of a whole number
/// into 32 bits, sign included. It takes anything larger for a decimal number.
const LARGEST_SEED: u32 = i32::MAX as u32;

/// The levels that are weakened on purpose. The last level of the page is Tal at
/// full strength, and for that there is the main program.
fn weakened_levels() -> impl Iterator<Item = &'static Level> {
    LEVELS.iter().filter(|level| level.depth > 0)
}

/// The network in use: where it was read from, and the checksum that tells it from
/// every other network.
struct NetworkFile {
    path: String,
    checksum: u64,
}

struct Player {
    session: Session,
    level: &'static Level,
    seed: u32,
    network: Option<NetworkFile>,
    /// How the game began and every move since, in the referee's words. `None` if
    /// the last position made no sense.
    game: Option<String>,
}

impl Player {
    fn new() -> Player {
        Player {
            session: Session::new(),
            // What the page offers first.
            level: &LEVELS[1],
            seed: 0,
            network: None,
            game: Some(String::from("startpos")),
        }
    }

    /// Does what one line of UCI asks for. False if that was to quit.
    fn handle(&mut self, line: &str) -> bool {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.first() {
            None => {}
            Some(&"uci") => self.introduce_itself(),
            Some(&"isready") => println!("readyok"),
            Some(&"ucinewgame") => {
                self.session.new_game();
                self.game = Some(String::from("startpos"));
            }
            Some(&"setoption") => self.set_option(line),
            Some(&"position") => {
                self.game = match self.set_position(&words[1..]) {
                    Ok(()) => Some(words[1..].join(" ")),
                    Err(problem) => {
                        println!("info string could not read position: {problem}");
                        None
                    }
                }
            }
            Some(&"go") => self.go(),
            // The answer to every `go` is out before the next line is read, so there
            // is never anything to stop.
            Some(&"stop") => {}
            Some(&"quit") => return false,
            // Not part of UCI. scripts/run-match.sh asks this to make sure that the
            // network is in use. So the words are those of the main program.
            Some(&"eval") => {
                let score = self.session.evaluate();
                println!("static evaluation ({}): {score} centipawns for the side to move", self.evaluation());
            }
            Some(command) => println!("info string unknown command '{command}'"),
        }
        true
    }

    fn introduce_itself(&self) {
        println!("id name {NAME}");
        println!("id author {AUTHOR}");
        println!("info string this is not Tal at full strength: it is weakened on purpose, like a level of the play page");
        let levels: String = weakened_levels().map(|level| format!(" var {}", level.name)).collect();
        println!("option name Level type combo default {}{levels}", LEVELS[1].name);
        println!("option name Seed type spin default 0 min 0 max {LARGEST_SEED}");
        println!("option name EvalFile type string default <empty>");
        println!("uciok");
    }

    /// Carries out a `setoption` line. If one of the three options cannot be set
    /// as asked, the whole program stops. Otherwise a match would go on with
    /// another player than the one it was meant to measure.
    fn set_option(&mut self, line: &str) {
        let Some((name, value)) = name_and_value(line) else {
            println!("info string '{line}' does not have the form 'setoption name <name> value <value>'");
            return;
        };
        let done = match name.to_lowercase().as_str() {
            "level" => self.set_level(value),
            "seed" => self.set_seed(value),
            "evalfile" => self.set_network(value),
            _ => {
                println!("info string there is no option called '{name}'");
                return;
            }
        };
        if let Err(problem) = done {
            give_up(&format!("cannot set {name} to '{value}': {problem}"));
        }
    }

    fn set_level(&mut self, name: &str) -> Result<(), String> {
        self.level = weakened_levels()
            .find(|level| level.name.eq_ignore_ascii_case(name))
            .ok_or("there is no weakened level with this name")?;
        println!("info string level {}. {}", self.level.name, self.level.in_words());
        Ok(())
    }

    fn set_seed(&mut self, number: &str) -> Result<(), String> {
        let seed = number.parse().ok().filter(|&seed| seed <= LARGEST_SEED);
        self.seed = seed.ok_or(format!("not a whole number from 0 to {LARGEST_SEED}"))?;
        Ok(())
    }

    fn set_network(&mut self, path: &str) -> Result<(), String> {
        let mut bytes = Vec::new();
        let file = File::open(path).map_err(|problem| problem.to_string())?;
        file.take(MOST_BYTES).read_to_end(&mut bytes).map_err(|problem| problem.to_string())?;

        self.session.use_network(&bytes)?;
        let checksum = Network::from_bytes(&bytes)?.file_checksum();
        self.network = Some(NetworkFile { path: path.to_string(), checksum });
        println!("info string evaluation: {}", self.evaluation());
        Ok(())
    }

    /// Says in words how it judges positions.
    fn evaluation(&self) -> String {
        match &self.network {
            Some(NetworkFile { path, checksum }) => format!("network {path}, checksum {checksum:016x}"),
            None => self.session.evaluation_name().to_string(),
        }
    }

    /// Puts up the position the game began with and plays all moves since, as the
    /// page does before every move. `words` is what follows `position`:
    /// `startpos moves e2e4 ...` or `fen <fen> moves ...`.
    fn set_position(&mut self, words: &[&str]) -> Result<(), String> {
        let moves_at = words.iter().position(|&word| word == "moves").unwrap_or(words.len());
        match words.first() {
            Some(&"startpos") => self.session.set_position(START_FEN)?,
            Some(&"fen") => self.session.set_position(&words[1..moves_at].join(" "))?,
            _ => return Err(String::from("expected 'startpos' or 'fen'")),
        }
        for uci in words.iter().skip(moves_at + 1) {
            self.session.play(uci)?;
        }
        Ok(())
    }

    /// Answers with a move. Whatever `go` says about time or depth makes no
    /// difference: the level decides how far it looks, not the clock.
    fn go(&mut self) {
        if self.network.is_none() {
            give_up("there is no network to play with. The page always has one. Set the option EvalFile first");
        }
        let Some(game) = &self.game else {
            println!("info string no valid position has been set");
            println!("bestmove 0000");
            return;
        };

        let number = random_number(self.seed, game);
        match self.level.choose(&mut self.session, 0, u64::from(number)) {
            Ok(choice) => {
                println!("info string random number {number}");
                let score = match choice.score {
                    Score::Centipawns(cp) => format!("cp {cp}"),
                    Score::Mate(moves) => format!("mate {moves}"),
                };
                println!("info depth {} score {score} nodes {} pv {}", choice.depth, choice.positions, choice.mv);
                println!("bestmove {}", choice.mv);
            }
            // By Tal's rules the game is over. If it is a draw that the referee does
            // not see, he still has to get a legal move. Any will do.
            Err(problem) => {
                println!("info string {problem}");
                let any = self.session.legal_moves().iter().next();
                println!("bestmove {}", any.map_or(String::from("0000"), |mv| mv.to_uci()));
            }
        }
    }
}

/// The random number for the next move: the Seed and the game so far, mixed into
/// one number. The recipe is FNV-1a, published by Fowler, Noll and Vo. The result
/// is as long as the page's random numbers, 32 bits.
fn random_number(seed: u32, game: &str) -> u32 {
    let mut mixed: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in format!("{seed} {game}").bytes() {
        mixed = (mixed ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    (mixed >> 32) as u32 ^ mixed as u32
}

/// Takes `setoption name <name> value <value>` apart. The value may contain
/// spaces, because it can be the path of a file.
fn name_and_value(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("setoption")?.trim_start().strip_prefix("name ")?;
    let (name, value) = rest.split_once(" value")?;
    Some((name.trim(), value.trim()))
}

/// Says what is wrong and ends the program with a failure code. The message goes
/// out twice: as a UCI line, where a referee looks, and on standard error, where
/// people look.
fn give_up(problem: &str) -> ! {
    println!("info string ERROR: {problem}");
    // Push it out now: text for standard output can wait in a buffer.
    let _ = io::stdout().flush();
    eprintln!("tal-level: ERROR: {problem}");
    std::process::exit(1);
}

fn main() {
    let mut player = Player::new();
    let mut input = io::stdin().lock();
    let mut line = Vec::new();
    // Bytes, not text: then a line of garbage cannot shut the program down.
    while matches!(input.read_until(b'\n', &mut line), Ok(length) if length > 0) {
        if !player.handle(String::from_utf8_lossy(&line).trim()) {
            break;
        }
        line.clear();
    }
}
