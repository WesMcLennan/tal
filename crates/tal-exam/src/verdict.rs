//! What the judge says about a move, and how a loss is counted.
//!
//! The judge is another engine, normally Stockfish. It is never shown a move.
//! It is shown the position that the move leads to, and says how good that
//! position is **for the side to move**. After a move, that is the opponent.
//! So every score has to be turned round before it says anything about the
//! player who made the move: +200 for the opponent is -200 for that player.
//! This is the easiest thing to get wrong in the whole exam, so it is done in
//! one place only: `Verdict::from_the_opponents_side`.
//!
//! Scores are in centipawns. 100 centipawns are worth one pawn.

use std::fmt;

use tal_core::search::Score;

/// No score counts for more than this, in either direction, and a forced
/// checkmate counts as exactly this. Without a limit, one position in which
/// Tal overlooks a checkmate would outweigh a hundred ordinary ones.
pub const CAP: i32 = 1_000;

/// If the grandmaster's move scores more than this, in either direction, one
/// side is close to winning. The position is then "decided" and stays out of the
/// averages: a few hundred centipawns more or less mean little there. (But a
/// winning position can still be thrown away. The report lists such cases.)
pub const DECIDED: i32 = 300;

/// How good a move was, for the player who made it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Centipawns. Above 0 is good for the player who made the move.
    Centipawns(i32),
    /// The player can force checkmate, in this many more moves of their own. 0
    /// means that the move itself was checkmate.
    Mates(u32),
    /// The opponent can force checkmate, in this many moves.
    GetsMated(u32),
}

impl Verdict {
    /// The move ended the game without a winner, for example by stalemate.
    pub const DRAW: Verdict = Verdict::Centipawns(0);

    /// Turns the judge's score for the position after a move, which is from the
    /// opponent's point of view, into a verdict about the move.
    pub fn from_the_opponents_side(score: Score) -> Result<Verdict, String> {
        match score {
            Score::Centipawns(cp) => Ok(Verdict::Centipawns(cp.saturating_neg())),
            Score::Mate(moves) if moves > 0 => Ok(Verdict::GetsMated(moves.unsigned_abs())),
            Score::Mate(moves) if moves < 0 => Ok(Verdict::Mates(moves.unsigned_abs())),
            // "You are checkmated already." But the judge is only asked about
            // positions in which there is a legal move.
            Score::Mate(_) => Err("the judge says 'mate 0', but the game is not over".to_string()),
        }
    }

    /// The verdict in centipawns, no more than `CAP` in either direction.
    pub fn capped(self) -> i32 {
        match self {
            Verdict::Centipawns(cp) => cp.clamp(-CAP, CAP),
            Verdict::Mates(_) => CAP,
            Verdict::GetsMated(_) => -CAP,
        }
    }

    /// True if a position in which the grandmaster's move got this verdict is
    /// left out of the averages.
    pub fn is_decided(self) -> bool {
        self.capped().abs() > DECIDED
    }

    /// The opposite of `to_string`: reads a verdict from a results file.
    pub fn from_text(text: &str) -> Result<Verdict, String> {
        let verdict = text.split_once(' ').and_then(|(kind, value)| match kind {
            "cp" => value.parse().ok().map(Verdict::Centipawns),
            "mates" => value.parse().ok().map(Verdict::Mates),
            "mated" => value.parse().ok().map(Verdict::GetsMated),
            _ => None,
        });
        verdict.ok_or_else(|| format!("'{text}' is not a score"))
    }
}

/// The short form for the results file: `cp -35`, `mates 3`, `mated 2`.
impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Verdict::Centipawns(cp) => write!(f, "cp {cp}"),
            Verdict::Mates(moves) => write!(f, "mates {moves}"),
            Verdict::GetsMated(moves) => write!(f, "mated {moves}"),
        }
    }
}

/// What Tal's move cost compared with the grandmaster's, in centipawns. Above 0
/// Tal's move was worse, below 0 it was better.
pub fn loss(grandmaster: Verdict, tal: Verdict) -> i32 {
    grandmaster.capped() - tal.capped()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::{Centipawns, GetsMated, Mates};

    /// The verdict about a move, from what the judge says to the opponent.
    fn turned(score: Score) -> Verdict {
        Verdict::from_the_opponents_side(score).unwrap()
    }

    #[test]
    fn what_is_good_for_the_opponent_is_bad_for_the_player() {
        assert_eq!(turned(Score::Centipawns(200)), Centipawns(-200));
        assert_eq!(turned(Score::Centipawns(-35)), Centipawns(35));
        assert_eq!(turned(Score::Centipawns(0)), Centipawns(0));
        // "Mate 2" is good news for whoever is asked: they give checkmate.
        assert_eq!(turned(Score::Mate(2)), GetsMated(2));
        assert_eq!(turned(Score::Mate(-3)), Mates(3));
        // The lowest number of all has no opposite. That must not crash.
        assert_eq!(turned(Score::Centipawns(i32::MIN)), Centipawns(i32::MAX));
        assert!(Verdict::from_the_opponents_side(Score::Mate(0)).is_err());
    }

    #[test]
    fn a_worse_move_is_a_loss_and_a_better_one_a_gain() {
        // The opponent is told +20 after the grandmaster's move and +150 after
        // Tal's. So Tal's move was the worse one, by 130.
        let grandmaster = turned(Score::Centipawns(20));
        let tal = turned(Score::Centipawns(150));
        assert_eq!(loss(grandmaster, tal), 130);
        assert_eq!(loss(tal, grandmaster), -130);
        assert_eq!(loss(tal, tal), 0);
    }

    #[test]
    fn no_score_counts_for_more_than_the_cap() {
        for (verdict, capped) in [
            (Centipawns(999), 999),
            (Centipawns(1_000), 1_000),
            (Centipawns(1_001), 1_000),
            (Centipawns(-4_000), -1_000),
            (Mates(0), 1_000),
            (Mates(12), 1_000),
            (GetsMated(1), -1_000),
        ] {
            assert_eq!(verdict.capped(), capped, "{verdict}");
        }
        // Overlooking a checkmate and stepping into one is the worst of all.
        assert_eq!(loss(Mates(1), GetsMated(1)), 2_000);
        // Two ways of winning by force are as good as each other.
        assert_eq!(loss(Mates(1), Mates(9)), 0);
        assert_eq!(loss(Mates(1), Centipawns(1_500)), 0);
        assert_eq!(loss(Centipawns(100), GetsMated(3)), 1_100);
    }

    #[test]
    fn decided_begins_beyond_the_limit() {
        for (verdict, decided) in [
            (Centipawns(0), false),
            (Centipawns(300), false),
            (Centipawns(-300), false),
            (Centipawns(301), true),
            (Centipawns(-301), true),
            (Mates(4), true),
            (GetsMated(4), true),
        ] {
            assert_eq!(verdict.is_decided(), decided, "{verdict}");
        }
    }

    #[test]
    fn verdicts_read_back_the_same() {
        for (verdict, text) in [
            (Centipawns(-35), "cp -35"),
            (Centipawns(4_000), "cp 4000"),
            (Mates(0), "mates 0"),
            (Mates(3), "mates 3"),
            (GetsMated(2), "mated 2"),
        ] {
            assert_eq!(verdict.to_string(), text);
            assert_eq!(Verdict::from_text(text), Ok(verdict));
        }
        for text in ["", "cp", "35", "cp x", "cp 1.5", "mates -1", "mate 3", "cp 1 2"] {
            assert!(Verdict::from_text(text).is_err(), "'{text}' was accepted");
        }
    }
}
