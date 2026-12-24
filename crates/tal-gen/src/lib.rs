//! Making training positions by having Tal play itself.
//!
//! A network is trained on examples: a chess position together with a score
//! for it. This crate makes such examples without any outside data. It plays
//! many fast games of Tal against Tal, each from its own random opening, and
//! saves the quiet positions, with the score Tal's search gave them and how
//! the game ended.
//!
//! The rules it follows are fixed in `docs/phase2-design.md`, section 5.7.
//! The program itself (`main.rs`) is only a thin wrapper around this library.
//!
//! The files, in the order a run uses them:
//!
//! * `args`       - reading the command line, and the help text
//! * `evaluation` - which evaluation Tal plays with: hand-typed or a network
//! * `player`     - choosing a move by searching a fixed number of positions
//! * `opening`    - the random first moves of each game
//! * `game`       - playing a game to its end and picking positions to save
//! * `mirror`     - the mirror image of a position, for the block-list
//! * `label`      - asking another engine to score the saved positions
//! * `run`        - many games at once, written down in a fixed order
//! * `totals`     - adding up what happened, and checking that it adds up
//! * `output`     - writing the data file safely
//! * `manifest`   - the text file that says how the data was made
//! * `program`    - which build of this program is running, for the manifest
//! * `console`    - messages to the person who started the program

pub mod args;
pub mod console;
pub mod evaluation;
pub mod game;
pub mod label;
pub mod manifest;
pub mod mirror;
pub mod opening;
pub mod output;
pub mod player;
pub mod program;
pub mod run;
pub mod totals;
