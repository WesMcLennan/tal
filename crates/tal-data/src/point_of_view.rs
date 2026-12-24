//! Finding out whose point of view the scores are from.
//!
//! A score of +300 can mean two things: "White is three pawns better", or
//! "whoever is to move is three pawns better". When it is White's turn both
//! say the same. When it is Black's turn they say the opposite. If we got
//! this wrong, half of all training examples would teach the network that
//! winning positions are lost, and nothing else would look wrong.
//!
//! So we do not trust a description. We look at the data: when one side has
//! far more pieces, it is nearly always the one that is better, and the sign
//! of the score has to agree with that. The positions fall into four groups,
//! by who is to move and who has more pieces. In each we count how often the
//! score is above zero:
//!
//! |                              | scores from White's side | from the mover's side |
//! |------------------------------|--------------------------|-----------------------|
//! | White to move, White ahead   | nearly always            | nearly always         |
//! | White to move, Black ahead   | nearly never             | nearly never          |
//! | Black to move, White ahead   | nearly always            | nearly **never**      |
//! | Black to move, Black ahead   | nearly never             | nearly **always**     |
//!
//! Unless all four groups fit one of the two columns, the answer is "not
//! clear", and nobody should use the data.
//!
//! Only positions that passed rules 1 to 5 are used. This matters. In the
//! middle of an exchange a side can be a whole queen behind for one move,
//! until it takes back, and then the count of pieces says nothing about who
//! is better. Rule 5 (the best move is not a capture) has already removed
//! those positions. How much that helps was measured on the engine scores in
//! our own 800 saved match games: with all positions, the sign was wrong for
//! up to 9% of the positions in a group, dangerously close to the limit of
//! 10%. With only the quiet ones it was 0.2% for Tal's scores.

use tal_core::position::Position;
use tal_core::types::{Color, PieceType};

use crate::pretty::{percent, with_commas};

/// Whose point of view a score is from: above zero is good for this side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoresFrom {
    White,
    /// Whoever's turn it is.
    Mover,
}

impl ScoresFrom {
    /// Reads the word used on the command line.
    pub fn from_word(word: &str) -> Result<ScoresFrom, String> {
        match word {
            "white" => Ok(ScoresFrom::White),
            "mover" => Ok(ScoresFrom::Mover),
            _ => Err(format!("the point of view must be 'white' or 'mover', not '{word}'")),
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            ScoresFrom::White => "white",
            ScoresFrom::Mover => "mover",
        }
    }

    /// Turns a score around, if needed, so that it is from the mover's point
    /// of view. Training examples always store it that way.
    pub fn to_mover(self, cp: i64, side_to_move: Color) -> i64 {
        match (self, side_to_move) {
            (ScoresFrom::White, Color::Black) => -cp,
            _ => cp,
        }
    }
}

/// How many pawns' worth of pieces a side must be ahead to count.
const CLEAR_LEAD: i32 = 5;

/// "At least 90% against at most 10%", the limits fixed in the design.
const NEARLY_ALWAYS: u64 = 90;
const NEARLY_NEVER: u64 = 10;

/// With fewer positions than this in a group, a percentage means nothing.
const FEWEST: u64 = 100;

/// White's pieces minus Black's, in pawns, by the usual rule of thumb:
/// knight and bishop 3, rook 5, queen 9.
pub fn material_lead(pos: &Position) -> i32 {
    let worth = |color| {
        [(PieceType::Pawn, 1), (PieceType::Knight, 3), (PieceType::Bishop, 3), (PieceType::Rook, 5), (PieceType::Queen, 9)]
            .iter()
            .map(|&(pt, value)| value * pos.pieces(color, pt).count_ones() as i32)
            .sum::<i32>()
    };
    worth(Color::White) - worth(Color::Black)
}

/// Scores above and below zero in one group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Group {
    above: u64,
    below: u64,
}

impl Group {
    fn total(self) -> u64 {
        self.above + self.below
    }
    fn nearly_always_above(self) -> bool {
        self.above * 100 >= NEARLY_ALWAYS * self.total()
    }
    fn nearly_never_above(self) -> bool {
        self.above * 100 <= NEARLY_NEVER * self.total()
    }
}

/// Collects the evidence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PointOfViewCheck {
    /// `groups[side to move][side that is ahead]`, 0 White and 1 Black.
    groups: [[Group; 2]; 2],
    /// Positions with a clear lead but a score of exactly 0. A zero has no
    /// sign, so it says nothing either way and is left out.
    zeros: u64,
}

impl PointOfViewCheck {
    /// Looks at one position and its score, exactly as the file gives it.
    pub fn add(&mut self, pos: &Position, cp: i64) {
        let lead = material_lead(pos);
        if lead.abs() < CLEAR_LEAD {
            return;
        }
        let ahead = if lead > 0 { Color::White } else { Color::Black };
        let group = &mut self.groups[pos.side_to_move().idx()][ahead.idx()];
        match cp.signum() {
            1 => group.above += 1,
            -1 => group.below += 1,
            _ => self.zeros += 1,
        }
    }

    /// What the evidence says. An error if it is not clear, with the reason.
    pub fn finding(&self) -> Result<ScoresFrom, String> {
        for (side, row) in ["White", "Black"].iter().zip(&self.groups) {
            for (ahead, group) in ["White", "Black"].iter().zip(row) {
                if group.total() < FEWEST {
                    return Err(format!(
                        "too few positions to tell: {} with {side} to move and {ahead} clearly ahead, and at least \
                         {FEWEST} are needed",
                        group.total()
                    ));
                }
            }
        }
        let [[white_white, white_black], [black_white, black_black]] = self.groups;
        if white_white.nearly_always_above() && white_black.nearly_never_above() {
            if black_white.nearly_always_above() && black_black.nearly_never_above() {
                return Ok(ScoresFrom::White);
            }
            if black_white.nearly_never_above() && black_black.nearly_always_above() {
                return Ok(ScoresFrom::Mover);
            }
        }
        Err("the signs of the scores fit neither White's point of view nor the mover's".to_string())
    }

    /// The four groups as (description, percentage and number), in the order
    /// of the table at the top of this file.
    pub fn percentages(&self) -> Vec<(String, String)> {
        let mut lines = Vec::new();
        for (side, row) in ["White", "Black"].iter().zip(&self.groups) {
            for (ahead, group) in ["White", "Black"].iter().zip(row) {
                lines.push((
                    format!("{side} to move, {ahead} ahead"),
                    format!("{} above zero, of {}", percent(group.above, group.total()), with_commas(group.total())),
                ));
            }
        }
        lines
    }

    pub fn zeros(&self) -> u64 {
        self.zeros
    }

    /// Everything about the check in words, for a report.
    pub fn report(&self) -> String {
        let mut text = format!(
            "Point-of-view check. Positions where one side has at least {CLEAR_LEAD} pawns' worth of\n\
             pieces more, and how often their score is above zero:\n"
        );
        for (group, share) in self.percentages() {
            text.push_str(&format!("  {group:<28} {share}\n"));
        }
        text.push_str(&format!("  left out, score exactly 0:   {}\n", with_commas(self.zeros)));
        text.push_str(&match self.finding() {
            Ok(ScoresFrom::White) => "Finding: the scores are from WHITE's point of view.\n".to_string(),
            Ok(ScoresFrom::Mover) => "Finding: the scores are from the point of view of the side TO MOVE.\n".to_string(),
            Err(why) => format!("Finding: NOT CLEAR. {why}.\n"),
        });
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// White or Black a rook ahead, White or Black to move.
    fn position(side_to_move: Color, ahead: Color) -> Position {
        let board = if ahead == Color::White { "4k3/8/8/8/8/8/8/R3K3" } else { "r3k3/8/8/8/8/8/8/4K3" };
        let side = if side_to_move == Color::White { "w" } else { "b" };
        Position::from_fen(&format!("{board} {side} - -")).unwrap()
    }

    /// A check fed with `right` sensible scores and `wrong` senseless ones in
    /// each group, written from the given point of view.
    fn fed(from: ScoresFrom, right: u64, wrong: u64) -> PointOfViewCheck {
        let mut check = PointOfViewCheck::default();
        for side in [Color::White, Color::Black] {
            for ahead in [Color::White, Color::Black] {
                let good_for_white = if ahead == Color::White { 500 } else { -500 };
                let score = match from {
                    ScoresFrom::White => good_for_white,
                    ScoresFrom::Mover if side == Color::White => good_for_white,
                    ScoresFrom::Mover => -good_for_white,
                };
                for _ in 0..right {
                    check.add(&position(side, ahead), score);
                }
                for _ in 0..wrong {
                    check.add(&position(side, ahead), -score);
                }
            }
        }
        check
    }

    #[test]
    fn both_points_of_view_are_recognised() {
        for from in [ScoresFrom::White, ScoresFrom::Mover] {
            assert_eq!(fed(from, 200, 0).finding(), Ok(from));
            // Exactly at the limit of 90% against 10%: still clear.
            assert_eq!(fed(from, 180, 20).finding(), Ok(from));
            // Just over it: not clear any more.
            assert!(fed(from, 179, 21).finding().is_err());
        }
    }

    #[test]
    fn unclear_data_is_never_given_a_verdict() {
        // Signs at random.
        assert!(fed(ScoresFrom::White, 500, 500).finding().is_err());
        // Every sign turned around: fits neither reading.
        assert!(fed(ScoresFrom::White, 0, 500).finding().is_err());
        assert!(fed(ScoresFrom::Mover, 0, 500).finding().is_err());
        // Too little to go on, and nothing at all.
        assert_eq!(fed(ScoresFrom::White, 100, 0).finding(), Ok(ScoresFrom::White));
        assert!(fed(ScoresFrom::White, 99, 0).finding().unwrap_err().contains("too few"));
        assert!(PointOfViewCheck::default().finding().unwrap_err().contains("too few"));

        // Scores that have lost their sign (always above zero) would look
        // like White's point of view if only positions with White ahead were
        // looked at. All four groups together give them away.
        let mut check = PointOfViewCheck::default();
        for _ in 0..200 {
            for side in [Color::White, Color::Black] {
                for ahead in [Color::White, Color::Black] {
                    check.add(&position(side, ahead), 500);
                }
            }
        }
        assert!(check.finding().unwrap_err().contains("neither"));
    }

    #[test]
    fn close_positions_and_zeros_are_left_out() {
        let mut check = PointOfViewCheck::default();
        check.add(&Position::startpos(), 50);
        // Four pawns ahead is not enough, five are.
        check.add(&Position::from_fen("4k3/8/8/8/8/8/PPPP4/4K3 w - -").unwrap(), 400);
        assert_eq!(check, PointOfViewCheck::default());
        check.add(&Position::from_fen("4k3/8/8/8/8/8/PPPPP3/4K3 w - -").unwrap(), 400);
        assert_eq!(check.groups[0][0], Group { above: 1, below: 0 });
        check.add(&position(Color::White, Color::White), 0);
        assert_eq!((check.groups[0][0].total(), check.zeros()), (1, 1));
    }

    #[test]
    fn material_is_counted_by_the_rule_of_thumb() {
        for (board, lead) in [
            ("4k3/8/8/8/8/8/P7/4K3", 1),
            ("4k3/8/8/8/8/8/8/N3K3", 3),
            ("b3k3/8/8/8/8/8/8/4K3", -3),
            ("4k3/8/8/8/8/8/8/R3K3", 5),
            ("q3k3/8/8/8/8/8/8/R3K3", -4),
            ("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR", 0),
        ] {
            let pos = Position::from_fen(&format!("{board} w - -")).unwrap();
            assert_eq!(material_lead(&pos), lead, "{board}");
        }
    }

    #[test]
    fn scores_are_turned_to_the_mover() {
        // White's +30 is good for White, so bad for Black when Black moves.
        assert_eq!(ScoresFrom::White.to_mover(30, Color::White), 30);
        assert_eq!(ScoresFrom::White.to_mover(30, Color::Black), -30);
        assert_eq!(ScoresFrom::Mover.to_mover(30, Color::White), 30);
        assert_eq!(ScoresFrom::Mover.to_mover(30, Color::Black), 30);
    }

    #[test]
    fn words_on_the_command_line() {
        for from in [ScoresFrom::White, ScoresFrom::Mover] {
            assert_eq!(ScoresFrom::from_word(from.word()), Ok(from));
        }
        for word in ["", "White", "black", "side"] {
            assert!(ScoresFrom::from_word(word).is_err());
        }
    }
}
