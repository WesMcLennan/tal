//! The five levels a person can choose from.
//!
//! Only the last one is Tal as it really is. The other four are weakened on
//! purpose, so that people have a chance, and the page says so. All four work in
//! the same way, and only three numbers differ from one level to the next:
//!
//! 1. Tal gives every legal move a score, looking only a few half-moves ahead
//!    and then at the captures that follow, until things are quiet.
//! 2. On some of its moves it does not even look at your reply. That is how
//!    people lose pieces, too: they see what they want to do and forget to ask
//!    what the other side will do about it.
//! 3. Every score is then changed by a random amount, up or down, and Tal plays
//!    the move that looks best afterwards.
//!
//! The page supplies a fresh random number for every move. The same number in
//! the same position always gives the same move, so the levels can be tested.
//!
//! These numbers do not say how strong a level is in Elo. Only matches can show
//! that. The plan for them is in `matches/README.md`, and what they have shown is
//! below, in `measured`. As long as that is empty, nobody knows, and the page says
//! nothing about it.
//!
//! What was measured to choose the numbers is how much a level gives away:
//! on 296 positions from sample games in which neither side was winning yet,
//! every legal move was scored by looking 5 half-moves ahead, and the move a level
//! picked was compared with the best one (200 picks for each position; a loss of
//! more than 10 pawns was counted as 10).
//!
//! | Level    | Gives away per move | Loses 4 pawns or more (a piece) |
//! |----------|---------------------|---------------------------------|
//! | Beginner | 1.8 pawns           | on 1 move in 6                  |
//! | Easy     | 1.0 pawns           | on 1 move in 11                 |
//! | Medium   | 0.5 pawns           | on 1 move in 32                 |
//! | Hard     | 0.1 pawns           | on 1 move in 280                |
//!
//! For comparison: picking any legal move with no thought at all gives away 3.1
//! pawns per move, and a piece on 1 move in 3. These are figures for this
//! judge and these positions only. A test in `tests/interface.rs` repeats the
//! measurement on a smaller scale and checks the order.

use tal_core::search::Score;
use tal_core::types::Move;

use crate::session::{as_number, Session};

pub struct Level {
    pub name: &'static str,
    /// How many half-moves ahead it looks, its own move included. 0 stands for
    /// full strength: as deep as the budget of positions allows.
    pub depth: u32,
    /// On how many of 100 moves it does not look at your reply.
    pub overlooks: u32,
    /// The most by which a score is changed at random, in centipawns.
    pub error: i32,
    /// What matches have shown about the strength of this level, for the player to
    /// read: what `scripts/levels-report.py` prints, word for word. Empty as long as
    /// nobody knows, and then the page says nothing about it.
    ///
    /// It holds only for the player that was measured. So a test lets the levels play
    /// some of the games of those matches again. If it fails, because the numbers of a
    /// level, the page's network or Tal's search have changed, this has to be emptied
    /// until the levels are measured again.
    pub measured: &'static str,
}

/// Weakest first.
pub const LEVELS: [Level; 5] = [
    Level { name: "Beginner", depth: 2, overlooks: 75, error: 350, measured: "" },
    Level { name: "Easy", depth: 2, overlooks: 30, error: 150, measured: "" },
    Level { name: "Medium", depth: 3, overlooks: 10, error: 80, measured: "" },
    Level { name: "Hard", depth: 4, overlooks: 0, error: 20, measured: "" },
    Level { name: "Full strength", depth: 0, overlooks: 0, error: 0, measured: "" },
];

/// The move a level decided on, and what it believed at that moment.
#[derive(Debug, PartialEq, Eq)]
pub struct Choice {
    pub mv: Move,
    pub score: Score,
    pub depth: u32,
    pub positions: u64,
}

impl Level {
    /// Picks a move in the current position of `session`. `positions` is the
    /// budget for full strength; the weaker levels need far less and ignore it.
    pub fn choose(&self, session: &mut Session, positions: u64, seed: u64) -> Result<Choice, String> {
        if self.depth == 0 {
            let (mv, result) = session.search(positions, 0)?;
            return Ok(Choice { mv, score: result.score, depth: result.depth, positions: result.nodes });
        }

        let mut dice = Dice(seed);
        let depth = if dice.below(100) < self.overlooks { 1 } else { self.depth };
        let scored = session.score_moves(depth)?;
        let looks_best = scored
            .moves
            .iter()
            .max_by_key(|(_, score)| as_number(*score) + dice.up_or_down(self.error))
            .ok_or("there is no legal move")?;
        Ok(Choice { mv: looks_best.0, score: looks_best.1, depth, positions: scored.positions })
    }

    /// What the page tells the player about this level. How strong it is comes first,
    /// if that was measured, because that is what people ask. Then what Tal does there.
    pub fn in_words(&self) -> String {
        let does = self.what_it_does();
        if self.measured.is_empty() {
            does
        } else {
            format!("{} {does}", self.measured)
        }
    }

    /// This is put together from the numbers above, so it cannot say anything else
    /// than what Tal does.
    fn what_it_does(&self) -> String {
        if self.depth == 0 {
            return String::from("Nothing held back: the whole search, as deep as it gets in the time.");
        }
        let looks = match self.depth {
            2 => "its move, your reply",
            3 => "its move, your reply, its next move",
            4 => "its next two moves, your replies",
            _ => "its next few moves, your replies",
        };
        let overlooks = match self.overlooks {
            0 => String::new(),
            share => format!(", forgets to check your reply on {share} of 100 moves"),
        };
        let pawns = f64::from(self.error) / 100.0;
        format!(
            "Deliberately weakened: looks only at {looks} and the captures after that{overlooks}, \
             and misjudges every move by up to {pawns} pawns at random."
        )
    }
}

/// A small random-number generator (splitmix64, published by Sebastiano Vigna).
/// It has to be good enough to vary a chess game, not to keep secrets.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A whole number from 0 up to, but not including, `limit`.
    fn below(&mut self, limit: u32) -> u32 {
        (self.roll() % u64::from(limit)) as u32
    }

    /// A whole number from `-most` to `most`.
    fn up_or_down(&mut self, most: i32) -> i32 {
        self.below(2 * most as u32 + 1) as i32 - most
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dice_stay_inside_their_limits_and_reach_them() {
        let mut dice = Dice(1);
        let rolls: Vec<i32> = (0..10_000).map(|_| dice.up_or_down(3)).collect();
        assert_eq!((rolls.iter().min(), rolls.iter().max()), (Some(&-3), Some(&3)));
        assert_eq!(dice.up_or_down(0), 0);
        let share = (0..10_000).filter(|_| dice.below(100) < 40).count();
        assert!((3_800..4_200).contains(&share), "{share} of 10,000 instead of about 4,000");
    }

    #[test]
    fn the_same_seed_gives_the_same_move_and_other_seeds_give_others() {
        let mut session = Session::new();
        let beginner = &LEVELS[0];
        let mut different = Vec::new();
        for seed in 0..40 {
            let choice = beginner.choose(&mut session, 0, seed).unwrap();
            assert_eq!(choice, beginner.choose(&mut session, 0, seed).unwrap());
            if !different.contains(&choice.mv) {
                different.push(choice.mv);
            }
        }
        assert!(different.len() >= 8, "only {different:?}");
    }

    #[test]
    fn full_strength_leaves_nothing_to_chance() {
        let full = LEVELS.last().unwrap();
        assert_eq!((full.name, full.depth, full.overlooks, full.error), ("Full strength", 0, 0, 0));
        let choices: Vec<Choice> = (0..3)
            .map(|seed| {
                let mut session = Session::new();
                full.choose(&mut session, 20_000, seed).unwrap()
            })
            .collect();
        assert_eq!(choices[0], choices[1]);
        assert_eq!(choices[0], choices[2]);
        assert!(choices[0].positions >= 20_000 && choices[0].depth >= 4, "{:?}", choices[0]);
    }

    #[test]
    fn every_weakened_level_says_that_it_is_weakened() {
        for level in &LEVELS[..4] {
            assert!(level.in_words().contains("Deliberately weakened"), "{}", level.in_words());
        }
        assert!(!LEVELS[4].in_words().contains("weakened"));
    }

    #[test]
    fn the_strength_of_a_level_is_mentioned_only_if_it_was_measured() {
        let level = Level { name: "Made up", depth: 3, overlooks: 0, error: 100, measured: "" };
        let words = level.in_words();
        assert!(words.starts_with("Deliberately weakened: looks only at "), "{words}");
        let measured = "About 1000 on a made-up scale.";
        assert_eq!(Level { measured, ..level }.in_words(), format!("{measured} {words}"));
    }
}
