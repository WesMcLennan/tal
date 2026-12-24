//! One line of the Lichess evaluations file, and the rules for keeping it.
//!
//! The file has one position on each line, with everything Stockfish said
//! about it in the browsers of Lichess users. A line looks like this (broken
//! up here to make it readable):
//!
//! ```text
//! {"fen": "2bq1rk1/pr3ppn/1p2p3/7P/2pP1B1P/2P5/PPQ2PB1/R3R1K1 w - -",
//!  "evals": [
//!    {"pvs": [{"cp": 311, "line": "g2e4 f7f5 e4b7"}], "knodes": 206765, "depth": 36},
//!    {"pvs": [{"cp": 292, "line": "g2e4 f7f5"}, {"mate": -3, "line": "f4g3"}], "knodes": 92958, "depth": 34}
//!  ]}
//! ```
//!
//! * `fen`: the position, without the two move counters a FEN usually has.
//! * `evals`: one entry for each time the position was analysed. `depth` is
//!   how many half-moves (moves by one side) ahead Stockfish looked, `knodes`
//!   how many thousand positions it looked at.
//! * `pvs`: the best lines of play found, best first. Each has a score,
//!   either `cp` (hundredths of a pawn) or `mate` (moves until checkmate),
//!   and `line`, its moves as coordinates.
//!
//! The format is described at <https://database.lichess.org/#evals>. That
//! page does not say whose point of view the scores are from. How we find
//! out is in `point_of_view.rs`.
//!
//! This file knows about single lines only. `stream.rs` reads the whole file.

use std::borrow::Cow;

use tal_core::movegen::generate_pseudo_legal;
use tal_core::position::Position;
use tal_core::types::*;

use crate::json::{Problem, Scanner};

/// Rule 3: scores further from 0 than this are dropped. In a position this
/// one-sided the exact number says little.
pub const SCORE_CUTOFF: u64 = 2_000;

/// Why a position was not kept. The numbers are those of the rules in
/// section 5.3 of `docs/phase2-design.md`. A position is counted under the
/// first rule it breaks, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Unreadable,
    IllegalPosition,
    Mate,
    TooOneSided,
    InCheck,
    UnknownFirstMove,
    CaptureOrPromotion,
    TooShallow,
    Blocked,
}

impl Reason {
    pub const ALL: [Reason; 9] = [
        Reason::Unreadable,
        Reason::IllegalPosition,
        Reason::Mate,
        Reason::TooOneSided,
        Reason::InCheck,
        Reason::UnknownFirstMove,
        Reason::CaptureOrPromotion,
        Reason::TooShallow,
        Reason::Blocked,
    ];

    /// Which rule, in words, for reports and manifests.
    pub fn label(self) -> &'static str {
        match self {
            Reason::Unreadable => "rule 1, the line cannot be read",
            Reason::IllegalPosition => "rule 1, not a legal position for our board code",
            Reason::Mate => "rule 2, the score is a forced mate",
            Reason::TooOneSided => "rule 3, the score is beyond 2000 centipawns",
            Reason::InCheck => "rule 4, the side to move is in check",
            Reason::UnknownFirstMove => "rule 5, the first move is missing or not legal",
            Reason::CaptureOrPromotion => "rule 5, the first move captures or promotes",
            Reason::TooShallow => "rule 6, the search depth is below the cut-off",
            Reason::Blocked => "rule 7, the position is on the block-list",
        }
    }
}

/// A score as the file gives it, from a point of view we do not know yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Score {
    Centipawns(i64),
    /// Moves until checkmate. Below zero: the other side gives it.
    Mate(i64),
}

/// A move as coordinates, as written, before it is compared with a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coordinates {
    pub from: Square,
    pub to: Square,
    pub promotion: Option<PieceType>,
}

/// What we need from one line: the position, and the deepest analysis of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evaluation<'a> {
    pub fen: Cow<'a, [u8]>,
    pub depth: u64,
    pub knodes: u64,
    pub score: Score,
    /// The best line of play as written: moves with blanks between them.
    pub moves: Cow<'a, [u8]>,
}

impl Evaluation<'_> {
    /// The first move of the best line. `None` if there is no move, or if it
    /// is not written as coordinates.
    pub fn first_move(&self) -> Option<Coordinates> {
        read_coordinates(self.moves.split(|&byte| byte == b' ').find(|word| !word.is_empty())?)
    }
}

/// One entry of `evals`. Only its first line of play matters to us.
struct Analysis<'a> {
    depth: i64,
    knodes: i64,
    best_line: Option<(Score, Cow<'a, [u8]>)>,
}

/// Takes one line of the file apart and picks the analysis to use: the one
/// with the greatest depth and, among equals, the one that looked at more
/// positions. If even that is equal, the one that comes first.
pub fn read_line(line: &[u8]) -> Result<Evaluation<'_>, Problem> {
    let mut scanner = Scanner::new(line);
    let mut fen = None;
    let mut has_evals = false;
    let mut deepest: Option<Analysis<'_>> = None;
    scanner.object(|s, name| match name {
        b"fen" if fen.is_none() => {
            fen = Some(s.string()?);
            Ok(())
        }
        b"evals" if !has_evals => {
            has_evals = true;
            s.list(|s| {
                let one = read_analysis(s)?;
                if deepest.as_ref().is_none_or(|best| (one.depth, one.knodes) > (best.depth, best.knodes)) {
                    deepest = Some(one);
                }
                Ok(())
            })
        }
        b"fen" | b"evals" => Err(s.problem("the same name twice")),
        _ => s.skip_value(),
    })?;
    scanner.end()?;

    let fen = fen.ok_or(scanner.problem("there is no 'fen'"))?;
    let deepest = deepest.ok_or(scanner.problem("there is no analysis"))?;
    let (score, moves) = deepest.best_line.ok_or(scanner.problem("the deepest analysis has no line of play"))?;
    Ok(Evaluation {
        fen,
        depth: deepest.depth.unsigned_abs(),
        knodes: deepest.knodes.unsigned_abs(),
        score,
        moves,
    })
}

/// Reads one entry of `evals`.
fn read_analysis<'a>(scanner: &mut Scanner<'a>) -> Result<Analysis<'a>, Problem> {
    let mut depth = None;
    let mut knodes = None;
    let mut has_pvs = false;
    let mut best_line = None;
    scanner.object(|s, name| match name {
        b"depth" if depth.is_none() => {
            depth = Some(s.whole_number()?);
            Ok(())
        }
        b"knodes" if knodes.is_none() => {
            knodes = Some(s.whole_number()?);
            Ok(())
        }
        b"pvs" if !has_pvs => {
            has_pvs = true;
            s.list(|s| {
                if best_line.is_some() {
                    return s.skip_value();
                }
                best_line = Some(read_best_line(s)?);
                Ok(())
            })
        }
        b"depth" | b"knodes" | b"pvs" => Err(s.problem("the same name twice")),
        _ => s.skip_value(),
    })?;
    match (depth, knodes) {
        (Some(depth @ 0..), Some(knodes @ 0..)) => Ok(Analysis { depth, knodes, best_line }),
        _ => Err(scanner.problem("an analysis needs a depth and a node count, not below 0")),
    }
}

/// Reads the first entry of `pvs`: its score and its moves.
fn read_best_line<'a>(scanner: &mut Scanner<'a>) -> Result<(Score, Cow<'a, [u8]>), Problem> {
    let mut cp = None;
    let mut mate = None;
    let mut line = None;
    scanner.object(|s, name| match name {
        b"cp" if cp.is_none() => {
            cp = Some(s.whole_number()?);
            Ok(())
        }
        b"mate" if mate.is_none() => {
            mate = Some(s.whole_number()?);
            Ok(())
        }
        b"line" if line.is_none() => {
            line = Some(s.string()?);
            Ok(())
        }
        b"cp" | b"mate" | b"line" => Err(s.problem("the same name twice")),
        _ => s.skip_value(),
    })?;
    let score = match (cp, mate) {
        (Some(cp), None) => Score::Centipawns(cp),
        (None, Some(mate)) => Score::Mate(mate),
        _ => return Err(scanner.problem("a line of play needs either 'cp' or 'mate'")),
    };
    Ok((score, line.ok_or(scanner.problem("a line of play has no 'line'"))?))
}

/// Reads "e2e4" or "e7e8q".
fn read_coordinates(word: &[u8]) -> Option<Coordinates> {
    let word = std::str::from_utf8(word).ok()?;
    let promotion = match word.as_bytes().get(4..)? {
        [] => None,
        b"n" => Some(PieceType::Knight),
        b"b" => Some(PieceType::Bishop),
        b"r" => Some(PieceType::Rook),
        b"q" => Some(PieceType::Queen),
        _ => return None,
    };
    Some(Coordinates { from: parse_square(word.get(..2)?)?, to: parse_square(word.get(2..4)?)?, promotion })
}

/// Rule 1: sets up the position on a line.
///
/// `Position::from_fen` accepts a FEN without move counters, and refuses
/// every position the rule asks us to refuse: not exactly one king each, the
/// side that is not to move in check, pawns on the first or last rank, more
/// pieces than a game can have (so never more than 32). The tests below pin
/// all of that down.
///
/// If it refuses, we look closer to tell two cases apart. Either the text is
/// a proper FEN and only the position is impossible, or the text is no FEN
/// at all. The second means the file is not what we think it is.
pub fn read_position(fen: &[u8]) -> Result<Position, Reason> {
    let text = std::str::from_utf8(fen).map_err(|_| Reason::Unreadable)?;
    Position::from_fen(text).map_err(|_| {
        if has_the_shape_of_a_fen(text) {
            Reason::IllegalPosition
        } else {
            Reason::Unreadable
        }
    })
}

/// Is this text put together like a FEN, whatever position it describes?
fn has_the_shape_of_a_fen(text: &str) -> bool {
    let fields: Vec<&str> = text.split_whitespace().collect();
    let [board, side, castling, en_passant, counters @ ..] = fields.as_slice() else { return false };
    let is_rank = |rank: &str| {
        let width: Option<u32> = rank
            .chars()
            .map(|c| match c {
                '1'..='8' => c.to_digit(10),
                _ => PieceType::from_char(c).map(|_| 1),
            })
            .sum();
        width == Some(8)
    };
    board.split('/').count() == 8
        && board.split('/').all(is_rank)
        && matches!(*side, "w" | "b")
        // In Chess960 the rook's file can stand for the right to castle.
        && (*castling == "-" || castling.bytes().all(|b| b"KQkqABCDEFGHabcdefgh".contains(&b)))
        && (*en_passant == "-" || parse_square(en_passant).is_some())
        && counters.iter().all(|counter| counter.parse::<u32>().is_ok())
}

/// Finds the legal move with these coordinates.
///
/// One thing is special in this file: castling is written as the king moving
/// onto its own rook (`e1h1`, not `e1g1`). That looks like a capture, but of
/// a piece of the same colour, so it cannot be mistaken for a real one.
pub fn find_legal_move(pos: &Position, wanted: Coordinates) -> Option<Move> {
    let us = pos.side_to_move();
    let king_onto_own_rook = pos.piece_on(wanted.from) == Some((us, PieceType::King))
        && pos.piece_on(wanted.to) == Some((us, PieceType::Rook));

    let mut list = MoveList::new();
    generate_pseudo_legal(pos, &mut list, false);
    let found = list.iter().find(|mv| {
        if king_onto_own_rook {
            // The rook stands three squares to the king's right, or four to
            // its left.
            mv.from() == wanted.from
                && wanted.promotion.is_none()
                && match mv.flag() {
                    FLAG_KING_CASTLE => wanted.to == mv.from() + 3,
                    FLAG_QUEEN_CASTLE => wanted.to + 4 == mv.from(),
                    _ => false,
                }
        } else {
            mv.from() == wanted.from && mv.to() == wanted.to && mv.promotion_piece() == wanted.promotion
        }
    })?;
    // The list still holds moves that would leave the king in check. `play`
    // answers None for those.
    pos.play(found).map(|_| found)
}

/// Rules 2 to 5, in order. Answers with the score in centipawns if the
/// position passes them all, otherwise with the first rule it breaks. The
/// remaining rules need settings, so they are applied elsewhere.
pub fn rules_2_to_5(evaluation: &Evaluation<'_>, pos: &Position) -> Result<i64, Reason> {
    let cp = match evaluation.score {
        Score::Mate(_) => return Err(Reason::Mate),
        Score::Centipawns(cp) => cp,
    };
    if cp.unsigned_abs() > SCORE_CUTOFF {
        return Err(Reason::TooOneSided);
    }
    if pos.in_check() {
        return Err(Reason::InCheck);
    }
    match evaluation.first_move().and_then(|wanted| find_legal_move(pos, wanted)) {
        None => Err(Reason::UnknownFirstMove),
        // En passant counts as a capture here, castling does not.
        Some(mv) if mv.is_capture() || mv.is_promotion() => Err(Reason::CaptureOrPromotion),
        Some(_) => Ok(cp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -";

    fn squares(text: &str) -> Option<Coordinates> {
        read_coordinates(text.as_bytes())
    }

    #[test]
    fn the_example_from_the_lichess_page_is_understood() {
        // The first two analyses of the example on database.lichess.org,
        // with its lines of play cut short.
        let line = br#"{"fen":"2bq1rk1/pr3ppn/1p2p3/7P/2pP1B1P/2P5/PPQ2PB1/R3R1K1 w - -","evals":[{"pvs":[{"cp":311,"line":"g2e4 f7f5"}],"knodes":206765,"depth":36},{"pvs":[{"cp":292,"line":"g2e4 f7f5"},{"cp":277,"line":"f4g3 f7f5"}],"knodes":92958,"depth":34}]}"#;
        let evaluation = read_line(line).unwrap();
        assert_eq!(&*evaluation.fen, b"2bq1rk1/pr3ppn/1p2p3/7P/2pP1B1P/2P5/PPQ2PB1/R3R1K1 w - -");
        assert_eq!((evaluation.depth, evaluation.knodes), (36, 206_765));
        assert_eq!(evaluation.score, Score::Centipawns(311));
        assert_eq!(evaluation.first_move(), squares("g2e4"));
        let pos = read_position(&evaluation.fen).unwrap();
        assert_eq!(rules_2_to_5(&evaluation, &pos), Ok(311));
    }

    /// The score picked from a line whose `evals` hold these entries.
    fn picked(evals: &str) -> Result<Score, Problem> {
        read_line(format!("{{\"fen\":\"{START}\",\"evals\":[{evals}]}}").as_bytes()).map(|e| e.score)
    }

    #[test]
    fn the_deepest_analysis_wins_and_more_nodes_break_ties() {
        let one = |depth: i64, knodes: i64, cp: i64| {
            format!(r#"{{"pvs":[{{"cp":{cp},"line":"e2e4"}}],"knodes":{knodes},"depth":{depth}}}"#)
        };
        // cp 3 is the right answer every time.
        let shallow_but_big = one(35, 99_999, 1);
        let deep_but_small = one(36, 500, 2);
        let best = one(36, 900, 3);
        for evals in [
            [&shallow_but_big, &deep_but_small, &best],
            [&best, &shallow_but_big, &deep_but_small],
            [&deep_but_small, &best, &shallow_but_big],
        ] {
            let evals = evals.map(String::as_str).join(",");
            assert_eq!(picked(&evals), Ok(Score::Centipawns(3)), "{evals}");
        }
        // Completely equal: the first one.
        assert_eq!(picked(&format!("{},{}", one(30, 7, 10), one(30, 7, 11))), Ok(Score::Centipawns(10)));
    }

    #[test]
    fn only_the_first_line_of_play_counts() {
        let evals = r#"{"pvs":[{"mate":-3,"line":"e2e4"},{"cp":5,"line":"d2d4"}],"knodes":1,"depth":9}"#;
        assert_eq!(picked(evals), Ok(Score::Mate(-3)));
        let evals = r#"{"pvs":[{"cp":5,"line":"d2d4"},{"mate":-3,"line":"e2e4"}],"knodes":1,"depth":9}"#;
        assert_eq!(picked(evals), Ok(Score::Centipawns(5)));
        // An empty list of lines only matters in the analysis that is used.
        let nothing = r#"{"pvs":[],"knodes":1,"depth":8}"#;
        assert_eq!(picked(&format!("{nothing},{evals}")), Ok(Score::Centipawns(5)));
        assert!(picked(&format!("{},{evals}", nothing.replace(":8", ":10"))).is_err());
    }

    #[test]
    fn order_spacing_and_unknown_names_make_no_difference() {
        let line = format!(
            " {{ \"id\" : [1,{{\"fen\":\"trap\"}}] ,\t\"evals\" : [ {{ \"depth\" : 22 , \"engine\":\"sf\\\"17\", \
             \"pvs\" : [ {{ \"line\" : \" e2e4  e7e5\" , \"wdl\":[1,2,3], \"cp\" : -7 }} ] , \"knodes\" : 5 }} ] , \
             \"\\u0066en\" : \"{}\" }}\r",
            START.replace('/', "\\/")
        );
        let evaluation = read_line(line.as_bytes()).unwrap();
        assert_eq!(&*evaluation.fen, START.as_bytes());
        assert_eq!(evaluation.score, Score::Centipawns(-7));
        assert_eq!((evaluation.depth, evaluation.knodes), (22, 5));
        assert_eq!(evaluation.first_move(), squares("e2e4"));
    }

    #[test]
    fn lines_that_lack_something_are_unreadable() {
        let good = format!(
            "{{\"fen\":\"{START}\",\"evals\":[{{\"pvs\":[{{\"cp\":1,\"line\":\"e2e4\"}}],\"knodes\":5,\"depth\":22}}]}}"
        );
        assert!(read_line(good.as_bytes()).is_ok());
        for (from, to) in [
            ("\"fen\"", "\"fens\""),
            ("\"evals\"", "\"eval\""),
            ("\"pvs\"", "\"pv\""),
            ("\"cp\":1,", ""),
            ("\"cp\":1,", "\"cp\":1,\"mate\":2,"),
            ("\"cp\":1,", "\"cp\":1,\"cp\":2,"),
            ("\"cp\":1,", "\"cp\":1.5,"),
            ("\"cp\":1,", "\"cp\":null,"),
            ("\"cp\":1,", "\"cp\":\"1\","),
            (",\"line\":\"e2e4\"", ""),
            (",\"depth\":22", ""),
            (",\"depth\":22", ",\"depth\":-1"),
            ("\"knodes\":5,", ""),
            ("\"evals\":[", "\"evals\":[],\"x\":["),
            ("}]}", "}]"),
            ("}]}", "}]},"),
            ("}]}", "}]}}"),
        ] {
            let bad = good.replacen(from, to, 1);
            assert_ne!(bad, good, "test mistake: {from}");
            assert!(read_line(bad.as_bytes()).is_err(), "accepted: {bad}");
        }
        // Cut off anywhere at all.
        for end in 0..good.len() {
            assert!(read_line(&good.as_bytes()[..end]).is_err(), "accepted: {}", &good[..end]);
        }
    }

    #[test]
    fn coordinates() {
        assert_eq!(squares("e2e4"), Some(Coordinates { from: 12, to: 28, promotion: None }));
        assert_eq!(squares("a7a8n").unwrap().promotion, Some(PieceType::Knight));
        for text in ["", "e2", "e2e", "e2e9", "i2e4", "e7e8k", "e7e8Q", "e7e8qq", "e2-e4", "0000", "Nf3", "\u{e9}2e4"] {
            assert_eq!(squares(text), None, "{text}");
        }
    }

    #[test]
    fn impossible_positions_are_told_apart_from_rubbish() {
        // Four fields are enough.
        assert!(read_position(START.as_bytes()).is_ok());
        for fen in [
            "8/8/8/8/8/8/8/4K3 w - -",                        // only one king
            "4k3/8/8/8/8/8/8/3KK3 w - -",                     // three kings
            "4k3/8/8/8/8/8/4R3/4K3 w - -",                    // Black in check, White to move
            "4k3/8/8/8/8/8/8/P3K3 w - -",                     // a pawn on the first rank
            "p3k3/8/8/8/8/8/8/4K3 w - -",                     // a pawn on the last rank
            "rnbqkbnr/pppppppp/p7/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -", // 33 pieces
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w HAha -", // Chess960 castling
        ] {
            assert_eq!(read_position(fen.as_bytes()), Err(Reason::IllegalPosition), "{fen}");
        }
        for fen in [
            "",
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq", // three fields
            "rnbqkbnr/pppppppp/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -", // seven ranks
            "rnbqkbnr/pppppppp/9/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -",
            "rnbqkbnr/pppppppp/7/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -",
            "rnbqkbnx/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -",
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR white KQkq -",
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w yes -",
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq e9",
        ] {
            assert_eq!(read_position(fen.as_bytes()), Err(Reason::Unreadable), "{fen}");
        }
        assert_eq!(read_position(b"\xff"), Err(Reason::Unreadable));
    }

    /// The legal move found for some coordinates, as (standard coordinates,
    /// is it a capture).
    fn found(fen: &str, text: &str) -> Option<(String, bool)> {
        let pos = read_position(fen.as_bytes()).unwrap();
        find_legal_move(&pos, squares(text)?).map(|mv| (mv.to_uci(), mv.is_capture()))
    }

    #[test]
    fn castling_is_the_king_moving_onto_its_own_rook() {
        for (side, text, meaning) in
            [("w", "e1h1", "e1g1"), ("w", "e1a1", "e1c1"), ("b", "e8h8", "e8g8"), ("b", "e8a8", "e8c8")]
        {
            let fen = format!("r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R {side} KQkq -");
            assert_eq!(found(&fen, text), Some((meaning.to_string(), false)), "{text}");
            // The other common spelling means the same.
            assert_eq!(found(&fen, meaning), Some((meaning.to_string(), false)));
            // Castling promotes nothing.
            assert_eq!(found(&fen, &format!("{text}q")), None);
            // Without the right to castle there is no such move.
            assert_eq!(found(&format!("r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R {side} - -"), text), None);
        }
        // Castling through an attacked square is illegal.
        assert_eq!(found("5rk1/8/8/8/8/8/8/R3K2R w KQ -", "e1h1"), None);
        // A rook of its own that has nothing to do with castling.
        assert_eq!(found("4k3/8/8/8/8/8/8/R3KR2 w Q -", "e1f1"), None);
        // A king that takes the OTHER side's rook does capture.
        assert_eq!(found("4k3/8/8/8/8/8/8/4Kr2 w - -", "e1f1"), Some(("e1f1".to_string(), true)));
    }

    #[test]
    fn moves_must_be_legal() {
        // Pinned, not that piece's way of moving, the other side's piece, an
        // empty square.
        let fen = "4r1k1/8/8/8/8/8/4N3/4K3 w - -";
        for text in ["e2c3", "e2e4", "e8e2", "a1a2"] {
            assert_eq!(found(fen, text), None, "{text}");
        }
        // A promotion must say to what, and nothing else may.
        let fen = "4k3/P7/8/8/8/8/8/4K3 w - -";
        assert_eq!(found(fen, "a7a8"), None);
        assert_eq!(found(fen, "a7a8r"), Some(("a7a8r".to_string(), false)));
        assert_eq!(found(fen, "e1e2q"), None);
        // En passant is a capture although its target square is empty.
        assert_eq!(found("4k3/8/8/3pP3/8/8/8/4K3 w - d6", "e5d6"), Some(("e5d6".to_string(), true)));
        assert_eq!(found("4k3/8/8/3pP3/8/8/8/4K3 w - -", "e5d6"), None);
    }

    #[test]
    fn damaged_lines_never_crash_the_reader() {
        // Takes good lines and changes a few bytes at random, 200,000 times.
        // Whatever comes out, the reader must answer in an orderly way.
        let lines: Vec<String> = [
            (START, "e2e4 e7e5"),
            ("r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R b KQkq -", "e8a8"),
            ("4k3/8/8/3pP3/8/8/8/4K3 w - d6", "e5d6"),
            ("4k3/P7/8/8/8/8/8/4K3 w - -", "a7a8q"),
        ]
        .iter()
        .map(|(fen, line)| {
            format!(r#"{{"fen":"{fen}","evals":[{{"pvs":[{{"cp":-31,"line":"{line}"}}],"knodes":20,"depth":36}}]}}"#)
        })
        .collect();
        let mut rng = crate::rng::Rng::new(5);
        let interesting = b"\"\\{}[],:/ 0189-abkKqwEh\x00\xff\xc3";
        let mut passed = 0;
        for _ in 0..200_000 {
            let mut line = lines[rng.below(lines.len() as u64) as usize].clone().into_bytes();
            for _ in 0..=rng.below(3) {
                let at = rng.below(line.len() as u64) as usize;
                match rng.below(3) {
                    0 => line[at] = interesting[rng.below(interesting.len() as u64) as usize],
                    1 => line.insert(at, interesting[rng.below(interesting.len() as u64) as usize]),
                    _ => drop(line.remove(at)),
                }
            }
            if let Ok(evaluation) = read_line(&line) {
                if let Ok(pos) = read_position(&evaluation.fen) {
                    if rules_2_to_5(&evaluation, &pos).is_ok() {
                        passed += 1;
                    }
                }
            }
        }
        assert!(passed > 1000, "the changes were too heavy to test anything: {passed}");
    }
}
