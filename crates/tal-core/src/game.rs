//! A whole game: the current position plus the history needed for the rules
//! that depend on the past (draw by repetition).

use crate::movegen::{has_legal_move, legal_moves, parse_uci_move};
use crate::position::Position;
use crate::types::{Color, Move};

/// How a game stands.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GameStatus {
    /// The game goes on.
    Ongoing,
    /// The side to move is in check and has no legal move.
    Checkmate { winner: Color },
    /// The side to move is not in check but has no legal move: a draw.
    Stalemate,
    /// Fifty moves by each side with no capture and no pawn move: a draw.
    DrawFiftyMoves,
    /// The same position has occurred three times: a draw.
    DrawRepetition,
    /// Neither side has enough pieces to ever give checkmate: a draw.
    DrawInsufficientMaterial,
}

#[derive(Clone, Debug)]
pub struct Game {
    pos: Position,
    /// Hashes of every earlier position in the game, oldest first.
    past: Vec<u64>,
}

impl Game {
    pub fn new(pos: Position) -> Game {
        Game { pos, past: Vec::new() }
    }

    pub fn startpos() -> Game {
        Game::new(Position::startpos())
    }

    pub fn position(&self) -> &Position {
        &self.pos
    }

    /// Hashes of the positions before the current one. The search uses these
    /// to recognise repetitions that reach back into the game.
    pub fn past_hashes(&self) -> &[u64] {
        &self.past
    }

    /// Plays a move if it is legal. Returns false (and changes nothing) if not.
    pub fn play(&mut self, mv: Move) -> bool {
        if !legal_moves(&self.pos).contains(mv) {
            return false;
        }
        match self.pos.play(mv) {
            Some(next) => {
                self.past.push(self.pos.hash());
                self.pos = next;
                true
            }
            None => false,
        }
    }

    /// Plays a move given as text such as "e2e4".
    pub fn play_uci(&mut self, text: &str) -> Result<(), String> {
        match parse_uci_move(&self.pos, text) {
            Some(mv) => {
                self.play(mv);
                Ok(())
            }
            None => Err(format!("illegal move '{text}' in position {}", self.pos.to_fen())),
        }
    }

    /// How many times the current position has occurred, counting now.
    pub fn repetition_count(&self) -> usize {
        let current = self.pos.hash();
        1 + self.past.iter().filter(|&&h| h == current).count()
    }

    pub fn status(&self) -> GameStatus {
        // Checkmate and stalemate come first: a checkmate delivered on the
        // move that would otherwise trigger the 50-move rule still wins.
        if !has_legal_move(&self.pos) {
            return if self.pos.in_check() {
                GameStatus::Checkmate { winner: self.pos.side_to_move().flip() }
            } else {
                GameStatus::Stalemate
            };
        }
        if self.pos.is_insufficient_material() {
            return GameStatus::DrawInsufficientMaterial;
        }
        if self.pos.halfmove_clock() >= 100 {
            return GameStatus::DrawFiftyMoves;
        }
        if self.repetition_count() >= 3 {
            return GameStatus::DrawRepetition;
        }
        GameStatus::Ongoing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play_all(game: &mut Game, moves: &str) {
        for mv in moves.split_whitespace() {
            game.play_uci(mv).unwrap();
        }
    }

    #[test]
    fn fools_mate_is_checkmate() {
        let mut game = Game::startpos();
        play_all(&mut game, "f2f3 e7e5 g2g4 d8h4");
        assert_eq!(game.status(), GameStatus::Checkmate { winner: Color::Black });
    }

    #[test]
    fn stalemate_is_detected() {
        let game = Game::new(Position::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap());
        assert_eq!(game.status(), GameStatus::Stalemate);
    }

    #[test]
    fn threefold_repetition_is_a_draw() {
        let mut game = Game::startpos();
        play_all(&mut game, "g1f3 g8f6 f3g1 f6g8");
        assert_eq!(game.status(), GameStatus::Ongoing); // position seen twice
        play_all(&mut game, "g1f3 g8f6 f3g1 f6g8");
        assert_eq!(game.repetition_count(), 3);
        assert_eq!(game.status(), GameStatus::DrawRepetition);
    }

    #[test]
    fn fifty_move_rule_is_a_draw() {
        let mut game = Game::new(Position::from_fen("4k3/8/8/8/8/8/8/R3K3 w - - 99 80").unwrap());
        assert_eq!(game.status(), GameStatus::Ongoing);
        play_all(&mut game, "a1a2");
        assert_eq!(game.status(), GameStatus::DrawFiftyMoves);
    }

    #[test]
    fn checkmate_beats_the_fifty_move_rule() {
        let mut game = Game::new(Position::from_fen("7k/8/6K1/8/8/8/8/R7 w - - 99 80").unwrap());
        play_all(&mut game, "a1a8");
        assert_eq!(game.status(), GameStatus::Checkmate { winner: Color::White });
    }

    #[test]
    fn insufficient_material_is_a_draw() {
        let game = Game::new(Position::from_fen("4k3/8/8/8/8/8/8/4KN2 w - - 0 1").unwrap());
        assert_eq!(game.status(), GameStatus::DrawInsufficientMaterial);
    }

    #[test]
    fn illegal_moves_are_refused() {
        let mut game = Game::startpos();
        assert!(game.play_uci("e2e5").is_err());
        assert_eq!(game.position().to_fen(), crate::position::START_FEN);
    }
}
