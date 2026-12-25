//! Makes batches of self-play positions like those of tal-gen: a file of
//! records and the manifest next to it.
//!
//! tal-gen is another program, with tests of its own. What matters here is
//! what its manifests look like. So this one is not made up. It is what
//! tal-gen wrote on 23 December 2026 for the first batch of training data
//! (seed 1001), word for word. Only the numbers that depend on the data have
//! become blanks to fill in.

use std::fs;
use std::path::Path;

use tal_core::movegen::legal_moves;
use tal_core::nnue::checksum;
use tal_core::position::Position;
use tal_data::manifest::{bare_name, beside};
use tal_data::record::{Record, RECORD_BYTES, SOURCE_STOCKFISH_LABELLED};
use tal_data::rng::Rng;

const REAL_MANIFEST: &str = "\
# How this file of training positions was made. Written by tal-gen.
# The positions are 32 bytes each (docs/phase2-design.md, section 5.1), in the
# order the games were played. They are not shuffled.

# ---- Settings ----
program = tal-gen 0.2.0-dev selfplay
out = data/selfplay/{name}
games = 3000
seed = {seed}
nodes = 5000
hash_mb = 16
evaluation = hand-typed (material + piece-square tables)
search_switches = Features { quiescence: true, hash_table: true, move_ordering: true, null_move: false, late_move_reductions: false, reverse_futility: false, aspiration: false, see: false }
# The number of threads does not change the data.
threads = 3
blocklist = data/blocklist.bin
blocklist_positions = 164195
blocklist_checksum = 6e2a463b2220b146
# The scores and depths in the data are this engine's, not Tal's.
label_engine = stockfish
label_engine_name_line = id name Stockfish 19
label_depth = 8
label_threads = 1
label_hash_mb = 16
label_timeout_seconds = 60

# ---- Fixed rules (docs/phase2-design.md, section 5.7) ----
opening_half_moves = 8
opening_limit_centipawns = 300
max_half_moves = 400
score_limit_centipawns = 2000

# ---- Games ----
games_played = 3000
white_wins = 1417
black_wins = 1155
draws = 428
ended_checkmate = 2572
ended_stalemate = 3
ended_fifty_move_rule = 65
ended_repetition = 278
ended_insufficient_material = 82
ended_length_limit = 0
# Lengths are in half-moves and include the random opening moves.
half_moves_total = {half_moves}
half_moves_per_game = 121.4
# Random openings thrown away and drawn again.
openings_refused_game_over = 1
openings_refused_beyond_limit = 338
openings_refused_search_too_short = 0

# ---- Positions ----
# Considered: every position in which Tal chose a move. Each one was saved, or
# dropped and counted once, under the first of these rules that it broke.
positions_considered = {considered}
positions_saved = {saved}
dropped_in_check = 31263
dropped_capture_or_promotion = 65262
dropped_search_too_short = 30
dropped_mate_score = 6741
dropped_score_beyond_limit = 1578
dropped_blocklist = 0
dropped_label_mate_score = 2467
dropped_label_score_beyond_limit = 32

# ---- The data file ----
data_bytes = {bytes}
data_checksum_fnv1a = {checksum}
";

/// In that batch, this many positions were not saved, and so many half-moves
/// were random opening moves: 8 in each of 3,000 games.
const DROPPED: usize = 31_263 + 65_262 + 30 + 6_741 + 1_578 + 2_467 + 32;
const OPENING_MOVES: usize = 24_000;

/// A manifest that fits this data.
pub fn manifest(name: &str, seed: u64, data: &[u8]) -> String {
    let saved = data.len() / RECORD_BYTES;
    REAL_MANIFEST
        .replace("{name}", name)
        .replace("{seed}", &seed.to_string())
        .replace("{half_moves}", &(saved + DROPPED + OPENING_MOVES).to_string())
        .replace("{considered}", &(saved + DROPPED).to_string())
        .replace("{saved}", &saved.to_string())
        .replace("{bytes}", &data.len().to_string())
        .replace("{checksum}", &format!("{:016x}", checksum(data)))
}

/// The same manifest as the next version of tal-gen writes it. It says which
/// build of the program it was, and it knows one more reason not to save a
/// position. And here the files were given with all of their folders.
pub fn newer(manifest: &str) -> String {
    let mut text = manifest.to_string();
    for (old, new) in [
        (
            " selfplay\n",
            " selfplay\n# Many builds have the same version number. These two say which one it was.\n\
             program_commit = be09b1e plus changes\nprogram_checksum_fnv1a = 21446cf9104a8847\n",
        ),
        ("out = data/", "out = /home/ann/tal/data/"),
        ("blocklist = data/", "blocklist = /home/ann/tal/data/"),
        ("label_engine = ", "label_engine = /home/ann/engines/"),
        ("dropped_in_check = 31263\n", "dropped_in_check = 31000\n"),
        ("\n\n# ---- The data file", "\ndropped_label_capture_or_promotion = 263\n\n# ---- The data file"),
    ] {
        assert_eq!(text.matches(old).count(), 1, "{old}");
        text = text.replace(old, new);
    }
    text
}

/// The same manifest as tal-gen writes it since the evening of 24 December 2026.
/// Since then Stockfish is always told that the 50-move counter is 0.
pub fn told_0(manifest: &str) -> String {
    let old = "label_hash_mb = 16\n";
    assert_eq!(manifest.matches(old).count(), 1);
    let rule = "label_half_move_counter = always 0 (the 50-move counter that the label engine was told)";
    manifest.replace(old, &format!("{old}{rule}\n"))
}

/// Writes a batch: the records, and a manifest that fits them.
pub fn write_batch(path: &Path, seed: u64, records: &[Record]) {
    let data: Vec<u8> = records.iter().flat_map(|record| record.to_bytes()).collect();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, &data).unwrap();
    fs::write(beside(path), manifest(&bare_name(path), seed, &data)).unwrap();
}

/// Random games from an endgame in which no pawn can move at first, so that many
/// half-moves go by without a capture or a pawn move. Three of four positions
/// are saved. Answers with their records, and with the number that the pool
/// should go by: the half-moves since the first saved position after the last
/// capture or pawn move. Here it is found with the real 50-move counter.
pub fn long_games(seed: u64) -> (Vec<Record>, Vec<u32>) {
    let mut rng = Rng::new(seed);
    let (mut records, mut counts) = (Vec::new(), Vec::new());
    for _ in 0..12 {
        let mut pos = Position::from_fen("4k2r/8/8/p1p1p2p/P1P1P2P/8/8/R3K3 w Qk - 0 30").unwrap();
        // How far the game has come, and where it was when the count began.
        let (mut half_moves, mut began) = (0, 0);
        while !legal_moves(&pos).is_empty() && pos.halfmove_clock() < 100 {
            let real = u32::from(pos.halfmove_clock());
            // The count began before `began` only if positions were not saved.
            began = began.max(half_moves - real);
            if rng.below(4) > 0 {
                let score = rng.below(501) as i32 - 250;
                records.push(Record::from_position(&pos, score, 1, 8, SOURCE_STOCKFISH_LABELLED).unwrap());
                counts.push(half_moves - began);
            } else if began == half_moves {
                began += 1;
            }
            let moves = legal_moves(&pos);
            pos = pos.play(moves.get(rng.below(moves.len() as u64) as usize)).unwrap();
            half_moves += 1;
        }
    }
    (records, counts)
}
