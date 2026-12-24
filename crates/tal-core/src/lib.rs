//! Tal chess engine core.
//!
//! Everything a chess engine needs to think lives here: the board, the rules,
//! the evaluation and the search. This crate deliberately contains **no** file,
//! network, thread or clock code. Anything like that is handed in from outside
//! (see `search::SearchControl`). That keeps the core portable, so the same
//! code can later be compiled to WebAssembly and run inside a web browser.
//!
//! Map of the modules, in the order they build on each other:
//!
//! * `types`    - colours, pieces, squares and moves
//! * `bitboard` - the board as 64-bit numbers, plus attack tables
//! * `zobrist`  - turning a position into one number (a "hash")
//! * `position` - one chess position and how a move changes it
//! * `movegen`  - listing the moves available in a position
//! * `perft`    - counting positions, used to prove the rules are right
//! * `game`     - a whole game: history, checkmate, stalemate and draws
//! * `eval`     - scoring a position without looking ahead
//! * `nnue`     - a small neural network that can do the scoring instead
//! * `net_eval` - the same network, made fast enough to play with
//! * `tt`       - the transposition table (memory of positions already searched)
//! * `timeman`  - deciding how long to think
//! * `see`      - working out who wins a series of captures on one square
//! * `hopeless` - which moves can be skipped near the end of the search
//! * `search`   - looking ahead to choose a move

#![forbid(unsafe_code)]

pub mod bitboard;
pub mod eval;
pub mod game;
pub mod hopeless;
pub mod movegen;
pub mod net_eval;
pub mod nnue;
pub mod perft;
pub mod position;
pub mod search;
pub mod see;
pub mod timeman;
pub mod tt;
pub mod types;
pub mod zobrist;
