//! Walking through JSON text without building anything in memory.
//!
//! JSON is a common text format for data. A value is a text in quotation
//! marks, a number, `true`, `false`, `null`, a list `[1, 2]`, or an
//! "object": a set of named values, `{"depth": 36, "knodes": 206765}`.
//!
//! The usual way to read JSON is to turn the whole text into a tree of
//! objects first and then look things up in the tree. For a file with
//! hundreds of millions of lines that is far too slow: nearly all the time
//! would go into building trees and throwing them away. This scanner walks
//! along the text once, from left to right. At every name the caller decides:
//! read the value, or skip it. Normally nothing is copied at all.
//!
//! The order of the names and the blanks between things make no difference
//! in JSON, so they make none here.

use std::borrow::Cow;

/// Why a text could not be read, and where (counted in bytes from 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Problem {
    pub at: usize,
    pub what: &'static str,
}

/// How many objects and lists may stand inside each other. The data we read
/// is five deep. Without a limit, a damaged line of a million `[` would
/// exhaust the program's memory for nested calls and crash it.
const DEEPEST: u32 = 32;

pub struct Scanner<'a> {
    text: &'a [u8],
    at: usize,
    depth: u32,
}

impl<'a> Scanner<'a> {
    pub fn new(text: &'a [u8]) -> Scanner<'a> {
        Scanner { text, at: 0, depth: 0 }
    }

    /// Describes a problem at the current place.
    pub fn problem(&self, what: &'static str) -> Problem {
        Problem { at: self.at, what }
    }

    /// Reads an object. For every name in it, `field` is called and must
    /// either read the value or skip it.
    pub fn object(
        &mut self,
        mut field: impl FnMut(&mut Scanner<'a>, &[u8]) -> Result<(), Problem>,
    ) -> Result<(), Problem> {
        self.open(b'{', "expected '{'")?;
        if self.eat(b'}') {
            self.depth -= 1;
            return Ok(());
        }
        loop {
            let name = self.string()?;
            self.expect(b':', "expected ':' after a name")?;
            field(self, &name)?;
            if !self.eat(b',') {
                self.expect(b'}', "expected ',' or '}'")?;
                self.depth -= 1;
                return Ok(());
            }
        }
    }

    /// Reads a list. `item` is called for every value in it and must either
    /// read the value or skip it.
    pub fn list(
        &mut self,
        mut item: impl FnMut(&mut Scanner<'a>) -> Result<(), Problem>,
    ) -> Result<(), Problem> {
        self.open(b'[', "expected '['")?;
        if self.eat(b']') {
            self.depth -= 1;
            return Ok(());
        }
        loop {
            item(self)?;
            if !self.eat(b',') {
                self.expect(b']', "expected ',' or ']'")?;
                self.depth -= 1;
                return Ok(());
            }
        }
    }

    /// Reads a text in quotation marks. Normally the answer is simply the
    /// stretch of the line between the marks. Only if special characters in
    /// it were written with a backslash is a corrected copy made.
    pub fn string(&mut self) -> Result<Cow<'a, [u8]>, Problem> {
        self.expect(b'"', "expected a text in quotation marks")?;
        let start = self.at;
        let mut plain = true;
        loop {
            let rest = &self.text[self.at.min(self.text.len())..];
            match rest.iter().position(|&byte| byte == b'"' || byte == b'\\') {
                None => return Err(Problem { at: start, what: "a text is never closed" }),
                Some(offset) if rest[offset] == b'"' => {
                    let raw = &self.text[start..self.at + offset];
                    self.at += offset + 1;
                    return if plain { Ok(Cow::Borrowed(raw)) } else { unescape(raw, start).map(Cow::Owned) };
                }
                Some(offset) => {
                    // A backslash: whatever follows it does not end the text.
                    plain = false;
                    self.at += offset + 2;
                }
            }
        }
    }

    /// Reads a whole number. Decimals and numbers too large to hold are
    /// refused.
    pub fn whole_number(&mut self) -> Result<i64, Problem> {
        self.skip_blanks();
        let start = self.at;
        let negative = self.peek() == Some(b'-');
        if negative {
            self.at += 1;
        }
        let first_digit = self.at;
        let mut value: i64 = 0;
        while let Some(digit @ b'0'..=b'9') = self.peek() {
            value = value
                .checked_mul(10)
                .and_then(|v| v.checked_add(i64::from(digit - b'0')))
                .ok_or(Problem { at: start, what: "a number is too large" })?;
            self.at += 1;
        }
        if self.at == first_digit || matches!(self.peek(), Some(b'.' | b'e' | b'E')) {
            return Err(Problem { at: start, what: "expected a whole number" });
        }
        Ok(if negative { -value } else { value })
    }

    /// Skips one value of any kind.
    pub fn skip_value(&mut self) -> Result<(), Problem> {
        self.skip_blanks();
        match self.peek() {
            Some(b'"') => self.string().map(drop),
            Some(b'{') => self.object(|scanner, _| scanner.skip_value()),
            Some(b'[') => self.list(|scanner| scanner.skip_value()),
            Some(b'-' | b'0'..=b'9') => {
                while let Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') = self.peek() {
                    self.at += 1;
                }
                Ok(())
            }
            _ => {
                for word in [&b"true"[..], b"false", b"null"] {
                    if self.text[self.at..].starts_with(word) {
                        self.at += word.len();
                        return Ok(());
                    }
                }
                Err(self.problem("expected a value"))
            }
        }
    }

    /// Makes sure that nothing but blanks is left.
    pub fn end(&mut self) -> Result<(), Problem> {
        self.skip_blanks();
        if self.at < self.text.len() {
            return Err(self.problem("there is something after the end"));
        }
        Ok(())
    }

    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn skip_blanks(&mut self) {
        while let Some(b' ' | b'\t' | b'\r' | b'\n') = self.peek() {
            self.at += 1;
        }
    }

    /// Steps over `wanted` if it is what comes next.
    fn eat(&mut self, wanted: u8) -> bool {
        self.skip_blanks();
        let found = self.peek() == Some(wanted);
        if found {
            self.at += 1;
        }
        found
    }

    fn expect(&mut self, wanted: u8, what: &'static str) -> Result<(), Problem> {
        if self.eat(wanted) {
            Ok(())
        } else {
            Err(self.problem(what))
        }
    }

    fn open(&mut self, bracket: u8, what: &'static str) -> Result<(), Problem> {
        self.expect(bracket, what)?;
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err(self.problem("too many brackets inside each other"));
        }
        Ok(())
    }
}

/// Undoes backslash spellings: `\/` is `/`, `\"` is `"`, `\u0041` is `A`.
fn unescape(raw: &[u8], start: usize) -> Result<Vec<u8>, Problem> {
    let mut out = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        if raw[at] != b'\\' {
            out.push(raw[at]);
            at += 1;
            continue;
        }
        let bad = Problem { at: start + at, what: "an unknown backslash spelling" };
        match raw.get(at + 1).ok_or(bad)? {
            b'u' => {
                let digits = raw.get(at + 2..at + 6).and_then(|d| std::str::from_utf8(d).ok()).ok_or(bad)?;
                let code = u32::from_str_radix(digits, 16).map_err(|_| bad)?;
                // Some rare characters are written as two codes in a row.
                // None can occur in anything we use, so each becomes the
                // "unknown character" sign, which matches nothing.
                let letter = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
                out.extend_from_slice(letter.encode_utf8(&mut [0; 4]).as_bytes());
                at += 6;
                continue;
            }
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'b' => out.push(8),
            b'f' => out.push(12),
            same @ (b'"' | b'\\' | b'/') => out.push(*same),
            _ => return Err(bad),
        }
        at += 2;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Skips one value and checks that nothing follows it.
    fn check(text: &str) -> Result<(), Problem> {
        let mut scanner = Scanner::new(text.as_bytes());
        scanner.skip_value()?;
        scanner.end()
    }

    #[test]
    fn well_formed_values_can_be_skipped() {
        for text in [
            "{}",
            "[]",
            "\"\"",
            "0",
            "-12.5e+3",
            "true",
            " [ 1 , [ ] , { \"a\" : null } , \"b\\\"]\" , false ] ",
            "{\"a\":{\"b\":[{\"c\":[1,2,3]}]},\"d\":\"}\"}",
            "{\"\\u0061\\n\\\\\":1}\r",
        ] {
            assert_eq!(check(text), Ok(()), "{text}");
        }
    }

    #[test]
    fn damaged_text_is_refused() {
        for text in [
            "", " ", "{", "}", "[", "]", "[1", "[1,", "[1,]", "[1 2]", "{\"a\"}", "{\"a\":}", "{\"a\":1,}", "{a:1}",
            "{\"a\":1", "\"abc", "\"abc\\", "\"abc\\\"", "\"\\q\"", "\"\\u12\"", "\"\\u12g4\"", "nul", "tru e", "{} {}",
            "[}", "{]", "x", "+1", "'a'",
        ] {
            assert!(check(text).is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn a_problem_says_where_it_is() {
        assert_eq!(check("[1, 2 3]"), Err(Problem { at: 6, what: "expected ',' or ']'" }));
        assert_eq!(check("{\"a\" 1}"), Err(Problem { at: 5, what: "expected ':' after a name" }));
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let ok = format!("{}{}", "[".repeat(32), "]".repeat(32));
        assert_eq!(check(&ok), Ok(()));
        assert!(check(&"[".repeat(1_000_000)).is_err());
        assert!(check(&"{\"a\":".repeat(1_000_000)).is_err());
        // Many brackets one after the other are fine.
        let flat = format!("[{}[]]", "[],{},".repeat(1000));
        assert_eq!(check(&flat), Ok(()));
    }

    #[test]
    fn numbers() {
        let read = |text: &str| Scanner::new(text.as_bytes()).whole_number();
        assert_eq!(read("0"), Ok(0));
        assert_eq!(read(" -17,"), Ok(-17));
        assert_eq!(read("9223372036854775807"), Ok(i64::MAX));
        for text in ["9223372036854775808", "99999999999999999999999", "1.5", "1e3", "-", "", "x", "\"1\"", "null"] {
            assert!(read(text).is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn texts_are_borrowed_unless_a_backslash_forces_a_copy() {
        let read = |text: &'static str| Scanner::new(text.as_bytes()).string().unwrap();
        let plain = read("\"g2e4 f7f5\"");
        assert_eq!(plain, Cow::Borrowed(b"g2e4 f7f5"));
        assert!(matches!(plain, Cow::Borrowed(_)));
        assert_eq!(read("\"8\\/8 \\\"w\\\" \\u002d \\u00e9\""), Cow::Borrowed("8/8 \"w\" - \u{e9}".as_bytes()));
        // Half of a two-code character is not an error, just unknown.
        assert_eq!(read("\"\\ud83d\""), Cow::Borrowed("\u{fffd}".as_bytes()));
    }

    #[test]
    fn the_caller_sees_every_name_in_order() {
        let mut names = Vec::new();
        let mut scanner = Scanner::new(b" { \"b\" : [1] , \"a\":2,\"\\u0063\":{} } ");
        scanner
            .object(|s, name| {
                names.push(String::from_utf8(name.to_vec()).unwrap());
                s.skip_value()
            })
            .unwrap();
        scanner.end().unwrap();
        assert_eq!(names, ["b", "a", "c"]);
    }
}
