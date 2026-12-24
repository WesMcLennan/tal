//! The command `run`: Tal sits the exam, and the judge marks it.
//!
//! For every question:
//!
//! 1. Tal searches a fixed number of positions and chooses a move. No clock is
//!    involved, so a fast computer and a slow one choose the same move.
//! 2. The judge, normally Stockfish, scores the position after Tal's move and
//!    the position after the grandmaster's move. It searches to a fixed depth. If
//!    Tal has chosen the grandmaster's move, it is asked only once.
//!
//! # The same results every time
//!
//! Engines remember what they have searched, so an answer can depend on earlier
//! questions. Here it must not: with several threads, nobody knows which
//! question comes before which. So Tal starts every question with an empty
//! memory, and the judge is told to forget everything before each of its
//! searches. Then the results are the same whatever the number of threads, and
//! also if the run is stopped and goes on later.
//!
//! # What neither of them knows
//!
//! Both get the position alone, and not the moves that led to it. So neither can
//! see that a position is about to occur for the third time, which would be a
//! draw. The grandmaster knew.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use tal_core::game::{Game, GameStatus};
use tal_core::position::Position;
use tal_core::search::Score;
use tal_core::types::Move;
use tal_data::console;
use tal_data::manifest::bare_name;
use tal_gen::args::LabelSettings;
use tal_gen::evaluation::EvalChoice;
use tal_gen::label::{LabelEngine, LABEL_HASH_MB, LABEL_THREADS};
use tal_gen::player::{search_switches, Player, SearchPlayer};
use tal_gen::program::Program;

use crate::question::{Exam, Question};
use crate::results::{Answer, Writer, KIND};
use crate::sheet::Notes;
use crate::verdict::Verdict;
use crate::PROGRAM;

/// The size of Tal's memory for searched positions, in megabytes. The same as
/// the `tal` program's own default.
const HASH_MB: usize = 16;

/// The search calls itself once for every half-move it looks ahead, so each
/// thread gets plenty of room for that (the same as in the `tal` program).
const STACK_BYTES: usize = 32 * 1024 * 1024;

/// If the judge says nothing for this long, something is wrong with it.
const PATIENCE_SECONDS: u64 = 300;

/// How often to say how far along the run is.
const PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// What the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub positions: PathBuf,
    pub out: PathBuf,
    /// Positions Tal searches for every move.
    pub nodes: u64,
    /// A network for Tal to evaluate with, instead of the hand-typed evaluation.
    pub net: Option<PathBuf>,
    /// The judge: a program, or its name if the computer knows where it is.
    pub engine: String,
    /// How many half-moves ahead the judge looks.
    pub depth: u8,
    pub threads: usize,
    /// Only the first so many questions, for a trial.
    pub first: Option<usize>,
}

/// What the threads need to know. They all read it and nobody changes it.
struct Plan<'a> {
    evaluation: EvalChoice,
    nodes: u64,
    /// The questions that are still to be answered.
    questions: Vec<&'a Question>,
}

/// Does everything `tal-exam run` promises. Returns a summary to print.
pub fn run(settings: &Settings) -> Result<String, String> {
    let program = Program::running()?;
    let exam = Exam::load(&settings.positions)?;
    let evaluation = EvalChoice::load(settings.net.as_deref())?;
    // One judge is needed in any case, to find out its name.
    let first_judge = start_judge(settings)?;
    let notes = notes(settings, &program, &exam, &evaluation, first_judge.name_line());
    let mut writer = Writer::open(&settings.out, &notes)?;

    let asked = exam.questions.len().min(settings.first.unwrap_or(usize::MAX));
    let open =
        exam.questions[..asked].iter().filter(|question| !writer.answers().contains_key(&question.number));
    let plan = Plan { evaluation, nodes: settings.nodes, questions: open.collect() };
    let before = writer.answers().len();
    if before > 0 {
        console::remark(&format!("tal-exam: going on after {before} finished positions"));
    }

    let started = Instant::now();
    if !plan.questions.is_empty() {
        let judges = more_judges(settings, first_judge, plan.questions.len())?;
        answer_all(&plan, judges, &mut writer).map_err(|problem| {
            format!(
                "{problem}\n{} positions are finished and saved in {}. Run the same command again to go on",
                writer.answers().len(),
                settings.out.display()
            )
        })?;
    }
    let finished = writer.answers().len();
    writer.finish()?;
    let mut summary = format!(
        "{} positions answered in {:.0} seconds. {finished} of {} are finished now.\nWritten to {}\n",
        plan.questions.len(),
        started.elapsed().as_secs_f64(),
        exam.questions.len(),
        settings.out.display()
    );
    if finished < exam.questions.len() {
        summary
            .push_str("To answer the rest, run the same command without --first, or with a higher number.\n");
    }
    Ok(summary)
}

/// Everything that shapes the results. Two runs with the same notes give the
/// same results. The number of threads is not among them: it changes nothing.
fn notes(settings: &Settings, program: &Program, exam: &Exam, evaluation: &EvalChoice, judge: &str) -> Notes {
    let evaluation = match (&settings.net, evaluation.network_checksum()) {
        (Some(file), Some(checksum)) => format!("network {}, checksum {checksum:016x}", bare_name(file)),
        _ => evaluation.description().to_string(),
    };
    let mut notes = Notes::new(KIND);
    notes.add("program", PROGRAM);
    notes.add("program file, checksum", format!("{:016x}", program.checksum));
    notes.add("positions", exam.questions.len());
    notes.add("positions file, sha256", &exam.sha256);
    notes.add("Tal, positions searched for every move", settings.nodes);
    notes.add("Tal, evaluation", evaluation);
    notes.add("Tal, memory in MB", HASH_MB);
    notes.add("Tal, search switches", format!("{:?}", search_switches()));
    notes.add("judge", judge.strip_prefix("id name ").unwrap_or(judge));
    notes.add("judge, depth", settings.depth);
    notes.add("judge, threads", LABEL_THREADS);
    notes.add("judge, memory in MB", LABEL_HASH_MB);
    notes
}

fn start_judge(settings: &Settings) -> Result<LabelEngine, String> {
    LabelEngine::start(&LabelSettings {
        program: settings.engine.clone(),
        depth: settings.depth,
        timeout_seconds: PATIENCE_SECONDS,
    })
}

/// One judge for every thread that will work.
fn more_judges(
    settings: &Settings,
    first: LabelEngine,
    questions: usize,
) -> Result<Vec<LabelEngine>, String> {
    let mut judges = vec![first];
    while judges.len() < settings.threads.min(questions) {
        let judge = start_judge(settings)?;
        if judge.name_line() != judges[0].name_line() {
            return Err(format!(
                "two copies of '{}' give different names: '{}' and '{}'",
                settings.engine,
                judges[0].name_line(),
                judge.name_line()
            ));
        }
        judges.push(judge);
    }
    Ok(judges)
}

/// Answers all open questions, one thread for each judge.
fn answer_all(plan: &Plan, judges: Vec<LabelEngine>, writer: &mut Writer) -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (sender, answers) = mpsc::channel();

    // `scope` waits for every thread started inside it before it returns.
    thread::scope(|scope| {
        for (number, judge) in judges.into_iter().enumerate() {
            let (next, stop, sender) = (&next, &stop, sender.clone());
            let started = thread::Builder::new()
                .name(format!("exam-{number}"))
                .stack_size(STACK_BYTES)
                .spawn_scoped(scope, move || work(plan, judge, next, stop, sender));
            if let Err(problem) = started {
                stop.store(true, Ordering::Relaxed);
                return Err(format!("cannot start thread {number}: {problem}"));
            }
        }
        // The threads have their own copies. Once they have all finished,
        // nobody is left to send anything, and `collect` knows it is done.
        drop(sender);
        collect(plan.questions.len(), answers, &stop, writer)
    })
}

/// A thread's work: take the next question, answer it, hand it in, repeat.
fn work(
    plan: &Plan,
    mut judge: LabelEngine,
    next: &AtomicUsize,
    stop: &AtomicBool,
    answers: Sender<Result<Answer, String>>,
) {
    while !stop.load(Ordering::Relaxed) {
        let Some(question) = plan.questions.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
        let answer =
            answer(plan, question, &mut judge).map_err(|e| format!("position {}: {e}", question.number));
        let failed = answer.is_err();
        if answers.send(answer).is_err() || failed {
            return;
        }
    }
}

/// Lets Tal choose a move, and the judge score it and the grandmaster's.
fn answer(plan: &Plan, question: &Question, judge: &mut LabelEngine) -> Result<Answer, String> {
    let mut tal = SearchPlayer::new(plan.evaluation.evaluator(), plan.nodes, HASH_MB);
    let tal_move = tal.think(&Game::new(question.position))?.mv;

    let mut verdict = |mv| verdict_on(&question.position, mv, |after| judge.score_alone(after));
    let grandmaster = verdict(question.grandmaster_move)?;
    let tal = if tal_move == question.grandmaster_move { grandmaster } else { verdict(tal_move)? };
    Ok(Answer { question: question.clone(), tal_move, grandmaster, tal })
}

/// What the judge says about a move. If the move ends the game, there is nothing
/// left to judge, and the rules of chess give the answer.
fn verdict_on(
    position: &Position,
    mv: Move,
    judge: impl FnOnce(&Position) -> Result<Score, String>,
) -> Result<Verdict, String> {
    let after = position.play(mv).ok_or_else(|| format!("{mv} is not legal in {}", position.to_fen()))?;
    match Game::new(after).status() {
        // It can only be the player who has just moved who has won.
        GameStatus::Checkmate { .. } => Ok(Verdict::Mates(0)),
        GameStatus::Stalemate
        | GameStatus::DrawInsufficientMaterial
        | GameStatus::DrawFiftyMoves
        | GameStatus::DrawRepetition => Ok(Verdict::DRAW),
        GameStatus::Ongoing => Verdict::from_the_opponents_side(judge(&after)?),
    }
}

/// Receives answers and saves each of them at once. Sets `stop` as soon as
/// something goes wrong, so that the other threads do not work on for nothing.
fn collect(
    expected: usize,
    answers: Receiver<Result<Answer, String>>,
    stop: &AtomicBool,
    writer: &mut Writer,
) -> Result<(), String> {
    let started = Instant::now();
    let mut last_progress = started;
    let mut problem = None;
    let mut saved: u32 = 0;
    for answer in answers {
        // An answer that another thread has finished in the meantime is saved
        // even after a problem. Only the first problem is reported.
        match answer.and_then(|answer| writer.add(answer)) {
            Ok(()) => saved += 1,
            Err(what) => {
                stop.store(true, Ordering::Relaxed);
                problem.get_or_insert(what);
            }
        }
        if last_progress.elapsed() >= PROGRESS_EVERY {
            last_progress = Instant::now();
            let seconds = started.elapsed().as_secs_f64();
            let left = seconds / f64::from(saved.max(1)) * (expected as f64 - f64::from(saved));
            console::remark(&format!(
                "tal-exam: {saved} of {expected} positions after {seconds:.0} seconds, about {left:.0} seconds left"
            ));
        }
    }
    match problem {
        Some(problem) => Err(problem),
        None if saved as usize != expected => {
            Err(format!("only {saved} of {expected} positions were answered"))
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tal_core::movegen::parse_uci_move;

    // Whole runs are tested in tests/program/. Here: what a verdict is based on.

    /// The verdict on a move, from a judge that always says the same. Also
    /// returns the position the judge was shown.
    fn verdict(fen: &str, mv: &str, says: Score) -> (Verdict, Option<String>) {
        let position = Position::from_fen(fen).unwrap();
        let mv = parse_uci_move(&position, mv).unwrap();
        let mut shown = None;
        let verdict = verdict_on(&position, mv, |after| {
            shown = Some(after.to_fen());
            Ok(says)
        });
        (verdict.unwrap(), shown)
    }

    #[test]
    fn the_judge_is_shown_the_position_after_the_move() {
        // With White to move and with Black to move. In both cases the judge
        // speaks for the other side, so its score is turned round.
        let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let (found, shown) = verdict(start, "g1f3", Score::Centipawns(-25));
        assert_eq!(found, Verdict::Centipawns(25));
        let after = "rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R b KQkq - 1 1";
        assert_eq!(shown.unwrap(), after);
        let (found, shown) = verdict(after, "g8f6", Score::Centipawns(40));
        assert_eq!(found, Verdict::Centipawns(-40));
        assert_eq!(shown.unwrap(), "rnbqkb1r/pppppppp/5n2/8/8/5N2/PPPPPPPP/RNBQKB1R w KQkq - 2 2");
        assert_eq!(verdict(start, "f2f3", Score::Mate(2)).0, Verdict::GetsMated(2));
        assert_eq!(verdict(after, "g8f6", Score::Mate(-6)).0, Verdict::Mates(6));
    }

    #[test]
    fn a_move_that_ends_the_game_needs_no_judge() {
        for (fen, mv, expected) in [
            // Checkmate, by White and by Black.
            ("7k/8/6K1/8/8/8/8/R7 w - - 0 1", "a1a8", Verdict::Mates(0)),
            ("r7/8/8/8/8/6k1/8/7K b - - 0 1", "a8a1", Verdict::Mates(0)),
            // Stalemate, though White has a queen more.
            ("7k/8/6K1/8/8/8/8/5Q2 w - - 0 1", "f1f7", Verdict::DRAW),
            // The last piece that could win is taken.
            ("4k3/8/8/8/8/8/4q3/4K3 w - - 0 1", "e1e2", Verdict::DRAW),
            // The hundredth half-move without a capture or a pawn move.
            ("4k3/8/8/8/8/8/8/R3K3 w - - 99 80", "a1a2", Verdict::DRAW),
        ] {
            let (found, shown) = verdict(fen, mv, Score::Centipawns(77));
            assert_eq!((found, shown), (expected, None), "{fen} {mv}");
        }
    }
}
