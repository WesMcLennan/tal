//! Tests of the command `pick`, with a tiny made-up file of games.

use tal_core::position::{Position, START_FEN};

use crate::common::{block_list, fail, failed, feed, succeed, succeeded, Folder};

/// A made-up game: the knights go out and come back again, as often as it takes.
/// So the position depends only on how many half-moves have been played, and its
/// move counters say how many.
fn moves(half_moves: usize) -> String {
    let mut text = String::new();
    for half_move in 0..half_moves {
        if half_move % 2 == 0 {
            text.push_str(&format!("{}. ", half_move / 2 + 1));
        }
        text.push_str(["Nf3", "Nf6", "Ng1", "Ng8"][half_move % 4]);
        text.push_str(" { [%clk 0:10:00] } ");
    }
    text
}

/// The board after so many half-moves of such a game.
fn board(half_moves: usize) -> &'static str {
    [
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -",
        "rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R b KQkq -",
        "rnbqkb1r/pppppppp/5n2/8/8/5N2/PPPPPPPP/RNBQKB1R w KQkq -",
        "rnbqkb1r/pppppppp/5n2/8/8/8/PPPPPPPP/RNBQKBNR b KQkq -",
    ][half_moves % 4]
}

/// Seven games as they are found in the files of Lichess. Only the second and
/// the last fit all the rules.
fn seven_games() -> String {
    let fen = "[FEN \"bnrkrqnb/pppppppp/8/8/8/8/PPPPPPPP/BNRKRQNB w CEce - 0 1\"]\n";
    let gms = "[WhiteTitle \"GM\"]\n[BlackTitle \"GM\"]\n";
    [
        format!("[Event \"Town \\\"Cup\\\"\"]\n[Result \"1-0\"]\n[WhiteTitle \"GM\"]\n[BlackTitle \"IM\"]\n\n{}1-0", moves(80)),
        format!(
            "[Event \"Round 3: Petrova - Bērziņš\"]\n[BroadcastName \"Masters | A\"]\n\
             [Site \"Rīga, Latvia\"]\n[Date \"2026.11.03\"]\n[Round \"3.1\"]\n\
             [White \"Petrova, Anna\"]\n[Black \"Bērziņš, Jānis\"]\n[Result \"1/2-1/2\"]\n[WhiteElo \"2650\"]\n\
             [WhiteTitle \"GM\"]\n[BlackElo \"2701\"]\n[BlackTitle \"GM\"]\n[TimeControl \"90+30\"]\n\
             [Variant \"Standard\"]\n[GameURL \"https://lichess.org/broadcast/masters/round-3/x/y\"]\n\n{}1/2-1/2",
            moves(80)
        ),
        format!("[Event \"Chess960\"]\n{gms}[Variant \"Chess960\"]\n{fen}{fen}\n{}*", moves(80)),
        // Nobody came. Somebody typed a result that does not exist.
        format!("[Event \"Open\"]\n[Result \"--+\"]\n{gms}\n --+"),
        format!("[Event \"Quick draw\"]\n{gms}\n{}1/2-1/2", moves(59)),
        format!("[Event \"Never played\"]\n{gms}\n*"),
        format!("[Event \"Final\"]\n{gms}\n{}0-1", moves(200)),
    ]
    .map(|game| game + "\n\n\n")
    .concat()
}

/// A folder with the seven games and an almost empty block-list in it.
fn folder(name: &str) -> Folder {
    let folder = Folder::new(name);
    folder.write("games.pgn", seven_games());
    folder.write("list.bin", block_list(&["4k3/8/8/8/8/8/8/4K3 w - - 0 1"]));
    folder
}

const PICK: &str = "pick --blocklist list.bin --games";

#[test]
fn one_position_is_taken_from_every_game_that_fits() {
    let folder = folder("pick-seven");
    let shown = succeed(folder.tal_exam(&format!("{PICK} games.pgn --seed 1 --out positions.txt")));
    assert_eq!(
        shown,
        "\
Games read                                                     7
  skipped: damaged text                                        1
  skipped: not ordinary chess from the normal start            1
  skipped: not between two grandmasters                        1
  skipped: shorter than 30 full moves                          2
  skipped: illegal moves or contradictory tags                 0
  skipped: same moves as an earlier game                       0
  skipped: position on the block-list of test openings         0
  kept, one position from each                                 2
Written to positions.txt
"
    );

    let rows = folder.rows("positions.txt");
    assert_eq!(rows.len(), 2);
    for (row, half_moves) in rows.iter().zip([80, 200]) {
        let position = Position::from_fen(&row[1]).unwrap();
        let before = 2 * (usize::from(position.fullmove_number()) - 1) + position.side_to_move().idx();
        assert!((20..=half_moves - 10).contains(&before), "after {before} half-moves");
        assert!(row[1].starts_with(board(before)), "{row:?}");
        assert_eq!(row[2], ["g1f3", "g8f6", "f3g1", "f6g8"][before % 4]);
    }
    assert_eq!(rows[0][0], "1");
    assert_eq!(
        rows[0][3..].join("\t"),
        "Masters | A\t3.1\tPetrova, Anna\t2650\tBērziņš, Jānis\t2701\t2026.11.03\t90+30\tRīga, Latvia\t\
         https://lichess.org/broadcast/masters/round-3/x/y"
    );
    // Where a game says nothing, there is a question mark.
    assert_eq!(rows[1][0], "2");
    assert_eq!(rows[1][3..], ["Final", "?", "?", "?", "?", "?", "?", "?", "?", "?"]);
}

#[test]
fn the_same_seed_gives_the_same_file() {
    let folder = folder("pick-seed");
    succeed(folder.tal_exam(&format!("{PICK} games.pgn --seed 1 --out a.txt")));
    // Piped in, as with a file that is being unpacked on the way.
    succeeded(feed(folder.tal_exam(&format!("{PICK} - --seed 1 --out new/b.txt")), seven_games().as_bytes()));
    assert_eq!(folder.read("a.txt"), folder.read("new/b.txt"));
    succeed(folder.tal_exam(&format!("{PICK} games.pgn --seed 2 --out c.txt")));
    assert_ne!(folder.rows("a.txt"), folder.rows("c.txt"));

    // If this ever changes, the same seed gives another exam, and results from
    // before and after must not be compared. (The numbers were worked out a second
    // time with a short Python program.)
    let half_moves = |file| {
        let fens = folder.rows(file).into_iter().map(|row| Position::from_fen(&row[1]).unwrap());
        fens.map(|pos| 2 * (pos.fullmove_number() - 1) + pos.side_to_move().idx() as u16)
            .collect::<Vec<u16>>()
    };
    assert_eq!(half_moves("a.txt"), [46, 101]);
    assert_eq!(half_moves("c.txt"), [67, 133]);
}

#[test]
fn test_openings_are_skipped() {
    let folder = folder("pick-blocked");
    // The knights know only four boards. With all of them on the list, no
    // position is left.
    let all: Vec<String> = (0..4).map(|n| format!("{} 0 1", board(n))).collect();
    let mirror_of_the_start = START_FEN.replace(" w ", " b ");
    let mut fens: Vec<&str> = all.iter().map(String::as_str).collect();
    fens.push(&mirror_of_the_start);
    folder.write("list.bin", block_list(&fens));
    let complaint = fail(folder.tal_exam(&format!("{PICK} games.pgn --seed 1 --out positions.txt")), 1);
    assert!(complaint.contains("no position was picked"), "{complaint}");
    assert!(
        complaint.contains("skipped: position on the block-list of test openings         2\n"),
        "{complaint}"
    );
    assert_eq!(folder.files(), ["games.pgn", "list.bin"]);

    // A list that holds a position but not its mirror image comes from an old
    // version of 'tal-data blocklist'. The strict loader notices.
    folder.write("list.bin", block_list(&[START_FEN]));
    let complaint = fail(folder.tal_exam(&format!("{PICK} games.pgn --seed 1 --out positions.txt")), 1);
    assert!(complaint.contains("lacks the mirror images"), "{complaint}");
}

#[test]
fn mistakes_stop_it_before_anything_is_written() {
    let folder = folder("pick-mistakes");
    for (arguments, exit_code, clue) in [
        ("pick --games games.pgn --out a.txt --blocklist list.bin", 2, "--seed is required"),
        ("pick --games games.pgn --seed 1 --blocklist list.bin", 2, "--out is required"),
        ("pick --seed 1 --out a.txt --blocklist list.bin", 2, "--games is required"),
        ("pick games.pgn --games games.pgn --seed 1 --out a.txt", 2, "'games.pgn' is not expected here"),
        ("pick --games games.pgn --seed one --out a.txt", 2, "--seed needs a whole number"),
        ("pick --games games.pgn --seeds 1 --out a.txt", 2, "unknown option --seeds"),
        // There is no data/blocklist.bin here.
        ("pick --games games.pgn --seed 1 --out a.txt", 1, "data/blocklist.bin"),
        ("pick --games no.pgn --seed 1 --out a.txt --blocklist list.bin", 1, "cannot open no.pgn"),
        ("pick --games list.bin --seed 1 --out a.txt --blocklist list.bin", 1, "damaged"),
        ("pick --games games.pgn --seed 1 --out games.pgn --blocklist list.bin", 1, "already exists"),
        ("grade", 2, "there is no command 'grade'"),
        ("", 2, "no command given"),
    ] {
        let complaint = fail(folder.tal_exam(arguments), exit_code);
        assert!(complaint.contains(clue), "'{arguments}' gave: {complaint}");
        assert_eq!(folder.files(), ["games.pgn", "list.bin"], "'{arguments}'");
    }
    assert_eq!(folder.read("games.pgn"), seven_games());

    // The download was cut short in the middle of the last game.
    let input = seven_games();
    let command = folder.tal_exam(&format!("{PICK} - --seed 1 --out a.txt"));
    let complaint = failed(feed(command, &input.as_bytes()[..input.len() - 100]), 1);
    assert!(complaint.contains("cut short"), "{complaint}");
    assert_eq!(folder.files(), ["games.pgn", "list.bin"]);
}

#[test]
fn help_can_be_asked_for() {
    let folder = Folder::new("help");
    let all = succeed(folder.tal_exam("--help"));
    for command in ["pick", "run", "report"] {
        let one = succeed(folder.tal_exam(&format!("{command} --help")));
        assert!(one.starts_with(&format!("tal-exam {command} ")) && all.contains(&one), "{one}");
    }
}
