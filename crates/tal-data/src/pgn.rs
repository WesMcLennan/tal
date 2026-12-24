//! Whole games, read from PGN files.
//!
//! PGN (Portable Game Notation) is the plain-text format chess games are
//! shared in. A game is a block of "tags", one fact each, and then the moves:
//!
//! ```text
//! [White "Morphy"]
//! [Black "Duke Karl and Count Isouard"]
//! [Result "1-0"]
//!
//! 1. e4 e5 2. Nf3 d6 {a comment} 3. d4 Bg4 $6 (3... exd4 is usual) 4. dxe5 1-0
//! ```
//!
//! Besides the moves there can be:
//!
//! * move numbers: `4.` before White's move, `4...` before Black's;
//! * comments: `{in braces}`, or `; from a semicolon to the end of the line`;
//! * side lines: `(moves that were not played, in round brackets)`, which can
//!   contain further side lines. They are skipped;
//! * marks: `!`, `?`, or a number after a dollar sign (`$6`). Skipped too;
//! * the result, which also ends the game: `1-0`, `0-1`, `1/2-1/2`, or `*`
//!   for "unknown or not finished".
//!
//! A game that does not start from the normal starting position says so with
//! a `FEN` tag (the position as text) and usually `[SetUp "1"]`.
//!
//! Reading happens in two steps. `PgnReader::next_game` takes the text apart
//! without knowing any chess. `GameText::replay` then plays the moves on a
//! board. They are separate because they fail differently: after a mistake
//! in the chess (an illegal move) the reader already stands at the next game,
//! so a caller with a million games may count the bad one and carry on.
//! After a mistake in the text itself it does not know where it is any more.
//! A caller that wants to lose only the damaged game has to cut the file into
//! games itself, and give each piece a reader of its own (`PgnReader::for_a_piece`).
//!
//! The file is read piece by piece, so its size does not matter.

use std::io::{BufRead, ErrorKind};

use tal_core::position::Position;
use tal_core::types::{Color, Move};

use crate::san::parse_san;

/// How a game ended, according to the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    WhiteWins,
    BlackWins,
    Draw,
    /// Written `*`: the game was not finished, or nobody knows.
    Unknown,
}

impl Outcome {
    fn from_text(text: &str) -> Option<Outcome> {
        match text {
            "1-0" => Some(Outcome::WhiteWins),
            "0-1" => Some(Outcome::BlackWins),
            "1/2-1/2" => Some(Outcome::Draw),
            "*" => Some(Outcome::Unknown),
            _ => None,
        }
    }
}

/// A comment, and where it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// How many moves of the game come before it. A comment straight after
    /// the third move (counting both sides' moves) has 3 here.
    pub after_moves: usize,
    pub text: String,
}

/// One move as written, not yet understood.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MoveText {
    san: String,
    /// The move number written in front of it, and how many dots followed.
    number: Option<(u32, u32)>,
    line: u64,
}

/// One game, taken apart but not yet played through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameText {
    /// Which game of the file this is, counting from 1.
    pub number: u64,
    /// The line of the file it starts on, counting from 1.
    pub line: u64,
    pub tags: Vec<(String, String)>,
    pub comments: Vec<Comment>,
    pub outcome: Outcome,
    moves: Vec<MoveText>,
}

/// One game, played through on a board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Played {
    /// Every position of the game in order. The first is the starting
    /// position, the last is the board after the final move.
    pub positions: Vec<Position>,
    /// The moves: `moves[i]` leads from `positions[i]` to `positions[i + 1]`.
    pub moves: Vec<Move>,
}

impl GameText {
    /// The value of a tag, for example `tag("White")`. Capital letters make
    /// no difference. A tag that is given twice is an error, because using
    /// either value would be a guess.
    pub fn tag(&self, name: &str) -> Result<Option<&str>, String> {
        let mut values = self.tags.iter().filter(|(key, _)| key.eq_ignore_ascii_case(name));
        let first = values.next().map(|(_, value)| value.as_str());
        if values.next().is_some() {
            return Err(self.blame(&format!("the tag {name} is given twice")));
        }
        Ok(first)
    }

    /// The moves exactly as written, without their numbers.
    pub fn move_texts(&self) -> impl Iterator<Item = &str> {
        self.moves.iter().map(|step| step.san.as_str())
    }

    /// Plays the moves on a board, checking every one of them.
    pub fn replay(&self) -> Result<Played, String> {
        let from_fen = self.tag("FEN")?.is_some();
        let start = self.start_position()?;

        // The same fact is written twice in a PGN file. If the two disagree,
        // one of them is wrong, and we cannot know which.
        if let Some(tag) = self.tag("Result")? {
            if Outcome::from_text(tag) != Some(self.outcome) {
                return Err(self.blame(&format!(
                    "the Result tag says '{tag}', but the result after the moves is {:?}",
                    self.outcome
                )));
            }
        }

        let mut positions = vec![start];
        let mut moves = Vec::with_capacity(self.moves.len());
        let mut pos = start;
        // Written move number minus the board's own. Programs disagree about
        // where to start counting in a game that begins from a FEN tag, so
        // there the first number decides. Otherwise counting starts at 1.
        let mut shift = if from_fen { None } else { Some(0) };

        for step in &self.moves {
            let problem = |what: String| {
                self.blame(&format!("line {}: {what} (the position is {})", step.line, pos.to_fen()))
            };
            if let Some((number, dots)) = step.number {
                // We do not need the numbers, but one that is out of step
                // means a move is missing or repeated. Without this check
                // "1. e4 2. e5" would quietly be read as "1. e4 e5".
                let own = i64::from(pos.fullmove_number());
                let expected = own + *shift.get_or_insert(i64::from(number) - own);
                if i64::from(number) != expected {
                    return Err(problem(format!(
                        "'{}' is numbered {number}, but this should be move {expected}",
                        step.san
                    )));
                }
                if dots >= 2 && pos.side_to_move() == Color::White {
                    return Err(problem(format!(
                        "'{number}{}' announces a move by Black, but it is White's turn",
                        ".".repeat(dots as usize)
                    )));
                }
            }
            let mv = parse_san(&pos, &step.san).map_err(&problem)?;
            pos = pos.play(mv).ok_or_else(|| problem(format!("'{}' is illegal", step.san)))?;
            positions.push(pos);
            moves.push(mv);
        }
        Ok(Played { positions, moves })
    }

    /// Where the game starts: the normal position, or what the FEN tag says.
    fn start_position(&self) -> Result<Position, String> {
        // Other kinds of chess (Chess960, Atomic, ...) look the same on paper
        // but follow other rules. Misreading one would not always fail.
        if let Some(variant) = self.tag("Variant")? {
            let known = ["standard", "from position", "chess"];
            if !known.iter().any(|name| variant.eq_ignore_ascii_case(name)) {
                return Err(self.blame(&format!("the game follows other rules (Variant '{variant}')")));
            }
        }
        match (self.tag("SetUp")?, self.tag("FEN")?) {
            (None | Some("1"), Some(fen)) => {
                Position::from_fen(fen).map_err(|e| self.blame(&format!("bad FEN tag '{fen}': {e}")))
            }
            (None | Some("0"), None) => Ok(Position::startpos()),
            (Some("1"), None) => {
                Err(self.blame("the SetUp tag announces a special starting position, but there is no FEN tag"))
            }
            (Some("0"), Some(_)) => {
                Err(self.blame("the SetUp tag says the normal starting position, but there is a FEN tag"))
            }
            (Some(other), _) => Err(self.blame(&format!("the SetUp tag must be 0 or 1, not '{other}'"))),
        }
    }

    /// Adds "which game" to a description of what is wrong.
    pub fn blame(&self, problem: &str) -> String {
        format!("game {} (starts on line {}): {problem}", self.number, self.line)
    }
}

/// Takes games out of a PGN file one by one.
pub struct PgnReader<R: BufRead> {
    input: R,
    /// Line number of the next byte, for error messages.
    line: u64,
    /// True if the next byte is the first one of its line.
    at_line_start: bool,
    games: u64,
}

impl<R: BufRead> PgnReader<R> {
    pub fn new(input: R) -> PgnReader<R> {
        PgnReader::for_a_piece(input, 0, 1)
    }

    /// A reader for a piece of a file. `games_before` says how many games come
    /// before the piece and `line` on which line of the file it starts, so that
    /// error messages name the right place.
    pub fn for_a_piece(input: R, games_before: u64, line: u64) -> PgnReader<R> {
        PgnReader { input, line, at_line_start: true, games: games_before }
    }

    /// The next game of the file, or `None` after the last one.
    pub fn next_game(&mut self) -> Result<Option<GameText>, String> {
        if self.games == 0 {
            self.skip_byte_order_mark()?;
        }
        while let Some(byte) = self.peek()? {
            match byte {
                b' ' | b'\t' | b'\r' | b'\n' => self.step(byte),
                b'%' if self.at_line_start => drop(self.rest_of_line()?),
                _ => break,
            }
        }
        if self.peek()?.is_none() {
            return Ok(None);
        }

        self.games += 1;
        let mut game = GameText {
            number: self.games,
            line: self.line,
            tags: Vec::new(),
            comments: Vec::new(),
            outcome: Outcome::Unknown,
            moves: Vec::new(),
        };
        match self.read_game(&mut game) {
            Ok(()) => Ok(Some(game)),
            Err(problem) => Err(game.blame(&format!("line {}: {problem}", self.line))),
        }
    }

    /// Reads one game up to and including its result.
    fn read_game(&mut self, game: &mut GameText) -> Result<(), String> {
        let mut number: Option<(u32, u32)> = None;
        loop {
            let Some(byte) = self.peek()? else {
                return Err("the text ends before the game has a result; it may be cut short".to_string());
            };
            match byte {
                b' ' | b'\t' | b'\r' | b'\n' => self.step(byte),
                // A line starting with "%" is for other programs' use.
                b'%' if self.at_line_start => drop(self.rest_of_line()?),
                b'[' => {
                    if number.is_some() || !game.moves.is_empty() {
                        return Err("a new game starts here, but the one before has no result".to_string());
                    }
                    let tag = self.read_tag()?;
                    game.tags.push(tag);
                }
                b'{' | b';' => {
                    let text = if byte == b'{' { self.read_braces()? } else { self.rest_of_line()? };
                    game.comments.push(Comment { after_moves: game.moves.len(), text });
                }
                b'(' => self.skip_side_line()?,
                b'$' => self.skip_numbered_mark()?,
                b'!' | b'?' => self.step(byte),
                b'.' => {
                    self.step(byte);
                    if let Some((_, dots)) = &mut number {
                        *dots += 1;
                    }
                }
                b'*' => {
                    self.step(byte);
                    game.outcome = Outcome::Unknown;
                    return Ok(());
                }
                _ if byte.is_ascii_alphanumeric() => {
                    let line = self.line;
                    let word = self.read_word()?;
                    if let Some(outcome) = Outcome::from_text(&word) {
                        game.outcome = outcome;
                        return Ok(());
                    }
                    if word.bytes().all(|b| b.is_ascii_digit()) {
                        let value = word.parse().map_err(|_| format!("{word} is not a sensible move number"))?;
                        number = Some((value, 0));
                    } else {
                        game.moves.push(MoveText { san: word, number: number.take(), line });
                    }
                }
                _ => return Err(format!("unexpected character '{}'", byte.escape_ascii())),
            }
        }
    }

    /// Reads one tag: `[Name "Value"]`. Inside the value, a backslash means
    /// "take the next character as it is", so `\"` is a quotation mark.
    fn read_tag(&mut self) -> Result<(String, String), String> {
        self.step(b'[');
        self.skip_blanks()?;
        let mut name = String::new();
        while let Some(byte) = self.peek()? {
            if !(byte.is_ascii_alphanumeric() || byte == b'_') {
                break;
            }
            name.push(byte as char);
            self.step(byte);
        }
        self.skip_blanks()?;
        if name.is_empty() || self.peek()? != Some(b'"') {
            return Err("a tag must look like [Name \"Value\"]".to_string());
        }
        self.step(b'"');

        let mut value = Vec::new();
        loop {
            let byte = match self.next()? {
                Some(b'"') => break,
                Some(b'\\') => self.next()?,
                other => other,
            };
            match byte {
                None | Some(b'\n') => return Err(format!("the value of the tag {name} is never closed")),
                Some(byte) => value.push(byte),
            }
        }
        self.skip_blanks()?;
        if self.next()? != Some(b']') {
            return Err(format!("the tag {name} is not closed with a ']'"));
        }
        // Old files are not always in today's text encoding (UTF-8). A name
        // with an unreadable accent is no reason to refuse a game.
        Ok((name, String::from_utf8_lossy(&value).into_owned()))
    }

    /// Reads a comment in braces. A line break inside it counts as a space,
    /// because programs break long lines wherever they like.
    fn read_braces(&mut self) -> Result<String, String> {
        self.step(b'{');
        let mut text = Vec::new();
        loop {
            match self.next()? {
                Some(b'}') => break,
                Some(byte) => text.push(byte),
                None => return Err("a comment in braces is never closed".to_string()),
            }
        }
        let text = String::from_utf8_lossy(&text);
        Ok(text.split_whitespace().collect::<Vec<&str>>().join(" "))
    }

    /// Everything up to the end of the line, without the character that
    /// introduced it.
    fn rest_of_line(&mut self) -> Result<String, String> {
        let mut text = Vec::new();
        while let Some(byte) = self.next()? {
            if byte == b'\n' {
                break;
            }
            text.push(byte);
        }
        Ok(String::from_utf8_lossy(text.get(1..).unwrap_or(&[])).trim().to_string())
    }

    /// Skips a side line in round brackets, including side lines and
    /// comments inside it. A bracket inside a comment does not count.
    fn skip_side_line(&mut self) -> Result<(), String> {
        let mut open = 0;
        while let Some(byte) = self.peek()? {
            match byte {
                b'{' => drop(self.read_braces()?),
                b';' => drop(self.rest_of_line()?),
                b'%' if self.at_line_start => drop(self.rest_of_line()?),
                _ => {
                    self.step(byte);
                    if byte == b'(' {
                        open += 1;
                    } else if byte == b')' {
                        open -= 1;
                        if open == 0 {
                            return Ok(());
                        }
                    }
                }
            }
        }
        Err("a side line in brackets is never closed".to_string())
    }

    /// Skips a mark such as `$6`.
    fn skip_numbered_mark(&mut self) -> Result<(), String> {
        self.step(b'$');
        let mut digits = 0;
        while let Some(byte) = self.peek()? {
            if !byte.is_ascii_digit() {
                break;
            }
            self.step(byte);
            digits += 1;
        }
        if digits == 0 {
            return Err("a '$' must be followed by a number".to_string());
        }
        Ok(())
    }

    /// Reads a move, a move number or a result: letters, digits and the few
    /// other characters those can contain.
    fn read_word(&mut self) -> Result<String, String> {
        let mut word = String::new();
        while let Some(byte) = self.peek()? {
            if !(byte.is_ascii_alphanumeric() || b"+#=-/!?_:".contains(&byte)) {
                break;
            }
            word.push(byte as char);
            self.step(byte);
        }
        Ok(word)
    }

    fn skip_blanks(&mut self) -> Result<(), String> {
        while let Some(byte @ (b' ' | b'\t')) = self.peek()? {
            self.step(byte);
        }
        Ok(())
    }

    /// Some Windows programs start text files with three invisible bytes.
    fn skip_byte_order_mark(&mut self) -> Result<(), String> {
        if self.peek()? == Some(0xEF) {
            for expected in [0xEF, 0xBB, 0xBF] {
                if self.next()? != Some(expected) {
                    return Err("this is not a text file".to_string());
                }
            }
            self.at_line_start = true;
        }
        Ok(())
    }

    /// The next byte, without moving past it. `None` at the end of the file.
    fn peek(&mut self) -> Result<Option<u8>, String> {
        loop {
            match self.input.fill_buf() {
                Ok(bytes) => return Ok(bytes.first().copied()),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(format!("cannot read the file: {e}")),
            }
        }
    }

    /// Moves past the byte that `peek` showed.
    fn step(&mut self, byte: u8) {
        self.input.consume(1);
        self.at_line_start = byte == b'\n';
        if byte == b'\n' {
            self.line += 1;
        }
    }

    /// The next byte, moving past it.
    fn next(&mut self) -> Result<Option<u8>, String> {
        let byte = self.peek()?;
        if let Some(byte) = byte {
            self.step(byte);
        }
        Ok(byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a text that must hold exactly one game.
    fn one(text: &str) -> Result<(GameText, Played), String> {
        let mut reader = PgnReader::new(text.as_bytes());
        let game = reader.next_game()?.expect("there is a game");
        let played = game.replay()?;
        assert!(reader.next_game()?.is_none(), "there is a second game");
        Ok((game, played))
    }

    fn moves(text: &str) -> Vec<String> {
        one(text).unwrap().1.moves.iter().map(|mv| mv.to_uci()).collect()
    }

    fn error(text: &str) -> String {
        one(text).expect_err("this should have been refused")
    }

    #[test]
    fn tags_moves_and_result() {
        let text = "[Event \"A \\\"small\\\" cup \\\\ [open]\"]\n[White \"Ann\"]\r\n[Result \"0-1\"]\n\n1. f3 e5 2. g4 Qh4# 0-1\n";
        let (game, played) = one(text).unwrap();
        assert_eq!(game.tag("White"), Ok(Some("Ann")));
        assert_eq!(game.tag("white"), Ok(Some("Ann")));
        assert_eq!(game.tag("Event"), Ok(Some("A \"small\" cup \\ [open]")));
        assert_eq!(game.tag("Black"), Ok(None));
        assert_eq!(game.outcome, Outcome::BlackWins);
        assert_eq!((game.number, game.line), (1, 1));
        assert_eq!(played.moves.len(), 4);
        assert_eq!(played.positions.len(), 5);
        assert_eq!(played.positions[0], Position::startpos());
        assert_eq!(
            played.positions[4].to_fen(),
            "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3"
        );
    }

    #[test]
    fn every_way_of_writing_move_numbers() {
        let expected = ["e2e4", "e7e5", "g1f3", "b8c6"];
        for text in [
            "1. e4 e5 2. Nf3 Nc6 *",
            "1.e4 e5 2.Nf3 Nc6 *",
            "1.e4 1...e5 2.Nf3 2...Nc6 *",
            "1. e4 1... e5 2. Nf3 2. ... Nc6 *",
            "1 e4 e5 2 Nf3 Nc6 *",
            "e4 e5 Nf3 Nc6 *",
            "1. e4 e5 2.\r\nNf3 Nc6 *",
            "1.\te4\te5\n2.\nNf3\nNc6\n*",
            "1. e4 e5 2. Nf3 Nc6*",
        ] {
            assert_eq!(moves(text), expected, "{text:?}");
        }
    }

    #[test]
    fn move_numbers_out_of_step_are_errors() {
        // A move is missing. Without checking the numbers this would read as
        // 1. e4 e5.
        assert!(error("1. e4 2. e5 *").contains("numbered 2"));
        assert!(error("1. e4 e5 3. Nf3 *").contains("numbered 3"));
        assert!(error("2. e4 *").contains("numbered 2"));
        // Three dots announce a move by Black.
        assert!(error("1... e4 *").contains("White's turn"));
        assert!(error("99999999999. e4 *").contains("move number"));
    }

    #[test]
    fn comments_side_lines_and_marks() {
        let text = "{before} 1. e4 {good) (really} e5 $1 ; to the end ) of { the line\n\
                    2. Nf3! (2. f4 {a gambit :( } exf4 (2... d5 3. exd5) 3. Nf3) (2. d4) 2... Nc6 ?! 3. Bb5 $146 a6\n\
                    % this line is for another program (\n4. Ba4 {two\n   lines} 1-0";
        let (game, played) = one(text).unwrap();
        let names: Vec<String> = played.moves.iter().map(|mv| mv.to_uci()).collect();
        assert_eq!(names, ["e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5a4"]);
        let comments: Vec<(usize, &str)> =
            game.comments.iter().map(|c| (c.after_moves, c.text.as_str())).collect();
        assert_eq!(
            comments,
            [(0, "before"), (1, "good) (really"), (2, "to the end ) of { the line"), (7, "two lines")]
        );
        assert_eq!(game.outcome, Outcome::WhiteWins);
    }

    #[test]
    fn games_that_do_not_start_from_the_usual_position() {
        // With and without the SetUp tag.
        for tags in [
            "[SetUp \"1\"]\n[FEN \"4k3/P7/8/8/8/8/8/4K3 w - - 0 40\"]\n",
            "[FEN \"4k3/P7/8/8/8/8/8/4K3 w - - 0 40\"]\n",
            "[Variant \"From Position\"]\n[FEN \"4k3/P7/8/8/8/8/8/4K3 w - - 0 40\"]\n",
        ] {
            // Numbered as in the FEN, or from 1: both occur.
            for moves in ["40. a8=Q+ Kd7 41. Qb7+ *", "1. a8=Q+ Kd7 2. Qb7+ *"] {
                let (_, played) = one(&format!("{tags}\n{moves}")).unwrap();
                assert_eq!(played.positions[0].to_fen(), "4k3/P7/8/8/8/8/8/4K3 w - - 0 40");
                assert_eq!(played.positions[3].to_fen(), "8/1Q1k4/8/8/8/8/8/4K3 b - - 2 41");
            }
            // But the numbers must still count up properly.
            assert!(error(&format!("{tags}\n40. a8=Q+ Kd7 42. Qb7+ *")).contains("numbered 42"));
        }
        // Black to move first.
        let black = "[FEN \"4k3/8/8/8/8/8/p7/4K3 b - - 0 7\"]\n\n7... a1=R+ 8. Kf2 Ra2+ *";
        assert_eq!(moves(black), ["a2a1r", "e1f2", "a1a2"]);
    }

    #[test]
    fn contradictory_tags_are_errors() {
        let fen = "[FEN \"4k3/8/8/8/8/8/8/4K2R w K - 0 1\"]\n";
        assert!(error("[SetUp \"1\"]\n\n1. e4 *").contains("no FEN tag"));
        assert!(error(&format!("[SetUp \"0\"]\n{fen}\n1. O-O *")).contains("SetUp"));
        assert!(error(&format!("[SetUp \"yes\"]\n{fen}\n1. O-O *")).contains("0 or 1"));
        assert!(error(&format!("{fen}{fen}\n1. O-O *")).contains("given twice"));
        assert!(error("[FEN \"rubbish\"]\n\n1. e4 *").contains("bad FEN"));
        assert!(error("[Variant \"Atomic\"]\n\n1. e4 *").contains("other rules"));
        assert!(error("[Result \"1-0\"]\n\n1. e4 0-1").contains("Result"));
        assert!(error("[Result \"?\"]\n\n1. e4 0-1").contains("Result"));
        assert!(one("[SetUp \"0\"]\n[Result \"0-1\"]\n\n1. e4 0-1").is_ok());
    }

    #[test]
    fn several_games_in_one_file() {
        let text = "\u{feff}[Round \"1\"]\n\n1. e4 1-0\n\n[Round \"2\"]\n\n1/2-1/2\n\n\n1. d4 d5 *\n\n";
        let mut reader = PgnReader::new(text.as_bytes());
        let mut seen = Vec::new();
        while let Some(game) = reader.next_game().unwrap() {
            let played = game.replay().unwrap();
            seen.push((game.number, game.line, played.moves.len(), game.outcome));
        }
        // The second game has no moves at all, the third has no tags.
        assert_eq!(
            seen,
            [(1, 1, 1, Outcome::WhiteWins), (2, 5, 0, Outcome::Draw), (3, 10, 2, Outcome::Unknown)]
        );
        assert!(PgnReader::new(&b" \n\n"[..]).next_game().unwrap().is_none());
    }

    #[test]
    fn a_reader_for_a_piece_knows_which_piece_it_is() {
        // Line 901 of some file, after 40 games.
        let mut reader = PgnReader::for_a_piece(&b"\n1. e4 1-0\n\n1. d4 ) 1-0"[..], 40, 901);
        let good = reader.next_game().unwrap().unwrap();
        assert_eq!((good.number, good.line), (41, 902));
        let problem = reader.next_game().unwrap_err();
        assert_eq!(problem, "game 42 (starts on line 904): line 904: unexpected character ')'");
    }

    #[test]
    fn a_reader_can_go_on_after_an_illegal_move() {
        let text = "1. e4 e4 1-0\n\n1. d4 1-0";
        let mut reader = PgnReader::new(text.as_bytes());
        let bad = reader.next_game().unwrap().unwrap();
        let problem = bad.replay().unwrap_err();
        assert!(problem.contains("game 1 (starts on line 1)") && problem.contains("'e4' fits no legal move"), "{problem}");
        assert!(problem.contains("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"), "{problem}");
        let good = reader.next_game().unwrap().unwrap();
        assert_eq!(good.replay().unwrap().moves.len(), 1);
    }

    #[test]
    fn damaged_text_is_an_error() {
        for (text, clue) in [
            ("1. e4 e5", "cut short"),
            ("[White \"Ann\"]\n", "cut short"),
            ("[White \"Ann\"]\n\n1. e4 e5\n\n[White \"Bob\"]\n\n1. d4 *", "no result"),
            ("[White \"Ann]\n\n1. e4 *", "never closed"),
            ("[White Ann]\n\n1. e4 *", "[Name \"Value\"]"),
            ("[White \"Ann\"\n\n1. e4 *", "']'"),
            ("1. e4 {no end *", "never closed"),
            ("1. e4 (1. d4 {)} *", "never closed"),
            ("1. e4 ) e5 *", "unexpected character"),
            ("1. e4 $ e5 *", "'$'"),
            ("1. e4 \u{bd}-\u{bd}", "unexpected character"),
            ("1. e4 1/2 *", "not a chess move"),
            ("1. e4 -- 2. d4 *", "unexpected character"),
            ("1. e4 e9 *", "not a chess move"),
        ] {
            let problem = error(text);
            assert!(problem.contains(clue), "{text:?} gave: {problem}");
        }
    }

    #[test]
    fn zeros_can_mean_castling_a_result_or_a_number() {
        let text = "1. e4 e5 2. Nf3 Nf6 3. Bc4 Bc5 4. 0-0 0-0 0-1";
        let (game, played) = one(text).unwrap();
        assert_eq!(played.moves[6].to_uci(), "e1g1");
        assert_eq!(played.moves[7].to_uci(), "e8g8");
        assert_eq!(game.outcome, Outcome::BlackWins);
    }
}
