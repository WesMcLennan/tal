//! The neural network, made fast enough to play with.
//!
//! `nnue.rs` scores a position the slow and obvious way. For every piece on
//! the board it adds one row of 128 numbers to the running totals, once as
//! White sees the board and once as Black sees it, and then turns the totals
//! into a score. That is easy to check, but a full board costs 64 rows of
//! adding every time, and the search asks for millions of scores a second.
//!
//! `NetEval` gives exactly the same scores for much less work. It remembers
//! some of the positions it scored before, together with their running totals.
//! The next position the search asks about is usually only a move or two away
//! from one of them, so only a few squares differ. `NetEval` finds those
//! squares, takes away the rows of the pieces that used to stand there, adds
//! the rows of the pieces that stand there now, and leaves everything else as
//! it was.
//!
//! This is the "efficiently updatable" in the name NNUE, an idea published by
//! Yu Nasu in 2018 for shogi, a relative of chess.
//!
//! **Which positions does it remember?** The memory has 16 places, and the
//! move number of a position says which place is its own. A newly scored
//! position goes there and pushes out the one that was there before. A search
//! plays a move, looks at what can follow, takes the move back and tries the
//! next one. So for a new position two places are worth a look:
//!
//! - the place before its own. That often holds the position it came from,
//!   which is one move away.
//! - its own place. That often holds a "sister": the position after another
//!   move from the same starting point, which is two moves away.
//!
//! Many engines keep the totals of every position on the line that is being
//! searched, and let the search tell them where in the line it is. Here the
//! move number does that job.
//!
//! Nothing depends on this guess being right. The remembered positions may
//! come from different games: which squares differ is always looked up, never
//! assumed. If so much changed that starting again is cheaper, `NetEval`
//! starts again. So the search needs to know nothing about any of this: it
//! asks for a score and gets the right one.
//!
//! The rule that matters most: **every score must equal
//! `Network::evaluate`, always.** The tests compare the two on long random
//! games, on unrelated positions, and inside real searches.

use crate::bitboard::{pop_lsb, Bitboard};
use crate::eval::Evaluator;
use crate::nnue::{add_row, feature_index, sub_row, Network, EVAL_LIMIT, HIDDEN, QA, QB, SCALE};
use crate::position::Position;
use crate::types::{Color, PieceType};

/// If no output weight is bigger than this (in either direction), the
/// arithmetic in `quick_sum` cannot overflow. If even one is, every score has
/// to go through `careful_sum`, which is slower.
///
/// Every network Tal's trainer writes is well inside: the trainer keeps these
/// weights between -1.98 and 1.98, and 1.98 x `QB` rounds to 127.
const SMALL_WEIGHT: i32 = 128;

// The proof that `quick_sum` cannot overflow, checked by the compiler. If
// someone later changes the size of the network and the numbers no longer
// fit, the program will not build.
//
// Step 1: a clipped total times a weight must fit in 16 bits.
//         255 x 128 = 32,640, and the limit is 32,767.
const _: () = assert!(QA * SMALL_WEIGHT <= i16::MAX as i32);
// Step 2: that, times the clipped total again, added up over both halves,
//         must fit in 32 bits. Every term can be this big and have the same
//         sign, so this is the true worst case, in any order of adding.
//         255 x 255 x 128 x 256 = 2,130,739,200, the limit is 2,147,483,647.
const _: () = assert!(
    (QA as i64) * (QA as i64) * (SMALL_WEIGHT as i64) * (2 * HIDDEN as i64) <= i32::MAX as i64
);

/// How many scored positions `NetEval` remembers. With 8 there are slightly
/// more rows to add and take away, with 32 or 64 hardly fewer.
const MEMORY: usize = 16;

/// One more place, the last one, always holds an empty board. Counting a
/// position from scratch is the same as starting from there and letting all
/// its pieces arrive.
const EMPTY: usize = MEMORY;

/// A board whose running totals are known.
#[derive(Copy, Clone, Debug)]
struct Remembered {
    position: Position,
    /// `[0]` as White sees the board, `[1]` as Black sees it.
    totals: [[i16; HIDDEN]; 2],
}

/// How the scores were worked out, counted since the `NetEval` was made. This is
/// for measuring speed and for tests. A version that always took the slow way
/// would still give right scores, and these counts are what would give it away.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Workload {
    /// Positions scored the quick way, by updating remembered totals.
    pub updates: u64,
    /// Positions counted from scratch.
    pub recounts: u64,
    /// Inputs that switched on or off, added up over all the updates.
    pub changed_inputs: u64,
    /// Scores added up the slower way, because of large output weights.
    pub slow_outputs: u64,
}

/// Scores positions with a network, quickly.
#[derive(Clone, Debug)]
pub struct NetEval {
    net: Network,
    /// How many output weights are bigger than `SMALL_WEIGHT` in size.
    large_output_weights: usize,
    /// Positions scored before, each in the place that `place_of` gives it,
    /// and then the empty board. Places not used yet hold an empty board too.
    memory: [Remembered; MEMORY + 1],
    workload: Workload,
}

impl NetEval {
    /// Gets a network ready for play.
    ///
    /// Refuses a network whose running totals could grow too big for 16 bits
    /// (see `Network::check_ranges`). `Network::from_bytes` has already
    /// checked that for a network that came from a file. This is the safety
    /// net for one that was put together in memory.
    pub fn new(net: Network) -> Result<NetEval, String> {
        net.check_ranges()?;
        let is_large = |weight: &&i16| i32::from(**weight).abs() > SMALL_WEIGHT;
        let large_output_weights = net.output_weights.iter().flatten().filter(is_large).count();
        Ok(NetEval { memory: empty_memory(&net), net, large_output_weights, workload: Workload::default() })
    }

    /// The same network with an empty memory: no positions scored before, and
    /// the counts in `workload` back at zero.
    pub fn fresh(&self) -> NetEval {
        NetEval {
            net: self.net.clone(),
            large_output_weights: self.large_output_weights,
            memory: empty_memory(&self.net),
            workload: Workload::default(),
        }
    }

    /// The network in use.
    pub fn network(&self) -> &Network {
        &self.net
    }

    /// How the scores have been worked out so far.
    pub fn workload(&self) -> Workload {
        self.workload
    }

    /// If scoring with this network is slower than it has to be: why, in words
    /// for people. The scores are right all the same, so without being told
    /// nobody would notice, except that Tal plays worse than it could.
    pub fn slow_because(&self) -> Option<String> {
        if self.large_output_weights == 0 {
            return None;
        }
        Some(format!(
            "output weights above {SMALL_WEIGHT} in size (it has {}) rule out the quick way to work out a score",
            self.large_output_weights
        ))
    }

    /// The remembered board from which the fewest rows lead to `pos`, and what
    /// is different on it. `own` is the place that belongs to `pos`.
    fn nearest(&self, pos: &Position, own: usize) -> (usize, Change) {
        let before = (own + MEMORY - 1) % MEMORY;
        let mut place = before;
        let mut change = Change::between(&self.memory[before].position, pos);
        // One move changes 2 inputs, or 3 if it captures something. (Castling
        // changes 4.) So with 3 or fewer there is no need to look further.
        if change.inputs > 3 {
            let from_own = Change::between(&self.memory[own].position, pos);
            if from_own.inputs < change.inputs {
                place = own;
                change = from_own;
            }
        }
        // Every changed input costs one row for each point of view. From the
        // empty board, that is one row for every piece.
        if change.inputs >= pos.occupancy().count_ones() {
            place = EMPTY;
            change = Change::between(&self.memory[EMPTY].position, pos);
        }
        (place, change)
    }

    /// Does everything for one point of view: works out its 128 running totals
    /// for `pos`, remembers them, and returns their half of the final sum.
    ///
    /// These are the busiest lines of the whole program while a network plays.
    /// They work on a copy of the totals. The compiler can then keep all 128
    /// in the processor's own fast slots ("registers") from the first row to
    /// the end of the sum, instead of going back to memory after every step.
    ///
    /// Careful when changing this: a reference to the copy must never go to a
    /// function that is not built in right here, such as `careful_sum`. Then
    /// the copy would need an address in memory after all. That mistake made
    /// the whole search a fifth slower when it was tried.
    ///
    /// Can a total overflow on the way? No. First pieces only go, then they
    /// only arrive. So in between, the totals always belong to a board that
    /// has some of the pieces of the remembered position or some of the pieces
    /// of `pos`, never more than 32. `check_ranges` has made sure that those
    /// fit.
    #[inline(always)]
    fn one_view(&mut self, view: Color, pos: &Position, own: usize, start: usize, change: &Change) -> i64 {
        let old = &self.memory[start];
        let mut totals = old.totals[view.idx()];
        for_each_row(&self.net, view, &old.position, change.gone, |row| sub_row(&mut totals, row));
        for_each_row(&self.net, view, pos, change.arrived, |row| add_row(&mut totals, row));
        self.memory[own].totals[view.idx()] = totals;

        let half = usize::from(view != pos.side_to_move());
        let weights = &self.net.output_weights[half];
        if self.large_output_weights == 0 {
            quick_sum(&totals, weights)
        } else {
            // Count every score once, not once for each view.
            self.workload.slow_outputs += u64::from(half == 0);
            careful_sum(&self.memory[own].totals[view.idx()], weights)
        }
    }
}

/// The place in the memory for a position with this move number. The moves of
/// White and Black count separately, so that every move leads to the next
/// place. After the last place comes the first one again.
fn place_of(pos: &Position) -> usize {
    (2 * usize::from(pos.fullmove_number()) + pos.side_to_move().idx()) % MEMORY
}

/// A memory without any scored positions. Without pieces no rows are added,
/// so the totals of an empty board are the network's starting values.
fn empty_memory(net: &Network) -> [Remembered; MEMORY + 1] {
    [Remembered { position: Position::empty(), totals: [net.feature_bias; 2] }; MEMORY + 1]
}

impl Evaluator for NetEval {
    fn evaluate(&mut self, pos: &Position) -> i32 {
        let own = place_of(pos);
        let (start, change) = self.nearest(pos, own);
        let sum = self.one_view(Color::White, pos, own, start, &change)
            + self.one_view(Color::Black, pos, own, start, &change);
        // Not before now: if the start was the position in this same place, both
        // views still had to look up its pieces.
        self.memory[own].position = *pos;

        if start == EMPTY {
            self.workload.recounts += 1;
        } else {
            self.workload.updates += 1;
            self.workload.changed_inputs += u64::from(change.inputs);
        }
        score_from_sum(&self.net, sum)
    }

    fn name(&self) -> &'static str {
        "neural network"
    }
}

/// What is different on a new board, compared with an old one.
struct Change {
    /// The squares whose old piece is no longer there.
    gone: Bitboard,
    /// The squares with a piece that was not there before.
    arrived: Bitboard,
    /// How many inputs switched off or on: one for each piece gone, and one
    /// for each piece arrived.
    inputs: u32,
}

impl Change {
    #[inline]
    fn between(old: &Position, new: &Position) -> Change {
        let changed = changed_squares(old, new);
        let gone = changed & old.occupancy();
        let arrived = changed & new.occupancy();
        Change { gone, arrived, inputs: gone.count_ones() + arrived.count_ones() }
    }
}

/// Every square that does not hold the same thing on both boards.
///
/// `^` leaves a bit on exactly where its two sides differ. A position stores
/// one bitboard for each colour and one for each kind of piece. Together
/// those eight say what stands on every square, so a square has changed
/// exactly when at least one of the eight differs there. The colours matter as
/// much as the kinds: when a knight takes a knight, only they show it.
///
/// (Any seven of the eight would do, because they give away the eighth. Looking
/// at all of them costs next to nothing and needs no such reasoning.)
fn changed_squares(a: &Position, b: &Position) -> Bitboard {
    let mut changed = 0;
    for color in [Color::White, Color::Black] {
        changed |= a.color_bb(color) ^ b.color_bb(color);
    }
    for kind in PieceType::ALL {
        changed |= a.pieces_of_type(kind) ^ b.pieces_of_type(kind);
    }
    changed
}

/// Hands `visit` the network's row for each piece of `board` that stands on
/// one of `squares`, as seen from `view`'s side.
#[inline]
fn for_each_row(
    net: &Network,
    view: Color,
    board: &Position,
    mut squares: Bitboard,
    mut visit: impl FnMut(&[i16; HIDDEN]),
) {
    while squares != 0 {
        let sq = pop_lsb(&mut squares);
        let (color, kind) = board.piece_on(sq).expect("an occupied square holds a piece");
        visit(&net.feature_weights[feature_index(view, color, kind, sq)]);
    }
}

/// One half of the final sum: `v x v x weight` for each of the 128 totals of
/// one point of view, where `v` is the total clipped to 0..255. Only for
/// networks whose output weights are all at most `SMALL_WEIGHT` in size.
///
/// `Network::output` works in 64-bit numbers, which are always big enough. But
/// a processor has instructions that treat a whole group of numbers at once
/// ("vector instructions"), and the smaller the numbers, the more of them fit
/// in one group. So this version stays in 16 and 32 bits.
///
/// Here the order is `(v x weight) x v`, because `v x weight` still fits in 16
/// bits and `v x v` does not. That order is a known trick among engine
/// authors, usually credited to the engine Lizard. The largest value of each
/// step is worked out next to `SMALL_WEIGHT`.
#[inline]
fn quick_sum(totals: &[i16; HIDDEN], weights: &[i16; HIDDEN]) -> i64 {
    let mut sum: i32 = 0;
    for (total, weight) in totals.iter().zip(weights) {
        let v = (*total).clamp(0, QA as i16); // 0 to 255
        let weighted = v * *weight; // at most 32,640 in size
        sum += i32::from(weighted) * i32::from(v); // each at most 8,323,200
    }
    i64::from(sum)
}

/// The same sum for output weights of any size. One term still fits in 32
/// bits, but all of them together may not. No network that Tal's trainer
/// writes needs this.
#[cold]
#[inline(never)]
fn careful_sum(totals: &[i16; HIDDEN], weights: &[i16; HIDDEN]) -> i64 {
    let mut sum: i64 = 0;
    for (total, weight) in totals.iter().zip(weights) {
        let v = i32::from((*total).clamp(0, QA as i16));
        sum += i64::from(v * v * i32::from(*weight)); // each at most 2,130,739,200
    }
    sum
}

/// Turns the final sum over both halves into a score. These steps are the same
/// as at the end of `Network::output`.
fn score_from_sum(net: &Network, sum: i64) -> i32 {
    let out = sum / i64::from(QA) + i64::from(net.output_bias);
    let cp = out * i64::from(SCALE) / i64::from(QA * QB);
    cp.clamp(i64::from(-EVAL_LIMIT), i64::from(EVAL_LIMIT)) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitboard::bit;
    use crate::types::parse_square;

    fn pos(fen: &str) -> Position {
        Position::from_fen(fen).unwrap()
    }

    fn squares(names: &[&str]) -> Bitboard {
        names.iter().map(|name| bit(parse_square(name).unwrap())).fold(0, |all, one| all | one)
    }

    #[test]
    fn changed_squares_are_found_from_the_rules_of_chess() {
        // Each case: a position, a move played in it, and the squares whose
        // contents that move changes, written down by hand.
        let cases: [(&str, &str, &[&str]); 8] = [
            // A quiet move: the square left and the square reached.
            ("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1", "e2e4", &["e2", "e4"]),
            // A capture changes the same two squares.
            ("4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1", "e4d5", &["e4", "d5"]),
            // A knight takes a knight. The board of all knights looks the
            // same on c6 before and after: only the colour changes there.
            ("4k3/8/2n5/8/3N4/8/8/4K3 w - - 0 1", "d4c6", &["d4", "c6"]),
            // En passant: the captured pawn is on a third square.
            ("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", "e5d6", &["e5", "d6", "d5"]),
            // Castling moves two pieces.
            ("4k3/8/8/8/8/8/8/4K2R w K - 0 1", "e1g1", &["e1", "g1", "h1", "f1"]),
            ("r3k3/8/8/8/8/8/8/4K3 b q - 0 1", "e8c8", &["e8", "c8", "a8", "d8"]),
            // Promotion: a pawn leaves, a queen arrives.
            ("4k3/P7/8/8/8/8/8/4K3 w - - 0 1", "a7a8q", &["a7", "a8"]),
            // A capture that promotes.
            ("1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1", "a7b8n", &["a7", "b8"]),
        ];
        for (fen, text, expected) in cases {
            let before = pos(fen);
            let mv = crate::movegen::parse_uci_move(&before, text).expect("a legal move");
            let after = before.play(mv).unwrap();
            assert_eq!(changed_squares(&before, &after), squares(expected), "{text} in {fen}");
            assert_eq!(changed_squares(&after, &before), squares(expected), "{text} in {fen}, backwards");
        }
    }

    #[test]
    fn a_position_has_not_changed_from_itself_or_after_passing() {
        let start = Position::startpos();
        assert_eq!(changed_squares(&start, &start), 0);
        assert_eq!(changed_squares(&start, &start.play_null()), 0);
    }

    #[test]
    fn every_remembered_total_is_right_after_every_move() {
        // Comparing scores is not enough to find every mistake at once: a
        // total of 300 and one of 400 are both clipped to 255. So here the
        // totals are compared with the ones counted from scratch, all 256.
        let mut net = Network::zeroed();
        for (input, row) in net.feature_weights.iter_mut().enumerate() {
            for (i, weight) in row.iter_mut().enumerate() {
                *weight = ((input * 7919 + i * 104_729) % 601) as i16 - 300; // -300 to 300
            }
        }
        let mut eval = NetEval::new(net).unwrap();
        for game in 0..20 {
            let mut board = Position::startpos();
            for ply in 0..200 {
                eval.evaluate(&board);
                assert_eq!(eval.memory[place_of(&board)].position, board);
                // Look at all that is remembered, not just at the new totals.
                // A mistake in an older place would do its damage later.
                for remembered in &eval.memory {
                    for view in [Color::White, Color::Black] {
                        let expected = eval.net.accumulate(&remembered.position, view);
                        let fen = board.to_fen();
                        assert_eq!(remembered.totals[view.idx()], expected, "{view:?}'s totals, at {fen}");
                    }
                }
                assert_eq!(eval.memory[EMPTY].position, Position::empty());
                // Any repeatable way of picking a move will do.
                let moves = crate::movegen::legal_moves(&board);
                if moves.is_empty() {
                    break;
                }
                board = board.play(moves.get((game * 31 + ply * 17) % moves.len())).unwrap();
            }
        }
        // Without this, a version that always starts again would pass too.
        assert!(eval.workload.updates > 50 * eval.workload.recounts, "{:?}", eval.workload);
    }

    #[test]
    fn the_quick_output_is_used_whenever_it_is_safe_and_only_then() {
        // 128 is allowed, 129 is not, in both directions and in both halves.
        for (half, weight, quick) in [
            (0, 128, true),
            (0, -128, true),
            (1, 128, true),
            (1, -128, true),
            (0, 129, false),
            (0, -129, false),
            (1, 129, false),
            (1, -129, false),
            (0, i16::MAX, false),
            (1, i16::MIN, false),
        ] {
            let mut net = Network::zeroed();
            net.output_weights[half][HIDDEN - 1] = weight;
            let original = NetEval::new(net).unwrap();
            for mut eval in [original.fresh(), original] {
                eval.evaluate(&Position::startpos());
                eval.evaluate(&Position::startpos());
                let slow_outputs = if quick { 0 } else { 2 };
                assert_eq!(eval.workload().slow_outputs, slow_outputs, "weight {weight} in half {half}");
                assert_eq!(eval.slow_because().is_none(), quick, "weight {weight} in half {half}");
            }
        }
    }

    #[test]
    fn a_slow_network_says_how_many_weights_are_to_blame() {
        let mut net = Network::zeroed();
        net.output_weights[0][3] = -129;
        net.output_weights[1][3] = 300;
        net.output_weights[1][4] = 128;
        net.output_weights[1][5] = i16::MIN;
        let reason = NetEval::new(net).unwrap().slow_because().expect("three are too big");
        assert!(reason.contains("above 128") && reason.contains("(it has 3)"), "{reason}");
    }

    #[test]
    fn every_way_of_working_out_the_score_agrees() {
        // Totals of every kind, including negative ones and ones far above
        // the clipping limit, with output weights up to the largest that each
        // way allows.
        type HalfSum = fn(&[i16; HIDDEN], &[i16; HIDDEN]) -> i64;
        let mut net = Network::zeroed();
        let mut us = [0i16; HIDDEN];
        let mut them = [0i16; HIDDEN];
        let interesting = [i16::MIN, -300, -1, 0, 1, 2, 127, 128, 200, 254, 255, 256, 1000, i16::MAX];
        for i in 0..HIDDEN {
            us[i] = interesting[i % interesting.len()];
            them[i] = interesting[(i * 5 + 3) % interesting.len()];
        }
        let small = |i: usize| ((i as i32 * 37) % 257 - 128) as i16; // -128 to 128
        let any_size = |i: usize| (i as i32 * 40_503 % 65_536 - 32_768) as i16; // -32,768 to 32,767
        let cases: [(HalfSum, &dyn Fn(usize) -> i16); 3] =
            [(quick_sum, &small), (careful_sum, &small), (careful_sum, &any_size)];
        for (half_sum, weight) in cases {
            for i in 0..HIDDEN {
                net.output_weights[0][i] = weight(i);
                net.output_weights[1][i] = weight(HIDDEN + i);
            }
            for bias in [0, 1, -1, 5_000, -5_000, i32::MAX, i32::MIN] {
                net.output_bias = bias;
                for (a, b) in [(&us, &them), (&them, &us)] {
                    let sum = half_sum(a, &net.output_weights[0]) + half_sum(b, &net.output_weights[1]);
                    assert_eq!(score_from_sum(&net, sum), net.output(a, b), "bias {bias}");
                }
            }
        }
    }
}
