//! A pretend chess engine, for testing how `tal-gen` talks to a label engine.
//!
//! It speaks UCI the way Stockfish does, but it does not think. Its scores
//! follow simple rules, so a test knows beforehand what every position must
//! be given, and no test needs Stockfish to be installed. On request it also
//! misbehaves, which a real engine rarely does when you want it to.
//!
//! It is filed under "examples" only because Cargo (Rust's build tool) builds
//! those together with the tests and leaves them out of the real program.
//!
//! Three environment variables (settings a program inherits from whoever
//! started it) control it:
//!
//! * `FAKE_ENGINE` says how to behave: one of the words in `main`, `greet`,
//!   `score_for` and `answer` below.
//! * `FAKE_ENGINE_LOG` can name a file. Every line it is sent is added there.
//! * `FAKE_ENGINE_IDS` can name a file. The number the computer gave to this
//!   process is added there, so a test can find out whether it still exists.
//!
//! Anything it does not expect makes it stop with an error, so a test in which
//! `tal-gen` says something odd fails.

use std::fs::OpenOptions;
use std::io::{self, BufRead, Write};
use std::process::exit;
use std::thread::sleep;
use std::time::Duration;

use tal_core::movegen::legal_moves;
use tal_core::position::Position;
use tal_core::types::{Color, Move};

fn main() {
    let behaviour = std::env::var("FAKE_ENGINE").expect("FAKE_ENGINE must say how to behave");
    let log = std::env::var("FAKE_ENGINE_LOG").ok();
    if let Ok(ids) = std::env::var("FAKE_ENGINE_IDS") {
        add_line(&ids, &std::process::id().to_string());
    }
    say("Fake Engine 1, which plays no chess at all");
    if behaviour == "never-starts" {
        say("no network, no chess");
        exit(6);
    }

    let mut position: Option<Position> = None;
    let mut asked = 0; // How many positions since the last "ucinewgame".
    for line in io::stdin().lock().lines() {
        let line = line.expect("cannot read");
        if let Some(log) = &log {
            add_line(log, &line);
        }
        let words: Vec<&str> = line.split(' ').collect();
        match words.as_slice() {
            ["uci"] => greet(&behaviour),
            ["setoption", "name", "Threads", "value", "1"] => {}
            ["setoption", "name", "Hash", "value", "16"] => {
                if behaviour == "refuses-option" {
                    say("No such option: Hash");
                }
            }
            ["isready"] => say("readyok"),
            ["ucinewgame"] => {
                asked = 0;
                position = None;
            }
            ["position", "fen", fen @ ..] => {
                position = Some(Position::from_fen(&fen.join(" ")).expect("bad FEN"));
            }
            ["go", "depth", depth] => {
                asked += 1;
                let depth = depth.parse().expect("bad depth");
                answer(&behaviour, &position.expect("no position was given"), depth, asked);
            }
            _ => panic!("did not expect to be told '{line}'"),
        }
    }
}

/// The answer to "uci".
fn greet(behaviour: &str) {
    match behaviour {
        "quits" => exit(5),
        "mute" => fall_silent(),
        "chatters" => loop {
            say("Nice weather today");
        },
        "no-name" => {}
        "many-names" => say(&format!("id name Fake Engine {}", std::process::id())),
        _ => say("id name Fake Engine 1"),
    }
    say("id author nobody");
    say("");
    say("option name Debug Log File type string default <empty>");
    if behaviour != "no-threads" {
        say("option name Threads type spin default 1 min 1 max 1024");
    }
    if behaviour != "no-hash" {
        say("option name Hash type spin default 16 min 1 max 33554432");
    }
    say("option name Skill Level type spin default 20 min 0 max 20");
    say("uciok");
}

/// The score for a position, in UCI's words.
fn score_for(behaviour: &str, pos: &Position, asked: i32) -> String {
    let black = pos.side_to_move() == Color::Black;
    let half_moves = 2 * (i32::from(pos.fullmove_number()) - 1) + i32::from(black);
    let centipawns = match behaviour {
        // How many positions it was asked about since "ucinewgame".
        "counts-questions" => asked,
        // Some that must be dropped and some that are only just good enough.
        "extremes" => match half_moves % 8 {
            0 => return String::from("mate 3"),
            1 => return String::from("mate -2"),
            2 => 2001,
            3 => -2001,
            4 => 2000,
            5 => -2000,
            _ => half_moves,
        },
        // How far into the game the position is: plus with White to move,
        // minus with Black to move.
        _ if black => -half_moves,
        _ => half_moves,
    };
    format!("cp {centipawns}")
}

/// The move it recommends: the first quiet one. The one that "grabs" takes a
/// piece or promotes a pawn instead, whenever that is possible.
fn choose(behaviour: &str, pos: &Position) -> Move {
    let moves = legal_moves(pos);
    let is_quiet = |mv: &Move| !mv.is_capture() && !mv.is_promotion();
    let wants_quiet = behaviour != "grabs";
    let choice = moves.iter().find(|mv| is_quiet(mv) == wants_quiet);
    choice.unwrap_or(moves.get(0))
}

/// The answer to "go depth". Like a real engine it says a lot more than the
/// one line that matters. The wrong scores are 7777, so that they are easy to
/// spot. Those who misbehave do so at the third position.
fn answer(behaviour: &str, pos: &Position, depth: u32, asked: i32) {
    let mv = choose(behaviour, pos);
    let score = score_for(behaviour, pos, asked);
    let trouble = if asked == 3 { behaviour } else { "none" };

    say("info string depth 99 score cp 7777");
    if trouble == "thinks-long" {
        sleep(Duration::from_secs(5));
    }
    match trouble {
        "dies" => {
            say("info string about to die");
            exit(7);
        }
        "hangs" => fall_silent(),
        "babbles" => say("Unknown command: 'go'. Type help for more information."),
        "garbles" => say(&format!("info depth {depth} score cp many nodes 40 pv {mv}")),
        "stops-early" => say(&format!("info depth {} score {score} nodes 40 pv {mv}", depth - 1)),
        "gives-a-limit" => say(&format!("info depth {depth} score {score} upperbound nodes 40 pv {mv}")),
        "gives-no-score" => say(&format!("info depth {depth} nodes 40 pv {mv}")),
        // It has seen the end of the game, so it does not look any further.
        _ if score.starts_with("mate") => say(&format!("info depth 1 multipv 1 score {score} nodes 5 pv {mv}")),
        _ => {
            for shallow in 1..depth {
                say(&format!("info depth {shallow} seldepth 9 multipv 1 score cp 7777 nodes 20 time 1 pv {mv}"));
            }
            say(&format!("info depth {depth} seldepth 9 multipv 1 score cp 7777 lowerbound nodes 30 pv {mv}"));
            say(&format!("info depth {depth} currmove {mv} currmovenumber 1"));
            say(&format!("info depth {depth} seldepth 9 multipv 1 score {score} nodes 40 nps 9 time 1 pv {mv}"));
            say(&format!("info depth {depth} seldepth 9 multipv 2 score cp 7777 nodes 40 pv {mv}"));
        }
    }
    match trouble {
        "cheats" => say("bestmove a1a1 ponder a1a1"),
        "gives-up" => say("bestmove (none)"),
        _ => say(&format!("bestmove {mv} ponder {mv}")),
    }
}

fn say(line: &str) {
    println!("{line}");
}

/// Adds a line to a file, all at once, so that several engines can share it.
fn add_line(file: &str, line: &str) {
    let mut file = OpenOptions::new().create(true).append(true).open(file).expect("cannot open a file");
    file.write_all(format!("{line}\n").as_bytes()).expect("cannot write a file");
}

/// Says nothing more. Not for ever, in case nobody stops this program.
fn fall_silent() -> ! {
    sleep(Duration::from_secs(60));
    exit(1);
}
