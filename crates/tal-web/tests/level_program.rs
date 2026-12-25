//! Tests of the program `tal-level`, which plays test matches in place of a level
//! of the page.
//!
//! What it measures is only worth something if it plays exactly like the page. So
//! the most important test here plays whole games with the program and asks the
//! page's own functions about every single move.
//!
//! In all these tests the program plays against itself. It never meets another
//! engine: the first real games are played by the plan in `matches/README.md`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;

use tal_core::game::{Game, GameStatus};
use tal_core::movegen::legal_moves;
use tal_core::nnue::Network;
use tal_core::position::START_FEN;
use tal_data::pgn::PgnReader;
use tal_data::san::move_to_san;
use tal_web::levels::LEVELS;
use tal_web::*;

/// A file of this project.
fn file(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

/// The network that the page is built with, if nobody asks `scripts/build-web.sh` for
/// another one.
fn network() -> String {
    let script = fs::read_to_string(file("scripts/build-web.sh")).unwrap();
    let start = "\nNETWORK=\"${1:-";
    let (_, rest) = script.split_once(start).unwrap_or_else(|| panic!("no {start} in the script that builds the page"));
    file(rest.split_once('}').unwrap().0).display().to_string()
}

// ---- Talking to the program ----

/// What the program answered to `go`.
#[derive(Debug, PartialEq, Eq)]
struct Answer {
    /// The random number it used.
    number: u32,
    /// The move, the score, the depth and the positions, written like the answer
    /// of the page's function `tal_level_move`.
    found: String,
    uci: String,
}

struct Program {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Program {
    fn start() -> Program {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tal-level"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the program does not start");
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Program { child, input, output }
    }

    /// Ready to play, with the page's network.
    fn at_level(level: &str, seed: u32) -> Program {
        let mut program = Program::start();
        program.say(&format!("setoption name EvalFile value {}", network()));
        program.say(&format!("setoption name Level value {level}"));
        program.say(&format!("setoption name Seed value {seed}"));
        program
    }

    fn say(&mut self, line: &str) {
        writeln!(self.input, "{line}").expect("the program has ended");
    }

    /// Everything the program says up to the first line that starts like this.
    fn listen_until(&mut self, start: &str) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        while !lines.last().is_some_and(|line| line.starts_with(start)) {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).unwrap() > 0, "it ended without '{start}': {lines:?}");
            lines.push(line.trim_end().to_string());
        }
        lines
    }

    /// Its move in a game that began with the normal position.
    fn think(&mut self, moves: &[String]) -> Answer {
        self.say(&format!("position startpos moves {}", moves.join(" ")));
        self.say("go wtime 10000 btime 10000 winc 100 binc 100");
        let lines = self.listen_until("bestmove ");
        let words = |start: &str| -> Vec<String> {
            let line = lines.iter().find_map(|line| line.strip_prefix(start));
            line.unwrap_or_else(|| panic!("no '{start}' in {lines:?}")).split(' ').map(String::from).collect()
        };
        let number = words("info string random number ")[0].parse().unwrap();
        // info depth 2 score cp 35 nodes 123 pv e2e4
        let info = words("info depth ");
        let [depth, score, kind, value, nodes, positions, pv, uci] = &info[..] else { panic!("{info:?}") };
        assert_eq!((score.as_str(), nodes.as_str(), pv.as_str()), ("score", "nodes", "pv"), "{info:?}");
        assert_eq!(words("bestmove "), [uci.clone()]);
        Answer {
            number,
            found: format!("{uci} {kind} {value} depth {depth} positions {positions}"),
            uci: uci.clone(),
        }
    }

    /// Sends these lines and then nothing more. Returns whether the program ended
    /// without a complaint, and all it said.
    fn run(lines: &[&str]) -> (bool, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_tal-level"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A program that gives up does not wait for the rest.
        let _ = child.stdin.take().unwrap().write_all((lines.join("\n") + "\n").as_bytes());
        let run = child.wait_with_output().unwrap();
        let said = String::from_utf8(run.stdout).unwrap() + &String::from_utf8(run.stderr).unwrap();
        (run.status.success(), said)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = writeln!(self.input, "quit");
        let _ = self.child.wait();
    }
}

// ---- Games ----

/// A few moves at random, so that the games begin in different ways.
fn opening(number: u64) -> Vec<String> {
    let mut game = Game::startpos();
    let mut dice = number;
    let mut moves = Vec::new();
    for _ in 0..6 {
        dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let legal = legal_moves(game.position());
        let mv = legal.iter().nth((dice >> 33) as usize % legal.len()).unwrap();
        game.play(mv);
        moves.push(mv.to_uci());
    }
    moves
}

/// The game after these moves.
fn replay(moves: &[String]) -> Game {
    let mut game = Game::startpos();
    for uci in moves {
        game.play_uci(uci).unwrap();
    }
    game
}

/// Plays a game to its end and returns all its moves. `Game` is the judge: it knows
/// the rules, and stops the test at the first move that is not legal.
///
/// A player must not get the same random number twice in a game: then it would make
/// the same mistake again and again.
fn play(white: &mut Program, black: &mut Program, opening: &[String]) -> Vec<String> {
    let mut moves = opening.to_vec();
    let mut game = replay(&moves);
    let mut numbers = HashSet::new();
    while game.status() == GameStatus::Ongoing {
        let turn = moves.len() % 2;
        let player = if turn == 0 { &mut *white } else { &mut *black };
        let Answer { number, uci, .. } = player.think(&moves);
        assert!(numbers.insert((turn, number)), "the number {number} for the second time, after {moves:?}");
        game.play_uci(&uci).unwrap_or_else(|problem| panic!("{problem}, after {moves:?}"));
        moves.push(uci);
    }
    moves
}

#[test]
fn hundreds_of_games_without_an_illegal_move() {
    // The weaker levels answer faster and reach stranger positions, so they play
    // more of the games. Who wins is of no interest here, and nothing records it.
    let pairs = [("Beginner", "Easy", 130), ("Beginner", "Beginner", 100), ("Easy", "Medium", 20), ("Medium", "Hard", 4)];
    let players = pairs.map(|(one, other, games)| {
        thread::spawn(move || {
            let (mut one, mut other) = (Program::at_level(one, 1), Program::at_level(other, 2));
            for number in 0..games {
                // Every opening twice, with colours swapped.
                let opening = opening(number / 2);
                if number % 2 == 0 {
                    play(&mut one, &mut other, &opening);
                } else {
                    play(&mut other, &mut one, &opening);
                }
            }
        })
    });
    for player in players {
        player.join().expect("what went wrong is printed above");
    }
}

#[test]
fn the_same_seed_gives_the_same_games_whichever_copy_plays_them() {
    let games = |seed: u32, order: [u64; 4], restart: bool| {
        let start = || (Program::at_level("Beginner", seed), Program::at_level("Medium", 1000 + seed));
        let (mut one, mut other) = start();
        let mut games: Vec<(u64, Vec<String>)> = Vec::new();
        for number in order {
            if restart {
                (one, other) = start();
            }
            games.push((number, play(&mut one, &mut other, &opening(number))));
        }
        games.sort();
        games
    };
    let first = games(7, [1, 2, 3, 4], false);
    assert_eq!(first, games(7, [3, 1, 4, 2], false), "in another order");
    assert_eq!(first, games(7, [1, 2, 3, 4], true), "with programs that have only just been started");
    for (one, other) in first.iter().zip(games(8, [1, 2, 3, 4], false)) {
        assert_ne!(one, &other, "another Seed should give another game");
    }
}

#[test]
fn a_recorded_match_can_be_repeated_only_if_this_number_stays() {
    // The recipe for the random number is part of every match that was played with
    // it. If it changes, those matches cannot be repeated any more.
    let mut program = Program::at_level("Easy", 7);
    let moves: Vec<String> = ["e2e4", "e7e5"].map(String::from).to_vec();
    assert_eq!(program.think(&moves).number, 2_971_998_027);
}

// ---- The program and the page ----

fn send(bytes: &[u8]) -> usize {
    let place = tal_input(bytes.len());
    // SAFETY: `tal_input` has just made room for this many bytes at `place`.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len()) };
    bytes.len()
}

fn answer() -> String {
    // SAFETY: that is where the text is and how long it is, until the next call.
    let bytes = unsafe { std::slice::from_raw_parts(tal_output(), tal_output_length()) };
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// What the page does when it is Tal's turn at a weakened level: `think` and
/// `levelMove` in web/play.html.
fn ask_the_page(level: usize, moves: &[String], number: u32) -> String {
    if moves.len() < 2 {
        tal_new_game();
    }
    assert_eq!(tal_set_position(send(START_FEN.as_bytes())), 1);
    for uci in moves {
        assert_eq!(tal_play(send(uci.as_bytes())), 1, "{}", answer());
    }
    assert_eq!(tal_level_move(level, 0, number), 1, "{}", answer());
    answer()
}

#[test]
fn every_move_is_the_one_that_the_page_would_play() {
    assert_eq!(tal_load_network(send(&fs::read(network()).unwrap())), 1, "{}", answer());
    // The page keeps its settings from one game to the next. So does this test.
    tal_set_hash(32);
    for (level, (name, games)) in [("Beginner", 5), ("Easy", 5), ("Medium", 3), ("Hard", 1)].into_iter().enumerate() {
        tal_level_name(level);
        assert_eq!(answer(), name);
        let mut program = Program::at_level(name, 5);
        let mut compared = 0;
        for number in 0..games {
            let mut moves = opening(number);
            let mut game = replay(&moves);
            while game.status() == GameStatus::Ongoing {
                let answer = program.think(&moves);
                assert_eq!(answer.found, ask_the_page(level, &moves, answer.number), "{name}, after {moves:?}");
                game.play_uci(&answer.uci).unwrap();
                moves.push(answer.uci);
                compared += 1;
            }
        }
        assert!(compared >= 30, "only {compared} moves of {name} were compared");
    }
}

// ---- What the page says about strength ----

/// The page may say how strong a level is once that was measured. It has to say what
/// the script works out from the saved games, word for word: nobody types such a
/// number. And the levels still have to be the ones that played those games.
#[test]
fn the_page_says_about_strength_what_the_matches_say() {
    if LEVELS.iter().all(|level| level.measured.is_empty()) {
        return; // It says nothing, and that is always true.
    }
    let script = file("scripts/levels-report.py");
    let run = Command::new("python3").args(["-I", "-B"]).arg(script).output().unwrap();
    let report = String::from_utf8(run.stdout).unwrap();
    for level in &LEVELS {
        let start = format!("\n{}:\n\n    ", level.name);
        let words = report.split_once(&start).map_or("", |(_, rest)| rest.lines().next().unwrap());
        assert_eq!(level.measured, words, "{}: {}", level.name, String::from_utf8_lossy(&run.stderr));
    }

    // The rows of the report's table of matches.
    let matches = report.lines().filter(|line| line.starts_with("| `levels-") && !line.contains("does not count"));
    for row in matches {
        let id = row.split('`').nth(1).unwrap();
        if let Some(difference) = difference(&file("results").join(id), 4) {
            panic!(
                "These are not the levels that were measured in {id}: {difference}. Measure them again, or empty \
                 `measured` in crates/tal-web/src/levels.rs, so that the page says nothing about their strength."
            );
        }
    }
}

/// Looks for a difference between the levels as they are now and those that played a
/// match: another network, or another move in one of the first `games` games. For that
/// the levels play these games once more, each from its own side of the board and
/// after the same moves as then. `folder` is what `scripts/run-match.sh` saved.
fn difference(folder: &Path, games: usize) -> Option<String> {
    let read = |path: &Path| fs::read(path).unwrap_or_else(|problem| panic!("{}: {problem}", path.display()));
    // One network can be stored in a big and in a small file, so the files may differ.
    let network_in = |path: &Path| Network::from_bytes(&read(path)).unwrap().in_small_form();
    if network_in(&folder.join("network-1.talnet")) != network_in(Path::new(&network())) {
        return Some(String::from("the page has another network now"));
    }

    // The levels in this match by the names they had there. Stockfish is none of them.
    let settings = String::from_utf8(read(&folder.join("match.conf"))).unwrap();
    let setting = |name: &str| {
        let line = settings.lines().find_map(|line| line.strip_prefix(name));
        line.unwrap_or_else(|| panic!("no {name} in {settings}")).trim_matches('"').to_string()
    };
    let mut levels = HashMap::new();
    for engine in ["ENGINE1", "ENGINE2"] {
        let options = setting(&format!("{engine}_OPTIONS="));
        let option = |name: &str| options.split(' ').find_map(|word| word.strip_prefix(name));
        if let Some(level) = option("option.Level=") {
            let seed = option("option.Seed=").expect("a level without its Seed").parse().unwrap();
            levels.insert(setting(&format!("{engine}_NAME=")), Program::at_level(level, seed));
        }
    }

    let mut compared = 0;
    for (number, game) in saved_games(folder, games).iter().enumerate() {
        for (before, played) in game.moves.iter().enumerate().skip(game.from_the_book) {
            let name = &game.players[before % 2];
            let Some(level) = levels.get_mut(name) else { continue };
            let now = level.think(&game.moves[..before]).uci;
            if now != *played {
                let place = format!("in game {}, after {before} moves", number + 1);
                return Some(format!("{place}, {name} played {played}, and now it plays {now}"));
            }
            compared += 1;
        }
    }
    assert!(compared > 0, "no level made a move in the first {games} games of {}", folder.display());
    None
}

struct SavedGame {
    /// White and Black.
    players: [String; 2],
    /// How many of the moves were ready-made: the referee took them from its book of
    /// openings, and wrote that behind each of them.
    from_the_book: usize,
    moves: Vec<String>,
}

/// The first games of a match.
fn saved_games(folder: &Path, count: usize) -> Vec<SavedGame> {
    let path = folder.join("games.pgn");
    let input = fs::File::open(&path).unwrap_or_else(|problem| panic!("{}: {problem}", path.display()));
    let mut reader = PgnReader::new(BufReader::new(input));
    let games = (0..count).map(|_| {
        let game = reader.next_game().unwrap().expect("the match has fewer games");
        let player = |colour| game.tag(colour).unwrap().expect("a game without players").to_string();
        SavedGame {
            players: ["White", "Black"].map(player),
            from_the_book: game.comments.iter().filter(|comment| comment.text == "book").count(),
            moves: game.replay().unwrap().moves.iter().map(|mv| mv.to_uci()).collect(),
        }
    });
    games.collect()
}

/// A game as the referee saves it, without the things that are not needed here. The
/// first `from_the_book` moves are the opening. How it ended is left open.
fn as_saved(players: [&str; 2], from_the_book: usize, moves: &[String]) -> String {
    let [white, black] = players;
    let mut text = format!("[Event \"?\"]\n[White \"{white}\"]\n[Black \"{black}\"]\n[Result \"*\"]\n\n");
    let mut game = Game::startpos();
    for (before, uci) in moves.iter().enumerate() {
        if before % 2 == 0 {
            text += &format!("{}. ", before / 2 + 1);
        }
        let mv = legal_moves(game.position()).iter().find(|mv| mv.to_uci() == *uci).unwrap();
        let comment = if before < from_the_book { "book" } else { "+0.24/2 0.001s, tl=10.099s, n=123" };
        text += &format!("{} {{{comment}}}\n", move_to_san(game.position(), mv).unwrap());
        game.play(mv);
    }
    text + "*\n\n"
}

/// As long as nothing was measured, the check above has nothing to do. So this one
/// makes sure that it would notice something. The match is made up: a level against
/// itself, with two different Seeds.
#[test]
fn it_is_noticed_if_the_levels_are_not_the_ones_that_were_measured() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("tal-web-a-made-up-match");
    fs::create_dir_all(&folder).unwrap();
    let settings = |level: &str, seed: u32| {
        let text = format!(
            "ENGINE1_NAME=One\nENGINE1_OPTIONS=\"option.EvalFile=nets/a.talnet option.Level=Easy option.Seed=2\"\n\
             ENGINE2_NAME=Two\nENGINE2_OPTIONS=\"option.EvalFile=nets/a.talnet option.Level={level} \
             option.Seed={seed}\"\n"
        );
        fs::write(folder.join("match.conf"), text).unwrap();
    };
    let save_network = |network: &Network| fs::write(folder.join("network-1.talnet"), network.to_bytes()).unwrap();

    // The same opening twice, with colours swapped.
    let (mut one, mut two) = (Program::at_level("Easy", 2), Program::at_level("Easy", 5));
    let opening = opening(1);
    let first = as_saved(["One", "Two"], opening.len(), &play(&mut one, &mut two, &opening));
    let second = as_saved(["Two", "One"], opening.len(), &play(&mut two, &mut one, &opening));
    fs::write(folder.join("games.pgn"), first + &second).unwrap();

    // Nothing has changed, and the size of the network file does not matter.
    settings("Easy", 5);
    let of_the_page = Network::from_bytes(&fs::read(network()).unwrap()).unwrap();
    for network in [&of_the_page, &of_the_page.in_small_form()] {
        save_network(network);
        assert_eq!(difference(&folder, 2), None);
    }
    // Another level, and another Seed.
    for (level, seed) in [("Beginner", 5), ("Medium", 5), ("Easy", 6)] {
        settings(level, seed);
        let found = difference(&folder, 2).unwrap_or_else(|| panic!("{level} {seed} went unnoticed"));
        assert!(found.contains(", Two played "), "{found}");
    }
    // Another network.
    settings("Easy", 5);
    save_network(&Network::zeroed());
    assert_eq!(difference(&folder, 2).unwrap(), "the page has another network now");
}

/// The check above also has to understand what the real referee saves. This match was
/// played by Tal 0.1.0, before there were any levels.
#[test]
fn the_saved_games_of_a_real_match_can_be_read() {
    let games = saved_games(&file("results/v0.1.0-trial-vs-sf19-elo1320"), 20);
    for (number, game) in games.iter().enumerate() {
        let mut players = game.players.clone();
        players.sort();
        assert_eq!(players, ["Stockfish19-Elo1320", "Tal-0.1.0"]);
        assert_eq!(game.from_the_book, 16, "game {}", number + 1);
        assert!(game.moves.len() > 16, "game {}", number + 1);
    }
    assert_eq!(games[0].moves[..5], ["d2d4", "g8f6", "c2c4", "e7e6", "b1c3"]);
}

// ---- What it says to a referee ----

#[test]
fn it_introduces_itself_as_a_weakened_level() {
    let (worked, said) = Program::run(&["uci", "isready", "quit"]);
    assert!(worked);
    let lines: Vec<&str> = said.lines().collect();
    assert!(lines[0].starts_with("id name Weakened Tal "), "{said}");
    assert!(said.contains("weakened on purpose"));
    // scripts/run-match.sh compares the settings of a match with these three.
    assert!(lines.contains(&"option name Level type combo default Easy var Beginner var Easy var Medium var Hard"));
    assert!(lines.contains(&"option name Seed type spin default 0 min 0 max 2147483647"));
    assert!(lines.contains(&"option name EvalFile type string default <empty>"));
    assert_eq!(lines[lines.len() - 2..], ["uciok", "readyok"]);
}

#[test]
fn it_says_which_network_it_uses_in_the_words_of_the_main_program() {
    // scripts/run-match.sh looks for these words and refuses the match without them.
    let path = network();
    let (worked, said) = Program::run(&[&format!("setoption name EvalFile value {path}"), "ucinewgame", "eval"]);
    assert!(worked);
    assert!(said.contains(&format!("static evaluation (network {path}, checksum ")), "{said}");
}

#[test]
fn a_setting_that_cannot_be_used_ends_the_program() {
    let not_a_network = file("Cargo.toml").display().to_string();
    for (name, value, reason) in [
        ("Level", "Grandmaster", "no weakened level"),
        ("Level", "Full strength", "no weakened level"),
        ("Level", "", "no weakened level"),
        ("Seed", "-1", "not a whole number"),
        ("Seed", "2147483648", "not a whole number"),
        ("Seed", "many", "not a whole number"),
        ("EvalFile", "/no/such/file.talnet", "No such file"),
        ("EvalFile", &not_a_network, ""),
    ] {
        let (worked, said) = Program::run(&[&format!("setoption name {name} value {value}"), "isready"]);
        assert!(!worked, "{name} = '{value}' was accepted");
        assert!(said.contains(&format!("info string ERROR: cannot set {name} to '{value}'")), "{said}");
        assert!(said.contains(reason) && !said.contains("readyok"), "{said}");
    }
}

#[test]
fn it_does_not_play_without_the_network() {
    let (worked, said) = Program::run(&["position startpos", "go"]);
    assert!(!worked && said.contains("ERROR") && said.contains("network"), "{said}");
    assert!(!said.contains("bestmove"), "{said}");
}

#[test]
fn lines_that_make_no_sense_do_no_harm() {
    let mut program = Program::at_level("Hard", 1);
    let asked = ["e2e4", "e7e5"].map(String::from);
    let before = program.think(&asked);
    for line in ["", "hello", "setoption", "setoption name Hash value 32", "stop", "\u{265e}"] {
        program.say(line);
    }
    // These bytes are no text at all.
    program.input.write_all(b"\xff\xfe\x80\n").unwrap();
    assert_eq!(program.think(&asked), before);

    for position in ["position", "position fen", "position fen 8/8 w", "position startpos moves e2e5"] {
        program.say(position);
        program.say("go");
        assert_eq!(program.listen_until("bestmove").last().unwrap(), "bestmove 0000", "{position}");
    }
    assert_eq!(program.think(&asked), before);
}

#[test]
fn a_game_that_is_over_by_our_rules_alone_still_gets_a_legal_move() {
    // Only kings are left. A referee who does not call that a draw waits for a move.
    let mut program = Program::at_level("Easy", 1);
    program.say("position fen 4k3/8/8/8/8/8/8/4K3 w - - 0 1");
    program.say("go");
    let said = program.listen_until("bestmove ");
    let uci = said.last().unwrap().strip_prefix("bestmove ").unwrap().to_string();
    assert!(uci.starts_with("e1") && uci != "e1e3", "{said:?}");
}

/// The page gets its files from the page itself, and WebAssembly has none. Only the
/// program may read one, so it has to stay out of the library.
#[test]
fn the_library_for_the_page_stays_free_of_file_code() {
    let mut looked_at = 0;
    for entry in fs::read_dir(file("crates/tal-web/src")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            looked_at += 1;
            let code = fs::read_to_string(&path).unwrap();
            for word in ["std::fs", "std::net", "std::thread", "std::time", "std::process", "std::env", "std::io"] {
                assert!(!code.contains(word), "{word} in {}", path.display());
            }
        }
    }
    assert!(looked_at >= 4, "only {looked_at} files");
}
