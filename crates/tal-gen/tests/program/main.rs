//! Tests of the finished `tal-gen` program, run the way a person runs it.
//!
//! * `common`       - running the program and reading what it wrote
//! * `retell`       - the rules of self-play, told a second time
//! * `selfplay`     - tests of the games and the files
//! * `counter`      - `tal-data` finds out how close to the 50-move rule a game was
//! * `label_engine` - tests of the conversation with a label engine

mod common;
mod counter;
mod label_engine;
mod retell;
mod selfplay;
