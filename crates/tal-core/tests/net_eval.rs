//! Tests for `NetEval`, the fast way to score positions with a network.
//!
//! There is one rule it must never break: every score equals the score of
//! `Network::evaluate`, the slow and obvious way. A fast version that is wrong
//! once in a million positions would play slightly bad chess and never tell
//! anyone. So these tests go looking for trouble: long random games, positions
//! that have nothing to do with each other, real searches, and networks whose
//! numbers are as large as the rules allow.
//!
//! Numbers 3, 4 and 5 in the comments below are the tests that section 7 of
//! `docs/phase2-design.md` asks for.

use std::collections::BTreeSet;

use tal_core::eval::Evaluator;
use tal_core::movegen::legal_moves;
use tal_core::net_eval::{NetEval, Workload};
use tal_core::nnue::{feature_index, Network, HIDDEN};
use tal_core::position::Position;
use tal_core::search::{Features, Limits, SearchControl, Searcher};
use tal_core::types::{Color, Move, PieceType, FLAG_KING_CASTLE, FLAG_QUEEN_CASTLE};

/// Where the random games start. A random game from the start position hardly
/// ever castles, promotes or captures en passant, so most of these are chosen
/// to have such moves close at hand, for both sides.
const STARTS: [&str; 12] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
    "r3k2r/pppbbppp/2n2q1P/1P2p3/3pn3/BN2PNP1/P1PPQPB1/R3K2R b KQkq - 0 1",
    "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    "n1n5/PPPk4/8/8/8/8/4Kppp/5N1N b - - 0 1",
    "r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1",
    "r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1",
    "4k3/pppppppp/8/8/8/8/PPPPPPPP/4K3 w - - 0 1",
    "4k3/pppppppp/8/PPPPPPPP/8/8/8/4K3 b - - 0 1",
    "4k3/8/8/8/pppppppp/8/PPPPPPPP/4K3 w - - 0 1",
];

fn read(fen: &str) -> Position {
    Position::from_fen(fen).unwrap_or_else(|problem| panic!("{fen}: {problem}"))
}

/// Repeatable random numbers: splitmix64, published by Sebastiano Vigna. The
/// same seed gives the same tests every time.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A whole number from 0 up to, but not including, `limit`.
    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    /// True once in `n` times, on average.
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    /// A whole number from `-limit` to `limit`.
    fn small(&mut self, limit: i16) -> i16 {
        (self.below(2 * limit as usize + 1) as i32 - i32::from(limit)) as i16
    }

    fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len())]
    }
}

/// A network full of arbitrary numbers. It plays terrible chess, which is no
/// problem here: the two ways of working out its score must still agree.
fn random_network(seed: u64) -> Network {
    let mut rng = Rng(seed);
    let mut net = Network::zeroed();
    for weight in net.feature_weights.iter_mut().flatten() {
        *weight = rng.small(300);
    }
    for bias in net.feature_bias.iter_mut() {
        *bias = rng.small(200);
    }
    for weight in net.output_weights.iter_mut().flatten() {
        *weight = rng.small(120);
    }
    net.output_bias = i32::from(rng.small(5_000));
    net
}

/// The same position with the colours swapped and the board turned upside
/// down. Done by editing the text of the position, so that it shares nothing
/// with the way the network flips the board.
fn mirror(pos: &Position) -> Position {
    fn swap_case(text: &str) -> String {
        let swap = |c: char| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() };
        text.chars().map(swap).collect()
    }
    let fen = pos.to_fen();
    let parts: Vec<&str> = fen.split(' ').collect();
    let board: Vec<String> = parts[0].split('/').rev().map(swap_case).collect();
    let side = if parts[1] == "w" { "b" } else { "w" };
    let castling = swap_case(parts[2]);
    // The en passant square is on rank 3 or rank 6: swap those two.
    let en_passant: String =
        parts[3].chars().map(|c| if c == '3' { '6' } else if c == '6' { '3' } else { c }).collect();
    read(&format!("{} {side} {castling} {en_passant} {} {}", board.join("/"), parts[4], parts[5]))
}

/// The mirror image of a position with the move number it has in the mirror
/// image of its game. The number goes up after each move by Black, and in the
/// mirrored game those are the moves that White made in the real one.
fn mirror_in_its_game(pos: &Position) -> Position {
    let fen = mirror(pos).to_fen();
    let (all_but_the_number, _) = fen.rsplit_once(' ').unwrap();
    let number = pos.fullmove_number() + u16::from(pos.side_to_move() == Color::Black);
    read(&format!("{all_but_the_number} {number}"))
}

/// How often each kind of event happened, so a test can prove that it really
/// tried what it claims to try.
#[derive(Debug, Default)]
struct Seen {
    positions: u32,
    captures: u32,
    /// By White, by Black.
    en_passant: [u32; 2],
    /// By White, by Black; each king side, then queen side.
    castles: [[u32; 2]; 2],
    /// By the piece promoted to: knight, bishop, rook, queen.
    promotions: [u32; 4],
    promotions_with_capture: u32,
    passes: u32,
    jumps: u32,
    steps_back: u32,
}

impl Seen {
    fn note_move(&mut self, side: Color, mv: Move) {
        self.captures += u32::from(mv.is_capture());
        self.en_passant[side.idx()] += u32::from(mv.is_en_passant());
        self.castles[side.idx()][0] += u32::from(mv.flag() == FLAG_KING_CASTLE);
        self.castles[side.idx()][1] += u32::from(mv.flag() == FLAG_QUEEN_CASTLE);
        if let Some(kind) = mv.promotion_piece() {
            self.promotions[kind.idx() - PieceType::Knight.idx()] += 1;
            self.promotions_with_capture += u32::from(mv.is_capture());
        }
    }
}

/// Picks a random legal move, preferring the rare kinds. `None` if the game is
/// over.
fn random_move(rng: &mut Rng, pos: &Position) -> Option<Move> {
    let moves = legal_moves(pos);
    if moves.is_empty() {
        return None;
    }
    let is_rare = |mv: &Move| {
        mv.is_en_passant() || mv.is_promotion() || mv.flag() == FLAG_KING_CASTLE || mv.flag() == FLAG_QUEEN_CASTLE
    };
    let rare: Vec<Move> = moves.iter().filter(is_rare).collect();
    if !rare.is_empty() && rng.one_in(2) {
        return Some(rng.pick(&rare));
    }
    Some(rng.pick(moves.as_slice()))
}

/// Scores every position twice, by the fast way and by the reference, and
/// stops at the first difference.
struct Comparer {
    net: Network,
    fast: NetEval,
    /// The last position scored for each place in the memory that 4.2 of the
    /// contract describes. Kept here a second time, to check on `fast`.
    places: [Option<Position>; 16],
    /// What `fast` should report about its own work.
    expected_work: Workload,
    /// 128 is the biggest output weight that the quick output can deal with.
    needs_slow_output: bool,
}

impl Comparer {
    fn new(net: Network) -> Comparer {
        let fast = NetEval::new(net.clone()).unwrap();
        let needs_slow_output = net.output_weights.iter().flatten().any(|weight| *weight > 128 || *weight < -128);
        Comparer { net, fast, places: [None; 16], expected_work: Workload::default(), needs_slow_output }
    }

    fn check(&mut self, pos: &Position) -> i32 {
        let expected = self.net.evaluate(pos);
        assert_eq!(self.fast.evaluate(pos), expected, "wrong score for {}", pos.to_fen());

        // Was it done the cheapest way? Count the changed inputs by looking at
        // all 64 squares one by one, and apply the rules from the contract.
        let pieces = (0..64).filter(|sq| pos.piece_on(*sq).is_some()).count() as u64;
        let inputs_changed_since = |place: usize| {
            // A place that was never used counts as an empty board.
            let Some(old) = &self.places[place] else { return pieces };
            let mut changed = 0;
            for sq in 0..64 {
                let (before, now) = (old.piece_on(sq), pos.piece_on(sq));
                if before != now {
                    changed += u64::from(before.is_some()) + u64::from(now.is_some());
                }
            }
            changed
        };
        let half_moves = 2 * usize::from(pos.fullmove_number()) + usize::from(pos.side_to_move() == Color::Black);
        let (own, before_own) = (half_moves % 16, (half_moves + 15) % 16);
        let mut changed = inputs_changed_since(before_own);
        if changed > 3 {
            changed = changed.min(inputs_changed_since(own));
        }
        if changed < pieces {
            self.expected_work.updates += 1;
            self.expected_work.changed_inputs += changed;
        } else {
            self.expected_work.recounts += 1;
        }
        self.expected_work.slow_outputs += u64::from(self.needs_slow_output);
        assert_eq!(self.fast.workload(), self.expected_work, "at {}", pos.to_fen());

        self.places[own] = Some(*pos);
        expected
    }
}

/// Plays random games and shows every position to `visit`, in an order chosen
/// to be awkward: moves forward, steps back (as the search does when it has
/// seen enough of a line), passes, and jumps to unrelated positions.
fn random_games(rng: &mut Rng, games: usize, seen: &mut Seen, mut visit: impl FnMut(&Position)) {
    let mut unrelated: Vec<Position> = STARTS.iter().map(|fen| read(fen)).collect();
    let mut show = |pos: &Position, seen: &mut Seen| {
        seen.positions += 1;
        visit(pos);
    };
    for game in 0..games {
        let mut pos = read(STARTS[game % STARTS.len()]);
        show(&pos, seen);
        for _ply in 0..300 {
            let Some(mv) = random_move(rng, &pos) else { break };
            seen.note_move(pos.side_to_move(), mv);
            let next = pos.play(mv).expect("legal moves can be played");
            show(&next, seen);

            if rng.one_in(8) {
                // Back to where we were, then forward again.
                show(&pos, seen);
                show(&next, seen);
                seen.steps_back += 1;
            }
            if rng.one_in(8) && !next.in_check() {
                // Pass: nothing on the board changes, only whose turn it is.
                show(&next.play_null(), seen);
                seen.passes += 1;
                if rng.one_in(2) {
                    // Sometimes go on without going back first.
                    pos = next.play_null();
                    continue;
                }
            }
            if rng.one_in(16) {
                show(&rng.pick(&unrelated), seen);
                seen.jumps += 1;
            }
            if rng.one_in(200) {
                unrelated.push(next);
            }
            pos = next;
        }
    }
}

// ---------------------------------------------------------------- number 4

#[test]
fn net_eval_equals_the_reference_on_long_random_games() {
    let mut seen = Seen::default();
    let mut scores = BTreeSet::new();
    for seed in 0..4 {
        let mut comparer = Comparer::new(random_network(seed));
        random_games(&mut Rng(1_000 + seed), 60, &mut seen, |pos| {
            scores.insert(comparer.check(pos));
        });

        // Most scores must have come from the quick way, but the jumps must
        // have forced some fresh starts too.
        let work = comparer.fast.workload();
        assert!(work.updates > 5 * work.recounts, "{work:?}");
        assert!(work.recounts > 50, "{work:?}");
    }

    // Prove that nothing on the list was quietly left out. The real counts are
    // at least twice as high as asked for here.
    assert!(seen.positions > 40_000, "{seen:?}");
    assert!(seen.captures > 1_000, "{seen:?}");
    assert!(seen.en_passant.iter().all(|n| *n > 10), "{seen:?}");
    assert!(seen.castles.iter().flatten().all(|n| *n > 10), "{seen:?}");
    assert!(seen.promotions.iter().all(|n| *n > 50), "{seen:?}");
    assert!(seen.promotions_with_capture > 40, "{seen:?}");
    assert!(seen.passes > 1_000, "{seen:?}");
    assert!(seen.jumps > 1_000, "{seen:?}");
    assert!(seen.steps_back > 1_000, "{seen:?}");
    // If the networks gave nearly everything the same score, agreeing would
    // prove nothing.
    assert!(scores.len() > 5_000, "only {} different scores", scores.len());
}

#[test]
fn passing_changes_no_input_but_does_change_the_score() {
    let mut comparer = Comparer::new(random_network(7));
    // Lopsided positions only. The start position, for example, looks the
    // same to both sides, so there passing must not change the score.
    for fen in [STARTS[1], STARTS[3], STARTS[4], STARTS[5]] {
        let pos = read(fen);
        let score = comparer.check(&pos);
        let work = comparer.fast.workload();
        let score_after_passing = comparer.check(&pos.play_null());
        assert_ne!(score, score_after_passing, "{fen}");
        let more_work = comparer.fast.workload();
        assert_eq!(more_work.updates, work.updates + 1);
        assert_eq!(more_work.changed_inputs, work.changed_inputs);
    }
}

#[test]
fn every_move_tried_costs_only_what_that_move_changes() {
    // This is what the memory is for. A search tries one move after another
    // and looks at the replies to each of them before it goes on to the next.
    // All that must not make the next one more expensive.
    fn try_every_move(eval: &mut NetEval, pos: &Position, moves_deep: u32, castles: &mut u32) {
        for mv in legal_moves(pos).iter() {
            let next = pos.play(mv).unwrap();
            let work_before = eval.workload();
            eval.evaluate(&next);
            let work = eval.workload();
            assert_eq!(work.updates, work_before.updates + 1, "{mv} in {}", pos.to_fen());

            // From the rules of chess: one square is left and one is reached.
            // A capture also takes the piece that was captured off the board,
            // en passant or not. Castling moves two pieces, but may cost
            // less: after the rook has been tried on the same square, only the
            // king is new.
            let changed = work.changed_inputs - work_before.changed_inputs;
            if mv.flag() == FLAG_KING_CASTLE || mv.flag() == FLAG_QUEEN_CASTLE {
                assert!((2..=4).contains(&changed), "{changed} for {mv} in {}", pos.to_fen());
                *castles += 1;
            } else {
                let expected = if mv.is_capture() { 3 } else { 2 };
                assert_eq!(changed, expected, "{mv} in {}", pos.to_fen());
            }
            if moves_deep > 1 {
                try_every_move(eval, &next, moves_deep - 1, castles);
            }
        }
    }

    let mut castles = 0;
    let mut eval = NetEval::new(random_network(9)).unwrap();
    for fen in STARTS {
        let pos = read(fen);
        eval.evaluate(&pos);
        try_every_move(&mut eval, &pos, 2, &mut castles);
    }
    assert!(eval.workload().updates > 5_000 && castles > 100, "{:?}, {castles} castles", eval.workload());
}

#[test]
fn a_fresh_copy_remembers_nothing_and_gives_the_same_scores() {
    let net = random_network(8);
    let mut used = NetEval::new(net.clone()).unwrap();
    for fen in STARTS {
        used.evaluate(&read(fen));
    }
    for fen in STARTS {
        let mut fresh = used.fresh();
        assert_eq!(fresh.workload(), Workload::default());
        assert_eq!(fresh.evaluate(&read(fen)), net.evaluate(&read(fen)), "{fen}");
        assert_eq!(fresh.workload(), Workload { recounts: 1, ..Workload::default() });
    }
}

/// Puts a `Comparer` in the place of the evaluation, so that a real search
/// decides which positions are scored, and in which order.
impl Evaluator for Comparer {
    fn evaluate(&mut self, pos: &Position) -> i32 {
        self.check(pos)
    }
    fn name(&self) -> &'static str {
        "a comparison of both ways to score"
    }
}

struct NeverStop;

impl SearchControl for NeverStop {
    fn elapsed_ms(&self) -> u64 {
        0
    }
    fn stop_requested(&self) -> bool {
        false
    }
}

#[test]
fn net_eval_equals_the_reference_inside_real_searches() {
    let mut scored = 0;
    for (seed, features) in [(1, Features::default()), (2, Features::all())] {
        let mut searcher = Searcher::new(Comparer::new(random_network(seed)), 4);
        searcher.features = features;
        for fen in STARTS {
            // With random scores a search can grow without end, so it also
            // gets a limit on the number of positions.
            let limits = Limits { depth: Some(6), nodes: Some(20_000), ..Limits::default() };
            let result = searcher.search(&read(fen), &[], &limits, &NeverStop, &mut |_| {});
            assert!(result.best_move.is_some(), "{fen}");
        }
        let work = searcher.eval.fast.workload();
        // This is what the quick way is for: in a search, nearly every
        // position is a small step away from the last one.
        assert!(work.updates > 20 * work.recounts, "{work:?}");
        scored += work.updates + work.recounts;
    }
    assert!(scored > 100_000, "only {scored} positions were scored");
}

// ---------------------------------------------------------------- number 3

#[test]
fn the_mirror_function_used_here_is_right() {
    // Checked against pairs written down by hand.
    for (a, b) in [
        (
            "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3",
            "rnbqkb1r/pppp1ppp/5n2/4p3/4P3/2N5/PPPP1PPP/R1BQKBNR b KQkq - 2 3",
        ),
        ("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1", "4k3/8/8/8/3Pp3/8/8/4K3 b - d3 0 1"),
        ("4k2r/8/8/8/8/8/8/R3K3 b Qk - 5 9", "r3k3/8/8/8/8/8/8/4K2R w Kq - 5 9"),
    ] {
        assert_eq!(mirror(&read(a)).to_fen(), read(b).to_fen());
        assert_eq!(mirror(&read(b)).to_fen(), read(a).to_fen());
    }
}

#[test]
fn mirror_images_get_the_same_score_from_both_ways_of_scoring() {
    let mut seen = Seen::default();
    let mut scores = BTreeSet::new();
    let mut side_matters = 0;
    for seed in 20..23 {
        let net = random_network(seed);
        // One follows the games, one follows their mirror images, and one
        // keeps switching between the two.
        let mut follows_game = NetEval::new(net.clone()).unwrap();
        let mut follows_mirror = follows_game.fresh();
        let mut follows_both = follows_game.fresh();

        random_games(&mut Rng(2_000 + seed), 20, &mut seen, |pos| {
            let twin = mirror_in_its_game(pos);
            let score = net.evaluate(pos);
            let fen = pos.to_fen();
            assert_eq!(net.evaluate(&twin), score, "reference, {fen}");
            assert_eq!(follows_game.evaluate(pos), score, "following the game, {fen}");
            assert_eq!(follows_mirror.evaluate(&twin), score, "following the mirror image, {fen}");
            assert_eq!(follows_both.evaluate(pos), score, "following both, {fen}");
            assert_eq!(follows_both.evaluate(&twin), score, "following both, mirror image of {fen}");

            // The same board with the other side to move is a different
            // question, and must not get the same answer by construction.
            if !pos.in_check() && net.evaluate(&pos.play_null()) != score {
                side_matters += 1;
            }
            scores.insert(score);
        });
        // The mirror images take exactly as much work.
        assert_eq!(follows_game.workload(), follows_mirror.workload());
        assert!(follows_game.workload().updates > 1_000);
    }
    assert!(seen.positions > 10_000, "{seen:?}");
    assert!(side_matters > seen.positions / 2, "{side_matters} of {}", seen.positions);
    assert!(scores.len() > 5_000, "only {} different scores", scores.len());
}

// ---------------------------------------------------------------- number 5

/// The score worked out straight from the contract (3.4), in numbers so big
/// that nothing here can overflow. The constants are typed in again on
/// purpose, and no arithmetic is shared with the code being tested.
fn exact_score(net: &Network, pos: &Position) -> i32 {
    let out = exact_sum(net, pos) / 255 + i128::from(net.output_bias);
    let cp = out * 400 / (255 * 64);
    cp.clamp(-20_000, 20_000) as i32
}

/// All 256 output terms added up.
fn exact_sum(net: &Network, pos: &Position) -> i128 {
    let us = pos.side_to_move();
    let mut sum = 0;
    for (half, view) in [us, us.flip()].into_iter().enumerate() {
        for i in 0..HIDDEN {
            let v = exact_total(net, pos, view, i).clamp(0, 255);
            sum += v * v * i128::from(net.output_weights[half][i]);
        }
    }
    sum
}

/// Running total number `i`, as `view` sees the board.
fn exact_total(net: &Network, pos: &Position, view: Color, i: usize) -> i128 {
    let mut total = i128::from(net.feature_bias[i]);
    for sq in 0..64 {
        if let Some((color, kind)) = pos.piece_on(sq) {
            total += i128::from(net.feature_weights[feature_index(view, color, kind, sq)][i]);
        }
    }
    total
}

/// A network at the very edge of what contract 3.6 allows. The start position
/// has 32 pieces, the most there can be, and it pushes every running total to
/// exactly 32,767 or -32,767:
///
///     767 (starting value) + 32 pieces x 1,000 each = 32,767
///
/// All other rows are random, from -1,000 to 1,000. So are the output weights,
/// from `-largest_output_weight` to `largest_output_weight`, and both of those
/// extremes are really used.
fn network_at_the_limit(seed: u64, largest_output_weight: i16) -> Network {
    let mut rng = Rng(seed);
    let mut net = Network::zeroed();
    for weight in net.feature_weights.iter_mut().flatten() {
        *weight = rng.small(1_000);
    }
    // Even totals are pushed up, odd ones down.
    let direction = |i: usize| if i % 2 == 0 { 1 } else { -1 };
    let start = Position::startpos();
    for sq in 0..64 {
        if let Some((color, kind)) = start.piece_on(sq) {
            let row = &mut net.feature_weights[feature_index(Color::White, color, kind, sq)];
            for (i, weight) in row.iter_mut().enumerate() {
                *weight = 1_000 * direction(i);
            }
        }
    }
    for (i, bias) in net.feature_bias.iter_mut().enumerate() {
        *bias = 767 * direction(i);
    }
    for half in net.output_weights.iter_mut() {
        for weight in half.iter_mut() {
            *weight = rng.small(largest_output_weight);
        }
        half[0] = largest_output_weight;
        half[2] = -largest_output_weight;
    }
    net
}

#[test]
fn a_network_at_the_limit_scores_without_wrapping() {
    // Output weights up to 128 are the largest for which `NetEval` uses its
    // quick way of adding up the output. With 129 it must not.
    for (seed, largest_output_weight) in [(1, 128), (2, 129)] {
        let net = network_at_the_limit(seed, largest_output_weight);
        // It must be allowed, also when it comes from a file.
        let net = Network::from_bytes(&net.to_bytes()).expect("exactly at the limit is allowed");

        // The totals really do reach the edge, in both views.
        let start = Position::startpos();
        for view in [Color::White, Color::Black] {
            for i in 0..HIDDEN {
                let edge = if i % 2 == 0 { 32_767 } else { -32_767 };
                assert_eq!(exact_total(&net, &start, view, i), i128::from(edge));
                assert_eq!(net.accumulate(&start, view)[i], edge);
            }
        }

        // Two ways to play random games. One simply follows them. The other
        // returns to the start position after every single step, so its totals
        // keep swinging between the edge and wherever the game is.
        let mut follows = Comparer::new(net.clone());
        let mut swings = Comparer::new(net.clone());
        let mut seen = Seen::default();
        let mut scores = BTreeSet::new();
        random_games(&mut Rng(3_000 + seed), 12, &mut seen, |pos| {
            let score = exact_score(&net, pos);
            assert_eq!(follows.check(pos), score, "{}", pos.to_fen());
            assert_eq!(swings.check(pos), score, "{}", pos.to_fen());
            assert_eq!(swings.check(&start), exact_score(&net, &start));
            scores.insert(score);
        });
        assert!(follows.fast.workload().updates > 1_000, "{:?}", follows.fast.workload());
        assert!(swings.fast.workload().updates > 100, "{:?}", swings.fast.workload());
        assert!(scores.len() > 1_000, "only {} different scores", scores.len());
    }
}

#[test]
fn the_output_is_exact_with_the_largest_weights_a_file_can_hold() {
    let mut rng = Rng(4);
    let mut net = network_at_the_limit(5, 1);
    for weight in net.output_weights.iter_mut().flatten() {
        *weight = rng.pick(&[i16::MIN, i16::MAX]);
    }

    // With weights like these almost every score hits the cap of 20,000, and
    // the cap would hide a mistake. So for each position the output bias is
    // set to whatever brings the exact sum back to 5,019, which is a score of
    // 123: 5,019 x 400 / 16,320 = 123.01. A sum that had wrapped around would
    // give a score nowhere near that.
    let mut boards = Vec::new();
    random_games(&mut rng, STARTS.len(), &mut Seen::default(), |pos| boards.push(*pos));
    let mut largest_sum = 0;
    for pair in boards.windows(2).step_by(boards.len() / 100) {
        let sum = exact_sum(&net, &pair[1]);
        largest_sum = largest_sum.max(sum.abs());
        net.output_bias = i32::try_from(5_019 - sum / 255).expect("small enough for the file format");
        let mut eval = NetEval::new(net.clone()).unwrap();
        eval.evaluate(&pair[0]); // so that the next one is an update
        assert_eq!(eval.evaluate(&pair[1]), 123, "{}", pair[1].to_fen());
        assert_eq!(net.evaluate(&pair[1]), 123, "{}", pair[1].to_fen());
    }
    // The sums really were too big for 32 bits.
    assert!(largest_sum > 10 * i128::from(i32::MAX), "{largest_sum}");
}

#[test]
fn the_largest_possible_output_sum_is_exact() {
    // Every running total is above 255, so every one of the 256 output terms
    // is 255 x 255 x weight, all with the same sign: the largest sum there is.
    // Divided by 255 that leaves weight x 255 x 256 = weight x 65,280. The
    // output bias takes it back down to 5,019 (or up to -5,019), which is a
    // score of 123 (or -123): 5,019 x 400 / 16,320 = 123.01.
    //
    // A sum that wrapped around anywhere would be billions away from that.
    for weight in [1, 127, 128, 129, 130, 1_000, i16::MAX, -1, -127, -128, -129, -130, i16::MIN] {
        let mut net = Network::zeroed();
        net.feature_bias = [767; HIDDEN];
        for value in net.feature_weights.iter_mut().flatten() {
            *value = 1_000;
        }
        net.output_weights = [[weight; HIDDEN]; 2];
        let target = if weight > 0 { 5_019 } else { -5_019 };
        net.output_bias = target - i32::from(weight) * 65_280;
        let expected = if weight > 0 { 123 } else { -123 };

        let mut comparer = Comparer::new(Network::from_bytes(&net.to_bytes()).unwrap());
        for fen in STARTS {
            let pos = read(fen);
            assert_eq!(comparer.check(&pos), expected, "output weights {weight}, {fen}");
            assert_eq!(exact_score(&net, &pos), expected, "output weights {weight}, {fen}");
        }
    }
}

#[test]
fn a_network_one_step_beyond_the_limit_is_refused() {
    let at_the_limit = network_at_the_limit(6, 128);
    assert!(NetEval::new(at_the_limit.clone()).is_ok());
    assert!(Network::from_bytes(&at_the_limit.to_bytes()).is_ok());

    let refused = |change: &dyn Fn(&mut Network), what: &str| {
        let mut net = at_the_limit.clone();
        change(&mut net);
        assert!(NetEval::new(net.clone()).is_err(), "NetEval::new accepted {what}");
        assert!(Network::from_bytes(&net.to_bytes()).is_err(), "from_bytes accepted {what}");
    };
    let white_king_at_home = feature_index(Color::White, Color::White, PieceType::King, 4);
    refused(&|net| net.feature_bias[0] += 1, "a starting value one too high");
    refused(&|net| net.feature_bias[1] -= 1, "a starting value one too low");
    refused(&|net| net.feature_weights[white_king_at_home][126] += 1, "a weight one too high");
    refused(&|net| net.feature_weights[white_king_at_home][127] -= 1, "a weight one too low");
    // 32,768 is one too many, but this one number has no positive twin in 16
    // bits, so a careless check of its size would miss it.
    refused(
        &|net| {
            *net = Network::zeroed();
            net.feature_bias[5] = i16::MIN;
        },
        "the most negative starting value",
    );
}
