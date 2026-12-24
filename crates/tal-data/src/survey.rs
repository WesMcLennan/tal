//! The `survey-lichess` command: a look at the evaluations file before
//! anything is made from it.
//!
//! It answers three questions:
//!
//! 1. Is the file in the format we think it is?
//! 2. Whose point of view are the scores from? (See `point_of_view.rs`.)
//! 3. Where should the depth cut-off be? A deeper search gives a better
//!    score, but fewer positions have one. The table of depths shows how
//!    many positions would be left for every possible cut-off.
//!
//! The answers to 2 and 3 are then given to `filter-lichess` as settings.

use std::io::BufRead;

use crate::blocklist::BlockList;
use crate::lichess::Reason;
use crate::pretty::{percent, with_commas};
use crate::stream::{read_stream, Reading, Report};

/// Reads the stream and describes it. Without a block-list, rule 7 cannot be
/// counted, and the report says so.
pub fn run(input: impl BufRead, stop_after: Option<u64>, blocklist: Option<&BlockList>) -> Result<Report, String> {
    // Positions that pass every rule except the one about depth, by depth.
    let mut left = [0u64; 256];
    let reading = read_stream(input, stop_after, None, |candidate| {
        if let Some(list) = blocklist {
            if list.contains_position(candidate.pos)? {
                return Ok(Some(Reason::Blocked));
            }
        }
        left[candidate.depth.min(255) as usize] += 1;
        Ok(None)
    })?;

    let mut notes = vec![(Reason::TooShallow, "not counted: depends on the cut-off, see the next table")];
    if blocklist.is_none() {
        notes.push((Reason::Blocked, "NOT COUNTED: no --blocklist was given"));
    }
    let mut text = format!("Lines read: {}", with_commas(reading.lines));
    if stop_after == Some(reading.lines) {
        text.push_str("  (stopped there because of --stop-after)");
    }
    text.push_str("\n\n");
    text.push_str(&reading.rules_table(&notes, "left, before the depth cut-off"));
    text.push('\n');
    text.push_str(&depths_table(&reading, &left));
    text.push('\n');
    text.push_str(&reading.check.report());
    text.push_str(&reading.examples_table());

    let mut problems = reading.problems();
    if let Err(why) = reading.check.finding() {
        problems.push(format!("the point of view of the scores is not clear: {why}"));
    }
    Ok(Report { text, problems })
}

/// How deep the positions were searched, and what each cut-off would leave.
fn depths_table(reading: &Reading, left: &[u64; 256]) -> String {
    let positions: u64 = reading.depths.iter().sum();
    let mut text = String::from(
        "Greatest search depth of each position. \"Left\" counts those that pass the other\n\
         rules. The last column is how many a cut-off at this depth would keep.\n\n\
         \x20 depth   all positions                    left   kept with this cut-off\n",
    );
    let mut kept: u64 = left.iter().sum();
    for depth in 0..256 {
        if reading.depths[depth] == 0 {
            continue;
        }
        text.push_str(&format!(
            "  {:>5}   {:>13}  {:>7}   {:>13}   {:>13}  {:>7}\n",
            if depth == 255 { "255+".to_string() } else { depth.to_string() },
            with_commas(reading.depths[depth]),
            percent(reading.depths[depth], positions),
            with_commas(left[depth]),
            with_commas(kept),
            percent(kept, reading.lines),
        ));
        kept -= left[depth];
    }
    text
}
