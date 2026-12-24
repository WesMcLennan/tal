//! One training step: a batch of examples goes in, slightly better weights
//! come out.
//!
//! Changing the weights after every single example would be jumpy, because
//! one position says little. So the slopes are averaged over a **batch**, by
//! default 16,384 examples, and the weights change once per batch.

use tal_data::record::Record;
use tal_data::rng::Rng;

use crate::data::RawRecord;
use crate::network::{target, Inputs, Params};
use crate::optimizer::AdamW;
use crate::parallel::in_order;

/// A batch is cut into pieces of this many examples, which free threads pick
/// up one after another (see `parallel`). The cut depends only on the batch
/// size, never on the number of threads: that is what makes the result
/// independent of the number of threads.
pub const PIECE: usize = 256;

/// Every piece needs its own copy of the gradient (395 kilobytes). For a very
/// large batch the pieces get bigger instead of more numerous, so that this
/// never takes much memory.
pub const MOST_PIECES: usize = 64;

/// The ranges the starting weights are drawn from.
///
/// They must be random: if all 128 running totals started out the same, they
/// would get the same slopes forever and stay copies of each other. Three
/// more things matter:
///
/// * `W1` must start small. In test runs, training moved these weights by
///   only about 0.05 from where they started. A random start of 0.1 is never
///   cleaned out by that and stays in the finished network as noise.
/// * `b1` starts a little above zero, because a total below 0 is clipped, has
///   slope zero and cannot move.
/// * `W2` starts fairly large. Then the totals can stay small, and rounding
///   `W2` for the engine, the coarsest rounding there is, costs less.
///
/// The exact numbers were chosen by validation loss, as the design asks, on
/// artificial data (Tal's own shallow search as the teacher, several seeds
/// each). Compared with a first guess of 0.1, 0..0.5 and 0.1 the loss was
/// about 6% lower, and the error made by rounding about half as large. Nearby
/// values did equally well, so there is nothing magic about these.
pub const START_W1: (f64, f64) = (-0.035, 0.035);
pub const START_B1: (f64, f64) = (0.0, 0.1);
pub const START_W2: (f64, f64) = (-0.5, 0.5);

/// Random weights for a network that has not been trained yet. `b2` starts at
/// 0. All the numbers come from `rng`.
pub fn starting_weights<const H: usize>(rng: &mut Rng) -> Params<f32, H> {
    let mut weights = Params::zeros();
    let [w1, b1, w2, _] = weights.sections_mut();
    for (group, (low, high)) in [(w1, START_W1), (b1, START_B1), (w2, START_W2)] {
        for x in group {
            *x = rng.range_f64(low, high) as f32;
        }
    }
    weights
}

/// The weights being trained, and everything needed to improve them.
pub struct Trainer<const H: usize> {
    pub weights: Params<f32, H>,
    pub optimizer: AdamW<H>,
    piece_size: usize,
    /// One gradient for each piece of the batch.
    gradients: Vec<Params<f32, H>>,
}

impl<const H: usize> Trainer<H> {
    /// `batch` is the largest batch that `step` will be given.
    pub fn new(weights: Params<f32, H>, optimizer: AdamW<H>, batch: usize) -> Trainer<H> {
        let piece_size = PIECE.max(batch.div_ceil(MOST_PIECES));
        let gradients = vec![Params::zeros(); batch.div_ceil(piece_size)];
        Trainer { weights, optimizer, piece_size, gradients }
    }

    /// Shows the network one batch and changes every weight once. Returns the
    /// sum of the losses, measured before the change.
    ///
    /// `rate`, `decay` and `lambda` are the learning rate, the weight decay
    /// and the mix of score and result (`network::target`).
    pub fn step(
        &mut self,
        batch: &[RawRecord],
        lambda: f64,
        rate: f64,
        decay: f64,
        threads: usize,
    ) -> Result<f64, String> {
        let pieces = batch.len().div_ceil(self.piece_size);
        assert!((1..=self.gradients.len()).contains(&pieces), "a batch of {} examples", batch.len());

        // Every piece: add up the slopes of its examples.
        let weights = &self.weights;
        let work: Vec<_> = self.gradients.iter_mut().zip(batch.chunks(self.piece_size)).collect();
        let losses = in_order(threads, work, |(gradient, examples)| {
            gradient.clear();
            let mut loss = 0.0;
            for raw in examples {
                let record = Record::from_bytes(raw)?;
                loss += weights.add_gradient(&Inputs::from_record(&record), target(&record, lambda), gradient);
            }
            Ok::<f64, String>(loss)
        });
        let mut loss = 0.0;
        for piece in losses {
            loss += piece.map_err(|e| format!("a training example is damaged: {e}"))?;
        }
        if !loss.is_finite() {
            return Err("the loss is no longer a normal number, so the training has gone wrong".to_string());
        }

        // Add the pieces together, always in the same order, and divide by
        // the number of examples to get the average.
        let (total, others) = self.gradients[..pieces].split_at_mut(1);
        for gradient in others {
            total[0].add(gradient);
        }
        total[0].scale(1.0 / batch.len() as f32);
        self.optimizer.step(&mut self.weights, &total[0], rate, decay);
        Ok(loss)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artificial::make_examples;
    use tal_core::position::Position;
    use tal_data::record::RESULT_UNKNOWN;

    fn artificial(count: u64, seed: u64) -> Vec<RawRecord> {
        let mut raw = Vec::new();
        make_examples(count, seed, |record| {
            raw.push(record.to_bytes());
            Ok(())
        })
        .unwrap();
        raw
    }

    fn new_trainer(seed: u64, batch: usize) -> Trainer<128> {
        Trainer::new(starting_weights(&mut Rng::new(seed)), AdamW::new(), batch)
    }

    #[test]
    fn starting_weights_are_small_random_and_repeatable() {
        let weights: Params<f32, 128> = starting_weights(&mut Rng::new(1));
        assert_eq!(weights, starting_weights(&mut Rng::new(1)));
        assert_ne!(weights, starting_weights(&mut Rng::new(2)));
        assert_eq!(weights.b2, 0.0);
        for (section, (low, high)) in [START_W1, START_B1, START_W2].into_iter().enumerate() {
            let list = weights.sections()[section];
            assert!(list.iter().all(|x| (low..=high).contains(&f64::from(*x))));
            // Spread over the whole range, not all in one place.
            let average = list.iter().map(|x| f64::from(*x)).sum::<f64>() / list.len() as f64;
            assert!((average - (low + high) / 2.0).abs() < 0.1 * (high - low), "section {section}: {average}");
            assert!(list.iter().any(|x| f64::from(*x) < low + 0.1 * (high - low)));
            assert!(list.iter().any(|x| f64::from(*x) > high - 0.1 * (high - low)));
        }
    }

    /// Test 8 of the design document. A handful of examples can simply be
    /// memorised, so a trainer that works must get their loss down to almost
    /// nothing. The scores are arbitrary, and two of the examples are the
    /// same board with the other side to move and the same score, which only
    /// works if the side to move is handled properly.
    #[test]
    fn a_handful_of_examples_can_be_memorised() {
        let examples = [
            ("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1", 700),
            ("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w - - 0 1", 250),
            ("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R b - - 0 1", 250),
            ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", -600),
            ("4k3/8/8/8/8/8/8/3QK3 b - - 0 1", 1000),
            ("4k3/8/8/8/8/8/8/3QK3 w - - 0 1", -1000),
            ("r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w - - 2 3", 0),
            ("6k1/5ppp/8/8/8/8/r4PPP/1R4K1 b - - 0 30", 90),
        ];
        let batch: Vec<RawRecord> = examples
            .iter()
            .map(|(fen, score)| {
                let pos = Position::from_fen(fen).unwrap();
                Record::from_position(&pos, *score, RESULT_UNKNOWN, 0, 0).unwrap().to_bytes()
            })
            .collect();
        let mut trainer = new_trainer(1, batch.len());
        let average = |sum: f64| sum / batch.len() as f64;
        let before = average(trainer.step(&batch, 1.0, 0.001, 0.0, 1).unwrap());
        for _ in 0..600 {
            trainer.step(&batch, 1.0, 0.001, 0.0, 1).unwrap();
        }
        let after = average(trainer.step(&batch, 1.0, 0.001, 0.0, 1).unwrap());
        assert!(before > 0.05, "the examples were already known: {before}");
        assert!(after < 1e-7, "the loss only fell from {before} to {after}");

        // And the answers are the scores that were asked for.
        for ((fen, score), raw) in examples.iter().zip(&batch) {
            let inputs = Inputs::from_record(&Record::from_bytes(raw).unwrap());
            let answer = trainer.weights.centipawns(&inputs);
            assert!((answer - f64::from(*score)).abs() < 2.0, "{fen}: {answer} instead of {score}");
        }
    }

    #[test]
    fn the_number_of_threads_changes_nothing() {
        let examples = artificial(3000, 4);
        let run = |threads| {
            let mut trainer = new_trainer(2, 1000);
            let losses: Vec<f64> = examples
                .chunks(1000)
                .map(|batch| trainer.step(batch, 1.0, 0.001, 0.01, threads).unwrap())
                .collect();
            (losses, trainer.weights, trainer.optimizer)
        };
        let one = run(1);
        assert!(one == run(2), "2 threads gave another result than 1");
        assert!(one == run(3), "3 threads gave another result than 1");
        assert!(one == run(3), "3 threads gave another result the second time");
    }

    #[test]
    fn a_step_is_the_optimiser_applied_to_the_average_slopes() {
        // The same step done the slow way: one example after another, with no
        // pieces and no threads. Rounding differs, so compare closely but not
        // exactly. 700 examples are more than two pieces, and fewer than the
        // largest batch allowed.
        let examples = artificial(700, 5);
        let mut trainer = new_trainer(3, 1000);
        let mut weights = trainer.weights.clone();
        let mut gradient = Params::zeros();
        let mut loss = 0.0;
        for raw in &examples {
            let record = Record::from_bytes(raw).unwrap();
            loss += weights.add_gradient(&Inputs::from_record(&record), target(&record, 1.0), &mut gradient);
        }
        gradient.scale(1.0 / 700.0);
        AdamW::new().step(&mut weights, &gradient, 0.001, 0.01);

        let from_step = trainer.step(&examples, 1.0, 0.001, 0.01, 2).unwrap();
        assert!((from_step - loss).abs() < 1e-9 * loss);
        // The optimiser's first notes are a tenth of the average slopes.
        for (ours, slow) in trainer.optimizer.average.sections().into_iter().zip(gradient.sections()) {
            for (a, b) in ours.iter().zip(slow) {
                assert!((a - 0.1 * b).abs() < 1e-8, "{a} against a tenth of {b}");
            }
        }
        let mut moved = 0;
        for (ours, slow) in trainer.weights.sections().into_iter().zip(weights.sections()) {
            for (a, b) in ours.iter().zip(slow) {
                // Where a slope is almost zero, rounding can decide its sign,
                // and with it the direction of the very first step.
                moved += usize::from((a - b).abs() > 1e-5);
            }
        }
        assert!(moved < 50, "{moved} weights differ");
    }

    #[test]
    fn very_large_batches_get_bigger_pieces_not_more() {
        let pieces = |batch| {
            let trainer = new_trainer(1, batch);
            (trainer.piece_size, trainer.gradients.len())
        };
        assert_eq!(pieces(1), (256, 1));
        assert_eq!(pieces(256), (256, 1));
        assert_eq!(pieces(257), (256, 2));
        assert_eq!(pieces(16_384), (256, 64));
        assert_eq!(pieces(1_000_000), (15_625, 64));
    }

    #[test]
    fn damaged_examples_and_broken_weights_stop_the_step() {
        let mut examples = artificial(10, 6);
        let mut trainer = new_trainer(1, 10);
        trainer.weights.b2 = f32::NAN;
        assert!(trainer.step(&examples, 1.0, 0.001, 0.01, 1).unwrap_err().contains("no longer a normal number"));

        let mut trainer = new_trainer(1, 10);
        examples[7][26] = 99;
        assert!(trainer.step(&examples, 1.0, 0.001, 0.01, 1).unwrap_err().contains("damaged"));
    }
}
