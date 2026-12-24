//! One question of the exam: a position, and what the grandmaster played.
//!
//! The questions are kept in a text file (its form is explained in `sheet.rs`),
//! so that every version of Tal can be given exactly the same exam, and so that
//! anyone can look a position up.
//!
//! A position is written as FEN, the usual one-line form, and a move as its two
//! squares, `g1f3`. Together with each question stands what identifies the game
//! it comes from.

use std::fs;
use std::path::Path;

use tal_core::movegen::parse_uci_move;
use tal_core::position::Position;
use tal_core::types::Move;
use tal_data::pgn::GameText;
use tal_data::sha256::sha256;

use crate::sheet::{self, tidy, Notes};

/// The first line of a positions file.
pub const KIND: &str = "tal-exam positions, format 1";

/// The columns of a positions file.
pub const COLUMNS: [&str; 13] = [
    "number",
    "position",
    "grandmaster_move",
    "event",
    "round",
    "white",
    "white_rating",
    "black",
    "black_rating",
    "date",
    "time_control",
    "site",
    "link",
];

/// What identifies a game, in the words of the file it comes from. Where that
/// says nothing, there is a `?`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameInfo {
    /// The tournament.
    pub event: String,
    pub round: String,
    pub white: String,
    pub white_rating: String,
    pub black: String,
    pub black_rating: String,
    pub date: String,
    /// How much time the players had, for example `90+30`. Written differently
    /// by every organiser.
    pub time_control: String,
    pub site: String,
    /// The address of the game on the internet.
    pub link: String,
}

impl GameInfo {
    /// Collects the facts from a game's tags. A tag that is given twice is an
    /// error: we could not know which one is right.
    ///
    /// The name of the tournament belongs into the tag Event. But in the
    /// broadcasts of Lichess that holds the round and the two players, and the
    /// tournament has a tag of its own, BroadcastName.
    pub fn from_tags(game: &GameText) -> Result<GameInfo, String> {
        let fact = |tag: &str| game.tag(tag).map(|value| tidy(value.unwrap_or("")));
        let tournament = game.tag("BroadcastName")?.or(game.tag("Event")?);
        Ok(GameInfo {
            event: tidy(tournament.unwrap_or("")),
            round: fact("Round")?,
            white: fact("White")?,
            white_rating: fact("WhiteElo")?,
            black: fact("Black")?,
            black_rating: fact("BlackElo")?,
            date: fact("Date")?,
            time_control: fact("TimeControl")?,
            site: fact("Site")?,
            link: fact("GameURL")?,
        })
    }

    /// The facts in the order of the columns.
    fn to_columns(&self) -> [&str; 10] {
        [
            &self.event,
            &self.round,
            &self.white,
            &self.white_rating,
            &self.black,
            &self.black_rating,
            &self.date,
            &self.time_control,
            &self.site,
            &self.link,
        ]
    }

    fn from_columns(columns: [&str; 10]) -> GameInfo {
        let [event, round, white, white_rating, black, black_rating, date, time_control, site, link] =
            columns.map(tidy);
        GameInfo { event, round, white, white_rating, black, black_rating, date, time_control, site, link }
    }
}

/// One position of a game between grandmasters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Counts from 1.
    pub number: u64,
    pub position: Position,
    pub grandmaster_move: Move,
    pub game: GameInfo,
}

impl Question {
    /// The question as a row of the table, without a line break.
    pub fn to_row(&self) -> String {
        let number = self.number.to_string();
        let fen = self.position.to_fen();
        let mv = self.grandmaster_move.to_uci();
        [[number.as_str(), &fen, &mv].as_slice(), &self.game.to_columns()].concat().join("\t")
    }

    /// Reads a row again, taken apart into its columns.
    pub fn from_columns(columns: &[&str]) -> Result<Question, String> {
        let [number, fen, mv, game @ ..] = columns else {
            return Err("it has too few columns".to_string());
        };
        let game: [&str; 10] = game
            .try_into()
            .map_err(|_| format!("it has {} columns and not {}", columns.len(), COLUMNS.len()))?;
        let position = Position::from_fen(fen).map_err(|e| format!("bad position '{fen}': {e}"))?;
        Ok(Question {
            number: number.parse().map_err(|_| format!("'{number}' is not a number"))?,
            position,
            grandmaster_move: legal_move(&position, mv)?,
            game: GameInfo::from_columns(game),
        })
    }
}

/// Reads a move, which must be legal in this position.
pub fn legal_move(position: &Position, text: &str) -> Result<Move, String> {
    parse_uci_move(position, text)
        .ok_or_else(|| format!("'{text}' is not a legal move in {}", position.to_fen()))
}

/// A whole positions file.
#[derive(Debug)]
pub struct Exam {
    pub notes: Notes,
    pub questions: Vec<Question>,
    /// The fingerprint of the file. It says exactly which exam this is.
    pub sha256: String,
}

impl Exam {
    pub fn load(path: &Path) -> Result<Exam, String> {
        let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        Exam::from_bytes(&bytes).map_err(|e| format!("cannot use {}: {e}", path.display()))
    }

    /// Reads a positions file. Nothing is forgiven: with a question missing, or
    /// changed by hand, it would be another exam.
    fn from_bytes(bytes: &[u8]) -> Result<Exam, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is not a text file".to_string())?;
        let (notes, rows) = sheet::read(text, KIND, &COLUMNS)?;
        if !text.ends_with('\n') {
            return Err("it stops in the middle of a line".to_string());
        }
        let mut questions = Vec::with_capacity(rows.len());
        for (row, expected) in rows.iter().zip(1..) {
            let columns: Vec<&str> = row.split('\t').collect();
            let question =
                Question::from_columns(&columns).map_err(|e| format!("position {expected}: {e}"))?;
            if question.number != expected {
                return Err(format!("position {expected} has the number {}", question.number));
            }
            questions.push(question);
        }
        let promised = notes.number("positions")?;
        if promised != questions.len() as u64 {
            return Err(format!(
                "it should hold {promised} positions but holds {}. (For a short trial, do not cut the file: use \
                 --first N)",
                questions.len()
            ));
        }
        if questions.is_empty() {
            return Err("it holds no positions".to_string());
        }
        Ok(Exam { notes, questions, sha256: sha256(bytes) })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use tal_data::pgn::PgnReader;

    /// A made-up game for tests in which the game does not matter.
    pub fn some_game() -> GameInfo {
        GameInfo {
            event: "Tal Memorial".to_string(),
            round: "3.1".to_string(),
            white: "Ann".to_string(),
            white_rating: "2650".to_string(),
            black: "Bob".to_string(),
            black_rating: "2700".to_string(),
            date: "2026.11.03".to_string(),
            time_control: "90+30".to_string(),
            // With a letter that takes two bytes.
            site: "Rīga".to_string(),
            link: "https://lichess.org/broadcast/a/b/c/d".to_string(),
        }
    }

    /// A question made from a position and the grandmaster's move.
    pub fn question(number: u64, fen: &str, mv: &str) -> Question {
        let position = Position::from_fen(fen).unwrap();
        Question { number, position, grandmaster_move: legal_move(&position, mv).unwrap(), game: some_game() }
    }

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn the_facts_come_from_the_games_tags() {
        let text = "[Event \"Cup | \\\"A\\\"\"]\n[Site \"Riga\"]\n[Date \"2026.11.03\"]\n[Round \"3.1\"]\n\
                    [White \"Ann\tB\"]\n[Black \"\"]\n[WhiteElo \"2650\"]\n[TimeControl \"3+2\"]\n\
                    [GameURL \"https://lichess.org/x\"]\n\n1. e4 *";
        let game = PgnReader::new(text.as_bytes()).next_game().unwrap().unwrap();
        let mut expected = GameInfo {
            event: "Cup | \"A\"".to_string(),
            round: "3.1".to_string(),
            white: "Ann B".to_string(),
            white_rating: "2650".to_string(),
            black: "?".to_string(),
            black_rating: "?".to_string(),
            date: "2026.11.03".to_string(),
            time_control: "3+2".to_string(),
            site: "Riga".to_string(),
            link: "https://lichess.org/x".to_string(),
        };
        assert_eq!(GameInfo::from_tags(&game).as_ref(), Ok(&expected));

        // The way Lichess does it.
        let text = text.replace("[Round", "[BroadcastName \"Tal Memorial\"]\n[Round");
        let game = PgnReader::new(text.as_bytes()).next_game().unwrap().unwrap();
        expected.event = "Tal Memorial".to_string();
        assert_eq!(GameInfo::from_tags(&game), Ok(expected));

        let twice = "[White \"Ann\"]\n[White \"Bob\"]\n\n1. e4 *";
        let game = PgnReader::new(twice.as_bytes()).next_game().unwrap().unwrap();
        assert!(GameInfo::from_tags(&game).unwrap_err().contains("White is given twice"));
    }

    #[test]
    fn a_question_reads_back_the_same() {
        // Castling rights, an en passant square, both counters, a promotion.
        for (fen, mv) in [
            (START, "g1f3"),
            ("r3k2r/8/8/3pP3/8/8/8/R3K2R w Kq d6 12 34", "e5d6"),
            ("4k3/8/8/8/8/8/p7/4K3 b - - 0 77", "a2a1n"),
        ] {
            let question = question(5, fen, mv);
            let row = question.to_row();
            assert!(
                row.starts_with(&format!("5\t{fen}\t{mv}\tTal Memorial\t3.1\tAnn\t2650\tBob\t2700\t")),
                "{row}"
            );
            let columns: Vec<&str> = row.split('\t').collect();
            assert_eq!(columns.len(), COLUMNS.len());
            assert_eq!(Question::from_columns(&columns), Ok(question));
        }
    }

    /// A positions file with these rows that promises this many of them.
    fn file(promised: u64, rows: &[String]) -> String {
        let mut notes = Notes::new(KIND);
        notes.add("positions", promised);
        notes.to_text(&COLUMNS) + &rows.iter().map(|row| format!("{row}\n")).collect::<String>()
    }

    #[test]
    fn a_whole_file_is_read_with_its_fingerprint() {
        let questions = [question(1, START, "e2e4"), question(2, START, "d2d4")];
        let text = file(2, &questions.each_ref().map(Question::to_row));
        let exam = Exam::from_bytes(text.as_bytes()).unwrap();
        assert_eq!(exam.questions, questions);
        assert_eq!(exam.sha256, sha256(text.as_bytes()));
    }

    #[test]
    fn a_file_that_is_not_complete_or_was_changed_is_refused() {
        let row = |number| question(number, START, "e2e4").to_row();
        for (text, clue) in [
            (file(3, &[row(1), row(2)]), "should hold 3 positions but holds 2"),
            (file(1, &[row(1), row(2)]), "should hold 1 positions but holds 2"),
            (file(2, &[row(1), row(3)]), "position 2 has the number 3"),
            (file(2, &[row(2), row(1)]), "position 1 has the number 2"),
            (file(1, &[row(1).replace("e2e4", "e2e5")]), "position 1: 'e2e5' is not a legal move"),
            (file(1, &[row(1).replace("KQkq", "KQkx")]), "position 1: bad position"),
            (file(1, &[row(1).replacen("1\t", "one\t", 1)]), "position 1: 'one' is not a number"),
            (file(1, &[row(1) + "\tmore"]), "14 columns and not 13"),
            (file(1, &["1\t2".to_string()]), "too few columns"),
            (file(0, &[]), "no positions"),
            (Notes::new(KIND).to_text(&COLUMNS), "do not mention 'positions'"),
        ] {
            let problem = Exam::from_bytes(text.as_bytes()).unwrap_err();
            assert!(problem.contains(clue), "expected '{clue}', got: {problem}");
        }
        assert!(Exam::from_bytes(b"\xff\xfe").unwrap_err().contains("not a text file"));
        // Only the end of the last link is missing.
        let whole = file(1, &[row(1)]);
        let problem = Exam::from_bytes(&whole.as_bytes()[..whole.len() - 3]).unwrap_err();
        assert!(problem.contains("middle of a line"), "{problem}");
    }
}
