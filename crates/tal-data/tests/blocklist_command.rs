//! The `blocklist` command, run as a program: what it accepts, what it
//! refuses, and that a refusal never leaves a list behind.

mod common;
use common::{filter_args, tal_data, Folder};

use tal_core::position::Position;
use tal_data::blocklist::BlockList;
use tal_data::buckets::bucket_path;
use tal_data::record::Record;

const OPENINGS: &str = "\
[Event \"?\"]\r\n[Result \"1/2-1/2\"]\r\n\r\n1. e4 e5 2.\r\nNf3 Nc6 1/2-1/2\r\n\r\n\
[Event \"?\"]\r\n[Result \"1/2-1/2\"]\r\n\r\n1. d4 d5 2. c4 e6 1/2-1/2\r\n\r\n";

/// A saved game the way our match program writes it: opening moves are
/// marked, the others carry the engines' remarks.
const PLAYED_FROM_THE_BOOK: &str = "\
[Event \"Match\"]\n[Result \"1-0\"]\n\n1. d4 {book} d5 {book} 2. c4 {book} e6 {book}\n\
3. Nc3 {+0.24/8 1.024s} Nf6 {-0.09/12 0.554s, Black resigns} 1-0\n";

/// A saved game that gives its opening as a position instead.
const PLAYED_FROM_A_FEN: &str = "\
[Event \"Match\"]\n[SetUp \"1\"]\n\
[FEN \"r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3\"]\n[Result \"*\"]\n\n\
3. Bb5 {+0.20/8 1.024s} a6 *\n";

fn run(folder: &Folder) -> common::Answer {
    tal_data(
        &[
            "blocklist",
            &folder.arg("openings.pgn"),
            "--out",
            &folder.arg("out/list.bin"),
            "--results",
            &folder.arg("results"),
        ],
        b"",
    )
}

#[test]
fn a_good_run_writes_the_list_and_its_manifest() {
    let folder = Folder::new("blocklist-good");
    folder.write("openings.pgn", OPENINGS);
    folder.write("results/match-1/games.pgn", format!("{PLAYED_FROM_THE_BOOK}\n{PLAYED_FROM_THE_BOOK}"));
    folder.write("results/match-2/games.pgn", PLAYED_FROM_A_FEN);
    folder.write("results/notes.txt", "not a match");
    let answer = run(&folder).ok();
    assert!(answer.out.contains("games in the opening file"), "{}", answer.out);

    // Two games of four moves: 5 positions each, and both share the start.
    // With the mirror images that makes twice 9 keys.
    let list = BlockList::load(&folder.path("out/list.bin")).unwrap();
    assert_eq!(list.len(), 18);
    assert!(list.contains_position(&Position::startpos()).unwrap());
    let last = Position::from_fen("rnbqkbnr/ppp2ppp/4p3/3p4/2PP4/8/PP2PPPP/RNBQKBNR w KQkq - 0 3").unwrap();
    assert!(list.contains_position(&last).unwrap());

    let manifest = folder.read_text("out/list.bin.manifest.txt");
    let program_sha = tal_data::sha256::sha256(&std::fs::read(env!("CARGO_BIN_EXE_tal-data")).unwrap());
    for line in [
        "status: VALID",
        &format!("program sha256: {program_sha}"),
        "opening file: openings.pgn",
        "games: 2",
        "positions reached: 10",
        "different positions: 9",
        "different keys, mirror images included: 18",
        "saved games checked against the list: 3",
        "of these with a FEN tag: 1",
        "of these with moves marked {book}: 2",
    ] {
        assert!(manifest.lines().any(|l| l == line), "no line '{line}' in:\n{manifest}");
    }
    // Folder names can contain a person's name. They do not belong in there.
    assert!(!manifest.contains(folder.path("").to_str().unwrap()), "{manifest}");

    // A second run must not overwrite the first.
    run(&folder).failed(1, "already exists");
}

#[test]
fn openings_that_start_from_a_set_up_position_work_too() {
    // Then the usual starting position is not on the list, and neither is its
    // mirror image. That must not be mistaken for a list without any mirror
    // images, which every command refuses.
    let folder = Folder::new("blocklist-set-up");
    folder.write("openings.pgn", PLAYED_FROM_A_FEN);
    folder.write("results/match-1/games.pgn", PLAYED_FROM_A_FEN);
    run(&folder).ok();
    let list = BlockList::load(&folder.path("out/list.bin")).unwrap();
    // The position itself, one after each of the two moves, and their mirror
    // images.
    assert_eq!(list.len(), 6);
    assert!(!list.contains_position(&Position::startpos()).unwrap());
    folder.write("none.bin", "");
    tal_data(&["stats", &folder.arg("none.bin"), "--blocklist", &folder.arg("out/list.bin")], b"").ok();
}

/// Turn the board around and swap the colours: the network gets exactly the
/// same inputs (section 3.2 of the design). So the mirror image of a test
/// position is the same exam question, and must be kept out as well.
#[test]
fn the_mirror_image_of_a_test_position_is_kept_out_too() {
    let folder = Folder::new("blocklist-mirror");
    folder.write("openings.pgn", OPENINGS);
    folder.write("results/match-1/games.pgn", PLAYED_FROM_THE_BOOK);
    run(&folder).ok();

    let line = |fen: &str, first_move: &str| {
        format!(
            "{{\"fen\":\"{fen}\",\"evals\":[{{\"pvs\":[{{\"cp\":25,\"line\":\"{first_move}\"}}],\"knodes\":9,\"depth\":40}}]}}\n"
        )
    };
    let input = [
        // The board after 1. d4 d5 2. c4 e6.
        line("rnbqkbnr/ppp2ppp/4p3/3p4/2PP4/8/PP2PPPP/RNBQKBNR w KQkq -", "b1c3"),
        // Its mirror image, worked out by hand.
        line("rnbqkbnr/pp2pppp/8/2pp4/3P4/4P3/PPP2PPP/RNBQKBNR b KQkq -", "b8c6"),
        // The board of the second line, but White to move. That one is new.
        line("rnbqkbnr/pp2pppp/8/2pp4/3P4/4P3/PPP2PPP/RNBQKBNR w KQkq -", "b1c3"),
    ]
    .concat();
    let args = filter_args(&folder.arg("out/list.bin"), &folder.arg("buckets"), "white", "7", 3);
    // Three positions cannot show whose point of view the scores are from,
    // so the run as a whole fails. What it kept is what matters here.
    tal_data(&args, input.as_bytes()).failed(1, "too few positions");
    let kept: Vec<String> = (0..64)
        .flat_map(|i| std::fs::read(bucket_path(&folder.path("buckets"), i)).unwrap())
        .collect::<Vec<u8>>()
        .chunks(32)
        .map(|bytes| Record::from_bytes(bytes).unwrap().to_fen())
        .collect();
    assert_eq!(kept, ["rnbqkbnr/pp2pppp/8/2pp4/3P4/4P3/PPP2PPP/RNBQKBNR w - - 0 1"]);
    let manifest = folder.read_text("buckets/manifest.txt");
    assert!(manifest.contains("dropped by rule 7, the position is on the block-list: 2\n"), "{manifest}");
}

/// Runs the command on input that must be refused, and checks that no list
/// was written.
#[track_caller]
fn refused(name: &str, openings: &str, saved: Option<&str>, clue: &str) {
    let folder = Folder::new(name);
    folder.write("openings.pgn", openings);
    folder.write("results/match-0/match.conf", "a match without games");
    if let Some(saved) = saved {
        folder.write("results/match-1/games.pgn", saved);
    }
    run(&folder).failed(1, clue);
    assert!(!folder.path("out/list.bin").exists(), "a list was written all the same");
}

#[test]
fn a_saved_opening_that_is_not_on_the_list_is_an_error() {
    let other = PLAYED_FROM_THE_BOOK.replace("e6 {book}", "c6 {book}");
    refused("blocklist-other-book", OPENINGS, Some(&other), "NOT on the block-list");
    // The FEN position with the other side to move.
    let other = PLAYED_FROM_A_FEN.replace(" w KQkq", " b KQkq").replace("3. Bb5 {+0.20/8 1.024s} a6", "3... a6");
    refused("blocklist-other-fen", OPENINGS, Some(&other), "NOT on the block-list");
    // Only the last marked position is missing from the list.
    let shorter = OPENINGS.replace(" e6 1/2-1/2", " 1/2-1/2");
    refused("blocklist-shorter", &shorter, Some(PLAYED_FROM_THE_BOOK), "NOT on the block-list");
}

#[test]
fn a_check_that_checks_nothing_is_an_error() {
    refused("blocklist-no-games", OPENINGS, None, "no saved games");
    let unmarked = PLAYED_FROM_THE_BOOK.replace(" {book}", "");
    refused("blocklist-unmarked", OPENINGS, Some(&unmarked), "does not say which opening");
}

#[test]
fn a_bad_opening_file_is_an_error() {
    let saved = Some(PLAYED_FROM_THE_BOOK);
    refused("blocklist-illegal", &OPENINGS.replace("Nc6", "Nc5"), saved, "'Nc5' fits no legal move");
    refused("blocklist-cut", &OPENINGS[..OPENINGS.len() - 12], saved, "cut short");
    refused("blocklist-empty", "", saved, "no games");
}

#[test]
fn a_wrong_command_line_is_refused_with_its_own_exit_code() {
    let folder = Folder::new("blocklist-usage");
    let file = folder.arg("openings.pgn");
    tal_data(&["blocklist", &file, "--ouput", "x"], b"").failed(2, "unknown option --ouput");
    tal_data(&["blocklist"], b"").failed(2, "missing: the opening file");
    tal_data(&["blocklist", &file, &file], b"").failed(2, "one thing too many");
    tal_data(&["blocklst", &file], b"").failed(2, "no command 'blocklst'");
    tal_data(&[""; 0], b"").failed(2, "no command given");
    // A file that does not exist is a failed job, not a wrong command line.
    tal_data(&["blocklist", &file, "--out", &folder.arg("x.bin")], b"").failed(1, "cannot read the opening file");
}

#[test]
fn help_describes_everything() {
    let all = tal_data(&["--help"], b"").ok().out;
    assert!(all.contains("Usage:") && all.contains("--results FOLDER"), "{all}");
    let one = tal_data(&["blocklist", "--help"], b"").ok().out;
    assert!(one.starts_with("tal-data blocklist") && all.contains(&one), "{one}");
}
