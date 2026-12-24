//! The command `report`: from the results to a page to read.
//!
//! The page is a markdown file: plain text with a few marks for headings and
//! tables, which many programs show nicely. It is written for somebody who
//! wants to know what Tal does wrong, and it has to say what its numbers are not
//! good for.
//!
//! The names of players and events come from the file of games, so anything can
//! be in them. They are shown between backticks, where markdown shows every
//! character as it is and nothing can turn into a link or a picture. The only
//! links on the page lead to lichess.org.

use std::fs;
use std::path::{Path, PathBuf};

use tal_core::movegen::legal_moves;
use tal_core::types::Color;
use tal_data::pretty::with_commas;
use tal_data::san::move_to_san;

use crate::figures::{Figures, Kind, Stage, BETTER_BY, WORSE_BY};
use crate::pick::prepare;
use crate::question::GameInfo;
use crate::results::{Answer, Results};
use crate::verdict::{Verdict, CAP, DECIDED};

/// How many of the worst cases are shown.
const WORST_SHOWN: usize = 50;

/// How many of the winning positions that Tal gave away are shown.
const GIVEN_AWAY_SHOWN: usize = 10;

/// A move that leaves less than this has given a win away. By Stockfish's own
/// estimate (its option UCI_ShowWDL), a score of 100 means winning about half of
/// the games against an equal opponent, and 300 nearly all of them.
const NOT_WON: i32 = 100;

/// The only place that links may lead to.
const LICHESS: &str = "https://lichess.org/";

/// Where Lichess shows the games of tournaments.
const LICHESS_BROADCASTS: &str = "https://lichess.org/broadcast/";

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub results: PathBuf,
    pub out: PathBuf,
}

/// Does everything `tal-exam report` promises. Returns a summary to print.
pub fn run(settings: &Settings) -> Result<String, String> {
    prepare(&settings.out)?;
    let results = Results::load(&settings.results)?;
    let page = page(&results).map_err(|e| format!("cannot use {}: {e}", settings.results.display()))?;
    fs::write(&settings.out, page).map_err(|e| format!("cannot write {}: {e}", settings.out.display()))?;
    Ok(format!("{}Written to {}\n", short(&results), shown(&settings.out)))
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// One line for the screen.
fn short(results: &Results) -> String {
    let counted: Vec<&Answer> = results.answers.values().filter(|answer| !answer.is_decided()).collect();
    match Figures::of(&counted) {
        Some(figures) => format!(
            "{} positions counted, the grandmaster's move chosen in {}, average loss {:.1} centipawns\n",
            with_commas(figures.positions as u64),
            share(figures.same_move, figures.positions),
            figures.average
        ),
        None => "No position could be counted\n".to_string(),
    }
}

/// The whole page.
fn page(results: &Results) -> Result<String, String> {
    if results.answers.is_empty() {
        return Err("it holds no finished positions yet".to_string());
    }
    let (decided, counted): (Vec<&Answer>, Vec<&Answer>) =
        results.answers.values().partition(|answer| answer.is_decided());
    let mut text = introduction(results)?;
    text.push_str(&how_it_was_done(results)?);
    text.push_str(&result(results.answers.len(), decided.len(), &counted));
    text.push_str(&split(&counted));
    text.push_str(&worst_cases(&counted)?);
    text.push_str(&given_away(&decided)?);
    text.push_str(&limits(results)?);
    Ok(text)
}

fn introduction(results: &Results) -> Result<String, String> {
    let mut text = String::from("# Tal's grandmaster exam\n\n");
    let (finished, all) = (results.answers.len() as u64, results.notes.number("positions")?);
    if finished < all {
        text.push_str(&format!(
            "**This exam is not finished.** Only {} of {} positions have been answered. The\n\
             figures below will change, and the fewer positions there are, the less they\nmean.\n\n",
            with_commas(finished),
            with_commas(all)
        ));
    }
    text.push_str(
        "Tal was shown positions from games between grandmasters, one from each game, and\n\
         chose a move in each. Then a far stronger engine, the judge, scored Tal's move and\n\
         the move the grandmaster had played. This page shows where Tal's moves were worse.\n\n\
         Scores are in centipawns: 100 centipawns are about one pawn. A score above 0 is\n\
         good for the player whose turn it was. The **loss** is the score after the\n\
         grandmaster's move minus the score after Tal's move. Above 0, Tal's move was the\n\
         worse one. Below 0, it was the better one.\n\n",
    );
    Ok(text)
}

fn how_it_was_done(results: &Results) -> Result<String, String> {
    let note = |name| results.notes.get(name);
    let nodes = results.notes.number("Tal, positions searched for every move")?;
    let evaluation = note("Tal, evaluation")?;
    let cap = with_commas(CAP as u64);
    Ok(format!(
        "## How it was done\n\n\
         - Tal searched {} positions for every move. No clock was used, so the exam can be\n  \
           repeated exactly. Evaluation (the part of Tal that puts a number on a position):\n  \
           {}.\n\
         - Judge: {}, a separate program with {} thread and {} MB of memory. It searched\n  \
           {} half-moves deep after each move. (A half-move is one turn of one player.)\n\
         - A score counts for at most {cap} in either direction. A forced checkmate counts as\n  \
           {cap}.\n\
         - A position is \"decided\" if the grandmaster's move already scores more than {DECIDED}\n  \
           in either direction. One side is then close to winning, and a few hundred\n  \
           centipawns more or less mean little. These are left out of the figures.\n\
         - Program: {}. The positions file has the SHA-256\n  \
           fingerprint `{}`.\n\n",
        with_commas(nodes),
        code(evaluation),
        code(note("judge")?),
        note("judge, threads")?,
        note("judge, memory in MB")?,
        note("judge, depth")?,
        code(note("program")?),
        note("positions file, sha256")?,
    ))
}

fn result(answered: usize, decided: usize, counted: &[&Answer]) -> String {
    let mut text = format!(
        "## The result\n\n\
         | | |\n|---|---|\n\
         | Positions answered | {} |\n\
         | Left out because they were decided | {} |\n\
         | **Positions counted** | **{}** |\n",
        with_commas(answered as u64),
        with_commas(decided as u64),
        with_commas(counted.len() as u64),
    );
    let Some(figures) = Figures::of(counted) else {
        return text + "\nThere is nothing to work out averages from.\n\n";
    };
    let count = |part: usize| format!("{} ({})", with_commas(part as u64), share(part, figures.positions));
    text.push_str(&format!("| Tal chose the grandmaster's move | {} |\n", count(figures.same_move)));
    text.push_str(&format!("| Average loss | {} centipawns |\n", decimal(figures.average)));
    text.push_str(&format!("| Median loss | {} centipawns |\n", decimal(figures.median)));
    let others: Vec<&Answer> = counted.iter().copied().filter(|answer| !answer.is_same_move()).collect();
    if let Some(others) = Figures::of(&others) {
        let line = |what, loss| {
            format!("| {what} loss where Tal chose another move | {} centipawns |\n", decimal(loss))
        };
        text.push_str(&line("Average", others.average));
        text.push_str(&line("Median", others.median));
    }
    for (step, worse) in WORSE_BY.iter().zip(figures.worse) {
        text.push_str(&format!("| Tal's move was worse by more than {step} | {} |\n", count(worse)));
    }
    text.push_str(&format!(
        "| Tal's move was better by {BETTER_BY} or more | {} |\n\n",
        count(figures.better)
    ));
    text.push_str(
        "The median is the loss in the middle: half of the others are smaller, half are\n\
         larger. A few very bad moves pull the average up, but not the median. Where Tal\n\
         chose the grandmaster's move, the loss is 0. If that is more than half of the\n\
         positions, the median is 0 as well. So both are also given without them.\n\n",
    );
    let forced = counted.iter().filter(|answer| legal_moves(&answer.question.position).len() == 1).count();
    if forced > 0 {
        text.push_str(&format!(
            "In {} of the positions counted, only one move was legal. Choosing the same move as\n\
             the grandmaster proves nothing there.\n\n",
            with_commas(forced as u64)
        ));
    }
    if figures.margin.is_finite() {
        text.push_str(&format!(
            "With other games, the average would have come out a little differently. Its 95%\n\
             margin is {}. That means: in about 19 cases out of 20, the average over endlessly\n\
             many such positions lies no further than that from the one found here.\n\n",
            decimal(figures.margin)
        ));
    }
    text
}

/// The same figures for parts of the positions.
fn split(counted: &[&Answer]) -> String {
    let by_stage = Stage::ALL.map(|stage| {
        let group = counted.iter().filter(|answer| Stage::of(&answer.question.position) == stage);
        (stage.words(), group.copied().collect())
    });
    let by_kind = Kind::ALL.map(|kind| {
        let group =
            counted.iter().filter(|answer| Kind::of(&answer.question.position, answer.tal_move) == kind);
        (kind.words(), group.copied().collect())
    });
    format!(
        "### By stage of the game\n\n\
         Told by the number of pieces on the board, pawns and kings included.\n\n{}\
         ### By the kind of move Tal chose\n\n\
         A move that is both a capture and a check is counted as a capture.\n\n{}",
        table("Stage", &by_stage),
        table("Tal's move", &by_kind)
    )
}

fn table(title: &str, groups: &[(&str, Vec<&Answer>)]) -> String {
    let steps: String = WORSE_BY.iter().map(|step| format!(" Worse by more than {step} |")).collect();
    let mut text = format!(
        "| {title} | Positions | Same move | Average loss | Median loss |{steps} Better by {BETTER_BY} or more |\n\
         |---|---|---|---|---|{}---|\n",
        "---|".repeat(WORSE_BY.len())
    );
    for (name, answers) in groups {
        let Some(figures) = Figures::of(answers) else {
            text.push_str(&format!("| {name} | 0 | - | - | - |{} - |\n", " - |".repeat(WORSE_BY.len())));
            continue;
        };
        let share = |part| share(part, figures.positions);
        let worse: String = figures.worse.iter().map(|&count| format!(" {} |", share(count))).collect();
        text.push_str(&format!(
            "| {name} | {} | {} | {} | {} |{worse} {} |\n",
            with_commas(figures.positions as u64),
            share(figures.same_move),
            decimal(figures.average),
            decimal(figures.median),
            share(figures.better)
        ));
    }
    text + "\n"
}

/// The answers with the greatest losses, the worst first.
fn worst<'a>(answers: &[&'a Answer], most: usize) -> Vec<&'a Answer> {
    let mut worst: Vec<&Answer> = answers.iter().copied().filter(|answer| answer.loss() > 0).collect();
    worst.sort_by_key(|answer| (-answer.loss(), answer.question.number));
    worst.truncate(most);
    worst
}

fn worst_cases(counted: &[&Answer]) -> Result<String, String> {
    let worst = worst(counted, WORST_SHOWN);
    if worst.is_empty() {
        return Ok("## The worst cases\n\nIn no position was Tal's move worse than the grandmaster's.\n\n"
            .to_string());
    }
    let title = if worst.len() == WORST_SHOWN {
        format!("The {WORST_SHOWN} worst cases")
    } else {
        "The worst cases".into()
    };
    let mut text = format!(
        "## {title}\n\n\
         The positions in which Tal's move cost the most, from all that were counted, the\n\
         worst first. Scores are from the side of the player to move.\n\n"
    );
    for (rank, answer) in (1..).zip(&worst) {
        text.push_str(&case(rank, answer)?);
    }
    Ok(text)
}

/// Decided positions are left out of all figures. But there is one kind of them
/// that must not be kept quiet about: Tal threw away a win. To be fair, the
/// opposite is counted too: the grandmaster blundered, and Tal did not.
fn given_away(decided: &[&Answer]) -> Result<String, String> {
    let given_away: Vec<&Answer> = decided
        .iter()
        .copied()
        .filter(|answer| answer.grandmaster.capped() > DECIDED && answer.tal.capped() < NOT_WON)
        .collect();
    let opposite = decided
        .iter()
        .filter(|answer| answer.grandmaster.capped() < -DECIDED && answer.tal.capped() > -NOT_WON)
        .count();
    let shown = worst(&given_away, GIVEN_AWAY_SHOWN);
    let mut text = format!(
        "## Winning positions that Tal gave away\n\n\
         These are not in the figures above, because they count as decided. But they are real\n\
         mistakes: the grandmaster's move left a score above {DECIDED}, and Tal's move left less\n\
         than {NOT_WON}. (By Stockfish's own estimate, {NOT_WON} means winning about half of the games\n\
         against an equal opponent, and {DECIDED} nearly all of them.) It happened in {} of the\n\
         {} decided positions.{}\n\n\
         The opposite happened in {}: the grandmaster's move left less than -{DECIDED}, and Tal's\n\
         move more than -{NOT_WON}.\n\n",
        with_commas(given_away.len() as u64),
        with_commas(decided.len() as u64),
        if given_away.len() > shown.len() {
            format!(" The {} worst are shown.", shown.len())
        } else {
            String::new()
        },
        with_commas(opposite as u64)
    );
    for (rank, answer) in (1..).zip(&shown) {
        text.push_str(&case(rank, answer)?);
    }
    Ok(text)
}

/// Everything there is to know about one position.
fn case(rank: usize, answer: &Answer) -> Result<String, String> {
    let question = &answer.question;
    let position = &question.position;
    let fen = position.to_fen();
    let side = if position.side_to_move() == Color::White { "White" } else { "Black" };
    let mut text = format!(
        "**{rank}. Loss {}.** Position {}, move {}, {side} to play: [see the board]({LICHESS}analysis/standard/{})\n\n",
        with_commas(answer.loss().unsigned_abs().into()),
        question.number,
        position.fullmove_number(),
        fen.replace(' ', "_")
    );
    text.push_str(&format!("- Position: `{fen}`\n"));
    for (who, mv, verdict) in
        [("Grandmaster", question.grandmaster_move, answer.grandmaster), ("Tal", answer.tal_move, answer.tal)]
    {
        text.push_str(&format!("- {who}: {}, {}\n", move_to_san(position, mv)?, in_words(verdict)));
    }
    text.push_str(&format!("- Game: {}\n\n", about(&question.game)));
    Ok(text)
}

fn in_words(verdict: Verdict) -> String {
    let moves = |count: u32| if count == 1 { "1 move".to_string() } else { format!("{count} moves") };
    match verdict {
        Verdict::Centipawns(0) => "score 0".to_string(),
        Verdict::Centipawns(cp) if cp.abs() > CAP => format!("score {cp:+} (counts as {CAP})"),
        Verdict::Centipawns(cp) => format!("score {cp:+}"),
        Verdict::Mates(0) => "which is checkmate".to_string(),
        Verdict::Mates(count) => format!("which wins by force: checkmate in {}", moves(count)),
        Verdict::GetsMated(count) => format!("which loses by force: checkmate in {}", moves(count)),
    }
}

/// Who played, where and when, with a link to the game if it is on Lichess.
fn about(game: &GameInfo) -> String {
    let known = |label: &str, value: &str| match value {
        "?" => String::new(),
        value => format!("{label}{value}"),
    };
    let player = |name: &str, rating: &str| match rating {
        "?" => name.to_string(),
        rating => format!("{name} ({rating})"),
    };
    let text = code(&format!(
        "{} - {}{}{}{}{}",
        player(&game.white, &game.white_rating),
        player(&game.black, &game.black_rating),
        known(", ", &game.event),
        known(", round ", &game.round),
        known(", ", &game.date),
        known(", time control ", &game.time_control),
    ));
    match address(game) {
        Some(address) => format!("{text} [see the game]({address})"),
        None => text,
    }
}

/// Where the game can be seen, if it is on Lichess.
fn address(game: &GameInfo) -> Option<&str> {
    [game.link.as_str(), &game.site].into_iter().find(|address| is_safe_link(address))
}

/// True for an address on Lichess that has nothing in it that could end the link
/// early.
fn is_safe_link(address: &str) -> bool {
    let harmless = |c: char| c.is_ascii_alphanumeric() || "/:.-_~%#?=&+".contains(c);
    address.starts_with(LICHESS) && address.chars().all(harmless)
}

/// Text between backticks, which markdown shows exactly as it is. A backtick
/// inside it would end that, so it becomes an apostrophe.
fn code(text: &str) -> String {
    format!("`{}`", text.replace('`', "'"))
}

fn share(part: usize, whole: usize) -> String {
    format!("{:.1}%", 100.0 * part as f64 / whole as f64)
}

fn decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    // There is no point in telling 0 from a little below 0.
    if text == "-0.0" {
        "0.0".to_string()
    } else {
        text
    }
}

fn limits(results: &Results) -> Result<String, String> {
    let judge = code(results.notes.get("judge")?);
    let depth = results.notes.get("judge, depth")?;
    let mut text = format!(
        "## How to read this, and its limits\n\n\
         The lists of single positions are the useful part. Look for what the mistakes have\n\
         in common.\n\n\
         - **The judge is not perfect.** {judge} at depth {depth} is far stronger than Tal, but two\n  \
           equally good moves can get scores that are some tens of centipawns apart, and now\n  \
           and then it is simply wrong. Small losses mean nothing. And a list of the worst\n  \
           cases also collects the judge's own mistakes. Look at a single case with a deeper\n  \
           search before drawing conclusions from it.\n\
         - **Another move is not a mistake by itself.** Often there are several good ones. That\n  \
           is why the loss is measured, and not only how often the moves are the same.\n\
         - **Grandmasters make mistakes too**, above all in fast games. Their move is a good\n  \
           yardstick, not the right answer.\n\
         - **There is one position from each game.** That shows single moves and not whole\n  \
           games. One bad move can lose a game in which all the others were good.\n\
         - **Tal and the judge saw the position alone**, not the moves before it. So they could\n  \
           not see that a position was about to be repeated.\n\
         - **This is not an Elo.** It does not say how strong Tal is, and it must not be used to\n  \
           decide which of two versions of Tal is better. Only a match can do that.\n"
    );
    let is_broadcast = |game| address(game).is_some_and(|address| address.starts_with(LICHESS_BROADCASTS));
    if results.answers.values().any(|answer| is_broadcast(&answer.question.game)) {
        text.push_str(
            "\nThe games come from the tournament broadcasts that Lichess publishes\n\
             (<https://database.lichess.org>) under the licence\n\
             [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Whoever passes them\n\
             on has to name Lichess and keep the licence.\n",
        );
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::results::tests::{answer, answer_in};
    use crate::results::KIND;
    use crate::sheet::Notes;
    use Verdict::{Centipawns, GetsMated, Mates};

    /// Results with these answers, of an exam with `all` positions.
    fn results(all: u64, answers: Vec<Answer>) -> Results {
        let mut notes = Notes::new(KIND);
        for (name, value) in [
            ("program", "tal-exam 0, commit abc"),
            ("positions file, sha256", "f00d"),
            ("Tal, positions searched for every move", "200000"),
            ("Tal, evaluation", "hand-typed (tables)"),
            ("judge", "Stockfish 19"),
            ("judge, depth", "14"),
            ("judge, threads", "1"),
            ("judge, memory in MB", "16"),
        ] {
            notes.add(name, value);
        }
        notes.add("positions", all);
        Results {
            notes,
            answers: answers.into_iter().map(|answer| (answer.question.number, answer)).collect(),
        }
    }

    fn cp(value: i32) -> Verdict {
        Centipawns(value)
    }

    /// The part of a page under a heading that starts with these words.
    fn part<'a>(page: &'a str, heading: &str) -> &'a str {
        let from = page.find(&format!("# {heading}")).unwrap_or_else(|| panic!("no '{heading}' in:\n{page}"));
        let rest = &page[from + 2..];
        &rest[..rest.find("\n#").unwrap_or(rest.len())]
    }

    #[test]
    fn the_page_has_every_figure() {
        let page = page(&results(
            6,
            vec![
                answer(1, "e2e4", cp(30), cp(30)),
                answer(2, "a2a3", cp(30), cp(-25)),
                answer(3, "a2a3", cp(30), cp(100)),
                answer(4, "f2f3", cp(30), GetsMated(3)),
                answer(5, "d2d4", cp(500), cp(-50)),
                answer(6, "d2d4", Mates(2), cp(400)),
            ],
        ))
        .unwrap();
        assert!(!page.contains("not finished"), "{page}");
        let result = part(&page, "The result");
        for line in [
            "| Positions answered | 6 |",
            "| Left out because they were decided | 2 |",
            "| **Positions counted** | **4** |",
            "| Tal chose the grandmaster's move | 1 (25.0%) |",
            // (0 + 55 - 70 + 1030) / 4, and the middle of 0 and 55.
            "| Average loss | 253.8 centipawns |",
            "| Median loss | 27.5 centipawns |",
            // Without the 0: (55 - 70 + 1030) / 3.
            "| Average loss where Tal chose another move | 338.3 centipawns |",
            "| Median loss where Tal chose another move | 55.0 centipawns |",
            "| Tal's move was worse by more than 50 | 2 (50.0%) |",
            "| Tal's move was worse by more than 100 | 1 (25.0%) |",
            "| Tal's move was worse by more than 300 | 1 (25.0%) |",
            "| Tal's move was better by 50 or more | 1 (25.0%) |",
        ] {
            assert!(result.contains(&format!("\n{line}\n")), "'{line}' is missing in:\n{result}");
        }
        let stages = part(&page, "By stage of the game");
        assert!(
            stages.contains(
                "| Early: 26 to 32 pieces | 4 | 25.0% | 253.8 | 27.5 | 50.0% | 25.0% | 25.0% | 25.0% |"
            ),
            "{stages}"
        );
        assert!(stages.contains("| Late: 15 pieces or fewer | 0 | - | - | - | - | - | - | - |"), "{stages}");
        for heading in ["How it was done", "How to read this, and its limits"] {
            part(&page, heading);
        }
        assert!(page.contains("This is not an Elo"));
        assert!(page.contains("CC BY-SA 4.0"));
        assert!(!page.contains("only one move was legal"), "{page}");
    }

    #[test]
    fn positions_with_only_one_legal_move_are_mentioned() {
        // The king can go to g1 and nowhere else.
        let forced = "4k3/8/8/8/8/8/4q3/7K w - - 0 1";
        let page = page(&results(
            3,
            vec![
                answer_in(1, forced, "h1g1", "h1g1", cp(-200), cp(-200)),
                answer(2, "e2e4", cp(30), cp(30)),
                // This one is decided, so it is not one of those counted.
                answer_in(3, forced, "h1g1", "h1g1", cp(-900), cp(-900)),
            ],
        ))
        .unwrap();
        assert!(page.contains("In 1 of the positions counted, only one move was legal."), "{page}");
    }

    #[test]
    fn positions_are_split_by_stage_and_by_kind_of_move() {
        let endgame = "4k3/8/8/8/8/8/3PK3/R7 w - - 0 1";
        let page = page(&results(
            4,
            vec![
                answer(1, "e2e4", cp(0), cp(0)),
                // A check that costs 10, and a quiet move that costs 30.
                answer_in(2, endgame, "d2d4", "a1a8", cp(200), cp(190)),
                answer_in(3, endgame, "d2d4", "a1a2", cp(200), cp(170)),
                // Taking the queen is 90 better than what the grandmaster did.
                answer_in(4, "4k3/8/8/8/q7/8/3PK3/R7 w - - 0 1", "d2d4", "a1a4", cp(0), cp(90)),
            ],
        ))
        .unwrap();
        let stages = part(&page, "By stage of the game");
        assert!(stages.contains("| Early: 26 to 32 pieces | 1 | 100.0% | 0.0 |"), "{stages}");
        assert!(stages.contains("| Middle: 16 to 25 pieces | 0 | - |"), "{stages}");
        assert!(stages.contains("| Late: 15 pieces or fewer | 3 | 0.0% | -16.7 | 10.0 |"), "{stages}");
        let kinds = part(&page, "By the kind of move Tal chose");
        assert!(kinds.contains("| Capture or promotion | 1 | 0.0% | -90.0 |"), "{kinds}");
        assert!(kinds.contains("| Check without a capture | 1 | 0.0% | 10.0 |"), "{kinds}");
        assert!(kinds.contains("| Quiet move (the rest) | 2 | 50.0% | 15.0 |"), "{kinds}");
    }

    #[test]
    fn the_worst_cases_come_in_order() {
        // Position n has the loss n, except that 7 has the same loss as 60, and
        // the last two are better or equal.
        let mut answers: Vec<Answer> = (1..=60).map(|n| answer(n, "a2a3", cp(0), cp(-(n as i32)))).collect();
        answers[6] = answer(7, "a2a3", cp(0), cp(-60));
        answers.push(answer(61, "a2a3", cp(0), cp(400)));
        answers.push(answer(62, "a2a3", cp(0), cp(0)));
        let page = page(&results(62, answers)).unwrap();
        let worst = part(&page, "The 50 worst cases");
        let numbers: Vec<&str> =
            worst.split("** Position ").skip(1).map(|rest| rest.split(',').next().unwrap()).collect();
        let mut expected = vec!["7".to_string()];
        expected.extend((12..=60).rev().map(|n| n.to_string()));
        assert_eq!(numbers, expected);
        assert!(worst.contains("\n**1. Loss 60.** Position 7, move 1, White to play:"), "{worst}");
        assert!(worst.contains("\n**50. Loss 12.** Position 12,"), "{worst}");
    }

    #[test]
    fn a_case_shows_the_position_the_moves_the_scores_and_the_game() {
        let fen = "r1bqkbnr/pppp1ppp/2n5/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR b KQkq - 3 3";
        let case = case(4, &answer_in(9, fen, "g7g6", "g8f6", cp(20), GetsMated(1))).unwrap();
        assert_eq!(
            case,
            format!(
                "**4. Loss 1,020.** Position 9, move 3, Black to play: [see the board](https://lichess.org/analysis/\
                 standard/r1bqkbnr/pppp1ppp/2n5/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR_b_KQkq_-_3_3)\n\n\
                 - Position: `{fen}`\n\
                 - Grandmaster: g6, score +20\n\
                 - Tal: Nf6, which loses by force: checkmate in 1 move\n\
                 - Game: `Ann (2650) - Bob (2700), Tal Memorial, round 3.1, 2026.11.03, time control 90+30` [see the \
                 game](https://lichess.org/broadcast/a/b/c/d)\n\n"
            )
        );
        for (verdict, words) in [
            (cp(0), "score 0"),
            (cp(-1_000), "score -1000"),
            (cp(-1_234), "score -1234 (counts as 1000)"),
            (Mates(0), "which is checkmate"),
            (Mates(7), "which wins by force: checkmate in 7 moves"),
        ] {
            assert_eq!(in_words(verdict), words);
        }
    }

    #[test]
    fn winning_positions_that_were_given_away_are_not_kept_quiet() {
        let page = page(&results(
            9,
            vec![
                answer(1, "a2a3", cp(301), cp(99)),
                answer(2, "a2a3", cp(301), cp(100)),
                answer(3, "a2a3", Mates(2), cp(-700)),
                // It was lost already.
                answer(4, "a2a3", cp(-400), cp(-900)),
                // This one is counted, so it is one of the worst cases.
                answer(5, "a2a3", cp(300), cp(0)),
                // Here only the first one is a blunder that Tal did not make.
                answer(6, "a2a3", cp(-301), cp(-99)),
                answer(7, "a2a3", cp(-301), cp(-100)),
            ],
        ))
        .unwrap();
        assert!(page.contains("**This exam is not finished.** Only 7 of 9 positions"), "{page}");
        let given_away = part(&page, "Winning positions that Tal gave away");
        assert!(given_away.contains("It happened in 2 of the\n6 decided positions.\n"), "{given_away}");
        assert!(given_away.contains("The opposite happened in 1:"), "{given_away}");
        assert!(given_away.contains("**1. Loss 1,700.** Position 3,"), "{given_away}");
        assert!(given_away.contains("**2. Loss 202.** Position 1,"), "{given_away}");
        assert!(!given_away.contains("**3."), "{given_away}");
        assert!(part(&page, "The worst cases").contains("Position 5,"));

        // A long list is cut short, and the page says so.
        let page =
            super::page(&results(12, (1..=12).map(|n| answer(n, "a2a3", cp(400), cp(0))).collect())).unwrap();
        let given_away = part(&page, "Winning positions that Tal gave away");
        assert!(given_away.contains("12 decided positions. The 10 worst are shown.\n"), "{given_away}");
        assert_eq!(given_away.matches("** Position ").count(), 10);
    }

    #[test]
    fn names_from_the_games_file_can_do_no_harm() {
        let mut answer = answer(1, "a2a3", cp(0), cp(-90));
        let game = &mut answer.question.game;
        game.white = "`<img src=x>` [Ann](http://bad.example)".to_string();
        game.event = "?".to_string();
        game.white_rating = "?".to_string();
        game.time_control = "?".to_string();
        game.round = "?".to_string();
        for (link, site, expected) in [
            ("https://lichess.org/a", "https://lichess.org/b", " [see the game](https://lichess.org/a)"),
            ("?", "https://lichess.org/b", " [see the game](https://lichess.org/b)"),
            ("http://bad.example", "Riga", ""),
            ("https://lichess.org.bad.example/", "Riga", ""),
            ("https://lichess.org/a) [x](http://bad.example", "Riga", ""),
        ] {
            game.link = link.to_string();
            game.site = site.to_string();
            let expected =
                format!("`'<img src=x>' [Ann](http://bad.example) - Bob (2700), 2026.11.03`{expected}");
            assert_eq!(about(game), expected);
        }
        // Not from Lichess: then there is nobody to thank.
        let page = page(&results(1, vec![answer])).unwrap();
        assert!(!page.contains("CC BY-SA"), "{page}");
    }

    #[test]
    fn a_page_can_be_made_even_if_nothing_is_counted() {
        assert!(page(&results(3, vec![])).unwrap_err().contains("no finished positions"));
        let page = page(&results(1, vec![answer(1, "a2a3", cp(900), cp(-20))])).unwrap();
        assert!(page.contains("nothing to work out averages from"), "{page}");
        assert!(page.contains("In no position was Tal's move worse"), "{page}");
    }
}
