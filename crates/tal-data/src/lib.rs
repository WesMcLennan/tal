//! Training data for Tal's neural network.
//!
//! This crate turns raw sources (first: the public Lichess file of positions
//! scored by Stockfish) into the packed examples the trainer reads. It is a
//! tool, not part of the engine: it may read and write files. It uses the
//! Rust standard library and `tal-core`, and nothing else.
//!
//! * `record`    - one training example in 32 bytes
//! * `rng`       - repeatable random numbers for shuffling and sampling
//! * `blocklist` - the list of test-opening positions that training must skip
//! * `san`       - reading single moves in the notation people use (`Nf3`)
//! * `pgn`       - reading whole games from PGN files
//!
//! The rules for what goes into the data are in `docs/phase2-design.md`.
//! The most important one: the test openings in `openings/8moves_v3.pgn` are
//! never training data.

pub mod blocklist;
pub mod pgn;
pub mod record;
pub mod rng;
pub mod san;
