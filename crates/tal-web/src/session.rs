//! One game of chess against Tal, and everything a page may ask about it.
//!
//! This file is ordinary Rust that knows nothing about web pages. `lib.rs`
//! wraps it in functions that a page can call.

use tal_core::eval::{AnyEval, Evaluator};
use tal_core::game::{Game, GameStatus};
use tal_core::movegen::{legal_moves, parse_uci_move};
use tal_core::net_eval::NetEval;
use tal_core::nnue::Network;
use tal_core::position::Position;
use tal_core::search::{Features, Limits, Score, SearchControl, SearchResult, Searcher};
use tal_core::types::{Move, MoveList};

use crate::san::write_san;

/// Memory for the hash table (the search's notebook of positions it has already
/// worked out) until the page asks for more. A page that only wants to know the
/// rules needs no more than this.
const FIRST_HASH_MB: usize = 1;

/// The most a page can ask for. A browser tab does not get unlimited memory.
const MOST_HASH_MB: usize = 256;

/// However small the budget, Tal looks at this many positions. With fewer it
/// might not even finish looking one half-move ahead.
const FEWEST_POSITIONS: u64 = 1_000;

/// With only one legal move there is nothing to choose, so Tal looks just long
/// enough to have a score to show.
const POSITIONS_FOR_ONLY_MOVE: u64 = 20_000;

/// The search techniques Tal plays with here: those of version 0.1.0, plus the
/// two that have passed their matches since (`RESULTS.md`, "Tal v0.2
/// development", steps 1 and 2).
///
/// Honest limit: those two matches were played with the hand-typed evaluation,
/// and the network's matches without the two techniques. The three together
/// have not been through a match of their own yet.
pub fn proven_techniques() -> Features {
    Features { null_move: true, late_move_reductions: true, ..Features::default() }
}

/// The search may ask for the time and whether to stop. Here there is no clock
/// and nobody to say stop: a search ends when its budget of positions is used.
struct NoClock;

impl SearchControl for NoClock {
    fn elapsed_ms(&self) -> u64 {
        0
    }
    fn stop_requested(&self) -> bool {
        false
    }
}

/// What Tal thinks of every legal move, from `Session::score_moves`.
pub struct ScoredMoves {
    /// Each score is from the point of view of the side that plays the move.
    pub moves: Vec<(Move, Score)>,
    /// How many positions Tal looked at for all of them together.
    pub positions: u64,
}

pub struct Session {
    /// The position the game began with. Usually the normal one.
    start: Position,
    /// Every move played since, oldest first.
    moves: Vec<Move>,
    /// Where that leads. Always the same as playing `moves` from `start`.
    game: Game,
    searcher: Searcher<AnyEval>,
}

impl Session {
    pub fn new() -> Session {
        let mut searcher = Searcher::new(AnyEval::default(), FIRST_HASH_MB);
        searcher.features = proven_techniques();
        Session { start: Position::startpos(), moves: Vec::new(), game: Game::startpos(), searcher }
    }

    // ---- The game and its rules ----

    /// Back to the normal starting position, with everything forgotten that
    /// earlier searches found out.
    pub fn new_game(&mut self) {
        self.begin_at(Position::startpos());
        self.searcher.new_game();
    }

    /// Starts from the position that a FEN text describes. (FEN is the usual way
    /// to write a chess position in one line.) If the text makes no sense, the
    /// game stays as it was and the error says why.
    ///
    /// What earlier searches found out is kept, because it is still true.
    pub fn set_position(&mut self, fen: &str) -> Result<(), String> {
        self.begin_at(Position::from_fen(fen)?);
        Ok(())
    }

    fn begin_at(&mut self, start: Position) {
        self.start = start;
        self.moves.clear();
        self.game = Game::new(start);
    }

    pub fn position(&self) -> &Position {
        self.game.position()
    }

    /// Every legal move for the side whose turn it is.
    pub fn legal_moves(&self) -> MoveList {
        legal_moves(self.game.position())
    }

    /// Plays a move written like `e2e4` or `e7e8q`. The answer is the same move
    /// as chess players write it, such as `e4` or `e8=Q+`. A move that is not
    /// legal changes nothing.
    pub fn play(&mut self, text: &str) -> Result<String, String> {
        let before = *self.game.position();
        match parse_uci_move(&before, text) {
            Some(mv) if self.game.play(mv) => {
                self.moves.push(mv);
                Ok(write_san(&before, mv))
            }
            _ => Err(format!("'{text}' is not a legal move in {}", before.to_fen())),
        }
    }

    /// Takes the last move back. False if there is none.
    pub fn undo(&mut self) -> bool {
        if self.moves.pop().is_none() {
            return false;
        }
        // Rather than work out how to reverse a move, play the game again from
        // its start without the last one. That cannot get anything wrong, not
        // even which positions have occurred before, and it is quick.
        self.game = Game::new(self.start);
        for &mv in &self.moves {
            self.game.play(mv);
        }
        true
    }

    pub fn status(&self) -> GameStatus {
        self.game.status()
    }

    // ---- How Tal judges and searches ----

    /// Judges positions with the neural network in these bytes, which are the
    /// contents of a `.talnet` file. If they are no good, nothing changes and
    /// the error says why.
    pub fn use_network(&mut self, file: &[u8]) -> Result<(), String> {
        let network = NetEval::new(Network::from_bytes(file)?)?;
        self.use_evaluation(AnyEval::Net(Box::new(network)));
        Ok(())
    }

    /// Judges positions with the numbers that were typed in by hand.
    pub fn use_hand_typed(&mut self) {
        self.use_evaluation(AnyEval::default());
    }

    fn use_evaluation(&mut self, eval: AnyEval) {
        self.searcher.eval = eval;
        // The hash table is full of scores from the old evaluation. Mixed with
        // scores from the new one they would be nonsense, so forget them.
        self.searcher.new_game();
    }

    /// The evaluation in use, in words.
    pub fn evaluation_name(&self) -> &'static str {
        self.searcher.eval.name()
    }

    /// Tal's judgement of the position as it stands, without looking ahead: in
    /// centipawns (hundredths of a pawn), for the side whose turn it is.
    pub fn evaluate(&mut self) -> i32 {
        self.searcher.eval.evaluate(self.game.position())
    }

    /// The switches of the search techniques, to read or to change.
    pub fn techniques(&mut self) -> &mut Features {
        &mut self.searcher.features
    }

    pub fn set_hash_megabytes(&mut self, megabytes: usize) {
        self.searcher.tt.resize(megabytes.clamp(1, MOST_HASH_MB));
    }

    // ---- Thinking ----

    /// Tal's best move, found by looking at `positions` positions or
    /// `depth` half-moves ahead, whichever ends first. Depth 0 means no limit on
    /// the depth. (A half-move, also called a ply, is one move by one side.)
    pub fn search(&mut self, positions: u64, depth: u32) -> Result<(Move, SearchResult), String> {
        self.check_that_the_game_goes_on()?;
        let positions = if self.legal_moves().len() == 1 {
            positions.min(POSITIONS_FOR_ONLY_MOVE)
        } else {
            positions
        };
        let limits = Limits {
            nodes: Some(positions.max(FEWEST_POSITIONS)),
            depth: (depth > 0).then_some(depth),
            ..Limits::default()
        };
        let result = self.look(&self.game.clone(), &limits);
        let best = result.best_move.ok_or("Tal found no move")?;
        Ok((best, result))
    }

    /// A score for every legal move, looking `depth` half-moves ahead and
    /// counting the move itself as the first of them:
    ///
    /// * 1: the position right after the move, with no thought for the reply;
    /// * 2: the best reply as well (and then any captures, until things are
    ///   quiet, as in every search);
    /// * and so on.
    ///
    /// Tal notices a checkmate by finding that the king has no move left. That
    /// takes one half-move more. So a reply that gives checkmate is only seen
    /// from depth 3 on.
    ///
    /// An ordinary search is much faster because it only has to know which move
    /// is best. This one is for the weaker levels, which need to know how good
    /// the other moves are, to choose one of them on purpose.
    pub fn score_moves(&mut self, depth: u32) -> Result<ScoredMoves, String> {
        self.check_that_the_game_goes_on()?;

        // Without the hash table, so that nothing found by an earlier and
        // deeper search can make this one see further than it is meant to.
        let techniques = self.searcher.features;
        self.searcher.features.hash_table = false;

        let mut scored = ScoredMoves { moves: Vec::new(), positions: 0 };
        for mv in self.legal_moves().iter() {
            let mut after = self.game.clone();
            after.play(mv);
            let score = match after.status() {
                GameStatus::Checkmate { .. } => Score::Mate(1),
                GameStatus::Ongoing if depth <= 1 => {
                    scored.positions += 1;
                    Score::Centipawns(-self.searcher.eval.evaluate(after.position()))
                }
                GameStatus::Ongoing => {
                    let limits = Limits { depth: Some(depth - 1), ..Limits::default() };
                    let result = self.look(&after, &limits);
                    scored.positions += result.nodes;
                    for_the_other_side(result.score)
                }
                // All that is left is the different kinds of draw.
                _ => Score::Centipawns(0),
            };
            scored.moves.push((mv, score));
        }

        self.searcher.features = techniques;
        Ok(scored)
    }

    fn look(&mut self, game: &Game, limits: &Limits) -> SearchResult {
        self.searcher.search(game.position(), game.past_hashes(), limits, &NoClock, &mut |_| {})
    }

    fn check_that_the_game_goes_on(&self) -> Result<(), String> {
        match self.game.status() {
            GameStatus::Ongoing => Ok(()),
            _ => Err(String::from("the game is over, so there is no move to look for")),
        }
    }
}

impl Default for Session {
    fn default() -> Session {
        Session::new()
    }
}

/// The score of a position after a move, turned into the score of that move.
///
/// What is good for one side is bad for the other, so the sign changes. A
/// checkmate that we give is also one move further away than it was after our
/// move, because our move now counts too.
fn for_the_other_side(score: Score) -> Score {
    match score {
        Score::Centipawns(cp) => Score::Centipawns(-cp),
        Score::Mate(moves) if moves > 0 => Score::Mate(-moves),
        Score::Mate(moves) => Score::Mate(1 - moves),
    }
}

/// A score as one number, so that scores can be compared: a checkmate is worth
/// more than any other advantage, and a quick one more than a slow one.
pub fn as_number(score: Score) -> i32 {
    const CHECKMATE: i32 = 30_000; // no evaluation reaches this: they end at 20,000
    match score {
        Score::Centipawns(cp) => cp,
        Score::Mate(moves) if moves > 0 => CHECKMATE - moves,
        Score::Mate(moves) => -CHECKMATE - moves,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(fen: &str) -> Session {
        let mut session = Session::new();
        session.set_position(fen).unwrap();
        session
    }

    #[test]
    fn mates_are_counted_from_the_move_that_starts_them() {
        // Checkmate in one: the rook goes to a8.
        let scored = session("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1").score_moves(3).unwrap();
        let best = scored.moves.iter().max_by_key(|(_, score)| as_number(*score)).unwrap();
        assert_eq!((best.0.to_uci().as_str(), best.1), ("a1a8", Score::Mate(1)));

        // Checkmate in two, with two rooks.
        let scored = session("7k/8/8/8/8/8/R7/1R4K1 w - - 0 1").score_moves(4).unwrap();
        let best = scored.moves.iter().max_by_key(|(_, score)| as_number(*score)).unwrap();
        assert_eq!(best.1, Score::Mate(2));

        // Black is to move. In the corner the king is checkmated at once; after
        // any other move it has somewhere to go. Depth 2 is too short to see it.
        for (depth, seen) in [(2, false), (3, true)] {
            let scored = session("6k1/5ppp/8/8/8/8/8/R5K1 b - - 0 1").score_moves(depth).unwrap();
            for (mv, score) in scored.moves {
                let into_the_corner = mv.to_uci() == "g8h8";
                assert_eq!(score == Score::Mate(-1), into_the_corner && seen, "{mv}, depth {depth}: {score:?}");
            }
        }
    }

    #[test]
    fn quicker_mates_are_worth_more_and_slower_defeats_too() {
        let in_order = [
            Score::Mate(-1),
            Score::Mate(-5),
            Score::Centipawns(-20_000),
            Score::Centipawns(0),
            Score::Centipawns(20_000),
            Score::Mate(5),
            Score::Mate(1),
        ];
        for pair in in_order.windows(2) {
            assert!(as_number(pair[0]) < as_number(pair[1]), "{pair:?}");
        }
    }

    #[test]
    fn looking_one_half_move_ahead_ignores_the_reply() {
        // The queen can take a pawn that another pawn defends. One half-move
        // ahead that looks like a free pawn. Two half-moves ahead the queen is gone.
        let fen = "4k3/8/4p3/3p4/8/8/3Q4/4K3 w - - 0 1";
        let score_of = |depth: u32| {
            let scored = session(fen).score_moves(depth).unwrap();
            let (_, score) = scored.moves.iter().find(|(mv, _)| mv.to_uci() == "d2d5").unwrap();
            as_number(*score)
        };
        assert!(score_of(1) > 700, "{}", score_of(1));
        assert!(score_of(2) < 0, "{}", score_of(2));
    }

    #[test]
    fn scoring_moves_leaves_the_switches_and_the_game_alone() {
        let mut session = Session::new();
        session.play("e2e4").unwrap();
        let before = format!("{:?}", session.techniques());
        let position = session.position().to_fen();
        session.score_moves(3).unwrap();
        assert_eq!(format!("{:?}", session.techniques()), before);
        assert_eq!(session.position().to_fen(), position);
    }

    #[test]
    fn only_the_two_proven_candidates_are_on() {
        let on = proven_techniques();
        assert!(on.quiescence && on.hash_table && on.move_ordering);
        assert!(on.null_move && on.late_move_reductions);
        assert!(!on.reverse_futility && !on.aspiration && !on.see);
    }
}
