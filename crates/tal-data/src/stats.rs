//! The `stats` and `dump` commands: looking into a file of training examples.
//!
//! The files are packed bytes, unreadable to a person. `stats` describes a
//! whole file: how many examples, and how their scores, piece counts, depths
//! and so on are spread. A mistake in making the data often shows up here as
//! a strange shape. `dump` prints the first few examples one by one, to be
//! compared with a chess board by eye.
//!
//! Both work on every file of records: a bucket, a pool, or games Tal played
//! against itself.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use crate::pretty::{percent, with_commas};
use crate::record::{
    Record, RECORD_BYTES, RESULT_DRAW, RESULT_LOSS, RESULT_UNKNOWN, RESULT_WIN, SOURCE_LICHESS_EVALS,
    SOURCE_STOCKFISH_LABELLED, SOURCE_TAL_SELFPLAY,
};

/// Reads a file of records from its start, one record after the other.
struct Records {
    input: BufReader<File>,
    name: String,
    total: u64,
    read: u64,
}

impl Records {
    fn open(path: &Path) -> Result<Records, String> {
        let name = path.display().to_string();
        let file = File::open(path).map_err(|e| format!("cannot read {name}: {e}"))?;
        let bytes = file.metadata().map_err(|e| format!("cannot read {name}: {e}"))?.len();
        if bytes % RECORD_BYTES as u64 != 0 {
            return Err(format!(
                "{name} is {bytes} bytes long, which is not a whole number of {RECORD_BYTES}-byte records. It is \
                 damaged, or something else"
            ));
        }
        let input = BufReader::with_capacity(1 << 20, file);
        Ok(Records { input, name, total: bytes / RECORD_BYTES as u64, read: 0 })
    }

    /// The next record, or `None` after the last one.
    fn next(&mut self) -> Result<Option<Record>, String> {
        if self.read == self.total {
            return Ok(None);
        }
        self.read += 1;
        let mut bytes = [0; RECORD_BYTES];
        self.input.read_exact(&mut bytes).map_err(|e| format!("cannot read {}: {e}", self.name))?;
        Record::from_bytes(&bytes).map(Some).map_err(|e| format!("{}, record {}: {e}", self.name, self.read))
    }
}

/// How wide the steps in the table of scores are, in centipawns, and how many
/// there are on each side of 0 before everything else is lumped together.
const SCORE_STEP: u16 = 200;
const SCORE_STEPS: usize = 10;

/// The row of the score table a score belongs to. Row 0 is everything below
/// the steps, the middle row is exactly 0, the last one is everything above.
fn score_row(score: i16) -> usize {
    let middle = SCORE_STEPS + 1;
    if score == 0 {
        return middle;
    }
    let step = usize::from((score.unsigned_abs() - 1) / SCORE_STEP).min(SCORE_STEPS) + 1;
    if score > 0 {
        middle + step
    } else {
        middle - step
    }
}

/// What a row of the score table holds, in words.
fn score_row_name(row: usize) -> String {
    let middle = SCORE_STEPS + 1;
    let step = row.abs_diff(middle);
    let highest = step * usize::from(SCORE_STEP);
    let lowest = highest.saturating_sub(usize::from(SCORE_STEP)) + 1;
    match (row > middle, step) {
        (_, 0) => "exactly 0".to_string(),
        (true, step) if step > SCORE_STEPS => format!("above {}", lowest - 1),
        (false, step) if step > SCORE_STEPS => format!("below -{}", lowest - 1),
        (true, _) => format!("{lowest} to {highest}"),
        (false, _) => format!("-{highest} to -{lowest}"),
    }
}

/// One table: a row for every value that occurs, with a bar to show the shape.
fn table(title: &str, counts: &[u64], name: impl Fn(usize) -> String) -> String {
    let total: u64 = counts.iter().sum();
    let most = counts.iter().max().copied().unwrap_or(0).max(1);
    let mut text = format!("\n{title}\n");
    for (value, &count) in counts.iter().enumerate().filter(|(_, count)| **count > 0) {
        let bar = "#".repeat((count * 40).div_ceil(most) as usize);
        let share = percent(count, total);
        text.push_str(&format!("  {:>18}  {:>13}  {share:>7}  {bar}\n", name(value), with_commas(count)));
    }
    text
}

/// Describes a whole file.
pub fn stats(path: &Path) -> Result<String, String> {
    let mut scores = [0u64; 2 * SCORE_STEPS + 3];
    let mut pieces = [0u64; 33];
    let mut depths = [0u64; 256];
    let mut sides = [0u64; 2];
    let mut results = [0u64; 256];
    let mut sources = [0u64; 256];
    let mut sum = 0i64;
    let mut sum_of_sizes = 0u64;

    let mut records = Records::open(path)?;
    while let Some(record) = records.next()? {
        scores[score_row(record.score)] += 1;
        pieces[record.piece_count() as usize] += 1;
        depths[usize::from(record.depth)] += 1;
        sides[record.side_to_move().idx()] += 1;
        results[usize::from(record.result)] += 1;
        sources[usize::from(record.source)] += 1;
        sum += i64::from(record.score);
        sum_of_sizes += u64::from(record.score.unsigned_abs());
    }

    let mut text = format!("Records: {}\n", with_commas(records.total));
    if records.total == 0 {
        return Ok(text);
    }
    text.push_str(&table(
        "Score in hundredths of a pawn. Above 0 is good for the side to move.",
        &scores,
        score_row_name,
    ));
    text.push_str(&format!(
        "  Average {:.1}. Average distance from 0: {:.1}.\n",
        sum as f64 / records.total as f64,
        sum_of_sizes as f64 / records.total as f64
    ));
    text.push_str(&table("Pieces on the board, pawns and kings included", &pieces, |n| n.to_string()));
    text.push_str(&table("How deep the teacher searched", &depths, |depth| match depth {
        0 => "unknown".to_string(),
        255 => "255 or more".to_string(),
        _ => depth.to_string(),
    }));
    text.push_str(&table("Side to move", &sides, |side| ["White", "Black"][side].to_string()));
    text.push_str(&table("Source", &sources, |source| match source as u8 {
        SOURCE_LICHESS_EVALS => "Lichess file".to_string(),
        SOURCE_TAL_SELFPLAY => "Tal self-play".to_string(),
        SOURCE_STOCKFISH_LABELLED => "Stockfish labels".to_string(),
        other => format!("not defined: {other}"),
    }));
    text.push_str(&table("Result of the game for the side to move", &results, |result| {
        match result as u8 {
            RESULT_LOSS => "loss",
            RESULT_DRAW => "draw",
            RESULT_WIN => "win",
            RESULT_UNKNOWN => "unknown",
            // `Record::from_bytes` has refused everything else.
            _ => "not defined",
        }
        .to_string()
    }));
    Ok(text)
}

/// Prints the first `count` records. `print` answers `false` when nobody is
/// reading any more, and then there is no point in going on.
pub fn dump(
    path: &Path,
    count: u64,
    mut print: impl FnMut(&str) -> Result<bool, String>,
) -> Result<(), String> {
    let mut records = Records::open(path)?;
    let shown = count.min(records.total);
    let mut go_on = print(&format!(
        "The first {} of {} records. Scores are in hundredths of a pawn; above 0 is good for\n\
         the side to move (w or b). Castling rights and en passant are not stored.\n\n\
         \x20 score  depth  position\n",
        with_commas(shown),
        with_commas(records.total)
    ))?;
    while go_on && records.read < shown {
        let Some(record) = records.next()? else { break };
        go_on = print(&format!("{:>+7}  {:>5}  {}\n", record.score, record.depth, record.to_fen()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_score_has_its_row() {
        for (score, name) in [
            (i16::MIN, "below -2000"),
            (-2001, "below -2000"),
            (-2000, "-2000 to -1801"),
            (-1801, "-2000 to -1801"),
            (-1800, "-1800 to -1601"),
            (-201, "-400 to -201"),
            (-200, "-200 to -1"),
            (-1, "-200 to -1"),
            (0, "exactly 0"),
            (1, "1 to 200"),
            (200, "1 to 200"),
            (201, "201 to 400"),
            (2000, "1801 to 2000"),
            (2001, "above 2000"),
            (i16::MAX, "above 2000"),
        ] {
            assert_eq!(score_row_name(score_row(score)), name, "{score}");
        }
    }

    #[test]
    fn a_table_shows_only_what_occurs() {
        let text = table("Title", &[0, 30, 0, 10], |value| format!("row {value}"));
        assert_eq!(
            text,
            format!(
                "\nTitle\n{:>20}{:>15}{:>9}  {}\n{:>20}{:>15}{:>9}  {}\n",
                "row 1",
                "30",
                "75.00%",
                "#".repeat(40),
                "row 3",
                "10",
                "25.00%",
                "#".repeat(14)
            )
        );
    }
}
