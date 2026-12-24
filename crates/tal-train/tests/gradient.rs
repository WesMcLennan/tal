//! Test 7 of the design document: are the trainer's slopes right?
//!
//! The trainer works out, for every weight, how fast the loss goes up when
//! that weight goes up. That slope can also simply be measured: nudge the
//! weight up a tiny bit and work out the loss, nudge it down and work out the
//! loss again, and divide the difference by the distance between the two.
//! Measuring is far too slow for training, but it cannot get the maths wrong.
//!
//! For the measuring, this file has its own copy of the formulas in sections
//! 3.3 and 6.1 of the design (`plain_answer` and `plain_loss`), written as
//! plainly as possible. It shares nothing with the trainer except the
//! engine's input numbering. So a mistake in the trainer's forward pass, for
//! example mixing up "us" and "them", is caught as well as one in its
//! backward pass.

use tal_core::nnue::feature_index;
use tal_core::position::Position;
use tal_core::types::{Color, PieceType};
use tal_data::record::{Record, RESULT_DRAW, RESULT_LOSS, RESULT_UNKNOWN, RESULT_WIN};
use tal_data::rng::Rng;
use tal_train::network::{target, Inputs, Params, THEM, US};

/// The small network has 16 running totals instead of 128.
const H: usize = 16;
type Net = Params<f64, H>;

/// Mixes score and game result, so that both are part of the test.
const LAMBDA: f64 = 0.7;

const SECTIONS: [&str; 4] = ["W1", "b1", "W2", "b2"];

/// A training example as the plain formulas want it: the inputs that are on
/// in each view, and the target.
struct Example {
    record: Record,
    us: Vec<usize>,
    them: Vec<usize>,
    target: f64,
}

fn examples() -> Vec<Example> {
    let list = [
        ("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1", 30, RESULT_UNKNOWN),
        ("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R b - - 0 17", -250, RESULT_WIN),
        ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 60", 400, RESULT_LOSS),
        ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 b - - 0 60", -90, RESULT_DRAW),
        ("4k3/8/8/8/8/8/8/3QK3 b - - 0 99", -1200, RESULT_UNKNOWN),
        ("r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w - - 2 3", 45, RESULT_DRAW),
        ("2kr3r/ppp2ppp/2n5/2b1p3/6b1/2NP1N2/PPP1BPPP/R1B2RK1 b - - 0 11", 160, RESULT_WIN),
        ("6k1/5ppp/8/8/8/8/r4PPP/1R4K1 w - - 0 30", 2000, RESULT_WIN),
    ];
    list.into_iter()
        .map(|(fen, score, result)| {
            let pos = Position::from_fen(fen).unwrap();
            let us = pos.side_to_move();
            let mut example = Example {
                record: Record::from_position(&pos, score, result, 0, 0).unwrap(),
                us: Vec::new(),
                them: Vec::new(),
                target: 0.0,
            };
            for sq in 0..64u8 {
                if let Some((color, pt)) = pos.piece_on(sq) {
                    example.us.push(feature_index(us, color, pt, sq));
                    example.them.push(feature_index(us.flip(), color, pt, sq));
                }
            }
            let from_score = 1.0 / (1.0 + (-f64::from(score) / 400.0).exp());
            let lambda = if result == RESULT_UNKNOWN { 1.0 } else { LAMBDA };
            example.target = lambda * from_score + (1.0 - lambda) * f64::from(result) / 2.0;
            example
        })
        .collect()
}

/// A network with arbitrary weights, chosen so that plenty of running totals
/// land below 0, between 0 and 1, and above 1.
fn random_network<const N: usize>(seed: u64) -> Params<f64, N> {
    let mut rng = Rng::new(seed);
    let mut net = Params::<f64, N>::zeros();
    for row in net.w1.iter_mut() {
        for x in row.iter_mut() {
            *x = rng.range_f64(-0.25, 0.25);
        }
    }
    for x in net.b1.iter_mut() {
        *x = rng.range_f64(-0.6, 1.6);
    }
    for half in net.w2.iter_mut() {
        for x in half.iter_mut() {
            *x = rng.range_f64(-1.0, 1.0) * 4.0 / (N as f64).sqrt();
        }
    }
    net.b2 = rng.range_f64(-0.2, 0.2);
    net
}

/// Running total number `i`, seen from one side.
fn plain_total(net: &Net, inputs_on: &[usize], i: usize) -> f64 {
    let mut total = net.b1[i];
    for f in inputs_on {
        total += net.w1[*f][i];
    }
    total
}

/// Design 3.3, word for word.
fn plain_answer(net: &Net, example: &Example) -> f64 {
    let mut out = net.b2;
    for i in 0..H {
        let a = plain_total(net, &example.us, i).max(0.0).min(1.0);
        out += net.w2[0][i] * a * a;
        let a = plain_total(net, &example.them, i).max(0.0).min(1.0);
        out += net.w2[1][i] * a * a;
    }
    out
}

/// Design 6.1: the squared miss, averaged over the batch.
fn plain_loss(net: &Net, batch: &[Example]) -> f64 {
    let sum: f64 = batch
        .iter()
        .map(|example| {
            let p = 1.0 / (1.0 + (-plain_answer(net, example)).exp());
            (p - example.target) * (p - example.target)
        })
        .sum();
    sum / batch.len() as f64
}

/// Measures the slope of the loss for every weight by nudging it.
fn measured_slopes(net: &Net, batch: &[Example]) -> Net {
    const NUDGE: f64 = 1e-5;
    let mut net = net.clone();
    let mut slopes = Net::zeros();
    for section in 0..SECTIONS.len() {
        for k in 0..net.sections()[section].len() {
            let before = net.sections()[section][k];
            net.sections_mut()[section][k] = before + NUDGE;
            let higher = plain_loss(&net, batch);
            net.sections_mut()[section][k] = before - NUDGE;
            let lower = plain_loss(&net, batch);
            net.sections_mut()[section][k] = before;
            slopes.sections_mut()[section][k] = (higher - lower) / (2.0 * NUDGE);
        }
    }
    slopes
}

/// The trainer's own slopes, averaged over the batch.
fn trainer_slopes(net: &Net, batch: &[Example]) -> Net {
    let mut gradient = Net::zeros();
    for example in batch {
        let inputs = Inputs::from_record(&example.record);
        net.add_gradient(&inputs, target(&example.record, LAMBDA), &mut gradient);
    }
    gradient.scale(1.0 / batch.len() as f64);
    gradient
}

/// The first weight whose two slopes disagree, if there is one.
fn first_difference(a: &Net, b: &Net) -> Option<String> {
    for (name, (a, b)) in SECTIONS.iter().zip(a.sections().into_iter().zip(b.sections())) {
        for (k, (x, y)) in a.iter().zip(b).enumerate() {
            // Measuring has its own small error, far below this limit. The
            // slopes that matter are around 0.0001 to 0.1.
            if (x - y).abs() > 1e-9 + 1e-6 * x.abs().max(y.abs()) {
                return Some(format!("{name}[{k}]: {x} against {y}"));
            }
        }
    }
    None
}

/// The network and batch used below, after making sure they put the code
/// through every case: totals below, inside and above the 0..1 range, and
/// none so close to an edge that a nudge would push it across.
fn test_case() -> (Net, Vec<Example>) {
    let net = random_network::<H>(5);
    let batch = examples();
    let (mut below, mut inside, mut above) = (0, 0, 0);
    for example in &batch {
        for view in [&example.us, &example.them] {
            for i in 0..H {
                let total = plain_total(&net, view, i);
                assert!(total.abs() > 1e-4 && (total - 1.0).abs() > 1e-4, "too close to an edge: {total}");
                if total < 0.0 {
                    below += 1;
                } else if total < 1.0 {
                    inside += 1;
                } else {
                    above += 1;
                }
            }
        }
    }
    assert!(below > 30 && inside > 80 && above > 30, "{below} below, {inside} inside, {above} above");
    (net, batch)
}

#[test]
fn the_slopes_match_slopes_measured_by_nudging_every_weight() {
    let (net, batch) = test_case();
    let ours = trainer_slopes(&net, &batch);
    let measured = measured_slopes(&net, &batch);
    if let Some(difference) = first_difference(&ours, &measured) {
        panic!("trainer against measurement, {difference}");
    }

    // The comparison would be worthless if most slopes were zero. Count the
    // ones that are clearly not.
    let clear = |section: usize| ours.sections()[section].iter().filter(|x| x.abs() > 1e-5).count();
    assert!(clear(0) > 500, "only {} clear slopes in W1", clear(0));
    assert!(clear(1) >= 12, "only {} clear slopes in b1", clear(1));
    assert!(clear(2) >= 24, "only {} clear slopes in W2", clear(2));
    assert_eq!(clear(3), 1, "the slope of b2 is almost zero");
}

#[test]
fn the_trainer_s_loss_is_the_loss_in_the_design() {
    let (net, batch) = test_case();
    let mut unused = Net::zeros();
    let mut sum = 0.0;
    for example in &batch {
        let inputs = Inputs::from_record(&example.record);
        assert!((net.forward(&inputs).out - plain_answer(&net, example)).abs() < 1e-12);
        assert!((target(&example.record, LAMBDA) - example.target).abs() < 1e-14);
        sum += net.add_gradient(&inputs, target(&example.record, LAMBDA), &mut unused);
    }
    assert!((sum / batch.len() as f64 - plain_loss(&net, &batch)).abs() < 1e-14);
}

/// Mistakes that are easy to make in the backward pass.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mistake {
    None,
    /// Leaving out the 2 in "the slope of miss * miss is 2 * miss".
    LossSlopeWithoutTheTwo,
    /// Leaving out the 2 in "the slope of a * a is 2 * a".
    SquareSlopeWithoutTheTwo,
    /// Leaving out p * (1 - p).
    NoSigmoidSlope,
    /// Treating a total above 1 as if it could still move.
    SlopeAboveOne,
    /// Treating a total below 0 as if it could still move.
    SlopeBelowZero,
    /// Reading the output weights of the other half.
    OutputWeightsSwapped,
    /// Storing the output weights' slopes in the other half.
    OutputSlopesSwapped,
    /// Giving the rows of "us" the slopes of "them" and the other way round.
    RowsSwapped,
    /// Forgetting "them" when adding up the slopes of the starting values.
    StartOnlyFromUs,
}

/// The backward pass written a second time, as plainly as possible (design
/// 6.2), with one mistake built in on request.
fn plain_gradient(net: &Net, batch: &[Example], mistake: Mistake) -> Net {
    let mut gradient = Net::zeros();
    let share = 1.0 / batch.len() as f64;
    for example in batch {
        let p = 1.0 / (1.0 + (-plain_answer(net, example)).exp());
        let two = if mistake == Mistake::LossSlopeWithoutTheTwo { 1.0 } else { 2.0 };
        let sigmoid_slope = if mistake == Mistake::NoSigmoidSlope { 1.0 } else { p * (1.0 - p) };
        let d_out = two * (p - example.target) * sigmoid_slope * share;
        gradient.b2 += d_out;
        for (half, view) in [&example.us, &example.them].into_iter().enumerate() {
            let other = 1 - half;
            for i in 0..H {
                let total = plain_total(net, view, i);
                let a = total.max(0.0).min(1.0);
                let store = if mistake == Mistake::OutputSlopesSwapped { other } else { half };
                gradient.w2[store][i] += d_out * a * a;

                let two = if mistake == Mistake::SquareSlopeWithoutTheTwo { 1.0 } else { 2.0 };
                let slope = if total >= 1.0 {
                    if mistake == Mistake::SlopeAboveOne { two } else { 0.0 }
                } else if total <= 0.0 {
                    if mistake == Mistake::SlopeBelowZero { two * total } else { 0.0 }
                } else {
                    two * total
                };
                let read = if mistake == Mistake::OutputWeightsSwapped { other } else { half };
                let d_acc = d_out * net.w2[read][i] * slope;
                if half == 0 || mistake != Mistake::StartOnlyFromUs {
                    gradient.b1[i] += d_acc;
                }
                let rows = match (mistake, half) {
                    (Mistake::RowsSwapped, 0) => &example.them,
                    (Mistake::RowsSwapped, _) => &example.us,
                    _ => view,
                };
                for f in rows {
                    gradient.w1[*f][i] += d_acc;
                }
            }
        }
    }
    gradient
}

#[test]
fn the_comparison_catches_every_typical_mistake() {
    // A test that cannot fail proves nothing. Here the comparison used above
    // is shown gradients with a known mistake in them, and must object to
    // every single one.
    let (net, batch) = test_case();
    let measured = measured_slopes(&net, &batch);
    assert_eq!(first_difference(&plain_gradient(&net, &batch, Mistake::None), &measured), None);
    for mistake in [
        Mistake::LossSlopeWithoutTheTwo,
        Mistake::SquareSlopeWithoutTheTwo,
        Mistake::NoSigmoidSlope,
        Mistake::SlopeAboveOne,
        Mistake::SlopeBelowZero,
        Mistake::OutputWeightsSwapped,
        Mistake::OutputSlopesSwapped,
        Mistake::RowsSwapped,
        Mistake::StartOnlyFromUs,
    ] {
        let wrong = plain_gradient(&net, &batch, mistake);
        assert!(first_difference(&wrong, &measured).is_some(), "{mistake:?} went unnoticed");
    }

    // Also: one wrong slope in any of the four groups, with all the others
    // right.
    for section in 0..SECTIONS.len() {
        let mut wrong = trainer_slopes(&net, &batch);
        let slopes = &mut wrong.sections_mut()[section];
        let biggest = (0..slopes.len()).max_by(|a, b| slopes[*a].abs().total_cmp(&slopes[*b].abs())).unwrap();
        slopes[biggest] *= 1.001;
        let difference = first_difference(&wrong, &measured).expect("a wrong slope went unnoticed");
        assert!(difference.starts_with(SECTIONS[section]), "{difference}");
    }
}

#[test]
fn a_total_exactly_on_the_edge_counts_as_clipped() {
    // The design says the slope is 0 unless 0 < total < 1. No rows are used
    // here: the starting values alone put the totals exactly on the edges.
    let mut net = Net::zeros();
    net.b1[0] = 0.0;
    net.b1[1] = 1.0;
    net.b1[2] = 1.0 - 1e-9;
    net.b1[3] = 1e-9;
    net.w2 = [[1.0; H]; 2];
    let batch = examples();
    let inputs = Inputs::from_record(&batch[0].record);
    let mut gradient = Net::zeros();
    net.add_gradient(&inputs, 0.0, &mut gradient);
    assert_eq!(gradient.b1[0], 0.0);
    assert_eq!(gradient.b1[1], 0.0);
    // Just inside the upper edge the slope is there in full: 2 * a, with a
    // almost 1, for both halves together 4 times the slope of the output.
    assert!((gradient.b1[2] / gradient.b2 - 4.0).abs() < 1e-8);
    // Just inside the lower edge a is almost 0, so the slope is tiny, but
    // not zero.
    assert!(gradient.b1[3] != 0.0 && (gradient.b1[3] / gradient.b2).abs() < 1e-8);
}

#[test]
fn the_32_bit_version_used_for_training_agrees_with_the_64_bit_one() {
    // Same code, but compiled for other decimals and the full 128 totals.
    let exact = random_network::<128>(9);
    let mut short = Params::<f32, 128>::zeros();
    for (short, exact) in short.sections_mut().into_iter().zip(exact.sections()) {
        for (s, e) in short.iter_mut().zip(exact) {
            *s = *e as f32;
        }
    }
    let mut exact_gradient = Params::<f64, 128>::zeros();
    let mut short_gradient = Params::<f32, 128>::zeros();
    for example in examples() {
        let inputs = Inputs::from_record(&example.record);
        let a = exact.add_gradient(&inputs, example.target, &mut exact_gradient);
        let b = short.add_gradient(&inputs, example.target, &mut short_gradient);
        assert!((a - b).abs() < 1e-6, "loss {a} against {b}");
        assert!((exact.centipawns(&inputs) - short.centipawns(&inputs)).abs() < 0.01);
    }
    let mut compared = 0;
    for (name, (exact, short)) in
        SECTIONS.iter().zip(exact_gradient.sections().into_iter().zip(short_gradient.sections()))
    {
        for (k, (e, s)) in exact.iter().zip(short).enumerate() {
            assert!((e - f64::from(*s)).abs() < 1e-6 + 1e-4 * e.abs(), "{name}[{k}]: {e} against {s}");
            compared += usize::from(e.abs() > 1e-4);
        }
    }
    assert!(compared > 5_000, "only {compared} slopes were big enough to compare");
}

#[test]
fn a_mirrored_position_gives_the_same_slopes() {
    // The same position with the colours swapped and the board flipped, other
    // side to move. The network must not notice any difference.
    let net = random_network::<H>(5);
    let a = Position::from_fen("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1").unwrap();
    let b = Position::from_fen("8/4p1p1/8/1r3P1K/kp5R/3P4/2P5/8 b - - 0 1").unwrap();
    assert_eq!((a.side_to_move(), b.side_to_move()), (Color::White, Color::Black));
    assert_eq!(a.pieces(Color::White, PieceType::Pawn).count_ones(), 3);
    let gradient = |pos: &Position| {
        let record = Record::from_position(pos, 100, RESULT_UNKNOWN, 0, 0).unwrap();
        let inputs = Inputs::from_record(&record);
        let mut gradient = Net::zeros();
        net.add_gradient(&inputs, target(&record, 1.0), &mut gradient);
        (inputs.seen_by(US).len(), inputs.seen_by(THEM).len(), gradient)
    };
    let ((n, m, from_a), (n2, m2, from_b)) = (gradient(&a), gradient(&b));
    assert_eq!((n, m, n2, m2), (10, 10, 10, 10));
    // The pieces are listed in another order, so allow for rounding.
    assert_eq!(first_difference(&from_a, &from_b), None);
}
