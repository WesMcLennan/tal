//! The figures of the report: averages and shares, worked out from the results.

use tal_core::position::Position;
use tal_core::types::Move;

use crate::results::Answer;

/// The report counts how often Tal's move was worse by more than each of these,
/// in centipawns.
pub const WORSE_BY: [i32; 3] = [50, 100, 300];

/// And how often it was better by this much or more.
pub const BETTER_BY: i32 = 50;

/// The figures for a group of positions.
#[derive(Clone, Debug, PartialEq)]
pub struct Figures {
    pub positions: usize,
    /// How often Tal chose the grandmaster's move.
    pub same_move: usize,
    /// The average loss. A move that was better than the grandmaster's counts as
    /// a loss below 0.
    pub average: f64,
    /// How far the average can be trusted: the 95% margin. With other positions
    /// drawn in the same way, the average would be different. In about 19 cases
    /// out of 20, the average over endlessly many positions lies within this
    /// distance of the one found here. (A rough rule if there are only a few
    /// dozen positions.) Endless if there is only one.
    pub margin: f64,
    /// The loss in the middle if all of them are put in order.
    pub median: f64,
    /// For each step of `WORSE_BY`, how often Tal's move was worse by more.
    pub worse: [usize; WORSE_BY.len()],
    /// How often it was better by `BETTER_BY` or more.
    pub better: usize,
}

impl Figures {
    /// The figures for these answers. `None` if there are none, because there is
    /// no average of nothing.
    pub fn of(answers: &[&Answer]) -> Option<Figures> {
        let mut losses: Vec<i32> = answers.iter().map(|answer| answer.loss()).collect();
        losses.sort_unstable();
        let count = losses.len();
        if count == 0 {
            return None;
        }
        // With an even number of losses there are two in the middle.
        let median = f64::from(losses[(count - 1) / 2] + losses[count / 2]) / 2.0;

        let average = losses.iter().map(|loss| f64::from(*loss)).sum::<f64>() / count as f64;
        let squares: f64 = losses.iter().map(|loss| (f64::from(*loss) - average).powi(2)).sum();
        let margin = match count {
            1 => f64::INFINITY,
            // The usual formula: 1.96 standard errors of the average.
            _ => 1.96 * (squares / (count - 1) as f64 / count as f64).sqrt(),
        };
        let how_many = |wanted: &dyn Fn(i32) -> bool| losses.iter().filter(|loss| wanted(**loss)).count();
        Some(Figures {
            positions: count,
            same_move: answers.iter().filter(|answer| answer.is_same_move()).count(),
            average,
            margin,
            median,
            worse: WORSE_BY.map(|step| how_many(&|loss| loss > step)),
            better: how_many(&|loss| loss <= -BETTER_BY),
        })
    }
}

/// The stage of a game, told by the number of pieces on the board. Pawns and
/// kings count as pieces here, so a game starts with 32. Where one stage ends
/// and the next begins is our own choice. There is no official border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Early,
    Middle,
    Late,
}

impl Stage {
    pub const ALL: [Stage; 3] = [Stage::Early, Stage::Middle, Stage::Late];

    pub fn of(position: &Position) -> Stage {
        match position.occupancy().count_ones() {
            26.. => Stage::Early,
            16..=25 => Stage::Middle,
            _ => Stage::Late,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Stage::Early => "Early: 26 to 32 pieces",
            Stage::Middle => "Middle: 16 to 25 pieces",
            Stage::Late => "Late: 15 pieces or fewer",
        }
    }
}

/// What kind of move Tal chose. A move that is both a capture and a check counts
/// as a capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It takes something. A pawn that promotes (reaches the last rank and
    /// becomes a queen, for example) is counted here as well: that changes the
    /// material on the board just as a capture does.
    Capture,
    /// It attacks the king.
    Check,
    /// Everything else.
    Quiet,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Capture, Kind::Check, Kind::Quiet];

    pub fn of(position: &Position, mv: Move) -> Kind {
        if mv.is_capture() || mv.is_promotion() {
            Kind::Capture
        } else if position.play(mv).is_some_and(|after| after.in_check()) {
            Kind::Check
        } else {
            Kind::Quiet
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Kind::Capture => "Capture or promotion",
            Kind::Check => "Check without a capture",
            Kind::Quiet => "Quiet move (the rest)",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::tests::answer;
    use crate::verdict::Verdict;
    use tal_core::movegen::parse_uci_move;

    /// Answers with these losses. Where the loss is 0, Tal chose the
    /// grandmaster's move.
    fn figures(losses: &[i32]) -> Figures {
        let answers: Vec<Answer> = losses
            .iter()
            .map(|&loss| {
                let mv = if loss == 0 { "e2e4" } else { "a2a3" };
                answer(1, mv, Verdict::Centipawns(100), Verdict::Centipawns(100 - loss))
            })
            .collect();
        Figures::of(&answers.iter().collect::<Vec<&Answer>>()).unwrap()
    }

    #[test]
    fn averages_and_shares_worked_out_by_hand() {
        let found = figures(&[300, 0, -50, 51, 0, 301, 100, -49, 50, 101]);
        assert_eq!(found.positions, 10);
        assert_eq!(found.same_move, 2);
        // 300 - 50 + 51 + 301 + 100 - 49 + 50 + 101 = 804.
        assert!((found.average - 80.4).abs() < 1e-9, "{}", found.average);
        // In order: -50 -49 0 0 50 | 51 100 101 300 301.
        assert_eq!(found.median, 50.5);
        // Exactly 50, 100 or 300 is not "more than" that.
        assert_eq!(found.worse, [5, 3, 1]);
        // But exactly 50 better is "50 or more".
        assert_eq!(found.better, 1);
    }

    #[test]
    fn the_median_is_the_one_in_the_middle() {
        assert_eq!(figures(&[7]).median, 7.0);
        assert_eq!(figures(&[900, 1, 2]).median, 2.0);
        assert_eq!(figures(&[4, 1]).median, 2.5);
        assert_eq!(figures(&[-3, -8]).median, -5.5);
        assert_eq!(Figures::of(&[]), None);
    }

    #[test]
    fn the_margin_follows_the_usual_formula() {
        // Average 20, squared distances 100 + 0 + 100, so the standard deviation
        // is 10 and the standard error 10 / sqrt(3) = 5.7735.
        assert!((figures(&[10, 20, 30]).margin - 11.316).abs() < 0.001);
        assert_eq!(figures(&[5, 5, 5]).margin, 0.0);
        assert_eq!(figures(&[5]).margin, f64::INFINITY);
    }

    #[test]
    fn stages_are_told_by_the_number_of_pieces() {
        for (fen, stage) in [
            ("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1", Stage::Early),
            ("4kbnr/pppppppp/8/8/8/8/PPPPPPPP/4KBNR w - - 0 1", Stage::Middle),
            // 26 and 25 pieces.
            ("rnb1k3/pppppppp/8/8/8/8/PPPPPPPP/RNBQKB2 w - - 0 1", Stage::Early),
            ("rnb1k3/pppppppp/8/8/8/8/PPPPPPPP/RNBQK3 w - - 0 1", Stage::Middle),
            // 16 and 15 pieces.
            ("4k3/ppppppp1/8/8/8/8/PPPPPPP1/4K3 w - - 0 1", Stage::Middle),
            ("4k3/ppppppp1/8/8/8/8/PPPPPP2/4K3 w - - 0 1", Stage::Late),
            ("4k3/8/8/8/8/8/8/4K2R w - - 0 1", Stage::Late),
        ] {
            assert_eq!(Stage::of(&Position::from_fen(fen).unwrap()), stage, "{fen}");
        }
    }

    #[test]
    fn a_move_is_of_one_kind_only() {
        let fen = "3nk3/2P4p/8/3pP3/8/8/8/R3K2R w KQ d6 0 1";
        let position = Position::from_fen(fen).unwrap();
        for (mv, kind) in [
            ("a1a2", Kind::Quiet),
            ("e1g1", Kind::Quiet),
            ("a1a8", Kind::Quiet), // The knight on d8 stands in between.
            ("h1h7", Kind::Capture),
            ("e5d6", Kind::Capture), // En passant.
            ("c7c8q", Kind::Capture),
            ("c7d8q", Kind::Capture), // A check as well.
        ] {
            let mv = parse_uci_move(&position, mv).unwrap();
            assert_eq!(Kind::of(&position, mv), kind, "{mv}");
        }
        let position = Position::from_fen("4k3/8/8/8/8/8/3PK3/R7 w - - 0 1").unwrap();
        for mv in ["a1a8", "a1e1"] {
            let mv = parse_uci_move(&position, mv).unwrap();
            // The rook on e1 stands behind its own king, so that is no check.
            let expected = if mv.to_uci() == "a1a8" { Kind::Check } else { Kind::Quiet };
            assert_eq!(Kind::of(&position, mv), expected, "{mv}");
        }
    }
}
