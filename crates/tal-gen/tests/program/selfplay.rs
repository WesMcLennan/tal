//! Tests of the games and the files, without a label engine.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use tal_core::eval::{Evaluator, PstEval};
use tal_core::game::GameStatus;
use tal_core::nnue::{checksum, feature_index, Network, HIDDEN};
use tal_core::position::Position;
use tal_core::search::Searcher;
use tal_core::types::{Color, PieceType};
use tal_data::blocklist::{position_key, record_key, BlockList};
use tal_data::manifest::Manifest;
use tal_data::mirror::seen_by_the_network;
use tal_data::pool;
use tal_data::record::{Record, RECORD_BYTES};
use tal_data::rng::Rng;

use crate::common::{fail, fake_engine, succeed, Folder};
use crate::retell::{all_records, retell, retell_mixed, Retold};

// ---- What a run produces ----

#[test]
fn the_output_is_exactly_what_the_rules_say() {
    let folder = Folder::new("rules");
    let summary =
        succeed(folder.tal_gen("selfplay --out a.bin --games 10 --seed 3 --nodes 1000 --threads 2 --no-blocklist"));
    let expected = retell(PstEval::new, 3, 10, 1_000);
    let records = folder.records("a.bin");
    assert_eq!(records, all_records(&expected));
    let first_line = format!("10 games played, {} positions saved to a.bin\n", records.len());
    assert!(summary.starts_with(&first_line), "{summary}");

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
    assert_eq!(number("ended_insufficient_material"), count(|s| *s == GameStatus::DrawInsufficientMaterial));
    assert_eq!(number("ended_length_limit"), count(|s| *s == GameStatus::Ongoing));
    assert_eq!(number("half_moves_total"), expected.iter().map(|game| game.half_moves).sum::<usize>());
    let refused = number("openings_refused_beyond_limit") + number("openings_refused_search_too_short");
    assert_eq!(refused, expected.iter().map(|game| game.refused.len()).sum::<usize>());

    // ... and add up.
    let bytes = fs::read(folder.path("a.bin")).unwrap();
    assert_eq!(number("positions_saved") * RECORD_BYTES, bytes.len());
    assert_eq!(number("data_bytes"), bytes.len());
    assert_eq!(manifest["data_checksum_fnv1a"], format!("{:016x}", checksum(&bytes)));
    let dropped: usize =
        manifest.iter().filter(|(k, _)| k.starts_with("dropped_")).map(|(_, v)| v.parse::<usize>().unwrap()).sum();
    assert_eq!(number("positions_considered"), number("positions_saved") + dropped);
    assert_eq!(number("positions_considered"), number("half_moves_total") - 8 * 10);

    // The test only means something if won, lost and drawn positions with
    // either side to move were all among them, and if mixing up White's and
    // Black's wins would show.
    assert_ne!(number("white_wins"), number("black_wins"), "choose another seed");
    for black_to_move in [false, true] {
        for result in [0, 1, 2] {
            assert!(
                records.iter().any(|r| r.black_to_move == black_to_move && r.result == result),
                "no position with Black to move = {black_to_move} and result {result}: choose another seed"
            );
        }
    }
    // Nothing else is left behind.
    assert_eq!(folder.files(), ["a.bin", "a.bin.manifest.txt"]);
}

#[test]
fn the_number_of_threads_does_not_change_a_single_byte() {
    let folder = Folder::new("threads");
    let same = "--games 24 --seed 5 --nodes 600 --no-blocklist";
    succeed(folder.tal_gen(&format!("selfplay --out one.bin --threads 1 {same}")));
    succeed(folder.tal_gen(&format!("selfplay --out three.bin --threads 3 {same}")));
    let one = fs::read(folder.path("one.bin")).unwrap();
    assert!(one.len() > 24 * 20 * RECORD_BYTES, "suspiciously little data: {} bytes", one.len());
    assert!(one == fs::read(folder.path("three.bin")).unwrap(), "the two files differ");

    // The manifests agree too, apart from the two lines that must differ.
    let mut manifests = [folder.manifest("one.bin"), folder.manifest("three.bin")];
    for (manifest, threads) in manifests.iter_mut().zip(["1", "3"]) {
        assert_eq!(manifest.remove("threads").as_deref(), Some(threads));
        assert!(manifest.remove("out").is_some());
    }
    assert_eq!(manifests[0], manifests[1]);
}

#[test]
fn the_seed_the_number_of_positions_and_the_memory_change_the_games() {
    let folder = Folder::new("seeds");
    let play = |name: &str, settings: &str| {
        succeed(folder.tal_gen(&format!("selfplay --out {name} {settings} --no-blocklist")));
        fs::read(folder.path(name)).unwrap()
    };
    let first = play("first", "--games 3 --seed 8 --nodes 300");
    assert!(play("again", "--games 3 --seed 8 --nodes 300") == first);
    assert!(play("other-seed", "--games 3 --seed 9 --nodes 300") != first);
    assert!(play("other-nodes", "--games 3 --seed 8 --nodes 301") != first);
    // A small memory fills up in a longer search, and then its size matters.
    let small = play("1-megabyte", "--games 3 --seed 8 --nodes 5000 --hash 1");
    assert!(play("2-megabytes", "--games 3 --seed 8 --nodes 5000 --hash 2") != small);
    // A longer run begins with the games of the shorter one.
    let longer = play("longer", "--games 5 --seed 8 --nodes 300");
    assert!(longer.starts_with(&first) && longer.len() > first.len());
}

#[test]
fn files_with_neighbouring_seeds_have_no_position_in_common() {
    // Whole files are set aside to check a network on games it was not
    // trained on. That only works if no game turns up in two files, for
    // example as game 1 of one seed and game 0 of the next.
    let folder = Folder::new("neighbours");
    let positions = |seed: u64| -> BTreeSet<u64> {
        let settings = format!("--games 12 --seed {seed} --nodes 300 --no-blocklist");
        succeed(folder.tal_gen(&format!("selfplay --out {seed}.bin {settings}")));
        folder.records(&format!("{seed}.bin")).iter().map(record_key).collect()
    };
    let (one, two) = (positions(20), positions(21));
    assert!(one.len() > 500 && two.len() > 500, "{} and {}", one.len(), two.len());
    assert_eq!(one.intersection(&two).count(), 0);
}

/// The usual starting position and its mirror image.
const START_AND_IMAGE: [&str; 2] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1",
];

/// Who can play the games, for tests of rules that hold for all of them. The network
/// is `counting_network()`.
const HAND_TYPED: &str = "";
const NETWORK: &str = "--net counting.talnet";
const MIXED: &str = "--net counting.talnet --opponent hand-typed";

/// An empty folder with this network in it.
fn folder_with_network(name: &str) -> Folder {
    let folder = Folder::new(name);
    fs::write(folder.path("counting.talnet"), counting_network().to_bytes()).unwrap();
    folder
}

#[test]
fn positions_on_the_block_list_are_left_out_and_counted() {
    for (name, players) in [("hand-typed", HAND_TYPED), ("network", NETWORK), ("mixed", MIXED)] {
        blocked_positions_are_left_out_and_counted(&folder_with_network(&format!("blocklist-{name}")), players);
    }
}

fn blocked_positions_are_left_out_and_counted(folder: &Folder, players: &str) {
    let same = format!("--games 4 --seed 11 --nodes 400 {players}");
    succeed(folder.tal_gen(&format!("selfplay --out all.bin --no-blocklist {same}")));
    let all = folder.records("all.bin");

    // Put three positions on a list that are known to occur, and two that are
    // not: the starting position (random moves come first) and its mirror
    // image, without which the list would be refused.
    let known = [0, all.len() / 2, all.len() - 1].map(|i| record_key(&all[i]));
    let start = START_AND_IMAGE.map(|fen| position_key(&Position::from_fen(fen).unwrap()).unwrap());
    let list = BlockList::from_keys([&known[..], &start].concat());
    assert_eq!(list.len(), 5);
    list.save(&folder.path("list.bin")).unwrap();

    succeed(folder.tal_gen(&format!("selfplay --out filtered.bin --blocklist list.bin {same}")));
    let expected: Vec<Record> = all.iter().copied().filter(|r| !known.contains(&record_key(r))).collect();
    assert!(expected.len() <= all.len() - 3);
    assert_eq!(folder.records("filtered.bin"), expected, "{players}");

    let manifest = folder.manifest("filtered.bin");
    assert_eq!(manifest["dropped_blocklist"], (all.len() - expected.len()).to_string());
    assert_eq!(manifest["blocklist"], "list.bin");
    assert_eq!(manifest["blocklist_positions"], "5");
    assert_eq!(folder.manifest("all.bin")["dropped_blocklist"], "0");
}

/// The FEN of a position's mirror image: the ranks in reverse order, capital
/// letters for small ones, and the other side to move.
fn mirrored(fen: &str) -> String {
    let parts: Vec<&str> = fen.split(' ').collect();
    let swap = |c: char| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c.to_ascii_uppercase() };
    let ranks: Vec<String> = parts[0].split('/').rev().map(|rank| rank.chars().map(swap).collect()).collect();
    format!("{} {} - - 0 1", ranks.join("/"), if parts[1] == "w" { "b" } else { "w" })
}

#[test]
fn the_mirror_image_of_a_position_on_the_block_list_is_left_out_too() {
    for (name, players) in [("hand-typed", HAND_TYPED), ("network", NETWORK), ("mixed", MIXED)] {
        mirror_images_are_left_out_too(&folder_with_network(&format!("mirror-{name}")), players);
    }
}

fn mirror_images_are_left_out_too(folder: &Folder, players: &str) {
    // The network cannot tell the two apart, so it must not see either.
    let same = format!("--games 4 --seed 11 --nodes 400 {players}");
    succeed(folder.tal_gen(&format!("selfplay --out all.bin --no-blocklist {same}")));
    let all = folder.records("all.bin");

    // The list has nothing on it but the mirror images of four positions that
    // are known to occur, two with White to move and two with Black. In mixed games
    // each of the two players has saved some of them.
    let with_side = |black: bool| all.iter().filter(move |record| record.black_to_move == black);
    let known: Vec<Record> = [false, true].iter().flat_map(|&black| with_side(black).step_by(40).take(2)).copied().collect();
    let key_of_image = |record: &Record| position_key(&Position::from_fen(&mirrored(&record.to_fen())).unwrap()).unwrap();
    let list = BlockList::from_keys(known.iter().map(key_of_image).collect());
    assert_eq!(list.len(), 4);
    assert!(all.iter().all(|record| !list.contains_record(record)), "choose another seed");
    list.save(&folder.path("list.bin")).unwrap();

    succeed(folder.tal_gen(&format!("selfplay --out filtered.bin --blocklist list.bin {same}")));
    let is_known = |record: &Record| known.iter().any(|other| record_key(other) == record_key(record));
    let expected: Vec<Record> = all.iter().copied().filter(|record| !is_known(record)).collect();
    assert_eq!(folder.records("filtered.bin"), expected, "{players}");
    assert_eq!(folder.manifest("filtered.bin")["dropped_blocklist"], (all.len() - expected.len()).to_string());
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

/// A network that counts what each side has on the board, so that it can win a
/// game now and then. Its running totals start at 128. The side's own pieces
/// push them up and the other side's push them down.
pub fn counting_network() -> Network {
    let mut net = Network::zeroed();
    net.feature_bias = [128; HIDDEN];
    for (kind, value) in PieceType::ALL.into_iter().zip([3, 10, 10, 16, 28, 0]) {
        for square in 0..64 {
            net.feature_weights[feature_index(Color::White, Color::White, kind, square)] = [value; HIDDEN];
            net.feature_weights[feature_index(Color::White, Color::Black, kind, square)] = [-value; HIDDEN];
        }
    }
    net.output_weights = [[5; HIDDEN], [-5; HIDDEN]];
    net
}

/// Scores with the reference version of the network, whatever `tal-gen` uses.
/// When the fast evaluator is swapped in, this is what it has to agree with.
/// In mixed games the opponent is the hand-typed evaluation.
pub enum Reference {
    Net(Network),
    HandTyped(PstEval),
}

impl Evaluator for Reference {
    fn evaluate(&mut self, pos: &Position) -> i32 {
        match self {
            Reference::Net(net) => net.evaluate(pos),
            Reference::HandTyped(eval) => eval.evaluate(pos),
        }
    }
    fn name(&self) -> &'static str {
        "reference"
    }
}

#[test]
fn a_network_can_do_the_evaluating() {
    let folder = Folder::new("network");
    let net = some_network();
    fs::write(folder.path("some.talnet"), net.to_bytes()).unwrap();
    let settings = "--games 3 --seed 4 --nodes 300 --threads 3 --no-blocklist --net some.talnet";
    succeed(folder.tal_gen(&format!("selfplay --out net.bin {settings}")));
    let expected = retell(|| Reference::Net(net.clone()), 4, 3, 300);
    assert_eq!(folder.records("net.bin"), all_records(&expected));

    let evaluation = folder.manifest("net.bin")["evaluation"].clone();
    assert_eq!(evaluation, format!("network some.talnet, checksum {:016x}", net.file_checksum()));
    // The same network in the small form of the file plays the same games. The
    // manifest says which of the two files it was.
    let small = net.in_small_form();
    fs::write(folder.path("small.talnet"), small.to_bytes()).unwrap();
    let settings = settings.replace("some.talnet", "small.talnet");
    succeed(folder.tal_gen(&format!("selfplay --out small.bin {settings}")));
    assert_eq!(folder.records("small.bin"), folder.records("net.bin"));
    let evaluation = folder.manifest("small.bin")["evaluation"].clone();
    assert_eq!(evaluation, format!("network small.talnet, checksum {:016x}", small.file_checksum()));
    // And it really was the network: the hand-typed evaluation plays other games.
    assert_ne!(all_records(&retell(PstEval::new, 4, 3, 300)), all_records(&expected));
}

/// Games of `counting_network()` against the hand-typed evaluation, told a second
/// time. `hash_mb` is the memory of the two in megabytes.
fn mixed_games(hash_mb: [usize; 2], seed: u64, games: u64, nodes: u64) -> Vec<Retold> {
    let network = || Searcher::new(Reference::Net(counting_network()), hash_mb[0]);
    let hand_typed = || Searcher::new(Reference::HandTyped(PstEval::new()), hash_mb[1]);
    retell_mixed(network, hand_typed, seed, games, nodes)
}

#[test]
fn both_sides_of_a_mixed_game_have_the_memory_that_was_asked_for() {
    let folder = folder_with_network("mixed-memory");
    // The last game is the one that counts. With seed 7 it is the first, where the
    // network is White, and with seed 20 it is the second, where it is Black.
    for (seed, games) in [(7, 1), (20, 2)] {
        let settings = format!("--games {games} --seed {seed} --nodes 5000 --hash 1 --no-blocklist");
        succeed(folder.tal_gen(&format!("selfplay --out {seed}.bin {settings} {MIXED}")));
        let expected = mixed_games([1, 1], seed, games, 5_000);
        assert!(folder.records(&format!("{seed}.bin")) == all_records(&expected), "seed {seed}");

        // The test only means something if the size matters for each of the two.
        for hash_mb in [[16, 1], [1, 16]] {
            let others = mixed_games(hash_mb, seed, games, 5_000);
            let last = |all: &[Retold]| all.last().unwrap().records.clone();
            assert!(last(&others) != last(&expected), "choose another seed than {seed}: {hash_mb:?} plays the same");
        }
    }
}

#[test]
fn a_network_can_play_against_the_hand_typed_evaluation() {
    let folder = folder_with_network("mixed");
    let net = counting_network();
    let settings = "--games 12 --seed 85 --nodes 1000 --threads 3 --no-blocklist";
    let summary = succeed(folder.tal_gen(&format!("selfplay --out mixed.bin {settings} {MIXED}")));
    let expected = mixed_games([16, 16], 85, 12, 1_000);
    assert_eq!(folder.records("mixed.bin"), all_records(&expected));

    // The manifest names both players and says how the network's side did.
    let manifest = folder.manifest("mixed.bin");
    let number = |name: &str| manifest[name].parse::<usize>().unwrap();
    assert_eq!(manifest["evaluation"], format!("network counting.talnet, checksum {:016x}", net.file_checksum()));
    assert_eq!(manifest["opponent"], "hand-typed (material + piece-square tables)");
    let (mut won, mut lost, mut refused) = (0, 0, Vec::new());
    for (game_number, game) in expected.iter().enumerate() {
        // The network's seat: 0 is White's, 1 is Black's.
        let seat = game_number % 2;
        if let GameStatus::Checkmate { winner } = game.status {
            if winner == [Color::White, Color::Black][seat] {
                won += 1;
            } else {
                lost += 1;
            }
        }
        refused.extend(game.refused.iter().map(|found_level| (found_level[seat], found_level[1 - seat])));
    }
    assert_eq!((number("network_wins"), number("network_losses")), (won, lost));
    assert_eq!(number("network_draws"), 12 - won - lost);
    assert_eq!(number("openings_refused_beyond_limit"), refused.len());
    assert!(summary.contains(&format!("the network's side: won {won}, lost {lost}, drawn ")), "{summary}");

    // The test only means something if a mix-up of wins and losses would show,
    // and if each side refused an opening that the other one found level.
    assert!(won > 0 && lost > won && won + lost < 12, "choose another seed: {won} won, {lost} lost");
    assert!(refused.contains(&(true, false)) && refused.contains(&(false, true)), "choose another seed: {refused:?}");
}

/// What git answers when it is asked in the project's folder. `None` if there
/// is no git, or if it has no answer.
fn git(question: &[&str]) -> Option<String> {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let done = Command::new("git").arg("--no-optional-locks").arg("-C").arg(project).args(question).output().ok()?;
    done.status.success().then(|| String::from_utf8(done.stdout).unwrap().trim().to_string())
}

/// `tal-data pool` was written separately, and it reads the manifests of this
/// program line by line. This shows that the two fit together.
#[test]
fn a_pool_can_be_made_of_the_batches() {
    let folder = Folder::new("pool");
    let start = START_AND_IMAGE.map(|fen| position_key(&Position::from_fen(fen).unwrap()).unwrap());
    BlockList::from_keys(start.to_vec()).save(&folder.path("list.bin")).unwrap();
    let net = counting_network();
    fs::write(folder.path("counting.talnet"), net.to_bytes()).unwrap();
    let hand_typed = "hand-typed (material + piece-square tables)";
    let mixed = format!("network counting.talnet, checksum {:016x} against {hand_typed}", net.file_checksum());
    for (kind, played_by, scored_by, counter_told) in [
        ("own", hand_typed, "Tal itself", "the real one"),
        ("labelled", hand_typed, "id name Fake Engine 1", "always 0"),
        ("mixed", &mixed, "id name Fake Engine 1", "always 0"),
    ] {
        let names = ["1", "2", "3"].map(|number| format!("{kind}{number}.bin"));
        for (name, seed) in names.iter().zip(61..) {
            let settings = format!("--games 4 --seed {seed} --nodes 300 --blocklist list.bin");
            let mut batch = folder.tal_gen(&format!("selfplay --out {name} {settings}"));
            if kind == "mixed" {
                batch.args(["--net", "counting.talnet", "--opponent", "hand-typed"]);
            }
            if kind != "own" {
                batch.args(["--label-depth", "6", "--label-engine"]).arg(fake_engine());
                batch.env("FAKE_ENGINE", "counts-half-moves");
            }
            succeed(batch);
        }
        let out = format!("{kind}-pool.bin");
        let settings = pool::Settings {
            out: folder.path(&out),
            seed: 1,
            blocklist: folder.path("list.bin"),
            validation_files: 1,
            counter_limit: None,
            pile_size: pool::PILE_SIZE,
        };
        let report = pool::run(&names.each_ref().map(|name| folder.path(name)), &settings).unwrap();
        assert!(report.contains(scored_by), "{report}");
        let manifest = Manifest::load(&folder.path(&format!("{out}.manifest.txt"))).unwrap();
        assert_eq!(manifest.get("input 2 evaluation"), Ok(played_by));
        assert_eq!(manifest.get("input 2 50-move counter that the teacher was told"), Ok(counter_told));

        // What the network is shown by the last batch, which was kept apart, and
        // by the two others.
        let shown = |records: &[Record]| records.iter().map(seen_by_the_network).collect::<BTreeSet<u64>>();
        let apart = shown(&folder.records(&names[2]));
        let mut others = shown(&folder.records(&names[0]));
        others.append(&mut shown(&folder.records(&names[1])));
        let others: BTreeSet<u64> = others.difference(&apart).copied().collect();
        assert!(apart.len() > 100 && others.len() > 200, "{} and {}", apart.len(), others.len());

        // All of it is in the pool, every position once, and those of the last
        // batch come last.
        let records = folder.records(&out);
        assert_eq!(records.len(), apart.len() + others.len());
        let (training, validation) = records.split_at(others.len());
        assert_eq!((shown(training), shown(validation)), (others, apart));
        assert!(report.contains(&format!("--val {}", validation.len())), "{report}");
    }
}

#[test]
fn the_manifest_says_exactly_which_program_made_the_data() {
    let folder = Folder::new("program");
    succeed(folder.tal_gen("selfplay --out a.bin --games 1 --seed 1 --nodes 100 --no-blocklist"));
    let manifest = folder.manifest("a.bin");
    let program = fs::read(env!("CARGO_BIN_EXE_tal-gen")).unwrap();
    assert_eq!(manifest["program_checksum_fnv1a"], format!("{:016x}", checksum(&program)));

    let said = manifest["program_commit"].as_str();
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    if git(&["rev-parse", "--show-toplevel"]) != project.to_str().map(String::from) {
        // This is a plain copy of the project, outside its git repository.
        assert_eq!(said, "unknown");
        return;
    }
    // The commit it names must hold the very files that are here now, or it
    // must say that they were changed since.
    let sources =
        ["--", "Cargo.toml", "Cargo.lock", "crates/build-commit.rs", "crates/tal-core", "crates/tal-data", "crates/tal-gen"];
    let about_sources = |question: &[&str]| git(&[question, &sources].concat());
    let (commit, remark) = said.split_once(' ').unwrap_or((said, ""));
    let changed = about_sources(&["diff", "--name-only", commit]).expect("there is no such commit");
    let added = about_sources(&["ls-files", "--others", "--exclude-standard"]).unwrap();
    let expected = if changed.is_empty() && added.is_empty() { "" } else { "plus changes that are in no commit" };
    assert_eq!(remark, expected, "changed: {changed:?}, added: {added:?}");

    // It must be a commit that changed one of these files, not simply the
    // newest one. Work on other parts of the project makes no new program.
    let before = format!("{commit}^");
    if let Some(files) = about_sources(&["diff", "--name-only", &before, commit]) {
        assert!(!files.is_empty(), "{commit} did not change the program");
    }
}

// ---- What a run refuses to do ----

#[test]
fn it_does_not_run_unless_the_block_list_question_is_answered() {
    let folder = Folder::new("no-answer");
    let complaint = fail(folder.tal_gen("selfplay --out a.bin --games 1 --seed 1 --nodes 100"), 2);
    assert!(complaint.contains("--blocklist") && complaint.contains("--no-blocklist"), "{complaint}");
    assert!(folder.files().is_empty());
}

#[test]
fn a_block_list_that_cannot_protect_anything_is_refused() {
    let folder = Folder::new("bad-list");
    let complaint =
        || fail(folder.tal_gen("selfplay --out a.bin --games 1 --seed 1 --nodes 100 --blocklist list.bin"), 1);
    // A missing one.
    assert!(complaint().contains("list.bin"));

    // A damaged one.
    let mut bytes = BlockList::from_keys(vec![1, 2, 3]).to_bytes();
    bytes[20] ^= 1;
    fs::write(folder.path("list.bin"), &bytes).unwrap();
    assert!(complaint().contains("damaged"));

    // One without a single position on it.
    BlockList::empty().save(&folder.path("list.bin")).unwrap();
    assert!(complaint().contains("empty block-list"));

    // One like the first that were made: the starting position is on it, the
    // mirror image is not.
    let start = position_key(&Position::from_fen(START_AND_IMAGE[0]).unwrap()).unwrap();
    BlockList::from_keys(vec![start, 1, 2]).save(&folder.path("list.bin")).unwrap();
    assert!(complaint().contains("lacks the mirror images"));
    assert_eq!(folder.files(), ["list.bin"]);
}

#[test]
fn an_existing_file_is_never_overwritten() {
    let folder = Folder::new("existing");
    for name in ["a.bin", "a.bin.part", "a.bin.manifest.txt"] {
        fs::write(folder.path(name), "precious").unwrap();
        let complaint = fail(folder.tal_gen("selfplay --out a.bin --games 1 --seed 1 --nodes 100 --no-blocklist"), 1);
        assert!(complaint.contains("already exists"), "{complaint}");
        assert_eq!(folder.files(), [name]);
        assert_eq!(fs::read_to_string(folder.path(name)).unwrap(), "precious");
        fs::remove_file(folder.path(name)).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_full_disk_stops_the_run() {
    // The shell is told that no file may grow beyond a few kilobytes. For the
    // program that is much the same as a full disk. (Without the "trap" the
    // operating system would end the program instead of telling it.)
    let folder = Folder::new("full-disk");
    let limited = "trap '' XFSZ; ulimit -f 4; exec \"$0\" \"$@\"";
    let mut command = Command::new("sh");
    command.current_dir(folder.path(".")).args(["-c", limited, env!("CARGO_BIN_EXE_tal-gen")]);
    command.args("selfplay --out a.bin --games 20 --seed 5 --nodes 200 --no-blocklist".split(' '));
    let complaint = fail(command, 1);
    assert!(complaint.contains("cannot write a.bin.part"), "{complaint}");
    assert!(complaint.contains("a.bin.part is unfinished"), "{complaint}");
    assert_eq!(folder.files(), ["a.bin.part"]);
}

#[test]
fn a_missing_or_damaged_network_stops_the_run() {
    let folder = Folder::new("bad-network");
    let complaint = || {
        let settings = "--games 1 --seed 1 --nodes 100 --no-blocklist --net some.talnet";
        fail(folder.tal_gen(&format!("selfplay --out a.bin {settings}")), 1)
    };
    assert!(complaint().contains("some.talnet"));
    let mut bytes = some_network().to_bytes();
    bytes[5_000] ^= 1;
    fs::write(folder.path("some.talnet"), bytes).unwrap();
    assert!(complaint().contains("damaged"));
    assert_eq!(folder.files(), ["some.talnet"]);
}

#[test]
fn settings_that_can_never_give_a_game_stop_with_an_explanation() {
    // One position per search is not enough to judge any opening.
    let folder = Folder::new("one-node");
    let settings = "--games 2 --seed 1 --nodes 1 --hash 1 --no-blocklist";
    let complaint = fail(folder.tal_gen(&format!("selfplay --out a.bin {settings}")), 1);
    assert!(complaint.contains("--nodes is too small"), "{complaint}");
    assert!(complaint.contains("a.bin.part is unfinished"), "{complaint}");
    assert_eq!(folder.files(), ["a.bin.part"]);
}

#[test]
fn unknown_flags_are_refused_and_help_is_given() {
    let folder = Folder::new("flags");
    let settings = "--games 1 --seed 1 --no-blocklist --node 100";
    let complaint = fail(folder.tal_gen(&format!("selfplay --out a.bin {settings}")), 2);
    assert!(complaint.contains("unknown setting '--node'") && complaint.contains("--help"), "{complaint}");
    assert!(succeed(folder.tal_gen("--help")).contains("SETTINGS THAT MUST BE GIVEN"));
    assert!(folder.files().is_empty());
}

// ---- When nobody is there to read its messages ----

/// Runs a command whose standard output, or standard error, goes nowhere: it
/// is a pipe (a connection between two programs) and the reader at its other
/// end has gone. That happens when the program that shows or saves the
/// messages is closed before the run is over.
fn with_nobody_reading(mut command: Command, standard_output: bool) -> Output {
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    if standard_output {
        command.stdout(writer).stderr(Stdio::piped());
    } else {
        command.stderr(writer).stdout(Stdio::piped());
    }
    command.output().unwrap()
}

#[test]
fn a_run_does_not_end_because_nobody_reads_its_messages() {
    let folder = Folder::new("nobody-reads");
    let run = |out: &str| folder.tal_gen(&format!("selfplay --out {out} --games 2 --seed 6 --nodes 200 --no-blocklist"));
    let summary = succeed(run("read.bin"));

    // The first message, the warning about the missing block-list, comes
    // before the first game.
    let done = with_nobody_reading(run("no-errors.bin"), false);
    assert_eq!(done.status.code(), Some(0), "{}", done.status);
    let speed = |text: &str| text.find("speed: ").unwrap();
    let printed = String::from_utf8(done.stdout).unwrap().replace("no-errors.bin", "read.bin");
    assert_eq!(printed[..speed(&printed)], summary[..speed(&summary)]);

    // The summary comes when everything is finished and saved. If the program
    // then said that it had failed, a good file would be thrown away.
    let done = with_nobody_reading(run("no-summary.bin"), true);
    assert_eq!(done.status.code(), Some(0), "{}", String::from_utf8_lossy(&done.stderr));

    for name in ["no-errors.bin", "no-summary.bin"] {
        assert_eq!(folder.records(name), folder.records("read.bin"));
        assert_eq!(folder.manifest(name)["games_played"], "2");
    }
}

#[test]
fn a_failure_is_a_failure_even_if_nobody_reads_why() {
    let folder = Folder::new("nobody-reads-why");
    let done = with_nobody_reading(folder.tal_gen("selfplay --out a.bin --bogus"), false);
    assert_eq!(done.status.code(), Some(2), "{}", done.status);
    let run = "selfplay --out a.bin --games 1 --seed 1 --blocklist no-such-list.bin";
    let done = with_nobody_reading(folder.tal_gen(run), false);
    assert_eq!(done.status.code(), Some(1), "{}", done.status);
    let done = with_nobody_reading(folder.tal_gen("--help"), true);
    assert_eq!(done.status.code(), Some(0), "{}", done.status);
    assert!(folder.files().is_empty());
}
