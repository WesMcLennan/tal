//! A small neural network that scores positions.
//!
//! The hand-written evaluation in `eval.rs` uses numbers a person typed in.
//! A neural network is a bigger scoring formula whose numbers ("weights")
//! come from training: showing it many positions with known scores and
//! nudging the weights until its answers get closer.
//!
//! This one is the simplest kind that works well inside a chess search. It is
//! usually called "NNUE" (an efficiently updatable neural network):
//!
//! 1. **Inputs.** 768 yes/no facts about the board: "is there a piece of this
//!    colour and kind on this square?" (2 colours x 6 kinds x 64 squares).
//! 2. **Running totals.** Every input that is "yes" adds its own row of 128
//!    numbers to 128 running totals. This is done twice: once with the board
//!    seen from the side to move, once seen from the other side. The pair of
//!    totals is called the **accumulator**. When a piece moves, only a few
//!    rows change, which is what makes this fast.
//! 3. **Output.** Each total is squeezed into the range 0..1, squared,
//!    multiplied by one more weight, and everything is added up. The result
//!    is the score.
//!
//! This file holds the parts that must be identical everywhere: how inputs
//! are numbered, the file format, and a plain, slow, obviously correct way
//! to compute the score. Faster ways must give exactly the same numbers.
//! The exact rules are in `docs/phase2-design.md`.
//!
//! All arithmetic here uses whole numbers, so every computer gives the same
//! score for the same position.

use crate::bitboard::pop_lsb;
use crate::position::Position;
use crate::types::{Color, PieceType, Square};

/// Number of yes/no inputs: 2 colours x 6 piece kinds x 64 squares.
pub const INPUTS: usize = 768;

/// Number of running totals kept for each point of view.
pub const HIDDEN: usize = 128;

/// The trainer works with decimals; the engine stores them multiplied by
/// these factors and rounded. `QA` is for the rows and their starting values,
/// `QB` for the output weights.
pub const QA: i32 = 255;
pub const QB: i32 = 64;

/// Turns the network's raw output into centipawns.
pub const SCALE: i32 = 400;

/// Scores are capped here, far below the scores the search uses for
/// checkmate, so a network can never be mistaken for a forced mate.
pub const EVAL_LIMIT: i32 = 20_000;

/// The most pieces a chess position can have, so the most rows one running
/// total can ever be made of.
pub const MAX_PIECES: usize = 32;

/// The first eight bytes of every network file.
pub const FILE_MAGIC: [u8; 8] = *b"TALNET01";

/// The only squeezing rule this version knows: clip to 0..1, then square.
pub const ACTIVATION_SCRELU: u32 = 1;

/// Size of the header: the magic text and six 32-bit numbers.
pub const HEADER_BYTES: usize = 8 + 6 * 4;

/// Exact size of a network file in bytes.
pub const FILE_BYTES: usize = HEADER_BYTES   // header
    + INPUTS * HIDDEN * 2                    // rows, 16 bits each
    + HIDDEN * 2                             // starting values of the totals
    + 2 * HIDDEN * 2                         // output weights, both halves
    + 4                                      // output starting value
    + 8; // checksum

/// Which input number stands for "a piece of this colour and kind on this
/// square", seen from `perspective`'s side of the board.
///
/// Own pieces come first (0..384), the opponent's second (384..768). Black
/// sees the board flipped top to bottom, so both sides see their own pawns
/// moving "up". A position and its mirror image therefore switch on exactly
/// the same inputs.
///
/// The trainer calls this same function. Nobody writes a second copy.
pub fn feature_index(perspective: Color, piece_color: Color, pt: PieceType, sq: Square) -> usize {
    let side = if piece_color == perspective { 0 } else { 1 };
    let sq = if perspective == Color::White { sq } else { sq ^ 56 };
    side * 384 + pt.idx() * 64 + sq as usize
}

/// A trained network, ready to score positions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    /// One row of `HIDDEN` numbers for each of the `INPUTS` inputs.
    pub feature_weights: Vec<[i16; HIDDEN]>,
    /// What every running total starts from before any row is added.
    pub feature_bias: [i16; HIDDEN],
    /// Output weights: `[0]` for the side to move's totals, `[1]` for the
    /// other side's.
    pub output_weights: [[i16; HIDDEN]; 2],
    /// Added to the output at the end.
    pub output_bias: i32,
}

impl Network {
    /// A network of all zeros. It scores every position as 0. Useful as a
    /// starting point in tests and tools.
    pub fn zeroed() -> Network {
        Network {
            feature_weights: vec![[0i16; HIDDEN]; INPUTS],
            feature_bias: [0i16; HIDDEN],
            output_weights: [[0i16; HIDDEN]; 2],
            output_bias: 0,
        }
    }

    /// Reads a network from the bytes of a `.talnet` file.
    ///
    /// Refuses anything that is not exactly what this version expects: wrong
    /// size, wrong header, damaged contents, or weights so large that the
    /// arithmetic could overflow.
    pub fn from_bytes(bytes: &[u8]) -> Result<Network, String> {
        if bytes.len() != FILE_BYTES {
            return Err(format!(
                "a network file must be exactly {FILE_BYTES} bytes, this one is {}",
                bytes.len()
            ));
        }
        if bytes[..8] != FILE_MAGIC {
            return Err("this is not a Tal network file (wrong first bytes)".to_string());
        }

        let body_end = FILE_BYTES - 8;
        let mut reader = Reader { bytes, at: body_end };
        let stored = reader.u64();
        let actual = checksum(&bytes[..body_end]);
        if stored != actual {
            return Err(format!(
                "the network file is damaged (checksum {actual:016x}, expected {stored:016x})"
            ));
        }

        reader.at = 8;
        let expected: [(&str, u32); 6] = [
            ("inputs", INPUTS as u32),
            ("hidden size", HIDDEN as u32),
            ("activation", ACTIVATION_SCRELU),
            ("QA", QA as u32),
            ("QB", QB as u32),
            ("SCALE", SCALE as u32),
        ];
        for (what, want) in expected {
            let got = reader.u32();
            if got != want {
                return Err(format!(
                    "network file has {what} = {got}, but this version of Tal needs {want}"
                ));
            }
        }

        let mut net = Network::zeroed();
        for row in net.feature_weights.iter_mut() {
            for value in row.iter_mut() {
                *value = reader.i16();
            }
        }
        for value in net.feature_bias.iter_mut() {
            *value = reader.i16();
        }
        for half in net.output_weights.iter_mut() {
            for value in half.iter_mut() {
                *value = reader.i16();
            }
        }
        net.output_bias = reader.i32();
        debug_assert_eq!(reader.at, body_end);

        net.check_ranges()?;
        Ok(net)
    }

    /// Writes the network in the `.talnet` file format. `from_bytes` reads
    /// back exactly the same network.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(FILE_BYTES);
        out.extend_from_slice(&FILE_MAGIC);
        for number in [
            INPUTS as u32,
            HIDDEN as u32,
            ACTIVATION_SCRELU,
            QA as u32,
            QB as u32,
            SCALE as u32,
        ] {
            out.extend_from_slice(&number.to_le_bytes());
        }
        for row in self.feature_weights.iter() {
            for value in row.iter() {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        for value in self.feature_bias.iter() {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for half in self.output_weights.iter() {
            for value in half.iter() {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out.extend_from_slice(&self.output_bias.to_le_bytes());
        let sum = checksum(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        out
    }

    /// The checksum stored at the end of this network's file. A short way to
    /// say exactly which network is loaded.
    pub fn file_checksum(&self) -> u64 {
        let bytes = self.to_bytes();
        checksum(&bytes[..FILE_BYTES - 8])
    }

    /// Makes sure no position can make the arithmetic overflow.
    ///
    /// A running total is its starting value plus at most `MAX_PIECES` rows.
    /// So for each total: the size of the starting value plus the
    /// `MAX_PIECES` largest row entries must fit in 16 bits. If it does, the
    /// true total always fits, whatever the position.
    pub fn check_ranges(&self) -> Result<(), String> {
        if self.feature_weights.len() != INPUTS {
            return Err(format!(
                "a network needs {INPUTS} rows of weights, this one has {}",
                self.feature_weights.len()
            ));
        }
        let mut sizes: Vec<i64> = Vec::with_capacity(INPUTS);
        for i in 0..HIDDEN {
            sizes.clear();
            for row in self.feature_weights.iter() {
                sizes.push(i64::from(row[i]).abs());
            }
            sizes.sort_unstable_by(|a, b| b.cmp(a));
            let largest: i64 = sizes.iter().take(MAX_PIECES).sum();
            let worst = i64::from(self.feature_bias[i]).abs() + largest;
            if worst > i64::from(i16::MAX) {
                return Err(format!(
                    "network weights are too large: running total {i} could reach {worst}, the limit is {}",
                    i16::MAX
                ));
            }
        }
        Ok(())
    }

    /// The running totals for one point of view, counted from nothing.
    pub fn accumulate(&self, pos: &Position, perspective: Color) -> [i16; HIDDEN] {
        let mut acc = self.feature_bias;
        for color in [Color::White, Color::Black] {
            for pt in PieceType::ALL {
                let mut pieces = pos.pieces(color, pt);
                while pieces != 0 {
                    let sq = pop_lsb(&mut pieces);
                    let row = &self.feature_weights[feature_index(perspective, color, pt, sq)];
                    add_row(&mut acc, row);
                }
            }
        }
        acc
    }

    /// Turns the two sets of running totals into a score in centipawns.
    /// `us` belongs to the side to move, `them` to the other side.
    ///
    /// Each total is clipped to 0..QA and squared, multiplied by its output
    /// weight, and summed. The divisions undo the scaling factors.
    pub fn output(&self, us: &[i16; HIDDEN], them: &[i16; HIDDEN]) -> i32 {
        let mut sum: i64 = 0;
        for (half, acc) in [us, them].into_iter().enumerate() {
            let weights = &self.output_weights[half];
            for (total, weight) in acc.iter().zip(weights.iter()) {
                let v = i64::from((*total).clamp(0, QA as i16));
                sum += v * v * i64::from(*weight);
            }
        }
        let out = sum / i64::from(QA) + i64::from(self.output_bias);
        let cp = out * i64::from(SCALE) / i64::from(QA * QB);
        cp.clamp(i64::from(-EVAL_LIMIT), i64::from(EVAL_LIMIT)) as i32
    }

    /// Score of the position in centipawns, from the side to move's point of
    /// view. This is the reference: simple and slow. `NetEval` is the fast
    /// version used in play, and must always agree with this.
    pub fn evaluate(&self, pos: &Position) -> i32 {
        let us = pos.side_to_move();
        let ours = self.accumulate(pos, us);
        let theirs = self.accumulate(pos, us.flip());
        self.output(&ours, &theirs)
    }
}

/// Adds one row to the running totals. Wrapping arithmetic: `check_ranges`
/// guarantees the true total fits, so the result is exact even if a step in
/// between wraps around.
pub fn add_row(acc: &mut [i16; HIDDEN], row: &[i16; HIDDEN]) {
    for (total, weight) in acc.iter_mut().zip(row.iter()) {
        *total = total.wrapping_add(*weight);
    }
}

/// Takes one row away from the running totals. The opposite of `add_row`.
pub fn sub_row(acc: &mut [i16; HIDDEN], row: &[i16; HIDDEN]) {
    for (total, weight) in acc.iter_mut().zip(row.iter()) {
        *total = total.wrapping_sub(*weight);
    }
}

/// FNV-1a, a simple published checksum (Fowler, Noll and Vo). It catches
/// damaged or cut-off files. It is not protection against tampering.
pub fn checksum(bytes: &[u8]) -> u64 {
    let mut sum = RunningChecksum::new();
    sum.add(bytes);
    sum.value()
}

/// The same checksum for data that arrives in pieces. For files that are too big
/// to be in memory all at once.
#[derive(Clone, Debug)]
pub struct RunningChecksum(u64);

impl RunningChecksum {
    pub fn new() -> RunningChecksum {
        RunningChecksum(0xcbf2_9ce4_8422_2325)
    }

    /// Adds more data. How it is cut into pieces makes no difference.
    pub fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    /// The checksum of everything added so far.
    pub fn value(&self) -> u64 {
        self.0
    }
}

impl Default for RunningChecksum {
    fn default() -> RunningChecksum {
        RunningChecksum::new()
    }
}

/// Reads little-endian numbers from a byte slice, one after another.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0u8; N];
        out.copy_from_slice(&self.bytes[self.at..self.at + N]);
        self.at += N;
        out
    }

    fn i16(&mut self) -> i16 {
        i16::from_le_bytes(self.take::<2>())
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take::<4>())
    }

    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.take::<4>())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take::<8>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small random-number generator, so tests can build networks full of
    /// arbitrary but repeatable numbers.
    struct TestRng(u64);

    impl TestRng {
        fn next(&mut self) -> u64 {
            // splitmix64, a published generator by Sebastiano Vigna.
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        /// A whole number from -limit to +limit.
        fn small(&mut self, limit: i32) -> i32 {
            (self.next() % (2 * limit as u64 + 1)) as i32 - limit
        }
    }

    fn random_network(seed: u64) -> Network {
        let mut rng = TestRng(seed);
        let mut net = Network::zeroed();
        for row in net.feature_weights.iter_mut() {
            for value in row.iter_mut() {
                *value = rng.small(300) as i16;
            }
        }
        for value in net.feature_bias.iter_mut() {
            *value = rng.small(200) as i16;
        }
        for half in net.output_weights.iter_mut() {
            for value in half.iter_mut() {
                *value = rng.small(120) as i16;
            }
        }
        net.output_bias = rng.small(5000);
        net
    }

    fn pos(fen: &str) -> Position {
        Position::from_fen(fen).unwrap()
    }

    #[test]
    fn file_size_is_what_the_design_says() {
        assert_eq!(FILE_BYTES, 197_420);
    }

    #[test]
    fn every_input_has_its_own_number() {
        for perspective in [Color::White, Color::Black] {
            let mut seen = vec![false; INPUTS];
            for color in [Color::White, Color::Black] {
                for pt in PieceType::ALL {
                    for sq in 0..64u8 {
                        let index = feature_index(perspective, color, pt, sq);
                        assert!(index < INPUTS);
                        assert!(!seen[index], "input {index} used twice");
                        seen[index] = true;
                    }
                }
            }
            assert!(seen.iter().all(|used| *used));
        }
    }

    #[test]
    fn black_sees_the_mirror_image_of_what_white_sees() {
        for color in [Color::White, Color::Black] {
            for pt in PieceType::ALL {
                for sq in 0..64u8 {
                    assert_eq!(
                        feature_index(Color::White, color, pt, sq),
                        feature_index(Color::Black, color.flip(), pt, sq ^ 56)
                    );
                }
            }
        }
    }

    #[test]
    fn own_pieces_come_first() {
        // White pawn on a1 seen by White is input 0; seen by Black it is an
        // enemy pawn on a8.
        assert_eq!(feature_index(Color::White, Color::White, PieceType::Pawn, 0), 0);
        assert_eq!(feature_index(Color::Black, Color::White, PieceType::Pawn, 0), 384 + 56);
        // Black king on e8 seen by Black is its own king on e1.
        assert_eq!(feature_index(Color::Black, Color::Black, PieceType::King, 60), 5 * 64 + 4);
    }

    #[test]
    fn a_network_survives_being_written_and_read_back() {
        let net = random_network(1);
        let bytes = net.to_bytes();
        assert_eq!(bytes.len(), FILE_BYTES);
        let back = Network::from_bytes(&bytes).unwrap();
        assert_eq!(net, back);
        assert_eq!(net.file_checksum(), back.file_checksum());
    }

    #[test]
    fn damaged_files_are_refused() {
        let bytes = random_network(2).to_bytes();

        // Cut short, or too long.
        assert!(Network::from_bytes(&bytes[..bytes.len() - 1]).is_err());
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(Network::from_bytes(&longer).is_err());

        // One changed byte in the weights.
        let mut changed = bytes.clone();
        changed[HEADER_BYTES + 1000] ^= 0x01;
        assert!(Network::from_bytes(&changed).unwrap_err().contains("damaged"));

        // Wrong first bytes.
        let mut wrong_magic = bytes.clone();
        wrong_magic[0] = b'X';
        assert!(Network::from_bytes(&wrong_magic).is_err());
    }

    #[test]
    fn a_file_for_a_different_network_shape_is_refused() {
        // Change the "hidden size" number in the header and repair the
        // checksum, so only the shape check can catch it.
        let mut bytes = random_network(3).to_bytes();
        bytes[12..16].copy_from_slice(&256u32.to_le_bytes());
        let body_end = FILE_BYTES - 8;
        let sum = checksum(&bytes[..body_end]);
        bytes[body_end..].copy_from_slice(&sum.to_le_bytes());
        let error = Network::from_bytes(&bytes).unwrap_err();
        assert!(error.contains("hidden size"), "{error}");
    }

    #[test]
    fn weights_that_could_overflow_are_refused() {
        let mut net = Network::zeroed();
        // 32 rows of 1023 plus a start of 32 adds up to 32768: one too many.
        for row in net.feature_weights.iter_mut().take(MAX_PIECES) {
            row[7] = 1023;
        }
        net.feature_bias[7] = 31;
        assert!(net.check_ranges().is_ok());
        net.feature_bias[7] = 32;
        assert!(net.check_ranges().is_err());
        assert!(Network::from_bytes(&net.to_bytes()).is_err());
    }

    #[test]
    fn an_empty_network_scores_everything_as_zero() {
        let net = Network::zeroed();
        assert_eq!(net.evaluate(&Position::startpos()), 0);
        assert_eq!(net.evaluate(&pos("4k3/8/8/8/8/8/8/3QK3 w - - 0 1")), 0);
    }

    #[test]
    fn a_tiny_network_gives_the_score_worked_out_by_hand() {
        // One row is switched on by "own pawn on e2" and sets total 0 to the
        // top of its range. One output weight reads total 0.
        //
        //   v = 255, sum = 255 * 255 * 64, out = sum / 255 = 255 * 64,
        //   score = out * 400 / (255 * 64) = 400.
        let mut net = Network::zeroed();
        let own_pawn_e2 = feature_index(Color::White, Color::White, PieceType::Pawn, 12);
        net.feature_weights[own_pawn_e2][0] = 255;
        net.output_weights[0][0] = 64;

        // White to move: the pawn is White's own, so the row is on in "us".
        assert_eq!(net.evaluate(&pos("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1")), 400);
        // Black to move: for Black this is an enemy pawn, a different input,
        // and the "them" half has no output weight. Score 0.
        assert_eq!(net.evaluate(&pos("4k3/8/8/8/8/8/4P3/4K3 b - - 0 1")), 0);
        // The mirror image: Black's own pawn on e7, Black to move. Same 400.
        assert_eq!(net.evaluate(&pos("4k3/4p3/8/8/8/8/8/4K3 b - - 0 1")), 400);

        // The output starting value is added on top: 255 * 64 is one "unit",
        // worth 400 centipawns.
        net.output_bias = 255 * 64 / 4;
        assert_eq!(net.evaluate(&pos("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1")), 500);
        assert_eq!(net.evaluate(&pos("4k3/8/8/8/8/8/4P3/4K3 b - - 0 1")), 100);
    }

    #[test]
    fn totals_are_clipped_before_squaring() {
        let mut net = Network::zeroed();
        let own_pawn_e2 = feature_index(Color::White, Color::White, PieceType::Pawn, 12);
        net.output_weights[0][0] = 64;
        let board = pos("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1");

        // Above the top of the range counts as the top.
        net.feature_weights[own_pawn_e2][0] = 1000;
        assert_eq!(net.evaluate(&board), 400);
        // Below zero counts as zero.
        net.feature_weights[own_pawn_e2][0] = -1000;
        assert_eq!(net.evaluate(&board), 0);
        // Half way up gives a quarter of the score, because of the squaring:
        // v = 128, sum = 128 * 128 * 64, out = sum / 255 = 4112 (fraction
        // dropped), score = 4112 * 400 / 16320 = 100 (fraction dropped).
        net.feature_weights[own_pawn_e2][0] = 128;
        assert_eq!(net.evaluate(&board), 100);
    }

    #[test]
    fn scores_are_capped_far_below_mate_scores() {
        let mut net = Network::zeroed();
        net.output_bias = i32::MAX;
        assert_eq!(net.evaluate(&Position::startpos()), EVAL_LIMIT);
        net.output_bias = i32::MIN;
        assert_eq!(net.evaluate(&Position::startpos()), -EVAL_LIMIT);
        assert!(EVAL_LIMIT < crate::search::MATE_BOUND);
    }

    #[test]
    fn mirrored_positions_score_the_same() {
        // Each pair is the same position with colours swapped and the board
        // flipped. The side to move must see exactly the same score, for any
        // network at all.
        let pairs = [
            (
                "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3",
                "rnbqkb1r/pppp1ppp/5n2/4p3/4P3/2N5/PPPP1PPP/R1BQKBNR b KQkq - 2 3",
            ),
            (
                "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
                "8/4p1p1/8/1r3P1K/kp5R/3P4/2P5/8 b - - 0 1",
            ),
            (
                "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1",
                "r3k2r/pppbbppp/2n2q1P/1P2p3/3pn3/BN2PNP1/P1PPQPB1/R3K2R b KQkq - 0 1",
            ),
        ];
        for seed in 10..14 {
            let net = random_network(seed);
            assert!(net.check_ranges().is_ok());
            for (a, b) in pairs {
                let (a, b) = (pos(a), pos(b));
                assert_eq!(net.evaluate(&a), net.evaluate(&b));
                // And the totals themselves swap places.
                assert_eq!(
                    net.accumulate(&a, Color::White),
                    net.accumulate(&b, Color::Black)
                );
                assert_eq!(
                    net.accumulate(&a, Color::Black),
                    net.accumulate(&b, Color::White)
                );
            }
        }
    }

    #[test]
    fn adding_then_removing_a_row_changes_nothing() {
        let net = random_network(20);
        let mut acc = net.accumulate(&Position::startpos(), Color::White);
        let before = acc;
        for row in net.feature_weights.iter().take(100) {
            add_row(&mut acc, row);
        }
        for row in net.feature_weights.iter().take(100) {
            sub_row(&mut acc, row);
        }
        assert_eq!(acc, before);
    }

    #[test]
    fn the_checksum_matches_published_values() {
        // Standard FNV-1a 64-bit test values.
        assert_eq!(checksum(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(checksum(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(checksum(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn the_checksum_does_not_depend_on_how_the_data_is_cut_up() {
        let data: Vec<u8> = (0..=255).collect();
        for size in [1, 7, 128, 255, 256] {
            let mut in_pieces = RunningChecksum::new();
            for piece in data.chunks(size) {
                in_pieces.add(piece);
                in_pieces.add(&[]);
            }
            assert_eq!(in_pieces.value(), checksum(&data), "pieces of {size}");
        }
    }
}
