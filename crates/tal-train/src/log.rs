//! `log.txt`: what happened during a training run, one line for each pass over
//! the data. Lines are only ever added, never changed.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The names of the columns in the log. The columns line up, and are also
/// easy for a program to take apart at the spaces.
pub const TABLE_HEADER: &str = "pass  training_loss  validation_loss  examples/s   seconds  learning_rate";

/// What the log says about the training in one pass.
pub struct Training {
    pub loss: f64,
    pub examples: u64,
    pub seconds: f64,
    pub last_rate: f64,
}

/// One line of the table. The starting weights have a validation loss but no
/// training to report.
pub fn table_line(pass: u32, training: Option<&Training>, validation_loss: f64) -> String {
    let (loss, speed, seconds, rate) = match training {
        Some(t) => (
            format!("{:.8}", t.loss),
            format!("{:.0}", t.examples as f64 / t.seconds),
            format!("{:.1}", t.seconds),
            format!("{:.9}", t.last_rate),
        ),
        None => ("-".into(), "-".into(), "-".into(), "-".into()),
    };
    format!("{pass:>4}  {loss:>13}  {validation_loss:>15.8}  {speed:>10}  {seconds:>8}  {rate:>13}")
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
        println!("{text}");
        self.write(text)
    }

    /// A line that somebody has to see. It goes to standard error instead of
    /// the ordinary output, so that it does not drown in it.
    pub fn warning(&mut self, text: &str) -> Result<(), String> {
        eprintln!("{text}");
        self.write(&format!("# {text}"))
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
    use std::fs;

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
        let line = table_line(3, Some(&training), 0.01);
        assert_eq!(line, "   3     0.01234568       0.01000000     1250000      40.0    0.000993910");
        let start = table_line(0, None, 0.25);
        assert_eq!(start, "   0              -       0.25000000           -         -              -");
        for text in [&line, &start] {
            assert_eq!(text.len(), TABLE_HEADER.len());
            assert_eq!(text.split_whitespace().count(), TABLE_HEADER.split_whitespace().count());
        }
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
