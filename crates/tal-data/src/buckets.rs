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
//! `shuffle` does the rest. This file holds what both must agree on: how the
//! files are called, and what the manifest next to them says they hold.

use std::fmt;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use tal_core::nnue::checksum;

use crate::manifest::Manifest;
use crate::record::{Record, RECORD_BYTES};
use crate::rng::Rng;

pub const BUCKETS: usize = 64;

/// The manifest inside a folder of buckets.
pub const MANIFEST_NAME: &str = "manifest.txt";

pub fn bucket_path(folder: &Path, bucket: usize) -> PathBuf {
    folder.join(format!("bucket-{bucket:02}.bin"))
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

    /// The number for two heaps put together.
    pub fn and(self, other: Fingerprint) -> Fingerprint {
        Fingerprint(self.0.wrapping_add(other.0))
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

/// What a folder of buckets holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contents {
    /// How many records are in each bucket.
    pub counts: [u64; BUCKETS],
    pub fingerprint: Fingerprint,
}

const FINGERPRINT_LINE: &str = "fingerprint of all records in any order";

fn count_line(bucket: usize) -> String {
    format!("records in bucket {bucket:02}")
}

impl Contents {
    /// How many records there are in all.
    pub fn total(&self) -> u64 {
        self.counts.iter().sum()
    }

    /// Adds the contents to a manifest.
    pub fn describe(&self, manifest: &mut Manifest) {
        manifest.add(FINGERPRINT_LINE, self.fingerprint);
        for (bucket, count) in self.counts.iter().enumerate() {
            manifest.add(&count_line(bucket), count);
        }
    }

    /// Reads the contents back from a manifest.
    pub fn from_manifest(manifest: &Manifest) -> Result<Contents, String> {
        let text = manifest.get(FINGERPRINT_LINE)?;
        let fingerprint = u64::from_str_radix(text, 16)
            .map_err(|_| format!("the manifest says '{FINGERPRINT_LINE}: {text}', which is not a fingerprint"))?;
        let mut counts = [0; BUCKETS];
        for (bucket, count) in counts.iter_mut().enumerate() {
            *count = manifest.number(&count_line(bucket))?;
        }
        Ok(Contents { counts, fingerprint: Fingerprint(fingerprint) })
    }

    /// Makes sure that every bucket is there and as long as it should be.
    pub fn check_sizes(&self, folder: &Path) -> Result<(), String> {
        for (bucket, records) in self.counts.iter().enumerate() {
            let path = bucket_path(folder, bucket);
            let found = fs::metadata(&path).map_err(|e| format!("cannot look at {}: {e}", path.display()))?.len();
            let expected = records * RECORD_BYTES as u64;
            if found != expected {
                return Err(format!(
                    "{} is {found} bytes long, but its {records} records are {expected} bytes",
                    path.display()
                ));
            }
        }
        Ok(())
    }
}

/// Deals records onto the buckets.
pub struct BucketWriter {
    folder: PathBuf,
    files: Vec<BufWriter<File>>,
    contents: Contents,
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
            contents: Contents { counts: [0; BUCKETS], fingerprint: Fingerprint::default() },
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
        self.contents.counts[bucket] += 1;
        self.contents.fingerprint.add(&bytes);
        Ok(())
    }

    /// Writes out what is still waiting in memory, and checks that every
    /// file has the size it should have.
    pub fn finish(mut self) -> Result<Contents, String> {
        for (bucket, file) in self.files.iter_mut().enumerate() {
            file.flush().map_err(|e| format!("cannot write {}: {e}", bucket_path(&self.folder, bucket).display()))?;
        }
        self.contents.check_sizes(&self.folder)?;
        Ok(self.contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::{Program, VALID};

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
        // Two heaps put together are the whole heap again.
        assert_eq!(of(&records[..40]).and(of(&records[40..])), whole);
        // One record lost, one given twice instead of another, one damaged.
        assert_ne!(of(&records[1..]), whole);
        let mut doubled = records.clone();
        doubled[3] = doubled[4];
        assert_ne!(of(&doubled), whole);
        let mut damaged = records.clone();
        damaged[50][31] ^= 1;
        assert_ne!(of(&damaged), whole);
    }

    #[test]
    fn the_contents_survive_the_manifest() {
        let mut contents = Contents { counts: [0; BUCKETS], fingerprint: Fingerprint(0x0123_4567_89ab_cdef) };
        for (bucket, count) in contents.counts.iter_mut().enumerate() {
            *count = 1_000 + bucket as u64;
        }
        assert_eq!(contents.total(), 64 * 1_000 + 63 * 32);
        let mut manifest = Manifest::new("filter-lichess", VALID, &Program::running().unwrap());
        contents.describe(&mut manifest);
        assert_eq!(Contents::from_manifest(&manifest), Ok(contents));
        // A manifest that lacks a line is refused.
        let text = manifest.to_text().replace("records in bucket 63", "records in bucket 64");
        assert!(Contents::from_manifest(&Manifest::from_text(&text).unwrap()).unwrap_err().contains("bucket 63"));
        let text = manifest.to_text().replace("0123456789abcdef", "0123456789abcdeg");
        assert!(Contents::from_manifest(&Manifest::from_text(&text).unwrap()).unwrap_err().contains("fingerprint"));
    }
}
