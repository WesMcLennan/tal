//! Reading the command line: pairs like `--seed 5` and switches like
//! `--resume`.
//!
//! Strict on purpose. A mistyped flag that was quietly ignored would start a
//! training run with other settings than the ones that were meant.

use std::path::PathBuf;
use std::str::FromStr;

/// The flags given for one command.
#[derive(Debug)]
pub struct Flags {
    values: Vec<(String, String)>,
    switches: Vec<String>,
}

impl Flags {
    /// Sorts the words after the command into flags. `with_value` and
    /// `without_value` list the flags the command knows.
    pub fn read(words: &[String], with_value: &[&str], without_value: &[&str]) -> Result<Flags, String> {
        let mut flags = Flags { values: Vec::new(), switches: Vec::new() };
        let mut words = words.iter();
        while let Some(word) = words.next() {
            if flags.text(word).is_some() || flags.is_set(word) {
                return Err(format!("{word} was given twice"));
            }
            if without_value.contains(&word.as_str()) {
                flags.switches.push(word.clone());
            } else if with_value.contains(&word.as_str()) {
                match words.next() {
                    Some(value) if !value.starts_with("--") && !value.is_empty() => {
                        flags.values.push((word.clone(), value.clone()));
                    }
                    _ => return Err(format!("{word} needs a value after it")),
                }
            } else {
                let mut known = with_value.to_vec();
                known.extend(without_value);
                return Err(format!("'{word}' is not known here. This command knows: {}", known.join(" ")));
            }
        }
        Ok(flags)
    }

    pub fn is_set(&self, name: &str) -> bool {
        self.switches.iter().any(|switch| switch == name)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.values.iter().find(|(flag, _)| flag == name).map(|(_, value)| value.as_str())
    }

    /// The path given with a flag that cannot be left out.
    pub fn path(&self, name: &str) -> Result<PathBuf, String> {
        self.text(name).map(PathBuf::from).ok_or_else(|| format!("{name} is missing"))
    }

    /// The number given with a flag, if it was given.
    pub fn number<T: FromStr>(&self, name: &str) -> Result<Option<T>, String> {
        match self.text(name) {
            None => Ok(None),
            Some(text) => match text.parse() {
                Ok(number) => Ok(Some(number)),
                Err(_) => Err(format!("{name} cannot be '{text}'")),
            },
        }
    }

    /// The number given with a flag that cannot be left out.
    pub fn needed_number<T: FromStr>(&self, name: &str) -> Result<T, String> {
        self.number(name)?.ok_or_else(|| format!("{name} is missing"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Flags, String> {
        let words: Vec<String> = line.split(' ').filter(|w| !w.is_empty()).map(String::from).collect();
        Flags::read(&words, &["--data", "--seed", "--lr"], &["--resume"])
    }

    #[test]
    fn values_and_switches_are_found_in_any_order() {
        let flags = read("--seed 5 --resume --data some/file.bin").unwrap();
        assert_eq!(flags.number::<u64>("--seed"), Ok(Some(5)));
        assert_eq!(flags.path("--data"), Ok(PathBuf::from("some/file.bin")));
        assert!(flags.is_set("--resume"));
        assert_eq!(flags.number::<f64>("--lr"), Ok(None));
        assert!(!read("").unwrap().is_set("--resume"));
    }

    #[test]
    fn anything_unexpected_is_an_error() {
        let error = |line: &str| read(line).expect_err("this should have been refused");
        assert!(error("--sede 5").contains("'--sede' is not known"));
        assert!(error("--seed=5").contains("not known"));
        assert!(error("--data a.bin b.bin").contains("'b.bin' is not known"));
        assert!(error("-seed 5").contains("not known"));
        assert!(error("--seed 5 --seed 6").contains("twice"));
        assert!(error("--resume --resume").contains("twice"));
        assert!(error("--seed").contains("needs a value"));
        assert!(error("--seed --resume").contains("needs a value"));
    }

    #[test]
    fn numbers_must_be_numbers() {
        assert!(read("--seed five").unwrap().number::<u64>("--seed").unwrap_err().contains("'five'"));
        assert!(read("--seed -1").unwrap().number::<u64>("--seed").is_err());
        assert!(read("--seed 1.5").unwrap().number::<u64>("--seed").is_err());
        assert!(read("--seed 99999999999999999999").unwrap().number::<u64>("--seed").is_err());
        assert_eq!(read("--lr 1e-3").unwrap().number::<f64>("--lr"), Ok(Some(0.001)));
        assert!(read("").unwrap().needed_number::<u64>("--seed").unwrap_err().contains("missing"));
        assert!(read("").unwrap().path("--data").unwrap_err().contains("missing"));
    }
}
