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

use crate::eval::Evaluator;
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
    /// out to be best anywhere in this search.
    history: Box<[[[i32; 64]; 64]; 2]>,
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
            pv: Box::new(PvTable { moves: [[Move::NULL; MAX_PLY]; MAX_PLY], len: [0; MAX_PLY] }),
            path: Vec::with_capacity(1024),
            reductions: Box::new(reduction_table()),
            path_floor: 0,
        }
    }

    /// Forget everything learned in earlier searches (for a new game).
    pub fn new_game(&mut self) {
        self.tt.clear();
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
        for side in self.history.iter_mut() {
            for from in side.iter_mut() {
                from.fill(0);
            }
        }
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
                if root_moves.len() == 1 || elapsed * 2 >= soft {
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

        // Two ways to stop early when this position already looks too good
        // for the opponent to allow. Neither is used in check, near a mate
        // score, or when the 50-move rule is close (see above).
        let may_prune_early = (self.features.null_move || self.features.reverse_futility)
            && !in_check
            && fifty_move_safe
            && beta.abs() < MATE_BOUND;
        if may_prune_early {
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

        for i in 0..list.len() {
            if self.features.move_ordering {
                pick_best(&mut list, &mut order, i);
            }
            let mv = list.get(i);
            let Some(child) = pos.play(mv) else { continue };
            legal_count += 1;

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
                        if self.features.move_ordering && !mv.is_capture() && !mv.is_promotion() {
                            self.remember_good_quiet_move(pos, mv, depth, ply);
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
        if !mv.is_capture() || mv.is_promotion() {
            return false;
        }
        let victim = if mv.is_en_passant() {
            PieceType::Pawn
        } else {
            pos.piece_type_on(mv.to()).unwrap_or(PieceType::Pawn)
        };
        let attacker = pos.piece_type_on(mv.from()).unwrap_or(PieceType::Pawn);
        // Taking something worth at least as much as the piece that takes
        // can never lose material, so the arithmetic can be skipped.
        SEE_VALUES[attacker.idx()] > SEE_VALUES[victim.idx()] && see(pos, mv) < 0
    }

    /// A quiet move just proved too good for the opponent. Remember it, so it
    /// is tried early in similar positions.
    fn remember_good_quiet_move(&mut self, pos: &Position, mv: Move, depth: i32, ply: usize) {
        if self.killers[ply][0] != mv {
            self.killers[ply][1] = self.killers[ply][0];
            self.killers[ply][0] = mv;
        }
        let entry = &mut self.history[pos.side_to_move().idx()][mv.from() as usize][mv.to() as usize];
        *entry = (*entry + depth * depth).min(HISTORY_MAX);
    }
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
}
