//! `log.txt`: what happened during a training run, one line for each pass over
//! the data. Lines are only ever added, never changed.
//!
//! The line about a pass is on the disk before the checkpoint of that pass is
//! written. So if a crash or a flat battery comes in between, the pass is done
//! again and gets a second line. The other way round, a pass could end up with
//! no line at all.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use tal_data::console::remark;
use tal_data::say;

use crate::checkpoint::{self, Checkpoint};
use crate::validation::Losses;

/// The names of the columns in the log. The columns line up, and are also
/// easy for a program to take apart at the spaces. Runs with a lambda below 1
/// have one more (see `Losses`).
pub fn table_header(lambda: f64) -> String {
    let score_only = if lambda < 1.0 { "  score_only_loss" } else { "" };
    format!("pass  training_loss  validation_loss  examples/s   seconds  learning_rate{score_only}")
}

/// What the log says about the training in one pass.
pub struct Training {
    pub loss: f64,
    pub examples: u64,
    pub seconds: f64,
    pub last_rate: f64,
}

/// One line of the table. `losses` are the ones after the pass. The starting
/// weights have losses too, but no training to report.
pub fn table_line(pass: u32, training: Option<&Training>, losses: &Losses) -> String {
    let (loss, speed, seconds, rate) = match training {
        Some(t) => (
            loss_text(t.loss),
            format!("{:.0}", t.examples as f64 / t.seconds),
            format!("{:.1}", t.seconds),
            format!("{:.9}", t.last_rate),
        ),
        None => ("-".into(), "-".into(), "-".into(), "-".into()),
    };
    let validation = loss_text(losses.validation);
    let score_only = losses.score_only.map_or(String::new(), |loss| format!("  {:>15}", loss_text(loss)));
    format!("{pass:>4}  {loss:>13}  {validation:>15}  {speed:>10}  {seconds:>8}  {rate:>13}{score_only}")
}

/// A loss the way the log writes it.
fn loss_text(loss: f64) -> String {
    format!("{loss:.8}")
}

/// Makes sure that the log tells about every pass a run has finished, before
/// the run goes on from `state`.
pub fn check_log(run: &Path, state: &Checkpoint) -> Result<(), String> {
    let path = run.join("log.txt");
    let text = read(&path)?;
    for pass in 0..=state.passes_done {
        let problem = match validation_loss(&text, state.settings.lambda, pass) {
            None => format!("has no line for pass {pass}"),
            Some(loss) if pass == state.passes_done && loss != loss_text(state.validation_loss) => {
                format!("gives another validation loss for pass {pass} than its checkpoint")
            }
            Some(_) => continue,
        };
        let way_out = if pass == 0 {
            "start a new run in another folder".to_string()
        } else {
            let name = checkpoint::file_name(pass);
            format!("delete {name} and all later checkpoints. Those passes are then done again, with the same result")
        };
        return Err(format!(
            "{} {problem}. The log is the public record of the run, so the run does not go on without it. Put the \
             file back as it was, or {way_out}",
            path.display()
        ));
    }
    Ok(())
}

/// Finds the lowest validation loss of a run, as the log gives it, and the pass
/// after which it was reached. If two passes are equal, the later one counts.
///
/// Which pass becomes a network may be decided by this number, but never by the
/// result of a game (see the plan in `matches/README.md`). So the log names it,
/// and nobody has to look for it.
pub fn lowest_loss(run: &Path, lambda: f64, passes_done: u32) -> Result<(u32, String), String> {
    let text = read(&run.join("log.txt"))?;
    let mut lowest: Option<(f64, u32, &str)> = None;
    for pass in 0..=passes_done {
        let Some(loss) = validation_loss(&text, lambda, pass) else { continue };
        let number: f64 = loss.parse().map_err(|_| format!("the log gives '{loss}' as a validation loss"))?;
        if lowest.is_none_or(|(least, ..)| number <= least) {
            lowest = Some((number, pass, loss));
        }
    }
    let (_, pass, loss) = lowest.ok_or("the log gives no validation loss")?;
    Ok((pass, loss.to_string()))
}

/// The validation loss after this pass, as the text of a log gives it.
fn validation_loss(text: &str, lambda: f64, pass: u32) -> Option<&str> {
    let columns = table_header(lambda).split_whitespace().count();
    // A pass that was done again has two lines. The last one counts.
    text.lines().rev().find_map(|line| {
        let line: Vec<&str> = line.split_whitespace().collect();
        (line.len() == columns && line[0] == pass.to_string()).then(|| line[2])
    })
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// The log file. Every line also goes to the screen.
pub struct Log {
    file: File,
    path: PathBuf,
}

impl Log {
    pub fn create(run: &Path) -> Result<Log, String> {
        let path = run.join("log.txt");
        let file = File::create_new(&path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(Log { file, path })
    }

    /// Opens the log of an earlier start, to add to its end.
    pub fn reopen(run: &Path) -> Result<Log, String> {
        let path = run.join("log.txt");
        let problem = |e: std::io::Error| format!("cannot open {}: {e}", path.display());
        let mut file = OpenOptions::new().read(true).append(true).open(&path).map_err(problem)?;
        // If the last line was cut off in the middle, end it first.
        if file.metadata().map_err(problem)?.len() > 0 {
            let mut last = [0u8];
            file.seek(SeekFrom::End(-1)).and_then(|_| file.read_exact(&mut last)).map_err(problem)?;
            if last != *b"\n" {
                file.write_all(b"\n").map_err(problem)?;
            }
        }
        Ok(Log { file, path })
    }

    pub fn line(&mut self, text: &str) -> Result<(), String> {
        say!("{text}");
        self.write(text)
    }

    /// A line that somebody has to see. It goes to standard error instead of
    /// the ordinary output, so that it does not drown in it.
    pub fn warning(&mut self, text: &str) -> Result<(), String> {
        remark(text);
        self.write(&format!("# {text}"))
    }

    /// Waits until everything written so far is safely on the disk, where not
    /// even a flat battery can take it away.
    pub fn settle(&mut self) -> Result<(), String> {
        self.file.sync_all().map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }

    fn write(&mut self, line: &str) -> Result<(), String> {
        self.file
            .write_all(format!("{line}\n").as_bytes())
            .map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }
}

/// A whole number with commas, so that people can read it: 50,000,000.
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;

    #[test]
    fn long_numbers_get_commas() {
        for (number, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (16_384, "16,384"),
            (123_456, "123,456"),
            (50_000_000, "50,000,000"),
        ] {
            assert_eq!(grouped(number), text);
        }
    }

    #[test]
    fn the_table_lines_up_with_its_header() {
        let training = Training { loss: 0.012345678, examples: 50_000_000, seconds: 40.0, last_rate: 0.000993910 };
        let losses = |validation, score_only| Losses { validation, score_only };
        for (lambda, line, expected) in [
            (
                1.0,
                table_line(3, Some(&training), &losses(0.01, None)),
                "   3     0.01234568       0.01000000     1250000      40.0    0.000993910",
            ),
            (
                1.0,
                table_line(0, None, &losses(0.25, None)),
                "   0              -       0.25000000           -         -              -",
            ),
            (
                0.9,
                table_line(3, Some(&training), &losses(0.01, Some(0.002))),
                "   3     0.01234568       0.01000000     1250000      40.0    0.000993910       0.00200000",
            ),
        ] {
            assert_eq!(line, expected);
            let header = table_header(lambda);
            assert_eq!(line.len(), header.len());
            assert_eq!(line.split_whitespace().count(), header.split_whitespace().count());
        }
    }

    #[test]
    fn the_lowest_loss_is_found() {
        let folder = TempFolder::new("log-lowest");
        let lowest = |lambda, passes| lowest_loss(folder.root(), lambda, passes);
        assert!(lowest(1.0, 3).unwrap_err().contains("log.txt"), "there is no log yet");
        // The lines of a run that broke off after pass 2 and did it again. The
        // last line about a pass counts, and a remark is never a line of the
        // table, even if it has as many words as one.
        let table = |losses: &[(u32, f64)], score_only| {
            let line = |&(pass, validation)| table_line(pass, None, &Losses { validation, score_only }) + "\n";
            losses.iter().map(line).collect::<String>()
        };
        let text = |score_only| {
            let first = table(&[(0, 0.5), (1, 0.25), (2, 0.01)], score_only);
            let second = table(&[(2, 0.125), (3, 0.125), (4, 0.25)], score_only);
            format!("# 3 0.00001 0.00001 0 0\n{first}# Going on after pass 1\n{second}# five 5 0.0001 0 0\n")
        };
        for (lambda, score_only) in [(1.0, None), (0.5, Some(0.0625))] {
            fs::write(folder.path("log.txt"), text(score_only)).unwrap();
            for (passes, pass, loss) in [(0, 0, 0.5), (1, 1, 0.25), (2, 2, 0.125), (3, 3, 0.125), (4, 3, 0.125)] {
                assert_eq!(lowest(lambda, passes), Ok((pass, loss_text(loss))), "lambda {lambda}, {passes} passes");
            }
        }
        fs::write(folder.path("log.txt"), "# nothing yet\n").unwrap();
        assert!(lowest(1.0, 3).unwrap_err().contains("no validation loss"));
    }

    #[test]
    fn the_log_is_only_added_to() {
        let folder = TempFolder::new("log");
        assert!(Log::reopen(folder.root()).is_err(), "there is no log yet");
        let mut log = Log::create(folder.root()).unwrap();
        log.line("one").unwrap();
        drop(log);
        assert!(Log::create(folder.root()).is_err(), "an old log must not be replaced");

        // A line that was cut off half way is ended before going on.
        let path = folder.path("log.txt");
        fs::write(&path, "one\ntw").unwrap();
        Log::reopen(folder.root()).unwrap().line("three").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntw\nthree\n");
        Log::reopen(folder.root()).unwrap().line("four").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntw\nthree\nfour\n");
    }
}
