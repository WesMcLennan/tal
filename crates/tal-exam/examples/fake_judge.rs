//! A pretend judge, for testing `tal-exam` without Stockfish.
//!
//! It speaks UCI the way Stockfish does, but its opinion is so simple that a
//! test can work it out by hand:
//!
//! * If the side to move can give checkmate at once, it says `mate 1`.
//! * If whatever that side does lets the other give checkmate at once, it says
//!   `mate -1`.
//! * Otherwise it counts the pieces: a pawn is worth 100, a knight or a bishop
//!   300, a rook 500 and a queen 900. The score is what the side to move has minus
//!   what the other side has. (All UCI scores are from the side to move.)
//!
//! It is as strict as it is simple. Being asked about a second position without
//! having been told `ucinewgame` in between makes it stop with an error, because
//! a real engine could then remember things. So does anything it does not know.
//!
//! It is filed under "examples" only because Cargo (Rust's build tool) builds
//! those together with the tests and leaves them out of the real program. How a
//! judge that misbehaves is dealt with is tested in `tal-gen`, whose code does
//! the talking.
//!
//! Two environment variables (settings a program inherits from whoever started
//! it) control it:
//!
//! * `FAKE_JUDGE_LOG` can name a file. Every position it is asked about is added
//!   there.
//! * `FAKE_JUDGE_QUITS_AFTER` can hold a number. After so many answers it stops
//!   running, as if it had crashed.

use std::env::var;
use std::fs::OpenOptions;
use std::io::{self, BufRead, Write};
use std::process::exit;

use tal_core::movegen::legal_moves;
use tal_core::position::Position;
use tal_core::types::{Color, PieceType};

fn main() {
    let log = var("FAKE_JUDGE_LOG").ok();
    let most: usize =
        var("FAKE_JUDGE_QUITS_AFTER").map_or(usize::MAX, |text| text.parse().expect("a number"));
    let mut position = None;
    let mut fresh = false; // True if it was told to forget everything.
    let mut answers = 0;
    for line in io::stdin().lock().lines() {
        let line = line.expect("cannot read");
        let words: Vec<&str> = line.split(' ').collect();
        match words.as_slice() {
            ["uci"] => {
                say("id name Fake Judge 1");
                say("option name Threads type spin default 1 min 1 max 1024");
                say("option name Hash type spin default 16 min 1 max 33554432");
                say("uciok");
            }
            ["setoption", "name", "Threads", "value", "1"] => {}
            ["setoption", "name", "Hash", "value", "16"] => {}
            ["isready"] => say("readyok"),
            ["ucinewgame"] => fresh = true,
            ["position", "fen", fen @ ..] => {
                let fen = fen.join(" ");
                position = Some(Position::from_fen(&fen).expect("bad FEN"));
                if let Some(log) = &log {
                    add_line(log, &fen);
                }
            }
            ["go", "depth", depth] => {
                assert!(fresh, "it may remember what it was asked before");
                fresh = false;
                if answers == most {
                    exit(9);
                }
                answers += 1;
                let position = position.take().expect("no position was given");
                let mv = legal_moves(&position).get(0);
                say(&format!("info depth {depth} score {} pv {mv}", opinion(&position)));
                say(&format!("bestmove {mv}"));
            }
            _ => panic!("did not expect to be told '{line}'"),
        }
    }
}

/// Its opinion of a position, in UCI's words.
fn opinion(position: &Position) -> String {
    let after = |position: &Position| -> Vec<Position> {
        legal_moves(position).iter().map(|mv| position.play(mv).expect("a legal move")).collect()
    };
    let can_mate = |position: &Position| {
        after(position).iter().any(|next| next.in_check() && legal_moves(next).is_empty())
    };
    if can_mate(position) {
        return "mate 1".to_string();
    }
    if after(position).iter().all(can_mate) {
        return "mate -1".to_string();
    }
    let worth = |color: Color| -> i32 {
        [
            (PieceType::Pawn, 100),
            (PieceType::Knight, 300),
            (PieceType::Bishop, 300),
            (PieceType::Rook, 500),
            (PieceType::Queen, 900),
        ]
        .iter()
        .map(|&(piece, value)| position.pieces(color, piece).count_ones() as i32 * value)
        .sum()
    };
    let side = position.side_to_move();
    format!("cp {}", worth(side) - worth(side.flip()))
}

fn say(line: &str) {
    println!("{line}");
}

/// Adds a line to a file, all at once, so that several judges can share it.
fn add_line(file: &str, line: &str) {
    let mut file = OpenOptions::new().create(true).append(true).open(file).expect("cannot open a file");
    file.write_all(format!("{line}\n").as_bytes()).expect("cannot write a file");
}
