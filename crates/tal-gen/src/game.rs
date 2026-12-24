//! Playing one game to its end, and deciding which positions are worth saving.
//!
//! Games are played out to the very end. Nobody resigns, because the way a
//! game ends is stored with every position saved from it.

use tal_core::game::{Game, GameStatus};
use tal_core::position::Position;
use tal_core::search::Score;
use tal_core::types::{Color, Move};
use tal_data::blocklist::BlockList;
use tal_data::mirror::mirror;
use tal_data::record::{Record, RESULT_DRAW, RESULT_LOSS, RESULT_UNKNOWN, RESULT_WIN};

use crate::player::{Player, Thought};

/// A game that is still going after this many half-moves is stopped and
/// counted as a draw. The random opening moves are included in the count.
pub const MAX_HALF_MOVES: usize = 400;

/// Positions with a score further from level than this, in centipawns, are
/// not saved. At 20 pawns the game is long decided, and squeezing out an
/// exact number there teaches nothing.
pub const SCORE_LIMIT: i32 = 2_000;

/// The ways a game can end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EndReason {
    Checkmate,
    Stalemate,
    FiftyMoveRule,
    Repetition,
    InsufficientMaterial,
    /// Stopped at `MAX_HALF_MOVES`.
    LengthLimit,
}

impl EndReason {
    pub const ALL: [EndReason; 6] = [
        EndReason::Checkmate,
        EndReason::Stalemate,
        EndReason::FiftyMoveRule,
        EndReason::Repetition,
        EndReason::InsufficientMaterial,
        EndReason::LengthLimit,
    ];

    /// The name used in the manifest.
    pub fn name(self) -> &'static str {
        match self {
            EndReason::Checkmate => "checkmate",
            EndReason::Stalemate => "stalemate",
            EndReason::FiftyMoveRule => "fifty_move_rule",
            EndReason::Repetition => "repetition",
            EndReason::InsufficientMaterial => "insufficient_material",
            EndReason::LengthLimit => "length_limit",
        }
    }
}

/// How a game ended, and who won. No winner means a draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ending {
    pub reason: EndReason,
    pub winner: Option<Color>,
}

/// Why a position was not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DropReason {
    /// The side to move is in check. Its choices are forced, so the position
    /// says little about who stands better.
    InCheck,
    /// The move chosen takes a piece or promotes a pawn. The score belongs to
    /// the position after that exchange, not to the one on the board. In a
    /// real search the "quiescence search" deals with such positions.
    CaptureOrPromotion,
    /// The search ran out of positions before finishing a single depth, so it
    /// has no real score to give.
    SearchTooShort,
    /// The search saw a forced checkmate, which is not a number of centipawns.
    MateScore,
    /// The score is beyond `SCORE_LIMIT`.
    ScoreBeyondLimit,
    /// The position is on the block-list, or its mirror image is: it occurs
    /// in the test openings, or the network could not tell it from one that
    /// does.
    BlockList,
    /// The label engine saw a forced checkmate.
    LabelMateScore,
    /// The label engine's score is beyond `SCORE_LIMIT`.
    LabelScoreBeyondLimit,
    /// The label engine's best move takes a piece or promotes a pawn. Tal
    /// preferred a quiet move here, or the position would not have come this
    /// far. But the score that would be stored is the label engine's, and it
    /// belongs to the position after the exchange.
    LabelCaptureOrPromotion,
}

impl DropReason {
    /// In the order the rules are checked.
    pub const ALL: [DropReason; 9] = [
        DropReason::InCheck,
        DropReason::CaptureOrPromotion,
        DropReason::SearchTooShort,
        DropReason::MateScore,
        DropReason::ScoreBeyondLimit,
        DropReason::BlockList,
        DropReason::LabelMateScore,
        DropReason::LabelScoreBeyondLimit,
        DropReason::LabelCaptureOrPromotion,
    ];

    /// The name used in the manifest.
    pub fn name(self) -> &'static str {
        match self {
            DropReason::InCheck => "in_check",
            DropReason::CaptureOrPromotion => "capture_or_promotion",
            DropReason::SearchTooShort => "search_too_short",
            DropReason::MateScore => "mate_score",
            DropReason::ScoreBeyondLimit => "score_beyond_limit",
            DropReason::BlockList => "blocklist",
            DropReason::LabelMateScore => "label_mate_score",
            DropReason::LabelScoreBeyondLimit => "label_score_beyond_limit",
            DropReason::LabelCaptureOrPromotion => "label_capture_or_promotion",
        }
    }
}

/// A position worth saving, waiting for the game to end so that its result
/// can be filled in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The real position from the game, with its castling rights, en passant
    /// square and move counters.
    pub pos: Position,
    /// Centipawns, from the point of view of the side to move.
    pub score: i32,
    /// The depth of the search behind the score.
    pub depth: u8,
}

/// A finished game.
#[derive(Clone, Debug)]
pub struct PlayedGame {
    pub ending: Ending,
    /// Length of the game, the random opening moves included.
    pub half_moves: usize,
    /// The positions worth saving, in the order they occurred.
    pub candidates: Vec<Candidate>,
    /// One entry for every position that was not worth saving.
    pub dropped: Vec<DropReason>,
}

/// Plays on from `game`'s current position until the game is over.
pub fn play_out(mut game: Game, player: &mut dyn Player, blocklist: &BlockList) -> Result<PlayedGame, String> {
    let mut candidates = Vec::new();
    let mut dropped = Vec::new();
    loop {
        if let Some(ending) = ending_of(&game) {
            return Ok(PlayedGame { ending, half_moves: half_moves(&game), candidates, dropped });
        }
        let thought = player.think(&game)?;
        match judge(game.position(), &thought, blocklist)? {
            Verdict::Save(candidate) => candidates.push(candidate),
            Verdict::Drop(reason) => dropped.push(reason),
        }
        if !game.play(thought.mv) {
            return Err(format!("the player chose {}, which is illegal in {}", thought.mv, game.position().to_fen()));
        }
    }
}

/// How many half-moves have been played since the game began.
fn half_moves(game: &Game) -> usize {
    game.past_hashes().len()
}

/// How the game ended, or `None` if it goes on.
fn ending_of(game: &Game) -> Option<Ending> {
    let draw = |reason| Some(Ending { reason, winner: None });
    match game.status() {
        GameStatus::Checkmate { winner } => {
            Some(Ending { reason: EndReason::Checkmate, winner: Some(winner) })
        }
        GameStatus::Stalemate => draw(EndReason::Stalemate),
        GameStatus::DrawFiftyMoves => draw(EndReason::FiftyMoveRule),
        GameStatus::DrawRepetition => draw(EndReason::Repetition),
        GameStatus::DrawInsufficientMaterial => draw(EndReason::InsufficientMaterial),
        GameStatus::Ongoing if half_moves(game) >= MAX_HALF_MOVES => draw(EndReason::LengthLimit),
        GameStatus::Ongoing => None,
    }
}

/// Whether to save a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Save(Candidate),
    Drop(DropReason),
}

/// Decides whether a position is worth saving, from what the player thought
/// about it. The rules are checked in the order of `DropReason::ALL`, and a
/// position that breaks several is counted once, under the first.
fn judge(pos: &Position, thought: &Thought, blocklist: &BlockList) -> Result<Verdict, String> {
    let drop = |reason| Ok(Verdict::Drop(reason));
    if pos.in_check() {
        return drop(DropReason::InCheck);
    }
    if changes_material(thought.mv) {
        return drop(DropReason::CaptureOrPromotion);
    }
    if thought.depth == 0 {
        return drop(DropReason::SearchTooShort);
    }
    let Score::Centipawns(score) = thought.score else {
        return drop(DropReason::MateScore);
    };
    if !within_score_limit(score) {
        return drop(DropReason::ScoreBeyondLimit);
    }
    if is_blocked(pos, blocklist)? {
        return drop(DropReason::BlockList);
    }
    // A stored depth of 255 means "255 or more".
    let depth = thought.depth.min(255) as u8;
    Ok(Verdict::Save(Candidate { pos: *pos, score, depth }))
}

/// True if the network must not see this position, because it or its mirror
/// image is on the block-list. (`mirror.rs` in `tal-data` explains why the
/// mirror image counts. A list made by `tal-data blocklist` holds the mirror
/// images already. Looking for both here protects with any other list too.)
fn is_blocked(pos: &Position, blocklist: &BlockList) -> Result<bool, String> {
    let record = Record::from_position(pos, 0, RESULT_UNKNOWN, 0, 0)?;
    Ok(blocklist.contains_record(&record) || blocklist.contains_record(&mirror(&record)))
}

/// True if a move takes a piece or promotes a pawn.
pub fn changes_material(mv: Move) -> bool {
    mv.is_capture() || mv.is_promotion()
}

/// True if a score is not too one-sided to save. Exactly the limit is fine.
pub fn within_score_limit(score: i32) -> bool {
    (-SCORE_LIMIT..=SCORE_LIMIT).contains(&score)
}

/// How the game ended, seen from `side`'s chair.
///
/// Every number in a training record is from the point of view of the side to
/// move. So one won game gives "win" for the positions where the winner was
/// to move, and "loss" for the ones where the loser was.
pub fn result_for(side: Color, winner: Option<Color>) -> u8 {
    match winner {
        None => RESULT_DRAW,
        Some(color) if color == side => RESULT_WIN,
        Some(_) => RESULT_LOSS,
    }
}

/// Packs a saved position into a training record, now that the game's winner
/// is known. The move number is read from the position itself.
pub fn to_record(candidate: &Candidate, winner: Option<Color>, source: u8) -> Result<Record, String> {
    let result = result_for(candidate.pos.side_to_move(), winner);
    Record::from_position(&candidate.pos, candidate.score, result, candidate.depth, source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::movegen::{legal_moves, parse_uci_move};
    use tal_core::types::PieceType;
    use tal_data::blocklist::position_key;
    use tal_data::record::SOURCE_TAL_SELFPLAY;

    /// A player that follows a script of moves. It gives every position a
    /// score that says which one it was: 10, 20, 30 and so on, and depth 6.
    struct Script {
        moves: Vec<String>,
        at: usize,
    }

    impl Script {
        fn new(moves: &str) -> Script {
            Script { moves: moves.split_whitespace().map(String::from).collect(), at: 0 }
        }
    }

    impl Player for Script {
        fn think(&mut self, game: &Game) -> Result<Thought, String> {
            let text = self.moves.get(self.at).ok_or("the script has run out, but the game goes on")?;
            let mv = parse_uci_move(game.position(), text).ok_or(format!("illegal move {text} in the script"))?;
            self.at += 1;
            Ok(Thought { mv, score: Score::Centipawns(10 * self.at as i32), depth: 6 })
        }
        fn forget(&mut self) {}
    }

    fn position(fen: &str) -> Position {
        Position::from_fen(fen).unwrap()
    }

    /// Plays a scripted game from the given position, saving everything the
    /// rules allow. The whole script must have been used when it ends.
    fn play_from(fen: &str, moves: &str) -> PlayedGame {
        let mut script = Script::new(moves);
        let played = play_out(Game::new(position(fen)), &mut script, &BlockList::empty()).unwrap();
        assert_eq!(script.at, script.moves.len(), "the game ended before the script did");
        assert_eq!(played.half_moves, script.moves.len());
        // Every position is either saved or dropped, never both or neither.
        assert_eq!(played.candidates.len() + played.dropped.len(), played.half_moves);
        played
    }

    fn play(moves: &str) -> PlayedGame {
        play_from(tal_core::position::START_FEN, moves)
    }

    /// The (Black to move?, result) bytes of every saved record, as they
    /// would be in the file: byte 27 and byte 26.
    fn sides_and_results(played: &PlayedGame) -> Vec<(u8, u8)> {
        played
            .candidates
            .iter()
            .map(|c| to_record(c, played.ending.winner, SOURCE_TAL_SELFPLAY).unwrap().to_bytes())
            .map(|bytes| (bytes[27], bytes[26]))
            .collect()
    }

    // The games. Each is a real, complete game that anyone can play through.

    /// 1.f3 e5 2.g4 Qh4#. Black wins.
    const FOOLS_MATE: &str = "f2f3 e7e5 g2g4 d8h4";
    /// 1.e4 e5 2.Bc4 Nc6 3.Qh5 Nf6 4.Qxf7#. White wins, with a capture.
    const SCHOLARS_MATE: &str = "e2e4 e7e5 f1c4 b8c6 d1h5 g8f6 h5f7";
    /// Sam Loyd's shortest known stalemate: 1.e3 a5 2.Qh5 Ra6 3.Qxa5 h5
    /// 4.Qxc7 Rah6 5.h4 f6 6.Qxd7+ Kf7 7.Qxb7 Qd3 8.Qxb8 Qh7 9.Qxc8 Kg6
    /// 10.Qe6. Black has no legal move and is not in check.
    const LOYDS_STALEMATE: &str = "e2e3 a7a5 d1h5 a8a6 h5a5 h7h5 a5c7 a6h6 h2h4 f7f6 \
         c7d7 e8f7 d7b7 d8d3 b7b8 d3h7 b8c8 f7g6 c8e6";
    /// Both sides move a knight out and back, twice.
    const KNIGHT_DANCE: &str = "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1 f6g8";

    const WHITE_TO_MOVE: u8 = 0;
    const BLACK_TO_MOVE: u8 = 1;
    const LOSS: u8 = 0;
    const DRAW: u8 = 1;
    const WIN: u8 = 2;

    // ---- The result, for the side to move ----

    #[test]
    fn when_black_wins_blacks_positions_are_wins_and_whites_are_losses() {
        let played = play(FOOLS_MATE);
        assert_eq!(played.ending, Ending { reason: EndReason::Checkmate, winner: Some(Color::Black) });
        assert_eq!(
            sides_and_results(&played),
            [(WHITE_TO_MOVE, LOSS), (BLACK_TO_MOVE, WIN), (WHITE_TO_MOVE, LOSS), (BLACK_TO_MOVE, WIN)]
        );
    }

    #[test]
    fn when_white_wins_whites_positions_are_wins_and_blacks_are_losses() {
        let played = play(SCHOLARS_MATE);
        assert_eq!(played.ending, Ending { reason: EndReason::Checkmate, winner: Some(Color::White) });
        // The last position is dropped: the mating move is a capture.
        assert_eq!(played.dropped, [DropReason::CaptureOrPromotion]);
        assert_eq!(
            sides_and_results(&played),
            [
                (WHITE_TO_MOVE, WIN),
                (BLACK_TO_MOVE, LOSS),
                (WHITE_TO_MOVE, WIN),
                (BLACK_TO_MOVE, LOSS),
                (WHITE_TO_MOVE, WIN),
                (BLACK_TO_MOVE, LOSS),
            ]
        );
    }

    #[test]
    fn a_draw_is_a_draw_for_both_sides() {
        let played = play(KNIGHT_DANCE);
        assert_eq!(played.ending, Ending { reason: EndReason::Repetition, winner: None });
        assert_eq!(
            sides_and_results(&played),
            [(WHITE_TO_MOVE, DRAW), (BLACK_TO_MOVE, DRAW)].repeat(4)
        );
    }

    #[test]
    fn the_result_does_not_depend_on_who_moved_first() {
        // A game that starts with Black to move, and that White wins:
        // 1...Kh8 2.Ra8#. (1...Kg8-h8 walks into it.)
        let played = play_from("6k1/5ppp/8/8/8/8/8/R5K1 b - - 0 1", "g8h8 a1a8");
        assert_eq!(played.ending.winner, Some(Color::White));
        assert_eq!(sides_and_results(&played), [(BLACK_TO_MOVE, LOSS), (WHITE_TO_MOVE, WIN)]);
    }

    // ---- What is stored ----

    #[test]
    fn a_record_holds_the_position_its_score_its_depth_and_its_move_number() {
        let played = play(FOOLS_MATE);
        let records: Vec<Record> =
            played.candidates.iter().map(|c| to_record(c, played.ending.winner, 2).unwrap()).collect();
        // The four positions of the game, written out by hand. (Records do
        // not hold castling rights, the en passant square or the half-move
        // clock, so those read "-" and "0".)
        let expected = [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1",
            "rnbqkbnr/pppppppp/8/8/8/5P2/PPPPP1PP/RNBQKBNR b - - 0 1",
            "rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w - - 0 2",
            "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b - - 0 2",
        ];
        assert_eq!(records.len(), 4);
        for (i, record) in records.iter().enumerate() {
            assert_eq!(record.to_fen(), expected[i]);
            // The script scored the positions 10, 20, 30, 40. The score is
            // stored as it is, never turned round for Black.
            assert_eq!(i32::from(record.score), 10 * (i as i32 + 1));
            assert_eq!(record.depth, 6);
            assert_eq!(record.source, SOURCE_TAL_SELFPLAY);
        }
        assert_eq!(records.iter().map(|r| r.fullmove).collect::<Vec<_>>(), [1, 1, 2, 2]);
    }

    #[test]
    fn a_candidate_keeps_the_full_position_for_the_label_engine() {
        // 1.g4 e5 2.a3 e4 3.f4 Qh4#. After 3.f4 Black could have captured en
        // passant on f3. The record cannot say so, but the candidate must.
        let played = play("g2g4 e7e5 a2a3 e5e4 f2f4 d8h4");
        assert_eq!(
            played.candidates[5].pos.to_fen(),
            "rnbqkbnr/pppp1ppp/8/8/4pPP1/P7/1PPPP2P/RNBQKBNR b KQkq f3 0 3"
        );
    }

    // ---- The save rules ----

    fn thought(pos: &Position, mv: &str, score: Score, depth: u32) -> Thought {
        Thought { mv: parse_uci_move(pos, mv).expect("a legal move"), score, depth }
    }

    /// What happens to a position when `mv` is chosen there with this score.
    fn verdict(fen: &str, mv: &str, score: Score, depth: u32) -> Verdict {
        let pos = position(fen);
        judge(&pos, &thought(&pos, mv, score, depth), &BlockList::empty()).unwrap()
    }

    fn is_saved(fen: &str, mv: &str) -> bool {
        matches!(verdict(fen, mv, Score::Centipawns(15), 6), Verdict::Save(_))
    }

    /// White can castle both ways, capture a rook, or capture en passant.
    const MANY_CHOICES: &str = "r3k2r/6pp/8/3pP3/8/8/6PP/R3K2R w KQkq d6 0 9";

    #[test]
    fn quiet_moves_are_saved() {
        assert!(is_saved(MANY_CHOICES, "h2h3")); // a pawn move
        assert!(is_saved(MANY_CHOICES, "a1d1")); // a rook move
        assert!(is_saved(MANY_CHOICES, "e1g1")); // castling, king's side
        assert!(is_saved(MANY_CHOICES, "e1c1")); // castling, queen's side
    }

    #[test]
    fn captures_and_promotions_are_dropped() {
        let drop = Verdict::Drop(DropReason::CaptureOrPromotion);
        let answer = |fen, mv| verdict(fen, mv, Score::Centipawns(15), 6);
        assert_eq!(answer(MANY_CHOICES, "a1a8"), drop); // a capture
        assert_eq!(answer(MANY_CHOICES, "e5d6"), drop); // en passant
        let promoting = "1n2k3/P7/8/8/8/8/8/4K3 w - - 0 1";
        assert_eq!(answer(promoting, "a7a8q"), drop); // a promotion
        assert_eq!(answer(promoting, "a7a8n"), drop); // to a knight, too
        assert_eq!(answer(promoting, "a7b8q"), drop); // capturing as well
    }

    #[test]
    fn positions_in_check_are_dropped() {
        // The rook on a1 gives check, and the king steps aside.
        let in_check = "4k3/8/8/8/8/8/8/r3K3 w - - 0 1";
        let answer = verdict(in_check, "e1e2", Score::Centipawns(-500), 6);
        assert_eq!(answer, Verdict::Drop(DropReason::InCheck));
        // With a bishop in between there is no check, and the same move is
        // fine.
        assert!(is_saved("4k3/8/8/8/8/8/8/r2BK3 w - - 0 1", "e1e2"));
    }

    #[test]
    fn a_score_from_an_unfinished_search_is_dropped() {
        let answer = verdict(MANY_CHOICES, "h2h3", Score::Centipawns(0), 0);
        assert_eq!(answer, Verdict::Drop(DropReason::SearchTooShort));
        assert!(matches!(verdict(MANY_CHOICES, "h2h3", Score::Centipawns(0), 1), Verdict::Save(_)));
    }

    #[test]
    fn mate_scores_are_dropped_for_both_sides() {
        for mate in [Score::Mate(1), Score::Mate(12), Score::Mate(-1), Score::Mate(-12)] {
            assert_eq!(verdict(MANY_CHOICES, "h2h3", mate, 9), Verdict::Drop(DropReason::MateScore));
        }
    }

    #[test]
    fn exactly_twenty_pawns_is_saved_and_one_centipawn_more_is_not() {
        let answer = |cp| verdict(MANY_CHOICES, "h2h3", Score::Centipawns(cp), 9);
        for cp in [2_000, -2_000, 0, 1_999] {
            assert!(matches!(answer(cp), Verdict::Save(c) if c.score == cp && c.depth == 9), "{cp}");
        }
        for cp in [2_001, -2_001, 20_000, i32::MIN, i32::MAX] {
            assert_eq!(answer(cp), Verdict::Drop(DropReason::ScoreBeyondLimit), "{cp}");
        }
    }

    #[test]
    fn very_deep_searches_are_stored_as_255() {
        for (depth, stored) in [(1, 1), (126, 126), (255, 255), (256, 255), (1_000, 255)] {
            let answer = verdict(MANY_CHOICES, "h2h3", Score::Centipawns(5), depth);
            assert!(matches!(answer, Verdict::Save(c) if c.depth == stored), "{depth}: {answer:?}");
        }
    }

    #[test]
    fn positions_on_the_block_list_are_skipped_and_counted() {
        // Block the position after 1.f3 e5. The FEN is written by hand, with
        // castling rights that differ from the game's, which must not matter.
        let blocked = position("rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w - - 7 40");
        let list = BlockList::from_keys(vec![position_key(&blocked).unwrap()]);
        let played = play_out(Game::startpos(), &mut Script::new(FOOLS_MATE), &list).unwrap();
        assert_eq!(played.dropped, [DropReason::BlockList]);
        // Scores 10, 20 and 40 are left: the third position is the one missing.
        assert_eq!(played.candidates.iter().map(|c| c.score).collect::<Vec<_>>(), [10, 20, 40]);
    }

    #[test]
    fn a_position_that_breaks_several_rules_is_counted_under_the_first() {
        // Start with a position that breaks every rule at once, and mend one
        // thing at a time. Each step must uncover the next reason.
        let checked = position("4k3/8/8/8/8/2B5/8/r3K3 w - - 0 1");
        let shielded = position("4k3/8/8/8/8/2B5/8/r2BK3 w - - 0 1");
        let both = [&checked, &shielded].map(|pos| position_key(pos).unwrap());
        let blocked = BlockList::from_keys(both.to_vec());
        let reason = |pos: &Position, mv, score, depth| match judge(pos, &thought(pos, mv, score, depth), &blocked) {
            Ok(Verdict::Drop(reason)) => reason,
            other => panic!("expected a drop, got {other:?}"),
        };
        let mate = Score::Mate(4);
        assert_eq!(reason(&checked, "c3a1", mate, 0), DropReason::InCheck);
        assert_eq!(reason(&shielded, "c3a1", mate, 0), DropReason::CaptureOrPromotion);
        assert_eq!(reason(&shielded, "e1e2", mate, 0), DropReason::SearchTooShort);
        assert_eq!(reason(&shielded, "e1e2", mate, 3), DropReason::MateScore);
        assert_eq!(reason(&shielded, "e1e2", Score::Centipawns(5_000), 3), DropReason::ScoreBeyondLimit);
        assert_eq!(reason(&shielded, "e1e2", Score::Centipawns(50), 3), DropReason::BlockList);
    }

    // ---- The ways a game can end ----

    #[test]
    fn stalemate() {
        let played = play(LOYDS_STALEMATE);
        assert_eq!(played.ending, Ending { reason: EndReason::Stalemate, winner: None });
        assert_eq!(played.half_moves, 19);
        assert!(sides_and_results(&played).iter().all(|&(_, result)| result == DRAW));
    }

    #[test]
    fn the_fifty_move_rule() {
        // 98 half-moves without a capture or pawn move, and then two more.
        let played = play_from("4k3/8/8/8/8/8/8/R3K3 w - - 98 80", "a1a2 e8d8");
        assert_eq!(played.ending, Ending { reason: EndReason::FiftyMoveRule, winner: None });
        // A checkmate on the hundredth half-move still wins.
        let played = play_from("7k/8/6K1/8/8/8/8/R7 w - - 99 80", "a1a8");
        assert_eq!(played.ending, Ending { reason: EndReason::Checkmate, winner: Some(Color::White) });
    }

    #[test]
    fn threefold_repetition_needs_the_third_time() {
        // `play` fails if the game ends before the script does, so this also
        // shows that the second occurrence, after four half-moves, is not yet
        // the end.
        let played = play(KNIGHT_DANCE);
        assert_eq!(played.ending.reason, EndReason::Repetition);
        assert_eq!(played.half_moves, 8);
    }

    #[test]
    fn insufficient_material() {
        // The king takes the last piece. Two bare kings are left.
        let played = play_from("k7/8/8/8/8/8/1r6/K7 w - - 0 1", "a1b2");
        assert_eq!(played.ending, Ending { reason: EndReason::InsufficientMaterial, winner: None });
    }

    /// A player that avoids every ending for as long as it can: it takes the
    /// first move that captures nothing, gives no check and does not repeat a
    /// position, and it pushes a pawn before the 50-move rule comes near.
    struct Wanderer;

    impl Player for Wanderer {
        fn think(&mut self, game: &Game) -> Result<Thought, String> {
            let pos = game.position();
            let pawn_wanted = pos.halfmove_clock() >= 90;
            let is_pawn = |mv: Move| pos.piece_type_on(mv.from()) == Some(PieceType::Pawn);
            let is_new = |mv: Move| {
                let mut next = game.clone();
                next.play(mv)
                    && next.status() == GameStatus::Ongoing
                    && next.repetition_count() == 1
                    && !next.position().in_check()
            };
            legal_moves(pos)
                .iter()
                .find(|&mv| !mv.is_capture() && is_pawn(mv) == pawn_wanted && is_new(mv))
                .map(|mv| Thought { mv, score: Score::Centipawns(0), depth: 1 })
                .ok_or(format!("nowhere left to wander in {}", pos.to_fen()))
        }
        fn forget(&mut self) {}
    }

    #[test]
    fn a_game_is_stopped_after_exactly_400_half_moves() {
        let played = play_out(Game::startpos(), &mut Wanderer, &BlockList::empty()).unwrap();
        assert_eq!(played.half_moves, 400);
        assert_eq!(played.ending, Ending { reason: EndReason::LengthLimit, winner: None });
        assert!(sides_and_results(&played).iter().all(|&(_, result)| result == DRAW));
    }

    #[test]
    fn an_illegal_move_is_an_error() {
        /// Always wants to play e2e4, even when it is not there to be played.
        struct Stubborn;
        impl Player for Stubborn {
            fn think(&mut self, _: &Game) -> Result<Thought, String> {
                let mv = parse_uci_move(&Position::startpos(), "e2e4").unwrap();
                Ok(Thought { mv, score: Score::Centipawns(0), depth: 1 })
            }
            fn forget(&mut self) {}
        }
        let problem = play_out(Game::startpos(), &mut Stubborn, &BlockList::empty()).unwrap_err();
        assert!(problem.contains("illegal"), "{problem}");
    }
}
