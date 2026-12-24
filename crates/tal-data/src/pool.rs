//! The `pool` command: turns batches of self-play games into one file in
//! random order, the pool that the trainer reads.
//!
//! Four things happen on the way:
//!
//! 1. Every batch must fit the manifest tal-gen wrote for it (`batch.rs`).
//! 2. Positions on the block-list are dropped. tal-gen skips them too, but a
//!    batch may be older than today's list.
//! 3. Repeats are dropped: of all records that show the network the same
//!    position, only the first one stays. A position and its mirror image
//!    count as the same (`mirror.rs`). Often the repeat has another score than
//!    the record that stays. How often the two are far apart is counted,
//!    because it shows how much the scores can be trusted.
//! 4. The rest is shuffled.
//!
//! # Shuffling and finding repeats with little memory
//!
//! `buckets.rs` explains how to shuffle more cards than fit into memory: deal
//! them at random onto piles, shuffle each pile, and stack the piles. Here
//! the piles are not files. The first time the batches are read, one byte is
//! noted for every record: the number of its pile. After that the batches are
//! read once more for each pile, and only its own records are picked out. So
//! no temporary files are needed, and none can be left behind.
//!
//! The pile of a record is not drawn by lot. It is calculated from the seed
//! and the position, in such a way that the result looks random. So all
//! records of one position are on the same pile, and it is enough to look for
//! repeats inside each pile.
//!
//! All of this is done by a single thread. So the pool cannot depend on how
//! many processor cores the computer has, or how busy it is.
//!
//! # The validation set
//!
//! A network must be judged by positions it was not trained on. The trainer
//! uses the last records of the pool for that, the validation set. In a
//! shuffled pool they come from the same games as all the others, and two
//! positions of one game are often only a few moves apart. Judged by them,
//! the network would look better than it is. So the first few batches can be
//! kept apart as a whole. Their records come last in the pool, in a random
//! order of their own. Because these batches are also the first ones in which
//! repeats are looked for, no position is on both sides.

use std::collections::hash_map::{Entry, HashMap};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::batch::Batch;
use crate::blocklist::BlockList;
use crate::buckets::{rng_for, Fingerprint};
use crate::manifest::{bare_name, beside, prepare_output, with_ending, Manifest, Program, VALID};
use crate::mirror::seen_by_the_network;
use crate::openings::load_list;
use crate::pretty::{percent, with_commas};
use crate::record::{
    Record, RECORD_BYTES, RESULT_DRAW, RESULT_LOSS, RESULT_WIN, SOURCE_STOCKFISH_LABELLED, SOURCE_TAL_SELFPLAY,
};
use crate::record_file::RecordFile;
use crate::rng::Rng;
use crate::sha256::{sha256, Sha256};

/// How many records a pile has, roughly. A larger number means more memory, a
/// smaller one means that the batches are read more often. It also decides
/// how many piles there are, and with that the order of the pool. After a
/// change here, old pools can no longer be made again from their seeds.
pub const PILE_SIZE: u64 = 2_000_000;

/// Noted in place of a pile: the record is dropped, because its position is
/// on the block-list. All smaller numbers are piles.
const BLOCKED: u8 = u8::MAX;

/// Two scores of the same position are far apart if they differ by more than
/// this many centipawns.
const FAR_APART: u16 = 100;

/// What was asked for on the command line.
pub struct Settings {
    pub out: PathBuf,
    pub seed: u64,
    pub blocklist: PathBuf,
    /// How many batches to keep apart as the validation set.
    pub validation_files: usize,
    /// Always `PILE_SIZE`, except in tests.
    pub pile_size: u64,
}

/// One batch, and what became of its records.
struct Input {
    batch: Batch,
    sha256: String,
    blocked: u64,
    repeats: u64,
    /// This many of the repeats have a score far away from the one that stays.
    far_apart: u64,
    kept: u64,
}

impl Input {
    fn new(batch: Batch) -> Input {
        Input { batch, sha256: String::new(), blocked: 0, repeats: 0, far_apart: 0, kept: 0 }
    }
}

/// Makes the pool `settings.out` from these batches. Answers with a report.
pub fn run<P: AsRef<Path>>(files: &[P], settings: &Settings) -> Result<String, String> {
    let program = Program::running()?;
    let blocklist = load_list(&settings.blocklist)?;
    let mut inputs = open_all(files)?;
    if settings.validation_files >= inputs.len() {
        return Err(format!(
            "{} of {} batches are to be kept apart for validation, so none is left to train on",
            settings.validation_files,
            inputs.len()
        ));
    }

    prepare_output(&settings.out)?;
    let partial = with_ending(&settings.out, ".part");
    let mut file = File::create_new(&partial).map_err(|e| {
        format!(
            "cannot make {}: {e}. If a run was interrupted, delete this file and start again",
            partial.display()
        )
    })?;
    let mut make = || {
        let piles = deal(&mut inputs, &blocklist, settings)?;
        let pool = stack(&mut inputs, &piles, &blocklist, settings, &mut file, &partial)?;
        // The manifest is written before the pool gets its name: a pool
        // without one would look trustworthy without being so.
        describe(&program, &blocklist, &inputs, &pool, settings).save(&beside(&settings.out))?;
        fs::rename(&partial, &settings.out).map_err(|e| format!("cannot rename {}: {e}", partial.display()))?;
        Ok(report(&inputs, &pool, settings))
    };
    make().inspect_err(|_| {
        // Leave nothing behind that could be mistaken for a pool.
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_file(beside(&settings.out));
    })
}

/// Opens the batches and sorts them by their names. After that, nothing
/// depends on the order on the command line or on the folders.
fn open_all<P: AsRef<Path>>(files: &[P]) -> Result<Vec<Input>, String> {
    let open = |file: &P| Batch::open(file.as_ref()).map(Input::new);
    let mut inputs = files.iter().map(open).collect::<Result<Vec<_>, _>>()?;
    inputs.sort_by(|a, b| a.batch.name.cmp(&b.batch.name));
    match inputs.windows(2).find(|pair| pair[0].batch.name == pair[1].batch.name) {
        None => Ok(inputs),
        Some(pair) => Err(format!(
            "two of the batches are called {}. If they are one and the same file, give it only once. If not, \
             rename one of them and its manifest, because the pool's manifest tells batches apart by their names",
            pair[0].batch.name
        )),
    }
}

/// Which pile every record belongs to.
struct Piles {
    count: u8,
    /// The pile of every record, or `BLOCKED`. In the order of the batches,
    /// and of the records in each batch.
    noted: Vec<u8>,
    /// Of all records that are on a pile.
    fingerprint: Fingerprint,
}

/// Reads and checks all batches, and deals their records onto piles.
fn deal(inputs: &mut [Input], blocklist: &BlockList, settings: &Settings) -> Result<Piles, String> {
    let records: u64 = inputs.iter().map(|input| input.batch.claims.records).sum();
    let count = records.div_ceil(settings.pile_size).clamp(1, u64::from(BLOCKED));
    let mut noted = Vec::with_capacity(records as usize);
    let mut fingerprint = Fingerprint::default();
    let secret = rng_for(settings.seed, "choose a pile").next_u64();
    for input in &mut *inputs {
        let blocked = &mut input.blocked;
        input.sha256 = input.batch.read(|record, bytes| {
            if blocklist.contains_record(record) {
                *blocked += 1;
                noted.push(BLOCKED);
            } else {
                // The first number of a generator that starts from this one.
                let mut rng = Rng::new(seen_by_the_network(record) ^ secret);
                noted.push(rng.below(count) as u8);
                fingerprint.add(bytes);
            }
        })?;
    }
    refuse_copies(inputs)?;
    Ok(Piles { count: count as u8, noted, fingerprint })
}

/// Refuses the same batch under two names. All of its records would be
/// repeats, so it would do no harm. But whoever gives it twice is mistaken
/// about how much data there is.
fn refuse_copies(inputs: &[Input]) -> Result<(), String> {
    for (i, input) in inputs.iter().enumerate() {
        if let Some(other) = inputs[..i].iter().find(|other| other.sha256 == input.sha256) {
            return Err(format!(
                "{} and {} hold exactly the same data. Give only one of them",
                other.batch.name, input.batch.name
            ));
        }
    }
    Ok(())
}

/// The finished pool.
struct Pool {
    /// How many records at the end are the validation set.
    validation: u64,
    contents: Contents,
}

/// Fills `file`, which stands at `path`, with the pool, and checks it.
fn stack(
    inputs: &mut [Input],
    piles: &Piles,
    blocklist: &BlockList,
    settings: &Settings,
    file: &mut File,
    path: &Path,
) -> Result<Pool, String> {
    let (validation, repeats) = write_piles(inputs, piles, settings, file)?;
    let contents = Contents::of(path, blocklist)?;

    // Every record that was dealt has to be in the pool or among the repeats,
    // once. This is not taken on trust, but checked with what is in the file.
    let kept: u64 = inputs.iter().map(|input| input.kept).sum();
    if contents.records != kept || contents.fingerprint.and(repeats) != piles.fingerprint {
        return Err("the pool does not hold what it should. Either a batch was changed while it was being read, or \
                    this program has a mistake"
            .to_string());
    }
    if validation == kept {
        return Err("no record is left to train on".to_string());
    }
    if validation == 0 && settings.validation_files > 0 {
        return Err("no record is left for the validation set".to_string());
    }
    Ok(Pool { validation, contents })
}

/// Writes one pile after the other, each in random order, and then the
/// validation set. Answers with the size of the validation set and the
/// fingerprint of the repeats, which are not written.
fn write_piles(
    inputs: &mut [Input],
    piles: &Piles,
    settings: &Settings,
    out: &mut File,
) -> Result<(u64, Fingerprint), String> {
    let mut rng = rng_for(settings.seed, "shuffle the piles");
    let mut repeats = Fingerprint::default();
    let mut write = |records: &mut [[u8; RECORD_BYTES]]| {
        rng.shuffle(records);
        out.write_all(records.as_flattened()).map_err(|e| format!("cannot write the pool: {e}"))
    };

    let mut validation = Vec::new();
    for pile in 0..piles.count {
        let size = piles.noted.iter().filter(|noted| **noted == pile).count();
        let mut training = Vec::with_capacity(size);
        // The score of the first record of every position, under the key of
        // what the network sees. Two different positions could have the same
        // key, and then one is lost. With 30 million records the chance that
        // this happens at all is about 1 in 40,000.
        let mut first_scores: HashMap<u64, i16> = HashMap::with_capacity(size);
        let mut noted = piles.noted.iter();
        for (i, input) in inputs.iter_mut().enumerate() {
            let part = if i < settings.validation_files { &mut validation } else { &mut training };
            let mut batch = RecordFile::open(&input.batch.path)?;
            while let Some(bytes) = batch.next_bytes()? {
                if noted.next() != Some(&pile) {
                    continue;
                }
                let record = Record::from_bytes(&bytes).map_err(|e| {
                    format!("{} was changed while it was being read: {e}", input.batch.path.display())
                })?;
                match first_scores.entry(seen_by_the_network(&record)) {
                    Entry::Vacant(place) => {
                        input.kept += 1;
                        place.insert(record.score);
                        part.push(bytes);
                    }
                    Entry::Occupied(first) => {
                        input.repeats += 1;
                        input.far_apart += u64::from(first.get().abs_diff(record.score) > FAR_APART);
                        repeats.add(&bytes);
                    }
                }
            }
        }
        write(&mut training)?;
    }
    write(&mut validation)?;
    out.sync_all().map_err(|e| format!("cannot write the pool: {e}"))?;
    Ok((validation.len() as u64, repeats))
}

/// What is in a finished pool, counted in the file itself.
struct Contents {
    records: u64,
    sha256: String,
    fingerprint: Fingerprint,
    /// How many records have each value of these fields.
    sources: [u64; 256],
    results: [u64; 256],
    sides: [u64; 2],
}

impl Contents {
    /// Reads a pool and counts. A position on the block-list is an error.
    fn of(path: &Path, blocklist: &BlockList) -> Result<Contents, String> {
        let mut file = RecordFile::open(path)?;
        let mut sha256 = Sha256::new();
        let mut fingerprint = Fingerprint::default();
        let (mut sources, mut results, mut sides) = ([0; 256], [0; 256], [0; 2]);
        while let Some(record) = file.next_record()? {
            if blocklist.contains_record(&record) {
                return Err("a position on the block-list has come into the pool. This program has a mistake".to_string());
            }
            let bytes = record.to_bytes();
            sha256.update(&bytes);
            fingerprint.add(&bytes);
            sources[usize::from(record.source)] += 1;
            results[usize::from(record.result)] += 1;
            sides[record.side_to_move().idx()] += 1;
        }
        Ok(Contents { records: file.total(), sha256: sha256.finish(), fingerprint, sources, results, sides })
    }
}

/// The pool's manifest.
///
/// tal-train reads three of its lines. The `status` has to be VALID, and
/// `bytes` and `sha256` have to fit the pool. It would also read lines called
/// `data_bytes` and `data_checksum_fnv1a`, the ones of tal-gen. So no line
/// that tells of something else, such as a batch, may have one of these names.
/// The whole manifest is copied into the public record of every training run,
/// so no folder names may be in it.
fn describe(
    program: &Program,
    blocklist: &BlockList,
    inputs: &[Input],
    pool: &Pool,
    settings: &Settings,
) -> Manifest {
    let mut manifest = Manifest::new("pool", VALID, program);
    manifest.add("seed", settings.seed);
    manifest.add("block-list file", bare_name(&settings.blocklist));
    manifest.add("block-list keys", blocklist.len());
    manifest.add("block-list sha256", sha256(&blocklist.to_bytes()));
    manifest.add("input files", inputs.len());
    for (i, input) in inputs.iter().enumerate() {
        let number = i + 1;
        manifest.add(&format!("input {number}"), &input.batch.name);
        manifest.add(&format!("input {number} made by"), &input.batch.claims.made_by);
        manifest.add(&format!("input {number} scored by"), &input.batch.claims.scored_by);
        manifest.add(&format!("input {number} bytes"), input.batch.claims.records * RECORD_BYTES as u64);
        manifest.add(&format!("input {number} sha256"), &input.sha256);
        manifest.add(&format!("input {number} manifest sha256"), &input.batch.manifest_sha256);
        manifest.add(&format!("input {number} records"), input.batch.claims.records);
        manifest.add(&format!("input {number} dropped, on the block-list"), input.blocked);
        manifest.add(&format!("input {number} dropped, repeats"), input.repeats);
        manifest.add(&format!("input {number} repeats with a score over {FAR_APART} centipawns away"), input.far_apart);
    }
    let sum = |count: fn(&Input) -> u64| inputs.iter().map(count).sum::<u64>();
    manifest.add("records in all inputs", sum(|input| input.batch.claims.records));
    manifest.add("dropped in all, on the block-list", sum(|input| input.blocked));
    manifest.add("dropped in all, repeats", sum(|input| input.repeats));
    manifest.add(
        &format!("repeats in all with a score over {FAR_APART} centipawns away"),
        sum(|input| input.far_apart),
    );

    let contents = &pool.contents;
    manifest.add("records scored by Tal itself, source 2", contents.sources[usize::from(SOURCE_TAL_SELFPLAY)]);
    manifest.add("records scored by Stockfish, source 3", contents.sources[usize::from(SOURCE_STOCKFISH_LABELLED)]);
    manifest.add("records with White to move", contents.sides[0]);
    manifest.add("records with Black to move", contents.sides[1]);
    manifest.add("records in which the side to move lost", contents.results[usize::from(RESULT_LOSS)]);
    manifest.add("records in which the side to move drew", contents.results[usize::from(RESULT_DRAW)]);
    manifest.add("records in which the side to move won", contents.results[usize::from(RESULT_WIN)]);
    match settings.validation_files {
        0 => manifest.add("validation set", "none, the last records come from the same games as the others"),
        files => {
            manifest.add("validation set, inputs kept apart for it", names(&inputs[..files]));
            manifest.add("validation set, records at the end", pool.validation);
        }
    }
    manifest.add("pool file", bare_name(&settings.out));
    manifest.add("records", contents.records);
    manifest.add("bytes", contents.records * RECORD_BYTES as u64);
    manifest.add("sha256", &contents.sha256);
    manifest
}

fn names(inputs: &[Input]) -> String {
    inputs.iter().map(|input| input.batch.name.as_str()).collect::<Vec<_>>().join(", ")
}

/// What the person who made the pool should know.
fn report(inputs: &[Input], pool: &Pool, settings: &Settings) -> String {
    let width = inputs.iter().map(|input| input.batch.name.chars().count()).max().unwrap_or(0).max(5);
    let row = |cells: [String; 6]| {
        let [name, numbers @ ..] = cells;
        let numbers: String = numbers.iter().map(|number| format!("  {number:>10}")).collect();
        format!("  {name:<width$}{numbers}\n")
    };
    let mut text = row(["batch", "records", "blocked", "repeats", "far apart", "kept"].map(String::from));
    let mut all = [0; 5];
    for input in inputs {
        let numbers = [input.batch.claims.records, input.blocked, input.repeats, input.far_apart, input.kept];
        for (sum, number) in all.iter_mut().zip(numbers) {
            *sum += number;
        }
        let [a, b, c, d, e] = numbers.map(with_commas);
        text.push_str(&row([input.batch.name.clone(), a, b, c, d, e]));
    }
    let [a, b, c, d, e] = all.map(with_commas);
    text.push_str(&row(["all".to_string(), a, b, c, d, e]));
    let [records, _, repeats, far_apart, _] = all;
    text.push_str(&format!(
        "\n\
         \x20 blocked    dropped, because the position is on the block-list\n\
         \x20 repeats    dropped, because an earlier record shows the network the same\n\
         \x20            position: {} of all records\n\
         \x20 far apart  repeats whose score is more than {FAR_APART} centipawns ({} pawn) away\n\
         \x20            from that of the record that was kept: {} of the repeats\n\n",
        percent(repeats, records),
        FAR_APART / 100,
        percent(far_apart, repeats.max(1)),
    ));

    let mut teachers: Vec<&str> = inputs.iter().map(|input| input.batch.claims.scored_by.as_str()).collect();
    teachers.sort_unstable();
    teachers.dedup();
    let validation = match settings.validation_files {
        0 => "NONE. The last records of this pool come from the same games as the\n\
              others. Judged by them, a network looks better than it is. To keep whole\n\
              batches apart, use --validation-files"
            .to_string(),
        files => format!(
            "the last {} records, {} of the pool. None of their positions\n\
             is in the rest of the pool. Give tal-train this option: --val {}\n\
             Kept apart for it: {}",
            with_commas(pool.validation),
            percent(pool.validation, pool.contents.records),
            pool.validation,
            names(&inputs[..files])
        ),
    };
    text.push_str(&format!(
        "Scores from: {}\nRecords in the pool: {}\nValidation set: {validation}\nPool: {}\nsha256: {}\n",
        teachers.join(", and "),
        with_commas(pool.contents.records),
        settings.out.display(),
        pool.contents.sha256
    ));
    text
}
