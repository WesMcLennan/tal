//! The command `pick`: from a file of games to the questions of the exam.
//!
//! # Which games
//!
//! A game gives a question if all of this is true:
//!
//! 1. Its text can be read (see `games.rs`).
//! 2. It is ordinary chess from the normal starting position, and not Chess960
//!    or another variant.
//! 3. Both players have the title GM: grandmaster, the highest there is.
//! 4. It lasted at least 30 full moves, which is 60 half-moves. (A half-move is
//!    one turn of one player.)
//! 5. Its moves are legal, and its tags do not contradict each other.
//! 6. No earlier game in the file has exactly the same moves. Otherwise it is
//!    most likely the same game a second time.
//! 7. The position drawn from it is not one of the test openings (below).
//!
//! The rules are checked in this order. A game that breaks one is counted under
//! the first one it breaks, so the numbers add up to the number of games.
//!
//! # Which position
//!
//! One from each game, drawn at random. Two positions of the same game are close
//! relatives, and long games would count for more than short ones.
//!
//! Not from the first 10 moves, where grandmasters mostly repeat what they have
//! learned by heart. And not from the last 10 half-moves, where most games are as
//! good as over. The player who made the move may be either of the two.
//!
//! The draw depends on the seed and on the game's place in the file, and on
//! nothing else. So the same seed and file always give the same exam.
//!
//! # The test openings
//!
//! Positions on the block-list of test openings are left out and counted. The
//! exam is no training, so this would not be strictly necessary. But the list
//! exists so that nothing about those openings is ever looked at while Tal is
//! being improved, and the worst cases of the exam will certainly be looked at.

use std::collections::HashSet;
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use tal_core::position::Position;
use tal_data::blocklist::BlockList;
use tal_data::console;
use tal_data::manifest::with_ending;
use tal_data::openings::load_list;
use tal_data::pgn::{GameText, PgnReader};
use tal_data::pretty::with_commas;
use tal_data::sha256::{sha256, Sha256};
use tal_gen::opening::game_rng;

use crate::games::Pieces;
use crate::question::{GameInfo, Question, COLUMNS, KIND};
use crate::sheet::{tidy, Notes};
use crate::PROGRAM;

/// The shortest game that is used, in half-moves: 30 full moves.
const SHORTEST_GAME: usize = 60;

/// So many half-moves have been played before the earliest position that can be
/// drawn: 10 full moves.
const OPENING: usize = 20;

/// So many half-moves follow after the latest position that can be drawn.
const ENDING: usize = 10;

/// No more than this many damaged games are described one by one.
const MOST_COMPLAINTS: u64 = 10;

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub seed: u64,
    pub blocklist: PathBuf,
    pub out: PathBuf,
}

/// Why a game gave no question, in the order in which it is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Damaged,
    OtherChess,
    NotGrandmasters,
    TooShort,
    Unplayable,
    Repeated,
    Blocked,
}

impl Reason {
    pub const ALL: [Reason; 7] = [
        Reason::Damaged,
        Reason::OtherChess,
        Reason::NotGrandmasters,
        Reason::TooShort,
        Reason::Unplayable,
        Reason::Repeated,
        Reason::Blocked,
    ];

    fn words(self) -> &'static str {
        match self {
            Reason::Damaged => "damaged text",
            Reason::OtherChess => "not ordinary chess from the normal start",
            Reason::NotGrandmasters => "not between two grandmasters",
            Reason::TooShort => "shorter than 30 full moves",
            Reason::Unplayable => "illegal moves or contradictory tags",
            Reason::Repeated => "same moves as an earlier game",
            Reason::Blocked => "position on the block-list of test openings",
        }
    }
}

/// What came out of a file of games.
#[derive(Debug, Default)]
pub struct Picked {
    pub games: u64,
    pub questions: Vec<Question>,
    /// How many games were left out for each reason, in the order of
    /// `Reason::ALL`.
    pub skipped: [u64; Reason::ALL.len()],
    /// The size and the fingerprint of everything that was read.
    pub bytes: u64,
    pub sha256: String,
}

/// Does everything `tal-exam pick` promises. Returns a summary to print.
pub fn run(input: impl BufRead, settings: &Settings) -> Result<String, String> {
    prepare(&settings.out)?;
    let blocklist = load_list(&settings.blocklist)?;
    let picked = pick(input, settings.seed, &blocklist, &mut |remark| {
        console::remark(&format!("tal-exam: {remark}"));
    })?;
    if picked.questions.is_empty() {
        return Err(format!("no position was picked. Nothing was written.\n{}", counts(&picked)));
    }

    // Written under another name first. So a file under its real name is always
    // complete.
    let unfinished = with_ending(&settings.out, ".part");
    let cannot = |e| format!("cannot write {}: {e}", settings.out.display());
    fs::write(&unfinished, file_text(&picked, settings.seed, &blocklist)).map_err(cannot)?;
    fs::rename(&unfinished, &settings.out).map_err(cannot)?;
    Ok(format!("{}Written to {}\n", counts(&picked), settings.out.display()))
}

/// Refuses to overwrite anything, and makes the folder for the file if needed.
pub fn prepare(out: &Path) -> Result<(), String> {
    if out.exists() {
        return Err(format!(
            "{} already exists. Nothing is overwritten: move it away or choose another name",
            out.display()
        ));
    }
    match out.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => fs::create_dir_all(folder)
            .map_err(|e| format!("cannot make the folder {}: {e}", folder.display())),
        _ => Ok(()),
    }
}

/// Goes through all the games and draws the questions. `say` is given remarks
/// for the user.
pub fn pick(
    input: impl BufRead,
    seed: u64,
    blocklist: &BlockList,
    say: &mut dyn FnMut(&str),
) -> Result<Picked, String> {
    let mut picked = Picked::default();
    let mut fingerprint = Sha256::new();
    let mut known_games = HashSet::new();
    let mut pieces = Pieces::new(input);
    let mut damage_at_the_end = None;

    while let Some(piece) = pieces.next()? {
        picked.bytes += piece.text.len() as u64;
        fingerprint.update(&piece.text);
        let mut reader = PgnReader::for_a_piece(&piece.text[..], picked.games, piece.line);
        loop {
            let outcome = match reader.next_game() {
                Ok(None) => break,
                Ok(Some(game)) => {
                    damage_at_the_end = None;
                    question_from(&game, seed, blocklist, &mut known_games)
                }
                Err(problem) => {
                    damage_at_the_end = Some(problem.clone());
                    Err((Reason::Damaged, problem))
                }
            };
            picked.games += 1;
            match outcome {
                Ok(question) => {
                    let number = picked.questions.len() as u64 + 1;
                    picked.questions.push(Question { number, ..question });
                }
                Err((reason, details)) => {
                    picked.skipped[reason as usize] += 1;
                    // Of a thousand games by players without a title, nobody
                    // wants to read. But something may be wrong with these.
                    if matches!(reason, Reason::Damaged | Reason::Unplayable) {
                        complain(&picked, &details, say);
                    }
                    if reason == Reason::Damaged {
                        break; // The reader has lost its place in this piece.
                    }
                }
            }
        }
    }

    if let Some(problem) = damage_at_the_end {
        return Err(format!(
            "the last game is damaged, so the games have probably been cut short on their way here: {}",
            tidy(&problem)
        ));
    }
    if picked.games == 0 {
        return Err("there are no games in the input".to_string());
    }
    picked.sha256 = fingerprint.finish();
    Ok(picked)
}

/// Says which game was left out and why, but not without end. The details can
/// quote the file, and a terminal obeys certain characters. Hence `tidy`.
fn complain(picked: &Picked, details: &str, say: &mut dyn FnMut(&str)) {
    let so_far = picked.skipped[Reason::Damaged as usize] + picked.skipped[Reason::Unplayable as usize];
    if so_far <= MOST_COMPLAINTS {
        say(&format!("left out: {}", tidy(details)));
    } else if so_far == MOST_COMPLAINTS + 1 {
        say("more games like these are only counted");
    }
}

/// The question a game gives (still without its number), or the reason why it
/// gives none, with details.
fn question_from(
    game: &GameText,
    seed: u64,
    blocklist: &BlockList,
    known_games: &mut HashSet<Vec<u16>>,
) -> Result<Question, (Reason, String)> {
    let skip = |reason: Reason| Err((reason, String::new()));
    let unplayable = |problem| (Reason::Unplayable, problem);

    // This comes first because the rest means nothing for another kind of chess.
    let variant = game.tag("Variant").map_err(unplayable)?;
    if variant.is_some_and(|name| !name.eq_ignore_ascii_case("Standard")) {
        return skip(Reason::OtherChess);
    }
    for title in ["WhiteTitle", "BlackTitle"] {
        if game.tag(title).map_err(unplayable)? != Some("GM") {
            return skip(Reason::NotGrandmasters);
        }
    }
    let half_moves = game.move_texts().count();
    if half_moves < SHORTEST_GAME {
        return skip(Reason::TooShort);
    }
    let info = GameInfo::from_tags(game).map_err(unplayable)?;
    let played = game.replay().map_err(unplayable)?;
    if played.positions[0] != Position::startpos() {
        return skip(Reason::OtherChess);
    }
    if !known_games.insert(played.moves.iter().map(|mv| mv.raw()).collect()) {
        return skip(Reason::Repeated);
    }

    let at = draw(seed, game.number, half_moves);
    let position = played.positions[at];
    if blocklist.contains_position(&position).map_err(unplayable)? {
        return skip(Reason::Blocked);
    }
    Ok(Question { number: 0, position, grandmaster_move: played.moves[at], game: info })
}

/// Draws a position of a game: how many half-moves are played before it. All
/// the positions that are allowed are equally likely.
fn draw(seed: u64, game_number: u64, half_moves: usize) -> usize {
    let latest = half_moves - ENDING;
    let choices = latest - OPENING + 1;
    OPENING + game_rng(seed, game_number).below(choices as u64) as usize
}

/// The numbers for the screen. They add up to the number of games.
fn counts(picked: &Picked) -> String {
    let line = |what: &str, number: u64| format!("  {what:<54}{:>8}\n", with_commas(number));
    let mut text = format!("{:<56}{:>8}\n", "Games read", with_commas(picked.games));
    for (reason, &number) in Reason::ALL.iter().zip(&picked.skipped) {
        text.push_str(&line(&format!("skipped: {}", reason.words()), number));
    }
    text + &line("kept, one position from each", picked.questions.len() as u64)
}

/// The whole positions file.
fn file_text(picked: &Picked, seed: u64, blocklist: &BlockList) -> String {
    let mut notes = Notes::new(KIND);
    notes.add(
        "what",
        "one position from each of many games between grandmasters, to test Tal. Not for training",
    );
    notes.add("program", PROGRAM);
    notes.add("seed", seed);
    notes.add("games, bytes", picked.bytes);
    notes.add("games, sha256", &picked.sha256);
    notes.add("block-list, sha256", sha256(&blocklist.to_bytes()));
    notes.add("games read", picked.games);
    for (reason, number) in Reason::ALL.iter().zip(picked.skipped) {
        notes.add(&format!("skipped, {}", reason.words()), number);
    }
    notes.add("positions", picked.questions.len());
    let mut text = notes.to_text(&COLUMNS);
    for question in &picked.questions {
        text.push_str(&question.to_row());
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::question::Exam;
    use tal_data::blocklist::position_key;

    /// A made-up game in which the knights only go out and back again. It has
    /// no other point than to be legal and as long as a test wants it. Its
    /// positions differ in nothing but the move counters.
    fn knights(half_moves: usize) -> String {
        let mut text = String::new();
        for (i, mv) in ["Nf3", "Nf6", "Ng1", "Ng8"].iter().cycle().take(half_moves).enumerate() {
            if i % 2 == 0 {
                text.push_str(&format!("{}. ", i / 2 + 1));
            }
            text.push_str(mv);
            text.push(' ');
        }
        text
    }

    /// The text of a game. `tags` go after the usual ones.
    fn game(titles: [&str; 2], tags: &str, moves: &str) -> String {
        format!(
            "[Event \"Test\"]\n[White \"Ann\"]\n[Black \"Bob\"]\n[WhiteTitle \"{}\"]\n[BlackTitle \"{}\"]\n{tags}\n\
             {moves}*\n\n",
            titles[0], titles[1]
        )
    }

    fn gm_game(half_moves: usize) -> String {
        game(["GM", "GM"], "", &knights(half_moves))
    }

    /// Picks from these games with this block-list. The remarks are thrown away.
    fn pick_quietly(text: &str, seed: u64, blocklist: &BlockList) -> Result<Picked, String> {
        pick(text.as_bytes(), seed, blocklist, &mut |_| {})
    }

    fn picked(text: &str, seed: u64) -> Picked {
        pick_quietly(text, seed, &BlockList::empty()).unwrap()
    }

    /// How many half-moves were played before a question's position.
    fn half_moves_before(question: &Question) -> usize {
        let pos = &question.position;
        2 * (usize::from(pos.fullmove_number()) - 1) + pos.side_to_move().idx()
    }

    #[test]
    fn the_draw_stays_between_the_opening_and_the_end() {
        for half_moves in [60, 61, 100, 318] {
            let mut drawn: Vec<usize> = (0..20_000).map(|number| draw(7, number, half_moves)).collect();
            drawn.sort_unstable();
            drawn.dedup();
            // Every allowed place turns up, the first and the last included.
            assert_eq!(drawn, (20..=half_moves - 10).collect::<Vec<usize>>(), "{half_moves}");
        }
    }

    #[test]
    fn the_draw_depends_on_the_seed_and_the_place_in_the_file_only() {
        let games: String = (60..120).map(gm_game).collect();
        let first = picked(&games, 1);
        assert_eq!(first.questions.len(), 60);
        assert_eq!(first.questions, picked(&games, 1).questions);
        assert_ne!(first.questions, picked(&games, 2).questions);

        // Replacing one game leaves the draws from all the others alone.
        let other: String = (60..120).map(|n| gm_game(if n == 60 { 200 } else { n })).collect();
        assert_eq!(first.questions[1..], picked(&other, 1).questions[1..]);
        for (question, half_moves) in first.questions.iter().zip(60..) {
            let at = half_moves_before(question);
            assert!((20..=half_moves - 10).contains(&at), "{at} of {half_moves}");
            assert_eq!(at, draw(1, question.number, half_moves));
        }
    }

    #[test]
    fn a_question_holds_the_move_that_was_really_played() {
        let games: String = (60..100).map(gm_game).collect();
        for question in picked(&games, 3).questions {
            let expected = ["g1f3", "g8f6", "f3g1", "f6g8"][half_moves_before(&question) % 4];
            assert_eq!(question.grandmaster_move.to_uci(), expected, "{}", question.position.to_fen());
            assert_eq!(question.game.white, "Ann");
        }
    }

    #[test]
    fn every_game_that_is_left_out_is_counted_under_its_reason() {
        let no_castling = "[SetUp \"1\"]\n[FEN \"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1\"]\n";
        for (text, reason) in [
            (game(["GM", "GM"], "[Variant \"Chess960\"]\n", &knights(80)), Reason::OtherChess),
            // The real file has games like this one.
            (
                game(
                    ["GM", "GM"],
                    &format!("[Variant \"Chess960\"]\n{no_castling}{no_castling}"),
                    &knights(80),
                ),
                Reason::OtherChess,
            ),
            (game(["GM", "GM"], no_castling, &knights(80)), Reason::OtherChess),
            (game(["GM", "IM"], "", &knights(80)), Reason::NotGrandmasters),
            (game(["WGM", "GM"], "", &knights(80)), Reason::NotGrandmasters),
            (game(["", "GM"], "", &knights(80)), Reason::NotGrandmasters),
            (knights(80) + "*\n\n", Reason::NotGrandmasters),
            (gm_game(59), Reason::TooShort),
            (gm_game(0), Reason::TooShort),
            (gm_game(80).replace("20. Ng1 ", "20. Ng4 "), Reason::Unplayable),
            (gm_game(80).replace("20. Ng1 ", "21. Ng1 "), Reason::Unplayable),
            (game(["GM", "GM"], "[Result \"1-0\"]\n", &knights(80)), Reason::Unplayable),
            (game(["GM", "GM"], "[White \"Eve\"]\n", &knights(80)), Reason::Unplayable),
            (gm_game(80).replace("20. Ng1", "20. --"), Reason::Damaged),
            // An earlier game with the same moves is in front of it.
            (gm_game(70), Reason::Repeated),
        ] {
            let found = picked(&format!("{}{text}{}", gm_game(70), gm_game(90)), 1);
            let mut expected = [0; 7];
            expected[reason as usize] = 1;
            assert_eq!(found.skipped, expected, "{text}");
            assert_eq!((found.games, found.questions.len()), (3, 2), "{text}");
            // The ones next to it are not affected.
            let numbers: Vec<u64> = found.questions.iter().map(|question| question.number).collect();
            assert_eq!(numbers, [1, 2]);
        }
    }

    #[test]
    fn a_game_with_the_usual_tags_for_the_normal_start_is_kept() {
        let start = "[SetUp \"1\"]\n[FEN \"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1\"]\n";
        for tags in ["", "[Variant \"Standard\"]\n", "[Variant \"standard\"]\n", start] {
            assert_eq!(picked(&game(["GM", "GM"], tags, &knights(60)), 1).questions.len(), 1, "{tags}");
        }
    }

    #[test]
    fn test_openings_are_left_out_and_counted() {
        let games: String = (60..100).map(gm_game).collect();
        let all = picked(&games, 1).questions;
        // There are only four different positions in these games. (The list does
        // not look at the move counters.)
        let blocked = position_key(&Position::startpos()).unwrap();
        let on_the_list = |question: &&Question| position_key(&question.position).unwrap() == blocked;
        let expected = all.iter().filter(on_the_list).count();
        assert!((5..20).contains(&expected), "{expected}");

        let found = pick_quietly(&games, 1, &BlockList::from_keys(vec![blocked])).unwrap();
        assert_eq!(found.skipped[Reason::Blocked as usize], expected as u64);
        assert_eq!(found.questions.len(), all.len() - expected);
        assert!(!found.questions.iter().any(|question| on_the_list(&question)));
    }

    #[test]
    fn input_that_was_cut_short_is_an_error() {
        let whole = gm_game(70) + &gm_game(80);
        for cut in ["", "\n", "no games here"] {
            assert!(pick_quietly(cut, 1, &BlockList::empty()).is_err(), "{cut:?}");
        }
        for missing in [3, 20, 300] {
            let problem = pick_quietly(&whole[..whole.len() - missing], 1, &BlockList::empty()).unwrap_err();
            assert!(problem.contains("cut short"), "{problem}");
        }
    }

    #[test]
    fn games_with_something_wrong_are_named_but_not_without_end() {
        // The bell character makes a terminal beep. Others do worse.
        let odd = game(["GM", "GM"], "[Result \"1\u{7}0\"]\n", &knights(80));
        let damaged = gm_game(80).replace("20. Ng1", "20. --");
        let remarks = |games: &str| {
            let mut remarks = Vec::new();
            pick(games.as_bytes(), 1, &BlockList::empty(), &mut |text| remarks.push(text.to_string()))
                .unwrap();
            remarks
        };
        // Games that merely do not fit are not worth a word.
        assert!(remarks(&(gm_game(30) + &game(["GM", "IM"], "", &knights(80)) + &gm_game(80))).is_empty());

        let two = remarks(&(damaged.clone() + &odd + &gm_game(80)));
        assert_eq!(two.len(), 2, "{two:?}");
        assert!(two[0].starts_with("left out: game 1 (starts on line 1): "), "{two:?}");
        assert!(two[0].contains("unexpected character '-'"), "{two:?}");
        assert!(two[1].starts_with("left out: game 2 (starts on line "), "{two:?}");
        assert!(two[1].contains("the Result tag says '1 0'"), "{two:?}");

        let many = remarks(&(damaged.repeat(30) + &gm_game(80)));
        assert_eq!(many.len(), 11);
        assert!(many[9].starts_with("left out: game 10 "), "{many:?}");
        assert_eq!(many[10], "more games like these are only counted");
    }

    #[test]
    fn the_file_says_how_it_was_made_and_reads_back() {
        let games: String = (58..70).map(gm_game).collect();
        let found = picked(&games, 12);
        let text = file_text(&found, 12, &BlockList::empty());
        let path = std::env::temp_dir().join(format!("tal-exam-pick-{}.txt", std::process::id()));
        fs::write(&path, &text).unwrap();
        let exam = Exam::load(&path);
        fs::remove_file(&path).unwrap();
        let exam = exam.unwrap();
        assert_eq!(exam.questions, found.questions);
        assert_eq!(exam.notes.number("seed"), Ok(12));
        assert_eq!(exam.notes.number("games read"), Ok(12));
        assert_eq!(exam.notes.number("skipped, shorter than 30 full moves"), Ok(2));
        assert_eq!(exam.notes.get("games, sha256"), Ok(sha256(games.as_bytes()).as_str()));
        assert_eq!(exam.notes.number("games, bytes"), Ok(games.len() as u64));
        // What is shown on the screen adds up.
        let shown = counts(&found);
        assert!(shown.starts_with("Games read"), "{shown}");
        assert_eq!(found.games, found.skipped.iter().sum::<u64>() + found.questions.len() as u64);
    }
}
