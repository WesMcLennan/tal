//! Tests of the finished `tal-gen` program, run the way a person runs it.
//!
//! The most important one compares the program's output with a second telling
//! of the rules (`retell`, below): the whole of `docs/phase2-design.md`,
//! section 5.7, as one plain loop that uses nothing from the `tal-gen`
//! library. The two must agree on every byte.

mod common;

use common::{read_records, Folder};

use tal_core::eval::{Evaluator, PstEval};
use tal_core::game::{Game, GameStatus};
use tal_core::movegen::legal_moves;
use tal_core::nnue::{checksum, Network};
use tal_core::position::Position;
use tal_core::search::{Limits, Score, SearchControl, SearchResult, Searcher};
use tal_core::types::Color;
use tal_data::blocklist::{record_key, BlockList};
use tal_data::record::{Record, RECORD_BYTES};
use tal_data::rng::Rng;

// ---- The rules, told a second time ----

/// One game as the second telling plays it.
struct Retold {
    records: Vec<Record>,
    status: GameStatus,
    half_moves: usize,
}

struct NoClock;

impl SearchControl for NoClock {
    fn elapsed_ms(&self) -> u64 {
        0
    }
    fn stop_requested(&self) -> bool {
        false
    }
}

fn search<E: Evaluator>(searcher: &mut Searcher<E>, game: &Game, nodes: u64) -> SearchResult {
    let limits = Limits { nodes: Some(nodes), ..Limits::default() };
    searcher.search(game.position(), game.past_hashes(), &limits, &NoClock, &mut |_| {})
}

fn retell<E: Evaluator>(new_eval: impl Fn() -> E, seed: u64, games: u64, nodes: u64) -> Vec<Retold> {
    (0..games).map(|number| retell_game(&new_eval, seed, number, nodes)).collect()
}

fn retell_game<E: Evaluator>(new_eval: &impl Fn() -> E, seed: u64, number: u64, nodes: u64) -> Retold {
    // Eight random half-moves, drawn again while the game is over or the
    // position is more than 300 centipawns from level.
    let mut rng = Rng::new(Rng::new(seed).next_u64() ^ number);
    let mut game = loop {
        let mut game = Game::startpos();
        while game.past_hashes().len() < 8 && !legal_moves(game.position()).is_empty() {
            let moves = legal_moves(game.position());
            assert!(game.play(moves.get(rng.below(moves.len() as u64) as usize)));
        }
        if game.status() == GameStatus::Ongoing {
            let quick = search(&mut Searcher::new(new_eval(), 16), &game, nodes);
            if quick.depth > 0 && matches!(quick.score, Score::Centipawns(cp) if cp.abs() <= 300) {
                break game;
            }
        }
    };

    // Both sides search, until the game is over or 400 half-moves long.
    let mut searcher = Searcher::new(new_eval(), 16);
    let mut quiet = Vec::new();
    while game.status() == GameStatus::Ongoing && game.past_hashes().len() < 400 {
        let pos = *game.position();
        let found = search(&mut searcher, &game, nodes);
        let mv = found.best_move.unwrap();
        if let Score::Centipawns(cp) = found.score {
            let is_quiet = !pos.in_check() && !mv.is_capture() && !mv.is_promotion();
            if is_quiet && found.depth > 0 && cp.abs() <= 2_000 {
                quiet.push((pos, cp, found.depth as u8));
            }
        }
        assert!(game.play(mv));
    }

    // White's result in half points: 2 for a win, 1 for a draw, 0 for a loss.
    // Black gets whatever is left of the 2.
    let for_white = match game.status() {
        GameStatus::Checkmate { winner: Color::White } => 2,
        GameStatus::Checkmate { winner: Color::Black } => 0,
        _ => 1,
    };
    let to_record = |(pos, cp, depth): (Position, i32, u8)| {
        let result = if pos.side_to_move() == Color::White { for_white } else { 2 - for_white };
        Record::from_position(&pos, cp, result, depth, 2).unwrap()
    };
    Retold {
        records: quiet.into_iter().map(to_record).collect(),
        status: game.status(),
        half_moves: game.past_hashes().len(),
    }
}

fn all_records(games: &[Retold]) -> Vec<Record> {
    games.iter().flat_map(|game| game.records.iter().copied()).collect()
}

// ---- What a run produces ----

#[test]
fn the_output_is_exactly_what_the_rules_say() {
    let folder = Folder::new("rules");
    folder.run_ok("--out a.bin --games 10 --seed 21 --nodes 1000 --threads 2 --no-blocklist");
    let expected = retell(PstEval::new, 21, 10, 1_000);
    assert_eq!(read_records(&folder.path("a.bin")), all_records(&expected));

    // The counts in the manifest must describe the same ten games.
    let manifest = folder.manifest("a.bin");
    let number = |name: &str| manifest[name].parse::<usize>().unwrap();
    let count = |wanted: fn(&GameStatus) -> bool| expected.iter().filter(|game| wanted(&game.status)).count();
    assert_eq!(number("games_played"), 10);
    assert_eq!(number("white_wins"), count(|s| *s == GameStatus::Checkmate { winner: Color::White }));
    assert_eq!(number("black_wins"), count(|s| *s == GameStatus::Checkmate { winner: Color::Black }));
    assert_eq!(number("ended_checkmate"), count(|s| matches!(s, GameStatus::Checkmate { .. })));
    assert_eq!(number("draws"), 10 - number("ended_checkmate"));
    assert_eq!(number("ended_stalemate"), count(|s| *s == GameStatus::Stalemate));
    assert_eq!(number("ended_fifty_move_rule"), count(|s| *s == GameStatus::DrawFiftyMoves));
    assert_eq!(number("ended_repetition"), count(|s| *s == GameStatus::DrawRepetition));
    assert_eq!(
        number("ended_insufficient_material"),
        count(|s| *s == GameStatus::DrawInsufficientMaterial)
    );
    assert_eq!(number("ended_length_limit"), count(|s| *s == GameStatus::Ongoing));
    assert_eq!(number("half_moves_total"), expected.iter().map(|game| game.half_moves).sum::<usize>());

    // ... and add up.
    let bytes = std::fs::read(folder.path("a.bin")).unwrap();
    assert_eq!(number("positions_saved") * RECORD_BYTES, bytes.len());
    assert_eq!(number("data_bytes"), bytes.len());
    assert_eq!(manifest["data_checksum_fnv1a"], format!("{:016x}", checksum(&bytes)));
    let dropped: usize =
        manifest.iter().filter(|(k, _)| k.starts_with("dropped_")).map(|(_, v)| v.parse::<usize>().unwrap()).sum();
    assert_eq!(number("positions_considered"), number("positions_saved") + dropped);
    assert_eq!(number("positions_considered"), number("half_moves_total") - 8 * 10);

    // The test only means something if won, lost and drawn positions with
    // either side to move were all among them.
    let records = read_records(&folder.path("a.bin"));
    for black_to_move in [false, true] {
        for result in [0, 1, 2] {
            assert!(
                records.iter().any(|r| r.black_to_move == black_to_move && r.result == result),
                "no position with Black to move = {black_to_move} and result {result}: choose another seed"
            );
        }
    }
}

#[test]
fn the_number_of_threads_does_not_change_a_single_byte() {
    let folder = Folder::new("threads");
    let same = "--games 24 --seed 5 --nodes 600 --no-blocklist";
    folder.run_ok(&format!("--out one.bin --threads 1 {same}"));
    folder.run_ok(&format!("--out three.bin --threads 3 {same}"));
    let one = std::fs::read(folder.path("one.bin")).unwrap();
    assert!(one.len() > 24 * 20 * RECORD_BYTES, "suspiciously little data: {} bytes", one.len());
    assert!(one == std::fs::read(folder.path("three.bin")).unwrap(), "the two files differ");

    // The manifests agree too, apart from the two lines that must differ.
    let mut manifests = [folder.manifest("one.bin"), folder.manifest("three.bin")];
    for (manifest, threads) in manifests.iter_mut().zip(["1", "3"]) {
        assert_eq!(manifest.remove("threads").as_deref(), Some(threads));
        assert!(manifest.remove("out").is_some());
    }
    assert_eq!(manifests[0], manifests[1]);
}

#[test]
fn the_seed_and_the_number_of_positions_change_the_games() {
    let folder = Folder::new("seeds");
    let read = |name: &str| std::fs::read(folder.path(name)).unwrap();
    folder.run_ok("--out a.bin --games 3 --seed 8 --nodes 300 --no-blocklist");
    folder.run_ok("--out again.bin --games 3 --seed 8 --nodes 300 --no-blocklist");
    folder.run_ok("--out seed.bin --games 3 --seed 9 --nodes 300 --no-blocklist");
    folder.run_ok("--out nodes.bin --games 3 --seed 8 --nodes 301 --no-blocklist");
    assert!(read("a.bin") == read("again.bin"));
    assert!(read("a.bin") != read("seed.bin"));
    assert!(read("a.bin") != read("nodes.bin"));
    // A longer run begins with the games of the shorter one.
    folder.run_ok("--out longer.bin --games 5 --seed 8 --nodes 300 --no-blocklist");
    assert!(read("longer.bin").starts_with(&read("a.bin")));
    assert!(read("longer.bin").len() > read("a.bin").len());
}

#[test]
fn positions_on_the_block_list_are_left_out_and_counted() {
    let folder = Folder::new("blocklist");
    let same = "--games 4 --seed 11 --nodes 400";
    folder.run_ok(&format!("--out all.bin --no-blocklist {same}"));
    let all = read_records(&folder.path("all.bin"));

    // Put three positions on a list that are known to occur, and one that is
    // not (the starting position: random moves come first).
    let known = [0, all.len() / 2, all.len() - 1].map(|i| record_key(&all[i]));
    let start = tal_data::blocklist::position_key(&Position::startpos()).unwrap();
    let list = BlockList::from_keys(vec![known[0], known[1], known[2], start]);
    assert_eq!(list.len(), 4);
    list.save(&folder.path("list.bin")).unwrap();

    folder.run_ok(&format!("--out filtered.bin --blocklist list.bin {same}"));
    let filtered = read_records(&folder.path("filtered.bin"));
    let expected: Vec<Record> = all.iter().copied().filter(|r| !known.contains(&record_key(r))).collect();
    assert!(expected.len() <= all.len() - 3);
    assert_eq!(filtered, expected);

    let manifest = folder.manifest("filtered.bin");
    assert_eq!(manifest["dropped_blocklist"], (all.len() - expected.len()).to_string());
    assert_eq!(manifest["blocklist"], "list.bin");
    assert_eq!(manifest["blocklist_positions"], "4");
    assert_eq!(folder.manifest("all.bin")["dropped_blocklist"], "0");
}

/// A network full of small random numbers. It plays badly, but its scores
/// differ from position to position, which is all this needs.
fn some_network() -> Network {
    let mut rng = Rng::new(77);
    let mut net = Network::zeroed();
    let mut small = |limit: i64| (rng.below(2 * limit as u64 + 1) as i64 - limit) as i16;
    for row in net.feature_weights.iter_mut() {
        row.fill_with(|| small(20));
    }
    net.feature_bias.fill_with(|| small(120));
    for half in net.output_weights.iter_mut() {
        half.fill_with(|| small(40));
    }
    net.check_ranges().unwrap();
    net
}

/// Scores with the reference version of the network, whatever `tal-gen` uses.
/// When the fast evaluator is swapped in, this is what it has to agree with.
struct Reference(Network);

impl Evaluator for Reference {
    fn evaluate(&mut self, pos: &Position) -> i32 {
        self.0.evaluate(pos)
    }
    fn name(&self) -> &'static str {
        "reference"
    }
}

#[test]
fn a_network_can_do_the_evaluating() {
    let folder = Folder::new("network");
    let net = some_network();
    std::fs::write(folder.path("some.talnet"), net.to_bytes()).unwrap();
    folder.run_ok("--out net.bin --net some.talnet --games 3 --seed 4 --nodes 300 --threads 3 --no-blocklist");
    let expected = retell(|| Reference(net.clone()), 4, 3, 300);
    assert_eq!(read_records(&folder.path("net.bin")), all_records(&expected));

    let evaluation = folder.manifest("net.bin")["evaluation"].clone();
    assert_eq!(evaluation, format!("network some.talnet, checksum {:016x}", net.file_checksum()));
    // And it really was the network: the hand-typed evaluation plays other games.
    assert_ne!(all_records(&retell(PstEval::new, 4, 3, 300)), all_records(&expected));
}

// ---- What a run refuses to do ----

#[test]
fn it_does_not_run_unless_the_block_list_question_is_answered() {
    let folder = Folder::new("no-answer");
    let refusal = folder.run_fail(2, "--out a.bin --games 1 --seed 1 --nodes 100");
    assert!(refusal.contains("--blocklist") && refusal.contains("--no-blocklist"), "{refusal}");
    assert!(folder.is_empty());
}

#[test]
fn a_block_list_that_cannot_protect_anything_is_refused() {
    let folder = Folder::new("bad-list");
    let run = "--out a.bin --games 1 --seed 1 --nodes 100 --blocklist list.bin";
    assert!(folder.run_fail(1, run).contains("list.bin"));

    // A damaged one.
    let mut bytes = BlockList::from_keys(vec![1, 2, 3]).to_bytes();
    bytes[20] ^= 1;
    std::fs::write(folder.path("list.bin"), &bytes).unwrap();
    assert!(folder.run_fail(1, run).contains("damaged"));

    // One without a single position on it.
    BlockList::empty().save(&folder.path("list.bin")).unwrap();
    assert!(folder.run_fail(1, run).contains("no positions"));
    assert!(!folder.path("a.bin").exists() && !folder.path("a.bin.part").exists());
}

#[test]
fn an_existing_file_is_never_overwritten() {
    let folder = Folder::new("existing");
    for name in ["a.bin", "a.bin.part", "a.bin.manifest.txt"] {
        std::fs::write(folder.path(name), "precious").unwrap();
        let refusal = folder.run_fail(1, "--out a.bin --games 1 --seed 1 --nodes 100 --no-blocklist");
        assert!(refusal.contains("already exists"), "{refusal}");
        assert_eq!(std::fs::read_to_string(folder.path(name)).unwrap(), "precious");
        std::fs::remove_file(folder.path(name)).unwrap();
    }
}

#[test]
fn a_missing_or_damaged_network_stops_the_run() {
    let folder = Folder::new("bad-network");
    let run = "--out a.bin --games 1 --seed 1 --nodes 100 --no-blocklist --net some.talnet";
    assert!(folder.run_fail(1, run).contains("some.talnet"));
    let mut bytes = some_network().to_bytes();
    bytes[5_000] ^= 1;
    std::fs::write(folder.path("some.talnet"), bytes).unwrap();
    assert!(folder.run_fail(1, run).contains("damaged"));
    assert!(!folder.path("a.bin").exists());
}

#[test]
fn settings_that_can_never_give_a_game_stop_with_an_explanation() {
    // One position per search is not enough to judge any opening.
    let folder = Folder::new("one-node");
    let refusal = folder.run_fail(1, "--out a.bin --games 2 --seed 1 --nodes 1 --hash 1 --no-blocklist");
    assert!(refusal.contains("--nodes is too small"), "{refusal}");
    assert!(refusal.contains("a.bin.part is unfinished"), "{refusal}");
    assert!(!folder.path("a.bin").exists() && !folder.path("a.bin.manifest.txt").exists());
}

#[test]
fn unknown_flags_are_refused_and_help_is_given() {
    let folder = Folder::new("flags");
    let refusal = folder.run_fail(2, "--out a.bin --games 1 --seed 1 --no-blocklist --node 100");
    assert!(refusal.contains("unknown setting '--node'") && refusal.contains("--help"), "{refusal}");

    let help = folder.program().arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("SETTINGS THAT MUST BE GIVEN"));
    assert!(folder.is_empty());
}
