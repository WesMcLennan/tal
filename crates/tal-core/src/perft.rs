//! Perft ("performance test"): counting positions to prove the rules are right.
//!
//! Perft plays out every legal move, then every legal reply, and so on to a
//! fixed depth, and counts the positions at the end. The correct counts for
//! well-known positions are published, so if our count matches exactly, the
//! move generator handles every rule correctly, including the rare ones
//! (castling, en passant, promotion, pins). If it is off by even one, there
//! is a bug.

use crate::movegen::generate_pseudo_legal;
use crate::position::Position;
use crate::types::{Move, MoveList};

/// Number of positions reachable in exactly `depth` half-moves.
pub fn perft(pos: &Position, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let mut list = MoveList::new();
    generate_pseudo_legal(pos, &mut list, false);
    let mut count = 0;
    for mv in list.iter() {
        if let Some(next) = pos.play(mv) {
            count += if depth == 1 { 1 } else { perft(&next, depth - 1) };
        }
    }
    count
}

/// Like `perft`, but reports the count below each first move separately.
/// When a total is wrong, comparing this list with another engine's shows
/// which move the bug hides behind.
pub fn perft_divide(pos: &Position, depth: u32) -> Vec<(Move, u64)> {
    let mut result = Vec::new();
    if depth == 0 {
        return result;
    }
    let mut list = MoveList::new();
    generate_pseudo_legal(pos, &mut list, false);
    for mv in list.iter() {
        if let Some(next) = pos.play(mv) {
            result.push((mv, perft(&next, depth - 1)));
        }
    }
    result
}
