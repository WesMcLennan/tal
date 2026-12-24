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
//! * `mirror`    - a position with the colours swapped, which the network sees
//!   as the same one
//! * `json`      - walking through JSON text without building anything
//! * `lichess`   - one line of the Lichess file, and the rules for keeping it
//! * `point_of_view` - finding out whose point of view the scores are from
//! * `stream`    - reading the whole Lichess file, line by line
//! * `survey`    - describing the Lichess file before using it
//! * `input`     - what must be known about the file being read
//! * `filter`    - turning the Lichess file into training examples
//! * `buckets`   - the 64 files between filtering and shuffling
//! * `shuffle`   - from the buckets to one file in random order
//! * `batch`     - one file of positions from Tal's games against itself
//! * `counter`   - how close to the 50-move rule each position of a batch was
//! * `pool`      - from many such batches to one file in random order
//! * `record_file` - reading a file of examples, one after the other
//! * `overlap`   - how many validation positions also occur in the training data
//! * `stats`     - looking into a finished file of examples
//! * `manifest`  - the note next to every data file that says how it was made
//! * `sha256`    - fingerprints, to say exactly which file was used
//! * `args`      - reading the command line
//! * `console`   - messages to the person who started one of the tools
//! * `pretty`    - making numbers easy to read
//!
//! The rules for what goes into the data are in `docs/phase2-design.md`.
//! The most important one: the test openings in `openings/8moves_v3.pgn` are
//! never training data.

pub mod args;
pub mod batch;
pub mod blocklist;
pub mod buckets;
pub mod console;
pub mod counter;
pub mod filter;
pub mod input;
pub mod json;
pub mod lichess;
pub mod manifest;
pub mod mirror;
pub mod openings;
pub mod overlap;
pub mod pgn;
pub mod point_of_view;
pub mod pool;
pub mod pretty;
pub mod record;
pub mod record_file;
pub mod rng;
pub mod san;
pub mod sha256;
pub mod shuffle;
pub mod stats;
pub mod stream;
pub mod survey;
