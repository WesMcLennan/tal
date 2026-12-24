//! Saying something to the person who started the program.
//!
//! Rust's usual `println!` and `eprintln!` crash the whole program when the
//! text cannot be written. That happens when whatever was showing or saving
//! the messages is closed before the run is over. Hours of games would be
//! lost because of a line about how many games are finished. Worse, a run
//! that had finished, with its file in place, would look like a failure.
//!
//! So everything `tal-gen` says goes through this file. If a message cannot be
//! delivered, the message is given up and not the run. This hides no failure:
//! the exit code still says whether the run went well.

use std::io::{self, ErrorKind, Write};

/// Prints what was asked for (the help text, the summary of a run) on the
/// standard output.
pub fn print(text: &str) {
    if let Some(complaint) = write(&mut io::stdout().lock(), text) {
        remark(&complaint);
    }
}

/// Writes a text. If that fails, returns what is worth saying about it.
fn write(out: &mut impl Write, text: &str) -> Option<String> {
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => None,
        // The reader has seen enough, as in `tal-gen --help | head`.
        Err(e) if e.kind() == ErrorKind::BrokenPipe => None,
        // For example a full disk, if the output is being saved to a file.
        Err(e) => Some(format!("tal-gen: cannot print everything: {e}")),
    }
}

/// Prints a line that is not part of the answer (progress, warnings, errors)
/// on the standard error output.
pub fn remark(line: &str) {
    // There is nobody left to tell if this fails.
    let _ = io::stderr().write_all(format!("{line}\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    /// An output that takes nothing.
    struct Broken(ErrorKind);

    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(self.0.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn it_says_so_when_something_is_lost_unless_nobody_wanted_it() {
        let mut page = Vec::new();
        assert_eq!(write(&mut page, "two\nlines\n"), None);
        assert_eq!(page, b"two\nlines\n");
        assert_eq!(write(&mut Broken(ErrorKind::BrokenPipe), "text"), None);
        let complaint = write(&mut Broken(ErrorKind::StorageFull), "text").unwrap();
        assert!(complaint.starts_with("tal-gen: cannot print everything: "), "{complaint}");
    }

    #[test]
    fn nothing_in_the_program_prints_in_a_way_that_can_crash() {
        let mut files = 0;
        for entry in fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap() {
            let path = entry.unwrap().path();
            let source = fs::read_to_string(&path).unwrap();
            for (number, line) in source.lines().enumerate() {
                let code = line.split("//").next().unwrap();
                // These are the endings of eprint and eprintln, too.
                for name in ["print", "println", "dbg"] {
                    assert!(!code.contains(&format!("{name}!")), "{}:{}: {line}", path.display(), number + 1);
                }
            }
            files += 1;
        }
        assert!(files > 10, "the program's source was not found");
    }
}
