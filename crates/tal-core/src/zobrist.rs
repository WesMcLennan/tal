//! Zobrist hashing: turning a whole position into one 64-bit number.
//!
//! The search meets the same position again and again (by different move
//! orders), and the rules need to spot repeated positions. Comparing whole
//! boards would be slow, so each position gets a "hash": a single number that
//! is, for practical purposes, unique to it.
//!
//! How: give every (colour, piece, square) combination its own fixed random
//! number, plus numbers for side to move, castling rights and the en passant
//! file. A position's hash is all the numbers that apply, combined with XOR.
//! XOR undoes itself, so when a piece moves we only XOR out its old square and
//! XOR in its new one, instead of recomputing everything.
//!
//! The "random" numbers come from a fixed recipe, so they are the same on
//! every run and every computer. That keeps the engine reproducible.

pub struct Zobrist {
    /// `pieces[colour][piece type][square]`
    pub pieces: [[[u64; 64]; 6]; 2],
    /// Applied when it is Black's turn.
    pub side: u64,
    /// One number for each of the 16 combinations of castling rights.
    pub castling: [u64; 16],
    /// One number for each file an en passant capture could happen on.
    pub ep_file: [u64; 8],
}

/// SplitMix64, a small public-domain recipe for well-scrambled numbers.
/// Returns (next state, random value).
const fn splitmix64(state: u64) -> (u64, u64) {
    let state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (state, z ^ (z >> 31))
}

const fn build() -> Zobrist {
    let mut z = Zobrist { pieces: [[[0; 64]; 6]; 2], side: 0, castling: [0; 16], ep_file: [0; 8] };
    // Any fixed starting number works. This one spells "Tal" in ASCII codes.
    let mut state: u64 = 0x54_61_6C;

    let mut color = 0;
    while color < 2 {
        let mut pt = 0;
        while pt < 6 {
            let mut sq = 0;
            while sq < 64 {
                let (next, value) = splitmix64(state);
                state = next;
                z.pieces[color][pt][sq] = value;
                sq += 1;
            }
            pt += 1;
        }
        color += 1;
    }

    let (next, value) = splitmix64(state);
    state = next;
    z.side = value;

    let mut i = 0;
    while i < 16 {
        let (next, value) = splitmix64(state);
        state = next;
        z.castling[i] = value;
        i += 1;
    }

    let mut i = 0;
    while i < 8 {
        let (next, value) = splitmix64(state);
        state = next;
        z.ep_file[i] = value;
        i += 1;
    }

    z
}

pub static ZOBRIST: Zobrist = build();
