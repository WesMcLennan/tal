//! Tests of the commands `run` and `report`.
//!
//! A pretend judge (`examples/fake_judge.rs`) stands in for Stockfish. It only
//! counts the pieces, so every score below was worked out by hand. Tal is the
//! real one, but the positions leave it no sensible choice.

use std::fs;
use std::process::Command;

use tal_core::nnue::{feature_index, Network};
use tal_core::types::{Color, PieceType};

use crate::common::{fail, fake_judge, succeed, Folder};

/// A position, the grandmaster's move, and what must come out: the grandmaster's
/// score, Tal's score, the loss, and whether the position is decided.
struct Case {
    fen: &'static str,
    grandmaster: &'static str,
    /// Tal's move, where only one is possible.
    tal: Option<&'static str>,
    expected: [&'static str; 4],
}

/// In all of these it is White's turn.
const CASES: [Case; 6] = [
    // The queen on d5 is free. The grandmaster did not take it. Two rooks and
    // three pawns against a queen and three pawns: +100. Without the queen: +1000.
    Case {
        fen: "6k1/5ppp/8/3q4/8/8/5PPP/R2R2K1 w - - 0 21",
        grandmaster: "h2h3",
        tal: Some("d1d5"),
        expected: ["cp 100", "cp 1000", "-900", "no"],
    },
    // The pawn on d5 is protected. Taking it costs the queen, and Tal sees that.
    // The judge does not look ahead. It sees only that the grandmaster has won a
    // pawn: -100 instead of -200. So Tal's move is the worse one. The pawn is
    // the only thing that can be taken.
    Case {
        fen: "6k1/4qppp/4p3/3p4/8/8/3Q1PPP/6K1 w - - 3 22",
        grandmaster: "d2d5",
        tal: None,
        expected: ["cp -100", "cp -200", "100", "no"],
    },
    // Checkmate on a8. The grandmaster did not see it. The material is equal.
    Case {
        fen: "6k1/5ppp/1pp5/7n/8/8/5PPP/R5K1 w - - 0 23",
        grandmaster: "h2h3",
        tal: Some("a1a8"),
        expected: ["cp 0", "mates 0", "-1000", "no"],
    },
    // The same, but this time the grandmaster did see it.
    Case {
        fen: "6k1/5ppp/1pp5/7n/8/8/5PPP/R5K1 w - - 0 24",
        grandmaster: "a1a8",
        tal: Some("a1a8"),
        expected: ["mates 0", "mates 0", "0", "yes"],
    },
    // The knight has to stay near, or the black rook gives checkmate on b1. The
    // grandmaster moved it away. Afterwards a knight against a rook: -200.
    Case {
        fen: "1r4k1/5ppp/8/8/8/2N5/5PPP/6K1 w - - 0 25",
        grandmaster: "c3e4",
        tal: None,
        expected: ["mated 1", "cp -200", "-800", "yes"],
    },
    // Both take the rook. After that a rook against a knight and a bishop: -100.
    Case {
        fen: "6k1/5ppp/b7/n2r4/8/8/5PPP/3R2K1 w - - 0 26",
        grandmaster: "d1d5",
        tal: Some("d1d5"),
        expected: ["cp -100", "cp -100", "0", "no"],
    },
];

/// The mirror image of a position: the board flipped top to bottom, the colours
/// swapped, and the other side to move. (Without castling rights and en passant,
/// which do not occur here.)
fn mirrored(fen: &str) -> String {
    let fields: Vec<&str> = fen.split(' ').collect();
    let swapped =
        |c: char| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() };
    let ranks: Vec<String> =
        fields[0].split('/').rev().map(|rank| rank.chars().map(swapped).collect()).collect();
    format!("{} b {}", ranks.join("/"), fields[2..].join(" "))
}

/// The same move on the mirror image of the board: d1d5 becomes d8d4.
fn mirrored_move(mv: &str) -> String {
    mv.chars().map(|c| c.to_digit(10).map_or(c, |rank| char::from_digit(9 - rank, 10).unwrap())).collect()
}

/// All cases, first with White to move and then their mirror images, with Black
/// to move. What must come out is the same in both.
fn twelve() -> Vec<(String, String, Option<String>, [&'static str; 4])> {
    let white = CASES.iter().map(|case| {
        (case.fen.to_string(), case.grandmaster.to_string(), case.tal.map(String::from), case.expected)
    });
    let black = CASES.iter().map(|case| {
        (mirrored(case.fen), mirrored_move(case.grandmaster), case.tal.map(mirrored_move), case.expected)
    });
    white.chain(black).collect()
}

/// The positions file with the twelve cases, written out here by hand and not by
/// the program. So a change of its form would be noticed.
fn positions() -> String {
    let mut text = String::from(
        "# tal-exam positions, format 1\n# seed: 1\n# positions: 12\n\
         number\tposition\tgrandmaster_move\tevent\tround\twhite\twhite_rating\tblack\tblack_rating\tdate\t\
         time_control\tsite\tlink\n",
    );
    for (number, (fen, mv, ..)) in (1..).zip(twelve()) {
        text.push_str(&format!("{number}\t{fen}\t{mv}\t{}\n", game(number)));
    }
    text
}

fn game(number: usize) -> String {
    format!(
        "Cup\t{number}\tAnna\t2650\tJānis\t2700\t2026.11.03\t90+30\tRīga\thttps://lichess.org/broadcast/a/b/c/{number}"
    )
}

/// A folder with the positions file in it.
fn folder(name: &str) -> Folder {
    let folder = Folder::new(name);
    folder.write("positions.txt", positions());
    folder
}

/// The run with the pretend judge. It searches fewer positions than normal,
/// which is still more than enough here.
fn run(folder: &Folder, out: &str, more: &str) -> Command {
    let mut command =
        folder.tal_exam(&format!("run --positions positions.txt --out {out} --nodes 20000 {more}"));
    command.arg("--engine").arg(fake_judge());
    command
}

#[test]
fn scores_and_losses_are_from_the_side_of_the_player_to_move() {
    let folder = folder("run-scores");
    let shown = succeed(run(&folder, "results.txt", ""));
    assert!(shown.starts_with("12 positions answered in "), "{shown}");
    assert!(shown.contains("12 of 12 are finished now"), "{shown}");

    let rows = folder.rows("results.txt");
    assert_eq!(rows.len(), 12);
    for (number, (row, (fen, grandmaster, tal, expected))) in (1..).zip(rows.iter().zip(twelve())) {
        // The question is repeated word for word, then come the results.
        assert_eq!(row[..13].join("\t"), format!("{number}\t{fen}\t{grandmaster}\t{}", game(number)));
        if let Some(tal) = tal {
            assert_eq!(row[13], tal, "position {number}");
        } else {
            assert_ne!(row[13], grandmaster, "position {number}");
        }
        assert_eq!(row[14..], expected, "position {number}, {fen}");
    }
}

#[test]
fn the_number_of_threads_makes_no_difference() {
    let folder = folder("run-threads");
    succeed(run(&folder, "1.txt", ""));
    for threads in [2, 3, 20] {
        let name = format!("{threads}.txt");
        succeed(run(&folder, &name, &format!("--threads {threads}")));
        assert_eq!(folder.read(&name), folder.read("1.txt"), "{threads} threads");
    }
}

/// The questions the judges were asked, according to the log, and those that
/// have to be asked about positions `from` to `to`: one after the grandmaster's
/// move and one after Tal's, but not twice the same, and none if the game is over.
fn questions(folder: &Folder, log: &str, from: usize, to: usize) -> (Vec<String>, usize) {
    let asked = fs::read_to_string(folder.path(log)).unwrap_or_default().lines().map(String::from).collect();
    let needed = [2, 2, 1, 0, 2, 1].repeat(2);
    (asked, needed[from - 1..to].iter().sum())
}

#[test]
fn a_run_that_was_stopped_goes_on_where_it_stopped() {
    let folder = folder("run-stopped");
    succeed(run(&folder, "whole.txt", ""));
    let whole = folder.read("whole.txt");

    // The judge gives up in the middle of position 5.
    let mut command = run(&folder, "part.txt", "");
    command.env("FAKE_JUDGE_QUITS_AFTER", "6");
    let complaint = fail(command, 1);
    assert!(complaint.contains("position 5: "), "{complaint}");
    assert!(complaint.contains("stopped running (exit status: 9)"), "{complaint}");
    assert!(complaint.contains("4 positions are finished and saved in part.txt"), "{complaint}");
    assert!(complaint.contains("Run the same command again to go on"), "{complaint}");
    assert_eq!(folder.rows("part.txt").len(), 4);

    // Then the power goes out while a line is being written, in the middle of
    // the ā in Jānis.
    let row = whole.lines().find(|line| line.starts_with("5\t")).unwrap();
    let cut = row.find('ā').unwrap() + 1;
    let mut damaged = folder.read("part.txt").into_bytes();
    damaged.extend_from_slice(&row.as_bytes()[..cut]);
    folder.write("part.txt", &damaged);

    let mut command = run(&folder, "part.txt", "--threads 2");
    command.env("FAKE_JUDGE_LOG", folder.path("log.txt"));
    let shown = succeed(command);
    assert!(shown.starts_with("8 positions answered"), "{shown}");
    assert_eq!(folder.read("part.txt"), whole);
    // What was finished has not been asked again.
    let (asked, needed) = questions(&folder, "log.txt", 5, 12);
    assert_eq!(asked.len(), needed, "{asked:?}");

    // Once everything is finished, there is nothing left to do.
    let mut command = run(&folder, "part.txt", "");
    command.env("FAKE_JUDGE_QUITS_AFTER", "0");
    assert!(succeed(command).starts_with("0 positions answered"));
    assert_eq!(folder.read("part.txt"), whole);
    assert_eq!(folder.files(), ["log.txt", "part.txt", "positions.txt", "whole.txt"]);
}

#[test]
fn a_trial_with_the_first_positions_can_be_completed() {
    let folder = folder("run-first");
    succeed(run(&folder, "whole.txt", ""));
    let mut command = run(&folder, "trial.txt", "--first 3 --threads 3");
    command.env("FAKE_JUDGE_LOG", folder.path("log.txt"));
    let shown = succeed(command);
    assert!(shown.contains("3 of 12 are finished now"), "{shown}");
    assert!(shown.contains("without --first"), "{shown}");
    let (asked, needed) = questions(&folder, "log.txt", 1, 3);
    assert_eq!(asked.len(), needed, "{asked:?}");
    assert_eq!(folder.rows("trial.txt"), folder.rows("whole.txt")[..3]);

    succeed(run(&folder, "trial.txt", "--first 100"));
    assert_eq!(folder.read("trial.txt"), folder.read("whole.txt"));
}

#[test]
fn results_that_were_made_in_another_way_are_not_mixed() {
    let folder = folder("run-mixed");
    succeed(run(&folder, "results.txt", "--first 2"));
    let before = folder.read("results.txt");
    let mut other = folder.tal_exam("run --positions positions.txt --out results.txt --nodes 30000 --engine");
    other.arg(fake_judge());
    let complaint = fail(other, 1);
    assert!(
        complaint.contains("the file says: # Tal, positions searched for every move: 20000"),
        "{complaint}"
    );
    let complaint = fail(run(&folder, "results.txt", "--depth 15"), 1);
    assert!(complaint.contains("this run:      # judge, depth: 15"), "{complaint}");
    // Another exam: one of the events has another name.
    folder.write("positions.txt", positions().replacen("Cup", "Cap", 1));
    let complaint = fail(run(&folder, "results.txt", ""), 1);
    assert!(complaint.contains("# positions file, sha256: "), "{complaint}");
    assert_eq!(folder.read("results.txt"), before);
}

#[test]
fn tal_can_play_with_a_network() {
    let folder = folder("run-network");
    succeed(run(&folder, "hand-typed.txt", ""));
    // This network cares about one thing only: it is glad if the other side has a
    // queen.
    let mut net = Network::zeroed();
    for square in 0..64 {
        net.feature_weights[feature_index(Color::White, Color::Black, PieceType::Queen, square)][0] = 255;
    }
    net.output_weights[0][0] = 64;
    fs::create_dir(folder.path("private")).unwrap();
    folder.write("private/odd.talnet", net.to_bytes());
    succeed(run(&folder, "network.txt", "--net private/odd.talnet"));

    let note = |file: &str| {
        let text = folder.read(file);
        text.lines().find(|line| line.starts_with("# Tal, evaluation: ")).unwrap().to_string()
    };
    assert_eq!(note("hand-typed.txt"), "# Tal, evaluation: hand-typed (material + piece-square tables)");
    // The names of folders are nobody's business.
    let expected = format!("# Tal, evaluation: network odd.talnet, checksum {:016x}", net.file_checksum());
    assert_eq!(note("network.txt"), expected);
    // The same network in the small form of the file: another checksum, the same
    // answers.
    let small = net.in_small_form();
    folder.write("private/odd-small.talnet", small.to_bytes());
    succeed(run(&folder, "small.txt", "--net private/odd-small.talnet"));
    let expected = format!("# Tal, evaluation: network odd-small.talnet, checksum {:016x}", small.file_checksum());
    assert_eq!(note("small.txt"), expected);
    assert_eq!(folder.rows("small.txt"), folder.rows("network.txt"));
    // So Tal leaves the queen alone, with White and with Black. But a checkmate
    // is a checkmate.
    let (with, without) = (folder.rows("network.txt"), folder.rows("hand-typed.txt"));
    for (number, free_queen) in [(1, "d1d5"), (7, "d8d4")] {
        assert_eq!(without[number - 1][13], free_queen);
        assert_ne!(with[number - 1][13], free_queen);
    }
    assert_eq!(with[2][13], "a1a8");
}

#[test]
fn mistakes_stop_a_run_before_it_starts() {
    let folder = folder("run-mistakes");
    let judge = fake_judge();
    for (arguments, exit_code, clue) in [
        ("run --out a.txt", 2, "--positions is required"),
        ("run --positions positions.txt", 2, "--out is required"),
        ("run --positions positions.txt --out a.txt --threads 0", 2, "--threads must be at least 1"),
        ("run --positions positions.txt --out a.txt --threads 257", 2, "--threads must be at most 256"),
        ("run --positions positions.txt --out a.txt --nodes 0", 2, "--nodes must be at least 1"),
        ("run --positions positions.txt --out a.txt --depth 0", 2, "--depth must be at least 1"),
        ("run --positions positions.txt --out a.txt --depth 256", 2, "--depth needs a whole number"),
        ("run --positions positions.txt --out a.txt --first 0", 2, "--first must be at least 1"),
        ("run --positions no.txt --out a.txt", 1, "cannot read no.txt"),
        ("run --positions positions.txt --out a.txt --net no.talnet", 1, "cannot read the network no.talnet"),
        ("run --positions positions.txt --out positions.txt", 1, "made in another way"),
    ] {
        let mut command = folder.tal_exam(arguments);
        command.arg("--engine").arg(&judge);
        let complaint = fail(command, exit_code);
        assert!(complaint.contains(clue), "'{arguments}' gave: {complaint}");
        assert_eq!(folder.files(), ["positions.txt"], "'{arguments}'");
    }
    assert_eq!(folder.read("positions.txt"), positions());
    let complaint =
        fail(folder.tal_exam("run --positions positions.txt --out a.txt --engine no-such-engine"), 1);
    assert!(complaint.contains("cannot start the engine 'no-such-engine'"), "{complaint}");
    assert_eq!(folder.files(), ["positions.txt"]);
}

#[test]
fn the_report_says_what_came_out() {
    let folder = folder("report");
    succeed(run(&folder, "results.txt", ""));
    let shown = succeed(folder.tal_exam("report --results results.txt --out new/exam.md"));
    assert!(shown.starts_with("8 positions counted, the grandmaster's move chosen in 25.0%"), "{shown}");
    let page = folder.read("new/exam.md");
    // Counted are the losses -900, 100, -1000 and 0, each of them twice.
    for line in [
        "| Positions answered | 12 |",
        "| Left out because they were decided | 4 |",
        "| **Positions counted** | **8** |",
        "| Tal chose the grandmaster's move | 2 (25.0%) |",
        "| Average loss | -450.0 centipawns |",
        "| Median loss | -450.0 centipawns |",
        "| Tal's move was worse by more than 50 | 2 (25.0%) |",
        "| Tal's move was worse by more than 100 | 0 (0.0%) |",
        "| Tal's move was better by 50 or more | 4 (50.0%) |",
        "| Late: 15 pieces or fewer | 8 | 25.0% | -450.0 |",
    ] {
        assert!(page.contains(&format!("\n{line}")), "'{line}' is missing in:\n{page}");
    }
    assert!(!page.contains("not finished"), "{page}");
    // The two worst cases are the pawn, once with White and once with Black.
    assert!(page.contains("**1. Loss 100.** Position 2, move 22, White to play:"), "{page}");
    assert!(page.contains("**2. Loss 100.** Position 8, move 22, Black to play:"), "{page}");
    assert!(page.contains("- Grandmaster: Qxd5, score -100\n"), "{page}");
    assert!(page.contains("- Grandmaster: Qxd4, score -100\n"), "{page}");
    assert!(page.contains("[see the game](https://lichess.org/broadcast/a/b/c/8)"), "{page}");

    // Nothing is overwritten, and other files are not mistaken for results.
    let complaint = fail(folder.tal_exam("report --results results.txt --out new/exam.md"), 1);
    assert!(complaint.contains("already exists"), "{complaint}");
    let complaint = fail(folder.tal_exam("report --results positions.txt --out b.md"), 1);
    assert!(complaint.contains("not a file of the kind 'tal-exam results"), "{complaint}");
    assert_eq!(folder.files(), ["new", "positions.txt", "results.txt"]);
}
