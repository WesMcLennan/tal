//! Test 11 of `docs/phase2-design.md`: sample lines of the Lichess file are
//! kept or dropped for the right reason.
//!
//! Every line here was written by hand, and what must happen to it was worked
//! out by hand from the rules in section 5.3, not by running the code. Each
//! line goes through the same steps as in the `filter-lichess` command.

use tal_core::position::Position;
use tal_data::blocklist::{position_key, BlockList};
use tal_data::filter::finish;
use tal_data::lichess::Reason;
use tal_data::point_of_view::ScoresFrom;
use tal_data::record::Record;
use tal_data::stream::read_stream;

/// Positions searched less deeply than this are dropped in these tests.
const MIN_DEPTH: u8 = 20;

/// The board after 1. e4 is on the block-list in these tests.
const BLOCKED: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";

/// What becomes of one line: the example made from it, or why it is dropped.
fn judge(line: &str, scores_from: ScoresFrom) -> Result<Record, Reason> {
    let list = BlockList::from_keys(vec![position_key(&Position::from_fen(BLOCKED).unwrap()).unwrap()]);
    let mut kept = None;
    let reading = read_stream(format!("{line}\n").as_bytes(), None, None, |candidate| {
        match finish(&candidate, MIN_DEPTH, scores_from, &list)? {
            Ok(record) => {
                kept = Some(record);
                Ok(None)
            }
            Err(reason) => Ok(Some(reason)),
        }
    })
    .unwrap();
    assert_eq!(reading.lines, 1);
    let dropped: Vec<Reason> = Reason::ALL.into_iter().filter(|r| reading.dropped(*r) > 0).collect();
    match (kept, dropped.as_slice()) {
        (Some(record), []) => Ok(record),
        (None, [reason]) => Err(*reason),
        other => panic!("counted twice or not at all: {other:?}"),
    }
}

/// A line with a single analysis, 36 deep.
fn simple(fen: &str, score: &str, moves: &str) -> String {
    format!(r#"{{"fen":"{fen}","evals":[{{"pvs":[{{{score},"line":"{moves}"}}],"knodes":206765,"depth":36}}]}}"#)
}

/// Checks that a line is kept, with this score when the file is written from
/// White's point of view, and this one when it is written from the mover's.
#[track_caller]
fn kept(what: &str, line: &str, from_white: i16, from_mover: i16) {
    for (scores_from, score) in [(ScoresFrom::White, from_white), (ScoresFrom::Mover, from_mover)] {
        match judge(line, scores_from) {
            Ok(record) => assert_eq!(record.score, score, "{what}, scores from {scores_from:?}"),
            Err(reason) => panic!("{what}: dropped, {}", reason.label()),
        }
    }
}

/// Checks that a line is dropped for this reason, whoever's point of view the
/// scores are from.
#[track_caller]
fn dropped(what: &str, line: &str, reason: Reason) {
    for scores_from in [ScoresFrom::White, ScoresFrom::Mover] {
        assert_eq!(judge(line, scores_from).err(), Some(reason), "{what}, scores from {scores_from:?}");
    }
}

const WHITE_TO_MOVE: &str = "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq -";
const BLACK_TO_MOVE: &str = "r1bqkbnr/pppp1ppp/2n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R b KQkq -";

#[test]
fn ordinary_positions_are_kept_with_the_movers_score() {
    kept("White to move", &simple(WHITE_TO_MOVE, "\"cp\":35", "f1b5 a7a6"), 35, 35);
    // Good for White is bad for Black, who is to move here.
    kept("Black to move", &simple(BLACK_TO_MOVE, "\"cp\":35", "a7a6 b5a4"), -35, 35);
    kept("Black to move, below zero", &simple(BLACK_TO_MOVE, "\"cp\":-120", "a7a6"), 120, -120);
    kept("exactly level", &simple(BLACK_TO_MOVE, "\"cp\":0", "a7a6"), 0, 0);
}

#[test]
fn an_example_is_packed_byte_for_byte_as_documented() {
    // White: king e1 (square 4), pawn e2 (12). Black: king e8 (60), to move.
    // White is 57 better, so Black's score is -57, which is C7 FF in bytes.
    let record = judge(&simple("4k3/8/8/8/8/8/4P3/4K3 b - -", "\"cp\":57", "e8d7"), ScoresFrom::White).unwrap();
    let mut expected = [0u8; 32];
    expected[0..8].copy_from_slice(&[0x10, 0x10, 0, 0, 0, 0, 0, 0x10]); // occupied squares
    expected[8] = 0x05; // white king 5, white pawn 0
    expected[9] = 0x0D; // black king 5 + 8
    expected[24..26].copy_from_slice(&[0xC7, 0xFF]);
    expected[26] = 255; // result unknown
    expected[27] = 1; // Black to move
    expected[28..30].copy_from_slice(&[0, 0]); // move number unknown
    expected[30] = 36; // depth
    expected[31] = 1; // from the Lichess file
    assert_eq!(record.to_bytes(), expected);
}

#[test]
fn the_deepest_analysis_is_used() {
    let analysis = |depth: u32, knodes: u32, score: &str| {
        format!(r#"{{"pvs":[{{{score},"line":"a7a6"}}],"knodes":{knodes},"depth":{depth}}}"#)
    };
    let line = |evals: &[String]| format!(r#"{{"fen":"{BLACK_TO_MOVE}","evals":[{}]}}"#, evals.join(","));
    let shallow = analysis(30, 900_000, "\"cp\":1");
    let deep = analysis(41, 5_000, "\"cp\":2");
    let deep_with_more_nodes = analysis(41, 5_001, "\"cp\":3");
    let shallow_mate = analysis(12, 1_000_000, "\"mate\":4");
    let deep_mate = analysis(50, 1, "\"mate\":4");

    kept("deepest last", &line(&[shallow.clone(), deep.clone()]), -2, 2);
    kept("deepest first", &line(&[deep.clone(), shallow.clone()]), -2, 2);
    kept("a tie", &line(&[deep.clone(), deep_with_more_nodes.clone(), shallow.clone()]), -3, 3);
    kept("a tie, turned round", &line(&[deep_with_more_nodes, shallow_mate.clone(), deep.clone()]), -3, 3);
    // A mate counts only if it is what the deepest analysis found.
    kept("a shallow mate", &line(&[shallow_mate, deep.clone()]), -2, 2);
    dropped("a deep mate", &line(&[deep, deep_mate]), Reason::Mate);
    // The cut-off looks at the greatest depth, not at the first one.
    let too_shallow = analysis(19, 1, "\"cp\":5");
    kept("one deep enough", &line(&[too_shallow.clone(), shallow]), -1, 1);
    dropped("none deep enough", &line(&[too_shallow.clone(), too_shallow]), Reason::TooShallow);
}

#[test]
fn only_the_first_line_of_play_matters() {
    let line = |pvs: &str| {
        format!(r#"{{"fen":"{BLACK_TO_MOVE}","evals":[{{"pvs":[{pvs}],"knodes":10,"depth":30}}]}}"#)
    };
    let quiet = r#"{"cp":10,"line":"a7a6 b5c6 d7c6"}"#;
    let other = r#"{"cp":11,"line":"g8f6"}"#;
    let mate = r#"{"mate":2,"line":"d8g5"}"#;
    let illegal = r#"{"cp":-50,"line":"e8e3"}"#;
    // The second MOVE of the first line captures. That does not matter.
    kept("quiet first", &line(&format!("{quiet},{other},{mate},{illegal}")), -10, 10);
    dropped("mate first", &line(&format!("{mate},{quiet}")), Reason::Mate);
    dropped("illegal first", &line(&format!("{illegal},{quiet}")), Reason::UnknownFirstMove);
}

#[test]
fn mates_and_huge_scores_are_dropped() {
    dropped("White mates", &simple(BLACK_TO_MOVE, "\"mate\":3", "a7a6"), Reason::Mate);
    dropped("Black mates", &simple(BLACK_TO_MOVE, "\"mate\":-3", "a7a6"), Reason::Mate);
    kept("at the limit", &simple(BLACK_TO_MOVE, "\"cp\":2000", "a7a6"), -2000, 2000);
    kept("at the lower limit", &simple(BLACK_TO_MOVE, "\"cp\":-2000", "a7a6"), 2000, -2000);
    dropped("above it", &simple(BLACK_TO_MOVE, "\"cp\":2001", "a7a6"), Reason::TooOneSided);
    dropped("below it", &simple(BLACK_TO_MOVE, "\"cp\":-2001", "a7a6"), Reason::TooOneSided);
    dropped("far above", &simple(BLACK_TO_MOVE, "\"cp\":9223372036854775807", "a7a6"), Reason::TooOneSided);
}

#[test]
fn positions_in_check_are_dropped() {
    // The bishop on b5 gives check. Blocking with the c-pawn is quiet.
    let fen = "rnbqkbnr/ppp2ppp/3p4/1B2p3/4P3/8/PPPP1PPP/RNBQK1NR b KQkq -";
    dropped("in check", &simple(fen, "\"cp\":30", "c7c6 b5a4"), Reason::InCheck);
}

#[test]
fn captures_and_promotions_are_dropped() {
    let quiet_or_not = Reason::CaptureOrPromotion;
    dropped("a capture", &simple(WHITE_TO_MOVE, "\"cp\":-80", "f3e5 c6e5"), quiet_or_not);
    let ready = "1n2k3/P7/8/8/8/8/8/4K3 w - -";
    dropped("a promotion", &simple(ready, "\"cp\":900", "a7a8q"), quiet_or_not);
    dropped("a promotion to a knight", &simple(ready, "\"cp\":900", "a7a8n"), quiet_or_not);
    dropped("a capturing promotion", &simple(ready, "\"cp\":900", "a7b8q"), quiet_or_not);
    kept("the same position with a quiet move", &simple(ready, "\"cp\":900", "e1e2"), 900, 900);

    // En passant captures although nothing stands on the square moved to.
    dropped("en passant, White", &simple("4k3/8/8/3pP3/8/8/8/4K3 w - d6", "\"cp\":150", "e5d6"), quiet_or_not);
    dropped("en passant, Black", &simple("4k3/8/8/8/3pP3/8/8/4K3 b - e3", "\"cp\":-150", "d4e3"), quiet_or_not);
    // A king that takes the other side's rook captures. It is not castling.
    // (Diagonally: a rook next to the king on its own rank would give check.)
    dropped("king takes rook", &simple("4k3/8/8/8/8/8/5r2/4K3 w - -", "\"cp\":0", "e1f2"), quiet_or_not);
}

#[test]
fn castling_is_kept_although_it_looks_like_a_capture() {
    let kingside = "r1bqk2r/pppp1ppp/2n2n2/2b1p3/2B1P3/3P1N2/PPP2PPP/RNBQK2R";
    let queenside = "r3kbnr/pppqpppp/2n5/3p1b2/3P1B2/2N5/PPPQPPPP/R3KBNR";
    kept("White, king-side", &simple(&format!("{kingside} w KQkq -"), "\"cp\":20", "e1h1 e8h8"), 20, 20);
    kept("Black, king-side", &simple(&format!("{kingside} b KQkq -"), "\"cp\":20", "e8h8"), -20, 20);
    kept("White, queen-side", &simple(&format!("{queenside} w KQkq -"), "\"cp\":15", "e1a1"), 15, 15);
    kept("Black, queen-side", &simple(&format!("{queenside} b KQkq -"), "\"cp\":15", "e8a8 e1a1"), -15, 15);
    // Written the other way (king two squares to the side) it is the same.
    kept("the other spelling", &simple(&format!("{kingside} w KQkq -"), "\"cp\":20", "e1g1"), 20, 20);
    // Without the right to castle, or with a piece in between, it is illegal.
    let unknown = Reason::UnknownFirstMove;
    dropped("no right left", &simple(&format!("{kingside} w Qkq -"), "\"cp\":20", "e1h1"), unknown);
    dropped("bishop in the way", &simple(WHITE_TO_MOVE, "\"cp\":20", "e1h1"), unknown);
}

#[test]
fn a_first_move_that_makes_no_sense_has_its_own_reason() {
    let unknown = Reason::UnknownFirstMove;
    for moves in ["", " ", "f1b6", "e8e7", "a3a4", "f1b5q", "Bb5", "0000", "f1", "f1b5a6"] {
        dropped(moves, &simple(WHITE_TO_MOVE, "\"cp\":35", moves), unknown);
    }
    // The knight is pinned: moving it would leave the king in check.
    dropped("pinned", &simple("4r1k1/8/8/8/8/8/4N3/4K3 w - -", "\"cp\":-90", "e2c3"), unknown);
}

#[test]
fn impossible_positions_are_dropped() {
    let illegal = Reason::IllegalPosition;
    for (what, fen) in [
        ("no black king", "8/8/8/8/8/8/8/4K3 w - -"),
        ("two white kings", "4k3/8/8/8/8/8/8/3KK3 w - -"),
        ("the side that is not to move is in check", "4k3/8/8/8/8/8/4R3/4K3 w - -"),
        ("a pawn on the last rank", "P3k3/8/8/8/8/8/8/4K3 w - -"),
        ("a pawn on the first rank", "4k3/8/8/8/8/8/8/4K2p w - -"),
        ("33 pieces", "rnbqkbnr/pppppppp/8/8/8/7N/PPPPPPPP/RNBQKBNR w KQkq -"),
    ] {
        dropped(what, &simple(fen, "\"cp\":0", "e1e2"), illegal);
    }
}

#[test]
fn lines_that_are_not_what_we_expect_are_unreadable() {
    let good = simple(WHITE_TO_MOVE, "\"cp\":35", "f1b5");
    kept("the good line itself", &good, 35, 35);
    for (what, line) in [
        ("empty", String::new()),
        ("not JSON", "hello".to_string()),
        ("cut off", good[..good.len() - 1].to_string()),
        ("two objects", format!("{good}{good}")),
        ("a comma after it", format!("{good},")),
        ("no analysis", format!(r#"{{"fen":"{WHITE_TO_MOVE}","evals":[]}}"#)),
        ("no score", good.replace("\"cp\":35,", "")),
        ("a decimal score", good.replace(":35,", ":0.35,")),
        ("a FEN with a rank missing", good.replace("/2n5/", "/")),
        ("a FEN without the en passant field", good.replace(" KQkq -", " KQkq")),
    ] {
        assert_ne!(line, good, "test mistake: nothing was changed for '{what}'");
        dropped(what, &line, Reason::Unreadable);
    }
}

#[test]
fn unknown_names_odd_spacing_and_order_make_no_difference() {
    let line = format!(
        "\t{{ \"version\" : {{\"evals\":[], \"fen\":\"no\"}},  \"evals\":[ {{\"depth\" :36, \"by\":[\"}}\",null],\
         \"pvs\": [{{\"line\" :\"a7a6 b5a4\",\"wdl\":[1,2.5e1,-3], \"cp\" : 35 }}, {{}}],\"knodes\":1}} ] ,\
         \"fen\"\t: \"{}\" }} ",
        BLACK_TO_MOVE.replace('/', "\\/")
    );
    kept("an oddly written line", &line, -35, 35);
}

#[test]
fn shallow_and_deep_searches() {
    let at_depth = |depth: u32| simple(WHITE_TO_MOVE, "\"cp\":35", "f1b5").replace("36}", &format!("{depth}}}"));
    dropped("just too shallow", &at_depth(19), Reason::TooShallow);
    kept("just deep enough", &at_depth(20), 35, 35);
    // One byte cannot hold more than 255, which then stands for "or more".
    for (depth, stored) in [(20, 20), (254, 254), (255, 255), (256, 255), (1000, 255)] {
        assert_eq!(judge(&at_depth(depth), ScoresFrom::White).unwrap().depth, stored);
    }
}

#[test]
fn blocked_positions_are_dropped_whatever_else_the_line_says() {
    let board = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR";
    // Castling rights and the en passant square are not part of a position's
    // identity here, because the network cannot see them.
    for rest in ["b KQkq -", "b KQkq e3", "b - -", "b Kq - 5 30"] {
        dropped(rest, &simple(&format!("{board} {rest}"), "\"cp\":30", "e7e5"), Reason::Blocked);
    }
    // The other side to move makes it a different position.
    kept("White to move", &simple(&format!("{board} w KQkq -"), "\"cp\":90", "d2d4"), 90, 90);
}

#[test]
fn a_position_that_breaks_several_rules_counts_under_the_first() {
    // Black is in check here, the first move captures, the search was
    // shallow, and the score is a mate.
    let in_check = "rnbqkbnr/ppp2ppp/3p4/1B2p3/4P3/8/PPPP1PPP/RNBQK1NR b KQkq -";
    let shallow = |fen: &str, score: &str, moves: &str| simple(fen, score, moves).replace(":36}", ":5}");
    dropped("illegal and a mate", &shallow("8/8/8/8/8/8/8/4K3 w - -", "\"mate\":1", "x"), Reason::IllegalPosition);
    dropped("rules 2 to 6", &shallow(in_check, "\"mate\":1", "d8d1"), Reason::Mate);
    dropped("rules 3 to 6", &shallow(in_check, "\"cp\":5000", "d8d1"), Reason::TooOneSided);
    dropped("rules 4 to 6", &shallow(in_check, "\"cp\":50", "d8d1"), Reason::InCheck);
    dropped("rules 5 and 6", &shallow(WHITE_TO_MOVE, "\"cp\":50", "f3e5"), Reason::CaptureOrPromotion);
    dropped("rules 5 and 6 again", &shallow(WHITE_TO_MOVE, "\"cp\":50", "f3e6"), Reason::UnknownFirstMove);
    let blocked = BLOCKED.trim_end_matches(" 0 1");
    dropped("rules 6 and 7", &shallow(blocked, "\"cp\":30", "e7e5"), Reason::TooShallow);
}
