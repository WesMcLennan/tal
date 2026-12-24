//! The 64 files between filtering and shuffling.
//!
//! Training needs the examples in random order. With a deck of cards one
//! would simply shuffle, but here the deck does not fit into the memory of a
//! laptop. The way out is an old trick (published by Rao in 1961 and
//! Sandelius in 1962): deal the cards at random onto 64 piles, shuffle each
//! pile on its own, and stack the piles. The result is mixed exactly as well
//! as if the whole deck had been shuffled at once.
//!
//! The piles are files, called buckets here. `filter-lichess` deals,
//! `shuffle` does the rest. This file holds what both must agree on.

use std::fmt;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use tal_core::nnue::checksum;

use crate::record::{Record, RECORD_BYTES};
use crate::rng::Rng;

pub const BUCKETS: usize = 64;

/// The manifest inside a folder of buckets.
pub const MANIFEST_NAME: &str = "manifest.txt";

pub fn bucket_path(folder: &Path, bucket: usize) -> PathBuf {
    folder.join(format!("bucket-{bucket:02}.bin"))
}

/// The name of the manifest line that says how many records a bucket holds.
pub fn count_line(bucket: usize) -> String {
    format!("records in bucket {bucket:02}")
}

/// Random numbers for one purpose.
///
/// The person running the tools will often give the same seed everywhere.
/// Used as it is, the same "random" numbers would then deal the cards and
/// shuffle them, and the two steps would not be independent. Mixing the
/// purpose into the seed gives each step its own numbers.
pub fn rng_for(seed: u64, purpose: &str) -> Rng {
    let mut bytes = seed.to_le_bytes().to_vec();
    bytes.extend_from_slice(purpose.as_bytes());
    Rng::new(checksum(&bytes))
}

/// A check number for a heap of records that does not depend on their order.
///
/// It is the sum of a checksum of every record. Moving records around leaves
/// the sum as it is; losing, doubling or damaging one changes it. So if the
/// buckets and the shuffled file give the same number, every record made it
/// across exactly once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fingerprint(u64);

impl Fingerprint {
    pub fn add(&mut self, record: &[u8; RECORD_BYTES]) {
        self.0 = self.0.wrapping_add(checksum(record));
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

/// Deals records onto the buckets.
pub struct BucketWriter {
    folder: PathBuf,
    files: Vec<BufWriter<File>>,
    counts: [u64; BUCKETS],
    fingerprint: Fingerprint,
    rng: Rng,
}

impl BucketWriter {
    /// Starts 64 empty buckets in `folder`.
    pub fn create(folder: &Path, seed: u64) -> Result<BucketWriter, String> {
        let mut files = Vec::with_capacity(BUCKETS);
        for bucket in 0..BUCKETS {
            let path = bucket_path(folder, bucket);
            let file = File::create_new(&path).map_err(|e| format!("cannot make {}: {e}", path.display()))?;
            // Records are collected in memory and written 64 KB at a time.
            files.push(BufWriter::with_capacity(1 << 16, file));
        }
        Ok(BucketWriter {
            folder: folder.to_path_buf(),
            files,
            counts: [0; BUCKETS],
            fingerprint: Fingerprint::default(),
            rng: rng_for(seed, "choose a bucket"),
        })
    }

    /// Puts one record into a bucket chosen at random.
    pub fn add(&mut self, record: &Record) -> Result<(), String> {
        let bytes = record.to_bytes();
        let bucket = self.rng.below(BUCKETS as u64) as usize;
        self.files[bucket]
            .write_all(&bytes)
            .map_err(|e| format!("cannot write {}: {e}", bucket_path(&self.folder, bucket).display()))?;
        self.counts[bucket] += 1;
        self.fingerprint.add(&bytes);
        Ok(())
    }

    /// Writes out what is still waiting in memory, and checks that every
    /// file has the size it should have.
    pub fn finish(mut self) -> Result<([u64; BUCKETS], Fingerprint), String> {
        for (bucket, file) in self.files.iter_mut().enumerate() {
            let path = bucket_path(&self.folder, bucket);
            file.flush().map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            expect_records(&path, self.counts[bucket])?;
        }
        Ok((self.counts, self.fingerprint))
    }
}

/// Makes sure that a file is exactly as long as `records` records.
pub fn expect_records(path: &Path, records: u64) -> Result<(), String> {
    let found = fs::metadata(path).map_err(|e| format!("cannot look at {}: {e}", path.display()))?.len();
    let expected = records * RECORD_BYTES as u64;
    if found != expected {
        return Err(format!(
            "{} is {found} bytes long, but {records} records are {expected} bytes",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_gives_different_numbers_for_different_purposes() {
        let first = |seed, purpose| rng_for(seed, purpose).next_u64();
        assert_eq!(first(7, "a"), first(7, "a"));
        assert_ne!(first(7, "a"), first(7, "b"));
        assert_ne!(first(7, "a"), first(8, "a"));
    }

    #[test]
    fn the_fingerprint_ignores_order_but_nothing_else() {
        let records: Vec<[u8; 32]> = (0..100u8).map(|i| [i; 32]).collect();
        let of = |records: &[[u8; 32]]| {
            let mut fingerprint = Fingerprint::default();
            records.iter().for_each(|record| fingerprint.add(record));
            fingerprint
        };
        let whole = of(&records);
        let mut turned = records.clone();
        turned.reverse();
        assert_eq!(of(&turned), whole);
        // One record lost, one given twice instead of another, one damaged.
        assert_ne!(of(&records[1..]), whole);
        let mut doubled = records.clone();
        doubled[3] = doubled[4];
        assert_ne!(of(&doubled), whole);
        let mut damaged = records.clone();
        damaged[50][31] ^= 1;
        assert_ne!(of(&damaged), whole);
    }
}
