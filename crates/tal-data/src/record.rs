//! One training example, packed into 32 bytes.
//!
//! A training example is a chess position plus the score a teacher gave it.
//! Tens of millions of them have to fit on a laptop, so each one is squeezed
//! into exactly 32 bytes. The layout (also in `docs/phase2-design.md`):
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | 0 | 8 | `occupied`: bit `s` is set if square `s` holds a piece |
//! | 8 | 16 | `pieces`: 32 half-bytes, one for each occupied square in rising order |
//! | 24 | 2 | `score`: centipawns, from the side to move's point of view |
//! | 26 | 1 | `result`: how the game ended for the side to move, if known |
//! | 27 | 1 | flags: bit 0 = Black to move |
//! | 28 | 2 | `fullmove`: move number, 0 if unknown |
//! | 30 | 1 | `depth`: how deep the teacher searched, 0 if unknown |
//! | 31 | 1 | `source`: where the example came from |
//!
//! A half-byte is the piece kind (0 pawn .. 5 king) plus 8 if the piece is
//! Black. Byte `j` of `pieces` holds half-byte `2j` in its low four bits and
//! half-byte `2j + 1` in its high four bits. Unused half-bytes are 0.
//!
//! Castling rights and en passant are left out: the network does not look at
//! them.

use tal_core::bitboard::pop_lsb;
use tal_core::position::Position;
use tal_core::types::{Color, PieceType, Square};

/// Size of one packed example.
pub const RECORD_BYTES: usize = 32;

/// Values for `Record::result`, always from the side to move's point of view.
pub const RESULT_LOSS: u8 = 0;
pub const RESULT_DRAW: u8 = 1;
pub const RESULT_WIN: u8 = 2;
pub const RESULT_UNKNOWN: u8 = 255;

/// Values for `Record::source`. The first one marks artificial test data, which a
/// program made up to test the trainer (`tal-train make-test-data`). It must never
/// be used for a network that will play.
pub const SOURCE_TEST_DATA: u8 = 0;
pub const SOURCE_LICHESS_EVALS: u8 = 1;
pub const SOURCE_TAL_SELFPLAY: u8 = 2;
pub const SOURCE_STOCKFISH_LABELLED: u8 = 3;

/// Scores are stored in 16 bits, so they are capped at this size.
pub const SCORE_LIMIT: i32 = 32_000;

/// One training example.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub occupied: u64,
    pub pieces: [u8; 16],
    /// The teacher's score in centipawns, from the side to move's point of view.
    pub score: i16,
    pub result: u8,
    pub black_to_move: bool,
    pub fullmove: u16,
    pub depth: u8,
    pub source: u8,
}

impl Record {
    /// Packs a position and its score. `score` must already be from the side
    /// to move's point of view. It is capped at `SCORE_LIMIT`.
    pub fn from_position(pos: &Position, score: i32, result: u8, depth: u8, source: u8) -> Result<Record, String> {
        let occupied = pos.occupancy();
        if occupied.count_ones() > 32 {
            return Err(format!("a position cannot have {} pieces", occupied.count_ones()));
        }
        let mut pieces = [0u8; 16];
        let mut rest = occupied;
        let mut k = 0usize;
        while rest != 0 {
            let sq = pop_lsb(&mut rest);
            let (color, pt) = pos
                .piece_on(sq)
                .ok_or_else(|| format!("square {sq} is marked occupied but holds no piece"))?;
            let half_byte = (pt.idx() as u8) | ((color.idx() as u8) << 3);
            pieces[k / 2] |= half_byte << (4 * (k % 2));
            k += 1;
        }
        Ok(Record {
            occupied,
            pieces,
            score: score.clamp(-SCORE_LIMIT, SCORE_LIMIT) as i16,
            result,
            black_to_move: pos.side_to_move() == Color::Black,
            fullmove: pos.fullmove_number(),
            depth,
            source,
        })
    }

    /// The 32 bytes that go into a training file.
    pub fn to_bytes(&self) -> [u8; RECORD_BYTES] {
        let mut out = [0u8; RECORD_BYTES];
        out[0..8].copy_from_slice(&self.occupied.to_le_bytes());
        out[8..24].copy_from_slice(&self.pieces);
        out[24..26].copy_from_slice(&self.score.to_le_bytes());
        out[26] = self.result;
        out[27] = u8::from(self.black_to_move);
        out[28..30].copy_from_slice(&self.fullmove.to_le_bytes());
        out[30] = self.depth;
        out[31] = self.source;
        out
    }

    /// Reads one example back from 32 bytes, refusing anything malformed, so
    /// a damaged file is noticed instead of quietly training on rubbish.
    pub fn from_bytes(bytes: &[u8]) -> Result<Record, String> {
        if bytes.len() != RECORD_BYTES {
            return Err(format!("a record is {RECORD_BYTES} bytes, got {}", bytes.len()));
        }
        let mut occupied = [0u8; 8];
        occupied.copy_from_slice(&bytes[0..8]);
        let occupied = u64::from_le_bytes(occupied);
        let mut pieces = [0u8; 16];
        pieces.copy_from_slice(&bytes[8..24]);

        let count = occupied.count_ones() as usize;
        if count > 32 {
            return Err(format!("record has {count} pieces"));
        }
        for k in 0..32 {
            let half_byte = (pieces[k / 2] >> (4 * (k % 2))) & 0x0F;
            if k < count {
                if half_byte & 7 > 5 {
                    return Err(format!("record has an unknown piece kind {}", half_byte & 7));
                }
            } else if half_byte != 0 {
                return Err("record has data after its last piece".to_string());
            }
        }

        let result = bytes[26];
        if !matches!(result, RESULT_LOSS | RESULT_DRAW | RESULT_WIN | RESULT_UNKNOWN) {
            return Err(format!("record has an unknown result value {result}"));
        }
        if bytes[27] > 1 {
            return Err(format!("record has unknown flags {:#04x}", bytes[27]));
        }

        Ok(Record {
            occupied,
            pieces,
            score: i16::from_le_bytes([bytes[24], bytes[25]]),
            result,
            black_to_move: bytes[27] == 1,
            fullmove: u16::from_le_bytes([bytes[28], bytes[29]]),
            depth: bytes[30],
            source: bytes[31],
        })
    }

    pub fn side_to_move(&self) -> Color {
        if self.black_to_move {
            Color::Black
        } else {
            Color::White
        }
    }

    /// How many pieces are on the board.
    pub fn piece_count(&self) -> u32 {
        self.occupied.count_ones()
    }

    /// Calls `visit` once for every piece: its colour, kind and square, in
    /// rising square order.
    ///
    /// Only for records made by `from_position` or checked by `from_bytes`.
    pub fn for_each_piece(&self, mut visit: impl FnMut(Color, PieceType, Square)) {
        let mut rest = self.occupied;
        let mut k = 0usize;
        while rest != 0 {
            let sq = pop_lsb(&mut rest);
            let half_byte = (self.pieces[k / 2] >> (4 * (k % 2))) & 0x0F;
            let color = if half_byte & 8 == 0 { Color::White } else { Color::Black };
            let pt = PieceType::ALL[(half_byte & 7) as usize];
            visit(color, pt, sq);
            k += 1;
        }
    }

    /// The position as FEN text. Castling rights and en passant are not
    /// stored, so they come out as "none".
    pub fn to_fen(&self) -> String {
        let mut board = [None::<(Color, PieceType)>; 64];
        self.for_each_piece(|color, pt, sq| board[sq as usize] = Some((color, pt)));

        let mut fen = String::new();
        for rank in (0..8).rev() {
            let mut empty = 0;
            for file in 0..8 {
                match board[rank * 8 + file] {
                    None => empty += 1,
                    Some((color, pt)) => {
                        if empty > 0 {
                            fen.push_str(&empty.to_string());
                            empty = 0;
                        }
                        let letter = pt.to_char();
                        fen.push(if color == Color::White { letter.to_ascii_uppercase() } else { letter });
                    }
                }
            }
            if empty > 0 {
                fen.push_str(&empty.to_string());
            }
            if rank > 0 {
                fen.push('/');
            }
        }
        fen.push_str(if self.black_to_move { " b" } else { " w" });
        fen.push_str(&format!(" - - 0 {}", self.fullmove.max(1)));
        fen
    }

    /// Rebuilds the position (without castling rights or en passant).
    pub fn to_position(&self) -> Result<Position, String> {
        Position::from_fen(&self.to_fen())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POSITIONS: [&str; 6] = [
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w - - 0 1",
        "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R b - - 0 17",
        "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 60",
        "4k3/8/8/8/8/8/8/4K3 b - - 0 99",
        "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w - - 0 8",
        "8/8/8/8/8/5k2/6q1/7K w - - 0 1",
    ];

    #[test]
    fn a_position_survives_packing_and_unpacking() {
        for fen in POSITIONS {
            let pos = Position::from_fen(fen).unwrap();
            let record = Record::from_position(&pos, -123, RESULT_DRAW, 22, SOURCE_LICHESS_EVALS).unwrap();
            let bytes = record.to_bytes();
            let back = Record::from_bytes(&bytes).unwrap();
            assert_eq!(record, back);
            assert_eq!(back.to_fen(), fen);
            assert_eq!(back.score, -123);
            assert_eq!(back.result, RESULT_DRAW);
            assert_eq!(back.depth, 22);
            assert_eq!(back.source, SOURCE_LICHESS_EVALS);
            assert_eq!(back.side_to_move(), pos.side_to_move());
            assert_eq!(back.fullmove, pos.fullmove_number());

            let rebuilt = back.to_position().unwrap();
            for color in [Color::White, Color::Black] {
                for pt in PieceType::ALL {
                    assert_eq!(rebuilt.pieces(color, pt), pos.pieces(color, pt));
                }
            }
        }
    }

    #[test]
    fn pieces_are_visited_in_rising_square_order() {
        let pos = Position::from_fen(POSITIONS[1]).unwrap();
        let record = Record::from_position(&pos, 0, RESULT_UNKNOWN, 0, SOURCE_TAL_SELFPLAY).unwrap();
        let mut seen = Vec::new();
        record.for_each_piece(|color, pt, sq| {
            assert_eq!(pos.piece_on(sq), Some((color, pt)));
            seen.push(sq);
        });
        assert_eq!(seen.len() as u32, pos.occupancy().count_ones());
        assert!(seen.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(record.piece_count(), 32);
    }

    #[test]
    fn the_byte_layout_is_exactly_as_documented() {
        // White king a1 (square 0), black knight b1 (square 1), black king h8.
        let pos = Position::from_fen("7k/8/8/8/8/8/8/Kn6 b - - 0 7").unwrap();
        let bytes = Record::from_position(&pos, 300, RESULT_WIN, 12, SOURCE_STOCKFISH_LABELLED)
            .unwrap()
            .to_bytes();
        let occupied: u64 = 1 | (1 << 1) | (1 << 63);
        assert_eq!(bytes[0..8], occupied.to_le_bytes());
        // First half-byte: white king = 5. Second: black knight = 1 + 8 = 9.
        assert_eq!(bytes[8], 5 | (9 << 4));
        // Third: black king = 5 + 8 = 13. Nothing after it.
        assert_eq!(bytes[9], 13);
        assert!(bytes[10..24].iter().all(|b| *b == 0));
        assert_eq!(bytes[24..26], 300i16.to_le_bytes());
        assert_eq!(bytes[26], RESULT_WIN);
        assert_eq!(bytes[27], 1); // Black to move
        assert_eq!(bytes[28..30], 7u16.to_le_bytes());
        assert_eq!(bytes[30], 12);
        assert_eq!(bytes[31], SOURCE_STOCKFISH_LABELLED);
    }

    #[test]
    fn huge_scores_are_capped() {
        let pos = Position::from_fen(POSITIONS[0]).unwrap();
        let high = Record::from_position(&pos, 1_000_000, RESULT_UNKNOWN, 0, SOURCE_LICHESS_EVALS).unwrap();
        let low = Record::from_position(&pos, -1_000_000, RESULT_UNKNOWN, 0, SOURCE_LICHESS_EVALS).unwrap();
        assert_eq!(i32::from(high.score), SCORE_LIMIT);
        assert_eq!(i32::from(low.score), -SCORE_LIMIT);
    }

    #[test]
    fn malformed_bytes_are_refused() {
        let pos = Position::from_fen(POSITIONS[2]).unwrap();
        let good = Record::from_position(&pos, 10, RESULT_UNKNOWN, 30, SOURCE_LICHESS_EVALS)
            .unwrap()
            .to_bytes();
        assert!(Record::from_bytes(&good).is_ok());

        // Wrong length.
        assert!(Record::from_bytes(&good[..31]).is_err());

        // A piece kind that does not exist (6).
        let mut bad_piece = good;
        bad_piece[8] = (bad_piece[8] & 0xF0) | 6;
        assert!(Record::from_bytes(&bad_piece).is_err());

        // Data after the last piece.
        let mut trailing = good;
        trailing[23] = 0x10;
        assert!(Record::from_bytes(&trailing).is_err());

        // An unknown result or flag.
        let mut bad_result = good;
        bad_result[26] = 3;
        assert!(Record::from_bytes(&bad_result).is_err());
        let mut bad_flags = good;
        bad_flags[27] = 2;
        assert!(Record::from_bytes(&bad_flags).is_err());
    }
}
