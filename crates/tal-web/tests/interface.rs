//! Tests of the functions a web page calls.
//!
//! No browser is needed: the same functions are called here from Rust, in the
//! same way as the page's JavaScript calls them. Bytes go in through
//! `tal_input`, answers in words come back through `tal_output`, and nothing
//! else in the crate is touched. So these tests cover everything between the
//! page and the engine, apart from the page itself. That is tested in `page.rs`.
//!
//! Every test runs in a thread of its own, and so has a Tal of its own.

use std::path::Path;

use tal_core::eval::AnyEval;
use tal_core::game::{Game, GameStatus};
use tal_core::net_eval::NetEval;
use tal_core::nnue::Network;
use tal_core::position::{Position, START_FEN};
use tal_core::search::{Features, Limits, Score, SearchControl, Searcher};
use tal_core::types::Color;
use tal_web::*;

const KIWIPETE: &str = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";

/// Openings, middlegames and endgames, with either side to move.
const POSITIONS: [&str; 8] = [
    START_FEN,
    KIWIPETE,
    "r1bqkbnr/pppp1ppp/2n5/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3",
    "r2q1rk1/pp2bppp/2n1bn2/2pp4/3P4/2N1PN2/PPQ1BPPP/R1B2RK1 w - - 0 10",
    "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 b - - 0 1",
    "8/5pk1/6p1/8/3n4/6P1/3B1PK1/8 w - - 0 1",
    "4k3/8/8/8/8/8/3q4/4K2R w K - 0 1",
];

// ---- What the page's JavaScript does ----

fn send(bytes: &[u8]) -> usize {
    let place = tal_input(bytes.len());
    // SAFETY: `tal_input` has just made room for this many bytes at `place`.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), place, bytes.len()) };
    bytes.len()
}

fn answer() -> String {
    // SAFETY: that is where the text is and how long it is, until the next call.
    let bytes = unsafe { std::slice::from_raw_parts(tal_output(), tal_output_length()) };
    String::from_utf8(bytes.to_vec()).expect("answers are readable text")
}

fn set_position(fen: &str) {
    assert_eq!(tal_set_position(send(fen.as_bytes())), 1, "{fen}: {}", answer());
}

fn position() -> String {
    tal_position();
    answer()
}

fn legal_moves() -> Vec<String> {
    let count = tal_legal_moves();
    let moves: Vec<String> = answer().split_whitespace().map(String::from).collect();
    assert_eq!(moves.len(), count as usize);
    moves
}

/// Plays a move and returns it as chess players write it.
fn play(uci: &str) -> String {
    assert_eq!(tal_play(send(uci.as_bytes())), 1, "{}", answer());
    answer()
}

fn play_all(moves: &str) {
    for uci in moves.split_whitespace() {
        play(uci);
    }
}

fn load_network(bytes: &[u8]) -> i32 {
    tal_load_network(send(bytes))
}

/// The network that the page is built with, as it is kept in `nets/`.
fn big_network_file() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nets/tal-r1-a1.talnet");
    std::fs::read(&path).unwrap_or_else(|problem| panic!("{}: {problem}", path.display()))
}

/// The same network in the small form, which is what `scripts/build-web.sh` puts
/// into the page.
fn network_file() -> Vec<u8> {
    Network::from_bytes(&big_network_file()).unwrap().in_small_form().to_bytes()
}

/// An answer such as `e2e4 cp 35 depth 12 positions 1000000`, taken apart.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    uci: String,
    score: Score,
    depth: u32,
    positions: u64,
}

fn read_found(text: &str) -> Found {
    let words: Vec<&str> = text.split(' ').collect();
    let [uci, kind, score, "depth", depth, "positions", positions] = words[..] else {
        panic!("an answer of another shape: {text}")
    };
    Found {
        uci: uci.to_string(),
        score: read_score(kind, score),
        depth: depth.parse().unwrap(),
        positions: positions.parse().unwrap(),
    }
}

fn read_score(kind: &str, number: &str) -> Score {
    let number: i32 = number.parse().unwrap();
    match kind {
        "cp" => Score::Centipawns(number),
        "mate" => Score::Mate(number),
        _ => panic!("a score of another kind: {kind}"),
    }
}

fn search(positions: u32, depth: u32) -> Found {
    assert_eq!(tal_search(positions, depth), 1, "{}", answer());
    read_found(&answer())
}

fn score_moves(depth: u32) -> Vec<(String, Score)> {
    let count = tal_score_moves(depth);
    let scored: Vec<(String, Score)> = answer()
        .split(", ")
        .map(|part| {
            let words: Vec<&str> = part.split(' ').collect();
            (words[0].to_string(), read_score(words[1], words[2]))
        })
        .collect();
    assert_eq!(scored.len(), count as usize);
    scored
}

/// A score as one number, for finding the best one.
fn as_number(score: Score) -> i32 {
    match score {
        Score::Centipawns(cp) => cp,
        Score::Mate(moves) if moves > 0 => 30_000 - moves,
        Score::Mate(moves) => -30_000 - moves,
    }
}

// ---- The rules ----

/// Counts all sequences of `depth` moves by playing each of them and taking it
/// back ("perft"). The right numbers are published, so if they come out, then
/// listing, playing and taking back moves all work, castling, en passant and
/// promotion included.
fn count_sequences(depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let mut count = 0;
    for uci in legal_moves() {
        play(&uci);
        count += count_sequences(depth - 1);
        assert_eq!(tal_undo(), 1);
    }
    count
}

#[test]
fn perft_from_the_start_depth_4() {
    tal_new_game();
    assert_eq!(count_sequences(4), 197_281);
    assert_eq!(position(), START_FEN, "every move has been taken back");
    assert_eq!(tal_undo(), 0, "nothing is left to take back");
}

#[test]
fn perft_of_kiwipete_depth_3() {
    set_position(KIWIPETE);
    assert_eq!(count_sequences(3), 97_862);
    assert_eq!(position(), KIWIPETE);
}

#[test]
fn turns_checks_and_moves_in_chess_notation() {
    tal_new_game();
    assert_eq!((tal_turn(), tal_in_check(), tal_state()), (0, 0, 0));
    assert_eq!(play("e2e4"), "e4");
    assert_eq!(tal_turn(), 1);
    assert_eq!(play("f7f6"), "f6");
    assert_eq!(play("d1h5"), "Qh5+");
    assert_eq!((tal_turn(), tal_in_check(), tal_state()), (1, 1, 0));
    assert_eq!(legal_moves(), ["g7g6"], "the only way out of this check");
}

#[test]
fn moves_that_are_not_legal_are_refused_and_change_nothing() {
    tal_new_game();
    play("e2e4");
    let before = position();
    for text in ["e4e5", "e7e4", "e7e5q", "", "hello", "E7E5", "e7 e5", "\u{265e}"] {
        assert_eq!(tal_play(send(text.as_bytes())), 0, "'{text}' was played");
        assert!(answer().contains("not a legal move"), "{}", answer());
        assert_eq!(position(), before);
    }
    // Bytes that are not text at all, and more bytes than there are.
    assert_eq!(tal_play(send(&[0xff, 0xfe])), 0);
    assert_eq!(tal_play(send(b"e7e5") + 1), 0);
    assert_eq!(position(), before);
}

#[test]
fn a_pawn_can_become_any_of_four_pieces() {
    for (letter, piece) in [('q', 'Q'), ('r', 'R'), ('b', 'B'), ('n', 'N')] {
        set_position("8/P7/8/7k/8/8/8/4K3 w - - 0 1");
        let uci = format!("a7a8{letter}");
        assert!(legal_moves().contains(&uci));
        assert_eq!(play(&uci), format!("a8={piece}"));
        assert!(position().starts_with(piece), "{}", position());
    }
}

#[test]
fn positions_that_make_no_sense_are_refused_and_change_nothing() {
    tal_new_game();
    play("d2d4");
    let before = position();
    for fen in ["", "hello", "8/8/8/8/8/8/8/8 w - - 0 1", "4k3/8/8/8/8/8/4R3/4K3 w - - 0 1"] {
        assert_eq!(tal_set_position(send(fen.as_bytes())), 0, "'{fen}' was accepted");
        assert!(!answer().is_empty(), "no reason was given for '{fen}'");
        assert_eq!(position(), before);
    }
    // The game goes on where it was, so its move can still be taken back.
    assert_eq!(tal_undo(), 1);
    assert_eq!(position(), START_FEN);
}

#[test]
fn checkmate() {
    tal_new_game();
    play_all("f2f3 e7e5 g2g4");
    assert_eq!(play("d8h4"), "Qh4#");
    assert_eq!((tal_state(), tal_turn(), tal_in_check()), (1, 0, 1));
    assert!(legal_moves().is_empty());
}

#[test]
fn draw_by_stalemate() {
    set_position("7k/8/6K1/8/8/8/8/5Q2 w - - 0 1");
    assert_eq!(tal_state(), 0);
    play("f1f7");
    assert_eq!((tal_state(), tal_in_check()), (2, 0));
    assert!(legal_moves().is_empty());
}

#[test]
fn draw_by_the_same_position_three_times() {
    tal_new_game();
    let there_and_back = "g1f3 g8f6 f3g1 f6g8";
    play_all(there_and_back);
    assert_eq!(tal_state(), 0, "only twice so far");
    play_all(there_and_back);
    assert_eq!(tal_state(), 3);
    // Taking a move back also takes back that the position occurred.
    assert_eq!(tal_undo(), 1);
    assert_eq!(tal_state(), 0);
    play("f6g8");
    assert_eq!(tal_state(), 3);
}

#[test]
fn draw_by_fifty_moves() {
    set_position("4k3/8/8/8/8/8/8/R3K3 w - - 99 80");
    assert_eq!(tal_state(), 0);
    play("a1a2");
    assert_eq!(tal_state(), 4);
}

#[test]
fn draw_because_nobody_can_give_checkmate() {
    set_position("4k3/8/8/8/8/8/4p3/4KN2 w - - 0 1");
    assert_eq!(tal_state(), 0);
    play("e1e2");
    assert_eq!(tal_state(), 5);
}

#[test]
fn a_finished_game_has_no_best_move() {
    for (fen, state) in [
        ("6k1/5ppp/8/8/8/8/5PPP/3r2K1 w - - 0 1", 1),
        ("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", 2),
        ("4k3/8/8/8/8/8/8/R3K3 w - - 100 80", 4),
        ("4k3/8/8/8/8/8/8/4K3 w - - 0 1", 5),
    ] {
        set_position(fen);
        assert_eq!(tal_state(), state, "{fen}");
        assert_eq!(tal_search(10_000, 0), 0);
        assert!(answer().contains("game is over"), "{}", answer());
        assert_eq!(tal_score_moves(2), 0);
        for level in 0..tal_level_count() {
            assert_eq!(tal_level_move(level as usize, 10_000, 1), 0);
        }
    }
}

// ---- Tal's judgement ----

#[test]
fn a_network_gives_the_scores_that_tal_core_works_out() {
    let file = network_file();
    // What is right comes from the big file: both forms must give its scores.
    let network = Network::from_bytes(&big_network_file()).unwrap();
    let hand_typed: Vec<i32> = POSITIONS.iter().map(|fen| {
        set_position(fen);
        tal_evaluate()
    }).collect();

    assert_eq!(load_network(&file), 1, "{}", answer());
    assert_eq!(answer(), "neural network");
    let scores: Vec<i32> = POSITIONS.iter().map(|fen| {
        set_position(fen);
        // `Network::evaluate` is the slow and simple way that defines what is right.
        assert_eq!(tal_evaluate(), network.evaluate(&Position::from_fen(fen).unwrap()), "{fen}");
        tal_evaluate()
    }).collect();
    assert_ne!(scores, hand_typed, "the network is really in use");

    // The same along a game, where the network updates its totals move by move.
    tal_new_game();
    for uci in "e2e4 e7e5 g1f3 b8c6 f1b5 a7a6 b5c6 d7c6 e1g1 d8d4 f3d4 e5d4".split_whitespace() {
        play(uci);
        assert_eq!(tal_evaluate(), network.evaluate(&Position::from_fen(&position()).unwrap()));
    }

    tal_use_hand_typed();
    for (fen, expected) in POSITIONS.iter().zip(hand_typed) {
        set_position(fen);
        assert_eq!(tal_evaluate(), expected, "{fen}");
    }
}

#[test]
fn a_damaged_network_is_refused_and_the_one_in_use_stays() {
    let file = network_file();
    assert_eq!(load_network(&file), 1);
    set_position(KIWIPETE);
    let score = tal_evaluate();

    let mut damaged = file.clone();
    damaged[5_000] ^= 1;
    assert_eq!(load_network(&damaged), 0);
    assert!(answer().contains("damaged"), "{}", answer());
    assert_eq!(load_network(&file[..file.len() - 1]), 0);
    assert_eq!(load_network(&big_network_file()[..file.len()]), 0);
    assert_eq!(load_network(b"not a network"), 0);
    assert_eq!(load_network(b""), 0);

    assert_eq!(tal_evaluate(), score);
}

// ---- Tal's thinking ----

struct NoClock;

impl SearchControl for NoClock {
    fn elapsed_ms(&self) -> u64 {
        0
    }
    fn stop_requested(&self) -> bool {
        false
    }
}

/// The search of `tal-core` itself, for comparison. `past` stands for the
/// earlier positions of the game.
fn search_without_the_interface(
    pos: &Position,
    past: &[u64],
    network: &[u8],
    features: Features,
    limits: Limits,
) -> Found {
    let eval = AnyEval::Net(Box::new(NetEval::new(Network::from_bytes(network).unwrap()).unwrap()));
    let mut searcher = Searcher::new(eval, 4);
    searcher.features = features;
    let result = searcher.search(pos, past, &limits, &NoClock, &mut |_| {});
    Found {
        uci: result.best_move.unwrap().to_uci(),
        score: result.score,
        depth: result.depth,
        positions: result.nodes,
    }
}

#[test]
fn a_search_is_the_search_of_tal_core_with_the_two_proven_techniques() {
    let file = network_file();
    assert_eq!(load_network(&file), 1);
    let proven = Features { null_move: true, late_move_reductions: true, ..Features::default() };
    for fen in POSITIONS {
        // Setting the memory also empties it, so every search starts from nothing.
        tal_set_hash(4);
        set_position(fen);
        let pos = Position::from_fen(fen).unwrap();
        let by_depth = Limits { depth: Some(7), ..Limits::default() };
        assert_eq!(search(u32::MAX, 7), search_without_the_interface(&pos, &[], &file, proven, by_depth), "{fen}");
        tal_set_hash(4);
        let by_budget = Limits { nodes: Some(30_000), ..Limits::default() };
        assert_eq!(search(30_000, 0), search_without_the_interface(&pos, &[], &file, proven, by_budget), "{fen}");
    }
}

#[test]
fn a_search_knows_which_positions_have_occurred_in_the_game() {
    // The rook has gone there and back. A draw by repetition can only be seen
    // coming by a search that is told about the moves played before.
    let file = network_file();
    assert_eq!(load_network(&file), 1);
    let start = "6k1/8/8/8/8/8/8/R5K1 w - - 0 1";
    let there_and_back = "a1a2 g8h8 a2a1 h8g8";
    let mut game = Game::new(Position::from_fen(start).unwrap());
    for uci in there_and_back.split_whitespace() {
        game.play_uci(uci).unwrap();
    }
    let proven = Features { null_move: true, late_move_reductions: true, ..Features::default() };
    let limits = Limits { depth: Some(6), ..Limits::default() };
    let pos = game.position();
    let told = search_without_the_interface(pos, game.past_hashes(), &file, proven, limits);
    let not_told = search_without_the_interface(pos, &[], &file, proven, limits);
    assert_ne!(told, not_told, "this position is no test: the history makes no difference");

    set_position(start);
    play_all(there_and_back);
    tal_set_hash(4);
    assert_eq!(search(u32::MAX, 6), told);
}

#[test]
fn every_technique_can_be_switched() {
    // Each switch must change the number of positions searched, compared with
    // the start, in the way that the same switch in `tal-core` changes it.
    let file = network_file();
    assert_eq!(load_network(&file), 1);
    let proven = Features { null_move: true, late_move_reductions: true, ..Features::default() };
    let switched = [
        Features { quiescence: false, ..proven },
        Features { hash_table: false, ..proven },
        Features { move_ordering: false, ..proven },
        Features { null_move: false, ..proven },
        Features { late_move_reductions: false, ..proven },
        Features { reverse_futility: true, ..proven },
        Features { aspiration: true, ..proven },
        Features { see: true, ..proven },
    ];
    let limits = Limits { depth: Some(6), ..Limits::default() };
    let pos = Position::from_fen(POSITIONS[3]).unwrap();
    set_position(POSITIONS[3]);
    tal_set_hash(4);
    let at_the_start = search(u32::MAX, 6);
    for (number, features) in switched.into_iter().enumerate() {
        let on_at_the_start = number <= 4;
        assert_eq!(tal_set_technique(number as i32, i32::from(!on_at_the_start)), 1);
        tal_set_hash(4);
        let found = search(u32::MAX, 6);
        assert_eq!(found, search_without_the_interface(&pos, &[], &file, features, limits), "{features:?}");
        assert_ne!(found.positions, at_the_start.positions, "switch {number} does nothing");
        assert_eq!(tal_set_technique(number as i32, i32::from(on_at_the_start)), 1);
    }
    assert_eq!(tal_set_technique(8, 1), 0);
    assert_eq!(tal_set_technique(-1, 1), 0);
}

#[test]
fn a_search_keeps_to_its_budget() {
    tal_new_game();
    for budget in [1_000, 50_000, 200_000] {
        assert_eq!(search(budget, 0).positions, u64::from(budget));
    }
    // A budget of nothing still gives a sensible move.
    let least = search(0, 0);
    assert_eq!(least.positions, 1_000);
    assert!(legal_moves().contains(&least.uci));
    // With only one legal move there is nothing to think about for long.
    play_all("e2e4 f7f6 d1h5");
    let only_move = search(5_000_000, 0);
    assert_eq!((only_move.uci.as_str(), only_move.positions), ("g7g6", 20_000));
}

#[test]
fn searching_changes_nothing_on_the_board() {
    tal_new_game();
    play_all("e2e4 e7e5");
    let before = (position(), legal_moves(), tal_state());
    search(20_000, 0);
    score_moves(3);
    tal_level_move(0, 20_000, 7);
    assert_eq!((position(), legal_moves(), tal_state()), before);
    assert_eq!((tal_undo(), tal_undo(), tal_undo()), (1, 1, 0));
}

#[test]
fn the_best_of_all_scores_is_the_score_of_a_plain_search() {
    // Scoring every move exactly and searching for the best one are two ways to
    // the same number, as long as the search uses no technique that skips lines
    // on a guess. This is what ties the weak levels to the real search.
    assert_eq!(load_network(&network_file()), 1);
    for number in [1, 3, 4] {
        assert_eq!(tal_set_technique(number, 0), 1);
    }
    for fen in POSITIONS {
        set_position(fen);
        for depth in 2..=4 {
            let best = score_moves(depth).into_iter().map(|(_, score)| as_number(score)).max().unwrap();
            assert_eq!(best, as_number(search(u32::MAX, depth).score), "depth {depth}, {fen}");
        }
    }
}

// ---- Levels ----

#[test]
fn every_level_has_a_name_and_says_what_it_does() {
    let count = tal_level_count() as usize;
    let names: Vec<String> = (0..count)
        .map(|level| {
            assert_eq!(tal_level_name(level), 1);
            answer()
        })
        .collect();
    assert_eq!(names, ["Beginner", "Easy", "Medium", "Hard", "Full strength"]);
    for level in 0..count {
        assert_eq!(tal_level_in_words(level), 1);
        assert_eq!(answer().contains("Deliberately weakened"), level < 4, "{}", answer());
    }
    assert_eq!(tal_level_name(count), 0);
    assert_eq!(tal_level_move(count, 1_000, 1), 0);
    assert!(answer().contains("no level 5"), "{}", answer());
}

#[test]
fn each_level_gives_away_less_than_the_one_before_it() {
    // Positions from two sample games between the middle levels, as long as
    // neither side is winning. The judge scores every legal move by looking 4
    // half-moves ahead. What a level gives away is the difference between the
    // best move and the one it picks. This is a small version of the measurement
    // described in `levels.rs`.
    assert_eq!(load_network(&network_file()), 1);
    let judge = |fen: &str| -> Vec<(String, i32)> {
        set_position(fen);
        score_moves(4).into_iter().map(|(uci, score)| (uci, as_number(score))).collect()
    };
    let best_of = |scores: &[(String, i32)]| scores.iter().map(|(_, score)| *score).max().unwrap();
    let pick = |level: usize, seed: u32| {
        assert_eq!(tal_level_move(level, 50_000, seed), 1, "{}", answer());
        read_found(&answer()).uci
    };

    let mut positions = Vec::new();
    for game in 0..2 {
        tal_new_game();
        for ply in 0..60 {
            if tal_state() != 0 {
                break;
            }
            play(&pick(1 + (ply as usize + game as usize) % 2, 1_000 * game + ply));
            if ply % 3 == 2 && tal_state() == 0 {
                positions.push(position());
            }
        }
    }
    let judged: Vec<(String, Vec<(String, i32)>)> = positions
        .into_iter()
        .map(|fen| {
            let scores = judge(&fen);
            (fen, scores)
        })
        .filter(|(_, scores)| best_of(scores).abs() < 500)
        .collect();
    assert!(judged.len() >= 10, "only {} positions to judge", judged.len());

    let mut lost_per_move = Vec::new();
    let mut lost_a_piece = Vec::new();
    for (level, tries) in [(0, 40), (1, 40), (2, 20), (3, 2)] {
        let (mut picks, mut lost, mut pieces) = (0, 0, 0);
        for (fen, scores) in &judged {
            set_position(fen);
            for seed in 0..tries {
                let uci = pick(level, seed);
                let (_, score) = scores.iter().find(|(other, _)| *other == uci).unwrap();
                let loss = (best_of(scores) - score).clamp(0, 1_000);
                picks += 1;
                lost += loss;
                pieces += i32::from(loss >= 400);
            }
        }
        lost_per_move.push(lost / picks);
        lost_a_piece.push(100 * pieces / picks);
    }
    let seen = format!("centipawns lost per move {lost_per_move:?}, a piece lost on {lost_a_piece:?} of 100 moves");
    for pair in lost_per_move.windows(2) {
        assert!(pair[0] > pair[1], "{seen}");
    }
    // A casual player must be able to beat the first level.
    assert!(lost_per_move[0] >= 120 && lost_a_piece[0] >= 10, "{seen}");
    // And the last of the weakened ones must still be a real opponent.
    assert!(lost_per_move[3] <= 40, "{seen}");
}

/// Plays a whole game of Tal against itself, one level for White and one for
/// Black. Every move is also played on a board of `tal-core`, outside the
/// interface, and the two must agree all the way to the end.
fn play_a_whole_game(white: usize, black: usize, positions: u32) -> (i32, usize) {
    tal_new_game();
    let mut game = Game::startpos();
    let mut plies = 0;
    while tal_state() == 0 {
        assert!(plies < 1_000, "this game does not end");
        let level = if tal_turn() == 0 { white } else { black };
        assert_eq!(tal_level_move(level, positions, plies as u32), 1, "{}", answer());
        let uci = read_found(&answer()).uci;
        assert!(legal_moves().contains(&uci), "{uci} is not legal in {}", position());
        play(&uci);
        game.play_uci(&uci).unwrap();
        assert_eq!(position(), game.position().to_fen());
        plies += 1;
    }
    let state = match game.status() {
        GameStatus::Ongoing => 0,
        GameStatus::Checkmate { winner } => {
            assert_eq!(winner == Color::Black, tal_turn() == 0, "the side to move has lost");
            1
        }
        GameStatus::Stalemate => 2,
        GameStatus::DrawRepetition => 3,
        GameStatus::DrawFiftyMoves => 4,
        GameStatus::DrawInsufficientMaterial => 5,
    };
    assert_eq!(tal_state(), state);
    (state, plies)
}

#[test]
fn a_whole_game_against_itself_ends_as_the_rules_say() {
    assert_eq!(load_network(&network_file()), 1);
    let (state, plies) = play_a_whole_game(4, 4, 3_000);
    assert!((1..=5).contains(&state), "ended with state {state} after {plies} half-moves");
}

#[test]
fn a_whole_game_at_the_weakest_level_ends_as_the_rules_say() {
    assert_eq!(load_network(&network_file()), 1);
    let (state, plies) = play_a_whole_game(0, 0, 0);
    assert!((1..=5).contains(&state), "ended with state {state} after {plies} half-moves");
}
