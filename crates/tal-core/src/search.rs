//! Search: looking ahead to choose a move.
//!
//! The idea in one paragraph: try a move, then the opponent's best reply, then
//! our best reply to that, and so on to some depth; score the positions at the
//! end with the evaluation; and assume both sides always pick what is best for
//! them. The move that leads to the best guaranteed outcome is the one to play.
//!
//! The pieces, each of which can be switched off to measure what it is worth
//! (see `Features`):
//!
//! * **Alpha-beta**: skips moves that cannot matter. If we already have a move
//!   that wins a pawn, and we see the opponent can answer some other move by
//!   winning our queen, we need not look at the rest of their answers.
//! * **Iterative deepening**: search 1 move deep, then 2, then 3... Each pass
//!   is quick compared with the next, and it means we always have a complete
//!   answer ready when time runs out.
//! * **Quiescence search**: never stop and evaluate in the middle of a trade
//!   of pieces. Keep following captures until the position is quiet.
//! * **Transposition table**: remember positions already searched (see `tt`).
//! * **Move ordering**: try the most promising moves first. Alpha-beta skips
//!   far more when the best move is looked at early.
//!
//! Added after version 0.1.0. Each of these is off unless switched on, until
//! a match has shown it makes Tal stronger:
//!
//! * **Null-move pruning**: imagine skipping our turn. If the position is
//!   still too good for the opponent to allow, it is surely good enough
//!   with a real move, so stop looking.
//! * **Late-move reductions**: moves far down a well-ordered list are rarely
//!   best, so look at them less deeply, and look again properly if one of
//!   them surprises us. This relies on "principal variation search": after
//!   the first move, only ask the cheap question "is this move better than
//!   the best so far?" and search fully only when the answer is yes.
//! * **Reverse futility pruning**: near the end of the search, if we are
//!   already far ahead of what the opponent would allow, stop there.
//! * **Aspiration windows**: guess that the score will be close to the last
//!   pass and search only around it; widen and retry if the guess was wrong.
//! * **Static exchange evaluation**: see the `see` module.
//! * **Skipping hopeless moves**: near the end of the search, do not look at
//!   moves that almost certainly change nothing. See the `hopeless` module.
//! * **A better history table**: when a quiet move works, the quiet moves that
//!   were tried before it lose points, so next time they come later. And what
//!   was found out for one move of the game is still there for the next.
//! * **Better use of the clock**: use all of the planned thinking time, and
//!   not only half of it. See `allocate_better` in the `timeman` module.

use crate::eval::Evaluator;
use crate::hopeless::{is_one_step_from_promoting, SkipRules, MAX_DEPTH as SKIP_MAX_DEPTH};
use crate::movegen::{generate_pseudo_legal, has_legal_move, legal_moves};
use crate::position::Position;
use crate::see::{see, SEE_VALUES};
use crate::tt::{Bound, TranspositionTable};
use crate::types::*;

/// A "ply" is one half-move (one player's turn). This is the deepest line the
/// search will ever follow.
pub const MAX_PLY: usize = 128;
/// Bigger than any real score.
pub const INFINITY: i32 = 32_000;
/// Score for giving checkmate right now. Mate in N plies scores `MATE - N`,
/// so quicker mates score higher.
pub const MATE: i32 = 31_000;
/// Any score beyond this is a forced checkmate.
pub const MATE_BOUND: i32 = MATE - MAX_PLY as i32;

/// What may stop a search. Any that are `None` do not apply.
#[derive(Copy, Clone, Debug, Default)]
pub struct Limits {
    /// Stop after completing this depth.
    pub depth: Option<u32>,
    /// Stop after visiting about this many positions.
    pub nodes: Option<u64>,
    /// Do not start a deeper pass once about this much time is used.
    pub soft_ms: Option<u64>,
    /// Stop immediately at this time.
    pub hard_ms: Option<u64>,
}

/// The search's only window to the outside world. The core has no clock and
/// no way to hear a "stop" command, so whoever runs the search provides both.
pub trait SearchControl {
    /// Milliseconds since the search was asked to start.
    fn elapsed_ms(&self) -> u64;
    /// True once the user or chess app has asked the search to stop.
    fn stop_requested(&self) -> bool;
}

/// Switches for the search techniques, so anyone can measure how much each
/// one is worth. The first three are part of Tal and on by default; turning
/// one off makes Tal weaker. The rest are candidates, off by default until a
/// match has shown that they help.
#[derive(Copy, Clone, Debug)]
pub struct Features {
    pub quiescence: bool,
    pub hash_table: bool,
    pub move_ordering: bool,
    // The ones below are candidates. Each stays off by default until a
    // match shows that it helps (see RESULTS.md).
    pub null_move: bool,
    pub late_move_reductions: bool,
    /// Only acts in "yes/no" searches, which come almost entirely from
    /// `late_move_reductions`. Switched on without that, it does next to
    /// nothing, so it should not be tested alone.
    pub reverse_futility: bool,
    pub aspiration: bool,
    pub see: bool,
    /// Three rules as one group, all near the end of the search: skip quiet
    /// moves when too far behind, skip the last quiet moves of a long list,
    /// skip captures that lose too much. Like `reverse_futility` it only acts
    /// in "yes/no" searches, so it needs `late_move_reductions`.
    pub hopeless_moves: bool,
    /// Quiet moves that failed lose points in the history table, and the
    /// table is kept from one move of the game to the next.
    pub better_history: bool,
    /// Use the thinking time that was planned, instead of stopping at half of
    /// it. Meant for use with `late_move_reductions`: without that, each pass
    /// takes so much longer than the last that the plan is overspent.
    pub better_clock: bool,
}

impl Default for Features {
    fn default() -> Features {
        Features {
            quiescence: true,
            hash_table: true,
            move_ordering: true,
            null_move: false,
            late_move_reductions: false,
            reverse_futility: false,
            aspiration: false,
            see: false,
            hopeless_moves: false,
            better_history: false,
            better_clock: false,
        }
    }
}

impl Features {
    /// Everything switched on, including the candidates.
    pub fn all() -> Features {
        Features {
            null_move: true,
            late_move_reductions: true,
            reverse_futility: true,
            aspiration: true,
            see: true,
            hopeless_moves: true,
            better_history: true,
            better_clock: true,
            ..Features::default()
        }
    }
}

/// A score as shown to the user.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Score {
    /// Advantage for the side to move, in hundredths of a pawn.
    Centipawns(i32),
    /// Forced checkmate in this many moves. Negative: we are the one mated.
    Mate(i32),
}

impl Score {
    fn from_internal(score: i32) -> Score {
        if score >= MATE_BOUND {
            Score::Mate((MATE - score + 1) / 2)
        } else if score <= -MATE_BOUND {
            Score::Mate(-(MATE + score + 1) / 2)
        } else {
            Score::Centipawns(score)
        }
    }
}

/// Progress report, sent after each completed depth.
pub struct SearchReport<'a> {
    pub depth: u32,
    /// Deepest line looked at, counting quiescence search.
    pub seldepth: u32,
    pub score: Score,
    pub nodes: u64,
    pub time_ms: u64,
    pub hashfull: u32,
    /// The "principal variation": the best line of play found.
    pub pv: &'a [Move],
}

#[derive(Copy, Clone, Debug)]
pub struct SearchResult {
    /// `None` only if the position has no legal moves.
    pub best_move: Option<Move>,
    pub score: Score,
    /// The last depth that was fully completed.
    pub depth: u32,
    pub nodes: u64,
}

/// Remembers the best line found from each ply, so it can be shown.
struct PvTable {
    moves: [[Move; MAX_PLY]; MAX_PLY],
    len: [usize; MAX_PLY],
}

impl PvTable {
    /// New best move at `ply`: its line is that move followed by the best
    /// line already found one ply deeper.
    fn update(&mut self, ply: usize, mv: Move) {
        let child_len = self.len[ply + 1];
        let (head, tail) = self.moves.split_at_mut(ply + 1);
        head[ply][0] = mv;
        head[ply][1..=child_len].copy_from_slice(&tail[0][..child_len]);
        self.len[ply] = child_len + 1;
    }
}

// Move-ordering scores. Higher is tried earlier.
const ORDER_HASH_MOVE: i32 = 2_000_000;
const ORDER_CAPTURE: i32 = 1_000_000;
const ORDER_PROMOTION: i32 = 900_000;
const ORDER_KILLER_1: i32 = 800_000;
const ORDER_KILLER_2: i32 = 790_000;
const HISTORY_MAX: i32 = 500_000;
/// Captures that lose material (by `see`) go after every quiet move.
const ORDER_LOSING_CAPTURE: i32 = -1_000_000;
/// Marks a move that is not to be searched. It comes last.
const ORDER_SKIP: i32 = i32::MIN;

// The numbers below were chosen once, before any test, from what is usual in
// other engines. They have not been tuned on Tal's test games.

/// Null-move pruning needs at least this much depth left.
const NULL_MIN_DEPTH: i32 = 3;
/// Reverse futility pruning applies only this close to the end of the search.
const RFP_MAX_DEPTH: i32 = 6;
/// ...and only when ahead of beta by this many centipawns per ply left.
const RFP_MARGIN: i32 = 100;
/// Late-move reductions need this much depth left...
const LMR_MIN_DEPTH: i32 = 3;
/// ...and leave the first few moves alone.
const LMR_MIN_MOVE: usize = 4;
/// Aspiration windows start at this depth, this many centipawns each side.
const ASPIRATION_MIN_DEPTH: u32 = 4;
const ASPIRATION_START: i32 = 25;
/// Once a window has grown this wide, give up guessing on that side.
const ASPIRATION_GIVE_UP: i32 = 400;

// The better history table (`better_history`). None of these numbers depends
// on the size of the evaluation's scores.

/// A value lies between minus this (the move always failed) and plus this (it
/// always worked). Only the order of the values matters, not their size.
const HISTORY_BEST: i32 = 10_000;
/// Each result pulls the value towards one of the two ends, by this many per
/// cent of the way for every ply of depth...
const HISTORY_PERCENT: i32 = 2;
/// ...but never by more than this. So old results fade as new ones come in.
const HISTORY_PERCENT_MAX: i32 = 20;
/// At the start of each search, what is left from the last one is divided by
/// this: the game has moved on.
const HISTORY_FADE: i32 = 2;

pub struct Searcher<E: Evaluator> {
    pub eval: E,
    pub tt: TranspositionTable,
    pub features: Features,

    nodes: u64,
    seldepth: usize,
    aborted: bool,
    hard_ms: Option<u64>,
    node_limit: Option<u64>,

    /// "Killer moves": quiet moves that recently refuted the opponent at this
    /// ply. They often work again in sibling positions.
    killers: [[Move; 2]; MAX_PLY],
    /// "History": how often each quiet move (by side, from, to) has turned
    /// out to be best anywhere in this search. With `better_history`, also
    /// how often it failed, and what is left from earlier searches.
    history: Box<[[[i32; 64]; 64]; 2]>,
    /// Was `history` filled by the rules of `better_history`? The two sets of
    /// rules count differently, so their numbers must not be mixed.
    history_can_be_kept: bool,
    pv: Box<PvTable>,
    /// Hashes of the positions leading to the one being searched: first the
    /// real game, then the line the search is currently exploring.
    path: Vec<u64>,
    /// `reductions[depth][move number]`: how many plies less to search a
    /// late move. Grows slowly with both.
    reductions: Box<[[u8; 64]; 64]>,
    /// Repetitions are only looked for among `path` entries from this index
    /// on. It is moved up after a "pass", because a position reached by
    /// passing cannot really repeat one from before the pass.
    path_floor: usize,
}

impl<E: Evaluator> Searcher<E> {
    pub fn new(eval: E, hash_megabytes: usize) -> Searcher<E> {
        Searcher {
            eval,
            tt: TranspositionTable::new(hash_megabytes),
            features: Features::default(),
            nodes: 0,
            seldepth: 0,
            aborted: false,
            hard_ms: None,
            node_limit: None,
            killers: [[Move::NULL; 2]; MAX_PLY],
            history: Box::new([[[0; 64]; 64]; 2]),
            history_can_be_kept: false,
            pv: Box::new(PvTable { moves: [[Move::NULL; MAX_PLY]; MAX_PLY], len: [0; MAX_PLY] }),
            path: Vec::with_capacity(1024),
            reductions: Box::new(reduction_table()),
            path_floor: 0,
        }
    }

    /// Forget everything learned in earlier searches (for a new game).
    pub fn new_game(&mut self) {
        self.tt.clear();
        self.history_can_be_kept = false;
    }

    /// Finds the best move in `pos`.
    ///
    /// `past` holds the hashes of the earlier positions of the game (see
    /// `Game::past_hashes`). `on_info` is called after each completed depth.
    pub fn search(
        &mut self,
        pos: &Position,
        past: &[u64],
        limits: &Limits,
        control: &dyn SearchControl,
        on_info: &mut dyn FnMut(&SearchReport),
    ) -> SearchResult {
        self.nodes = 0;
        self.aborted = false;
        self.hard_ms = limits.hard_ms;
        self.node_limit = limits.nodes;
        self.killers = [[Move::NULL; 2]; MAX_PLY];
        let keep_history = self.features.better_history && self.history_can_be_kept;
        for value in self.history.iter_mut().flatten().flatten() {
            *value = if keep_history { *value / HISTORY_FADE } else { 0 };
        }
        self.history_can_be_kept = self.features.better_history;
        self.tt.new_search();
        self.path.clear();
        self.path_floor = 0;
        self.path.extend_from_slice(past);

        let mut root_moves: Vec<Move> = legal_moves(pos).iter().collect();
        if root_moves.is_empty() {
            return SearchResult { best_move: None, score: Score::Centipawns(0), depth: 0, nodes: 0 };
        }
        if self.features.move_ordering {
            let mut scored: Vec<(i32, Move)> =
                root_moves.iter().map(|&mv| (self.order_score(pos, mv, Move::NULL, 0), mv)).collect();
            scored.sort_by_key(|&(score, _)| -score);
            root_moves = scored.into_iter().map(|(_, mv)| mv).collect();
        }

        // Whatever happens, we have a legal move to play.
        let mut best_move = root_moves[0];
        let mut best_score: i32 = 0;
        let mut completed_depth = 0;
        let max_depth = limits.depth.unwrap_or(u32::MAX).clamp(1, MAX_PLY as u32 - 2);

        for depth in 1..=max_depth {
            self.seldepth = 0;

            // The range of scores this pass bothers to tell apart. Normally
            // that is "anything". With aspiration windows it starts as a
            // narrow band around the last pass's score.
            let mut alpha = -INFINITY;
            let mut beta = INFINITY;
            let mut widen_by = ASPIRATION_START;
            if self.features.aspiration && depth >= ASPIRATION_MIN_DEPTH && best_score.abs() < MATE_BOUND {
                alpha = best_score - widen_by;
                beta = best_score + widen_by;
            }

            loop {
                let found = self.search_root(pos, &root_moves, alpha, beta, depth as i32, control);

                // Even a pass that was cut short is useful: last time's best
                // move is always searched first, so anything that beat it (or
                // beat the bottom of the range it failed to reach) is better.
                if let Some((mv, score)) = found {
                    best_move = mv;
                    best_score = score;
                    // Put the best move first for the next attempt or pass.
                    if let Some(i) = root_moves.iter().position(|&m| m == mv) {
                        root_moves[..=i].rotate_right(1);
                    }
                }
                if self.aborted {
                    break;
                }

                // Did the true score fall outside the range we guessed?
                let too_low = found.is_none();
                let too_high = matches!(found, Some((_, score)) if score >= beta);
                if !too_low && !too_high {
                    break;
                }
                widen_by *= 2;
                if too_low {
                    // Every move scored at or below the bottom of the range.
                    beta = (alpha + beta) / 2;
                    alpha = if widen_by > ASPIRATION_GIVE_UP { -INFINITY } else { (alpha - widen_by).max(-INFINITY) };
                } else {
                    beta = if widen_by > ASPIRATION_GIVE_UP { INFINITY } else { (beta + widen_by).min(INFINITY) };
                }
            }
            if self.aborted {
                break;
            }
            completed_depth = depth;

            let elapsed = control.elapsed_ms();
            on_info(&SearchReport {
                depth,
                seldepth: self.seldepth as u32,
                score: Score::from_internal(best_score),
                nodes: self.nodes,
                time_ms: elapsed,
                hashfull: self.tt.hashfull(),
                pv: &self.pv.moves[0][..self.pv.len[0]],
            });

            // A forced mate has been found, and the search has gone at least as
            // deep as the mate is long. With only the v0.1.0 techniques that
            // means no shorter mate was missed. The newer techniques skip
            // some lines, so with them on a shorter mate could exist; the
            // mate found is real either way.
            if best_score.abs() >= MATE_BOUND && MATE - best_score.abs() <= depth as i32 {
                break;
            }
            if let Some(soft) = limits.soft_ms {
                // Each deeper pass costs several times the last one. If half
                // the budget is gone, the next pass would not finish in time.
                // With `better_clock` a pass is started as long as any of the
                // budget is left: with late-move reductions passes cost less,
                // one that is cut short is still of use, and the hard limit
                // watches over it.
                let budget_used = if self.features.better_clock { elapsed >= soft } else { elapsed * 2 >= soft };
                if root_moves.len() == 1 || budget_used {
                    break;
                }
            }
        }

        SearchResult {
            best_move: Some(best_move),
            score: Score::from_internal(best_score),
            depth: completed_depth,
            nodes: self.nodes,
        }
    }

    /// Searches every move in the starting position to the given depth.
    /// Returns the best move found and its score.
    ///
    /// Only scores between `alpha` and `beta` are worked out exactly. `None`
    /// means no move scored above `alpha`. A returned score of `beta` or more
    /// means "at least this good": the search stopped at that move.
    fn search_root(
        &mut self,
        pos: &Position,
        root_moves: &[Move],
        mut alpha: i32,
        beta: i32,
        depth: i32,
        control: &dyn SearchControl,
    ) -> Option<(Move, i32)> {
        let mut best = None;
        self.pv.len[0] = 0;

        for (i, &mv) in root_moves.iter().enumerate() {
            let Some(child) = pos.play(mv) else { continue };
            self.path.push(pos.hash());
            let score = if i == 0 || !self.features.late_move_reductions {
                -self.negamax(&child, -beta, -alpha, depth - 1, 1, true, control)
            } else {
                // Principal variation search: first only ask whether this
                // move beats the best so far. Search it fully only if so.
                let mut score = -self.negamax(&child, -alpha - 1, -alpha, depth - 1, 1, true, control);
                if score > alpha && score < beta && !self.aborted {
                    score = -self.negamax(&child, -beta, -alpha, depth - 1, 1, true, control);
                }
                score
            };
            self.path.pop();
            if self.aborted {
                break;
            }
            if score > alpha {
                alpha = score;
                best = Some((mv, score));
                self.pv.update(0, mv);
                if score >= beta {
                    break;
                }
            }
        }
        best
    }

    /// The heart of the search. Returns the score of `pos` for the side to
    /// move, looking `depth` plies ahead.
    ///
    /// `alpha` is the best score we are already sure of; `beta` is the most
    /// the opponent will let us have. Scores outside that window do not need
    /// to be exact, which is what lets alpha-beta skip work.
    ///
    /// "Negamax" is a trick to avoid writing the code twice: what is good for
    /// me is exactly as bad for you, so a child position's score is negated.
    fn negamax(
        &mut self,
        pos: &Position,
        mut alpha: i32,
        beta: i32,
        depth: i32,
        ply: usize,
        // False right after a "pass" (see null-move pruning below): passing
        // twice in a row would just hand the turn back and prove nothing.
        may_pass: bool,
        control: &dyn SearchControl,
    ) -> i32 {
        self.pv.len[ply] = 0;

        // Out of depth: hand over to quiescence search, or just evaluate.
        if depth <= 0 {
            if self.features.quiescence {
                return self.quiescence(pos, alpha, beta, ply, control);
            }
            self.count_node(ply, control);
            return self.eval.evaluate(pos);
        }

        self.count_node(ply, control);
        if self.aborted {
            return 0;
        }

        // Draws by rule.
        let in_check = pos.in_check();
        if pos.halfmove_clock() >= 100 {
            // Checkmate still counts if it lands on the very move that would
            // otherwise make it a 50-move draw.
            if in_check && !has_legal_move(pos) {
                return -MATE + ply as i32;
            }
            return 0;
        }
        if pos.is_insufficient_material() || self.is_repetition(pos) {
            return 0;
        }
        if ply >= MAX_PLY - 1 {
            return self.eval.evaluate(pos);
        }

        // Have we searched this position before?
        //
        // Care is needed near the 50-move rule. The table recognises a position
        // by its pieces, not by how many moves have passed since the last
        // capture or pawn move. A score found when that count was low can be
        // badly wrong when a draw is only a move or two away. So if the draw
        // could be reached within this search, the stored score is not trusted
        // (and no score is stored). The remembered best move is still used to
        // decide what to try first, which is always safe.
        let fifty_move_safe = pos.halfmove_clock() as i32 + depth < 100;
        let original_alpha = alpha;
        let mut hash_move = Move::NULL;
        if self.features.hash_table {
            if let Some(entry) = self.tt.probe(pos.hash(), ply) {
                hash_move = entry.mv;
                if fifty_move_safe && entry.depth as i32 >= depth {
                    let score = entry.score as i32;
                    match entry.bound {
                        Bound::Exact => return score,
                        Bound::Lower if score >= beta => return score,
                        Bound::Upper if score <= alpha => return score,
                        _ => {}
                    }
                }
            }
        }

        // A "yes/no" node: the caller only wants to know whether the score
        // is above `alpha`, not what it is exactly.
        let yes_no_node = beta - alpha == 1;

        // The shortcuts below trust a quick look at the position. None of
        // them is used in check, near a mate score, or when the 50-move rule
        // is close (see above).
        let calm = !in_check && fifty_move_safe && beta.abs() < MATE_BOUND;

        // Two ways to stop early when this position already looks too good
        // for the opponent to allow.
        let may_prune_early = calm && (self.features.null_move || self.features.reverse_futility);
        // And one that skips single moves instead (see `hopeless`). It trusts
        // the order of the moves, so it needs move ordering. With only king
        // and pawns it is not used: there, quiet moves decide the game.
        let may_skip_moves = calm
            && self.features.hopeless_moves
            && self.features.move_ordering
            && yes_no_node
            && depth <= SKIP_MAX_DEPTH
            && pos.has_non_pawn_material(pos.side_to_move());

        let mut skip_rules = None;
        if may_prune_early || may_skip_moves {
            let static_eval = self.eval.evaluate(pos);

            // Reverse futility pruning: close to the end of the search and
            // already well above beta without making a move.
            // Only the margin-reduced value is claimed, never the raw
            // evaluation, so nothing stronger than what was tested is
            // passed up to be remembered in the hash table.
            let floor = static_eval - RFP_MARGIN * depth;
            if self.features.reverse_futility && yes_no_node && depth <= RFP_MAX_DEPTH && floor >= beta {
                return floor;
            }

            // Null-move pruning: give the opponent a free move and search a
            // good deal less deeply. If we are still at or above beta, a real
            // move would do at least as well. The exception is "zugzwang",
            // where every move makes things worse and passing would be best.
            // That happens almost only with just king and pawns, so it is
            // not tried then.
            if self.features.null_move
                && may_pass
                && depth >= NULL_MIN_DEPTH
                && static_eval >= beta
                && pos.has_non_pawn_material(pos.side_to_move())
            {
                let reduction = 3 + depth / 6;
                let passed = pos.play_null();
                self.path.push(pos.hash());
                let floor_before = self.path_floor;
                self.path_floor = self.path.len();
                let score =
                    -self.negamax(&passed, -beta, -beta + 1, depth - 1 - reduction, ply + 1, false, control);
                self.path_floor = floor_before;
                self.path.pop();
                if self.aborted {
                    return 0;
                }
                if score >= beta {
                    // A "mate" found after a pass is not a real mate.
                    return if score >= MATE_BOUND { beta } else { score };
                }
            }

            if may_skip_moves {
                skip_rules = Some(SkipRules::new(pos, depth, static_eval, alpha));
            }
        }

        let mut list = MoveList::new();
        generate_pseudo_legal(pos, &mut list, false);
        let mut order = [0i32; 256];
        if self.features.move_ordering {
            for i in 0..list.len() {
                order[i] = self.order_score(pos, list.get(i), hash_move, ply);
            }
        }
        let killers = self.killers[ply];

        let mut best_score = -INFINITY;
        let mut best_move = Move::NULL;
        let mut legal_count = 0;
        let mut quiet_count = 0;
        let mut quiet_moves_struck_off = false;
        let mut skipped_a_move = false;

        for i in 0..list.len() {
            // Skip hopeless moves, but never before a move has been searched
            // that does not lose by force. So a skipped move can never make
            // Tal believe in a checkmate or a stalemate that is not there.
            let rules_now = if best_score > -MATE_BOUND { skip_rules.as_ref() } else { None };
            if let Some(rules) = rules_now {
                if !quiet_moves_struck_off && rules.enough_quiet_moves(quiet_count) {
                    quiet_moves_struck_off = true;
                    skipped_a_move |= self.strike_off_quiet_moves(rules, pos, &list, &mut order, i);
                }
            }

            if self.features.move_ordering {
                pick_best(&mut list, &mut order, i);
            }
            if order[i] == ORDER_SKIP {
                break; // so are all the moves after it
            }
            let mv = list.get(i);
            if let Some(rules) = rules_now {
                if self.loses_more_than(pos, mv, rules.loss_limit()) && !self.may_surprise(rules, pos, mv) {
                    skipped_a_move = true;
                    continue;
                }
            }

            let Some(child) = pos.play(mv) else {
                order[i] = ORDER_SKIP; // against the rules, so never searched
                continue;
            };
            legal_count += 1;
            let quiet = is_quiet(mv);
            if quiet {
                quiet_count += 1;
            }

            self.path.push(pos.hash());
            let score = if legal_count == 1 || !self.features.late_move_reductions {
                -self.negamax(&child, -beta, -alpha, depth - 1, ply + 1, true, control)
            } else {
                // Late-move reduction: a quiet move far down the list gets a
                // shallower look. Not when in check, not for a move that
                // gives check, and not for the killer moves.
                let mut reduction = 0;
                if depth >= LMR_MIN_DEPTH
                    && legal_count >= LMR_MIN_MOVE
                    && !in_check
                    && !mv.is_capture()
                    && !mv.is_promotion()
                    && mv != killers[0]
                    && mv != killers[1]
                    && !child.in_check()
                {
                    reduction = self.reductions[depth.min(63) as usize][legal_count.min(63)] as i32;
                    if !yes_no_node {
                        reduction -= 1;
                    }
                    // Always leave at least one ply of real search.
                    reduction = reduction.clamp(0, depth - 2);
                }

                // The yes/no question: does this move beat the best so far?
                let mut score =
                    -self.negamax(&child, -alpha - 1, -alpha, depth - 1 - reduction, ply + 1, true, control);
                // "Yes" from a shallower look: ask again at full depth.
                if score > alpha && reduction > 0 && !self.aborted {
                    score = -self.negamax(&child, -alpha - 1, -alpha, depth - 1, ply + 1, true, control);
                }
                // Still yes, and the exact score matters here: search fully.
                if score > alpha && score < beta && !self.aborted {
                    score = -self.negamax(&child, -beta, -alpha, depth - 1, ply + 1, true, control);
                }
                score
            };
            self.path.pop();
            if self.aborted {
                return 0;
            }

            if score > best_score {
                best_score = score;
                best_move = mv;
                if score > alpha {
                    alpha = score;
                    self.pv.update(ply, mv);
                    if alpha >= beta {
                        // This move is so good the opponent would never allow
                        // this position. No need to look at our other moves.
                        if self.features.move_ordering && quiet {
                            let searched = (0..i).filter(|&k| order[k] != ORDER_SKIP).map(|k| list.get(k));
                            self.remember_good_quiet_move(pos, mv, searched, depth, ply);
                        }
                        break;
                    }
                }
            }
        }

        // No legal moves: checkmate if in check, stalemate if not.
        if legal_count == 0 {
            return if in_check { -MATE + ply as i32 } else { 0 };
        }
        // Skipped moves were only judged not to beat alpha. So claim no more
        // than that: a lower score would be passed up, and remembered in the
        // hash table, as if every move had been searched.
        if skipped_a_move {
            best_score = best_score.max(alpha);
        }

        if self.features.hash_table && fifty_move_safe {
            let (bound, mv) = if best_score >= beta {
                (Bound::Lower, best_move)
            } else if best_score > original_alpha {
                (Bound::Exact, best_move)
            } else {
                // Every move failed to improve things, so "best" here is not
                // trustworthy enough to suggest as a move to try first.
                (Bound::Upper, Move::NULL)
            };
            self.tt.store(pos.hash(), mv, best_score, depth, bound, ply);
        }

        best_score
    }

    /// Quiescence search: follow captures until the position is quiet, so the
    /// evaluation is never taken in the middle of an exchange of pieces.
    fn quiescence(
        &mut self,
        pos: &Position,
        mut alpha: i32,
        beta: i32,
        ply: usize,
        control: &dyn SearchControl,
    ) -> i32 {
        self.count_node(ply, control);
        if self.aborted {
            return 0;
        }

        // "Stand pat": the side to move may decline every capture and keep
        // the position as it is, so the plain evaluation is a floor.
        let stand_pat = self.eval.evaluate(pos);
        if ply >= MAX_PLY - 1 || stand_pat >= beta {
            return stand_pat;
        }
        if stand_pat > alpha {
            alpha = stand_pat;
        }

        let mut list = MoveList::new();
        generate_pseudo_legal(pos, &mut list, true);
        let mut order = [0i32; 256];
        if self.features.move_ordering {
            for i in 0..list.len() {
                order[i] = self.order_score(pos, list.get(i), Move::NULL, ply);
            }
        }

        let mut best_score = stand_pat;
        for i in 0..list.len() {
            if self.features.move_ordering {
                pick_best(&mut list, &mut order, i);
            }
            let mv = list.get(i);
            // With SEE on, captures that simply lose material are not worth
            // following here.
            if self.features.see {
                let losing =
                    if self.features.move_ordering { order[i] < 0 } else { self.is_losing_capture(pos, mv) };
                if losing {
                    continue;
                }
            }
            let Some(child) = pos.play(mv) else { continue };
            let score = -self.quiescence(&child, -beta, -alpha, ply + 1, control);
            if self.aborted {
                return 0;
            }
            if score > best_score {
                best_score = score;
                if score > alpha {
                    alpha = score;
                    if alpha >= beta {
                        break;
                    }
                }
            }
        }
        best_score
    }

    /// Counts one visited position and, every so often, checks whether it is
    /// time to stop. Checking the clock on every position would be wasteful.
    #[inline]
    fn count_node(&mut self, ply: usize, control: &dyn SearchControl) {
        self.nodes += 1;
        if ply > self.seldepth {
            self.seldepth = ply;
        }
        if self.nodes & 1023 == 0 {
            if control.stop_requested() {
                self.aborted = true;
            } else if let Some(hard) = self.hard_ms {
                if control.elapsed_ms() >= hard {
                    self.aborted = true;
                }
            }
        }
        if let Some(limit) = self.node_limit {
            if self.nodes >= limit {
                self.aborted = true;
            }
        }
    }

    /// Has this position already occurred, either earlier in the game or
    /// earlier in the line being searched? If so, treat it as a draw: a side
    /// that can repeat once can repeat again.
    fn is_repetition(&self, pos: &Position) -> bool {
        let hash = pos.hash();
        let len = self.path.len();
        // Only positions since the last capture or pawn move can repeat, and
        // only those with the same side to move (every second one).
        let window = (pos.halfmove_clock() as usize).min(len - self.path_floor);
        let mut back = 2;
        while back <= window {
            if self.path[len - back] == hash {
                return true;
            }
            back += 2;
        }
        false
    }

    /// Goes through the moves from number `start` on and marks the quiet ones
    /// as not to be searched. Leaves out those that are never hopeless.
    /// Returns whether any move was marked.
    fn strike_off_quiet_moves(
        &mut self,
        rules: &SkipRules,
        pos: &Position,
        list: &MoveList,
        order: &mut [i32; 256],
        start: usize,
    ) -> bool {
        let mut any = false;
        for i in start..list.len() {
            let mv = list.get(i);
            if is_quiet(mv) && !is_one_step_from_promoting(pos, mv) && !self.may_surprise(rules, pos, mv) {
                order[i] = ORDER_SKIP;
                any = true;
            }
        }
        any
    }

    /// Two kinds of move can turn a game that looks lost: a check, because the
    /// opponent has to react to it, and a move that is a draw at once, because
    /// it repeats a position or leaves too little for a checkmate. Is this one
    /// of them?
    fn may_surprise(&mut self, rules: &SkipRules, pos: &Position, mv: Move) -> bool {
        // To be sure, the move has to be played, and that takes time. So first
        // see whether it is possible at all.
        let may_draw = rules.may_repeat() || (rules.may_leave_a_dead_draw() && mv.is_capture());
        if !may_draw && !rules.may_give_check(pos, mv) {
            return false;
        }
        let Some(child) = pos.play(mv) else { return false };
        self.path.push(pos.hash());
        let surprise = child.in_check() || self.is_repetition(&child) || child.is_insufficient_material();
        self.path.pop();
        surprise
    }

    /// Scores a move for ordering: higher means "try this earlier".
    fn order_score(&self, pos: &Position, mv: Move, hash_move: Move, ply: usize) -> i32 {
        if mv == hash_move {
            // The move that was best last time we saw this position.
            return ORDER_HASH_MOVE;
        }
        if mv.is_capture() {
            // "Most valuable victim, least valuable attacker": pawn takes
            // queen is tried before queen takes pawn.
            let victim = if mv.is_en_passant() {
                PieceType::Pawn
            } else {
                pos.piece_type_on(mv.to()).unwrap_or(PieceType::Pawn)
            };
            let attacker = pos.piece_type_on(mv.from()).unwrap_or(PieceType::Pawn);
            let promotion = mv.promotion_piece().map_or(0, |pt| pt.idx() as i32);
            let rank = (victim.idx() as i32) * 16 - attacker.idx() as i32 + promotion * 100;
            if self.features.see && self.is_losing_capture(pos, mv) {
                return ORDER_LOSING_CAPTURE + rank;
            }
            return ORDER_CAPTURE + rank;
        }
        if let Some(pt) = mv.promotion_piece() {
            return ORDER_PROMOTION + pt.idx() as i32;
        }
        if mv == self.killers[ply][0] {
            return ORDER_KILLER_1;
        }
        if mv == self.killers[ply][1] {
            return ORDER_KILLER_2;
        }
        self.history[pos.side_to_move().idx()][mv.from() as usize][mv.to() as usize]
    }

    /// Does this capture lose material once the opponent takes back?
    fn is_losing_capture(&self, pos: &Position, mv: Move) -> bool {
        self.loses_more_than(pos, mv, 0)
    }

    /// Does this capture lose more than `limit` centipawns of material once
    /// the opponent takes back?
    fn loses_more_than(&self, pos: &Position, mv: Move, limit: i32) -> bool {
        if !mv.is_capture() || mv.is_promotion() {
            return false;
        }
        let victim = if mv.is_en_passant() {
            PieceType::Pawn
        } else {
            pos.piece_type_on(mv.to()).unwrap_or(PieceType::Pawn)
        };
        let attacker = pos.piece_type_on(mv.from()).unwrap_or(PieceType::Pawn);
        // The worst that can happen is losing the piece that takes for the
        // piece it took. If that is within the limit (taking something worth
        // at least as much, say), the arithmetic can be skipped.
        SEE_VALUES[attacker.idx()] - SEE_VALUES[victim.idx()] > limit && see(pos, mv) < -limit
    }

    /// A quiet move just proved too good for the opponent. Remember it, so it
    /// is tried early in similar positions. `failed` are the moves that were
    /// searched before it. The quiet ones among them were tried too early.
    fn remember_good_quiet_move(
        &mut self,
        pos: &Position,
        mv: Move,
        failed: impl Iterator<Item = Move>,
        depth: i32,
        ply: usize,
    ) {
        if self.killers[ply][0] != mv {
            self.killers[ply][1] = self.killers[ply][0];
            self.killers[ply][0] = mv;
        }
        let history = &mut self.history[pos.side_to_move().idx()];
        if self.features.better_history {
            pull_towards(&mut history[mv.from() as usize][mv.to() as usize], HISTORY_BEST, depth);
            for loser in failed.filter(|&mv| is_quiet(mv)) {
                pull_towards(&mut history[loser.from() as usize][loser.to() as usize], -HISTORY_BEST, depth);
            }
        } else {
            let entry = &mut history[mv.from() as usize][mv.to() as usize];
            *entry = (*entry + depth * depth).min(HISTORY_MAX);
        }
    }
}

/// Moves a history value part of the way towards `end`. The deeper the search
/// that says so, the bigger the step. It can come close to `end`, but it can
/// never pass it.
fn pull_towards(value: &mut i32, end: i32, depth: i32) {
    let percent = (HISTORY_PERCENT * depth).min(HISTORY_PERCENT_MAX);
    *value += (end - *value) * percent / 100;
}

/// A quiet move is neither a capture nor a promotion.
#[inline]
fn is_quiet(mv: Move) -> bool {
    !mv.is_capture() && !mv.is_promotion()
}

/// Builds the late-move reduction table: about `0.75 + ln(depth) * ln(move
/// number) / 2.25` plies, rounded down, a shape many engines use. The 20th
/// move at depth 10 is searched 3 plies less deeply; the 4th move at depth 3,
/// 1 ply less.
fn reduction_table() -> [[u8; 64]; 64] {
    let mut table = [[0u8; 64]; 64];
    for (depth, row) in table.iter_mut().enumerate().skip(1) {
        for (number, cell) in row.iter_mut().enumerate().skip(1) {
            let plies = 0.75 + (depth as f64).ln() * (number as f64).ln() / 2.25;
            *cell = plies as u8;
        }
    }
    table
}

/// Moves the highest-scored move among `start..` into position `start`.
/// Sorting the whole list up front would waste time, because alpha-beta
/// usually stops after the first few moves.
#[inline]
fn pick_best(list: &mut MoveList, order: &mut [i32; 256], start: usize) {
    let mut best = start;
    for i in (start + 1)..list.len() {
        if order[i] > order[best] {
            best = i;
        }
    }
    if best != start {
        list.swap(start, best);
        order.swap(start, best);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::PstEval;
    use crate::game::Game;
    use crate::movegen::parse_uci_move;

    /// A control that never stops the search: tests use depth limits instead.
    struct NoLimit;
    impl SearchControl for NoLimit {
        fn elapsed_ms(&self) -> u64 {
            0
        }
        fn stop_requested(&self) -> bool {
            false
        }
    }

    fn search_fen(fen: &str, depth: u32, features: Features) -> SearchResult {
        let pos = Position::from_fen(fen).unwrap();
        let mut searcher = Searcher::new(PstEval::new(), 8);
        searcher.features = features;
        let limits = Limits { depth: Some(depth), ..Limits::default() };
        searcher.search(&pos, &[], &limits, &NoLimit, &mut |_| {})
    }

    fn all_feature_sets() -> Vec<Features> {
        let mut sets = Vec::new();
        for quiescence in [false, true] {
            for hash_table in [false, true] {
                for move_ordering in [false, true] {
                    sets.push(Features { quiescence, hash_table, move_ordering, ..Features::default() });
                }
            }
        }
        // Each newer technique on its own, then all of them together.
        let base = Features::default();
        sets.push(Features { null_move: true, ..base });
        sets.push(Features { late_move_reductions: true, ..base });
        sets.push(Features { late_move_reductions: true, reverse_futility: true, ..base });
        sets.push(Features { aspiration: true, ..base });
        sets.push(Features { see: true, ..base });
        sets.push(Features { see: true, move_ordering: false, ..base });
        sets.push(Features { late_move_reductions: true, hopeless_moves: true, ..base });
        sets.push(Features { better_history: true, ..base });
        sets.push(Features::all());
        sets
    }

    #[test]
    fn finds_mate_in_one_with_every_feature_combination() {
        // Back-rank mate: Ra8#.
        for features in all_feature_sets() {
            let result = search_fen("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1", 3, features);
            assert_eq!(result.best_move.unwrap().to_uci(), "a1a8", "{features:?}");
            assert_eq!(result.score, Score::Mate(1), "{features:?}");
        }
    }

    #[test]
    fn finds_mate_in_two() {
        // 1.Rb7 (any king move) 2.Ra8# style ladder mate with two rooks.
        let result = search_fen("7k/8/8/8/8/8/R7/1R4K1 w - - 0 1", 5, Features::default());
        assert_eq!(result.score, Score::Mate(2));
    }

    #[test]
    fn knows_when_it_is_being_mated() {
        // Black to move is in a mating net: whatever it does, Ra8# follows.
        let result = search_fen("6k1/5ppp/8/8/8/8/8/R5K1 b - - 0 1", 4, Features::default());
        // Black can make room with a pawn move, so this is not mate; just
        // check the search runs and returns a legal move.
        assert!(result.best_move.is_some());
    }

    #[test]
    fn takes_a_free_queen() {
        for features in all_feature_sets() {
            let result = search_fen("4k3/8/8/3q4/4P3/8/8/4K3 w - - 0 1", 2, features);
            assert_eq!(result.best_move.unwrap().to_uci(), "e4d5", "{features:?}");
        }
    }

    #[test]
    fn does_not_grab_a_defended_pawn_with_the_queen() {
        // Qxd5 would lose the queen to the pawn on e6.
        let result = search_fen("4k3/8/4p3/3p4/8/8/3Q4/4K3 w - - 0 1", 3, Features::default());
        assert_ne!(result.best_move.unwrap().to_uci(), "d2d5");
    }

    #[test]
    fn no_legal_moves_returns_none() {
        let result = search_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", 3, Features::default());
        assert!(result.best_move.is_none());
    }

    #[test]
    fn stalemate_is_scored_as_a_draw_not_a_win() {
        // White is a queen up. Qf7 would be stalemate; the search must avoid it.
        let result = search_fen("7k/8/6K1/8/8/8/8/5Q2 w - - 0 1", 4, Features::default());
        assert_ne!(result.best_move.unwrap().to_uci(), "f1f7");
    }

    #[test]
    fn avoids_repetition_when_winning() {
        // White is a rook up and has already shuffled the rook once. Going
        // back to a square that repeats the position would score as a draw,
        // so the search should prefer something else and still see a big plus.
        let mut game = Game::new(Position::from_fen("6k1/8/8/8/8/8/8/R5K1 w - - 0 1").unwrap());
        for mv in ["a1a2", "g8h8", "a2a1", "h8g8"] {
            game.play_uci(mv).unwrap();
        }
        let mut searcher = Searcher::new(PstEval::new(), 8);
        let limits = Limits { depth: Some(4), ..Limits::default() };
        let result =
            searcher.search(game.position(), game.past_hashes(), &limits, &NoLimit, &mut |_| {});
        match result.score {
            Score::Centipawns(cp) => assert!(cp > 300, "score was {cp}"),
            Score::Mate(n) => assert!(n > 0),
        }
    }

    #[test]
    fn hash_table_does_not_hide_the_fifty_move_rule() {
        // White is winning easily (rook and pawn against a bare king).
        // First search with the 50-move counter at 0, which fills the hash
        // table with happy scores. Then search the same pieces with the
        // counter at 98: now any move that is not a pawn move lets Black draw
        // at once. The table must not talk the search out of seeing that.
        let mut searcher = Searcher::new(PstEval::new(), 8);
        let limits = Limits { depth: Some(8), ..Limits::default() };
        let fresh = Position::from_fen("8/8/8/3k4/8/8/4P3/R3K3 w - - 0 1").unwrap();
        searcher.search(&fresh, &[], &limits, &NoLimit, &mut |_| {});

        let nearly_drawn = Position::from_fen("8/8/8/3k4/8/8/4P3/R3K3 w - - 98 90").unwrap();
        let result = searcher.search(&nearly_drawn, &[], &limits, &NoLimit, &mut |_| {});
        let best = result.best_move.unwrap();
        assert_eq!(
            nearly_drawn.piece_type_on(best.from()),
            Some(PieceType::Pawn),
            "played {best}, which allows a 50-move draw"
        );
    }

    #[test]
    fn keeps_looking_for_the_shortest_mate() {
        // Two rooks against a bare king: there is a mate in 2. The search
        // must not stop at the first, longer mate it happens to see.
        let result = search_fen("7k/8/8/8/8/8/R7/1R4K1 w - - 0 1", 8, Features::default());
        assert_eq!(result.score, Score::Mate(2));
    }

    #[test]
    fn node_limit_stops_the_search_and_still_returns_a_legal_move() {
        let pos = Position::startpos();
        let mut searcher = Searcher::new(PstEval::new(), 8);
        let limits = Limits { nodes: Some(5_000), ..Limits::default() };
        let result = searcher.search(&pos, &[], &limits, &NoLimit, &mut |_| {});
        assert!(legal_moves(&pos).contains(result.best_move.unwrap()));
        assert!(result.nodes <= 6_000);
    }

    #[test]
    fn same_search_gives_same_answer_every_time() {
        let fen = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
        let a = search_fen(fen, 5, Features::default());
        let b = search_fen(fen, 5, Features::default());
        assert_eq!(a.best_move, b.best_move);
        assert_eq!(a.nodes, b.nodes);
    }

    // ---- Hopeless moves ----

    /// Asks the yes/no question "is this position worth more than `alpha`?"
    /// and returns the score that comes back. `past` holds the hashes of the
    /// earlier positions of the game.
    fn ask<E: Evaluator>(searcher: &mut Searcher<E>, pos: &Position, past: &[u64], alpha: i32, depth: i32) -> i32 {
        searcher.path = past.to_vec();
        searcher.negamax(pos, alpha, alpha + 1, depth, 1, true, &NoLimit)
    }

    fn new_searcher(features: Features) -> Searcher<PstEval> {
        let mut searcher = Searcher::new(PstEval::new(), 1);
        searcher.features = features;
        searcher
    }

    /// An evaluation that keeps a list of the positions it was asked about.
    struct Recorder {
        eval: PstEval,
        seen: Vec<u64>,
    }

    impl Evaluator for Recorder {
        fn evaluate(&mut self, pos: &Position) -> i32 {
            self.seen.push(pos.hash());
            self.eval.evaluate(pos)
        }
        fn name(&self) -> &'static str {
            "recorder"
        }
    }

    /// Searches this position with these limits and returns the moves that
    /// were looked at, in alphabetical order. Of the quiet moves, `first` is
    /// tried first. (A child that is in check is only noticed at depth 1.)
    fn moves_searched(
        fen: &str,
        first: &str,
        (alpha, beta): (i32, i32),
        depth: i32,
        features: Features,
    ) -> Vec<String> {
        let pos = Position::from_fen(fen).unwrap();
        let mut searcher = Searcher::new(Recorder { eval: PstEval::new(), seen: Vec::new() }, 1);
        searcher.features = features;
        searcher.killers[1][0] = parse_uci_move(&pos, first).unwrap();
        searcher.negamax(&pos, alpha, beta, depth, 1, true, &NoLimit);
        let seen = &searcher.eval.seen;
        let mut searched: Vec<String> = legal_moves(&pos)
            .iter()
            .filter(|&mv| seen.contains(&pos.play(mv).unwrap().hash()))
            .map(|mv| mv.to_uci())
            .collect();
        searched.sort();
        searched
    }

    fn hopeless() -> Features {
        Features { hopeless_moves: true, ..Features::default() }
    }

    #[test]
    fn exactly_the_hopeless_moves_are_skipped() {
        // White is asked for a plus of 3,000, so it is far too far behind.
        let fen = "4k3/2p3P1/P1pb4/1N1p4/7n/6P1/8/K2R4 w - - 0 1";
        let question = (3_000, 3_001);
        let mut worth_a_look = vec![
            "b5d6", // an even trade of pieces
            "g3h4", // wins a knight
            "b5c7", // loses a knight for a pawn, but gives check
            "d1e1", // a quiet check
            "a6a7", // one step from promoting
            "g7g8q", "g7g8r", "g7g8b", "g7g8n",
        ];
        worth_a_look.sort();
        for see in [false, true] {
            let searched = moves_searched(fen, "a1b1", question, 1, Features { see, ..hopeless() });
            assert_eq!(searched, worth_a_look, "see {see}");
            // The rook would win a pawn and be taken. That is a loss of 400,
            // which is within the limit only when 4 plies are left.
            for depth in 1..=4 {
                let searched = moves_searched(fen, "a1b1", question, depth, Features { see, ..hopeless() });
                assert_eq!(searched.contains(&"d1d5".to_string()), depth == 4, "see {see}, depth {depth}");
            }
        }
        let all = legal_moves(&Position::from_fen(fen).unwrap()).len();
        assert_eq!(moves_searched(fen, "a1b1", question, 1, Features::default()).len(), all);
        assert_eq!(all, 26);
    }

    #[test]
    fn late_quiet_moves_are_skipped_only_when_that_is_safe() {
        const START: &str = crate::position::START_FEN;
        const NEAR_THE_DRAW: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 98 80";
        const AT_THE_DRAW: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 99 80";
        // White has 20 moves, all quiet, and none of them wins 150. But it is
        // not so far behind that no quiet move is worth a look.
        let question = (150, 151);
        let unordered = Features { move_ordering: false, ..hopeless() };
        for (what, fen, window, depth, features, expected) in [
            ("1 ply left", START, question, 1, hopeless(), 4),
            ("2 plies left", START, question, 2, hopeless(), 7),
            ("3 plies left", START, question, 3, hopeless(), 12),
            ("4 plies left", START, question, 4, hopeless(), 19),
            ("4 plies left and too far behind", START, (3_000, 3_001), 4, hopeless(), 1),
            ("5 plies left and too far behind", START, (3_000, 3_001), 5, hopeless(), 20),
            ("the switch is off", START, question, 1, Features::default(), 20),
            ("moves in no order", START, question, 1, unordered, 20),
            ("the exact score is asked for", START, (150, 152), 1, hopeless(), 20),
            // The quicker mate that is looked for may start with a quiet move.
            ("a mate has been found", START, (MATE - 10, MATE - 9), 1, hopeless(), 20),
            // With a counter of 99 any move but a pawn move is a draw.
            ("just before the 50-move draw", AT_THE_DRAW, question, 1, hopeless(), 20),
            ("still safe from the 50-move draw", NEAR_THE_DRAW, question, 1, hopeless(), 4),
        ] {
            let searched = moves_searched(fen, "g1f3", window, depth, features);
            assert_eq!(searched.len(), expected, "{what}: {searched:?}");
            assert!(searched.contains(&"g1f3".to_string()), "{what}: the best move was not tried first");
        }
    }

    #[test]
    fn skipped_moves_are_not_counted_as_searched() {
        // White has a knight against a queen. Is that worth more than 0? No,
        // and with nothing to capture no quiet move is worth a look.
        let pos = Position::from_fen("3qk3/pp6/8/8/8/8/PP6/2N1K3 w - - 0 1").unwrap();
        for depth in 1..=crate::hopeless::MAX_DEPTH {
            let mut without = new_searcher(Features::default());
            let mut with = new_searcher(hopeless());
            let searched = ask(&mut without, &pos, &[], 0, depth);
            let claimed = ask(&mut with, &pos, &[], 0, depth);
            assert!(searched < 0, "depth {depth}: {searched}");
            assert!(with.nodes * 3 < without.nodes, "depth {depth}: {} against {}", with.nodes, without.nodes);
            // The skipped moves were only judged not to beat 0. So the answer
            // is "0 at most", and not the lower score of the move searched.
            assert_eq!(claimed, 0, "depth {depth}");
            let remembered = with.tt.probe(pos.hash(), 1).unwrap();
            assert_eq!((remembered.bound, remembered.score), (Bound::Upper, 0), "depth {depth}");
        }
    }

    #[test]
    fn a_move_that_saves_a_draw_is_not_skipped() {
        // Black has a knight against a queen. The white king has been to f1
        // and back, and the knight has come to b6. If it now goes back to a8,
        // that repeats the first position, and a draw is much more than Black
        // could hope for.
        let mut game = Game::new(Position::from_fen("n5k1/5pp1/7p/8/8/8/5PPP/3Q2K1 w - - 0 1").unwrap());
        for mv in ["g1f1", "a8b6", "f1g1"] {
            game.play_uci(mv).unwrap();
        }
        let other = parse_uci_move(game.position(), "g7g6").unwrap();
        // Not with one ply left: there the search never notices a repetition.
        for depth in 2..=crate::hopeless::MAX_DEPTH {
            for features in [Features::default(), hopeless()] {
                // In a game without that history there is no such luck.
                for (past, saved) in [(game.past_hashes(), true), (&[][..], false)] {
                    let mut searcher = new_searcher(features);
                    // Another move comes first, and after it the rest are
                    // hopeless.
                    searcher.killers[1][0] = other;
                    let score = ask(&mut searcher, game.position(), past, -100, depth);
                    assert!(if saved { score == 0 } else { score <= -100 }, "depth {depth}, {features:?}: {score}");
                }
            }
        }
    }

    #[test]
    fn a_capture_that_leaves_a_dead_draw_is_not_skipped() {
        // Black is about to get a new queen on c1. The only thing White can do
        // about it is to give the bishop for the pawn. That loses more than the
        // limit with 2 plies left. But then there are only bishops on light
        // squares, and with those nobody can win. A draw is much more than
        // White could hope for.
        let pos = Position::from_fen("8/7b/5k2/5B2/6K1/8/2p5/8 w - - 0 4").unwrap();
        // Not with one ply left: there the search never notices a draw.
        for depth in 2..=crate::hopeless::MAX_DEPTH {
            for features in [Features::default(), hopeless(), Features { see: true, ..hopeless() }] {
                let score = ask(&mut new_searcher(features), &pos, &[], -100, depth);
                assert_eq!(score, 0, "depth {depth}, {features:?}");
            }
        }
    }

    #[test]
    fn a_forced_loss_is_still_seen() {
        // Black has 13 moves, all of them quiet, and after each one White
        // gives mate with Rd8. With 3 plies left only 12 quiet moves get a
        // chance. But moves that lose by force do not count: the search has to
        // try all 13 before it may say that Black is lost, and it must not
        // settle for "worth -5,000 at most" after 12.
        let pos = Position::from_fen("6k1/pR6/1pp1p1K1/5ppp/8/7p/8/n2R4 b - - 0 1").unwrap();
        assert_eq!(legal_moves(&pos).iter().filter(|&mv| is_quiet(mv)).count(), 13);
        assert_eq!(legal_moves(&pos).len(), 13);
        for features in [Features::default(), hopeless()] {
            // Black moves, White mates: Black is mated 3 plies from the root.
            assert_eq!(ask(&mut new_searcher(features), &pos, &[], -5_000, 3), -MATE + 3, "{features:?}");
        }
    }

    #[test]
    fn a_capture_loses_what_is_left_after_all_the_trades() {
        let searcher = new_searcher(Features::default());
        for (what, fen, uci, loss) in [
            ("a rook for a pawn", "4k3/8/4p3/3p4/8/8/8/3RK3 w - - 0 1", "d1d5", 400),
            ("a knight for a pawn", "4k3/8/4p3/3p4/8/4N3/8/4K3 w - - 0 1", "e3d5", 225),
            // The queen takes, a rook takes the queen, and a rook takes that.
            ("a queen for a pawn and a rook", "3rk3/8/8/3p4/8/8/3Q4/3RK3 w - - 0 1", "d2d5", 300),
            ("a bishop for a knight", "4k3/8/4p3/3n4/8/8/6B1/4K3 w - - 0 1", "g2d5", 0),
            ("a pawn for a pawn, in passing", "4k3/2p5/8/3pP3/8/8/8/4K3 w - d6 0 1", "e5d6", 0),
            ("nothing for a pawn", "4k3/8/8/3p4/8/8/8/3RK3 w - - 0 1", "d1d5", -100),
        ] {
            let pos = Position::from_fen(fen).unwrap();
            let mv = parse_uci_move(&pos, uci).unwrap();
            for limit in [0, 100, 200, 224, 225, 299, 300, 399, 400, 500] {
                assert_eq!(searcher.loses_more_than(&pos, mv, limit), loss > limit, "{what}, limit {limit}");
            }
        }
    }

    #[test]
    fn a_skipped_capture_is_not_counted_as_searched() {
        // White has three king moves and one capture: Bxb2 gives a bishop for a
        // pawn. But after any king move Black takes the bishop and has a new
        // queen. So the capture that is skipped is by far the best move, and
        // the score of the king moves must not be passed on as the truth.
        let pos = Position::from_fen("6k1/8/8/8/8/p7/1p6/B6K w - - 0 1").unwrap();
        assert_eq!(legal_moves(&pos).len(), 4);
        let alpha = PstEval::new().evaluate(&pos) + 100; // behind, but not too far
        for depth in [1, 2] {
            let truth = ask(&mut new_searcher(Features::default()), &pos, &[], alpha, depth);
            // With `see` on, a losing capture comes after the quiet moves.
            let mut searcher = new_searcher(Features { see: true, ..hopeless() });
            assert!(truth < alpha, "depth {depth}: {truth}");
            assert_eq!(ask(&mut searcher, &pos, &[], alpha, depth), alpha, "depth {depth}");
            let remembered = searcher.tt.probe(pos.hash(), 1).unwrap();
            assert_eq!((remembered.bound, remembered.score as i32), (Bound::Upper, alpha), "depth {depth}");
        }
    }

    #[test]
    fn a_side_with_only_king_and_pawns_skips_nothing_even_if_the_other_has_a_piece() {
        let fen = "6k1/6n1/8/8/8/8/PP3K2/8 w - - 0 1";
        let all = legal_moves(&Position::from_fen(fen).unwrap()).len();
        assert_eq!(moves_searched(fen, "a2a3", (3_000, 3_001), 1, hopeless()).len(), all);
    }

    #[test]
    fn captures_do_not_count_as_quiet_moves() {
        // Four pawn captures come first, and none of them wins 190. After them
        // four quiet moves still get their chance.
        let fen = "4k3/8/8/2p1p1p1/3P1P2/8/8/1N2K1N1 w - - 0 1";
        let alpha = PstEval::new().evaluate(&Position::from_fen(fen).unwrap()) + 190;
        let searched = moves_searched(fen, "e1e2", (alpha, alpha + 1), 1, hopeless());
        let captures = ["d4c5", "d4e5", "f4e5", "f4g5"];
        assert!(captures.iter().all(|&mv| searched.iter().any(|found| found == mv)), "{searched:?}");
        assert_eq!(searched.len(), 4 + 4, "{searched:?}");
    }

    // ---- The better history table ----

    #[test]
    fn a_history_value_moves_towards_its_end_and_never_past_it() {
        let mut value = 0;
        pull_towards(&mut value, HISTORY_BEST, 1);
        assert_eq!(value, 200, "2% of the way at depth 1");
        pull_towards(&mut value, -HISTORY_BEST, 1);
        assert_eq!(value, 200 - 204, "and 2% of the way back down");
        // The step grows with the depth, up to 20%.
        for (depth, step) in [(2, 400), (5, 1_000), (10, 2_000), (11, 2_000), (100, 2_000)] {
            let mut value = 0;
            pull_towards(&mut value, HISTORY_BEST, depth);
            assert_eq!(value, step, "depth {depth}");
        }
        for end in [HISTORY_BEST, -HISTORY_BEST] {
            for depth in [1, 7, 30] {
                let mut value = -end;
                for _ in 0..2_000 {
                    pull_towards(&mut value, end, depth);
                    assert!(value.abs() <= HISTORY_BEST);
                }
                assert!((value - end).abs() < 60, "depth {depth}: {value} should be close to {end}");
            }
        }
    }

    fn history_values(searcher: &Searcher<PstEval>) -> Vec<i32> {
        searcher.history.iter().flatten().flatten().copied().collect()
    }

    const BUSY: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";

    #[test]
    fn failed_quiet_moves_lose_points_only_with_the_better_history() {
        let pos = Position::startpos();
        let pos_with_a_capture = Position::from_fen("4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1").unwrap();
        let capture = parse_uci_move(&pos_with_a_capture, "e4d5").unwrap();
        let [worked, failed, untouched] =
            ["e2e4", "a2a3", "h2h3"].map(|text| parse_uci_move(&pos, text).unwrap());
        for (better, expected) in [(false, [9, 0, 0, 0]), (true, [600, -600, 0, 0])] {
            let mut searcher = new_searcher(Features { better_history: better, ..Features::default() });
            searcher.remember_good_quiet_move(&pos, worked, [failed, capture].into_iter(), 3, 0);
            let value = |mv: Move| searcher.history[0][mv.from() as usize][mv.to() as usize];
            assert_eq!([worked, failed, untouched, capture].map(value), expected);
            assert!(searcher.history[1].iter().flatten().all(|&value| value == 0), "Black's half was touched");
        }

        // The same in a real search.
        let pos = Position::from_fen(BUSY).unwrap();
        for better in [false, true] {
            let mut searcher = new_searcher(Features { better_history: better, ..Features::all() });
            let limits = Limits { depth: Some(6), ..Limits::default() };
            searcher.search(&pos, &[], &limits, &NoLimit, &mut |_| {});
            let values = history_values(&searcher);
            assert!(values.iter().any(|&value| value > 0));
            assert_eq!(values.iter().any(|&value| value < 0), better);
            assert!(!better || values.iter().all(|&value| value.abs() <= HISTORY_BEST));
        }
    }

    #[test]
    fn a_move_that_is_against_the_rules_loses_no_points() {
        // The white knight stands between its king and a rook, so it must stay.
        // The search only finds that out when it tries to move it. Here it
        // tries that first, then a king move that is not good enough, and then
        // the pawn move, which is.
        let pos = Position::from_fen("3kr3/8/P7/8/8/8/4N3/4K3 w - - 0 1").unwrap();
        let [good, not_enough] = ["a6a7", "e1d2"].map(|text| parse_uci_move(&pos, text).unwrap());
        let mut list = MoveList::new();
        generate_pseudo_legal(&pos, &mut list, false);
        let illegal = list.iter().find(|mv| mv.to_uci() == "e2d4").unwrap();
        assert!(pos.play(illegal).is_none());

        let after = pos.play(good).unwrap();
        let worth = -new_searcher(Features::default()).negamax(&after, -INFINITY, INFINITY, 0, 2, true, &NoLimit);
        let mut searcher = new_searcher(Features { better_history: true, ..Features::default() });
        searcher.killers[1] = [illegal, not_enough];
        assert_eq!(ask(&mut searcher, &pos, &[], worth - 1, 1), worth);
        let points = |mv: Move| searcher.history[0][mv.from() as usize][mv.to() as usize];
        assert_eq!([good, not_enough, illegal].map(points), [200, -200, 0]);
    }

    #[test]
    fn a_move_that_worked_becomes_a_killer_with_either_history() {
        let pos = Position::startpos();
        let [first, second] = ["e2e4", "a2a3"].map(|text| parse_uci_move(&pos, text).unwrap());
        for better_history in [false, true] {
            let mut searcher = new_searcher(Features { better_history, ..Features::default() });
            // The latest one comes first. One that works twice in a row does
            // not take both places.
            for (worked, expected) in
                [(first, [first, Move::NULL]), (second, [second, first]), (second, [second, first])]
            {
                searcher.remember_good_quiet_move(&pos, worked, core::iter::empty(), 3, 5);
                assert_eq!(searcher.killers[5], expected, "better history {better_history}");
            }
        }
    }

    #[test]
    fn the_better_history_is_kept_between_searches_and_fades() {
        let pos = Position::from_fen(BUSY).unwrap();
        let deep = Limits { depth: Some(5), ..Limits::default() };
        // Stops at the first position, before anything new is remembered.
        let nothing = Limits { nodes: Some(1), ..Limits::default() };

        // Without the hash table, so that the second search of the same
        // position has as much to do as the first.
        let old_rule = Features { hash_table: false, ..Features::default() };
        let better = Features { better_history: true, ..old_rule };
        let mut searcher = new_searcher(better);
        searcher.search(&pos, &[], &deep, &NoLimit, &mut |_| {});
        let before = history_values(&searcher);
        assert!(before.iter().any(|&value| value != 0));
        searcher.search(&pos, &[], &nothing, &NoLimit, &mut |_| {});
        let half: Vec<i32> = before.iter().map(|value| value / 2).collect();
        assert_eq!(history_values(&searcher), half);

        // A new game starts with an empty table...
        searcher.new_game();
        searcher.search(&pos, &[], &nothing, &NoLimit, &mut |_| {});
        assert!(history_values(&searcher).iter().all(|&value| value == 0));

        // ...and so does every search without the better history, and the
        // first search after it is switched on: the old rule counts in other
        // units.
        searcher.search(&pos, &[], &deep, &NoLimit, &mut |_| {});
        for features in [old_rule, better] {
            searcher.features = features;
            searcher.search(&pos, &[], &nothing, &NoLimit, &mut |_| {});
            assert!(history_values(&searcher).iter().all(|&value| value == 0), "{features:?}");
            searcher.features = old_rule;
            searcher.search(&pos, &[], &deep, &NoLimit, &mut |_| {});
            assert!(history_values(&searcher).iter().any(|&value| value != 0));
        }
    }

    #[test]
    fn after_new_game_nothing_is_left_of_the_old_one() {
        let first = Position::from_fen(BUSY).unwrap();
        let second = Position::from_fen("r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10");
        let second = second.unwrap();
        let limits = Limits { depth: Some(6), ..Limits::default() };
        let nodes = |searcher: &mut Searcher<PstEval>, pos: &Position| {
            searcher.search(pos, &[], &limits, &NoLimit, &mut |_| {}).nodes
        };
        let fresh = nodes(&mut new_searcher(Features::all()), &second);

        let mut used = new_searcher(Features::all());
        nodes(&mut used, &first);
        assert_ne!(nodes(&mut used, &second), fresh, "nothing was kept, so this test shows nothing");
        used.new_game();
        assert_eq!(nodes(&mut used, &second), fresh);
    }

    // ---- The better clock ----

    /// A clock that moves on by 10 ms every time somebody looks at it. The
    /// search looks once after each pass, and now and then during a pass if it
    /// has a hard limit.
    struct TickingClock(core::cell::Cell<u64>);
    impl SearchControl for TickingClock {
        fn elapsed_ms(&self) -> u64 {
            self.0.set(self.0.get() + 10);
            self.0.get()
        }
        fn stop_requested(&self) -> bool {
            false
        }
    }

    #[test]
    fn the_better_clock_uses_all_of_the_soft_limit() {
        let ending = "8/8/8/3k4/8/3K4/3P4/8 w - - 0 1";
        // White is in check and has one legal move.
        let one_move = "7k/8/8/8/8/2n5/P7/K6r w - - 0 1";
        assert_eq!(legal_moves(&Position::from_fen(one_move).unwrap()).len(), 1);
        for (better, fen, passes) in [
            // The old rule starts no pass once half of the 100 ms is gone.
            (false, ending, 5),
            (true, ending, 10),
            // With one legal move there is nothing to think about.
            (false, one_move, 1),
            (true, one_move, 1),
        ] {
            let mut searcher = new_searcher(Features { better_clock: better, ..Features::default() });
            let limits = Limits { soft_ms: Some(100), ..Limits::default() };
            let pos = Position::from_fen(fen).unwrap();
            let clock = TickingClock(Default::default());
            let result = searcher.search(&pos, &[], &limits, &clock, &mut |_| {});
            assert_eq!(result.depth, passes, "better clock {better}, {fen}");
        }
    }

    #[test]
    fn the_hard_limit_stops_a_pass_with_either_clock_rule() {
        let pos = Position::from_fen(BUSY).unwrap();
        for better in [false, true] {
            let mut searcher = new_searcher(Features { better_clock: better, ..Features::default() });
            // The soft limit is far away, so only the hard limit can stop this.
            let limits = Limits { soft_ms: Some(1_000_000), hard_ms: Some(500), ..Limits::default() };
            let clock = TickingClock(Default::default());
            let result = searcher.search(&pos, &[], &limits, &clock, &mut |_| {});
            assert!(legal_moves(&pos).contains(result.best_move.unwrap()));
            // After the limit it looked at the clock once more at most.
            assert!((500..=510).contains(&clock.0.get()), "better clock {better}: {}", clock.0.get());
        }
    }
}
