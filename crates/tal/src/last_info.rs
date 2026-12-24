//! The last `info` line of a search, printed just before `bestmove`.
//!
//! Tal searches one move deep, then two, then three, and so on ("move" here
//! means a move by one side). After each finished step it prints an `info`
//! line with the score, the number of positions searched so far, and the line
//! of play it expects. But the clock usually runs out in the middle of a step.
//!
//! What the unfinished step has found still counts: the best move of the step
//! before is always tried first, so a move that beats it really is better, and
//! Tal plays it. Without one more line nobody would be told. The move played
//! would not be the one on the last line, and the count on that line would
//! leave out every position of the unfinished step.
//!
//! Nothing in this file has a say in which move is played. The search is over
//! before any of it runs.

use tal_core::eval::{AnyEval, Evaluator};
use tal_core::game::{Game, GameStatus};
use tal_core::search::{Score, SearchReport, SearchResult, Searcher};
use tal_core::tt::{Bound, TranspositionTable};
use tal_core::types::Move;

use crate::print_info;

/// What an `info` line has already said.
pub struct Printed {
    depth: u32,
    score: Score,
    nodes: u64,
    line: Vec<Move>,
}

impl Printed {
    pub fn new(report: &SearchReport) -> Printed {
        Printed { depth: report.depth, score: report.score, nodes: report.nodes, line: report.pv.to_vec() }
    }
}

/// Prints one more `info` line if the search was cut short.
///
/// `game` is the game up to the position that was searched. `printed` is what
/// the latest line said, or `None` if no line was printed at all.
pub fn print_last_info(
    searcher: &mut Searcher<AnyEval>,
    game: Game,
    result: SearchResult,
    printed: Option<Printed>,
    time_ms: u64,
) {
    // No legal move, so no search and nothing to report.
    let Some(best_move) = result.best_move else { return };

    let (depth, score, line) = match printed {
        // Not one position searched since the latest line. So the search was
        // not cut short, and that line has said everything.
        Some(last) if last.nodes == result.nodes => return,

        // The unfinished step has changed nothing yet. Say the same again,
        // with the full count and the time.
        Some(last) if last.line.first() == Some(&best_move) && last.score == result.score => {
            (last.depth, last.score, last.line)
        }

        // The unfinished step found a better move, or a new score for the same
        // move. That score comes from looking one move deeper than the latest
        // line did, so that is the depth to print with it.
        //
        // (With the option UseAspiration on, the true score can be higher than
        // this one, if the search stopped just after it left its guessed range.
        // The search does not say when that is so.)
        Some(last) => {
            let depth = last.depth + 1;
            (depth, result.score, remembered_line(&searcher.tt, game, best_move, depth as usize))
        }

        // Not even the first step was finished. It takes a limit such as
        // `go nodes 5` to do that. There may be no score from the search at
        // all, so print what the evaluation says about the position as it
        // stands. That is a look zero moves deep.
        None => (0, Score::Centipawns(searcher.eval.evaluate(game.position())), vec![best_move]),
    };

    print_info(&SearchReport {
        depth,
        seldepth: 0, // The search does not tell it for an unfinished step.
        score,
        nodes: result.nodes,
        time_ms,
        hashfull: searcher.tt.hashfull(),
        pv: &line,
    });
}

/// The line of play that starts with `first`, as far as the hash table still
/// remembers it, and at most `longest` moves of it.
///
/// The search does not hand out the line of an unfinished step. But it writes
/// down in its hash table which move was best in the positions it worked out, so
/// the line can be followed there from one position to the next. It can come out
/// shorter than the search's own line, because new entries overwrite old ones.
fn remembered_line(table: &TranspositionTable, mut game: Game, first: Move, longest: usize) -> Vec<Move> {
    let mut line = Vec::new();
    let mut next = Some(first);
    while let Some(mv) = next {
        // `play` refuses a move that is not legal, so none can get printed.
        if line.len() == longest || !game.play(mv) {
            break;
        }
        line.push(mv);
        // The search looks no further than the end of the game. It also takes a
        // position that has come up before for a draw, the first time already.
        if game.status() != GameStatus::Ongoing || game.repetition_count() > 1 {
            break;
        }
        // Only where the score is exact is the stored move the best one. An
        // entry that says "at least this good" holds a move that was good
        // enough, and the search did not look at the others.
        next = table
            .probe(game.position().hash(), 0)
            .filter(|entry| entry.bound == Bound::Exact)
            .map(|entry| entry.mv);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::movegen::parse_uci_move;
    use tal_core::position::Position;

    /// A hash table that holds, for every position along this line of play, the
    /// move that comes next in it.
    fn table_along(mut game: Game, moves: &str, bound: Bound) -> TranspositionTable {
        let mut table = TranspositionTable::new(1);
        for text in moves.split(' ') {
            let mv = parse_uci_move(game.position(), text).unwrap();
            table.store(game.position().hash(), mv, 0, 1, bound, 0);
            game.play(mv);
        }
        table
    }

    /// The line that comes out if the first of these moves is the one played,
    /// and the table holds all of them.
    fn line_from(game: Game, moves: &str, bound: Bound, longest: usize) -> String {
        let table = table_along(game.clone(), moves, bound);
        let first = parse_uci_move(game.position(), moves.split(' ').next().unwrap()).unwrap();
        let line = remembered_line(&table, game, first, longest);
        line.iter().map(|mv| mv.to_uci()).collect::<Vec<_>>().join(" ")
    }

    fn game(fen: &str) -> Game {
        Game::new(Position::from_fen(fen).unwrap())
    }

    #[test]
    fn the_line_follows_the_table_but_no_further_than_asked() {
        let opening = "e2e4 e7e5 g1f3 b8c6 f1b5";
        assert_eq!(line_from(Game::startpos(), opening, Bound::Exact, 9), opening);
        assert_eq!(line_from(Game::startpos(), opening, Bound::Exact, 3), "e2e4 e7e5 g1f3");
    }

    #[test]
    fn a_reply_that_may_not_be_the_best_one_is_left_out() {
        for bound in [Bound::Lower, Bound::Upper] {
            assert_eq!(line_from(Game::startpos(), "e2e4 e7e5 g1f3", bound, 9), "e2e4");
        }
    }

    #[test]
    fn a_move_that_cannot_be_played_is_left_out() {
        let start = Game::startpos();
        let first = parse_uci_move(start.position(), "e2e4").unwrap();
        let mut after = start.clone();
        after.play(first);
        // It is Black's turn, and the table says "e2e4" once more. "No move" can
        // be in the table as well.
        for wrong in [first, Move::NULL] {
            let mut table = TranspositionTable::new(1);
            table.store(after.position().hash(), wrong, 0, 1, Bound::Exact, 0);
            assert_eq!(remembered_line(&table, start.clone(), first, 9), [first]);
        }
    }

    #[test]
    fn the_line_ends_when_the_game_does() {
        // The 50-move rule: 100 single moves without a capture or a pawn move.
        // The table does not count them, so it knows a next move all the same.
        let rook_ending = "4k3/8/8/8/8/8/8/R3K3 w - - 98 80";
        assert_eq!(line_from(game(rook_ending), "a1a2 e8e7 a2a3 e7e6", Bound::Exact, 9), "a1a2 e8e7");
    }

    #[test]
    fn the_line_ends_when_a_position_comes_back() {
        // Four moves lead back to the start. The table would go round for ever.
        let round = "g1f3 g8f6 f3g1 f6g8";
        assert_eq!(line_from(Game::startpos(), round, Bound::Exact, 99), round);

        // The same if the position was on the board earlier in the game.
        let mut later = Game::startpos();
        for text in ["g1f3", "g8f6", "f3g1"] {
            later.play_uci(text).unwrap();
        }
        assert_eq!(line_from(later, "f6g8 g1f3", Bound::Exact, 99), "f6g8");
    }
}
