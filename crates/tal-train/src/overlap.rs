//! How new are the validation positions to the network?
//!
//! The validation loss is there to show whether a network has found patterns
//! or has only memorised what it was trained on. That works only with
//! positions the network has not seen. Two things can spoil it:
//!
//! * **The same position in both parts.** A few always are, because games
//!   begin alike. But if the same data was joined into the file twice, nearly
//!   all of them are. Mirror images count too, because the network cannot
//!   tell them apart (see `mirror` in `tal-data`).
//! * **The same game in both parts.** Two positions from one game, a move
//!   apart, have nearly all their pieces on the same squares and nearly the
//!   same score. Whoever has seen one knows the other. This is the bigger
//!   trap, because it happens whenever positions are shuffled one by one. In
//!   a test, a network was trained on 172,703 positions from about 2,600
//!   games. Its loss was 0.0063 on other positions from those games, but
//!   0.0098 on positions from other games.
//!
//! The first is easy to count. The second is not, because an example does not
//! say which game it comes from. But if the position after its next move is in
//! the training part, both are almost certainly from the same game. So that is
//! what is counted, for a sample of the validation examples.
//!
//! That finds only a part of them. The next position of the game may not be
//! in the file at all, and castling and capturing en passant are not tried,
//! because an example does not say whether they are allowed. So the number is
//! a sign of trouble, not a measure of it: a low one is no promise that the
//! games are kept apart.
//!
//! None of this changes the training. The numbers go into the records of the
//! run, with a warning if they are high.

use std::collections::HashMap;

use tal_core::movegen::legal_moves;
use tal_data::mirror::seen_by_the_network;
use tal_data::record::{Record, RESULT_UNKNOWN};

/// At most this many validation examples are looked at for their next moves,
/// because trying all the moves takes time. The share found in a sample of
/// this size is right to about one percent.
const SAMPLE: u64 = 10_000;

/// What the comparison of the two parts found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overlap {
    /// How many validation examples there are.
    pub examples: u64,
    /// How many of them show a position that is in the training part too.
    pub repeated: u64,
    /// How many of them were looked at for their next moves.
    pub looked_at: u64,
    /// For how many of those the position after one of the possible next moves
    /// is in the training part.
    pub continued: u64,
}

/// Compares the two parts. All validation examples have to be shown to it
/// first, then all training examples.
pub struct Comparison {
    /// The positions of the validation part, each under the number that
    /// stands for it (`seen_by_the_network`), and how many examples show it.
    waiting: HashMap<u64, u64>,
    /// The positions one move after the examples that are looked at, and
    /// which examples lead there.
    next: HashMap<u64, Vec<usize>>,
    /// For every example that is looked at: was one of them found?
    continued: Vec<bool>,
    /// One in this many examples is looked at.
    every: u64,
    examples: u64,
    repeated: u64,
}

impl Comparison {
    /// `examples` is the size of the validation part.
    pub fn new(examples: u64) -> Comparison {
        Comparison {
            waiting: HashMap::new(),
            next: HashMap::new(),
            continued: Vec::new(),
            every: examples.div_ceil(SAMPLE).max(1),
            examples: 0,
            repeated: 0,
        }
    }

    /// Takes note of a validation example.
    pub fn validation_example(&mut self, record: &Record) -> Result<(), String> {
        *self.waiting.entry(seen_by_the_network(record)).or_default() += 1;
        if self.examples.is_multiple_of(self.every) {
            let board = record.to_position();
            let board = board.map_err(|e| format!("is not a legal position ({e}): {}", record.to_fen()))?;
            for mv in legal_moves(&board).iter() {
                let next = board.play(mv).ok_or("has an illegal move in its list of legal moves")?;
                let next = Record::from_position(&next, 0, RESULT_UNKNOWN, 0, 0)?;
                self.next.entry(seen_by_the_network(&next)).or_default().push(self.continued.len());
            }
            self.continued.push(false);
        }
        self.examples += 1;
        Ok(())
    }

    /// Compares a training example. A position leaves the lists when it is
    /// found, so that no validation example is counted twice.
    pub fn training_example(&mut self, record: &Record) {
        let key = seen_by_the_network(record);
        self.repeated += self.waiting.remove(&key).unwrap_or(0);
        for number in self.next.remove(&key).unwrap_or_default() {
            self.continued[number] = true;
        }
    }

    pub fn result(&self) -> Overlap {
        Overlap {
            examples: self.examples,
            repeated: self.repeated,
            looked_at: self.continued.len() as u64,
            continued: self.continued.iter().filter(|found| **found).count() as u64,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artificial::make_examples;
    use crate::network::{Inputs, THEM, US};
    use tal_core::position::Position;
    use tal_data::mirror::mirror;

    /// Records of positions. The move counter and the score are different
    /// every time, because the network does not see them.
    fn records(fens: &[&str]) -> Vec<Record> {
        let record = |(i, fen): (usize, &&str)| {
            let pos = Position::from_fen(fen).unwrap();
            let mut record = Record::from_position(&pos, i as i32, RESULT_UNKNOWN, 0, 1).unwrap();
            record.fullmove = 7 + i as u16;
            record
        };
        fens.iter().enumerate().map(record).collect()
    }

    fn compare(train: &[&str], validation: &[&str]) -> Overlap {
        let mut comparison = Comparison::new(validation.len() as u64);
        for record in records(validation) {
            comparison.validation_example(&record).unwrap();
        }
        for record in records(train) {
            comparison.training_example(&record);
        }
        comparison.result()
    }

    #[test]
    fn the_network_gets_the_same_inputs_for_a_mirror_image() {
        let sorted = |record: &Record| {
            let inputs = Inputs::from_record(record);
            [US, THEM].map(|half| {
                let mut on = inputs.seen_by(half).to_vec();
                on.sort_unstable();
                on
            })
        };
        let mut black = 0;
        make_examples(2000, 5, |original| {
            assert_eq!(sorted(&mirror(original)), sorted(original), "{}", original.to_fen());
            black += u32::from(original.black_to_move);
            Ok(())
        })
        .unwrap();
        assert!((500..1500).contains(&black), "{black} of 2000 with Black to move");
    }

    #[test]
    fn positions_in_both_parts_are_counted() {
        let [a, b, c, mirrored_a] = [
            "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1",
            "4k3/8/8/8/8/8/3P4/4K3 w - - 0 1",
            // The first one with Black to move is another position.
            "4k3/8/8/8/8/8/4P3/4K3 b - - 0 1",
            "4k3/4p3/8/8/8/8/8/4K3 b - - 0 1",
        ];
        let repeated = |train: &[&str], validation: &[&str]| {
            let found = compare(train, validation);
            assert_eq!(found.examples, validation.len() as u64);
            found.repeated
        };
        assert_eq!(repeated(&[a, b], &[c]), 0);
        assert_eq!(repeated(&[a, b], &[a, c]), 1);
        assert_eq!(repeated(&[a, a, a], &[a, c]), 1, "one example, however often it was trained on");
        assert_eq!(repeated(&[a, b], &[a, a, b, c, a]), 4, "every validation example counts");
        assert_eq!(repeated(&[b, mirrored_a], &[a, c]), 1, "the network sees no difference");
        assert_eq!(repeated(&[a], &[mirrored_a, a, c]), 2);
    }

    #[test]
    fn positions_one_move_later_are_found() {
        // The start of a game, position by position: 1. e4 e5 2. Nf3 Nc6.
        let game = [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1",
            "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq e6 0 2",
            "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2",
            "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3",
        ];
        let found = |train: &[usize], validation: &[usize]| {
            let pick = |numbers: &[usize]| -> Vec<&str> { numbers.iter().map(|i| game[*i]).collect() };
            let overlap = compare(&pick(train), &pick(validation));
            assert_eq!(overlap.looked_at, validation.len() as u64);
            overlap.continued
        };
        assert_eq!(found(&[1], &[0]), 1);
        assert_eq!(found(&[1, 3], &[0, 2, 4]), 2);
        assert_eq!(found(&[1, 1, 1], &[0]), 1, "one example, however often it was trained on");
        assert_eq!(found(&[1], &[0, 0, 3]), 2, "every validation example counts");
        assert_eq!(found(&[2, 4], &[0]), 0, "two moves later, and four");
        assert_eq!(found(&[0], &[0]), 0, "the same position is counted elsewhere");
        // Going back is not tried. The moves that lead to a position are much
        // harder to find than those that lead on from it.
        assert_eq!(found(&[0], &[1]), 0, "one move earlier");
        // A capture and a promotion are moves too, here both at once. The same
        // goes for the mirror image of what comes after them.
        for after in ["1N2k3/8/8/8/8/8/8/4K3 b - - 0 1", "4k3/8/8/8/8/8/8/1n2K3 w - - 0 1"] {
            assert_eq!(compare(&[after], &["1r2k3/P7/8/8/8/8/8/4K3 w - - 0 1"]).continued, 1);
        }
    }

    #[test]
    fn large_validation_parts_are_sampled_evenly() {
        // White has played e4 in one position out of three. With 25,000
        // examples, every third one is looked at.
        let [start, e4] = ["rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1", "4k3/8/8/8/4P3/8/8/4K3 b - - 0 1"];
        let [start, quiet] = [records(&[start])[0], records(&[e4])[0]];
        let next = records(&["rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b - - 0 1"])[0];
        let count = |examples: u64, is_start: &dyn Fn(u64) -> bool| {
            let mut comparison = Comparison::new(examples);
            for i in 0..examples {
                let record = if is_start(i) { &start } else { &quiet };
                comparison.validation_example(record).unwrap();
            }
            comparison.training_example(&next);
            let found = comparison.result();
            assert_eq!(found.examples, examples);
            (found.looked_at, found.continued)
        };
        assert_eq!(count(1, &|_| true), (1, 1));
        assert_eq!(count(SAMPLE, &|i| i < 100), (10_000, 100), "small enough to look at all");
        assert_eq!(count(25_000, &|i| i % 3 == 0), (8_334, 8_334));
        assert_eq!(count(25_000, &|i| i % 3 == 1), (8_334, 0));
        assert_eq!(count(25_000, &|i| i >= 12_500), (8_334, 4_167), "spread over the whole part");
    }

    #[test]
    fn an_impossible_position_is_an_error() {
        // White to move, although Black is in check.
        let mut record = records(&["4k3/8/8/8/8/8/4R3/4K3 b - - 0 1"])[0];
        record.black_to_move = false;
        let error = Comparison::new(1).validation_example(&record).unwrap_err();
        assert!(error.contains("not a legal position"), "{error}");
    }
}
