//! Perft tests: proof that Tal's move generator follows the rules of chess.
//!
//! Each test counts every position reachable from a well-known starting point
//! and compares the total with the published correct number. The numbers must
//! match exactly. See `tal_core::perft` for what perft is.
//!
//! The first three are the positions and depths required by the project
//! brief. The other three are standard extra positions (from the Chess
//! Programming Wiki's "Perft Results" page) chosen because they stress
//! promotions, castling and discovered checks harder.

use tal_core::movegen::generate_pseudo_legal;
use tal_core::perft::perft;
use tal_core::position::Position;
use tal_core::types::MoveList;

fn check(fen: &str, depth: u32, expected: u64) {
    let pos = Position::from_fen(fen).unwrap();
    assert_eq!(perft(&pos, depth), expected, "perft({depth}) of {fen}");
}

#[test]
fn start_position_depth_5() {
    check("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1", 5, 4_865_609);
}

#[test]
fn kiwipete_depth_4() {
    check("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1", 4, 4_085_603);
}

#[test]
fn endgame_position_depth_5() {
    check("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 5, 674_624);
}

#[test]
fn extra_position_4_depth_4() {
    check("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1", 4, 422_333);
}

#[test]
fn extra_position_5_depth_4() {
    check("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8", 4, 2_103_487);
}

#[test]
fn extra_position_6_depth_4() {
    check("r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10", 4, 3_894_594);
}

#[test]
fn shallow_depths_match_too() {
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    check(start, 1, 20);
    check(start, 2, 400);
    check(start, 3, 8_902);
    check(start, 4, 197_281);
    let kiwipete = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
    check(kiwipete, 1, 48);
    check(kiwipete, 2, 2_039);
    check(kiwipete, 3, 97_862);
}

/// Walks the move tree and checks, at every single position, that the hash
/// kept up to date move by move equals the hash worked out from scratch.
/// A mismatch would silently break the transposition table and repetition
/// detection, so this guards both.
fn check_hashes(pos: &Position, depth: u32) {
    assert_eq!(pos.hash(), pos.compute_hash(), "hash mismatch at {}", pos.to_fen());
    // A position rebuilt from its own FEN text must also get the same hash.
    let reread = Position::from_fen(&pos.to_fen()).unwrap();
    assert_eq!(reread.hash(), pos.hash(), "FEN round trip changed the hash at {}", pos.to_fen());
    if depth == 0 {
        return;
    }
    let mut list = MoveList::new();
    generate_pseudo_legal(pos, &mut list, false);
    for mv in list.iter() {
        if let Some(next) = pos.play(mv) {
            check_hashes(&next, depth - 1);
        }
    }
}

#[test]
fn incremental_hash_always_matches_full_hash() {
    for fen in [
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
        "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    ] {
        check_hashes(&Position::from_fen(fen).unwrap(), 3);
    }
}
