//! The results file: one row for every position the judge has finished with.
//!
//! A row repeats the question (the columns of the positions file) and adds
//! Tal's move, both verdicts and the loss. So the file can be read on its own.
//!
//! # Stopping and going on
//!
//! A row is added as soon as its position is finished. If the run is
//! interrupted, everything finished so far is there, and the same command goes
//! on with the rest. Three things make sure that what comes out is the same as
//! without the interruption:
//!
//! * The notes at the top name everything that shapes a result: the exam, how
//!   Tal searched, the judge, and the program that did it. A run goes on only if
//!   all of it is the same. A file with two kinds of results in it would be
//!   worthless.
//! * A row that was only half written is thrown away and made again.
//! * At the end the rows are put in order. Until then they stand in the order in
//!   which the threads happened to finish them.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};

use tal_core::types::Move;
use tal_data::manifest::with_ending;

use crate::question::{self, legal_move, Question};
use crate::sheet::{self, Notes};
use crate::verdict::{loss, Verdict};

/// The first line of a results file.
pub const KIND: &str = "tal-exam results, format 1";

/// The columns that are added to those of the positions file.
const ADDED: [&str; 5] = ["tal_move", "grandmaster_score", "tal_score", "loss", "decided"];

/// The columns of a results file.
pub fn columns() -> Vec<&'static str> {
    [question::COLUMNS.as_slice(), &ADDED].concat()
}

/// A question with everything that was found out about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub question: Question,
    pub tal_move: Move,
    /// What the judge thinks of the grandmaster's move.
    pub grandmaster: Verdict,
    /// What the judge thinks of Tal's move.
    pub tal: Verdict,
}

impl Answer {
    /// What Tal's move cost compared with the grandmaster's, in centipawns.
    pub fn loss(&self) -> i32 {
        loss(self.grandmaster, self.tal)
    }

    /// True if the position is left out of the averages.
    pub fn is_decided(&self) -> bool {
        self.grandmaster.is_decided()
    }

    pub fn is_same_move(&self) -> bool {
        self.tal_move == self.question.grandmaster_move
    }

    /// The answer as a row of the table, without a line break.
    pub fn to_row(&self) -> String {
        let decided = if self.is_decided() { "yes" } else { "no" };
        format!(
            "{}\t{}\t{}\t{}\t{}\t{decided}",
            self.question.to_row(),
            self.tal_move,
            self.grandmaster,
            self.tal,
            self.loss()
        )
    }

    fn from_row(row: &str) -> Result<Answer, String> {
        let columns: Vec<&str> = row.split('\t').collect();
        let Some((question, [mv, grandmaster, tal, _, _])) = columns.split_last_chunk::<5>() else {
            return Err("it has too few columns".to_string());
        };
        let question = Question::from_columns(question)?;
        let answer = Answer {
            tal_move: legal_move(&question.position, mv)?,
            grandmaster: Verdict::from_text(grandmaster)?,
            tal: Verdict::from_text(tal)?,
            question,
        };
        // The last two columns follow from the others. They are there for people
        // who open the file. If they do not fit, somebody has changed something.
        if answer.to_row() != row {
            return Err("its columns do not fit together".to_string());
        }
        if answer.is_same_move() && answer.grandmaster != answer.tal {
            return Err("the same move has two different scores".to_string());
        }
        Ok(answer)
    }
}

/// Everything in a results file, read without changing it.
#[derive(Debug)]
pub struct Results {
    pub notes: Notes,
    /// The finished positions by their number.
    pub answers: BTreeMap<u64, Answer>,
}

impl Results {
    pub fn load(path: &Path) -> Result<Results, String> {
        let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Results::from_bytes(whole_lines(&bytes)).map_err(|e| format!("cannot use {}: {e}", path.display()))
    }

    fn from_bytes(bytes: &[u8]) -> Result<Results, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is not a text file".to_string())?;
        let (notes, rows) = sheet::read(text, KIND, &columns())?;
        let positions = notes.number("positions")?;
        let mut answers = BTreeMap::new();
        for (row, line) in rows.iter().zip(1..) {
            let answer = Answer::from_row(row).map_err(|e| format!("row {line} of the table: {e}"))?;
            let number = answer.question.number;
            if !(1..=positions).contains(&number) {
                return Err(format!("there is no position {number} in an exam of {positions}"));
            }
            if answers.insert(number, answer).is_some() {
                return Err(format!("position {number} is there twice"));
            }
        }
        Ok(Results { notes, answers })
    }
}

/// The content of a file without a last line that was only half written. (These
/// are bytes and not text, because the line can end in the middle of a letter
/// such as "é", which is stored as two bytes.)
fn whole_lines(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1)]
}

/// A results file that is being written.
#[derive(Debug)]
pub struct Writer {
    path: PathBuf,
    file: File,
    /// What stands above the first row.
    top: String,
    answers: BTreeMap<u64, Answer>,
}

impl Writer {
    /// Starts a results file, or opens one to go on with it. `notes` must say
    /// everything that shapes the results.
    pub fn open(path: &Path, notes: &Notes) -> Result<Writer, String> {
        let trouble = |e| format!("cannot open {}: {e}", path.display());
        if let Some(folder) = path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
            fs::create_dir_all(folder)
                .map_err(|e| format!("cannot make the folder {}: {e}", folder.display()))?;
        }
        let file = OpenOptions::new().read(true).append(true).create(true).open(path).map_err(trouble)?;
        // Two runs would write into each other's lines. The system takes this
        // lock away when the program ends, even if it crashes.
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(format!("another run is writing to {} right now", path.display()));
            }
            Err(TryLockError::Error(e)) => return Err(trouble(e)),
        }

        let top = notes.to_text(&columns());
        let mut writer = Writer { path: path.to_path_buf(), file, top, answers: BTreeMap::new() };
        let bytes = fs::read(path).map_err(trouble)?;
        if writer.top.as_bytes().starts_with(&bytes) {
            // A new file, or a run that was stopped before its first result.
            writer.cut_to(0)?;
            writer.append(&writer.top.clone())?;
        } else {
            // From here on the file holds something that must not get lost.
            writer.check_top(&bytes)?;
            let finished = whole_lines(&bytes);
            let results = Results::from_bytes(finished)
                .map_err(|e| format!("cannot go on with {}: {e}", path.display()))?;
            writer.answers = results.answers;
            writer.cut_to(finished.len())?;
        }
        Ok(writer)
    }

    /// Makes sure that the results already in the file were made in exactly the
    /// same way as the ones that are to be added.
    fn check_top(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.starts_with(self.top.as_bytes()) {
            return Ok(());
        }
        let text = String::from_utf8_lossy(bytes);
        let mut lines = text.lines();
        let differs = self.top.lines().find_map(|ours| match lines.next() {
            Some(theirs) if theirs == ours => None,
            theirs => Some((theirs.unwrap_or("nothing"), ours)),
        });
        let (theirs, ours) = differs.unwrap_or(("something else", "nothing"));
        Err(format!(
            "{} holds results that were made in another way, so this run cannot go on with them.\n  the file says: \
             {theirs}\n  this run:      {ours}\nUse the old settings and program, or choose another name for --out",
            self.path.display()
        ))
    }

    /// The finished positions, by their number.
    pub fn answers(&self) -> &BTreeMap<u64, Answer> {
        &self.answers
    }

    /// Adds a finished position.
    pub fn add(&mut self, answer: Answer) -> Result<(), String> {
        self.append(&(answer.to_row() + "\n"))?;
        self.answers.insert(answer.question.number, answer);
        Ok(())
    }

    /// Puts all rows in order. The new file takes the place of the old one in a
    /// single step, so nothing can be lost on the way.
    pub fn finish(self) -> Result<(), String> {
        let mut text = self.top.clone();
        for answer in self.answers.values() {
            text.push_str(&answer.to_row());
            text.push('\n');
        }
        let sorted = with_ending(&self.path, ".sorted");
        let write = || -> std::io::Result<()> {
            let mut file = File::create(&sorted)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            fs::rename(&sorted, &self.path)
        };
        write().map_err(|e| format!("cannot put {} in order: {e}", self.path.display()))
    }

    fn append(&mut self, text: &str) -> Result<(), String> {
        self.file.write_all(text.as_bytes()).map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }

    fn cut_to(&mut self, length: usize) -> Result<(), String> {
        self.file.set_len(length as u64).map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::question::tests::question;

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    /// An answer to a question about the starting position, in which the
    /// grandmaster played e4. (With `tal_move` "e2e4", both scores must be the
    /// same.)
    pub fn answer(number: u64, tal_move: &str, grandmaster: Verdict, tal: Verdict) -> Answer {
        answer_in(number, START, "e2e4", tal_move, grandmaster, tal)
    }

    /// An answer to a question about any position.
    pub fn answer_in(
        number: u64,
        fen: &str,
        played: &str,
        tal_move: &str,
        grandmaster: Verdict,
        tal: Verdict,
    ) -> Answer {
        let question = question(number, fen, played);
        let tal_move = legal_move(&question.position, tal_move).unwrap();
        Answer { question, tal_move, grandmaster, tal }
    }

    fn cp(value: i32) -> Verdict {
        Verdict::Centipawns(value)
    }

    fn notes(nodes: u64) -> Notes {
        let mut notes = Notes::new(KIND);
        notes.add("positions", 4);
        notes.add("nodes", nodes);
        notes
    }

    fn four() -> [Answer; 4] {
        [
            answer(1, "e2e4", cp(30), cp(30)),
            answer(2, "a2a3", cp(30), cp(-1_500)),
            answer(3, "d2d4", cp(301), Verdict::Mates(5)),
            answer(4, "h2h4", Verdict::GetsMated(2), cp(-1_000)),
        ]
    }

    /// A file for one test, removed afterwards.
    struct TestFile(PathBuf);

    impl TestFile {
        fn new(name: &str) -> TestFile {
            let path =
                std::env::temp_dir().join(format!("tal-exam-results-{name}-{}.txt", std::process::id()));
            let _ = fs::remove_file(&path);
            TestFile(path)
        }

        fn text(&self) -> String {
            fs::read_to_string(&self.0).unwrap()
        }

        /// Writes all four answers in this order, in one go.
        fn write(&self, order: [usize; 4]) {
            let mut writer = Writer::open(&self.0, &notes(500)).unwrap();
            for i in order {
                writer.add(four()[i].clone()).unwrap();
            }
            writer.finish().unwrap();
        }
    }

    impl Drop for TestFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn a_row_ends_with_the_move_both_scores_and_the_loss() {
        let endings = [
            "\te2e4\tcp 30\tcp 30\t0\tno",
            "\ta2a3\tcp 30\tcp -1500\t1030\tno",
            "\td2d4\tcp 301\tmates 5\t-699\tyes",
            "\th2h4\tmated 2\tcp -1000\t0\tyes",
        ];
        for (answer, ending) in four().iter().zip(endings) {
            let row = answer.to_row();
            assert_eq!(row, answer.question.to_row() + ending);
            assert_eq!(Answer::from_row(&row).as_ref(), Ok(answer));
            assert_eq!(row.split('\t').count(), columns().len());
        }
    }

    #[test]
    fn rows_that_do_not_make_sense_are_refused() {
        let row = four()[1].to_row();
        for (wrong, clue) in [
            (row.replace("\t1030\t", "\t1531\t"), "do not fit together"),
            (row.replace("\tno", "\tyes"), "do not fit together"),
            (row.replace("\ta2a3\t", "\ta2a5\t"), "'a2a5' is not a legal move"),
            (row.replace("\ta2a3\t", "\te2e4\t"), "two different scores"),
            (row.replace("cp 30", "30"), "'30' is not a score"),
            (row.replace("\tno", ""), "columns"),
            ("1\t2\t3".to_string(), "too few columns"),
        ] {
            assert_ne!(wrong, row);
            let problem = Answer::from_row(&wrong).unwrap_err();
            assert!(problem.contains(clue), "{wrong} gave: {problem}");
        }
    }

    #[test]
    fn the_order_in_which_positions_are_finished_does_not_matter() {
        let (one, other) = (TestFile::new("one"), TestFile::new("other"));
        one.write([0, 1, 2, 3]);
        other.write([2, 0, 3, 1]);
        assert_eq!(one.text(), other.text());
        let results = Results::load(&one.0).unwrap();
        assert_eq!(results.answers.into_values().collect::<Vec<Answer>>(), four());
        assert_eq!(results.notes, notes(500));
    }

    #[test]
    fn a_run_cut_off_anywhere_ends_up_with_the_same_file() {
        let whole = TestFile::new("whole");
        whole.write([0, 1, 2, 3]);
        let expected = whole.text().into_bytes();
        let top = notes(500).to_text(&columns()).lines().count();
        let part = TestFile::new("part");
        // Every seventh place, and all those at the end of a line and next to it.
        let at_a_line_end =
            |i: usize| expected.get(i.wrapping_sub(1)) == Some(&b'\n') || expected.get(i) == Some(&b'\n');
        for length in (0..=expected.len()).filter(|&i| i % 7 == 0 || at_a_line_end(i)) {
            fs::write(&part.0, &expected[..length]).unwrap();
            let mut writer = Writer::open(&part.0, &notes(500)).unwrap();
            // What was finished is known, and nothing else.
            let lines = expected[..length].iter().filter(|byte| **byte == b'\n').count();
            let finished = lines.saturating_sub(top);
            assert_eq!(writer.answers().len(), finished, "cut off after {length} bytes");
            // It is interrupted a second time after one more position.
            for answer in four().into_iter().skip(finished).take(1) {
                writer.add(answer).unwrap();
            }
            drop(writer);
            let mut writer = Writer::open(&part.0, &notes(500)).unwrap();
            assert_eq!(writer.answers().len(), 4.min(finished + 1), "cut off after {length} bytes");
            for answer in four() {
                if !writer.answers().contains_key(&answer.question.number) {
                    writer.add(answer).unwrap();
                }
            }
            writer.finish().unwrap();
            assert_eq!(part.text().as_bytes(), expected, "cut off after {length} bytes");
        }
    }

    #[test]
    fn results_made_in_another_way_are_not_mixed() {
        let file = TestFile::new("mixed");
        file.write([0, 1, 2, 3]);
        let before = file.text();
        let problem = Writer::open(&file.0, &notes(501)).unwrap_err();
        assert!(problem.contains("the file says: # nodes: 500\n"), "{problem}");
        assert!(problem.contains("this run:      # nodes: 501\n"), "{problem}");
        // A file that is something else entirely is left alone as well.
        for diary in ["my diary\n", "my diary", "# tal-exam positions, format 1\n"] {
            fs::write(&file.0, diary).unwrap();
            let problem = Writer::open(&file.0, &notes(500)).unwrap_err();
            assert!(problem.contains(&format!("the file says: {}\n", diary.trim())), "{problem}");
            assert_eq!(file.text(), diary);
        }
        fs::write(&file.0, before.replace("\n2\t", "\n3\t")).unwrap();
        assert!(Writer::open(&file.0, &notes(500)).unwrap_err().contains("position 3 is there twice"));
        fs::write(&file.0, before.replace("\n4\t", "\n5\t")).unwrap();
        assert!(Results::load(&file.0).unwrap_err().contains("no position 5 in an exam of 4"));
    }

    #[test]
    fn the_results_of_an_interrupted_run_can_be_looked_at() {
        let file = TestFile::new("looked-at");
        file.write([0, 1, 2, 3]);
        let whole = file.text();
        // The last row lacks its end.
        fs::write(&file.0, &whole[..whole.len() - 5]).unwrap();
        let results = Results::load(&file.0).unwrap();
        assert_eq!(results.answers.into_values().collect::<Vec<Answer>>(), four()[..3]);
    }

    #[test]
    fn two_runs_cannot_write_the_same_file() {
        let file = TestFile::new("two");
        let first = Writer::open(&file.0, &notes(500)).unwrap();
        assert!(Writer::open(&file.0, &notes(500)).unwrap_err().contains("another run is writing"));
        first.finish().unwrap();
        assert!(Writer::open(&file.0, &notes(500)).is_ok());
    }
}
