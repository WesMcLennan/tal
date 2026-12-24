//! The transposition table: the search's memory.
//!
//! The same position can be reached by different move orders (a
//! "transposition"). Without a memory the search would work each one out
//! again from scratch. The table stores, for positions already searched, what
//! score was found, how deep the search went, and which move was best.
//!
//! It is a fixed-size array. A position's hash picks its slot. Two different
//! positions can land on the same slot; then the newer one simply replaces
//! the older one. (Known weakness: a shallow result can push out a valuable
//! deep one. Keeping several entries per slot is the usual cure, and is a
//! candidate for a later, measured improvement.) The full hash is stored in
//! the slot, so a lookup can tell whether the slot really holds the position
//! it wants.

use crate::search::MATE_BOUND;
use crate::types::Move;

/// What kind of score is stored. Alpha-beta search often proves only that a
/// score is "at least X" or "at most X" without finding the exact value.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Bound {
    /// Empty slot.
    None = 0,
    /// The true score.
    Exact = 1,
    /// The true score is this or higher.
    Lower = 2,
    /// The true score is this or lower.
    Upper = 3,
}

#[derive(Copy, Clone, Debug)]
pub struct Entry {
    pub key: u64,
    pub mv: Move,
    pub score: i16,
    pub depth: i8,
    pub bound: Bound,
    pub generation: u8,
}

const EMPTY: Entry =
    Entry { key: 0, mv: Move::NULL, score: 0, depth: 0, bound: Bound::None, generation: 0 };

pub struct TranspositionTable {
    entries: Vec<Entry>,
    mask: usize,
    /// Goes up by one each search, so old entries can be told from fresh ones.
    generation: u8,
}

impl TranspositionTable {
    /// Creates a table using at most `megabytes` of memory.
    pub fn new(megabytes: usize) -> TranspositionTable {
        let mut table = TranspositionTable { entries: Vec::new(), mask: 0, generation: 0 };
        table.resize(megabytes);
        table
    }

    pub fn resize(&mut self, megabytes: usize) {
        let bytes = megabytes.max(1) * 1024 * 1024;
        let wanted = (bytes / core::mem::size_of::<Entry>()).max(1);
        // Round down to a power of two, so "hash -> slot" is a cheap bit mask.
        let count = 1usize << (usize::BITS - 1 - wanted.leading_zeros());
        self.entries = vec![EMPTY; count];
        self.mask = count - 1;
        self.generation = 0;
    }

    /// Forgets everything (used when a new game starts).
    pub fn clear(&mut self) {
        self.entries.fill(EMPTY);
        self.generation = 0;
    }

    /// Call at the start of each search.
    pub fn new_search(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    /// Looks a position up. `ply` is how far from the root of the search we
    /// are; it is needed to translate stored checkmate scores (see below).
    pub fn probe(&self, key: u64, ply: usize) -> Option<Entry> {
        let entry = self.entries[(key as usize) & self.mask];
        if entry.bound != Bound::None && entry.key == key {
            let mut found = entry;
            found.score = score_from_table(entry.score as i32, ply) as i16;
            Some(found)
        } else {
            None
        }
    }

    pub fn store(&mut self, key: u64, mv: Move, score: i32, depth: i32, bound: Bound, ply: usize) {
        let generation = self.generation;
        let slot = &mut self.entries[(key as usize) & self.mask];
        let same_position = slot.bound != Bound::None && slot.key == key;

        // Keep a valuable old entry: same position, from this search, and
        // searched clearly deeper than what we have now.
        if same_position
            && slot.generation == generation
            && bound != Bound::Exact
            && depth + 2 < slot.depth as i32
        {
            return;
        }

        // If we have no best move this time, keep the one we knew before.
        let mv = if mv.is_null() && same_position { slot.mv } else { mv };

        *slot = Entry {
            key,
            mv,
            score: score_to_table(score, ply) as i16,
            depth: depth.clamp(0, 127) as i8,
            bound,
            generation,
        };
    }

    /// Roughly how full the table is, in parts per thousand.
    pub fn hashfull(&self) -> u32 {
        let sample = self.entries.len().min(1000);
        let used = self.entries[..sample]
            .iter()
            .filter(|e| e.bound != Bound::None && e.generation == self.generation)
            .count();
        (used * 1000 / sample) as u32
    }
}

// Checkmate scores say "mate in N moves from the root of the search". But a
// table entry can be reused at a different distance from the root. So inside
// the table we store "mate in N moves from this position" instead, and convert
// on the way in and on the way out.

fn score_to_table(score: i32, ply: usize) -> i32 {
    if score >= MATE_BOUND {
        score + ply as i32
    } else if score <= -MATE_BOUND {
        score - ply as i32
    } else {
        score
    }
}

fn score_from_table(score: i32, ply: usize) -> i32 {
    if score >= MATE_BOUND {
        score - ply as i32
    } else if score <= -MATE_BOUND {
        score + ply as i32
    } else {
        score
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::MATE;

    #[test]
    fn entry_is_sixteen_bytes() {
        assert_eq!(core::mem::size_of::<Entry>(), 16);
    }

    #[test]
    fn stores_and_finds_an_entry() {
        let mut tt = TranspositionTable::new(1);
        let mv = Move::new(12, 28, 1);
        tt.store(0xABCDEF, mv, 42, 5, Bound::Exact, 0);
        let entry = tt.probe(0xABCDEF, 0).unwrap();
        assert_eq!((entry.mv, entry.score, entry.depth, entry.bound), (mv, 42, 5, Bound::Exact));
        assert!(tt.probe(0x123456, 0).is_none());
    }

    #[test]
    fn mate_scores_are_adjusted_for_distance_from_root() {
        let mut tt = TranspositionTable::new(1);
        // Found at ply 4: "we mate, 10 plies from the root" = 6 plies from here.
        tt.store(7, Move::NULL, MATE - 10, 3, Bound::Exact, 4);
        // Reused at ply 2: 6 plies from here = 8 plies from the root.
        assert_eq!(tt.probe(7, 2).unwrap().score as i32, MATE - 8);
    }
}
