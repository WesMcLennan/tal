//! A whole run: many games at once, written down in a fixed order.
//!
//! A "thread" is a worker inside the program; several can work at the same
//! time on different processor cores. Each one takes the next game that
//! nobody has started, plays it alone, and hands the result to the main
//! thread. Games finish in an unpredictable order, so the main thread keeps
//! early arrivals back until every game before them has been written.
//!
//! What happens in a game depends only on the seed and the game's number.
//! Together these two things make the output file the same, byte for byte,
//! however many threads are used and however busy the computer is.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use tal_core::types::Color;
use tal_data::blocklist::BlockList;
use tal_data::console;
use tal_data::openings::load_list;
use tal_data::record::{SOURCE_STOCKFISH_LABELLED, SOURCE_TAL_SELFPLAY};

use crate::args::Settings;
use crate::evaluation::EvalChoice;
use crate::game::{play_out, to_record, EndReason};
use crate::label::LabelEngine;
use crate::manifest::Manifest;
use crate::opening::{draw_opening, game_rng};
use crate::output::{Output, Paths};
use crate::player::{Player, Players, SearchPlayer};
use crate::program::Program;
use crate::totals::{count, GameReport, Totals};

/// The search calls itself once for every half-move it looks ahead, so each
/// thread gets plenty of room for that (the same as in the `tal` program).
const STACK_BYTES: usize = 32 * 1024 * 1024;

/// How often to say how far along the run is.
const PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// What the threads need to know to play any game of the run. They all read
/// it and nobody changes it.
struct Plan<'a> {
    settings: &'a Settings,
    evaluation: EvalChoice,
    /// Mixed games only: what the network's opponent plays with.
    opponent: Option<EvalChoice>,
    blocklist: BlockList,
}

/// Does everything `tal-gen selfplay` promises. Returns a summary to print.
pub fn selfplay(settings: &Settings) -> Result<String, String> {
    // Everything is opened, loaded and started before the first game, so that
    // a mistake in the settings comes out now and not after hours of playing.
    let program = Program::running()?;
    let plan = Plan {
        settings,
        evaluation: EvalChoice::load(settings.net.as_deref())?,
        opponent: if settings.mixed { Some(EvalChoice::load(None)?) } else { None },
        blocklist: load_blocklist(settings.blocklist.as_deref())?,
    };
    let workers = start_workers(settings)?;
    let threads = workers.len();
    let label_name_line = workers[0].as_ref().map(|engine| engine.name_line().to_string());
    let paths = Paths::new(&settings.out);
    let mut output = Output::create(paths.clone())?;

    let started = Instant::now();
    let totals = play_all(&plan, workers, &mut output).and_then(Totals::check).map_err(|problem| {
        format!("{problem}\nThe run was stopped. {} is unfinished: do not train on it", paths.part.display())
    })?;
    let seconds = started.elapsed().as_secs_f64();

    let manifest = Manifest {
        program,
        settings,
        evaluation: plan.evaluation.description(),
        opponent: plan.opponent.as_ref().map(EvalChoice::description),
        blocklist: &plan.blocklist,
        label_name_line,
        totals: &totals,
        data_bytes: output.bytes(),
        data_checksum: output.checksum(),
    };
    output.finish(&manifest.text())?;
    Ok(summary(settings, totals.numbers(), threads, seconds))
}

/// Reads the block-list. `None` means the user said `--no-blocklist`. A list
/// that does not protect the test positions, such as an empty one, is an error.
/// If no protection is really what is wanted, there is a flag to say so.
fn load_blocklist(file: Option<&Path>) -> Result<BlockList, String> {
    let Some(file) = file else {
        console::remark(
            "tal-gen: WARNING: --no-blocklist was given, so positions from the test openings are not left out",
        );
        return Ok(BlockList::empty());
    };
    load_list(file)
}

/// One entry for every thread that will play games: its own label engine, or
/// `None` if there is none. There is never more than one thread per game.
fn start_workers(settings: &Settings) -> Result<Vec<Option<LabelEngine>>, String> {
    let threads = (settings.threads as u64).min(settings.games);
    let Some(label) = &settings.label else {
        return Ok((0..threads).map(|_| None).collect());
    };
    let engines = (0..threads).map(|_| LabelEngine::start(label)).collect::<Result<Vec<_>, _>>()?;
    // They were all started the same way, so they must all be the same.
    if let Some(other) = engines.iter().find(|engine| engine.name_line() != engines[0].name_line()) {
        return Err(format!(
            "two copies of the label engine '{}' give different names: '{}' and '{}'",
            label.program,
            engines[0].name_line(),
            other.name_line()
        ));
    }
    Ok(engines.into_iter().map(Some).collect())
}

/// Plays all the games and writes their positions in game order. `workers`
/// has one entry for every thread to start.
fn play_all(plan: &Plan, workers: Vec<Option<LabelEngine>>, output: &mut Output) -> Result<Totals, String> {
    let next_game = AtomicU64::new(0);
    let stop = AtomicBool::new(false);
    let (sender, finished) = mpsc::channel();

    // `scope` waits for every thread started inside it before it returns.
    thread::scope(|scope| {
        for (number, label_engine) in workers.into_iter().enumerate() {
            let (next_game, stop, sender) = (&next_game, &stop, sender.clone());
            let started = thread::Builder::new()
                .name(format!("games-{number}"))
                .stack_size(STACK_BYTES)
                .spawn_scoped(scope, move || play_games(plan, label_engine, next_game, stop, sender));
            if let Err(problem) = started {
                stop.store(true, Ordering::Relaxed);
                return Err(format!("cannot start thread {number}: {problem}"));
            }
        }
        // The threads have their own copies. Once they have all finished,
        // nobody is left to send anything, and `collect` knows it is done.
        drop(sender);
        collect(plan.settings.games, finished, &stop, output)
    })
}

/// A thread's work: take the next game, play it, hand in the result, repeat.
fn play_games(
    plan: &Plan,
    mut label_engine: Option<LabelEngine>,
    next_game: &AtomicU64,
    stop: &AtomicBool,
    finished: Sender<(u64, Result<GameReport, String>)>,
) {
    while !stop.load(Ordering::Relaxed) {
        let game_number = next_game.fetch_add(1, Ordering::Relaxed);
        if game_number >= plan.settings.games {
            return;
        }
        let report = play_one(plan, game_number, label_engine.as_mut());
        let failed = report.is_err();
        if finished.send((game_number, report)).is_err() || failed {
            return;
        }
    }
}

/// The side that the network has in a mixed game: White in games 0, 2, 4 and so
/// on, Black in games 1, 3, 5 and so on. So it gets each colour in half of them.
fn network_side(game_number: u64) -> Color {
    if game_number % 2 == 0 {
        Color::White
    } else {
        Color::Black
    }
}

/// Who plays game number `game_number`. All of them are brand new.
fn new_players(plan: &Plan, game_number: u64) -> Players {
    let new_player = |evaluation: &EvalChoice| {
        SearchPlayer::new(evaluation.evaluator(), plan.settings.nodes, plan.settings.hash_mb)
    };
    let player = new_player(&plan.evaluation);
    match (&plan.opponent, network_side(game_number)) {
        (None, _) => Players::One(player),
        (Some(opponent), Color::White) => Players::Two { white: player, black: new_player(opponent) },
        (Some(opponent), Color::Black) => Players::Two { white: new_player(opponent), black: player },
    }
}

/// Plays game number `game_number` from its random opening to its end.
///
/// Its random numbers are its own, its players are brand new, and the label
/// engine is told to forget what it knows. So nothing can leak in from other
/// games or from the thread this happens to run on.
fn play_one(plan: &Plan, game_number: u64, label_engine: Option<&mut LabelEngine>) -> Result<GameReport, String> {
    let mut players = new_players(plan, game_number);
    let mut rng = game_rng(plan.settings.seed, game_number);
    let (opening, refused_openings) = draw_opening(&mut rng, &mut players.all())?;

    // The game starts with an empty memory, not with whatever the quick
    // searches of the opening left behind.
    players.forget();
    let mut played = play_out(opening, &mut players, &plan.blocklist)?;
    let source = match label_engine {
        Some(engine) => {
            played.candidates = engine.relabel(&played.candidates, &mut played.dropped)?;
            SOURCE_STOCKFISH_LABELLED
        }
        None => SOURCE_TAL_SELFPLAY,
    };

    let mut records = Vec::with_capacity(played.candidates.len());
    for candidate in &played.candidates {
        records.push(to_record(candidate, played.ending.winner, source)?);
    }
    Ok(GameReport {
        ending: played.ending,
        network_side: plan.opponent.as_ref().map(|_| network_side(game_number)),
        half_moves: played.half_moves,
        records,
        dropped: played.dropped,
        refused_openings,
    })
}

/// Receives finished games in any order and writes them in game order. Sets
/// `stop` as soon as something goes wrong, so that the other threads do not
/// play on for hours in a run that has already failed.
fn collect(
    games: u64,
    finished: Receiver<(u64, Result<GameReport, String>)>,
    stop: &AtomicBool,
    output: &mut Output,
) -> Result<Totals, String> {
    let mut totals = Totals::default();
    let mut waiting: BTreeMap<u64, GameReport> = BTreeMap::new();
    let mut problem: Option<String> = None;
    let started = Instant::now();
    let mut last_progress = started;

    for (game_number, report) in finished {
        // After a problem, keep listening only until every thread has stopped.
        if problem.is_some() {
            continue;
        }
        match report {
            Ok(report) => {
                waiting.insert(game_number, report);
            }
            Err(what) => problem = Some(format!("game {game_number}: {what}")),
        }
        // `totals.games` games have been written, so that is also the number
        // of the next one to write.
        while problem.is_none() {
            let Some(report) = waiting.remove(&totals.games) else { break };
            match output.write(&report.records) {
                Ok(()) => totals.add(&report),
                Err(what) => problem = Some(what),
            }
        }
        if problem.is_some() {
            stop.store(true, Ordering::Relaxed);
        }
        if last_progress.elapsed() >= PROGRESS_EVERY {
            last_progress = Instant::now();
            console::remark(&format!(
                "tal-gen: {} of {games} games, {} positions saved, {:.0} seconds",
                totals.games,
                totals.saved,
                started.elapsed().as_secs_f64()
            ));
        }
    }

    match problem {
        Some(problem) => Err(problem),
        None if totals.games != games => Err(format!("only {} of {games} games were finished", totals.games)),
        None => Ok(totals),
    }
}

/// A few lines for the screen. The manifest has the details; the speeds are
/// only here, because they are different every time.
fn summary(settings: &Settings, totals: &Totals, threads: usize, seconds: f64) -> String {
    let mut text = format!(
        "{} games played, {} positions saved to {}\n",
        totals.games,
        totals.saved,
        settings.out.display()
    );
    text.push_str(&format!(
        "results: White won {}, Black won {}, drawn {}. Average length {:.1} half-moves\n",
        totals.white_wins,
        totals.black_wins,
        totals.draws,
        totals.average_half_moves()
    ));
    if settings.mixed {
        text.push_str(&format!(
            "the network's side: won {}, lost {}, drawn {}. That measures no strength: every move had the same \
             number of positions and no clock, and the openings are random\n",
            totals.network_wins, totals.network_losses, totals.network_draws
        ));
    }
    let endings: Vec<String> = EndReason::ALL
        .iter()
        .map(|&reason| {
            let share = 100.0 * count(&totals.endings, reason) as f64 / totals.games as f64;
            format!("{} {share:.1}%", reason.name())
        })
        .collect();
    text.push_str(&format!("endings: {}\n", endings.join(", ")));
    let games_per_second = totals.games as f64 / seconds;
    let saved_per_second = totals.saved as f64 / seconds;
    let threads = threads as f64;
    text.push_str(&format!(
        "speed: {seconds:.1} seconds, {games_per_second:.2} games and {saved_per_second:.0} saved positions per \
         second; per thread {:.2} and {:.0}\n",
        games_per_second / threads,
        saved_per_second / threads
    ));
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Ending;
    use crate::output::tests::Folder;
    use tal_core::position::Position;
    use tal_data::record::{Record, RECORD_BYTES};

    // Whole runs are tested in tests/program/. Here: putting finished games in
    // order, without depending on which thread happens to be faster.

    /// A drawn game of 10 half-moves whose two records hold these scores.
    fn game(scores: [i32; 2]) -> Result<GameReport, String> {
        let record = |score| Record::from_position(&Position::startpos(), score, 1, 5, 2).unwrap();
        Ok(GameReport {
            ending: Ending { reason: EndReason::Repetition, winner: None },
            network_side: None,
            half_moves: 10,
            records: scores.map(record).to_vec(),
            dropped: Vec::new(),
            refused_openings: Vec::new(),
        })
    }

    /// Hands the games to `collect` in the given order, as the threads would.
    /// Returns its answer, whether it said "stop", and the scores written.
    fn collect_all(
        name: &str,
        games: u64,
        arrivals: Vec<(u64, Result<GameReport, String>)>,
    ) -> (Result<Totals, String>, bool, Vec<i16>) {
        let folder = Folder::new(name);
        let paths = folder.paths();
        let mut output = Output::create(paths.clone()).unwrap();
        let (sender, finished) = mpsc::channel();
        for arrival in arrivals {
            sender.send(arrival).unwrap();
        }
        drop(sender);
        let stop = AtomicBool::new(false);
        let answer = collect(games, finished, &stop, &mut output);
        drop(output); // Whatever is still in memory goes to the disk now.
        let bytes = std::fs::read(&paths.part).unwrap();
        let scores = bytes.chunks(RECORD_BYTES).map(|chunk| Record::from_bytes(chunk).unwrap().score).collect();
        (answer, stop.load(Ordering::Relaxed), scores)
    }

    #[test]
    fn games_are_written_in_order_however_they_arrive() {
        let arrivals = vec![(3, game([30, 31])), (1, game([10, 11])), (0, game([0, 1])), (2, game([20, 21]))];
        let (answer, stopped, scores) = collect_all("in-order", 4, arrivals);
        assert_eq!(scores, [0, 1, 10, 11, 20, 21, 30, 31]);
        let totals = answer.unwrap();
        assert_eq!((totals.games, totals.saved, totals.draws), (4, 8, 4));
        assert!(!stopped);
    }

    #[test]
    fn one_failed_game_stops_the_whole_run() {
        let failure = Err(String::from("the board caught fire"));
        let arrivals = vec![(0, game([0, 1])), (1, failure), (2, game([20, 21]))];
        let (answer, stopped, scores) = collect_all("failure", 1_000_000, arrivals);
        assert_eq!(answer.unwrap_err(), "game 1: the board caught fire");
        assert!(stopped, "the other threads would play on");
        assert_eq!(scores, [0, 1]);
    }

    #[test]
    fn a_missing_game_is_noticed() {
        let (answer, _, scores) = collect_all("missing", 3, vec![(0, game([0, 1])), (2, game([20, 21]))]);
        assert_eq!(answer.unwrap_err(), "only 1 of 3 games were finished");
        assert_eq!(scores, [0, 1]);
    }
}
