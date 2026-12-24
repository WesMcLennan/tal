//! Cutting a file of games into single games.
//!
//! `tal-data` has a strict reader for games (`tal_data::pgn`). Where the text is
//! damaged it stops, because it no longer knows where it is. That is right for
//! the test openings, which must be perfect. But a file with a month of
//! tournament games always has a few odd ones in it: somebody typed `--+`
//! where a result should be. Losing everything that comes after it would be
//! silly.
//!
//! So the file is cut into pieces first, and each piece gets a reader of its
//! own. A new piece begins at every line that starts with `[Event "`. In files
//! made by the book, that is the first line of every game. If the text of a
//! game is damaged, only this game is lost.

use std::io::{BufRead, Read};

/// No single game is this long. The longest ones have a few ten thousand
/// characters, comments included. This stops the program from filling the
/// computer's memory with a file that does not hold games at all.
const LONGEST_GAME: usize = 16 * 1024 * 1024;

/// The first line of every game starts with this.
const FIRST_TAG: &[u8] = b"[Event \"";

/// What a file packed by the program `zstd` starts with.
const PACKED: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

/// A piece of the file, normally with one game in it.
#[derive(Debug, PartialEq, Eq)]
pub struct Piece {
    /// The line of the file it starts on, counting from 1.
    pub line: u64,
    pub text: Vec<u8>,
}

/// Takes pieces out of a file, one by one. Put together again, they are the
/// whole file.
pub struct Pieces<R: BufRead> {
    input: R,
    /// The number of the next line.
    line: u64,
    /// The first line of the next piece, once it has been read. Only by reading
    /// it do we find out that the piece before it has ended.
    ahead: Vec<u8>,
}

impl<R: BufRead> Pieces<R> {
    pub fn new(input: R) -> Pieces<R> {
        Pieces { input, line: 1, ahead: Vec::new() }
    }

    /// The next piece, or `None` at the end of the file.
    pub fn next(&mut self) -> Result<Option<Piece>, String> {
        let mut piece = Piece { line: self.line, text: std::mem::take(&mut self.ahead) };
        if !piece.text.is_empty() {
            piece.line -= 1; // Its first line has been counted already.
        }
        loop {
            let start = piece.text.len();
            let room = (LONGEST_GAME - start) as u64;
            let mut input = self.input.by_ref().take(room);
            input.read_until(b'\n', &mut piece.text).map_err(|e| format!("cannot read the games: {e}"))?;
            if piece.text.len() == LONGEST_GAME {
                return Err(format!(
                    "what starts on line {} is longer than any game can be. Is this really a file of games (PGN)?",
                    piece.line
                ));
            }
            if piece.text.len() == start {
                return Ok(if start == 0 { None } else { Some(piece) });
            }
            if self.line == 1 && piece.text.starts_with(&PACKED) {
                return Err(
                    "the games are still packed (zstd). Unpack them first: zstd -dc FILE | tal-exam pick \
                            --games - ..."
                        .to_string(),
                );
            }
            self.line += 1;
            if start > 0 && piece.text[start..].starts_with(FIRST_TAG) {
                self.ahead = piece.text.split_off(start);
                return Ok(Some(piece));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &[u8]) -> Result<Vec<Piece>, String> {
        let mut pieces = Pieces::new(text);
        let mut found = Vec::new();
        while let Some(piece) = pieces.next()? {
            found.push(piece);
        }
        Ok(found)
    }

    #[test]
    fn every_event_line_starts_a_new_piece() {
        let text = "[Event \"A\"]\n[White \"Ann\"]\n\n1. e4 {[Event \"no\"]} *\n\n[Event \"B\"]\n\n1. d4 *\n[Event \"C\"]";
        let pieces = cut(text.as_bytes()).unwrap();
        let shown: Vec<(u64, &str)> =
            pieces.iter().map(|piece| (piece.line, std::str::from_utf8(&piece.text).unwrap())).collect();
        assert_eq!(
            shown,
            [
                (1, "[Event \"A\"]\n[White \"Ann\"]\n\n1. e4 {[Event \"no\"]} *\n\n"),
                (6, "[Event \"B\"]\n\n1. d4 *\n"),
                (9, "[Event \"C\"]"),
            ]
        );
    }

    #[test]
    fn nothing_is_lost_on_the_way() {
        for text in [
            "",
            "\n",
            "\n\n[Event \"A\"]\n1. e4 *\n[Event \"B\"]\n\n",
            "\u{feff}[Event \"A\"]\r\n\r\n1. e4 *\r\n",
            "[Event \"A\"]\n[Event \"B\"]\n[Event \"C\"]\n",
            "1. e4 *\n\n1. d4 *\n",
        ] {
            let pieces = cut(text.as_bytes()).unwrap();
            let mut line = 1;
            for piece in &pieces {
                assert_eq!(piece.line, line, "in {text:?}");
                line += piece.text.iter().filter(|byte| **byte == b'\n').count() as u64;
            }
            assert_eq!(
                pieces.iter().flat_map(|piece| piece.text.clone()).collect::<Vec<u8>>(),
                text.as_bytes()
            );
        }
    }

    #[test]
    fn files_that_are_no_games_are_refused() {
        assert!(cut(&[0x28, 0xb5, 0x2f, 0xfd, 4, 88, 10]).unwrap_err().contains("zstd -dc"));
        let endless = vec![b'x'; LONGEST_GAME + 5];
        assert!(cut(&endless).unwrap_err().contains("line 1 is longer than any game"));
        let many_lines = b"some text\n".repeat(LONGEST_GAME / 10 + 5);
        assert!(cut(&many_lines).unwrap_err().contains("line 1 is longer than any game"));
    }
}
