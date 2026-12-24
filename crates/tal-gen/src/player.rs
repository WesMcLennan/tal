//! Choosing a move.
//!
//! Both sides of every game are played by Tal's own search, stopped after a
//! fixed number of positions. No clock is involved: a fast computer and a
//! slow one, or a busy one and an idle one, choose exactly the same moves.
//!
//! Usually one player makes the moves of both sides. In mixed games
//! (`--opponent`) there are two, who differ in nothing but their evaluation.

use tal_core::eval::AnyEval;
use tal_core::game::Game;
use tal_core::search::{Features, Limits, Score, SearchControl, Searcher};
use tal_core::types::{Color, Move};

/// What a player says about a position when asked for a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thought {
    /// The move it wants to play.
    pub mv: Move,
    /// How it judges the position, from the point of view of the side to move.
    ///
    /// The search looks 1 half-move ahead, then 2, then 3, and usually runs
    /// out of positions in the middle of a round. If that round got through at
    /// least one move, the score comes from it. It is then the chosen move's
    /// score one half-move deeper than `depth` says, but some of the other
    /// moves have not been looked at that deeply.
    pub score: Score,
    /// The last depth it searched completely ("depth" is how many half-moves
    /// ahead the search looked). 0 means it ran out of positions before it
    /// finished looking even one half-move ahead. The score then means
    /// nothing and must not be used.
    pub depth: u32,
}

/// Anything that can choose a move. The real one is `SearchPlayer`; the tests
/// use scripted ones, so that a game can be made to go a known way.
pub trait Player {
    /// Chooses a move in the game's current position.
    fn think(&mut self, game: &Game) -> Result<Thought, String>;

    /// Forgets everything remembered from earlier positions, so that the next
    /// answer depends on the next question only.
    fn forget(&mut self);
}

/// Tal, searching a fixed number of positions for every move.
pub struct SearchPlayer {
    searcher: Searcher<AnyEval>,
    nodes: u64,
}

impl SearchPlayer {
    /// A new player with an empty hash table (the search's memory of
    /// positions it has already looked at).
    pub fn new(eval: AnyEval, nodes: u64, hash_mb: usize) -> SearchPlayer {
        let mut searcher = Searcher::new(eval, hash_mb);
        searcher.features = search_switches();
        SearchPlayer { searcher, nodes }
    }
}

/// Which search techniques are switched on: Tal's defaults. The manifest
/// writes them down, because they shape the data and the defaults may change
/// in a later version.
pub fn search_switches() -> Features {
    Features::default()
}

impl Player for SearchPlayer {
    fn think(&mut self, game: &Game) -> Result<Thought, String> {
        let limits = Limits { nodes: Some(self.nodes), ..Limits::default() };
        let result =
            self.searcher.search(game.position(), game.past_hashes(), &limits, &NoClock, &mut |_| {});
        match result.best_move {
            Some(mv) => Ok(Thought { mv, score: result.score, depth: result.depth }),
            None => Err(format!("the search found no move to play in {}", game.position().to_fen())),
        }
    }

    fn forget(&mut self) {
        self.searcher.new_game();
    }
}

/// Who plays a game.
pub enum Players {
    /// One player makes the moves of both sides, with one memory.
    One(SearchPlayer),
    /// Two players, who only think when it is their turn. Each has a memory of
    /// its own and learns nothing from the other's, like two separate programs.
    Two { white: SearchPlayer, black: SearchPlayer },
}

impl Players {
    /// Everybody who plays, White's player first.
    pub fn all(&mut self) -> Vec<&mut dyn Player> {
        match self {
            Players::One(player) => vec![player],
            Players::Two { white, black } => vec![white, black],
        }
    }
}

impl Player for Players {
    fn think(&mut self, game: &Game) -> Result<Thought, String> {
        match (self, game.position().side_to_move()) {
            (Players::One(player), _) => player.think(game),
            (Players::Two { white, .. }, Color::White) => white.think(game),
            (Players::Two { black, .. }, Color::Black) => black.think(game),
        }
    }

    fn forget(&mut self) {
        for player in self.all() {
            player.forget();
        }
    }
}

/// The search asks its surroundings for the time and for a "stop" signal.
/// Here there is neither, so only the number of positions can end a search.
struct NoClock;

impl SearchControl for NoClock {
    fn elapsed_ms(&self) -> u64 {
        0
    }
    fn stop_requested(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::eval::PstEval;
    use tal_core::position::Position;

    fn think(fen: &str, nodes: u64) -> Result<Thought, String> {
        let game = Game::new(Position::from_fen(fen).unwrap());
        SearchPlayer::new(AnyEval::Pst(PstEval::new()), nodes, 1).think(&game)
    }

    #[test]
    fn the_score_is_from_the_side_to_moves_point_of_view() {
        // White has a rook more, and there is no quick mate.
        let white = think("4k3/pppp4/8/8/8/8/PPPP4/R3K3 w - - 0 1", 2_000).unwrap();
        let black = think("4k3/pppp4/8/8/8/8/PPPP4/R3K3 b - - 0 1", 2_000).unwrap();
        assert!(matches!(white.score, Score::Centipawns(cp) if cp > 300), "{white:?}");
        assert!(matches!(black.score, Score::Centipawns(cp) if cp < -300), "{black:?}");
        assert!(white.depth >= 1 && black.depth >= 1);
    }

    #[test]
    fn more_positions_mean_a_deeper_look() {
        let start = tal_core::position::START_FEN;
        let quick = think(start, 500).unwrap();
        let slow = think(start, 50_000).unwrap();
        assert!(slow.depth > quick.depth, "{} against {}", slow.depth, quick.depth);
    }

    #[test]
    fn running_out_of_positions_at_once_is_reported_as_depth_zero() {
        // One position is not enough to look at even one move properly.
        assert_eq!(think(tal_core::position::START_FEN, 1).unwrap().depth, 0);
    }

    #[test]
    fn after_forgetting_a_player_is_as_good_as_new() {
        // Search one position, forget, search another. The answer must be the
        // one a brand-new player gives, down to the depth reached.
        let first = Game::startpos();
        let second = Game::new(
            Position::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1").unwrap(),
        );
        let new_player = || SearchPlayer::new(AnyEval::Pst(PstEval::new()), 20_000, 1);
        let expected = new_player().think(&second).unwrap();
        let mut used = new_player();
        used.think(&second).unwrap();
        used.think(&first).unwrap();
        used.forget();
        assert_eq!(used.think(&second).unwrap(), expected);
    }

    #[test]
    fn two_players_take_turns_and_share_no_memory() {
        // Two that search different numbers of positions, so that it shows who
        // answered. First each one alone, along one line of play.
        let new_player = |nodes| SearchPlayer::new(AnyEval::Pst(PstEval::new()), nodes, 1);
        let line = ["e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5a4", "g8f6"];
        let (mut white, mut black) = (new_player(3_000), new_player(9_000));
        let mut game = Game::startpos();
        let mut expected = Vec::new();
        for mv in line {
            let to_move = if game.position().side_to_move() == Color::White { &mut white } else { &mut black };
            expected.push(to_move.think(&game).unwrap());
            game.play_uci(mv).unwrap();
        }

        let mut both = Players::Two { white: new_player(3_000), black: new_player(9_000) };
        assert_eq!(both.all().len(), 2);
        // The second time after forgetting the first, which concerns both.
        for _ in 0..2 {
            let mut game = Game::startpos();
            for (mv, expected) in line.iter().zip(&expected) {
                assert_eq!(both.think(&game).unwrap(), *expected, "before {mv}");
                game.play_uci(mv).unwrap();
            }
            both.forget();
        }
    }

    #[test]
    fn a_position_without_moves_is_an_error() {
        // Stalemate: the game is over, nobody should have been asked.
        assert!(think("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", 1_000).is_err());
    }
}
