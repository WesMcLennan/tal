//! Reading the whole Lichess evaluations file, one line after the other.
//!
//! Unpacked, the file is roughly 100 GB of text. That is too much to store
//! next to the packed one, let alone to hold in memory. So another program
//! unpacks it bit by bit and we look at every line once as it comes by:
//!
//! ```text
//! zstd -dc lichess_db_eval.jsonl.zst | tal-data survey-lichess
//! ```
//!
//! This is the part that `survey-lichess` and `filter-lichess` share: it
//! applies rules 1 to 5, counts everything, and hands each position that
//! passes to the command, which decides about the rest.
//!
//! It also decides when something is wrong with the file as a whole. A few
//! bad lines in hundreds of millions are normal, so they are counted and
//! skipped. More than 1% means the format is not what we think it is. And an
//! input that stops in the middle of a line was cut short: a damaged
//! download, for example, that `zstd` could only unpack in part. Both make
//! the whole run invalid. (A cut exactly between two lines cannot be seen
//! from here. `filter-lichess` is told how many lines to expect.)
//!
//! Two other reasons for dropping a position should be rare as well: that it
//! is impossible, and that its first move is missing or not legal. If they
//! are not, we may have misunderstood something. That is no proof of an
//! error, so it only gives a warning. For all three, the report shows the
//! first few cases, so that a person can look at them.
//!
//! For first moves the warning comes early, at one line in a thousand. The
//! reason is castling. If the file wrote it in a way we do not know, every
//! example of castling would be lost, and this would be the only sign of it.
//! It would be a faint one, because castling is rare: 1.8% of the moves in
//! our 800 saved match games.

use std::io::{BufRead, Read};
use std::time::Instant;

use tal_core::position::Position;

use crate::console::remark;
use crate::lichess::{read_line, read_position, rules_2_to_5, Reason};
use crate::point_of_view::{PointOfViewCheck, ScoresFrom};
use crate::pretty::{percent, with_commas};

/// A real line holds a handful of analyses and should be a few thousand bytes
/// long at most. Something longer than this is not a line of this file, and
/// is not worth the memory.
const LONGEST_LINE: usize = 1 << 20;

/// How often to look whether going on makes sense. The first look comes after
/// a few seconds, so a wrong file or a wrong setting is noticed long before
/// the end.
const LOOK_EVERY: u64 = 1_000_000;

/// More than one unreadable line in so many makes the run invalid.
const UNREADABLE_LIMIT: u64 = 100;

/// Other reasons for dropping a position that should be rare. More than one
/// case in so many lines gives a warning.
const WARNING_LIMITS: [(Reason, u64); 2] = [(Reason::IllegalPosition, 100), (Reason::UnknownFirstMove, 1_000)];

/// How often to say on the screen how far we are.
const REPORT_EVERY: u64 = 20_000_000;

/// How many examples to show of each suspicious kind, and how much of each.
const EXAMPLES: usize = 5;
const EXAMPLE_LENGTH: usize = 160;

/// What a command has to say at its end: a text to show, and the reasons
/// (normally none) why the result must not be used.
#[derive(Debug)]
pub struct Report {
    pub text: String,
    pub problems: Vec<String>,
}

/// A position that passed rules 1 to 5.
pub struct Candidate<'a> {
    pub pos: &'a Position,
    /// The score in centipawns, exactly as the file gives it.
    pub cp: i64,
    pub depth: u64,
}

/// Everything counted while reading.
pub struct Reading {
    pub lines: u64,
    pub kept: u64,
    dropped: [u64; Reason::ALL.len()],
    /// `depths[d]` is how many legal positions had `d` as their greatest
    /// depth. The last entry stands for 255 and more.
    pub depths: [u64; 256],
    pub check: PointOfViewCheck,
    /// The first few positions dropped for a suspicious reason.
    examples: Vec<(Reason, String)>,
    /// The input ended in the middle of a line.
    cut_short: bool,
    /// Reading was broken off, because the result could not be used anyway.
    gave_up: bool,
}

impl Reading {
    fn new() -> Reading {
        Reading {
            lines: 0,
            kept: 0,
            dropped: [0; Reason::ALL.len()],
            depths: [0; 256],
            check: PointOfViewCheck::default(),
            examples: Vec::new(),
            cut_short: false,
            gave_up: false,
        }
    }

    /// How many positions were dropped for this reason.
    pub fn dropped(&self, reason: Reason) -> u64 {
        self.dropped[reason as usize]
    }

    /// Was reading broken off before the end, because going on was pointless?
    pub fn gave_up(&self) -> bool {
        self.gave_up
    }

    /// The same as the end of a sentence about the reason.
    pub fn broken_off(&self) -> String {
        if self.gave_up {
            format!(", so reading was broken off after {} lines", with_commas(self.lines))
        } else {
            String::new()
        }
    }

    /// Was more than one line in `limit` dropped for this reason?
    fn too_many(&self, reason: Reason, limit: u64) -> bool {
        self.dropped(reason) * limit > self.lines
    }

    /// Is it certain already that the result cannot be used? `setting` is
    /// whose point of view the scores are said to be from.
    fn is_pointless(&self, setting: Option<ScoresFrom>) -> bool {
        // Data that is not clear yet may still become clear. Data that
        // clearly says the opposite cannot become right any more: at best
        // the rest of the file is of the other kind, and then it is a
        // mixture.
        let contradicted = setting.is_some_and(|set| self.check.finding().is_ok_and(|found| found != set));
        contradicted || self.too_many(Reason::Unreadable, UNREADABLE_LIMIT)
    }

    /// Reasons not to trust this run at all. Normally there are none.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.lines == 0 {
            problems.push("there was nothing to read".to_string());
        }
        if self.too_many(Reason::Unreadable, UNREADABLE_LIMIT) {
            problems.push(format!(
                "{} of {} lines cannot be read ({}). More than 1% means the file is not in the format we expect{}",
                with_commas(self.dropped(Reason::Unreadable)),
                with_commas(self.lines),
                percent(self.dropped(Reason::Unreadable), self.lines),
                self.broken_off()
            ));
        }
        if self.cut_short {
            problems.push("the input ends in the middle of a line, so it was cut short".to_string());
        }
        if self.kept + self.dropped.iter().sum::<u64>() != self.lines {
            problems.push("the counts do not add up, which is a bug in tal-data".to_string());
        }
        problems
    }

    /// A table of how many positions each rule dropped. A rule that could
    /// not be counted is given in `notes`, with what to say instead. `rest`
    /// is what to call the positions that were not dropped.
    pub fn rules_table(&self, notes: &[(Reason, &str)], rest: &str) -> String {
        let row = |what: &str, value: String| format!("  {what:<48} {value}\n");
        let share = |count: u64| format!("{:>13}  {:>7}", with_commas(count), percent(count, self.lines));
        let mut text = String::from("Positions dropped, each counted under the first rule it breaks:\n");
        for reason in Reason::ALL {
            let note = notes.iter().find(|(uncounted, _)| *uncounted == reason);
            text.push_str(&row(
                reason.label(),
                match note {
                    Some((_, note)) => note.to_string(),
                    None => share(self.dropped(reason)),
                },
            ));
        }
        text.push_str(&row(rest, share(self.kept)));
        text
    }

    /// Things that are possible but should be rare, and were not.
    pub fn warnings(&self) -> Vec<String> {
        WARNING_LIMITS
            .into_iter()
            .filter(|&(reason, limit)| self.too_many(reason, limit))
            .map(|(reason, _)| {
                format!(
                    "{} of all positions were dropped by {}. That is suspiciously many. Look at the examples before \
                     trusting the data",
                    percent(self.dropped(reason), self.lines),
                    reason.label()
                )
            })
            .collect()
    }

    /// The warnings, and the first few cases of everything suspicious.
    pub fn examples_table(&self) -> String {
        let mut text = String::new();
        for warning in self.warnings() {
            text.push_str(&format!("\nWARNING: {warning}.\n"));
        }
        for reason in Reason::ALL {
            let mut examples = self.examples.iter().filter(|(kind, _)| *kind == reason).peekable();
            if examples.peek().is_some() {
                text.push_str(&format!("\nThe first positions dropped by {}:\n", reason.label()));
            }
            for (_, example) in examples {
                text.push_str(&format!("  {example}\n"));
            }
        }
        text
    }

    /// Remembers a suspicious case, if there are not enough of its kind yet.
    fn note(&mut self, reason: Reason, what: impl FnOnce() -> String) {
        if self.examples.iter().filter(|(kind, _)| *kind == reason).count() < EXAMPLES {
            self.examples.push((reason, format!("line {}: {}", self.lines, what())));
        }
    }
}

/// The start of some text from the file. Invisible characters could upset the
/// screen, so each becomes a question mark.
fn shown(text: &[u8]) -> String {
    let start = String::from_utf8_lossy(&text[..text.len().min(EXAMPLE_LENGTH)]).replace(char::is_control, "?");
    if text.len() > EXAMPLE_LENGTH {
        start + "..."
    } else {
        start
    }
}

/// How a line ended.
enum Line {
    /// With a line break, as it should.
    Whole,
    /// The input stopped without one.
    Last,
    TooLong,
    /// There was no line any more.
    None,
}

/// Reads `input` to its end, or until `stop_after` lines have been read.
/// Every position that passes rules 1 to 5 is given to `decide`, which
/// answers with a reason to drop it after all, or with `None` to keep it.
///
/// `setting` is whose point of view the scores are said to be from, if
/// anything was said about it. Reading is broken off when the data shows
/// that this is wrong, or when too many lines are unreadable.
pub fn read_stream(
    mut input: impl BufRead,
    stop_after: Option<u64>,
    setting: Option<ScoresFrom>,
    mut decide: impl FnMut(Candidate<'_>) -> Result<Option<Reason>, String>,
) -> Result<Reading, String> {
    let started = Instant::now();
    let mut reading = Reading::new();
    let mut line = Vec::new();
    while stop_after.is_none_or(|limit| reading.lines < limit) {
        let ending = next_line(&mut input, &mut line)?;
        if matches!(ending, Line::None) {
            break;
        }
        reading.lines += 1;
        let verdict = if matches!(ending, Line::TooLong) {
            reading.note(Reason::Unreadable, || format!("longer than any real line: {}", shown(&line)));
            Some(Reason::Unreadable)
        } else {
            look_at(&line, &mut reading, &mut decide)?
        };
        match verdict {
            Some(reason) => reading.dropped[reason as usize] += 1,
            None => reading.kept += 1,
        }
        reading.cut_short = matches!(ending, Line::Last) && verdict == Some(Reason::Unreadable);

        if reading.lines % LOOK_EVERY == 0 && reading.is_pointless(setting) {
            reading.gave_up = true;
            break;
        }
        if reading.lines % REPORT_EVERY == 0 {
            let speed = reading.lines as f64 / started.elapsed().as_secs_f64();
            remark(&format!("  {} lines read, {} a second", with_commas(reading.lines), with_commas(speed as u64)));
        }
    }
    Ok(reading)
}

/// Applies the rules to one line. Answers with the reason to drop it, or
/// `None` if it is kept.
fn look_at(
    line: &[u8],
    reading: &mut Reading,
    decide: &mut impl FnMut(Candidate<'_>) -> Result<Option<Reason>, String>,
) -> Result<Option<Reason>, String> {
    let evaluation = match read_line(line) {
        Ok(evaluation) => evaluation,
        Err(problem) => {
            reading.note(Reason::Unreadable, || format!("{} (at byte {}): {}", problem.what, problem.at, shown(line)));
            return Ok(Some(Reason::Unreadable));
        }
    };
    let pos = match read_position(&evaluation.fen) {
        Ok(pos) => pos,
        Err(reason) => {
            reading.note(reason, || shown(&evaluation.fen));
            return Ok(Some(reason));
        }
    };
    reading.depths[evaluation.depth.min(255) as usize] += 1;
    match rules_2_to_5(&evaluation, &pos) {
        Err(reason) => {
            if reason == Reason::UnknownFirstMove {
                reading.note(reason, || format!("{}, moves '{}'", shown(&evaluation.fen), shown(&evaluation.moves)));
            }
            Ok(Some(reason))
        }
        Ok(cp) => {
            reading.check.add(&pos, cp);
            decide(Candidate { pos: &pos, cp, depth: evaluation.depth })
        }
    }
}

/// Reads the next line into `line`, without its line break. The memory of
/// `line` is used again and again.
fn next_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> Result<Line, String> {
    let mut read_on = |line: &mut Vec<u8>| {
        line.clear();
        input
            .by_ref()
            .take(LONGEST_LINE as u64)
            .read_until(b'\n', line)
            .map_err(|e| format!("cannot read the input: {e}"))
    };
    if read_on(line)? == 0 {
        return Ok(Line::None);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
        return Ok(Line::Whole);
    }
    if line.len() < LONGEST_LINE {
        return Ok(Line::Last);
    }
    // Too long. Keep the start to show it, and throw the rest away.
    let start = line[..EXAMPLE_LENGTH].to_vec();
    while read_on(line)? > 0 && line.last() != Some(&b'\n') {}
    *line = start;
    Ok(Line::TooLong)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{"fen":"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -","evals":[{"pvs":[{"cp":20,"line":"e2e4"}],"knodes":20,"depth":36}]}"#;

    /// Reads a text and keeps everything that passes rules 1 to 5.
    fn read(text: &[u8], stop_after: Option<u64>) -> Reading {
        read_stream(text, stop_after, None, |_| Ok(None)).unwrap()
    }

    #[test]
    fn lines_are_counted_and_judged() {
        let text = format!("{GOOD}\n{}\n{GOOD}\n", GOOD.replace("\"cp\"", "\"mate\""));
        let reading = read(text.as_bytes(), None);
        assert_eq!((reading.lines, reading.kept, reading.dropped(Reason::Mate)), (3, 2, 1));
        assert_eq!(reading.depths[36], 3);
        assert!(reading.problems().is_empty());

        // The last line break may be missing, and Windows line breaks are fine.
        for text in [format!("{GOOD}\n{GOOD}"), format!("{GOOD}\r\n{GOOD}\r\n")] {
            let reading = read(text.as_bytes(), None);
            assert_eq!((reading.lines, reading.kept), (2, 2));
            assert!(reading.problems().is_empty());
        }
    }

    #[test]
    fn stopping_after_some_lines() {
        let text = format!("{GOOD}\n").repeat(10);
        for limit in [0, 1, 7, 10, 11] {
            assert_eq!(read(text.as_bytes(), Some(limit)).lines, limit.min(10));
        }
        assert!(read(b"", None).problems()[0].contains("nothing to read"));
    }

    #[test]
    fn more_than_one_percent_unreadable_is_a_problem() {
        let text = |bad: usize| format!("{GOOD}\n").repeat(200 - bad) + &"rubbish\n".repeat(bad);
        // 2 of 200 are exactly 1%: allowed. 3 are more.
        let reading = read(text(2).as_bytes(), None);
        assert_eq!(reading.dropped(Reason::Unreadable), 2);
        assert!(reading.problems().is_empty());
        let reading = read(text(3).as_bytes(), None);
        assert!(reading.problems()[0].contains("More than 1%"));
        let table = reading.examples_table();
        assert!(table.contains("\n  line 198: expected '{' (at byte 0): rubbish\n"), "{table}");
        assert_eq!(table.matches("rubbish").count(), 3);
        // Never more than five, however many there are.
        assert_eq!(read(text(100).as_bytes(), None).examples_table().matches("rubbish").count(), 5);
        // An empty line and a line whose FEN is no FEN are unreadable too.
        let odd = format!("\n{}\n", GOOD.replace("/8/", "/9/"));
        assert_eq!(read(odd.as_bytes(), None).dropped(Reason::Unreadable), 2);
        // Whatever the file contains, nothing in it may upset the screen.
        let table = read(b"\x1b[31m\"\xff\x07\n", None).examples_table();
        assert!(table.ends_with("(at byte 0): ?[31m\"\u{fffd}?\n"), "{table:?}");
    }

    #[test]
    fn many_senseless_moves_or_positions_give_a_warning() {
        let odd_move = GOOD.replace("e2e4", "e2e5 e7e5");
        let odd_board = GOOD.replace("RNBQKBNR", "RNBQQBNR");
        for (odd, lines, label, shown, share) in [
            (odd_move, 2_000, "rule 5, the first move is missing or not legal", " w KQkq -, moves 'e2e5 e7e5'\n", "0.15%"),
            (odd_board, 200, "rule 1, not a legal position for our board code", "PPPPPPPP/RNBQQBNR w KQkq -\n", "1.50%"),
        ] {
            let text =
                |count: usize| format!("{GOOD}\n").repeat(lines - count) + &format!("{odd}\n").repeat(count);
            // 2 are exactly the limit of 0.1% or 1%: shown, but no warning yet.
            let few = read(text(2).as_bytes(), None);
            assert!(few.warnings().is_empty() && few.examples_table().contains(shown), "{}", few.examples_table());
            let many = read(text(3).as_bytes(), None);
            assert!(many.warnings()[0].contains(label), "{:?}", many.warnings());
            assert!(many.examples_table().contains(&format!("WARNING: {share} of all")), "{}", many.examples_table());
            // Suspicious, but not proof that anything is wrong.
            assert!(many.problems().is_empty());
        }
        // The other reasons are normal, however common they are.
        let mates = format!("{}\n", GOOD.replace("\"cp\"", "\"mate\"")).repeat(10);
        assert_eq!(read(mates.as_bytes(), None).examples_table(), "");
    }

    #[test]
    fn castling_written_in_an_unknown_way_does_not_go_unnoticed() {
        let castling = GOOD
            .replace("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR", "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R")
            .replace("e2e4", "e1h1 e8a8");
        // In real games fewer than 2 moves in 100 are castling. Here it is 8
        // in 1,000.
        let text = |line: &str| format!("{GOOD}\n").repeat(992) + &format!("{line}\n").repeat(8);
        let known = read(text(&castling).as_bytes(), None);
        assert_eq!((known.kept, known.warnings().len()), (1_000, 0));
        let unknown = read(text(&castling.replace("e1h1", "O-O")).as_bytes(), None);
        assert_eq!((unknown.kept, unknown.dropped(Reason::UnknownFirstMove)), (992, 8));
        assert!(unknown.warnings().iter().any(|w| w.contains("0.80% of all")), "{:?}", unknown.warnings());
    }

    #[test]
    fn a_wrong_file_is_noticed_early() {
        let text = "x\n".repeat(2_500_000);
        let reading = read(text.as_bytes(), None);
        assert_eq!(reading.lines, LOOK_EVERY);
        assert!(reading.problems()[0].contains("broken off after 1,000,000 lines"));
    }

    #[test]
    fn an_input_that_was_cut_short_is_a_problem() {
        let text = format!("{GOOD}\n").repeat(1000);
        let half_a_line = &text.as_bytes()[..text.len() - 40];
        let reading = read(half_a_line, None);
        // One bad line in a thousand would be fine otherwise.
        assert_eq!((reading.lines, reading.dropped(Reason::Unreadable)), (1000, 1));
        assert!(reading.problems()[0].contains("cut short"), "{:?}", reading.problems());
    }

    #[test]
    fn an_endless_line_is_skipped_without_filling_the_memory() {
        let long = "x".repeat(LONGEST_LINE * 5 / 2);
        let text = format!("{GOOD}\n{long}\n{GOOD}\n");
        let reading = read(text.as_bytes(), None);
        assert_eq!((reading.lines, reading.kept, reading.dropped(Reason::Unreadable)), (3, 2, 1));
        let table = reading.examples_table();
        assert!(table.contains("line 2: longer than any real line: xxxx") && table.len() < 400, "{table}");
        // Exactly as long as allowed, line break included, and one more.
        for (length, too_long) in [(LONGEST_LINE - 1, false), (LONGEST_LINE, true)] {
            let reading = read(format!("{}\n{GOOD}\n", "x".repeat(length)).as_bytes(), None);
            assert_eq!((reading.lines, reading.kept), (2, 1));
            assert_eq!(reading.examples_table().contains("longer than"), too_long, "{length}");
        }
    }

    #[test]
    fn a_failure_while_deciding_stops_the_run() {
        let text = format!("{GOOD}\n{GOOD}\n");
        let result = read_stream(text.as_bytes(), None, None, |_| Err("the disk is full".to_string()));
        assert_eq!(result.err(), Some("the disk is full".to_string()));
    }
}
