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
//! * `openings`  - filling the block-list from the test opening file
//! * `manifest`  - the note next to every data file that says how it was made
//! * `sha256`    - fingerprints, to say exactly which file was used
//! * `args`      - reading the command line
//! * `pretty`    - making numbers easy to read
//!
//! The rules for what goes into the data are in `docs/phase2-design.md`.
//! The most important one: the test openings in `openings/8moves_v3.pgn` are
//! never training data.

pub mod args;
pub mod blocklist;
pub mod manifest;
pub mod openings;
pub mod pgn;
pub mod pretty;
pub mod record;
pub mod rng;
pub mod san;
pub mod sha256;
