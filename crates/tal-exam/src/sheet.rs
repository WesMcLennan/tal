//! The form of the two files the exam works with: the positions and the
//! results.
//!
//! Both are plain text. At the top are notes that say how the file was made,
//! one `# name: value` on each line. Then comes a table: a line with the names
//! of the columns, and one line for each row. Between two columns there is a
//! tab, so every spreadsheet program can open the table.
//!
//! ```text
//! # tal-exam positions, format 1
//! # seed: 1
//! number    position        grandmaster_move    event
//! 1         r1bqk2r/...     e1g1                World Cup
//! ```
//!
//! Neither the time of day nor any speed is written down: the same settings
//! must always give the same file. Names of folders are left out as well,
//! because they can hold a person's name and these files may be published.

use std::fmt::Display;

/// The notes at the top of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notes {
    /// The first line: what the file is, and the number of its format. The
    /// number goes up if the meaning of the columns ever changes.
    kind: String,
    entries: Vec<(String, String)>,
}

impl Notes {
    pub fn new(kind: &str) -> Notes {
        Notes { kind: kind.to_string(), entries: Vec::new() }
    }

    /// Adds a line. A line break inside the value would break the form, so it
    /// becomes a space.
    pub fn add(&mut self, name: &str, value: impl Display) {
        self.entries.push((name.to_string(), value.to_string().replace(['\n', '\r'], " ")));
    }

    /// The value on the line called `name`.
    pub fn get(&self, name: &str) -> Result<&str, String> {
        let entry = self.entries.iter().find(|(key, _)| key == name);
        entry.map(|(_, value)| value.as_str()).ok_or_else(|| format!("its notes do not mention '{name}'"))
    }

    /// The value on the line called `name`, which must be a whole number.
    pub fn number(&self, name: &str) -> Result<u64, String> {
        let value = self.get(name)?;
        value.parse().map_err(|_| format!("its notes say '{name}: {value}', which is not a number"))
    }

    /// Everything that stands above the first row: the notes, and the names of
    /// the columns.
    pub fn to_text(&self, columns: &[&str]) -> String {
        let mut text = format!("# {}\n", self.kind);
        for (name, value) in &self.entries {
            text.push_str(&format!("# {name}: {value}\n"));
        }
        text + &columns.join("\t") + "\n"
    }
}

/// Takes a file apart into its notes and the rows of its table.
pub fn read<'a>(text: &'a str, kind: &str, columns: &[&str]) -> Result<(Notes, Vec<&'a str>), String> {
    let mut lines = text.lines();
    if lines.next().and_then(|line| line.strip_prefix("# ")) != Some(kind) {
        return Err(format!("this is not a file of the kind '{kind}'"));
    }
    let mut notes = Notes::new(kind);
    for line in lines.by_ref() {
        let Some(note) = line.strip_prefix("# ") else {
            if line != columns.join("\t") {
                return Err(format!("its columns are not the ones expected: '{line}'"));
            }
            return Ok((notes, lines.collect()));
        };
        let (name, value) = note.split_once(": ").ok_or_else(|| format!("'{note}' has no 'name: value'"))?;
        if notes.get(name).is_ok() {
            return Err(format!("its notes mention '{name}' twice"));
        }
        notes.add(name, value);
    }
    Err("it ends before the table begins".to_string())
}

/// Text from the outside, made fit for one field of a table, or for one line on
/// the screen: without tabs, line breaks and other control characters (those that
/// are commands and not letters). A `?` stands for "nothing known", as it does in
/// files of games.
pub fn tidy(text: &str) -> String {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    match text.trim() {
        "" => "?".to_string(),
        text => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIND: &str = "a test, format 1";
    const COLUMNS: [&str; 2] = ["number", "name"];

    fn notes() -> Notes {
        let mut notes = Notes::new(KIND);
        notes.add("seed", 7);
        notes.add("odd value", "a: b\nc");
        notes
    }

    #[test]
    fn a_file_reads_back_the_same() {
        let text = notes().to_text(&COLUMNS) + "1\tAnn\n2\tBob\n";
        assert_eq!(
            text,
            "# a test, format 1\n# seed: 7\n# odd value: a: b c\nnumber\tname\n1\tAnn\n2\tBob\n"
        );
        let (back, rows) = read(&text, KIND, &COLUMNS).unwrap();
        assert_eq!(back, notes());
        assert_eq!(rows, ["1\tAnn", "2\tBob"]);
        assert_eq!(back.number("seed"), Ok(7));
        assert_eq!(back.get("odd value"), Ok("a: b c"));
        assert!(back.number("odd value").unwrap_err().contains("not a number"));
        assert!(back.get("depth").unwrap_err().contains("'depth'"));
        // A table may be empty.
        assert_eq!(read(&notes().to_text(&COLUMNS), KIND, &COLUMNS).unwrap().1.len(), 0);
    }

    #[test]
    fn other_files_are_refused() {
        for (text, clue) in [
            ("", "not a file of the kind"),
            ("# a test, format 2\nnumber\tname\n", "not a file of the kind"),
            ("[Event \"?\"]\n", "not a file of the kind"),
            ("# a test, format 1\n", "before the table"),
            ("# a test, format 1\n# seed: 7\n", "before the table"),
            ("# a test, format 1\n# seed 7\nnumber\tname\n", "'name: value'"),
            ("# a test, format 1\n# a: 1\n# a: 1\nnumber\tname\n", "twice"),
            ("# a test, format 1\nnumber\tnames\n1\tAnn\n", "columns"),
            ("# a test, format 1\n1\tAnn\n", "columns"),
        ] {
            let problem = read(text, KIND, &COLUMNS).unwrap_err();
            assert!(problem.contains(clue), "{text:?} gave: {problem}");
        }
    }

    #[test]
    fn text_from_outside_cannot_break_the_table() {
        assert_eq!(tidy("Carlsen, Magnus"), "Carlsen, Magnus");
        assert_eq!(tidy(" a\tb\r\nc\u{85}d "), "a b  c d");
        assert_eq!(tidy("Mamedov, Rə\u{15f}ad"), "Mamedov, Rə\u{15f}ad");
        for nothing in ["", " ", "\t", "?"] {
            assert_eq!(tidy(nothing), "?");
        }
    }
}
