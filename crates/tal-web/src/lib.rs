//! Tal for web browsers.
//!
//! A web page cannot start a program the way a chess app does. What it can do is
//! run WebAssembly: a compact kind of machine code that every modern browser
//! understands and keeps locked inside the page. This crate puts a few functions
//! around the engine (`tal-core`) and is compiled to one such file. The page
//! that uses it is `web/play.html`, and `scripts/build-web.sh` joins the two.
//!
//! **The page knows no chess rules.** It draws the board and asks here for
//! everything else: which moves are legal, whether it is checkmate, what Tal
//! wants to play.
//!
//! # How the page and this code talk to each other
//!
//! These functions can only take and return whole numbers. Text and files go
//! through a piece of memory that both sides can see:
//!
//! * **To hand something over**, the page calls `tal_input` with the number of
//!   bytes, writes them to the place it is told, and then calls the function
//!   that needs them, again with the number of bytes.
//! * **To read an answer in words**, the page asks `tal_output` where it starts
//!   and `tal_output_length` how many bytes it has. It stays there until the
//!   next call that answers in words.
//!
//! A function that can fail returns 1 if it worked and 0 if it did not. After a
//! 0, the answer in words says why.
//!
//! This code asks the browser for nothing: no clock, no files, no network. That
//! is why a search gets a budget of positions and not a time limit. The page has
//! a clock, and can work out a fitting budget from Tal's speed.
//!
//! The modules:
//!
//! * `session` - one game, its rules, and Tal's thinking about it
//! * `levels`  - the five levels, from Beginner to full strength
//! * `san`     - writing moves the way chess players do

use std::cell::RefCell;

use tal_core::game::GameStatus;
use tal_core::search::Score;
use tal_core::types::Color;

pub mod levels;
pub mod san;
pub mod session;

use levels::{Level, LEVELS};
use session::Session;

/// Everything there is one of: the game, and the two places for text and files.
struct Tal {
    session: Session,
    input: Vec<u8>,
    output: String,
}

thread_local! {
    /// "One per thread" is Rust's way to have one of something without any
    /// unsafe code. In a browser there is only one thread for this code. In the
    /// tests, which run side by side, every test gets a Tal of its own.
    static TAL: RefCell<Tal> =
        RefCell::new(Tal { session: Session::new(), input: Vec::new(), output: String::new() });
}

fn with_tal<T>(work: impl FnOnce(&mut Tal) -> T) -> T {
    TAL.with_borrow_mut(work)
}

impl Tal {
    /// The first `length` bytes of what the page handed over.
    fn received(&self, length: usize) -> Result<&[u8], String> {
        self.input
            .get(..length)
            .ok_or_else(|| format!("{length} bytes were announced, but there was room for {}", self.input.len()))
    }

    /// The same, read as text.
    fn received_text(&self, length: usize) -> Result<String, String> {
        let bytes = self.received(length)?.to_vec();
        String::from_utf8(bytes).map_err(|_| String::from("this is not readable text"))
    }

    /// Leaves the answer (or the problem) in words, and returns 1 (or 0).
    fn answer(&mut self, result: Result<String, String>) -> i32 {
        let worked = result.is_ok();
        self.output = result.unwrap_or_else(|problem| problem);
        i32::from(worked)
    }
}

// ---- Handing over text and files ----

/// Makes room for `length` bytes and returns the place to write them to.
#[no_mangle]
pub extern "C" fn tal_input(length: usize) -> *mut u8 {
    with_tal(|tal| {
        tal.input.clear();
        tal.input.resize(length, 0);
        tal.input.as_mut_ptr()
    })
}

/// Where the last answer in words starts.
#[no_mangle]
pub extern "C" fn tal_output() -> *const u8 {
    with_tal(|tal| tal.output.as_ptr())
}

/// How many bytes the last answer in words has.
#[no_mangle]
pub extern "C" fn tal_output_length() -> usize {
    with_tal(|tal| tal.output.len())
}

// ---- The game and its rules ----

/// Starts a new game and forgets everything found out by earlier searches.
#[no_mangle]
pub extern "C" fn tal_new_game() {
    with_tal(|tal| tal.session.new_game());
}

/// Starts from the position written in the input as a FEN text. If the text
/// makes no sense (0), the game stays as it was.
#[no_mangle]
pub extern "C" fn tal_set_position(length: usize) -> i32 {
    with_tal(|tal| {
        let result = tal.received_text(length).and_then(|fen| tal.session.set_position(&fen));
        tal.answer(result.map(|()| String::new()))
    })
}

/// Answers with the position on the board, as a FEN text.
#[no_mangle]
pub extern "C" fn tal_position() {
    with_tal(|tal| tal.output = tal.session.position().to_fen());
}

/// Answers with all legal moves, such as `e2e4 g1f3 e7e8q`, with a space between
/// them. Returns how many there are.
#[no_mangle]
pub extern "C" fn tal_legal_moves() -> i32 {
    with_tal(|tal| {
        let moves: Vec<String> = tal.session.legal_moves().iter().map(|mv| mv.to_uci()).collect();
        tal.output = moves.join(" ");
        moves.len() as i32
    })
}

/// Plays the move in the input, such as `e2e4`. Answers with the same move as
/// chess players write it, such as `e4`. A move that is not legal (0) changes
/// nothing.
#[no_mangle]
pub extern "C" fn tal_play(length: usize) -> i32 {
    with_tal(|tal| {
        let result = tal.received_text(length).and_then(|text| tal.session.play(&text));
        tal.answer(result)
    })
}

/// Takes the last move back. 0 if there is none.
#[no_mangle]
pub extern "C" fn tal_undo() -> i32 {
    with_tal(|tal| i32::from(tal.session.undo()))
}

/// Whose turn it is: 0 for White, 1 for Black.
#[no_mangle]
pub extern "C" fn tal_turn() -> i32 {
    with_tal(|tal| i32::from(tal.session.position().side_to_move() == Color::Black))
}

/// 1 if the side whose turn it is stands in check.
#[no_mangle]
pub extern "C" fn tal_in_check() -> i32 {
    with_tal(|tal| i32::from(tal.session.position().in_check()))
}

/// How the game stands:
///
/// * 0: it goes on
/// * 1: checkmate, and the side whose turn it is has lost
/// * 2: draw by stalemate: no legal move, but not in check
/// * 3: draw because the same position has occurred three times
/// * 4: draw because of fifty moves by each side without a capture or pawn move
/// * 5: draw because neither side has enough pieces left to give checkmate
#[no_mangle]
pub extern "C" fn tal_state() -> i32 {
    with_tal(|tal| match tal.session.status() {
        GameStatus::Ongoing => 0,
        GameStatus::Checkmate { .. } => 1,
        GameStatus::Stalemate => 2,
        GameStatus::DrawRepetition => 3,
        GameStatus::DrawFiftyMoves => 4,
        GameStatus::DrawInsufficientMaterial => 5,
    })
}

// ---- How Tal judges and searches ----

/// Makes Tal judge positions with the neural network in the input, which holds
/// the contents of a `.talnet` file. If the file is no good (0), Tal goes on
/// with what it used before.
#[no_mangle]
pub extern "C" fn tal_load_network(length: usize) -> i32 {
    with_tal(|tal| {
        let file = tal.received(length).map(<[u8]>::to_vec);
        let result = file.and_then(|file| tal.session.use_network(&file));
        tal.answer(result.map(|()| tal.session.evaluation_name().to_string()))
    })
}

/// Makes Tal judge positions with the numbers typed in by hand. This is how it
/// starts.
#[no_mangle]
pub extern "C" fn tal_use_hand_typed() {
    with_tal(|tal| tal.session.use_hand_typed());
}

/// Tal's judgement of the position without looking ahead, in centipawns
/// (hundredths of a pawn), for the side whose turn it is.
#[no_mangle]
pub extern "C" fn tal_evaluate() -> i32 {
    with_tal(|tal| tal.session.evaluate())
}

/// Switches a search technique on (1) or off (0). Returns 0 if there is no
/// technique with that number. `tal_core::search::Features` explains them.
///
/// | Number | Technique              | At the start |
/// |--------|------------------------|--------------|
/// | 0      | quiescence search      | on           |
/// | 1      | hash table             | on           |
/// | 2      | move ordering          | on           |
/// | 3      | null-move pruning      | on           |
/// | 4      | late-move reductions   | on           |
/// | 5      | reverse futility       | off          |
/// | 6      | aspiration windows     | off          |
/// | 7      | static exchange        | off          |
///
/// 3 and 4 have passed their matches. 5 to 7 have not been tested yet.
#[no_mangle]
pub extern "C" fn tal_set_technique(number: i32, on: i32) -> i32 {
    with_tal(|tal| {
        let techniques = tal.session.techniques();
        let switch = match number {
            0 => &mut techniques.quiescence,
            1 => &mut techniques.hash_table,
            2 => &mut techniques.move_ordering,
            3 => &mut techniques.null_move,
            4 => &mut techniques.late_move_reductions,
            5 => &mut techniques.reverse_futility,
            6 => &mut techniques.aspiration,
            7 => &mut techniques.see,
            _ => return 0,
        };
        *switch = on != 0;
        1
    })
}

/// Sets how much memory the hash table may use, from 1 to 256 megabytes. At the
/// start it is 1. What was in it is forgotten.
#[no_mangle]
pub extern "C" fn tal_set_hash(megabytes: usize) {
    with_tal(|tal| tal.session.set_hash_megabytes(megabytes));
}

// ---- Thinking ----

/// Looks for the best move with a budget of `positions` positions, at most
/// `depth` half-moves ahead (0: no such limit). Answers like this:
///
/// ```text
/// e2e4 cp 35 depth 12 positions 1000000
/// ```
///
/// `cp 35` means that Tal thinks it stands 35 centipawns better. Instead of `cp`
/// it can say `mate 3`: it gives checkmate in 3 moves; or `mate -3`: it gets
/// checkmated in 3. Returns 0 if the game is over.
#[no_mangle]
pub extern "C" fn tal_search(positions: u32, depth: u32) -> i32 {
    with_tal(|tal| {
        let found = tal.session.search(u64::from(positions), depth);
        tal.answer(found.map(|(mv, result)| {
            format!("{mv} {} depth {} positions {}", score_in_words(result.score), result.depth, result.nodes)
        }))
    })
}

/// Scores every legal move, looking `depth` half-moves ahead and counting the
/// move itself. Meant for small depths. Answers like this, in no special order,
/// with every score seen by the side that plays the move:
///
/// ```text
/// e2e4 cp 35, d2d4 cp 31, g2g4 cp -90
/// ```
///
/// Returns how many moves there are, or 0 if the game is over.
#[no_mangle]
pub extern "C" fn tal_score_moves(depth: u32) -> i32 {
    with_tal(|tal| {
        let scored = tal.session.score_moves(depth);
        let count = scored.as_ref().map_or(0, |scored| scored.moves.len() as i32);
        tal.answer(scored.map(|scored| {
            let texts: Vec<String> =
                scored.moves.iter().map(|(mv, score)| format!("{mv} {}", score_in_words(*score))).collect();
            texts.join(", ")
        }));
        count
    })
}

fn score_in_words(score: Score) -> String {
    match score {
        Score::Centipawns(cp) => format!("cp {cp}"),
        Score::Mate(moves) => format!("mate {moves}"),
    }
}

// ---- Levels ----

/// How many levels there are. They are numbered from 0, the weakest; the last
/// one is full strength.
#[no_mangle]
pub extern "C" fn tal_level_count() -> i32 {
    LEVELS.len() as i32
}

/// Answers with the name of a level.
#[no_mangle]
pub extern "C" fn tal_level_name(level: usize) -> i32 {
    with_tal(|tal| tal.answer(find_level(level).map(|level| level.name.to_string())))
}

/// Answers with a sentence that says what a level does.
#[no_mangle]
pub extern "C" fn tal_level_in_words(level: usize) -> i32 {
    with_tal(|tal| tal.answer(find_level(level).map(Level::in_words)))
}

/// Picks Tal's move at one of the levels. Answers like `tal_search`.
///
/// `positions` is the budget at full strength. The weakened levels ignore it.
/// They use `seed`, any number at all, for their deliberate mistakes: the page
/// should pass a different one every time.
#[no_mangle]
pub extern "C" fn tal_level_move(level: usize, positions: u32, seed: u32) -> i32 {
    with_tal(|tal| {
        let choice = find_level(level)
            .and_then(|level| level.choose(&mut tal.session, u64::from(positions), u64::from(seed)));
        tal.answer(choice.map(|choice| {
            let score = score_in_words(choice.score);
            format!("{} {score} depth {} positions {}", choice.mv, choice.depth, choice.positions)
        }))
    })
}

fn find_level(number: usize) -> Result<&'static Level, String> {
    LEVELS.get(number).ok_or_else(|| format!("there is no level {number}"))
}
