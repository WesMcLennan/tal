//! Reading the command line.
//!
//! Deliberately strict. An option we do not know, an option given twice or
//! an option without its value stops the program before it does anything.
//! A mistyped `--min-dpeth 20` must not quietly run with some other depth.

use std::str::FromStr;

/// The command line of one command, taken apart.
#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    /// Everything that is not an option: file names.
    words: Vec<String>,
    /// Options with their values: `--seed 7` is `("--seed", "7")`.
    options: Vec<(String, String)>,
}

impl Args {
    /// Takes the arguments after the command's name apart. `known` lists the
    /// options this command has. Every option needs exactly one value.
    pub fn parse(given: &[String], known: &[&str]) -> Result<Args, String> {
        let mut args = Args { words: Vec::new(), options: Vec::new() };
        let mut rest = given.iter();
        while let Some(arg) = rest.next() {
            if !arg.starts_with('-') {
                args.words.push(arg.clone());
                continue;
            }
            if !known.contains(&arg.as_str()) {
                return Err(format!("unknown option {arg}"));
            }
            if args.optional(arg).is_some() {
                return Err(format!("the option {arg} is given twice"));
            }
            match rest.next() {
                Some(value) if !value.starts_with("--") => args.options.push((arg.clone(), value.clone())),
                _ => return Err(format!("the option {arg} needs a value after it")),
            }
        }
        Ok(args)
    }

    /// The value of an option, or `None` if it was not given.
    pub fn optional(&self, name: &str) -> Option<&str> {
        self.options.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    /// The value of an option that has no default.
    pub fn required(&self, name: &str) -> Result<&str, String> {
        self.optional(name).ok_or_else(|| format!("the option {name} is required and has no default"))
    }

    /// The one file name this command takes.
    pub fn one_word(&self, what: &str) -> Result<&str, String> {
        match self.words.as_slice() {
            [word] => Ok(word),
            [] => Err(format!("missing: {what}")),
            [_, extra, ..] => Err(format!("'{extra}' is one thing too many (expected only {what})")),
        }
    }

    /// The file names, for commands that take one or more.
    pub fn one_or_more_words(&self, what: &str) -> Result<&[String], String> {
        match self.words.as_slice() {
            [] => Err(format!("missing: {what}")),
            words => Ok(words),
        }
    }

    /// For commands that take options only.
    pub fn no_words(&self) -> Result<(), String> {
        match self.words.first() {
            None => Ok(()),
            Some(word) => Err(format!("'{word}' is not expected here")),
        }
    }
}

/// Reads the value of an option as a whole number.
pub fn number<T: FromStr>(name: &str, value: &str) -> Result<T, String> {
    value.parse().map_err(|_| format!("{name} needs a whole number in a sensible range, not '{value}'"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Args, String> {
        let given: Vec<String> = line.split(' ').filter(|w| !w.is_empty()).map(String::from).collect();
        Args::parse(&given, &["--seed", "--out"])
    }

    #[test]
    fn options_and_words_in_any_order() {
        for line in ["file.bin --seed 7 --out x", "--seed 7 file.bin --out x", "--out x --seed 7 file.bin"] {
            let args = parse(line).unwrap();
            assert_eq!(args.required("--seed"), Ok("7"));
            assert_eq!(args.required("--out"), Ok("x"));
            assert_eq!(args.one_word("a file"), Ok("file.bin"));
            assert!(args.no_words().is_err());
        }
        assert_eq!(parse("--seed -5").unwrap().optional("--seed"), Some("-5"));
    }

    #[test]
    fn mistakes_are_refused() {
        assert!(parse("--sede 7").unwrap_err().contains("unknown option --sede"));
        assert!(parse("--seed=7").unwrap_err().contains("unknown option"));
        assert!(parse("-s 7").unwrap_err().contains("unknown option -s"));
        assert!(parse("--seed 7 --seed 8").unwrap_err().contains("twice"));
        assert!(parse("--seed").unwrap_err().contains("needs a value"));
        assert!(parse("--seed --out x").unwrap_err().contains("needs a value"));
        assert!(parse("").unwrap().required("--seed").unwrap_err().contains("required"));
        assert!(parse("").unwrap().one_word("a file").is_err());
        assert!(parse("a b").unwrap().one_word("a file").unwrap_err().contains("'b'"));
    }

    #[test]
    fn some_commands_take_many_words() {
        let args = parse("b --seed 7 a c").unwrap();
        assert_eq!(args.one_or_more_words("files").unwrap(), ["b", "a", "c"]);
        assert_eq!(parse("--seed 7").unwrap().one_or_more_words("files"), Err("missing: files".to_string()));
    }

    #[test]
    fn numbers_must_be_numbers_in_range() {
        assert_eq!(number::<u8>("--min-depth", "20"), Ok(20));
        assert!(number::<u8>("--min-depth", "256").is_err());
        assert!(number::<u64>("--seed", "-1").is_err());
        assert!(number::<u64>("--seed", "7.5").is_err());
        assert!(number::<u64>("--seed", "").is_err());
    }
}
