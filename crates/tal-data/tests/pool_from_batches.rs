//! From tal-gen's batches to the finished pool: `pool`, run as a program.

mod common;
use common::batches::{long_games, manifest, newer, told_0, write_batch};
use common::samples::{blocked_positions, blocklist, Samples};
use common::{as_the_mover_sees_it, check_random_order, mirrored, records, sorted, tal_data, Answer, Folder};

use std::collections::{HashMap, HashSet};
use std::fs;

use tal_core::position::Position;
use tal_data::blocklist::{position_key, BlockList};
use tal_data::manifest::Manifest;
use tal_data::mirror::mirror;
use tal_data::point_of_view::ScoresFrom;
use tal_data::pool::{self, Settings, COUNTER_LIMIT, PILE_SIZE};
use tal_data::record::{
    Record, RESULT_LOSS, RESULT_UNKNOWN, RESULT_WIN, SOURCE_STOCKFISH_LABELLED, SOURCE_TAL_SELFPLAY,
};
use tal_data::rng::Rng;
use tal_data::sha256::sha256;

/// Positions of random games, as tal-gen could have saved them: scored at depth
/// 8, no score beyond 2,000, and the side that is clearly ahead usually wins. A
/// few are copies of earlier ones, half of these mirrored, with a score that
/// differs a little or a lot. And a few are on the block-list, as if the batch
/// had been made with an older list.
fn sample_records(seed: u64, count: usize) -> Vec<Record> {
    let mut samples = Samples::new(seed, ScoresFrom::White);
    let mut rng = Rng::new(seed);
    let blocked = blocked_positions();
    let mut all: Vec<Record> = Vec::with_capacity(count);
    while all.len() < count {
        let record = match rng.below(50) {
            0 => {
                let pos = blocked[rng.below(blocked.len() as u64) as usize];
                Record::from_position(&pos, 20, 1, 8, SOURCE_STOCKFISH_LABELLED).unwrap()
            }
            1..=5 if !all.is_empty() => {
                let old = all[rng.below(all.len() as u64) as usize];
                let score = (old.score + rng.below(301) as i16 - 150).clamp(-2_000, 2_000);
                let copy = Record { score, ..old };
                if rng.below(2) == 0 { copy } else { mirror(&copy) }
            }
            _ => {
                let Ok(record) = samples.next_sample().answer else { continue };
                let result = match record.score {
                    300.. if rng.below(10) > 0 => RESULT_WIN,
                    ..=-300 if rng.below(10) > 0 => RESULT_LOSS,
                    _ => rng.below(3) as u8,
                };
                Record { result, depth: 8, source: SOURCE_STOCKFISH_LABELLED, ..record }
            }
        };
        all.push(record);
    }
    all
}

/// Writes the block-list and three batches into the folder. Answers with the
/// batches in the order of their names.
fn three_batches(folder: &Folder, count: usize) -> Vec<Vec<Record>> {
    blocklist().save(&folder.path("list.bin")).unwrap();
    let batches: Vec<Vec<Record>> = (1..=3).map(|seed| sample_records(seed, count)).collect();
    for (records, (name, seed)) in batches.iter().zip([("a.bin", 1), ("b.bin", 2), ("c.bin", 3)]) {
        write_batch(&folder.path(name), seed, records);
    }
    batches
}

const ALL: [&str; 3] = ["a.bin", "b.bin", "c.bin"];

/// Runs the command on these files of the folder, with its "list.bin".
fn pool(folder: &Folder, out: &str, more: &[&str], batches: &[&str]) -> Answer {
    let mut args = ["pool", "--out", &folder.arg(out), "--blocklist", &folder.arg("list.bin")].map(String::from).to_vec();
    args.extend(more.iter().map(|word| word.to_string()));
    args.extend(batches.iter().map(|name| folder.arg(name)));
    tal_data(&args, b"")
}

/// Does the same with all three batches and seed 3, but without the command
/// line. So the piles can have any size.
fn pool_with_piles_of(pile_size: u64, folder: &Folder, out: &str, validation_files: usize) {
    let (out, blocklist) = (folder.path(out), folder.path("list.bin"));
    let settings =
        Settings { out, seed: 3, blocklist, validation_files, counter_limit: Some(COUNTER_LIMIT), pile_size };
    pool::run(&ALL.map(|name| folder.path(name)), &settings).unwrap();
}

/// What must become of some batches.
#[derive(Default)]
struct Expected {
    validation: Vec<[u8; 32]>,
    training: Vec<[u8; 32]>,
    /// For each batch: how many records are blocked, how many are repeats, and
    /// how many of these have a score far away.
    dropped: Vec<[u64; 3]>,
}

/// Works it out in the simplest way: all in memory, one after the other, and
/// with positions compared as text. The batches are in the order in which they
/// are read: first the ones that are kept apart.
fn work_out(batches: &[Vec<Record>], validation_files: usize) -> Expected {
    let blocked: HashSet<String> =
        blocked_positions().iter().map(|pos| as_the_mover_sees_it(&pos.to_fen())).collect();
    let mut first_scores: HashMap<String, i32> = HashMap::new();
    let mut expected = Expected::default();
    for (i, batch) in batches.iter().enumerate() {
        let part = if i < validation_files { &mut expected.validation } else { &mut expected.training };
        let mut dropped = [0; 3];
        for record in batch {
            let position = as_the_mover_sees_it(&record.to_fen());
            let score = i32::from(record.score);
            if blocked.contains(&position) {
                dropped[0] += 1;
            } else if let Some(first) = first_scores.get(&position) {
                dropped[1] += 1;
                dropped[2] += u64::from((first - score).abs() > 100);
            } else {
                first_scores.insert(position, score);
                part.push(record.to_bytes());
            }
        }
        expected.dropped.push(dropped);
    }
    expected
}

#[test]
fn every_position_is_in_the_pool_exactly_once() {
    let folder = Folder::new("batches-once");
    let batches = three_batches(&folder, 6_000);
    let expected = work_out(&batches, 0);
    // Otherwise this would not be much of a test.
    for [blocked, repeats, far_apart] in &expected.dropped {
        assert!(*blocked > 50 && *far_apart > 50 && repeats - far_apart > 200, "{:?}", expected.dropped);
    }

    pool(&folder, "pool.bin", &["--seed", "3"], &ALL).ok();
    // The same with many piles, which need less memory.
    pool_with_piles_of(500, &folder, "piles.bin", 0);

    for out in ["pool.bin", "piles.bin"] {
        assert!(sorted(records(&folder.read(out))) == sorted(expected.training.clone()), "{out}");
        assert!(!folder.path(&format!("{out}.part")).exists());
        let manifest = Manifest::load(&folder.path(&format!("{out}.manifest.txt"))).unwrap();
        for (i, [blocked, repeats, far_apart]) in expected.dropped.iter().enumerate() {
            let number = |what: &str| manifest.number(&format!("input {} {what}", i + 1)).unwrap();
            assert_eq!(number("records"), 6_000);
            assert_eq!(number("dropped, on the block-list"), *blocked);
            assert_eq!(number("dropped, repeats"), *repeats);
            assert_eq!(number("repeats with a score over 100 centipawns away"), *far_apart);
        }
        assert_eq!(manifest.number("records"), Ok(expected.training.len() as u64));
    }
}

#[test]
fn the_size_of_the_piles_is_fixed() {
    // It decides the order of the pool, just as the seed does. With another
    // size, old pools could no longer be made again from their seeds.
    assert_eq!(PILE_SIZE, 2_000_000);
    let folder = Folder::new("batches-piles");
    three_batches(&folder, 1_000);
    pool(&folder, "pool.bin", &["--seed", "3"], &ALL).ok();
    pool_with_piles_of(PILE_SIZE, &folder, "same.bin", 0);
    pool_with_piles_of(500, &folder, "other.bin", 0);
    assert!(folder.read("pool.bin") == folder.read("same.bin"));
    assert!(folder.read("pool.bin") != folder.read("other.bin"));
}

/// A record of this position with this score.
fn scored(fen: &str, score: i32) -> Record {
    Record::from_position(&Position::from_fen(fen).unwrap(), score, 1, 8, SOURCE_STOCKFISH_LABELLED).unwrap()
}

/// The rows of the table on the screen, with single blanks and without the commas
/// in large numbers.
fn rows_of(report: &str) -> Vec<String> {
    report.lines().map(|line| line.replace(',', "").split_whitespace().collect::<Vec<_>>().join(" ")).collect()
}

/// How such a row has to look. The columns: records, blocked, late, repeats, far
/// apart, kept.
fn row_of(name: &str, numbers: &[u64; 6]) -> String {
    format!("{name} {}", numbers.map(|number| number.to_string()).join(" "))
}

#[test]
fn what_counts_as_a_repeat() {
    let folder = Folder::new("batches-repeats");
    blocklist().save(&folder.path("list.bin")).unwrap();
    let castling = "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R w KQkq - 0 1";
    let no_castling = "r3k2r/pppppppp/8/8/8/8/PPPPPPPP/R3K2R w - - 0 30";
    let rook_ahead = "4k3/8/8/8/8/8/8/R3K3 w - - 0 1";
    let rook_ahead_mirrored = "r3k3/8/8/8/8/8/8/4K3 b - - 0 1";
    let rook_behind = "4k3/8/8/8/8/8/8/R3K3 b - - 0 1";
    let first = [scored(castling, 30), scored(rook_ahead, 480)];
    let second = [
        // To the network these two are the board with castling rights. The
        // second one is 100 centipawns away, which is not yet far.
        scored(no_castling, 30),
        scored(no_castling, 130),
        // It is new that Black, a rook behind, is to move here.
        scored(rook_behind, -480),
        // The mirror image is the same position. 101 centipawns are far, in
        // either direction. And so is the lowest score that a batch can hold.
        scored(rook_ahead_mirrored, 580),
        scored(rook_ahead_mirrored, 581),
        scored(rook_ahead, 379),
        scored(rook_ahead, -2_000),
        // What counts is the first score, not the one just before.
        scored(rook_ahead, 480),
    ];
    write_batch(&folder.path("1.bin"), 1, &first);
    write_batch(&folder.path("2.bin"), 2, &second);
    let report = pool(&folder, "pool.bin", &["--seed", "3"], &["2.bin", "1.bin"]).ok().out;
    let kept = [first[0], first[1], second[2]].map(|record| record.to_bytes()).to_vec();
    assert_eq!(sorted(records(&folder.read("pool.bin"))), sorted(kept));
    for (name, row) in [("1.bin", [2, 0, 0, 0, 0, 2]), ("2.bin", [8, 0, 0, 7, 3, 1]), ("all", [10, 0, 0, 7, 3, 3])] {
        assert!(rows_of(&report).contains(&row_of(name, &row)), "no row {row:?} for {name} in:\n{report}");
    }
    assert!(report.contains("70.00% of all records") && report.contains("42.86% of the repeats"), "{report}");
}

#[test]
fn the_pool_depends_on_the_batches_and_the_seed_alone() {
    let folder = Folder::new("batches-seed");
    three_batches(&folder, 2_000);
    // The same files once more, in another folder.
    fs::create_dir(folder.path("copies")).unwrap();
    for name in ALL {
        for name in [name.to_string(), format!("{name}.manifest.txt")] {
            fs::copy(folder.path(&name), folder.path(&format!("copies/{name}"))).unwrap();
        }
    }
    pool(&folder, "1/pool.bin", &["--seed", "3"], &ALL).ok();
    pool(&folder, "2/pool.bin", &["--seed", "3"], &["copies/c.bin", "a.bin", "copies/b.bin"]).ok();
    pool(&folder, "3/pool.bin", &["--seed", "4"], &ALL).ok();
    assert!(folder.read("1/pool.bin") == folder.read("2/pool.bin"));
    assert_eq!(folder.read_text("1/pool.bin.manifest.txt"), folder.read_text("2/pool.bin.manifest.txt"));
    // Another seed: the same records in another order.
    let (three, four) = (records(&folder.read("1/pool.bin")), records(&folder.read("3/pool.bin")));
    assert!(three != four);
    // Not just another order of the same few piles, either.
    let same_place = three.iter().zip(&four).filter(|(a, b)| a == b).count();
    assert!(same_place < 20, "{same_place} of {} records are where they were", three.len());
    assert!(sorted(three) == sorted(four));
}

#[test]
fn a_pool_from_batches_is_really_in_random_order() {
    let folder = Folder::new("batches-order");
    let batches = three_batches(&folder, 6_000);
    // Where each record was. Those that occur twice in the batches are left
    // out, because nobody can tell where they come from.
    let mut places: HashMap<[u8; 32], Vec<usize>> = HashMap::new();
    for (place, record) in batches.iter().flatten().enumerate() {
        places.entry(record.to_bytes()).or_default().push(place);
    }
    // In one pile, in a few, and in as many as there can be.
    for (pile_size, out) in [(1_000_000, "one.bin"), (4_000, "five.bin"), (1, "many.bin")] {
        pool_with_piles_of(pile_size, &folder, out, 0);
        let order: Vec<usize> = records(&folder.read(out))
            .iter()
            .filter_map(|record| match places[record].as_slice() {
                [place] => Some(*place),
                _ => None,
            })
            .collect();
        check_random_order(&order, 18_000);
    }
}

#[test]
fn whole_batches_can_be_kept_apart() {
    let folder = Folder::new("batches-validation");
    let [a, b, c] = three_batches(&folder, 3_000).try_into().unwrap();
    // The last one by name. It is read first, so it loses nothing to the
    // others.
    let expected = work_out(&[c, a, b], 1);
    let report = pool(&folder, "pool.bin", &["--seed", "3", "--validation-files", "1"], &["b.bin", "c.bin", "a.bin"]);
    let report = report.ok().out;

    let all = records(&folder.read("pool.bin"));
    let (training, validation) = all.split_at(all.len() - expected.validation.len());
    assert!(sorted(validation.to_vec()) == sorted(expected.validation.clone()));
    assert!(sorted(training.to_vec()) == sorted(expected.training));
    // It is shuffled, too.
    assert!(validation != expected.validation && validation != sorted(expected.validation));
    // No position is in both parts.
    let seen = |part: &[[u8; 32]]| -> HashSet<String> {
        part.iter().map(|bytes| as_the_mover_sees_it(&Record::from_bytes(bytes).unwrap().to_fen())).collect()
    };
    assert!(seen(training).is_disjoint(&seen(validation)));

    let count = validation.len();
    assert!(report.contains(&format!("(it would be --val {count})\n")), "{report}");
    assert!(report.contains("Kept apart for it: c.bin\n"), "{report}");
    let expected = format!(
        "\nvalidation set, inputs kept apart for it: c.bin\nvalidation set, records at the end: {count}\n\
         validation set, sha256 of these records: {}\npool file: pool.bin\n",
        sha256(validation.as_flattened())
    );
    let manifest = folder.read_text("pool.bin.manifest.txt");
    assert!(manifest.contains(&expected), "{manifest}");

    // Without the option, the report says what the last records are worth.
    let report = pool(&folder, "none.bin", &["--seed", "3"], &["a.bin", "b.bin"]).ok().out;
    assert!(report.contains("Validation set: NONE."), "{report}");
    let manifest = folder.read_text("none.bin.manifest.txt");
    assert!(manifest.contains("\nvalidation set: none, the last records come from the same games"), "{manifest}");
}

/// Two networks can only be compared if both are judged by the same positions.
/// So these must not depend on what the networks were trained on.
#[test]
fn the_validation_set_does_not_depend_on_the_other_batches() {
    let folder = Folder::new("batches-compare");
    three_batches(&folder, 3_000);
    let options = ["--seed", "3", "--validation-files", "1"];
    pool(&folder, "all.bin", &options, &ALL).ok();
    pool(&folder, "fewer.bin", &options, &["b.bin", "c.bin"]).ok();
    pool_with_piles_of(500, &folder, "piles.bin", 1);
    // The records at the end, and what the manifest says about them.
    let validation = |out: &str| {
        let manifest = Manifest::load(&folder.path(&format!("{out}.manifest.txt"))).unwrap();
        let count = manifest.number("validation set, records at the end").unwrap() as usize;
        let hash = manifest.get("validation set, sha256 of these records").unwrap().to_string();
        let mut all = records(&folder.read(out));
        (all.split_off(all.len() - count), hash)
    };
    let expected = validation("all.bin");
    assert!(expected.0.len() > 2_000);
    assert!(validation("fewer.bin") == expected && validation("piles.bin") == expected);
    // All three are different pools.
    let hashes: HashSet<String> = ["all.bin", "fewer.bin", "piles.bin"].map(|out| sha256(&folder.read(out))).into();
    assert_eq!(hashes.len(), 3);
}

#[test]
fn positions_close_to_the_50_move_rule_are_left_out_of_old_batches() {
    let folder = Folder::new("batches-late");
    blocklist().save(&folder.path("list.bin")).unwrap();
    // Stockfish was told the real counter in a, b and d, but not in c.
    let mut games: Vec<(Vec<Record>, Vec<u32>)> = (1..=4).map(long_games).collect();
    let names = ["a.bin", "b.bin", "c.bin", "d.bin"];
    // Different numbers of blocked positions, so that no two columns of the table
    // on the screen are the same.
    for (batch, blocked) in [(0, 7), (1, 5), (2, 4), (3, 2)] {
        games[batch].0.extend(blocked_positions()[..blocked].iter().map(|pos| scored(&pos.to_fen(), 0)));
        games[batch].1.extend(vec![0; blocked]);
    }
    for (i, name) in names.iter().enumerate() {
        write_batch(&folder.path(name), i as u64, &games[i].0);
    }
    let new = told_0(&folder.read_text("c.bin.manifest.txt"));
    folder.write("c.bin.manifest.txt", new);

    // d is the last one by name, so it is kept apart, stays as it is, and is read
    // first. Then comes c, because its scores are better.
    let order = [3, 2, 0, 1];
    let make = |out: &str, more: &[&str]| {
        let options = [&["--seed", "3", "--validation-files", "1"], more].concat();
        pool(&folder, out, &options, &names).ok().out
    };
    let check = |out: &str, report: &str, limit: Option<u32>| {
        let is_late = |i: usize, count: u32| i < 2 && limit.is_some_and(|limit| count >= limit);
        let left = order.map(|i| {
            let (records, counts) = &games[i];
            let left = records.iter().zip(counts).filter(|(_, count)| !is_late(i, **count));
            left.map(|(record, _)| *record).collect::<Vec<Record>>()
        });
        // Late positions go first, and repeats are looked for in the rest.
        let expected = work_out(&left, 1);
        let all = records(&folder.read(out));
        let (training, validation) = all.split_at(expected.training.len());
        assert!(sorted(training.to_vec()) == sorted(expected.training), "{out}");
        assert!(sorted(validation.to_vec()) == sorted(expected.validation), "{out}");
        let manifest = Manifest::load(&folder.path(&format!("{out}.manifest.txt"))).unwrap();
        let rows = rows_of(report);
        let mut all = [0; 6];
        for (number, i) in order.into_iter().enumerate().map(|(at, i)| (at + 1, i)) {
            let dropped = games[i].0.len() - left[number - 1].len();
            assert_eq!(manifest.get(&format!("input {number}")), Ok(names[i]));
            let told = if i == 2 { "always 0" } else { "the real one" };
            assert_eq!(manifest.get(&format!("input {number} 50-move counter that the teacher was told")), Ok(told));
            let line = format!("input {number} dropped, too close to the 50-move rule");
            assert_eq!(manifest.number(&line), Ok(dropped as u64), "{out}: {}", names[i]);

            // The table on the screen says the same. Its columns: records, blocked,
            // late, repeats, far apart, kept.
            let [blocked, repeats, far_apart] = expected.dropped[number - 1];
            let kept = left[number - 1].len() as u64 - blocked - repeats;
            let row = [games[i].0.len() as u64, blocked, dropped as u64, repeats, far_apart, kept];
            assert!(rows.contains(&row_of(names[i], &row)), "no row {row:?} for {} in:\n{report}", names[i]);
            all.iter_mut().zip(row).for_each(|(sum, number)| *sum += number);
        }
        assert!(rows.contains(&row_of("all", &all)), "no row {all:?} in:\n{report}");
        let [records, _, late, repeats, ..] = all;
        assert_eq!(manifest.number("dropped in all, too close to the 50-move rule"), Ok(late));
        let share = |part: u64| format!("{:.2}%", 100.0 * part as f64 / records as f64);
        assert!(report.contains(&format!("shows the network the same position: {} of all records", share(repeats))), "{report}");
        (late, share(late))
    };

    let report = make("usual.bin", &[]);
    let (late, share) = check("usual.bin", &report, Some(40));
    let text = format!("40 half-moves or more, and the teacher was told so: {share} of\n");
    assert!(report.contains(&text), "no '{text}' in:\n{report}");
    make("forty.bin", &["--counter-limit", "40"]);
    assert!(folder.read("usual.bin") == folder.read("forty.bin"));
    let (late_from_20, _) = check("twenty.bin", &make("twenty.bin", &["--counter-limit", "20"]), Some(20));
    assert!(late > 100 && late_from_20 > late + 100, "{late} and {late_from_20}");
    // Old pools were made without a limit.
    let report = make("none.bin", &["--counter-limit", "none"]);
    assert_eq!(check("none.bin", &report, None).0, 0);
    assert!(report.contains("late       not looked for, because of --counter-limit none"), "{report}");
}

/// The count is followed through every batch by itself. Every record takes part in
/// it, also one that is dropped because of the block-list.
#[test]
fn the_50_move_count_begins_again_with_every_batch() {
    let folder = Folder::new("batches-count");
    blocklist().save(&folder.path("list.bin")).unwrap();
    // The same pawns and as many pieces, first in one batch and then in the next.
    // Between the two lie 60 half-moves, but they are not from the same game.
    let first = scored("4k3/7p/8/8/8/8/P7/R3K3 w - - 0 10", 1);
    let later = scored("4k3/7p/8/8/8/8/P7/1R2K3 w - - 0 40", 2);
    // After 39 half-moves of the second game, and after 40.
    let after_39 = scored("4k3/7p/8/8/8/8/P7/2R1K3 b - - 0 59", 3);
    let after_40 = scored("4k3/7p/8/8/8/8/P7/3RK3 w - - 0 60", 4);
    // The starting position is on the list. The other one comes 48 half-moves
    // later, and no pawn has moved.
    let blocked = scored("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1", 5);
    let after_blocked = scored("rnbqkb1r/pppppppp/5n2/8/8/5N2/PPPPPPPP/RNBQKB1R w KQkq - 0 25", 6);
    write_batch(&folder.path("a.bin"), 1, &[first]);
    write_batch(&folder.path("b.bin"), 2, &[later, after_39, after_40]);
    write_batch(&folder.path("c.bin"), 3, &[blocked, after_blocked]);

    let report = pool(&folder, "pool.bin", &["--seed", "3"], &ALL).ok().out;
    let kept = [first, later, after_39].map(|record| record.to_bytes()).to_vec();
    assert_eq!(sorted(records(&folder.read("pool.bin"))), sorted(kept), "{report}");
    for (name, row) in [("a.bin", [1, 0, 0, 0, 0, 1]), ("b.bin", [3, 0, 1, 0, 0, 2]), ("c.bin", [2, 1, 1, 0, 0, 0])] {
        assert!(rows_of(&report).contains(&row_of(name, &row)), "no row {row:?} for {name} in:\n{report}");
    }
}

/// Stockfish moves its scores towards 0 as the 50-move rule comes near, if it is
/// told the count. So if a position has two scores, the better one is from a batch
/// in which it was always told 0.
#[test]
fn a_score_given_without_the_50_move_count_is_preferred() {
    let folder = Folder::new("batches-better-score");
    blocklist().save(&folder.path("list.bin")).unwrap();
    let position = |number: u64, score: i32| scored(&numbered(number, "w"), score);
    // Position 1 is in all four batches that are trained on, 2 only in old ones,
    // and 3 in an old one before it is in a new one. Position 4 is in a new one and
    // in the last batch by name, which is kept apart.
    for (seed, name, records) in [
        (1, "a.bin", vec![position(1, 10), position(2, 50)]),
        (2, "b.bin", vec![position(1, 20), position(4, 90)]),
        (3, "c.bin", vec![position(1, 30), position(2, 60), position(3, 70)]),
        (4, "d.bin", vec![position(1, 40), position(3, 80)]),
        (5, "e.bin", vec![position(4, 100)]),
    ] {
        write_batch(&folder.path(name), seed, &records);
    }
    for new in ["b.bin.manifest.txt", "d.bin.manifest.txt"] {
        folder.write(new, told_0(&folder.read_text(new)));
    }

    let batches = ["a.bin", "b.bin", "c.bin", "d.bin", "e.bin"];
    let report = pool(&folder, "pool.bin", &["--seed", "3", "--validation-files", "1"], &batches).ok().out;
    // Among batches of the same kind the first one by name decides. And nothing is
    // ever taken away from the batch that is kept apart.
    let all = records(&folder.read("pool.bin"));
    let (training, validation) = all.split_at(all.len() - 1);
    let kept = [position(1, 20), position(2, 50), position(3, 80)].map(|record| record.to_bytes()).to_vec();
    assert_eq!(sorted(training.to_vec()), sorted(kept), "{report}");
    assert_eq!(validation, [position(4, 100).to_bytes()]);
    let manifest = Manifest::load(&folder.path("pool.bin.manifest.txt")).unwrap();
    let order: Vec<&str> = (1..=5).map(|number| manifest.get(&format!("input {number}")).unwrap()).collect();
    assert_eq!(order, ["e.bin", "b.bin", "d.bin", "a.bin", "c.bin"]);
}

/// Board number `number`: the two kings, and pawns that show the number. A
/// white pawn on a2 stands for 1, one on b2 for 2, and so on up to 128 on h2.
/// A black pawn on a7 stands for 256, one on b7 for 512, and so on.
fn numbered(number: u64, side_to_move: &str) -> String {
    let rank = |bits: u64, pawn: char| -> String {
        (0..8).map(|file| if bits >> file & 1 == 1 { pawn } else { '1' }).collect()
    };
    format!("4k3/{}/8/8/8/8/{}/4K3 {side_to_move} - - 0 1", rank(number >> 8, 'p'), rank(number, 'P'))
}

/// The other tests cannot see small faults, such as two piles that are always
/// shuffled in the same way. So here is a whole pool whose right answer was
/// worked out by another program. That one is in Python, was written from the
/// comments in `pool.rs` and the published recipes named in `rng.rs`, and
/// shares no code with this one. It made its own copy of the batches, too.
///
/// If this test fails after a change that was meant, old pools can no longer
/// be made again from their seeds. That has to be said wherever they are used.
#[test]
fn a_small_pool_from_batches_comes_out_as_worked_out_elsewhere() {
    let folder = Folder::new("batches-known");
    // Some boards occur twice, some of these mirrored, and three are blocked.
    let made = (0..1_200u64).map(|i| {
        let side_to_move = if i % 7 < 3 { "b" } else { "w" };
        let record = Record {
            score: (i * 37 % 2_001) as i16 - 1_000,
            result: (i % 3) as u8,
            fullmove: (i % 100) as u16,
            ..scored(&numbered(i * i % 1_021, side_to_move), 0)
        };
        if i % 5 == 0 { mirror(&record) } else { record }
    });
    let made: Vec<Record> = made.collect();
    write_batch(&folder.path("c.bin"), 1, &made[..500]);
    write_batch(&folder.path("b.bin"), 2, &made[500..1_000]);
    write_batch(&folder.path("a.bin"), 3, &made[1_000..]);
    let blocked = [4, 9, 25].map(|number| numbered(number, "w")).map(|fen| [mirrored(&fen), fen]).concat();
    let keys = blocked.iter().map(|fen| position_key(&Position::from_fen(fen).unwrap()).unwrap()).collect();
    BlockList::from_keys(keys).save(&folder.path("list.bin")).unwrap();

    let settings = Settings {
        out: folder.path("pool.bin"),
        seed: 5,
        blocklist: folder.path("list.bin"),
        validation_files: 1,
        // This pool is older than the limit.
        counter_limit: None,
        pile_size: 150,
    };
    let report = pool::run(&ALL.map(|name| folder.path(name)), &settings).unwrap();
    let pool = folder.read("pool.bin");
    let scores: Vec<i16> = pool.chunks(32).take(10).map(|r| i16::from_le_bytes([r[24], r[25]])).collect();
    assert_eq!(scores, [114, -49, -965, 925, -934, -684, -364, 537, -623, -632], "{report}");
    assert_eq!(pool.len(), 966 * 32);
    assert_eq!(sha256(&pool), "9b46aa7e261117be833545f09f9a7d3ba54ff478d82965eaebc3c82f25588b74");
}

/// All values on lines of this name, found by the rules of tal-train: the name
/// is what stands before the first ':' or '='.
fn as_the_trainer_reads_it<'a>(manifest: &'a str, name: &str) -> Vec<&'a str> {
    let lines = manifest.lines().filter_map(|line| line.split_once([':', '=']));
    lines.filter(|(found, _)| found.trim() == name).map(|(_, value)| value.trim()).collect()
}

#[test]
fn the_manifest_says_where_everything_came_from() {
    let folder = Folder::new("batches-manifest");
    three_batches(&folder, 2_000);
    // One batch with Tal's own scores, and one from the next version of
    // tal-gen, which was given its files with all their folders. In that one,
    // Tal played with a network.
    let own: Vec<Record> =
        sample_records(4, 1_000).iter().map(|record| Record { source: SOURCE_TAL_SELFPLAY, ..*record }).collect();
    write_batch(&folder.path("d.bin"), 4, &own);
    let lines = folder.read_text("d.bin.manifest.txt");
    let lines = lines.lines().filter(|line| !line.starts_with("label_")).collect::<Vec<_>>().join("\n");
    let own_scores = "label_engine = none (the scores are Tal's own)\nopening_half_moves = 8";
    folder.write("d.bin.manifest.txt", lines.replace("opening_half_moves = 8", own_scores));
    let text = folder.read_text("c.bin.manifest.txt");
    let hand_typed = "hand-typed (material + piece-square tables)";
    let network = "network /home/ann/nets/one.talnet, checksum 21446cf9104a8847";
    folder.write("c.bin.manifest.txt", newer(&text).replace(hand_typed, network));

    let report = pool(&folder, "pool.bin", &["--seed", "3"], &["a.bin", "b.bin", "c.bin", "d.bin"]).ok().out;
    assert!(report.contains("WARNING: the scores come from more than one teacher."), "{report}");
    // The same teacher with two depths is no reason for a warning.
    let shallow: Vec<Record> = sample_records(5, 300).iter().map(|record| Record { depth: 6, ..*record }).collect();
    write_batch(&folder.path("e.bin"), 5, &shallow);
    let lines = folder.read_text("e.bin.manifest.txt").replace("label_depth = 8", "label_depth = 6");
    folder.write("e.bin.manifest.txt", lines);
    let report = pool(&folder, "same.bin", &["--seed", "3"], &["a.bin", "e.bin"]).ok().out;
    assert!(!report.contains("WARNING"), "{report}");
    let depths = "Scores from: stockfish (id name Stockfish 19) at depth 6, and stockfish (id name Stockfish 19) at depth 8\n";
    assert!(report.contains(depths), "{report}");
    let text = folder.read_text("pool.bin.manifest.txt");
    let manifest = Manifest::from_text(&text).unwrap();
    assert!(text.starts_with("[pool]\nstatus: VALID\nprogram: tal-data 0."), "{text}");
    let pool = folder.read("pool.bin");
    let hash_of = |name: &str| sha256(&folder.read(name));
    let stockfish = "stockfish (id name Stockfish 19) at depth 8";
    for (name, value) in [
        ("seed", "3"),
        ("block-list file", "list.bin"),
        ("block-list keys", &blocklist().len().to_string()),
        ("block-list sha256", &hash_of("list.bin")),
        ("limit for the 50-move counter", "40 half-moves, where the teacher was told the real counter"),
        ("input files", "4"),
        ("input 1", "a.bin"),
        ("input 1 made by", "tal-gen 0.2.0-dev selfplay, seed 1"),
        ("input 1 program commit", "not recorded"),
        ("input 1 evaluation", "hand-typed (material + piece-square tables)"),
        ("input 1 block-list checksum", "6e2a463b2220b146"),
        ("input 1 scored by", stockfish),
        ("input 1 50-move counter that the teacher was told", "the real one"),
        ("input 1 bytes", "64000"),
        ("input 1 sha256", &hash_of("a.bin")),
        ("input 1 manifest sha256", &hash_of("a.bin.manifest.txt")),
        ("input 1 records", "2000"),
        ("input 3", "c.bin"),
        ("input 3 made by", "tal-gen 0.2.0-dev selfplay, seed 3"),
        ("input 3 program commit", "be09b1e plus changes"),
        ("input 3 evaluation", "network one.talnet, checksum 21446cf9104a8847"),
        ("input 3 scored by", stockfish),
        ("input 3 manifest sha256", &hash_of("c.bin.manifest.txt")),
        ("input 4", "d.bin"),
        ("input 4 scored by", "Tal itself"),
        ("input 4 sha256", &hash_of("d.bin")),
        ("input 4 records", "1000"),
        ("records in all inputs", "7000"),
        ("pool file", "pool.bin"),
        ("bytes", &pool.len().to_string()),
        ("sha256", &sha256(&pool)),
    ] {
        assert_eq!(manifest.get(name), Ok(value));
    }

    // The numbers fit each other and the file.
    let number = |name: &str| manifest.number(name).unwrap();
    for (what, in_all) in [
        ("dropped, on the block-list", "dropped in all, on the block-list"),
        ("dropped, too close to the 50-move rule", "dropped in all, too close to the 50-move rule"),
        ("dropped, repeats", "dropped in all, repeats"),
        ("repeats with a score over 100 centipawns away", "repeats in all with a score over 100 centipawns away"),
    ] {
        assert_eq!((1..=4).map(|i| number(&format!("input {i} {what}"))).sum::<u64>(), number(in_all));
    }
    let left = 7_000 - number("dropped in all, on the block-list") - number("dropped in all, repeats");
    assert_eq!((left, left), (number("records"), pool.len() as u64 / 32));
    // The places of these fields are fixed by the design, section 5.1.
    let count = |place: usize, value: u8| pool.chunks(32).filter(|record| record[place] == value).count() as u64;
    for (name, expected) in [
        ("records scored by Tal itself, source 2", count(31, 2)),
        ("records scored by Stockfish, source 3", count(31, 3)),
        ("records with White to move", count(27, 0)),
        ("records with Black to move", count(27, 1)),
        ("records in which the side to move lost", count(26, 0)),
        ("records in which the side to move drew", count(26, 1)),
        ("records in which the side to move won", count(26, 2)),
    ] {
        assert!(expected > 100, "{name}");
        assert_eq!(number(name), expected, "{name}");
    }

    // The trainer finds the pool's own lines, and nothing it could take for
    // them.
    assert_eq!(as_the_trainer_reads_it(&text, "status"), ["VALID"]);
    assert_eq!(as_the_trainer_reads_it(&text, "bytes"), [pool.len().to_string()]);
    assert_eq!(as_the_trainer_reads_it(&text, "sha256"), [sha256(&pool)]);
    for name in ["data_bytes", "data_checksum_fnv1a"] {
        assert!(as_the_trainer_reads_it(&text, name).is_empty(), "{name}");
    }
    // It ends up in public. Folder names could hold the name of a person.
    assert!(!text.contains('/') && !text.contains("ann"), "{text}");
}

#[test]
fn no_blocked_position_gets_into_a_pool() {
    let folder = Folder::new("batches-stats");
    three_batches(&folder, 2_000);
    let stats = |name: &str| tal_data(&["stats", &folder.arg(name), "--blocklist", &folder.arg("list.bin")], b"");
    stats("a.bin").failed(1, "hold a position that is on the block-list");
    pool(&folder, "pool.bin", &["--seed", "3"], &ALL).ok();
    let report = stats("pool.bin").ok().out;
    assert!(report.contains("\nOn the block-list: 0\n"), "{report}");
}

/// Makes three batches, lets `spoil` do something to them, and checks that no
/// pool is made of them and nothing is left behind.
#[track_caller]
fn refused(name: &str, spoil: impl Fn(&Folder), batches: &[&str], clue: &str) {
    let folder = Folder::new(name);
    three_batches(&folder, 300);
    spoil(&folder);
    pool(&folder, "pool.bin", &["--seed", "3"], batches).failed(1, clue);
    for file in ["pool.bin", "pool.bin.part", "pool.bin.manifest.txt"] {
        assert!(!folder.path(file).exists(), "{file} was left behind");
    }
}

/// Changes the data of batch b. Its manifest stays as it is.
fn data(change: impl Fn(&mut Vec<u8>)) -> impl Fn(&Folder) {
    move |folder| {
        let mut data = folder.read("b.bin");
        change(&mut data);
        folder.write("b.bin", data);
    }
}

/// Changes the data of batch b and makes its manifest again, so that it fits.
fn whole_batch(change: impl Fn(&mut Vec<u8>)) -> impl Fn(&Folder) {
    move |folder| {
        let mut data = folder.read("b.bin");
        change(&mut data);
        folder.write("b.bin.manifest.txt", manifest("b.bin", 2, &data));
        folder.write("b.bin", data);
    }
}

/// Replaces a piece of the manifest of batch b.
fn manifest_line(old: &str, new: &str) -> impl Fn(&Folder) {
    let (old, new) = (old.to_string(), new.to_string());
    move |folder| {
        let text = folder.read_text("b.bin.manifest.txt");
        assert_eq!(text.matches(&old).count(), 1, "{old}");
        folder.write("b.bin.manifest.txt", text.replace(&old, &new));
    }
}

#[test]
fn batches_that_are_not_finished_are_refused() {
    let nothing = |_: &Folder| {};
    let unfinished = |folder: &Folder| {
        for ending in ["", ".manifest.txt"] {
            fs::rename(folder.path(&format!("b.bin{ending}")), folder.path(&format!("b.bin.part{ending}"))).unwrap();
        }
    };
    refused("batches-part", unfinished, &["a.bin", "b.bin.part"], "b.bin.part is not finished");
    refused("batches-missing", nothing, &["a.bin", "x.bin"], "cannot read");
    let alone = |folder: &Folder| fs::remove_file(folder.path("b.bin.manifest.txt")).unwrap();
    refused("batches-alone", alone, &ALL, "nothing shows whether b.bin is complete");

    // Manifests that do not say that all went well.
    refused("batches-status", manifest_line("games = 3000\n", "games = 3000\nstatus = INVALID\n"), &ALL, "INVALID");
    refused("batches-games", manifest_line("\ngames = 3000", "\ngames = 4000"), &ALL, "(3000, not 4000)");
    refused("batches-wins", manifest_line("white_wins = 1417", "white_wins = 1416"), &ALL, "do not add up");
    refused("batches-lost", manifest_line("dropped_in_check = 31263", "dropped_in_check = 1"), &ALL, "do not add up");
    refused("batches-old", manifest_line("tal-gen 0.2.0-dev selfplay", "something else"), &ALL, "made by");
    // A manifest that breaks off.
    let cut = |folder: &Folder| {
        let text = folder.read_text("b.bin.manifest.txt");
        folder.write("b.bin.manifest.txt", &text[..text.len() / 2]);
    };
    refused("batches-cut", cut, &ALL, "b.bin.manifest.txt: ");
    let empty = |folder: &Folder| folder.write("b.bin.manifest.txt", "");
    refused("batches-empty", empty, &ALL, "there is no line 'program'");
    let not_text = |folder: &Folder| folder.write("b.bin.manifest.txt", [0xff, 0xfe]);
    refused("batches-not-text", not_text, &ALL, "not a text file");
    let nothing_saved = whole_batch(|data| data.clear());
    refused("batches-nothing", nothing_saved, &ALL, "the batch is empty");
}

#[test]
fn damaged_batches_are_refused() {
    refused("batches-bytes", data(|data| data.truncate(500)), &ALL, "not a whole number of 32-byte records");
    refused("batches-short", data(|data| data.truncate(320)), &ALL, "it speaks of 300 records, but b.bin holds 10");
    // A changed score is still a score. Only the checksum shows it.
    refused("batches-changed", data(|data| data[32 * 7 + 24] ^= 1), &ALL, "not the data its manifest describes");
    // The last record too.
    refused("batches-last", data(|data| data[32 * 299 + 24] ^= 1), &ALL, "not the data its manifest describes");
    // The manifest of another batch, with the same number of records.
    let swapped = |folder: &Folder| {
        fs::copy(folder.path("a.bin.manifest.txt"), folder.path("b.bin.manifest.txt")).unwrap();
    };
    refused("batches-swapped", swapped, &ALL, "not the data its manifest describes");
}

#[test]
fn records_that_make_no_sense_are_refused() {
    // Here the manifest fits. So the program that made the data did something
    // wrong.
    let with_second_record = |change: fn(&mut [u8])| {
        whole_batch(move |data| {
            let record = &mut data[32..64];
            record.copy_from_slice(&scored("4k3/8/8/8/8/8/8/R3K3 w - - 0 1", 480).to_bytes());
            change(record);
        })
    };
    // The pieces are half-bytes, from byte 8 on: White's rook and king, then
    // Black's king. A king is 5, and 8 more if it is Black's.
    let unknown_piece = with_second_record(|record| record[8] |= 7);
    refused("batches-piece", unknown_piece, &ALL, "b.bin, record 2: record has an unknown piece kind");
    let two_kings = with_second_record(|record| record[8] = 5 | 5 << 4);
    refused("batches-kings", two_kings, &ALL, "b.bin: record 2: White has 2 kings and Black has 1");
    let black_queen = with_second_record(|record| record[9] = 4 | 8);
    refused("batches-no-king", black_queen, &ALL, "b.bin: record 2: White has 1 kings and Black has 0");
    let source = with_second_record(|record| record[31] = SOURCE_TAL_SELFPLAY);
    refused("batches-source", source, &ALL, "record 2: its source is 2, but the manifest means source 3");
    let result = with_second_record(|record| record[26] = RESULT_UNKNOWN);
    refused("batches-result", result, &ALL, "record 2: the result of the game is missing");
    let depth = with_second_record(|record| record[30] = 7);
    refused("batches-depth", depth, &ALL, "record 2: its depth is 7, but the manifest says depth 8");
    let too_high = with_second_record(|record| record[24..26].copy_from_slice(&2_001i16.to_le_bytes()));
    refused("batches-high", too_high, &ALL, "record 2: its score is 2001 centipawns, but the manifest says");
    let too_low = with_second_record(|record| record[24..26].copy_from_slice(&i16::MIN.to_le_bytes()));
    refused("batches-low", too_low, &ALL, "record 2: its score is -32768 centipawns, but the manifest says");

    // Without a change, there is nothing wrong with this record.
    let folder = Folder::new("batches-sense");
    three_batches(&folder, 300);
    with_second_record(|_| {})(&folder);
    pool(&folder, "pool.bin", &["--seed", "3"], &ALL).ok();
}

#[test]
fn scores_that_do_not_fit_the_games_are_refused() {
    // The file, its checksum and its manifest are all in order here. But the
    // program that wrote it had a mistake in it.
    let folder = Folder::new("batches-wrong-side");
    three_batches(&folder, 6_000);
    let good = folder.read("b.bin");
    let spoil = |change: fn(&Record) -> i16| {
        let mut data = good.clone();
        for bytes in data.chunks_mut(32) {
            let score = change(&Record::from_bytes((&*bytes).try_into().unwrap()).unwrap());
            bytes[24..26].copy_from_slice(&score.to_le_bytes());
        }
        folder.write("b.bin.manifest.txt", manifest("b.bin", 2, &data));
        folder.write("b.bin", data);
        pool(&folder, "pool.bin", &["--seed", "3"], &ALL)
    };
    spoil(|record| -record.score).failed(1, "b.bin: the scores do not fit the games");
    // From White's point of view, half of them are still right.
    let from_whites_side = |record: &Record| if record.side_to_move().idx() == 0 { record.score } else { -record.score };
    spoil(from_whites_side).failed(1, "b.bin: the scores do not fit the games");
    assert!(!folder.path("pool.bin").exists() && !folder.path("pool.bin.part").exists());
    spoil(|record| record.score).ok();
}

#[test]
fn a_batch_given_twice_is_refused() {
    let nothing = |_: &Folder| {};
    refused("batches-twice", nothing, &["a.bin", "b.bin", "a.bin"], "two of the batches are called a.bin");
    refused("batches-spelling", nothing, &["a.bin", "./a.bin"], "two of the batches are called a.bin");
    // A copy under another name.
    let copy = |folder: &Folder| {
        fs::copy(folder.path("a.bin"), folder.path("z.bin")).unwrap();
        fs::copy(folder.path("a.bin.manifest.txt"), folder.path("z.bin.manifest.txt")).unwrap();
    };
    refused("batches-copy", copy, &["z.bin", "b.bin", "a.bin"], "a.bin and z.bin hold exactly the same data");
    // Two batches with the same name are told apart by nothing in the pool's
    // manifest.
    let other = |folder: &Folder| write_batch(&folder.path("other/a.bin"), 9, &sample_records(9, 300));
    refused("batches-same-name", other, &["a.bin", "other/a.bin"], "two of the batches are called a.bin");
}

#[test]
fn a_list_that_does_not_protect_the_test_is_refused() {
    let missing = |folder: &Folder| fs::remove_file(folder.path("list.bin")).unwrap();
    refused("batches-no-list", missing, &ALL, "cannot read");
    let empty = |folder: &Folder| BlockList::empty().save(&folder.path("list.bin")).unwrap();
    refused("batches-empty-list", empty, &ALL, "is an empty block-list");
    let old = |folder: &Folder| {
        let start = position_key(&Position::startpos()).unwrap();
        BlockList::from_keys(vec![start]).save(&folder.path("list.bin")).unwrap();
    };
    refused("batches-old-list", old, &ALL, "lacks the mirror images");
}

#[test]
fn a_pool_without_records_to_train_on_is_refused() {
    let folder = Folder::new("batches-too-few");
    blocklist().save(&folder.path("list.bin")).unwrap();
    let on_the_list: Vec<Record> = blocked_positions().iter().map(|pos| scored(&pos.to_fen(), 0)).collect();
    let good = [scored("4k3/8/8/8/8/8/8/R3K3 w - - 0 1", 480)];
    write_batch(&folder.path("blocked.bin"), 1, &on_the_list);
    write_batch(&folder.path("good.bin"), 2, &good);
    // The same position as the only other one, so nothing is left of it.
    write_batch(&folder.path("same.bin"), 3, &[Record { score: 470, ..good[0] }]);
    // The last batch by name, but it is all on the block-list.
    write_batch(&folder.path("useless.bin"), 4, &on_the_list[1..]);
    let run = |validation_files: &str, batches: &[&str]| {
        pool(&folder, "pool.bin", &["--seed", "3", "--validation-files", validation_files], batches)
    };
    run("0", &["blocked.bin"]).failed(1, "no record is left to train on");
    run("1", &["good.bin", "same.bin"]).failed(1, "no record is left to train on");
    run("1", &["useless.bin", "good.bin"]).failed(1, "no record is left for the validation set");
    run("2", &["blocked.bin", "good.bin"]).failed(1, "2 of 2 batches are to be kept apart");
    run("9", &["blocked.bin", "good.bin"]).failed(1, "9 of 2 batches are to be kept apart");
    assert!(!folder.path("pool.bin").exists() && !folder.path("pool.bin.part").exists());
    run("0", &["blocked.bin", "good.bin"]).ok();
    assert_eq!(folder.read("pool.bin"), good[0].to_bytes());
}

#[test]
fn a_pool_from_batches_never_overwrites_anything() {
    let folder = Folder::new("batches-overwrite");
    three_batches(&folder, 300);
    pool(&folder, "pool.bin", &["--seed", "3"], &ALL).ok();
    let before = (folder.read("pool.bin"), folder.read("pool.bin.manifest.txt"));
    pool(&folder, "pool.bin", &["--seed", "4"], &ALL).failed(1, "already exists");
    assert!((folder.read("pool.bin"), folder.read("pool.bin.manifest.txt")) == before);
    // A manifest alone, and what an interrupted run left behind.
    folder.write("one.bin.manifest.txt", "a note");
    pool(&folder, "one.bin", &["--seed", "3"], &ALL).failed(1, "already exists");
    assert_eq!(folder.read_text("one.bin.manifest.txt"), "a note");
    folder.write("two.bin.part", "half a pool");
    pool(&folder, "two.bin", &["--seed", "3"], &ALL).failed(1, "delete this file and start again");
    assert_eq!(folder.read_text("two.bin.part"), "half a pool");
    assert!(!folder.path("one.bin").exists() && !folder.path("two.bin").exists());
    // The batches themselves are still what they were.
    pool(&folder, "a.bin", &["--seed", "3"], &["b.bin", "c.bin"]).failed(1, "already exists");
    pool(&folder, "again.bin", &["--seed", "3"], &ALL).ok();
    assert!(folder.read("again.bin") == before.0);
}

#[test]
fn a_wrong_command_line_for_a_pool_is_refused() {
    let folder = Folder::new("batches-usage");
    three_batches(&folder, 300);
    let (out, list, batch) = (folder.arg("pool.bin"), folder.arg("list.bin"), folder.arg("a.bin"));
    let run = |line: &[&str]| tal_data(&[&["pool"], line].concat(), b"");
    run(&["--out", &out, "--blocklist", &list, &batch]).failed(2, "--seed is required");
    run(&["--out", &out, "--seed", "3", &batch]).failed(2, "--blocklist is required");
    run(&["--blocklist", &list, "--seed", "3", &batch]).failed(2, "--out is required");
    let good = ["--out", &out, "--blocklist", &list, "--seed", "3"];
    run(&good).failed(2, "missing: the batch files made by tal-gen");
    run(&[&good[..], &["--validation-files", "some", &batch]].concat()).failed(2, "--validation-files needs a whole");
    run(&[&good[..], &["--counter-limit", "some", &batch]].concat()).failed(2, "--counter-limit needs a whole");
    run(&[&good[..], &["--counter-limit", "0", &batch]].concat()).failed(2, "To drop none, say 'none'");
    run(&[&good[..], &["--pile-size", "5", &batch]].concat()).failed(2, "unknown option --pile-size");
    run(&["--out", &out, "--blocklist", &list, "--seed", "x", &batch]).failed(2, "--seed needs a whole number");
    assert!(!folder.path("pool.bin").exists());
    run(&[&good[..], &[&batch]].concat()).ok();
}
