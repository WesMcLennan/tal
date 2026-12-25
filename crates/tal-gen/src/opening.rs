//! The random first moves of each game.
//!
//! Tal always plays the same move in the same position. If every game began
//! from the normal starting position, every game would be the same game. So
//! the first 8 half-moves (a half-move is one turn of one player) are chosen
//! at random from the legal moves, and Tal takes over from there.
//!
//! Random moves often hand one side a won game, which teaches little. So an
//! opening is thrown away, and a new one drawn, if the game is already over
//! or if a quick search says one side is more than 3 pawns ahead.
//!
//! In mixed games two different evaluations meet, and they do not always agree
//! on what is level. If only one of them were asked, every game would begin
//! from a position that suits its judgement. So both are asked, each does a
//! quick search of its own, and an opening is played only if both find it
//! level. That treats the two alike, whichever of them has White.
//!
//! No opening file is ever read here. The openings Tal is tested on must
//! never become training data.

use tal_core::game::{Game, GameStatus};
use tal_core::movegen::legal_moves;
use tal_core::search::Score;
use tal_data::rng::Rng;

use crate::player::Player;

/// How many half-moves are chosen at random.
pub const OPENING_HALF_MOVES: usize = 8;

/// An opening is refused if the quick search puts it further from level than
/// this, in centipawns (100 = one pawn).
pub const OPENING_LIMIT: i32 = 300;

/// If this many openings in a row are refused, something is wrong with the
/// settings and the run stops. Normally about nine in ten are fine (99 of
/// 1,099 were refused in a run of 1,000 games with 5,000 positions per move),
/// so this cannot happen by bad luck.
pub const MAX_TRIES: usize = 1_000;

/// Why an opening was thrown away.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Refusal {
    /// The random moves had already ended the game.
    GameOver,
    /// The quick search saw a forced checkmate, or a score beyond the limit.
    BeyondLimit,
    /// The quick search ran out of positions before it had looked even one
    /// half-move ahead, so nothing is known about this opening.
    SearchTooShort,
}

impl Refusal {
    pub const ALL: [Refusal; 3] = [Refusal::GameOver, Refusal::BeyondLimit, Refusal::SearchTooShort];

    /// The name used in the manifest.
    pub fn name(self) -> &'static str {
        match self {
            Refusal::GameOver => "game_over",
            Refusal::BeyondLimit => "beyond_limit",
            Refusal::SearchTooShort => "search_too_short",
        }
    }
}

/// The random generator for one game.
///
/// It depends on the run's seed and the game's number and on nothing else.
/// That is what lets several games run at once without changing the result:
/// game 17 is the same game whichever thread plays it, and whenever.
///
/// Adding the two numbers together would be a trap: game 1 of seed 5 and game
/// 0 of seed 6 would be the same game, so two runs with neighbouring seeds
/// would make almost the same data. So the seed is scrambled first, by
/// drawing one number from a generator started with it.
pub fn game_rng(seed: u64, game_number: u64) -> Rng {
    let scrambled = Rng::new(seed).next_u64();
    Rng::new(scrambled ^ game_number)
}

/// Draws openings until one is good enough to play from. Also returns why the
/// earlier ones were thrown away. The `judges` are everybody who will play the
/// game. Each does the quick search, always with an empty memory, so an opening
/// is judged the same way whatever was refused before it.
pub fn draw_opening(rng: &mut Rng, judges: &mut [&mut dyn Player]) -> Result<(Game, Vec<Refusal>), String> {
    let mut refused = Vec::new();
    while refused.len() < MAX_TRIES {
        let game = random_moves(rng)?;
        match problem_with(&game, judges)? {
            None => return Ok((game, refused)),
            Some(refusal) => refused.push(refusal),
        }
    }
    let share = |kind: Refusal| refused.iter().filter(|&&r| r == kind).count();
    Err(format!(
        "{MAX_TRIES} random openings in a row were refused ({} already over, {} scored beyond {OPENING_LIMIT} \
         centipawns, {} where the quick search did not finish a single depth). That is not bad luck: --nodes is \
         too small, or the evaluation gives nonsense scores",
        share(Refusal::GameOver),
        share(Refusal::BeyondLimit),
        share(Refusal::SearchTooShort),
    ))
}

/// Plays random legal moves from the starting position, each legal move
/// equally likely. Stops early if the game ends.
fn random_moves(rng: &mut Rng) -> Result<Game, String> {
    let mut game = Game::startpos();
    for _ in 0..OPENING_HALF_MOVES {
        if game.status() != GameStatus::Ongoing {
            break;
        }
        let moves = legal_moves(game.position());
        let mv = moves.get(rng.below(moves.len() as u64) as usize);
        if !game.play(mv) {
            return Err(format!("the legal move {mv} was refused in {}", game.position().to_fen()));
        }
    }
    Ok(game)
}

/// What is wrong with this opening, or `None` if it can be played. One judge
/// who finds something wrong with it is enough.
fn problem_with(game: &Game, judges: &mut [&mut dyn Player]) -> Result<Option<Refusal>, String> {
    if game.status() != GameStatus::Ongoing {
        return Ok(Some(Refusal::GameOver));
    }
    for judge in judges {
        judge.forget();
        let thought = judge.think(game)?;
        if thought.depth == 0 {
            return Ok(Some(Refusal::SearchTooShort));
        }
        match thought.score {
            Score::Centipawns(cp) if (-OPENING_LIMIT..=OPENING_LIMIT).contains(&cp) => {}
            Score::Centipawns(_) | Score::Mate(_) => return Ok(Some(Refusal::BeyondLimit)),
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{SearchPlayer, Thought};
    use tal_core::eval::{AnyEval, PstEval};
    use tal_core::types::Move;

    /// A judge that gives prepared answers instead of searching, and remembers
    /// which positions it was shown. It refuses to answer if it was not told
    /// to forget the position before.
    struct ScriptedJudge {
        answers: Vec<(Score, u32)>,
        shown: Vec<String>,
        memory_is_empty: bool,
    }

    impl ScriptedJudge {
        fn new(answers: &[(Score, u32)]) -> ScriptedJudge {
            ScriptedJudge { answers: answers.to_vec(), shown: Vec::new(), memory_is_empty: false }
        }
    }

    impl Player for ScriptedJudge {
        fn think(&mut self, game: &Game) -> Result<Thought, String> {
            assert!(self.memory_is_empty, "asked while it still remembered something else");
            self.memory_is_empty = false;
            let (score, depth) = *self.answers.get(self.shown.len()).ok_or("the script has run out")?;
            self.shown.push(game.position().to_fen());
            Ok(Thought { mv: Move::NULL, score, depth })
        }
        fn forget(&mut self) {
            self.memory_is_empty = true;
        }
    }

    fn cp(score: i32) -> (Score, u32) {
        (Score::Centipawns(score), 4)
    }

    fn verdict(answer: (Score, u32)) -> Option<Refusal> {
        problem_with(&Game::startpos(), &mut [&mut ScriptedJudge::new(&[answer])]).unwrap()
    }

    #[test]
    fn exactly_three_pawns_is_allowed_and_one_centipawn_more_is_not() {
        assert_eq!(verdict(cp(0)), None);
        assert_eq!(verdict(cp(300)), None);
        assert_eq!(verdict(cp(-300)), None);
        assert_eq!(verdict(cp(301)), Some(Refusal::BeyondLimit));
        assert_eq!(verdict(cp(-301)), Some(Refusal::BeyondLimit));
        assert_eq!(verdict((Score::Mate(3), 6)), Some(Refusal::BeyondLimit));
        assert_eq!(verdict((Score::Mate(-3), 6)), Some(Refusal::BeyondLimit));
    }

    #[test]
    fn a_score_from_an_unfinished_search_proves_nothing() {
        assert_eq!(verdict((Score::Centipawns(0), 0)), Some(Refusal::SearchTooShort));
    }

    #[test]
    fn an_opening_that_ends_the_game_is_refused_without_a_search() {
        // Fool's mate, and a threefold repetition of the starting position.
        // Both fit into 8 half-moves.
        for moves in ["f2f3 e7e5 g2g4 d8h4", "g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1 f6g8"] {
            let mut game = Game::startpos();
            for mv in moves.split_whitespace() {
                game.play_uci(mv).unwrap();
            }
            // The script is empty: asking the judge anything would fail.
            let mut judge = ScriptedJudge::new(&[]);
            assert_eq!(problem_with(&game, &mut [&mut judge]).unwrap(), Some(Refusal::GameOver), "{moves}");
        }
    }

    #[test]
    fn of_two_judges_each_can_refuse_an_opening() {
        let verdict = |first, second| {
            let (mut one, mut two) = (ScriptedJudge::new(&[first]), ScriptedJudge::new(&[second]));
            problem_with(&Game::startpos(), &mut [&mut one, &mut two]).unwrap()
        };
        let too_short = (Score::Centipawns(0), 0);
        assert_eq!(verdict(cp(300), cp(-300)), None);
        for (bad, refusal) in [(cp(301), Refusal::BeyondLimit), (too_short, Refusal::SearchTooShort)] {
            assert_eq!(verdict(bad, cp(0)), Some(refusal));
            assert_eq!(verdict(cp(0), bad), Some(refusal));
        }

        // The opening that is played is one that both have seen and accepted.
        let mut one = ScriptedJudge::new(&[cp(0), cp(999), cp(1)]);
        let mut two = ScriptedJudge::new(&[cp(999), cp(2)]);
        let (game, refused) = draw_opening(&mut Rng::new(1), &mut [&mut one, &mut two]).unwrap();
        assert_eq!(refused, [Refusal::BeyondLimit; 2]);
        let played = Some(game.position().to_fen());
        assert_eq!((one.shown.last(), two.shown.last()), (played.as_ref(), played.as_ref()));
        assert_eq!((one.shown.len(), two.shown.len()), (3, 2));
    }

    #[test]
    fn refused_openings_are_redrawn_until_one_is_good() {
        // The judge dislikes the first three. The fourth must be returned.
        let mut judge = ScriptedJudge::new(&[cp(301), (Score::Mate(-1), 5), (Score::Centipawns(7), 0), cp(-300)]);
        let (game, refused) = draw_opening(&mut Rng::new(1), &mut [&mut judge]).unwrap();
        assert_eq!(refused, [Refusal::BeyondLimit, Refusal::BeyondLimit, Refusal::SearchTooShort]);
        assert_eq!(judge.shown.len(), 4);
        assert_eq!(game.position().to_fen(), judge.shown[3]);
        // Four different openings were tried, not the same one four times.
        for i in 0..4 {
            for j in 0..i {
                assert_ne!(judge.shown[i], judge.shown[j]);
            }
        }
    }

    #[test]
    fn giving_up_is_an_error_not_an_endless_loop() {
        let mut judge = ScriptedJudge::new(&vec![cp(9_999); MAX_TRIES + 1]);
        let problem = draw_opening(&mut Rng::new(1), &mut [&mut judge]).err().unwrap();
        assert!(problem.contains("--nodes"), "{problem}");
        assert_eq!(judge.shown.len(), MAX_TRIES);
    }

    #[test]
    fn random_openings_have_eight_half_moves_or_ended_early() {
        let mut already_over = 0;
        for seed in 0..20_000 {
            let game = random_moves(&mut Rng::new(seed)).unwrap();
            let half_moves = game.past_hashes().len();
            if game.status() == GameStatus::Ongoing {
                assert_eq!(half_moves, 8);
                assert_eq!(game.position().fullmove_number(), 5);
            } else {
                assert!(half_moves <= 8);
                already_over += 1;
            }
        }
        // It is rare (3 of these 20,000), but it does happen, so the "game
        // over" rule is needed.
        assert!(already_over > 0);
    }

    #[test]
    fn every_legal_first_move_can_be_drawn() {
        let mut first_moves = std::collections::BTreeSet::new();
        for game_number in 0..400 {
            let moves = legal_moves(Game::startpos().position());
            let mut rng = game_rng(99, game_number);
            first_moves.insert(moves.get(rng.below(moves.len() as u64) as usize).to_uci());
        }
        assert_eq!(first_moves.len(), 20);
    }

    #[test]
    fn each_game_has_its_own_random_numbers() {
        // The first number of every generator, for neighbouring seeds and
        // games. Any two alike would mean the same game made twice.
        let mut firsts = std::collections::BTreeSet::new();
        for seed in 0..50 {
            for game_number in 0..200 {
                firsts.insert(game_rng(seed, game_number).next_u64());
            }
        }
        assert_eq!(firsts.len(), 50 * 200);
        // The same seed and game always give the same generator.
        assert_eq!(game_rng(5, 17), game_rng(5, 17));
    }

    #[test]
    fn a_real_search_only_lets_level_openings_through() {
        let mut refused_in_all = 0;
        for game_number in 0..40 {
            let mut judge = SearchPlayer::new(AnyEval::Pst(PstEval::new()), 2_000, 1);
            let (game, refused) = draw_opening(&mut game_rng(3, game_number), &mut [&mut judge]).unwrap();
            refused_in_all += refused.len();
            assert_eq!(game.past_hashes().len(), 8);
            assert_eq!(game.status(), GameStatus::Ongoing);
            // Ask a brand-new player. It must agree that the opening is level.
            let mut second_opinion = SearchPlayer::new(AnyEval::Pst(PstEval::new()), 2_000, 1);
            let thought = second_opinion.think(&game).unwrap();
            assert!(matches!(thought.score, Score::Centipawns(cp) if cp.abs() <= 300), "{thought:?}");
        }
        assert!(refused_in_all > 0, "no opening was ever refused");
    }
}
