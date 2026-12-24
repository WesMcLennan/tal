//! Bitboards: a whole chess board packed into one 64-bit number.
//!
//! A computer stores numbers as rows of bits (ones and zeros). A 64-bit number
//! has exactly as many bits as a chess board has squares, so one number can
//! answer a yes/no question about every square at once, for example "where are
//! the white pawns?". Bit 0 is a1, bit 1 is b1, ... bit 63 is h8.
//!
//! The pay-off is speed: "which of these squares hold an enemy piece?" becomes
//! a single machine instruction instead of a loop over squares.
//!
//! This file also holds the attack tables: for each square, where a knight,
//! king or pawn standing there attacks. They are worked out once, while the
//! program is being compiled, and then just looked up.

use crate::types::Square;

pub type Bitboard = u64;

pub const FILE_A: Bitboard = 0x0101_0101_0101_0101;
pub const FILE_H: Bitboard = 0x8080_8080_8080_8080;
pub const RANK_1: Bitboard = 0x0000_0000_0000_00FF;
pub const RANK_8: Bitboard = 0xFF00_0000_0000_0000;
/// The 32 dark squares (a1 is dark).
pub const DARK_SQUARES: Bitboard = 0xAA55_AA55_AA55_AA55;

/// A bitboard with only this one square set.
#[inline]
pub const fn bit(sq: Square) -> Bitboard {
    1u64 << sq
}

/// Removes the lowest set square from the bitboard and returns it.
/// Calling this in a loop visits every set square once.
#[inline]
pub fn pop_lsb(bb: &mut Bitboard) -> Square {
    let sq = bb.trailing_zeros() as Square;
    *bb &= *bb - 1;
    sq
}

// (file change, rank change) for each way a knight or king can step.
const KNIGHT_STEPS: [(i8, i8); 8] =
    [(1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2)];
const KING_STEPS: [(i8, i8); 8] =
    [(0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (-1, 1)];

const fn step_attacks(steps: [(i8, i8); 8]) -> [Bitboard; 64] {
    let mut table = [0u64; 64];
    let mut sq = 0usize;
    while sq < 64 {
        let file = (sq % 8) as i8;
        let rank = (sq / 8) as i8;
        let mut i = 0;
        while i < 8 {
            let f = file + steps[i].0;
            let r = rank + steps[i].1;
            if f >= 0 && f < 8 && r >= 0 && r < 8 {
                table[sq] |= 1u64 << ((r * 8 + f) as u32);
            }
            i += 1;
        }
        sq += 1;
    }
    table
}

const fn pawn_attack_table() -> [[Bitboard; 64]; 2] {
    let mut table = [[0u64; 64]; 2];
    let mut sq = 0usize;
    while sq < 64 {
        let b = 1u64 << sq;
        // White pawns capture up the board, black pawns down the board.
        // The file masks stop a capture wrapping round the edge of the board.
        table[0][sq] = ((b & !FILE_A) << 7) | ((b & !FILE_H) << 9);
        table[1][sq] = ((b & !FILE_A) >> 9) | ((b & !FILE_H) >> 7);
        sq += 1;
    }
    table
}

/// The eight directions a sliding piece can travel, as (file change, rank change).
/// The first four move towards higher square numbers, the last four towards lower.
const DIRECTIONS: [(i8, i8); 8] = [
    (0, 1),   // 0: north
    (1, 1),   // 1: north-east
    (1, 0),   // 2: east
    (-1, 1),  // 3: north-west
    (0, -1),  // 4: south
    (-1, -1), // 5: south-west
    (-1, 0),  // 6: west
    (1, -1),  // 7: south-east
];

const fn ray_table() -> [[Bitboard; 64]; 8] {
    let mut rays = [[0u64; 64]; 8];
    let mut dir = 0;
    while dir < 8 {
        let (df, dr) = DIRECTIONS[dir];
        let mut sq = 0usize;
        while sq < 64 {
            let mut f = (sq % 8) as i8 + df;
            let mut r = (sq / 8) as i8 + dr;
            let mut bb = 0u64;
            while f >= 0 && f < 8 && r >= 0 && r < 8 {
                bb |= 1u64 << ((r * 8 + f) as u32);
                f += df;
                r += dr;
            }
            rays[dir][sq] = bb;
            sq += 1;
        }
        dir += 1;
    }
    rays
}

/// Squares a knight on each square attacks.
pub static KNIGHT_ATTACKS: [Bitboard; 64] = step_attacks(KNIGHT_STEPS);
/// Squares a king on each square attacks.
pub static KING_ATTACKS: [Bitboard; 64] = step_attacks(KING_STEPS);
/// Squares a pawn attacks: `PAWN_ATTACKS[colour][square]`.
pub static PAWN_ATTACKS: [[Bitboard; 64]; 2] = pawn_attack_table();
/// `RAYS[direction][square]`: every square in that direction, up to the board edge.
static RAYS: [[Bitboard; 64]; 8] = ray_table();

/// One ray in a direction where square numbers go up. The ray stops at the
/// first occupied square, and includes it (it might be a capture).
#[inline]
fn ray_up(dir: usize, sq: Square, occupied: Bitboard) -> Bitboard {
    let ray = RAYS[dir][sq as usize];
    let blockers = ray & occupied;
    if blockers == 0 {
        ray
    } else {
        // The nearest blocker is the lowest-numbered one. Cut off everything behind it.
        let first = blockers.trailing_zeros() as usize;
        ray ^ RAYS[dir][first]
    }
}

/// One ray in a direction where square numbers go down.
#[inline]
fn ray_down(dir: usize, sq: Square, occupied: Bitboard) -> Bitboard {
    let ray = RAYS[dir][sq as usize];
    let blockers = ray & occupied;
    if blockers == 0 {
        ray
    } else {
        // Going down, the nearest blocker is the highest-numbered one.
        let first = 63 - blockers.leading_zeros() as usize;
        ray ^ RAYS[dir][first]
    }
}

/// Squares a bishop on `sq` attacks, given which squares are occupied.
#[inline]
pub fn bishop_attacks(sq: Square, occupied: Bitboard) -> Bitboard {
    ray_up(1, sq, occupied)
        | ray_up(3, sq, occupied)
        | ray_down(5, sq, occupied)
        | ray_down(7, sq, occupied)
}

/// Squares a rook on `sq` attacks, given which squares are occupied.
#[inline]
pub fn rook_attacks(sq: Square, occupied: Bitboard) -> Bitboard {
    ray_up(0, sq, occupied)
        | ray_up(2, sq, occupied)
        | ray_down(4, sq, occupied)
        | ray_down(6, sq, occupied)
}

/// A queen moves like a rook and a bishop combined.
#[inline]
pub fn queen_attacks(sq: Square, occupied: Bitboard) -> Bitboard {
    bishop_attacks(sq, occupied) | rook_attacks(sq, occupied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::*;

    #[test]
    fn knight_in_the_corner_has_two_moves() {
        assert_eq!(KNIGHT_ATTACKS[A1 as usize].count_ones(), 2);
        assert_eq!(KNIGHT_ATTACKS[A1 as usize], bit(make_square(1, 2)) | bit(make_square(2, 1)));
    }

    #[test]
    fn knight_in_the_middle_has_eight_moves() {
        let e4 = parse_square("e4").unwrap();
        assert_eq!(KNIGHT_ATTACKS[e4 as usize].count_ones(), 8);
    }

    #[test]
    fn king_attacks_count() {
        assert_eq!(KING_ATTACKS[A1 as usize].count_ones(), 3);
        assert_eq!(KING_ATTACKS[parse_square("e4").unwrap() as usize].count_ones(), 8);
    }

    #[test]
    fn pawn_attacks_do_not_wrap_around_the_board() {
        let a2 = parse_square("a2").unwrap();
        let b3 = parse_square("b3").unwrap();
        assert_eq!(PAWN_ATTACKS[0][a2 as usize], bit(b3));
        let h7 = parse_square("h7").unwrap();
        let g6 = parse_square("g6").unwrap();
        assert_eq!(PAWN_ATTACKS[1][h7 as usize], bit(g6));
    }

    #[test]
    fn rook_on_empty_board_sees_fourteen_squares() {
        for sq in 0..64 {
            assert_eq!(rook_attacks(sq, 0).count_ones(), 14);
        }
    }

    #[test]
    fn rook_stops_at_blockers_and_includes_them() {
        let a1 = A1;
        let a4 = parse_square("a4").unwrap();
        let c1 = C1;
        let occupied = bit(a4) | bit(c1);
        let expected = bit(parse_square("a2").unwrap())
            | bit(parse_square("a3").unwrap())
            | bit(a4)
            | bit(B1)
            | bit(c1);
        assert_eq!(rook_attacks(a1, occupied), expected);
    }

    #[test]
    fn bishop_stops_at_blockers_in_all_four_directions() {
        let d4 = parse_square("d4").unwrap();
        let blockers = ["b6", "f6", "b2", "f2"];
        let mut occupied = 0;
        for name in blockers {
            occupied |= bit(parse_square(name).unwrap());
        }
        let mut expected = occupied;
        for name in ["c5", "e5", "c3", "e3"] {
            expected |= bit(parse_square(name).unwrap());
        }
        assert_eq!(bishop_attacks(d4, occupied), expected);
    }
}
