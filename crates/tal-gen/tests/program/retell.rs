//! The rules of self-play, told a second time.
//!
//! This is the whole of `docs/phase2-design.md`, section 5.7, as one plain
//! loop. It uses nothing from the `tal-gen` library, so the two can check each
//! other: they must agree on every byte. A mistake would have to be made twice,
//! in two different ways of writing it down, to go unnoticed.

use tal_core::eval::Evaluator;
use tal_core::game::{Game, GameStatus};
use tal_core::movegen::legal_moves;
use tal_core::position::Position;
use tal_core::search::{Limits, Score, SearchControl, SearchResult, Searcher};
use tal_core::types::Color;
use tal_data::record::Record;
use tal_data::rng::Rng;

/// One game as told here.
pub struct Retold {
    pub records: Vec<Record>,
    /// The full position (FEN) that belongs to each record.
    pub fens: Vec<String>,
    /// How it ended. "Ongoing" means that it became too long.
    pub status: GameStatus,
    pub half_moves: usize,
}

/// Plays games number 0, 1, 2 and so on.
pub fn retell<E: Evaluator>(new_eval: impl Fn() -> E, seed: u64, games: u64, nodes: u64) -> Vec<Retold> {
    (0..games).map(|number| retell_game(&new_eval, seed, number, nodes)).collect()
}

pub fn all_records(games: &[Retold]) -> Vec<Record> {
    games.iter().flat_map(|game| game.records.iter().copied()).collect()
}

fn retell_game<E: Evaluator>(new_eval: &impl Fn() -> E, seed: u64, number: u64, nodes: u64) -> Retold {
    // Eight random half-moves, drawn again while the game is over or the
    // position is more than 300 centipawns from level.
    let mut rng = Rng::new(Rng::new(seed).next_u64() ^ number);
    let mut game = loop {
        let mut game = Game::startpos();
        while game.past_hashes().len() < 8 && !legal_moves(game.position()).is_empty() {
            let moves = legal_moves(game.position());
            assert!(game.play(moves.get(rng.below(moves.len() as u64) as usize)));
        }
        if game.status() == GameStatus::Ongoing {
            let quick = search(&mut Searcher::new(new_eval(), 16), &game, nodes);
            if quick.depth > 0 && matches!(quick.score, Score::Centipawns(cp) if cp.abs() <= 300) {
                break game;
            }
        }
    };

    // Both sides search, until the game is over or 400 half-moves long.
    let mut searcher = Searcher::new(new_eval(), 16);
    let mut quiet = Vec::new();
    while game.status() == GameStatus::Ongoing && game.past_hashes().len() < 400 {
        let pos = *game.position();
        let found = search(&mut searcher, &game, nodes);
        let mv = found.best_move.unwrap();
        if let Score::Centipawns(cp) = found.score {
            let is_quiet = !pos.in_check() && !mv.is_capture() && !mv.is_promotion();
            if is_quiet && found.depth > 0 && cp.abs() <= 2_000 {
                quiet.push((pos, cp, found.depth as u8));
            }
        }
        assert!(game.play(mv));
    }

    // White's result in half points: 2 for a win, 1 for a draw, 0 for a loss.
    // Black gets whatever is left of the 2.
    let for_white = match game.status() {
        GameStatus::Checkmate { winner: Color::White } => 2,
        GameStatus::Checkmate { winner: Color::Black } => 0,
        _ => 1,
    };
    let to_record = |&(pos, cp, depth): &(Position, i32, u8)| {
        let result = if pos.side_to_move() == Color::White { for_white } else { 2 - for_white };
        Record::from_position(&pos, cp, result, depth, 2).unwrap()
    };
    Retold {
        records: quiet.iter().map(to_record).collect(),
        fens: quiet.iter().map(|(pos, _, _)| pos.to_fen()).collect(),
        status: game.status(),
        half_moves: game.past_hashes().len(),
    }
}

fn search<E: Evaluator>(searcher: &mut Searcher<E>, game: &Game, nodes: u64) -> SearchResult {
    let limits = Limits { nodes: Some(nodes), ..Limits::default() };
    searcher.search(game.position(), game.past_hashes(), &limits, &NoClock, &mut |_| {})
}

struct NoClock;

impl SearchControl for NoClock {
    fn elapsed_ms(&self) -> u64 {
        0
    }
    fn stop_requested(&self) -> bool {
        false
    }
}
