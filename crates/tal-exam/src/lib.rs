//! The grandmaster exam: where are Tal's moves worse than a grandmaster's?
//!
//! Matches say how strong Tal is. They do not say what it does wrong. This
//! crate looks for that in three steps. Each is a command of `tal-exam`:
//!
//! 1. `pick` takes one position from each of many games between grandmasters.
//! 2. `run` lets Tal choose a move in each of them. Then a far stronger engine,
//!    the judge, scores the position after Tal's move and the position after the
//!    move the grandmaster played.
//! 3. `report` says in plain words what came out.
//!
//! What the exam is not:
//!
//! * It is no measure of strength. Whether one version of Tal is better than
//!   another is decided by a match, and by nothing else.
//! * Its positions are not training data. An exam proves nothing if the pupil
//!   has practised the questions. So nothing here writes training records.
//!
//! The files, roughly in the order they are used:
//!
//! * `sheet`    - the form of the two files below: notes, then a table
//! * `games`    - cutting a file of games into single games
//! * `question` - one position with the grandmaster's move, and a file of them
//! * `pick`     - the command `pick`: which games, and which position of each
//! * `verdict`  - what the judge says about a move, and how a loss is counted
//! * `results`  - the results file, which an interrupted run can go on with
//! * `run`      - the command `run`: asking Tal and the judge
//! * `figures`  - averages and shares, worked out from the results
//! * `report`   - the command `report`: turning the results into a page to read

pub mod figures;
pub mod games;
pub mod pick;
pub mod question;
pub mod report;
pub mod results;
pub mod run;
pub mod sheet;
pub mod verdict;

/// Which program made a file, for the notes at its top.
///
/// The version number changes only with a release, and every build in between
/// carries the same one. So the commit (the saved state of the source code) is
/// named too, as found by `crates/build-commit.rs`.
pub const PROGRAM: &str = concat!("tal-exam ", env!("CARGO_PKG_VERSION"), ", commit ", env!("TAL_COMMIT"));
