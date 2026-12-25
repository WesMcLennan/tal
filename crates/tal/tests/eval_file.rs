//! Tests for the UCI option `EvalFile`, which tells Tal to score positions
//! with a neural network from a file.
//!
//! What these tests guard: a match must never quietly run with the wrong
//! evaluation. Either the network is loaded and announced, or the program
//! stops with an error.

mod common;

use std::time::{Duration, Instant};

use common::*;
use tal_core::eval::{Evaluator, PstEval};
use tal_core::nnue::{checksum, feature_index, FILE_BYTES, HIDDEN, LONGEST_FILE_BYTES};
use tal_core::position::Position;
use tal_core::types::{Color, PieceType};

/// An ordinary middlegame position, different for the two sides.
const MIDDLEGAME: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";

fn load(path: &str) -> String {
    format!("setoption name EvalFile value {path}")
}

/// The number in the line that Tal's `eval` command prints.
fn score_in(line: &str) -> i32 {
    let (_, end) = line.rsplit_once("): ").unwrap_or_else(|| panic!("no score in: {line}"));
    end.split(' ').next().unwrap().parse().unwrap()
}

#[test]
fn the_option_is_listed() {
    let run = uci(&["uci", "quit"]);
    let lines: Vec<&str> = run.out.lines().collect();
    let option = lines.iter().position(|line| *line == "option name EvalFile type string default <empty>");
    let end = lines.iter().position(|line| *line == "uciok");
    assert!(option.is_some() && option < end, "{}", run.out);
}

#[test]
fn a_good_network_is_loaded_announced_and_used() {
    let folder = TemporaryFolder::new();
    let position = format!("position fen {MIDDLEGAME}");
    let board = Position::from_fen(MIDDLEGAME).unwrap();
    for (seed, small) in [(1, false), (2, false), (3, false), (1, true), (2, true), (3, true)] {
        let mut net = random_network(seed);
        if small {
            net = net.in_small_form();
        }
        let bytes = net.to_bytes();
        let path = folder.write(&format!("random-{seed}-{small}.talnet"), &bytes);
        let run = uci(&[&load(&path), "isready", &position, "eval", "quit"]);
        assert_eq!(run.code, Some(0), "{}", run.err);

        let announced = format!("info string evaluation: network {path}, checksum {}", checksum_in(&bytes));
        assert!(run.has_line(&announced), "expected: {announced}\ngot: {}", run.out);
        assert!(run.has_line("readyok"));
        let line = run.line("static evaluation");
        assert_eq!(score_in(line), net.evaluate(&board), "{line}");
        assert_ne!(score_in(line), PstEval::new().evaluate(&board), "{line}");
        assert_eq!(run.err, "");
    }
}

#[test]
fn a_network_that_is_slower_than_it_has_to_be_is_announced_as_such() {
    // Tal has a quick way to work out a score that is only safe if no output
    // weight is bigger than 128 in size. One that is bigger makes every single
    // score slower. The scores are right all the same, so without a warning
    // nobody would know why such a network does badly in matches.
    let folder = TemporaryFolder::new();
    for (name, weights, count) in [
        ("fine", vec![128, -128], 0),
        ("one-too-big", vec![129], 1),
        ("three-too-big", vec![-129, i16::MIN, 5, i16::MAX], 3),
    ] {
        let mut net = constant_network();
        for (place, weight) in net.output_weights.iter_mut().flatten().rev().zip(&weights) {
            *place = *weight;
        }
        let path = folder.write(&format!("{name}.talnet"), &net.to_bytes());
        let run = uci(&[&load(&path), "eval", "quit"]);
        assert_eq!(run.code, Some(0), "{}", run.err);
        assert_eq!(score_in(run.line("static evaluation")), 123, "{name}");

        // The line that says which network is in use comes first, as always.
        let lines: Vec<&str> = run.out.lines().collect();
        assert!(lines[0].starts_with(&format!("info string evaluation: network {path}, checksum ")), "{}", run.out);
        let warnings: Vec<&&str> = lines.iter().filter(|line| line.contains("WARNING")).collect();
        if count == 0 {
            assert!(warnings.is_empty(), "{name}: {warnings:?}");
        } else {
            assert_eq!(warnings, [&lines[1]], "{name}");
            assert!(lines[1].starts_with("info string WARNING: this network is slow"), "{}", lines[1]);
            assert!(lines[1].contains(&format!("(it has {count})")), "{}", lines[1]);
        }
    }
}

#[test]
fn the_search_uses_the_network() {
    // This network says "123 for whoever is to move" about every position. So
    // after one move the opponent is 123 up, which makes it -123 for us, and
    // after two moves it is our turn again: +123. No real evaluation does that.
    let folder = TemporaryFolder::new();
    let path = folder.write("constant.talnet", &constant_network().to_bytes());
    let run = uci(&[&load(&path), "position startpos", "go depth 2", "isready"]);
    assert!(run.line("info depth 1 ").contains(" score cp -123 "), "{}", run.out);
    assert!(run.line("info depth 2 ").contains(" score cp 123 "), "{}", run.out);
}

#[test]
fn the_network_stays_in_use_through_everything_a_match_sends() {
    // Loading a network is only half of it. If one of the commands after that put
    // the hand-typed evaluation back, a whole match would be played with it, and
    // the log would still say that the network was loaded.
    //
    // Before every game the referee sends all options again, then `ucinewgame`.
    // Then come positions and searches with a clock. The first network says 123
    // for whoever is to move, the second one 246. After one move it is the
    // opponent's turn, so a search one move deep must say -123 or -246.
    let folder = TemporaryFolder::new();
    let mut other = constant_network();
    other.output_bias *= 2;
    let first = folder.write("first.talnet", &constant_network().to_bytes());
    let second = folder.write("second.talnet", &other.to_bytes());
    let (load_first, load_second) = (load(&first), load(&second));
    let hash = "setoption name Hash value 8";
    let switch = "setoption name UseSee value false";
    let overhead = "setoption name Move Overhead value 5";
    let clock = "go wtime 1000 btime 1000 winc 10 binc 10";
    let black_to_move = "position startpos moves e2e4";
    let run = tal(
        &[
            // One game, options in one order.
            "uci", hash, &load_first, switch, overhead, "ucinewgame", "isready",
            "position startpos", clock, "eval", "position startpos moves e2e4 e7e5", clock, "eval",
            // The next game: the network first and the other options after it.
            &load_first, hash, overhead, switch, "ucinewgame", "isready", black_to_move, clock, "eval",
            // Straight from one network to another.
            &load_second, "ucinewgame", "position startpos", clock, "eval", black_to_move, clock, "eval",
        ],
        "",
    );
    assert_eq!(run.code, Some(0), "{}", run.err);

    let searched: Vec<&str> = run
        .out
        .lines()
        .filter(|line| line.starts_with("info depth 1 "))
        .map(|line| line.split(" score cp ").nth(1).unwrap().split(' ').next().unwrap())
        .collect();
    assert_eq!(searched, ["-123", "-123", "-123", "-246", "-246"], "{}", run.out);

    // `eval` says which evaluation is in use after each search, and its score.
    let evals: Vec<&str> = run.out.lines().filter(|line| line.starts_with("static evaluation")).collect();
    let expected = |path: &str, net: &tal_core::nnue::Network, score: i32| {
        let checksum = checksum_in(&net.to_bytes());
        format!("static evaluation (network {path}, checksum {checksum}): {score} centipawns for the side to move")
    };
    let line1 = expected(&first, &constant_network(), 123);
    let line2 = expected(&second, &other, 246);
    assert_eq!(evals, [&line1, &line1, &line1, &line2, &line2]);
}

#[test]
fn capitals_in_the_name_of_the_option_do_not_matter() {
    let folder = TemporaryFolder::new();
    let path = folder.write("constant.talnet", &constant_network().to_bytes());
    for name in ["evalfile", "EVALFILE", "EvalFile"] {
        let run = uci(&[&format!("setoption name {name} value {path}"), "eval", "quit"]);
        assert_eq!(score_in(run.line("static evaluation")), 123, "{name}");
    }
}

#[test]
fn a_file_that_is_no_good_stops_the_program() {
    let folder = TemporaryFolder::new();
    let good = random_network(5).to_bytes();

    let mut one_byte_changed = good.clone();
    one_byte_changed[5_000] ^= 0x40;

    // Two files whose checksum is right, so only the later checks can object.
    let repaired = |mut bytes: Vec<u8>| {
        let end = bytes.len() - 8;
        let sum = checksum(&bytes[..end]);
        bytes[end..].copy_from_slice(&sum.to_le_bytes());
        bytes
    };
    let mut wrong_shape = good.clone();
    wrong_shape[12] = 64;
    let mut too_large = random_network(5);
    too_large.feature_bias[3] = 32_000;

    let mut twice = good.clone();
    twice.extend_from_slice(&good);

    // The same for the small form of a network file.
    let small = random_network(5).in_small_form().to_bytes();
    let mut small_changed = small.clone();
    small_changed[5_000] ^= 0x40;
    let small_and_more = [&small[..], &[0, 0]].concat();
    // Far more bytes than any network file can have.
    let endless = [b"TALNET02".as_slice(), &vec![0; 2 * LONGEST_FILE_BYTES]].concat();

    std::fs::create_dir(folder.path().join("a-folder")).unwrap();
    let missing = folder.path().join("missing.talnet").to_str().unwrap().to_string();
    let cases = [
        (missing, "No such file"),
        (folder.write("damaged.talnet", &one_byte_changed), "damaged"),
        (folder.write("empty.talnet", b""), "bytes"),
        (folder.write("cut-short.talnet", &good[..FILE_BYTES - 1]), "bytes"),
        (folder.write("one-byte-more.talnet", &twice[..FILE_BYTES + 1]), "bytes"),
        (folder.write("twice.talnet", &twice), "bytes"),
        (folder.write("text.talnet", b"this is not a network"), "bytes"),
        (folder.write("shape.talnet", &repaired(wrong_shape)), "hidden size"),
        (folder.write("large.talnet", &too_large.to_bytes()), "too large"),
        (folder.write("small-damaged.talnet", &small_changed), "damaged"),
        (folder.write("small-cut-short.talnet", &small[..small.len() - 1]), "damaged"),
        (folder.write("small-half.talnet", &small[..50_000]), "bytes"),
        (folder.write("small-and-more.talnet", &small_and_more), "damaged"),
        (folder.write("small-list-cut.talnet", &repaired(small[..small.len() - 2].to_vec())), "the list has"),
        (folder.write("small-large.talnet", &too_large.in_small_form().to_bytes()), "too large"),
        (folder.write("endless.talnet", &endless), "no network file has more than"),
        (folder.path().join("a-folder").to_str().unwrap().to_string(), "directory"),
    ];
    for (path, reason) in cases {
        let run = uci(&[&load(&path), "isready", "position startpos", "go depth 1", "quit"]);
        assert_eq!(run.code, Some(1), "{path} gave:\n{}", run.out);
        // The error is the last thing it says: it does not carry on.
        let last = run.out.lines().last().unwrap_or("");
        assert!(last.starts_with("info string ERROR: "), "{path} gave:\n{}", run.out);
        assert!(last.contains(&path) && last.contains(reason), "{last}");
        assert!(!run.out.contains("readyok") && !run.out.contains("bestmove"), "{}", run.out);
        // People and scripts look at standard error.
        assert!(run.err.contains(&path) && run.err.contains(reason), "{}", run.err);
    }
}

#[test]
fn an_empty_value_goes_back_to_the_hand_typed_evaluation() {
    let folder = TemporaryFolder::new();
    let path = folder.write("constant.talnet", &constant_network().to_bytes());
    let position = format!("position fen {MIDDLEGAME}");
    let hand_typed = PstEval::new().evaluate(&Position::from_fen(MIDDLEGAME).unwrap());
    for back in [
        "setoption name EvalFile value <empty>",
        "setoption name EvalFile value ",
        "setoption name EvalFile value",
        "setoption name EvalFile",
    ] {
        let run = uci(&[&position, &load(&path), "eval", back, "eval", "quit"]);
        assert_eq!(run.code, Some(0), "{}", run.err);
        let scores: Vec<i32> =
            run.out.lines().filter(|line| line.starts_with("static evaluation")).map(score_in).collect();
        assert_eq!(scores, [123, hand_typed], "after '{back}'");
        assert!(run.has_line(&format!("info string evaluation: {HAND_TYPED}")), "{}", run.out);
    }
}

#[test]
fn a_path_may_contain_spaces() {
    let folder = TemporaryFolder::new();
    let bytes = constant_network().to_bytes();
    // Two spaces in a row, and the word that ends the name of an option.
    let path = folder.write("two  spaces and one value here/my net.talnet", &bytes);
    let run = uci(&[&load(&path), "eval", "quit"]);
    assert_eq!(run.code, Some(0), "{}", run.err);
    let announced = format!("info string evaluation: network {path}, checksum {}", checksum_in(&bytes));
    assert!(run.has_line(&announced), "{}", run.out);
    assert_eq!(score_in(run.line("static evaluation")), 123);
}

/// What each search printed, one list of lines per search, without the numbers
/// that depend on how fast the computer is.
fn searches(out: &str) -> Vec<Vec<String>> {
    let mut all = Vec::new();
    let mut current = Vec::new();
    for line in out.lines() {
        if line.starts_with("info depth ") {
            let mut kept = Vec::new();
            let mut words = line.split(' ');
            while let Some(word) = words.next() {
                if word == "nps" || word == "time" {
                    words.next();
                } else {
                    kept.push(word);
                }
            }
            current.push(kept.join(" "));
        } else if line.starts_with("bestmove ") {
            current.push(line.to_string());
            all.push(std::mem::take(&mut current));
        }
    }
    all
}

#[test]
fn switching_forgets_everything_remembered_with_the_other_evaluation() {
    // Search a position, switch, and search it again. The second search must
    // go exactly as in a program that has only just been started: the same
    // number of positions, the same scores, the same moves. If anything from
    // before were still in the hash table, it would not.
    let folder = TemporaryFolder::new();
    let load_net = load(&folder.write("material.talnet", &material_network().to_bytes()));
    // The same network, except that it likes its own bishops half as much again.
    let mut other = material_network();
    for sq in 0..64 {
        let bishop = feature_index(Color::White, Color::White, PieceType::Bishop, sq);
        other.feature_weights[bishop] = [15; HIDDEN];
    }
    let load_other = load(&folder.write("other.talnet", &other.to_bytes()));
    let load_nothing = "setoption name EvalFile value <empty>";
    let position = format!("position fen {MIDDLEGAME}");
    let go = "go depth 4";
    // `tal` waits for each search to end when the commands are given on the
    // command line.
    let run = |commands: &[&str]| searches(&tal(commands, "").out);

    let only_hand_typed = run(&[&position, go]);
    let only_net = run(&[&load_net, &position, go]);
    let only_other = run(&[&load_other, &position, go]);
    let net_second = run(&[&position, go, &load_net, go]);
    let net_first = run(&[&load_net, &position, go, load_nothing, go]);

    assert_eq!(net_second, [&only_hand_typed[..], &only_net[..]].concat());
    assert_eq!(net_first, [&only_net[..], &only_hand_typed[..]].concat());

    // Straight from one network to another.
    let one_after_another = run(&[&load_net, &position, go, &load_other, go, &load_net, go]);
    assert_eq!(one_after_another, [&only_net[..], &only_other[..], &only_net[..]].concat());

    // Make sure the comparison can fail: the three evaluations search
    // differently, and a hash table that is still full does make a difference.
    assert_ne!(only_net, only_hand_typed);
    assert_ne!(only_net, only_other);
    assert_ne!(run(&[&position, go, go])[1], only_hand_typed[0]);
}

#[test]
fn switching_during_a_search_ends_the_search_first() {
    let folder = TemporaryFolder::new();
    let path = folder.write("constant.talnet", &constant_network().to_bytes());
    let run = uci(&["position startpos", "go infinite", &load(&path), "eval", "quit"]);
    assert_eq!(run.code, Some(0), "{}", run.err);
    let at = |start: &str| {
        run.out.lines().position(|line| line.starts_with(start)).unwrap_or_else(|| panic!("no '{start}' in {}", run.out))
    };
    assert!(at("bestmove ") < at("info string evaluation: network "), "{}", run.out);
    assert_eq!(score_in(run.line("static evaluation")), 123);

    // The same, but the file is no good.
    let run = uci(&["position startpos", "go infinite", &load("no-such-file.talnet"), "isready"]);
    assert_eq!(run.code, Some(1));
    assert!(run.out.contains("bestmove ") && !run.out.contains("readyok"), "{}", run.out);
}

#[test]
fn a_line_that_makes_no_sense_changes_nothing_but_is_not_ignored_in_silence() {
    // UCI wants an engine to carry on after a line it does not understand.
    let run = uci(&[
        "setoption name EvalFiel value x",
        "setoption EvalFile x",
        "setoption",
        "setoption name UseSee value yes",
        "setoption name Hash value lots",
        "setoption name Threads value 4",
        "bench abc",
        "bench 2 --net some.talnet",
        "nonsense",
        "setoption name Threads value 1",
        "eval",
        "quit",
    ]);
    assert_eq!(run.code, Some(0), "{}", run.err);
    for complaint in [
        "'evalfiel'",
        "'setoption EvalFile x'",
        "'setoption'",
        "'yes'",
        "'lots'",
        "one thread",
        "'abc'",
        "'--net'",
        "'nonsense'",
    ] {
        let found = run.out.lines().any(|line| line.starts_with("info string ") && line.contains(complaint));
        assert!(found, "nothing about {complaint} in:\n{}", run.out);
    }
    // The one good line is not complained about, and no bench was run.
    assert_eq!(run.out.matches("hreads").count(), 1, "{}", run.out);
    assert!(!run.out.contains("total"), "{}", run.out);
    assert!(run.line("static evaluation").contains(HAND_TYPED));
}

#[test]
fn a_number_outside_the_range_of_its_option_is_not_changed_in_silence() {
    // `uci` announces the ranges, but an app that sends the same value to all
    // its engines may go beyond them. The ends of a range belong to it.
    let run = tal(
        &[
            "setoption name Hash value 0",
            "setoption name Hash value 1",
            "setoption name Move Overhead value 5000",
            "setoption name Move Overhead value 1000",
            "setoption name Move Overhead value 0",
        ],
        "",
    );
    assert_eq!(run.code, Some(0), "{}", run.err);
    assert_eq!(
        run.out,
        "info string option 'hash': 0 is not from 1 to 1024, so Tal uses 1\n\
         info string option 'move overhead': 5000 is not from 0 to 1000, so Tal uses 1000\n"
    );

    // It also does what it says. Of 1,500 ms for a move, an overhead of 1,000 ms
    // leaves 500 to think. With 5,000 nothing would be left, and the answer
    // would come at once.
    let started = Instant::now();
    let run = tal(&["setoption name Move Overhead value 5000", "go movetime 1500"], "");
    let took = started.elapsed();
    assert!(run.line("bestmove ").len() >= "bestmove e2e4".len(), "{}", run.out);
    assert!(took >= Duration::from_millis(500), "the answer came after {took:?}");
}
