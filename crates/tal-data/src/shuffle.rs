//! The `shuffle` command: turns the 64 buckets into one file in random order,
//! the pool that the trainer reads.
//!
//! `buckets.rs` explains why this works. One bucket at a time is loaded,
//! shuffled and appended to the pool, so this needs only as much memory as
//! the largest bucket: about 100 MB if there are 200 million examples.
//!
//! The pool must hold every record of the buckets exactly once. This is not
//! taken on trust: a fingerprint of everything written has to match the one
//! the filter made. And the pool gets its name only once it is finished and
//! checked, so a file with that name is always a complete one.
//!
//! At the end the pool is read once more, to find out how many positions of
//! its validation set occur in the rest as well (see `overlap.rs`). That
//! takes about 10 MB more.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use crate::buckets::{bucket_path, rng_for, Contents, Fingerprint, BUCKETS, MANIFEST_NAME};
use crate::manifest::{
    bare_name, beside, prepare_output, with_ending, Manifest, Program, VALID, VALIDATION_LINE,
};
use crate::overlap::seen_before;
use crate::pretty::{percent, with_commas};
use crate::record::RECORD_BYTES;
use crate::sha256::Sha256;

/// The validation set is the last 1,000,000 records of the pool. The design
/// fixes this number in section 5.6.
pub const VALIDATION_SET: u64 = 1_000_000;

/// Shuffles the buckets in `folder` into the new file `out`. Its last
/// `validation_set` records are going to be the validation set. Answers with
/// a short report.
pub fn run(folder: &Path, seed: u64, out: &Path, validation_set: u64) -> Result<String, String> {
    let program = Program::running()?;
    let filtered = Manifest::load(&folder.join(MANIFEST_NAME))?;
    let status = filtered.get("status")?;
    if status != VALID {
        return Err(format!(
            "the manifest in {} says {status}, not {VALID}. Data that failed a check, or was never finished, must \
             not be used",
            folder.display()
        ));
    }
    let contents = Contents::from_manifest(&filtered)?;
    contents.check_sizes(folder)?;

    prepare_output(out)?;
    let partial = with_ending(out, ".partial");
    let mut file = File::create_new(&partial).map_err(|e| {
        format!(
            "cannot make {}: {e}. If a run was interrupted, delete this file and start again",
            partial.display()
        )
    })?;
    let written = write_pool(folder, &contents, seed, &mut file).and_then(|sha256| {
        let training = contents.total().saturating_sub(validation_set);
        let overlap = if training > 0 { Some(seen_before(&partial, validation_set)?) } else { None };
        let mut manifest = Manifest::new("shuffle", VALID, &program);
        manifest.add("seed", seed);
        manifest.add("pool file", bare_name(out));
        manifest.add("records", contents.total());
        manifest.add("bytes", contents.total() * RECORD_BYTES as u64);
        manifest.add("sha256", &sha256);
        manifest.add(VALIDATION_LINE, validation_set);
        manifest.add(
            "positions in it that also occur before it",
            overlap.map_or("not counted, there is nothing before it".to_string(), |count| count.to_string()),
        );
        // The pool's manifest tells the whole story, from the filter on. It
        // is written before the pool gets its name: a pool without one
        // would look trustworthy without being so.
        let text = format!("{}\n{}", filtered.to_text(), manifest.to_text());
        fs::write(beside(out), text).map_err(|e| format!("cannot write {}: {e}", beside(out).display()))?;
        fs::rename(&partial, out).map_err(|e| format!("cannot rename {}: {e}", partial.display()))?;
        Ok((sha256, overlap))
    });
    let (sha256, overlap) = written.inspect_err(|_| {
        // Leave nothing behind that could be mistaken for a pool.
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_file(beside(out));
    })?;

    let largest = contents.counts.iter().max().copied().unwrap_or(0);
    let validation = match overlap {
        Some(count) => format!(
            "the last {} records. {} of them ({}) show a position that\n\
             \x20 also occurs before them, so it is not new to the network",
            with_commas(validation_set),
            with_commas(count),
            percent(count, validation_set)
        ),
        None => format!(
            "TOO FEW RECORDS. The last {} are set aside, and then there is nothing left\n\
             \x20 to train on",
            with_commas(validation_set)
        ),
    };
    Ok(format!(
        "Records in the pool: {}\nLargest bucket: {} records, {} bytes of memory\n\
         Validation set: {validation}\nPool: {}\nsha256: {sha256}\n",
        with_commas(contents.total()),
        with_commas(largest),
        with_commas(largest * RECORD_BYTES as u64),
        out.display()
    ))
}

/// Writes all buckets, each in random order, and answers with the SHA-256 of
/// the result.
fn write_pool(folder: &Path, contents: &Contents, seed: u64, out: &mut File) -> Result<String, String> {
    let mut rng = rng_for(seed, "shuffle the buckets");
    let mut sha256 = Sha256::new();
    let mut fingerprint = Fingerprint::default();
    // The same memory is used for every bucket.
    let mut records: Vec<[u8; RECORD_BYTES]> = Vec::new();
    for bucket in 0..BUCKETS {
        let path = bucket_path(folder, bucket);
        records.resize(contents.counts[bucket] as usize, [0; RECORD_BYTES]);
        File::open(&path)
            .and_then(|mut file| file.read_exact(records.as_flattened_mut()))
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        rng.shuffle(&mut records);
        for record in &records {
            fingerprint.add(record);
        }
        sha256.update(records.as_flattened());
        out.write_all(records.as_flattened()).map_err(|e| format!("cannot write the pool: {e}"))?;
    }
    out.sync_all().map_err(|e| format!("cannot write the pool: {e}"))?;
    if fingerprint != contents.fingerprint {
        return Err(format!(
            "the buckets in {} are not what filter-lichess wrote: their fingerprint is {fingerprint}, not {}. \
             Something damaged or changed them",
            folder.display(),
            contents.fingerprint
        ));
    }
    Ok(sha256.finish())
}
