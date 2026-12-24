//! Adding up what happened in all the games.
//!
//! The totals go into the manifest. They are also a check on the program
//! itself: every game must have ended somehow, and every position in which
//! Tal chose a move must have been either saved or dropped for a reason. If
//! the numbers do not add up, the run is declared a failure.

use std::collections::BTreeMap;

use tal_core::types::Color;
use tal_data::record::Record;

use crate::game::{DropReason, EndReason, Ending};
use crate::opening::{Refusal, OPENING_HALF_MOVES};

/// Everything one finished game leaves behind.
#[derive(Clone, Debug)]
pub struct GameReport {
    pub ending: Ending,
    /// Length of the game, the random opening moves included.
    pub half_moves: usize,
    /// The saved positions, in the order they occurred.
    pub records: Vec<Record>,
    /// One entry for every position that was not saved.
    pub dropped: Vec<DropReason>,
    /// One entry for every opening that was thrown away before this game.
    pub refused_openings: Vec<Refusal>,
}

/// The sums over all games so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub games: u64,
    pub white_wins: u64,
    pub black_wins: u64,
    pub draws: u64,
    pub half_moves: u64,
    pub saved: u64,
    pub endings: BTreeMap<EndReason, u64>,
    pub dropped: BTreeMap<DropReason, u64>,
    pub refused_openings: BTreeMap<Refusal, u64>,
}

impl Totals {
    pub fn add(&mut self, report: &GameReport) {
        self.games += 1;
        match report.ending.winner {
            Some(Color::White) => self.white_wins += 1,
            Some(Color::Black) => self.black_wins += 1,
            None => self.draws += 1,
        }
        self.half_moves += report.half_moves as u64;
        self.saved += report.records.len() as u64;
        *self.endings.entry(report.ending.reason).or_insert(0) += 1;
        for reason in &report.dropped {
            *self.dropped.entry(*reason).or_insert(0) += 1;
        }
        for reason in &report.refused_openings {
            *self.refused_openings.entry(*reason).or_insert(0) += 1;
        }
    }

    /// The positions in which Tal chose a move: all of them except the ones
    /// where the random opening moves were played.
    pub fn positions_considered(&self) -> u64 {
        self.half_moves - self.games * OPENING_HALF_MOVES as u64
    }

    /// Average length of a game in half-moves, opening moves included.
    pub fn average_half_moves(&self) -> f64 {
        self.half_moves as f64 / self.games.max(1) as f64
    }

    /// Makes sure nothing was lost or counted twice.
    ///
    /// The sums run over the same lists of reasons that the manifest prints,
    /// so a reason missing from a list would be noticed here.
    pub fn check(self) -> Result<CheckedTotals, String> {
        let ended: u64 = EndReason::ALL.iter().map(|reason| count(&self.endings, *reason)).sum();
        let results = self.white_wins + self.black_wins + self.draws;
        if ended != self.games || results != self.games {
            return Err(format!(
                "the counts do not add up: {} games, {ended} endings, {results} results. This is a bug in tal-gen",
                self.games
            ));
        }
        let dropped: u64 = DropReason::ALL.iter().map(|reason| count(&self.dropped, *reason)).sum();
        if self.saved + dropped != self.positions_considered() {
            return Err(format!(
                "the counts do not add up: {} positions considered, but {} saved and {dropped} dropped. \
                 This is a bug in tal-gen",
                self.positions_considered(),
                self.saved
            ));
        }
        Ok(CheckedTotals(self))
    }
}

/// Totals that are known to add up.
///
/// The only way to get one is `Totals::check`, and the manifest accepts
/// nothing else. So a run cannot be declared a success without the check: a
/// program that leaves it out does not compile.
#[derive(Debug)]
pub struct CheckedTotals(Totals);

impl CheckedTotals {
    pub fn numbers(&self) -> &Totals {
        &self.0
    }
}

/// How often something was counted. Never counted means 0.
pub fn count<K: Ord>(counts: &BTreeMap<K, u64>, what: K) -> u64 {
    counts.get(&what).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::position::Position;

    fn report(winner: Option<Color>, reason: EndReason, half_moves: usize, dropped: &[DropReason]) -> GameReport {
        let record = Record::from_position(&Position::startpos(), 0, 1, 1, 2).unwrap();
        GameReport {
            ending: Ending { reason, winner },
            half_moves,
            records: vec![record; half_moves - 8 - dropped.len()],
            dropped: dropped.to_vec(),
            refused_openings: vec![Refusal::BeyondLimit; 2],
        }
    }

    /// White wins two of them, Black one, and one is drawn.
    fn four_games() -> Totals {
        let mut totals = Totals::default();
        let drops = [DropReason::InCheck, DropReason::InCheck, DropReason::BlockList];
        totals.add(&report(Some(Color::White), EndReason::Checkmate, 28, &drops));
        totals.add(&report(Some(Color::Black), EndReason::Checkmate, 31, &[DropReason::MateScore]));
        totals.add(&report(None, EndReason::Repetition, 40, &[]));
        totals.add(&report(Some(Color::White), EndReason::Checkmate, 21, &[]));
        totals
    }

    #[test]
    fn four_games_add_up() {
        let totals = four_games();
        assert_eq!((totals.games, totals.white_wins, totals.black_wins, totals.draws), (4, 2, 1, 1));
        assert_eq!(totals.half_moves, 120);
        assert_eq!(totals.average_half_moves(), 30.0);
        // 120 half-moves, of which 4 x 8 were random: 88 choices by Tal. Four
        // of those positions were dropped.
        assert_eq!(totals.positions_considered(), 88);
        assert_eq!(totals.saved, 84);
        assert_eq!(count(&totals.endings, EndReason::Checkmate), 3);
        assert_eq!(count(&totals.endings, EndReason::Repetition), 1);
        assert_eq!(count(&totals.endings, EndReason::Stalemate), 0);
        assert_eq!(count(&totals.dropped, DropReason::InCheck), 2);
        assert_eq!(count(&totals.refused_openings, Refusal::BeyondLimit), 8);
        assert_eq!(totals.clone().check().unwrap().numbers(), &totals);
    }

    #[test]
    fn numbers_that_do_not_add_up_are_noticed() {
        let mut lost_a_position = four_games();
        lost_a_position.saved -= 1;
        assert!(lost_a_position.check().unwrap_err().contains("positions considered"));

        let mut counted_twice = four_games();
        *counted_twice.dropped.entry(DropReason::BlockList).or_insert(0) += 1;
        assert!(counted_twice.check().is_err());

        let mut no_result = four_games();
        no_result.draws -= 1;
        assert!(no_result.check().unwrap_err().contains("4 games"));

        let mut no_ending = four_games();
        no_ending.endings.clear();
        assert!(no_ending.check().is_err());
    }
}
