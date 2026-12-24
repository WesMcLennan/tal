//! Tests of the conversation with a label engine.
//!
//! A pretend engine (`examples/fake_engine.rs`) stands in for Stockfish,
//! because its answers are known beforehand and it can be told to misbehave.

use std::fs::{self, File};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use tal_core::eval::PstEval;
use tal_core::movegen::legal_moves;
use tal_core::position::Position;
use tal_data::record::Record;

use crate::common::{fail, fake_engine, succeed, Folder};
use crate::retell::{all_records, retell};

/// The settings of all the runs here, except where a test says otherwise.
const SEED: u64 = 34;
const GAMES: u64 = 4;
const NODES: u64 = 300;

fn run(folder: &Folder, out: &str) -> Command {
    let settings = format!("--games {GAMES} --seed {SEED} --nodes {NODES} --no-blocklist");
    folder.tal_gen(&format!("selfplay --out {out} {settings}"))
}

/// The same run with the fake engine as label engine, searching to depth 6.
fn labelled_run(folder: &Folder, out: &str, behaviour: &str) -> Command {
    let mut command = run(folder, out);
    command.args(["--label-depth", "6", "--label-engine"]).arg(fake_engine()).env("FAKE_ENGINE", behaviour);
    command
}

/// How many half-moves were played before a record's position. The fake engine
/// works this out from the FEN it is sent, and makes its score from it.
fn half_moves(record: &Record) -> i16 {
    2 * (record.fullmove as i16 - 1) + i16::from(record.black_to_move)
}

/// What a record must become when the engine that "counts-half-moves" has
/// scored it. It gives plus with White to move and minus with Black to move,
/// so a score that was turned round, or that belongs to another position,
/// would show.
fn relabelled(record: &Record) -> Record {
    let score = if record.black_to_move { -half_moves(record) } else { half_moves(record) };
    Record { score, depth: 6, source: 3, ..*record }
}

/// Sends a signal to a running program: "STOP" freezes it, "CONT" lets it go
/// on, and "0" does nothing. Returns false if there is no such program.
#[cfg(unix)]
fn signal(name: &str, process: &str) -> bool {
    let mut kill = Command::new("kill");
    kill.args([&format!("-{name}"), process]).stderr(Stdio::null()).status().unwrap().success()
}

#[test]
fn its_score_and_depth_replace_tals() {
    let folder = Folder::new("labels");
    succeed(run(&folder, "own.bin"));
    succeed(labelled_run(&folder, "labelled.bin", "counts-half-moves"));

    // The same positions with the same results, but with other scores.
    let own = folder.records("own.bin");
    let expected: Vec<Record> = own.iter().map(relabelled).collect();
    assert!(own.len() > 100 && own != expected);
    assert_eq!(folder.records("labelled.bin"), expected);

    let manifest = folder.manifest("labelled.bin");
    assert_eq!(manifest["label_engine"], fake_engine().to_str().unwrap());
    assert_eq!(manifest["label_engine_name_line"], "id name Fake Engine 1");
    assert_eq!(manifest["label_depth"], "6");
    assert_eq!(manifest["dropped_label_mate_score"], "0");
    assert_eq!(manifest["dropped_label_score_beyond_limit"], "0");
    assert_eq!(manifest["dropped_label_capture_or_promotion"], "0");
    assert!(folder.manifest("own.bin")["label_engine"].starts_with("none"));
}

#[test]
fn positions_it_scores_as_mate_or_out_of_range_are_dropped() {
    let folder = Folder::new("extremes");
    succeed(labelled_run(&folder, "a.bin", "extremes"));

    let (mut mates, mut beyond) = (0, 0);
    let mut expected = Vec::new();
    for record in all_records(&retell(PstEval::new, SEED, GAMES, NODES)) {
        let score = match half_moves(&record) % 8 {
            0 | 1 => {
                mates += 1;
                continue;
            }
            2 | 3 => {
                beyond += 1;
                continue;
            }
            4 => 2000,
            5 => -2000,
            _ => half_moves(&record),
        };
        expected.push(Record { score, depth: 6, source: 3, ..record });
    }
    assert!(mates > 0 && beyond > 0 && expected.iter().any(|r| r.score == -2000));
    assert_eq!(folder.records("a.bin"), expected);
    let manifest = folder.manifest("a.bin");
    assert_eq!(manifest["dropped_label_mate_score"], mates.to_string());
    assert_eq!(manifest["dropped_label_score_beyond_limit"], beyond.to_string());
}

#[test]
fn positions_in_which_it_would_capture_or_promote_are_dropped() {
    // This engine takes something or promotes whenever it can. Tal preferred
    // a quiet move in all of these positions, or they would not be here.
    let folder = Folder::new("grabs");
    succeed(labelled_run(&folder, "a.bin", "grabs"));

    let mut expected = Vec::new();
    let mut dropped = 0;
    for game in retell(PstEval::new, SEED, GAMES, NODES) {
        for (record, fen) in game.records.iter().zip(&game.fens) {
            let moves = legal_moves(&Position::from_fen(fen).unwrap());
            if moves.iter().any(|mv| mv.is_capture() || mv.is_promotion()) {
                dropped += 1;
            } else {
                expected.push(relabelled(record));
            }
        }
    }
    assert!(dropped > 20 && expected.len() > 20, "{dropped} dropped, {} saved", expected.len());
    assert_eq!(folder.records("a.bin"), expected);
    assert_eq!(folder.manifest("a.bin")["dropped_label_capture_or_promotion"], dropped.to_string());
}

#[test]
fn every_game_starts_with_a_clean_memory_and_is_sent_in_order() {
    // This engine's score is the number of positions it was asked about since
    // it was last told "ucinewgame". So the first position of every game must
    // get 1, the second 2, and so on, whichever thread the game is played on.
    let folder = Folder::new("order");
    let mut expected = Vec::new();
    for game in retell(PstEval::new, SEED, GAMES, NODES) {
        for (i, record) in game.records.iter().enumerate() {
            expected.push(Record { score: i as i16 + 1, depth: 6, source: 3, ..*record });
        }
    }
    for threads in ["1", "3"] {
        let mut command = labelled_run(&folder, &format!("{threads}.bin"), "counts-questions");
        command.args(["--threads", threads]);
        succeed(command);
        assert_eq!(folder.records(&format!("{threads}.bin")), expected, "with {threads} threads");
    }
}

#[test]
fn nothing_is_said_beyond_what_is_needed() {
    let folder = Folder::new("conversation");
    let mut command = labelled_run(&folder, "a.bin", "counts-half-moves");
    command.env("FAKE_ENGINE_LOG", folder.path("log.txt"));
    succeed(command);
    let log = fs::read_to_string(folder.path("log.txt")).unwrap();

    // In particular: no other option is set, so nothing can make the engine
    // play worse on purpose.
    let mut expected = String::from(
        "uci\nsetoption name Threads value 1\nsetoption name Hash value 16\nisready\n",
    );
    let games = retell(PstEval::new, SEED, GAMES, NODES);
    for game in &games {
        expected.push_str("ucinewgame\nisready\n");
        for fen in &game.fens {
            // The board, the side to move, castling rights, en passant and the
            // move number are the real ones. The 50-move counter is always 0.
            let [board, side, castling, en_passant, _counter, number] =
                fen.split(' ').collect::<Vec<_>>()[..] else { panic!("not a full FEN: {fen}") };
            let sent = format!("{board} {side} {castling} {en_passant} 0 {number}");
            expected.push_str(&format!("position fen {sent}\ngo depth 6\n"));
        }
    }
    assert_eq!(log, expected);

    // A record does not know about castling rights or en passant, so the
    // positions above can only have come from the real game. And some of those
    // had a counter other than 0, so leaving it out made a difference.
    let mut parts: Vec<Vec<&str>> = Vec::new();
    for fen in games.iter().flat_map(|game| &game.fens) {
        parts.push(fen.split(' ').collect());
    }
    assert!(parts.iter().any(|fen| fen[2] != "-"), "no position with castling rights: choose another seed");
    assert!(parts.iter().any(|fen| fen[3] != "-"), "no position with en passant: choose another seed");
    assert!(parts.iter().any(|fen| fen[4] != "0"), "no position with a counter: choose another seed");
}

#[test]
fn an_engine_that_cannot_be_used_is_refused_before_any_game() {
    let folder = Folder::new("start");
    for (behaviour, clue) in [
        ("never-starts", "stopped running (exit status: 6). The last thing it said was 'no network, no chess'"),
        ("quits", "stopped running (exit status: 5). The last thing it said was 'Fake Engine 1, which plays"),
        ("mute", "said nothing for 3 seconds"),
        ("chatters", "without coming to the point"),
        ("no-name", "did not say its name"),
        ("no-threads", "no option 'Threads'"),
        ("no-hash", "no option 'Hash'"),
        ("refuses-option", "'No such option: Hash'"),
        ("many-names", "different names"),
    ] {
        let mut command = labelled_run(&folder, "a.bin", behaviour);
        command.args(["--threads", "2"]);
        if behaviour == "mute" {
            command.args(["--label-timeout", "3"]);
        }
        let complaint = fail(command, 1);
        assert!(complaint.contains(clue), "'{behaviour}' gave: {complaint}");
        assert!(folder.files().is_empty(), "'{behaviour}' left {:?}", folder.files());
    }
    let mut command = run(&folder, "a.bin");
    command.args(["--label-depth", "6", "--label-engine", "no-such-engine"]);
    let complaint = fail(command, 1);
    assert!(complaint.contains("cannot start the engine 'no-such-engine'"), "{complaint}");
}

#[test]
fn an_engine_that_misbehaves_stops_the_run() {
    let folder = Folder::new("trouble");
    let third_position = &retell(PstEval::new, SEED, 1, NODES)[0].fens[2];
    for (behaviour, clue) in [
        ("dies", "stopped running (exit status: 7). The last thing it said was 'info string about to die'"),
        ("hangs", "said nothing for 3 seconds"),
        ("babbles", "it said 'Unknown command: 'go'. Type help for more information.'"),
        ("garbles", "a number is missing or unreadable"),
        ("stops-early", "its last score was for depth 5, not depth 6"),
        ("gives-a-limit", "without giving a score"),
        ("gives-no-score", "without giving a score"),
        ("cheats", "its best move 'a1a1' is not legal"),
        ("gives-up", "its best move '(none)' is not legal"),
    ] {
        let mut command = labelled_run(&folder, "a.bin", behaviour);
        if behaviour == "hangs" {
            command.args(["--label-timeout", "3"]);
        }
        let complaint = fail(command, 1);
        assert!(complaint.contains(clue), "'{behaviour}' gave: {complaint}");
        assert!(complaint.contains("game 0:") && complaint.contains(third_position), "{complaint}");
        // What was written so far cannot be mistaken for a finished file.
        assert!(complaint.contains("a.bin.part is unfinished"), "{complaint}");
        assert_eq!(folder.files(), ["a.bin.part"], "'{behaviour}'");
        fs::remove_file(folder.path("a.bin.part")).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_run_that_was_paused_goes_on_as_if_nothing_had_happened() {
    // The engine thinks for 5 seconds about the third position, and tal-gen
    // gives up after 3 seconds of silence. But tal-gen is frozen for 4 of the
    // 5, so by its own count it has waited for only about 1.
    let folder = Folder::new("pause");
    let settings = format!("--games 1 --seed {SEED} --nodes {NODES} --no-blocklist --label-depth 6 --label-timeout 3");
    let mut command = folder.tal_gen(&format!("selfplay --out a.bin {settings} --label-engine"));
    command.arg(fake_engine()).env("FAKE_ENGINE", "thinks-long").env("FAKE_ENGINE_LOG", folder.path("log.txt"));
    let running = command.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
    let process = running.id().to_string();

    let questions = || fs::read_to_string(folder.path("log.txt")).unwrap_or_default().matches("go depth").count();
    for _ in 0..3_000 {
        if questions() >= 3 {
            break;
        }
        sleep(Duration::from_millis(10));
    }
    assert_eq!(questions(), 3, "it never came to the third position, or did not wait there");
    let frozen = signal("STOP", &process);
    sleep(Duration::from_secs(4));
    let released = signal("CONT", &process);

    let done = running.wait_with_output().unwrap();
    assert!(frozen && released, "the signals did not reach the program");
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let game = &retell(PstEval::new, SEED, 1, NODES)[0];
    assert_eq!(folder.records("a.bin"), game.records.iter().map(relabelled).collect::<Vec<_>>());
}

#[cfg(unix)]
#[test]
fn no_label_engine_is_left_running() {
    // An engine that is busy does not notice that nobody listens to it any
    // more. These would hang around for a minute. A real one that was asked
    // for a deep search could keep a processor core busy for days.
    let folder = Folder::new("left-behind");
    let mut command = labelled_run(&folder, "a.bin", "hangs");
    command.args(["--label-timeout", "3", "--threads", "2"]).env("FAKE_ENGINE_IDS", folder.path("ids.txt"));
    // The engines write their error messages to the same place as tal-gen. It
    // has to be a file here. With a pipe, this test would wait until the last
    // engine has closed it, and would then find that they are all gone.
    let complaints = File::create(folder.path("complaints.txt")).unwrap();
    let status = command.stdout(Stdio::null()).stderr(complaints).status().unwrap();
    assert_eq!(status.code(), Some(1));

    let ids = fs::read_to_string(folder.path("ids.txt")).unwrap();
    assert_eq!(ids.lines().count(), 2);
    for id in ids.lines() {
        assert!(!signal("0", id), "label engine {id} is still running");
    }
}
