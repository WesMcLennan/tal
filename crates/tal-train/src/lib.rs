//! The trainer for Tal's neural network.
//!
//! **What training is.** The network is a scoring formula with 98,689
//! adjustable numbers, the **weights**. Training shows it many positions with
//! known scores. Each time, it compares the network's answer with the known
//! one and nudges every weight a tiny step in the direction that makes the
//! answer less wrong. The known scores come from a teacher (for round 1:
//! Stockfish). Copying a teacher's answers is called **supervised learning**.
//!
//! This is a tool, not part of the engine: it reads and writes files and uses
//! several threads. It uses the Rust standard library, `tal-core` and
//! `tal-data`, and nothing else. The rules it follows are in
//! `docs/phase2-design.md`, section 6.
//!
//! Map of the modules, in the order they build on each other:
//!
//! * `maths`    - `exp` and a cosine curve that give the same digits everywhere
//! * `parallel` - using several threads without changing the answer
//! * `network`  - the network in decimals: its answer, its error, its slopes
//! * `optimizer` - turning slopes into changes to the weights
//! * `trainer`  - one training step, spread over several threads
//! * `settings` - the settings of a run and their defaults
//! * `recipe`   - the numbers that are fixed in the program, and its version
//! * `checkpoint` - saving a run after every pass, so it can go on later
//! * `mirror`   - positions that the network cannot tell apart
//! * `overlap`  - are the validation positions really new to the network?
//! * `data`     - the data file: splitting, checking, reading in random order
//! * `sha256`   - the checksum that names a data file
//! * `manifest` - the notes on where a data file came from
//! * `validation` - measuring how well something predicts the teacher
//! * `export`   - rounding the weights and writing the engine's network file
//! * `check`    - do the trainer and the engine agree?
//! * `config`   - `config.txt`, the record of how a run was made
//! * `log`      - `log.txt`, the record of how it went
//! * `train`    - a whole training run: passes, checkpoints, resuming
//! * `artificial` - made-up data for testing the trainer, never for real use
//! * `flags`    - reading the command line (`main.rs` holds the commands)

#![forbid(unsafe_code)]

pub mod artificial;
pub mod check;
pub mod checkpoint;
pub mod config;
pub mod data;
pub mod export;
pub mod flags;
pub mod log;
pub mod manifest;
pub mod maths;
pub mod mirror;
pub mod network;
pub mod optimizer;
pub mod overlap;
pub mod parallel;
pub mod recipe;
pub mod settings;
pub mod sha256;
pub mod train;
pub mod trainer;
pub mod validation;

#[cfg(test)]
mod testing;
