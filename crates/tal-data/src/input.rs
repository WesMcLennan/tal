//! What must be known about the file being read.
//!
//! `filter-lichess` never sees the downloaded file itself, only the text that
//! `zstd` unpacks from it. So it cannot find out by itself which file that
//! is, or whether anything is missing from it. The person who starts it has
//! to say, and this is what gets written into the manifest. Without it nobody
//! could tell later what a pool of training examples was made from: the file
//! gets updated from time to time, and its name stays the same.
//!
//! One of the facts can be checked while reading, and is: the number of
//! lines. If a download is damaged, `zstd` stops there, and the rest is
//! simply missing. Usually that cuts a line in half, which is noticed. But if
//! the cut falls exactly between two lines, only counting them shows it.

use std::num::NonZeroU64;

use crate::args::{number, Args};
use crate::manifest::Manifest;

/// The options that describe the input. All of them are required.
pub const NAME: &str = "--input-name";
pub const DATE: &str = "--input-date";
pub const BYTES: &str = "--input-bytes";
pub const SHA256: &str = "--input-sha256";
pub const LINES: &str = "--expect-lines";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputFile {
    /// Its name, without folders.
    pub name: String,
    /// The day it was last changed, as given on the download page.
    pub date: String,
    /// Its size as downloaded, which means still packed.
    pub bytes: u64,
    /// Its fingerprint, as downloaded.
    pub sha256: String,
    /// How many lines it must have once it is unpacked.
    pub lines: u64,
}

impl InputFile {
    /// Reads the description from the command line. It cannot be checked
    /// against the file, but slips like a missing digit are noticed.
    pub fn from_args(args: &Args) -> Result<InputFile, String> {
        let name = args.required(NAME)?;
        // Manifests get published, and folder names can hold a person's name.
        if name.trim().is_empty() || name.contains(['/', '\\']) {
            return Err(format!("{NAME} must be the name of the file only, without folders, not '{name}'"));
        }
        let date = args.required(DATE)?;
        if !is_date(date) {
            return Err(format!("{DATE} must be a date like 2026-12-02 (year, month, day), not '{date}'"));
        }
        let sha256 = args.required(SHA256)?;
        if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{SHA256} needs 64 hexadecimal digits, not '{sha256}'"));
        }
        let count = |option| Ok::<u64, String>(number::<NonZeroU64>(option, args.required(option)?)?.get());
        Ok(InputFile {
            name: name.to_string(),
            date: date.to_string(),
            bytes: count(BYTES)?,
            sha256: sha256.to_ascii_lowercase(),
            lines: count(LINES)?,
        })
    }

    /// Adds the description to a manifest.
    pub fn describe(&self, manifest: &mut Manifest) {
        manifest.add("input name", &self.name);
        manifest.add("input date", &self.date);
        manifest.add("input bytes", self.bytes);
        manifest.add("input sha256", &self.sha256);
        manifest.add("input lines, expected", self.lines);
    }
}

/// Is this a day written as year-month-day, like 2026-12-02?
fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let [year, month, day] = parts.as_slice() else { return false };
    let within = |part: &str, digits: usize, low: u32, high: u32| {
        part.len() == digits
            && part.bytes().all(|b| b.is_ascii_digit())
            && part.parse().is_ok_and(|value: u32| (low..=high).contains(&value))
    };
    within(year, 4, 2000, 2999) && within(month, 2, 1, 12) && within(day, 2, 1, 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Program, VALID};

    const FINGERPRINT: &str = "0123456789ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef";

    /// Reads a full description in which one option has another value.
    fn read(changed: &str, value: &str) -> Result<InputFile, String> {
        let mut words = Vec::new();
        for (option, usual) in [
            (NAME, "evals.jsonl.zst"),
            (DATE, "2026-12-02"),
            (BYTES, "22600000000"),
            (SHA256, FINGERPRINT),
            (LINES, "418731891"),
        ] {
            words.extend([option.to_string(), if option == changed { value } else { usual }.to_string()]);
        }
        InputFile::from_args(&Args::parse(&words, &[NAME, DATE, BYTES, SHA256, LINES])?)
    }

    #[test]
    fn a_description_ends_up_in_the_manifest() {
        let input = read("", "").unwrap();
        let mut manifest = Manifest::new("filter-lichess", VALID, &Program::running().unwrap());
        input.describe(&mut manifest);
        assert_eq!(manifest.get("input name"), Ok("evals.jsonl.zst"));
        assert_eq!(manifest.get("input date"), Ok("2026-12-02"));
        assert_eq!(manifest.number("input bytes"), Ok(22_600_000_000));
        // In small letters, as `shasum` prints it, so that it can be compared.
        assert_eq!(manifest.get("input sha256"), Ok(FINGERPRINT.to_ascii_lowercase().as_str()));
        assert_eq!(manifest.number("input lines, expected"), Ok(418_731_891));
    }

    #[test]
    fn slips_are_noticed() {
        for (option, wrong) in [
            (NAME, "/home/ann/evals.jsonl.zst"),
            (NAME, "data\\evals.jsonl.zst"),
            (NAME, " "),
            (DATE, "2 December 2026"),
            (DATE, "2026-12"),
            (DATE, "2026-13-02"),
            (DATE, "2026-12-00"),
            (DATE, "2026-12-32"),
            (DATE, "26-12-02"),
            (DATE, "2026-12-2"),
            (DATE, "2026-+1-02"),
            (DATE, "2026-12-02-01"),
            (BYTES, "0"),
            (BYTES, "22.6GB"),
            (BYTES, "-1"),
            (SHA256, "abc"),
            (SHA256, &FINGERPRINT.replace('0', "g")),
            (LINES, "0"),
            (LINES, "418,731,891"),
        ] {
            let error = read(option, wrong).unwrap_err();
            assert!(error.contains(option) && error.contains(wrong), "{option} {wrong}: {error}");
        }
    }
}
