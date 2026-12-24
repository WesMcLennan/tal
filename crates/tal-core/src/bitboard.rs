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
//! program is being compiled, and then just looked up. For rooks, bishops and
//! queens the table holds the lines they slide along, and `slide` works out
//! how far they get.

use crate::types::Square;

pub type Bitboard = u64;

pub const FILE_A: Bitboard = 0x0101_0101_0101_0101;
pub const FILE_H: Bitboard = 0x8080_8080_8080_8080;
pub const RANK_1: Bitboard = 0x0000_0000_0000_00FF;
pub const RANK_2: Bitboard = RANK_1 << 8;
pub const RANK_7: Bitboard = RANK_8 >> 8;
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

/// The four straight lines through a square, as (file change, rank change) of
/// one step along the line towards higher square numbers. One step the other
/// way has both signs turned round.
const LINE_STEPS: [(i8, i8); 4] = [
    (0, 1),  // 0: the file, straight up
    (1, 0),  // 1: the rank, to the right
    (1, 1),  // 2: the diagonal that climbs to the right, like a1-h8
    (-1, 1), // 3: the diagonal that climbs to the left, like h1-a8
];

/// One line through a square, in two halves. The square itself is in neither.
#[derive(Copy, Clone)]
struct Line {
    /// The squares of the line with lower numbers than our square.
    below: Bitboard,
    /// The squares of the line with higher numbers than our square.
    above: Bitboard,
}

/// Every square met when walking from `sq` to the edge of the board.
const fn squares_towards_the_edge(sq: usize, file_step: i8, rank_step: i8) -> Bitboard {
    let mut file = (sq % 8) as i8 + file_step;
    let mut rank = (sq / 8) as i8 + rank_step;
    let mut squares = 0u64;
    while file >= 0 && file < 8 && rank >= 0 && rank < 8 {
        squares |= 1u64 << ((rank * 8 + file) as u32);
        file += file_step;
        rank += rank_step;
    }
    squares
}

const fn line_table() -> [[Line; 4]; 64] {
    let mut table = [[Line { below: 0, above: 0 }; 4]; 64];
    let mut sq = 0usize;
    while sq < 64 {
        let mut i = 0;
        while i < 4 {
            let (file_step, rank_step) = LINE_STEPS[i];
            table[sq][i] = Line {
                below: squares_towards_the_edge(sq, -file_step, -rank_step),
                above: squares_towards_the_edge(sq, file_step, rank_step),
            };
            i += 1;
        }
        sq += 1;
    }
    table
}

/// Squares a knight on each square attacks.
pub static KNIGHT_ATTACKS: [Bitboard; 64] = step_attacks(KNIGHT_STEPS);
/// Squares a king on each square attacks.
pub static KING_ATTACKS: [Bitboard; 64] = step_attacks(KING_STEPS);
/// Squares a pawn attacks: `PAWN_ATTACKS[colour][square]`.
pub static PAWN_ATTACKS: [[Bitboard; 64]; 2] = pawn_attack_table();
/// `LINES[square][line]`: the four lines through each square (4,096 bytes).
static LINES: [[Line; 4]; 64] = line_table();

/// How far a piece can slide along one line, in both directions at once. It
/// stops at the first occupied square on each side, and includes that square
/// (it might be a capture).
///
/// The trick is a subtraction. Take the occupied squares above us as a number
/// and subtract the nearest occupied square below us. The subtraction has to
/// "borrow", as in sums on paper, and the borrowing changes every bit from the
/// square below up to the first occupied square above, and no bit beyond it.
/// So the bits that changed are exactly the squares between the two blockers,
/// blockers included.
///
/// This known idea is called "obstruction difference". It needs no loop and no
/// "is there a blocker at all?" question. Such questions are slow when the
/// answer keeps changing, because the processor guesses the answer in advance
/// and loses time whenever it guesses wrong.
#[inline]
fn slide(line: Line, occupied: Bitboard) -> Bitboard {
    let blockers_above = line.above & occupied;
    let blockers_below = line.below & occupied;
    // The nearest one below is the highest-numbered one. If there is none, the
    // `| 1` makes it a1, square 0: low enough to leave our line whole.
    let nearest_below = (1u64 << 63) >> (blockers_below | 1).leading_zeros();
    let changed = blockers_above ^ blockers_above.wrapping_sub(nearest_below);
    (line.below | line.above) & changed
}

/// Squares a bishop on `sq` attacks, given which squares are occupied.
#[inline]
pub fn bishop_attacks(sq: Square, occupied: Bitboard) -> Bitboard {
    let lines = &LINES[sq as usize];
    slide(lines[2], occupied) | slide(lines[3], occupied)
}

/// Squares a rook on `sq` attacks, given which squares are occupied.
#[inline]
pub fn rook_attacks(sq: Square, occupied: Bitboard) -> Bitboard {
    let lines = &LINES[sq as usize];
    slide(lines[0], occupied) | slide(lines[1], occupied)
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

    /// The slow and obvious way to slide: one square at a time, stopping at the
    /// first occupied one. The fast way must always give the same squares.
    fn walk(sq: Square, ways: [(i8, i8); 4], occupied: Bitboard) -> Bitboard {
        let mut reached = 0;
        for (file_step, rank_step) in ways {
            let mut file = file_of(sq) as i8 + file_step;
            let mut rank = rank_of(sq) as i8 + rank_step;
            while (0..8).contains(&file) && (0..8).contains(&rank) {
                let here = bit(make_square(file as u8, rank as u8));
                reached |= here;
                if occupied & here != 0 {
                    break;
                }
                file += file_step;
                rank += rank_step;
            }
        }
        reached
    }

    /// Only the squares a piece reaches on an empty board can ever block it. So
    /// this tries every arrangement of blockers on those squares, for a rook
    /// and a bishop on each of the 64 squares: that is every case there is.
    /// The other squares are filled at random, which must make no difference.
    #[test]
    fn sliding_agrees_with_walking_for_every_arrangement_of_blockers() {
        const ROOK_WAYS: [(i8, i8); 4] = [(0, 1), (0, -1), (1, 0), (-1, 0)];
        const BISHOP_WAYS: [(i8, i8); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
        let mut other_squares = 0x5441_4C21u64; // any number except 0 will do
        let mut cases = 0;
        for sq in 0..64 {
            let rook_lines = walk(sq, ROOK_WAYS, 0);
            let bishop_lines = walk(sq, BISHOP_WAYS, 0);
            for (lines, is_rook) in [(rook_lines, true), (bishop_lines, false)] {
                let mut blockers = 0;
                loop {
                    // A simple recipe for scrambled numbers ("xorshift").
                    other_squares ^= other_squares << 13;
                    other_squares ^= other_squares >> 7;
                    other_squares ^= other_squares << 17;
                    let occupied = blockers | (other_squares & !lines);
                    let (fast, slow) = if is_rook {
                        (rook_attacks(sq, occupied), walk(sq, ROOK_WAYS, occupied))
                    } else {
                        (bishop_attacks(sq, occupied), walk(sq, BISHOP_WAYS, occupied))
                    };
                    assert_eq!(fast, slow, "square {sq}, rook: {is_rook}, occupied {occupied:#018x}");
                    cases += 1;
                    // The next arrangement: count up by one, but only with the
                    // bits that belong to `lines`. After the last one comes 0.
                    blockers = blockers.wrapping_sub(lines) & lines;
                    if blockers == 0 {
                        break;
                    }
                }
            }
        }
        // 64 squares x 16,384 arrangements for the rook; for the bishop 128 to
        // 8,192 per square, depending on how close it is to the edge.
        assert_eq!(cases, 64 * 16_384 + 28 * 128 + 20 * 512 + 12 * 2_048 + 4 * 8_192);
    }
}
