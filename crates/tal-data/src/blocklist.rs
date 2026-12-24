//! The block-list: positions that must never be used for training.
//!
//! Tal is tested on the openings in `openings/8moves_v3.pgn`. If the network
//! had studied those same positions, the test would flatter it, like sitting
//! an exam after seeing the questions. So every position reached in the test
//! openings goes on a list, together with its mirror image, which the network
//! cannot tell from it (`mirror.rs` explains why). Every tool that makes training
//! data skips the positions on the list.
//!
//! This file owns two things, so that all tools agree:
//!
//! * **the key**: which positions count as "the same";
//! * **the file**: how a list is stored on disk.
//!
//! Building the list from the opening file is done in `openings.rs` (it needs a
//! reader for chess notation). Tools should also get their list from there, with
//! `openings::load_list`: it refuses lists that do not protect the test positions.
//!
//! # What counts as the same position
//!
//! The same pieces on the same squares with the same side to move. Castling
//! rights, the en passant square and the move counters are ignored, because
//! the network cannot see them either.
//!
//! # The key
//!
//! FNV-1a (64-bit, the same function that guards network files) over 25
//! bytes: the first 24 bytes of the position's training record (which squares
//! are occupied, and by what), then one byte for the side to move (0 White,
//! 1 Black).
//!
//! A key is 64 bits, so two different positions could in theory share one.
//! With a few hundred thousand keys the chance that a given training position
//! is skipped by mistake is about one in a hundred trillion, and a wrongly
//! skipped position costs nothing. A blocked position can never slip through.
//!
//! # The file
//!
//! | Bytes | Content |
//! |---|---|
//! | 8 | the text `TALBLOCK` |
//! | 8 | `u64`: number of keys |
//! | 8 each | the keys, as `u64`, sorted, no repeats |
//! | 8 | `u64` checksum: FNV-1a of every byte before it |
//!
//! All numbers are little-endian.

use std::fs;
use std::path::Path;

use tal_core::nnue::checksum;
use tal_core::position::Position;

use crate::record::{Record, RESULT_UNKNOWN};

/// The text every block-list file starts with.
pub const FILE_MAGIC: [u8; 8] = *b"TALBLOCK";

/// The key of a packed position. The score, result and other fields of the
/// record play no part.
pub fn record_key(record: &Record) -> u64 {
    let bytes = record.to_bytes();
    let mut keyed = [0u8; 25];
    keyed[..24].copy_from_slice(&bytes[..24]);
    keyed[24] = u8::from(record.black_to_move);
    checksum(&keyed)
}

/// The key of a position.
pub fn position_key(pos: &Position) -> Result<u64, String> {
    let record = Record::from_position(pos, 0, RESULT_UNKNOWN, 0, 0)?;
    Ok(record_key(&record))
}

/// A set of blocked positions.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BlockList {
    keys: Vec<u64>,
}

impl BlockList {
    /// A list that blocks nothing.
    pub fn empty() -> BlockList {
        BlockList { keys: Vec::new() }
    }

    /// Makes a list from keys in any order. Repeats are dropped.
    pub fn from_keys(mut keys: Vec<u64>) -> BlockList {
        keys.sort_unstable();
        keys.dedup();
        BlockList { keys }
    }

    /// Number of different positions on the list.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The keys, sorted.
    pub fn keys(&self) -> &[u64] {
        &self.keys
    }

    pub fn contains_key(&self, key: u64) -> bool {
        self.keys.binary_search(&key).is_ok()
    }

    /// True if this packed position is on the list.
    pub fn contains_record(&self, record: &Record) -> bool {
        self.contains_key(record_key(record))
    }

    /// True if this position is on the list.
    pub fn contains_position(&self, pos: &Position) -> Result<bool, String> {
        Ok(self.contains_key(position_key(pos)?))
    }

    /// The bytes of a block-list file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + 8 + self.keys.len() * 8 + 8);
        out.extend_from_slice(&FILE_MAGIC);
        out.extend_from_slice(&(self.keys.len() as u64).to_le_bytes());
        for key in &self.keys {
            out.extend_from_slice(&key.to_le_bytes());
        }
        let sum = checksum(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        out
    }

    /// Reads a block-list file, refusing anything damaged. A damaged list
    /// could let test positions into the training data without anyone
    /// noticing, so nothing is forgiven here.
    pub fn from_bytes(bytes: &[u8]) -> Result<BlockList, String> {
        if bytes.len() < 24 || (bytes.len() - 24) % 8 != 0 {
            return Err(format!("a block-list file cannot be {} bytes long", bytes.len()));
        }
        if bytes[..8] != FILE_MAGIC {
            return Err("this is not a block-list file (it does not start with TALBLOCK)".to_string());
        }
        let body_end = bytes.len() - 8;
        if read_u64(&bytes[body_end..]) != checksum(&bytes[..body_end]) {
            return Err("the block-list file is damaged (its checksum does not match)".to_string());
        }
        let count = read_u64(&bytes[8..16]);
        let found = ((body_end - 16) / 8) as u64;
        if count != found {
            return Err(format!("the block-list file says it holds {count} keys but holds {found}"));
        }
        let keys: Vec<u64> = bytes[16..body_end].chunks_exact(8).map(read_u64).collect();
        if keys.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err("the block-list file's keys are not sorted, or repeat".to_string());
        }
        Ok(BlockList { keys })
    }

    /// Reads a block-list from disk.
    pub fn load(path: &Path) -> Result<BlockList, String> {
        let bytes = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        BlockList::from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Writes a block-list to disk.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        fs::write(path, self.to_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }
}

/// Reads a little-endian `u64` from exactly eight bytes.
fn read_u64(bytes: &[u8]) -> u64 {
    let mut raw = [0u8; 8];
    raw.copy_from_slice(bytes);
    u64::from_le_bytes(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(fen: &str) -> u64 {
        position_key(&Position::from_fen(fen).unwrap()).unwrap()
    }

    #[test]
    fn the_key_looks_only_at_pieces_and_side_to_move() {
        let base = key("r3k2r/8/8/8/8/8/8/R3K2R w KQkq - 0 1");
        // Different castling rights and move counters: the same position.
        assert_eq!(base, key("r3k2r/8/8/8/8/8/8/R3K2R w - - 0 1"));
        assert_eq!(base, key("r3k2r/8/8/8/8/8/8/R3K2R w Kq - 37 90"));
        // The other side to move: a different position.
        assert_ne!(base, key("r3k2r/8/8/8/8/8/8/R3K2R b KQkq - 0 1"));
        // One piece on another square: a different position.
        assert_ne!(base, key("r3k2r/8/8/8/8/8/8/R4K1R w kq - 0 1"));
    }

    #[test]
    fn the_en_passant_square_is_ignored() {
        assert_eq!(
            key("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1"),
            key("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"),
        );
    }

    #[test]
    fn the_key_ignores_score_and_the_other_record_fields() {
        let pos = Position::startpos();
        let plain = Record::from_position(&pos, 0, RESULT_UNKNOWN, 0, 0).unwrap();
        let busy = Record::from_position(&pos, -457, 2, 31, 3).unwrap();
        assert_eq!(record_key(&plain), record_key(&busy));
        assert_eq!(record_key(&plain), position_key(&pos).unwrap());
    }

    #[test]
    fn the_start_position_key_is_pinned() {
        // Worked out separately from the definition in the text above (FNV-1a
        // over 25 bytes). If this changes, block-list files already written
        // stop matching, so it must never change by accident.
        let pos = Position::startpos();
        let record = Record::from_position(&pos, 0, RESULT_UNKNOWN, 0, 0).unwrap();
        let bytes = record.to_bytes();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in bytes[..24].iter().chain([0u8].iter()) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        assert_eq!(position_key(&pos).unwrap(), hash);
    }

    #[test]
    fn lookups_work_and_repeats_are_dropped() {
        let start = key("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        let e4 = key("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1");
        let d4 = key("rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR b KQkq - 0 1");
        let list = BlockList::from_keys(vec![e4, start, e4, start]);
        assert_eq!(list.len(), 2);
        assert!(list.contains_key(start));
        assert!(list.contains_key(e4));
        assert!(!list.contains_key(d4));
        assert!(list.contains_position(&Position::startpos()).unwrap());
        assert!(!BlockList::empty().contains_key(start));
        assert!(BlockList::empty().is_empty());
        assert!(list.keys().windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn a_file_reads_back_the_same() {
        let list = BlockList::from_keys(vec![5, 1, u64::MAX, 0, 77, 1]);
        let bytes = list.to_bytes();
        assert_eq!(bytes.len(), 8 + 8 + 5 * 8 + 8);
        assert_eq!(BlockList::from_bytes(&bytes).unwrap(), list);

        let nothing = BlockList::empty().to_bytes();
        assert_eq!(nothing.len(), 24);
        assert_eq!(BlockList::from_bytes(&nothing).unwrap(), BlockList::empty());
    }

    #[test]
    fn damaged_files_are_refused() {
        let good = BlockList::from_keys(vec![10, 20, 30]).to_bytes();

        // Any single changed byte.
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 0x01;
            assert!(BlockList::from_bytes(&bad).is_err(), "a change at byte {i} was accepted");
        }
        // Cut short, or with extra bytes.
        assert!(BlockList::from_bytes(&good[..good.len() - 1]).is_err());
        assert!(BlockList::from_bytes(&good[..good.len() - 8]).is_err());
        assert!(BlockList::from_bytes(&good[..10]).is_err());
        assert!(BlockList::from_bytes(&[]).is_err());
        let mut longer = good.clone();
        longer.push(0);
        assert!(BlockList::from_bytes(&longer).is_err());

        // Well-formed, but the keys are out of order or repeat. Built by
        // hand, with a correct checksum, so only the order check can catch it.
        for keys in [[30u64, 20, 10], [10, 10, 20]] {
            let mut bad = Vec::new();
            bad.extend_from_slice(&FILE_MAGIC);
            bad.extend_from_slice(&3u64.to_le_bytes());
            for k in keys {
                bad.extend_from_slice(&k.to_le_bytes());
            }
            let sum = checksum(&bad);
            bad.extend_from_slice(&sum.to_le_bytes());
            assert!(BlockList::from_bytes(&bad).is_err());
        }

        // Well-formed, but the count is wrong.
        let mut bad = Vec::new();
        bad.extend_from_slice(&FILE_MAGIC);
        bad.extend_from_slice(&2u64.to_le_bytes());
        for k in [10u64, 20, 30] {
            bad.extend_from_slice(&k.to_le_bytes());
        }
        let sum = checksum(&bad);
        bad.extend_from_slice(&sum.to_le_bytes());
        assert!(BlockList::from_bytes(&bad).is_err());
    }
}
