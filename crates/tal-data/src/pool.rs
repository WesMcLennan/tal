//! The `pool` command: turns batches of self-play games into one file in
//! random order, the pool that the trainer reads.
//!
//! Five things happen on the way:
//!
//! 1. Every batch must fit the manifest tal-gen wrote for it, and its scores
//!    must make sense (`batch.rs`).
//! 2. Positions on the block-list are dropped. tal-gen skips them too, but a
//!    batch may be older than today's list.
//! 3. Positions that came late in the count towards the 50-move rule are dropped,
//!    if the teacher was told that count. It moves its scores towards 0 as the
//!    draw comes nearer, for a reason that the network cannot see (`counter.rs`).
//!    Batches made since the evening of 24 December 2026 do not have this fault.
//! 4. Repeats are dropped: of all records that show the network the same
//!    position, only the first one stays. A position and its mirror image
//!    count as the same (`mirror.rs`). Often the repeat has another score than
//!    the record that stays. So the batches whose teacher was not told the count
//!    of rule 3 are read before those whose teacher was: their scores are the
//!    better ones. How often two scores are far apart is counted, because it
//!    shows how much the scores can be trusted.
//! 5. The rest is shuffled.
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
//! the network would look better than it is. So whole batches can be kept
//! apart, the last ones by name. Their records come last in the pool, in a
//! random order of their own.
//!
//! No position is on both sides, since repeats are dropped. And it is always
//! the training part that loses them, because the batches kept apart are read
//! first. So the validation set does not depend on the other batches. Two
//! pools that keep the same batches apart, with the same block-list and seed,
//! end with exactly the same bytes. Then it is fair to compare the networks
//! trained on the two by their validation loss.
//!
//! For the same reason nothing is dropped from these batches because of the
//! 50-move rule. Otherwise a new pool would end with other positions than the
//! old ones, and no new network could be compared with an old one. The price: a
//! few of the positions by which a network is judged have scores too close to 0.
//! To judge by better ones, keep newer batches apart.

use std::collections::hash_map::{Entry, HashMap};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::batch::Batch;
use crate::blocklist::BlockList;
use crate::buckets::{rng_for, Fingerprint};
use crate::counter::HalfMoveCounter;
use crate::manifest::{
    bare_name, beside, prepare_output, with_ending, Manifest, Program, VALID, VALIDATION_LINE,
    VALIDATION_SHA256_LINE,
};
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

/// Noted in place of a pile: the record is dropped before anybody looks for
/// repeats, because its position is on the block-list or came too late in the
/// count towards the 50-move rule. All smaller numbers are piles.
const LEFT_OUT: u8 = u8::MAX;

/// From this 50-move counter on, positions are left out of the batches in which
/// it moved the scores, unless another limit is asked for.
///
/// How far the counter alone moves the scores was measured on 558 positions
/// (`docs/research/network-exam.md`, section 7), on the same scale as the error
/// of Tal's networks, which is 5 to 8. From 20 to 39 half-moves it is 0.7, from 40
/// to 59 it is 1.9, from 60 to 79 it is 4.1, and after that 20.9. By these numbers
/// a limit of 40 takes away about nine tenths of the harm, for 4% of the positions
/// in the old batches. A limit of 20 would cost 7% of them.
pub const COUNTER_LIMIT: u32 = 40;

/// Two scores of the same position are far apart if they differ by more than
/// this many centipawns.
const FAR_APART: u16 = 100;

/// What was asked for on the command line.
pub struct Settings {
    pub out: PathBuf,
    pub seed: u64,
    pub blocklist: PathBuf,
    /// How many batches to keep apart as the validation set, the last ones by
    /// name.
    pub validation_files: usize,
    /// Leave out the positions with this 50-move counter or a higher one, if the
    /// teacher was told the counter. `None`: leave out none of them.
    pub counter_limit: Option<u32>,
    /// Always `PILE_SIZE`, except in tests.
    pub pile_size: u64,
}

/// One batch, and what became of its records.
struct Input {
    batch: Batch,
    sha256: String,
    blocked: u64,
    /// Late in the count towards the 50-move rule.
    late: u64,
    repeats: u64,
    /// This many of the repeats have a score far away from the one that stays.
    far_apart: u64,
    kept: u64,
}

impl Input {
    fn new(batch: Batch) -> Input {
        Input { batch, sha256: String::new(), blocked: 0, late: 0, repeats: 0, far_apart: 0, kept: 0 }
    }
}

/// Makes the pool `settings.out` from these batches. Answers with a report.
pub fn run<P: AsRef<Path>>(files: &[P], settings: &Settings) -> Result<String, String> {
    let program = Program::running()?;
    let blocklist = load_list(&settings.blocklist)?;
    let mut inputs = open_all(files, settings.validation_files)?;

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

/// Opens the batches and puts them into the order in which they are read. If a
/// position is in several of them, the first one decides about its score.
///
/// 1. The ones to be kept apart for validation, which are the last ones by name.
/// 2. Those whose teacher was always told that the 50-move counter is 0.
/// 3. The older ones, in which the counter moved the scores.
///
/// Within each of these groups they are sorted by name. After that, nothing
/// depends on the order on the command line or on the folders.
fn open_all<P: AsRef<Path>>(files: &[P], validation_files: usize) -> Result<Vec<Input>, String> {
    let open = |file: &P| Batch::open(file.as_ref()).map(Input::new);
    let mut inputs = files.iter().map(open).collect::<Result<Vec<_>, _>>()?;
    inputs.sort_by(|a, b| a.batch.name.cmp(&b.batch.name));
    if let Some(pair) = inputs.windows(2).find(|pair| pair[0].batch.name == pair[1].batch.name) {
        return Err(format!(
            "two of the batches are called {}. If they are one and the same file, give it only once. If not, \
             rename one of them and its manifest, because the pool's manifest tells batches apart by their names",
            pair[0].batch.name
        ));
    }
    if validation_files >= inputs.len() {
        return Err(format!(
            "{validation_files} of {} batches are to be kept apart for validation, so none is left to train on",
            inputs.len()
        ));
    }
    inputs.rotate_right(validation_files);
    // This keeps the order of the names within each group. `false` comes first.
    inputs[validation_files..].sort_by_key(|input| !input.batch.claims.counter_at_0);
    Ok(inputs)
}

/// Which pile every record belongs to.
struct Piles {
    count: u8,
    /// The pile of every record, or `LEFT_OUT`. In the order of the batches,
    /// and of the records in each batch.
    noted: Vec<u8>,
    /// Of all records that are on a pile.
    fingerprint: Fingerprint,
}

/// Reads and checks all batches, and deals their records onto piles.
fn deal(inputs: &mut [Input], blocklist: &BlockList, settings: &Settings) -> Result<Piles, String> {
    let records: u64 = inputs.iter().map(|input| input.batch.claims.records).sum();
    let count = records.div_ceil(settings.pile_size).clamp(1, u64::from(LEFT_OUT));
    let mut noted = Vec::with_capacity(records as usize);
    let mut fingerprint = Fingerprint::default();
    let secret = rng_for(settings.seed, "choose a pile").next_u64();
    for (i, input) in inputs.iter_mut().enumerate() {
        // The limit is not for the batches that are kept apart, which come first
        // (see above), nor for those in which the counter did not move the scores.
        let is_exempt = i < settings.validation_files || input.batch.claims.counter_at_0;
        let limit = if is_exempt { None } else { settings.counter_limit };
        let mut counter = HalfMoveCounter::default();
        let (blocked, late) = (&mut input.blocked, &mut input.late);
        input.sha256 = input.batch.read(|record, bytes| {
            // The counter follows the whole batch, whatever becomes of a record.
            let half_moves = counter.next(record);
            if blocklist.contains_record(record) {
                *blocked += 1;
                noted.push(LEFT_OUT);
            } else if limit.is_some_and(|limit| half_moves >= limit) {
                *late += 1;
                noted.push(LEFT_OUT);
            } else {
                // Every position has random numbers of its own. The first of
                // them says which pile it is.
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
    let contents = Contents::of(path, blocklist, validation)?;

    // Every record that was dealt has to be in the pool or among the repeats,
    // once, and none that is blocked. This is not taken on trust, but checked
    // with what is in the file now.
    let kept: u64 = inputs.iter().map(|input| input.kept).sum();
    let complete = contents.records == kept && contents.fingerprint.and(repeats) == piles.fingerprint;
    if !complete || contents.blocked > 0 {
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
    let mut write = |records: &[[u8; RECORD_BYTES]]| {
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
            let changed = || format!("{} was changed while it was being read", input.batch.path.display());
            let mut batch = RecordFile::open(&input.batch.path)?;
            if batch.total() != input.batch.claims.records {
                return Err(changed());
            }
            while let Some(bytes) = batch.next_bytes()? {
                if noted.next() != Some(&pile) {
                    continue;
                }
                let record = Record::from_bytes(&bytes).map_err(|_| changed())?;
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
        rng.shuffle(&mut training);
        write(&training)?;
    }
    // The order in which these were found depends on the number of piles, and
    // so on the size of the other batches. After sorting, it no longer does.
    validation.sort_unstable();
    rng_for(settings.seed, "shuffle the validation set").shuffle(&mut validation);
    write(&validation)?;
    out.sync_all().map_err(|e| format!("cannot write the pool: {e}"))?;
    Ok((validation.len() as u64, repeats))
}

/// What is in a finished pool, counted in the file itself.
struct Contents {
    records: u64,
    /// How many of them show a position that is on the block-list.
    blocked: u64,
    sha256: String,
    /// Of the validation set alone.
    validation_sha256: String,
    fingerprint: Fingerprint,
    /// How many records have each value of these fields.
    sources: [u64; 256],
    results: [u64; 256],
    sides: [u64; 2],
}

impl Contents {
    /// Reads the pool. Its last `validation` records are the validation set.
    fn of(path: &Path, blocklist: &BlockList, validation: u64) -> Result<Contents, String> {
        let mut file = RecordFile::open(path)?;
        let mut blocked = 0;
        let (mut sha256, mut validation_sha256) = (Sha256::new(), Sha256::new());
        let mut fingerprint = Fingerprint::default();
        let (mut sources, mut results, mut sides) = ([0; 256], [0; 256], [0; 2]);
        while let Some(record) = file.next_record()? {
            blocked += u64::from(blocklist.contains_record(&record));
            let bytes = record.to_bytes();
            sha256.update(&bytes);
            if file.left() < validation {
                validation_sha256.update(&bytes);
            }
            fingerprint.add(&bytes);
            sources[usize::from(record.source)] += 1;
            results[usize::from(record.result)] += 1;
            sides[record.side_to_move().idx()] += 1;
        }
        let (sha256, validation_sha256) = (sha256.finish(), validation_sha256.finish());
        let records = file.total();
        Ok(Contents { records, blocked, sha256, validation_sha256, fingerprint, sources, results, sides })
    }
}

/// The pool's manifest.
///
/// tal-train reads five of its lines. `status` has to be VALID, and `bytes` and
/// `sha256` have to fit the pool. The names tal-gen has for these two,
/// `data_bytes` and `data_checksum_fnv1a`, mean the same to it. So no line
/// about something else, such as a batch, may have one of these five names. The
/// other two lines give the size and the fingerprint of the validation set
/// (`VALIDATION_LINE` and `VALIDATION_SHA256_LINE`).
///
/// tal-train copies the whole manifest into the record of a training run,
/// which will be public. So no folder names may be in it.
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
    manifest.add(
        "limit for the 50-move counter",
        match settings.counter_limit {
            Some(limit) => format!("{limit} half-moves, where the teacher was told the real counter"),
            None => "none".to_string(),
        },
    );
    manifest.add("input files", inputs.len());
    for (i, input) in inputs.iter().enumerate() {
        let number = i + 1;
        let claims = &input.batch.claims;
        manifest.add(&format!("input {number}"), &input.batch.name);
        manifest.add(&format!("input {number} made by"), &claims.made_by);
        manifest.add(&format!("input {number} program commit"), &claims.commit);
        manifest.add(&format!("input {number} evaluation"), &claims.evaluation);
        manifest.add(&format!("input {number} block-list checksum"), &claims.blocklist);
        manifest.add(&format!("input {number} scored by"), claims.scored_by());
        let told = if claims.counter_at_0 { "always 0" } else { "the real one" };
        manifest.add(&format!("input {number} 50-move counter that the teacher was told"), told);
        manifest.add(&format!("input {number} bytes"), claims.records * RECORD_BYTES as u64);
        manifest.add(&format!("input {number} sha256"), &input.sha256);
        manifest.add(&format!("input {number} manifest sha256"), &input.batch.manifest_sha256);
        manifest.add(&format!("input {number} records"), claims.records);
        manifest.add(&format!("input {number} dropped, on the block-list"), input.blocked);
        manifest.add(&format!("input {number} dropped, too close to the 50-move rule"), input.late);
        manifest.add(&format!("input {number} dropped, repeats"), input.repeats);
        manifest.add(&format!("input {number} repeats with a score over {FAR_APART} centipawns away"), input.far_apart);
    }
    let sum = |count: fn(&Input) -> u64| inputs.iter().map(count).sum::<u64>();
    manifest.add("records in all inputs", sum(|input| input.batch.claims.records));
    manifest.add("dropped in all, on the block-list", sum(|input| input.blocked));
    manifest.add("dropped in all, too close to the 50-move rule", sum(|input| input.late));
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
            manifest.add(VALIDATION_LINE, pool.validation);
            manifest.add(VALIDATION_SHA256_LINE, &contents.validation_sha256);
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
    let row = |name: &str, cells: [String; 6]| {
        let cells: String = cells.iter().map(|cell| format!("  {cell:>10}")).collect();
        format!("  {name:<width$}{cells}\n")
    };
    let mut text = row("batch", ["records", "blocked", "late", "repeats", "far apart", "kept"].map(String::from));
    let mut all = [0; 6];
    for input in inputs {
        let numbers =
            [input.batch.claims.records, input.blocked, input.late, input.repeats, input.far_apart, input.kept];
        for (sum, number) in all.iter_mut().zip(numbers) {
            *sum += number;
        }
        text.push_str(&row(&input.batch.name, numbers.map(with_commas)));
    }
    text.push_str(&row("all", all.map(with_commas)));
    let [records, _, late, repeats, far_apart, _] = all;
    let which_are_late = match settings.counter_limit {
        Some(limit) => format!(
            "dropped, because no pawn had moved and nothing was captured for\n\
             \x20            {limit} half-moves or more, and the teacher was told so: {} of\n\
             \x20            all records. As the 50-move rule comes near, it moves its\n\
             \x20            scores towards 0, a draw. Nothing is dropped for this reason\n\
             \x20            from batches that are kept apart, or whose teacher was not told",
            percent(late, records)
        ),
        None => "not looked for, because of --counter-limit none".to_string(),
    };
    text.push_str(&format!(
        "\n\
         \x20 blocked    dropped, because the position is on the block-list\n\
         \x20 late       {which_are_late}\n\
         \x20 repeats    dropped, because an earlier record (in the order of this table)\n\
         \x20            shows the network the same position: {} of all records\n\
         \x20 far apart  repeats whose score is more than {FAR_APART} centipawns ({} pawn) away\n\
         \x20            from that of the record that was kept: {} of the repeats\n\n",
        percent(repeats, records),
        FAR_APART / 100,
        percent(far_apart, repeats.max(1)),
    ));

    let in_order = |mut names: Vec<String>| {
        names.sort_unstable();
        names.dedup();
        names
    };
    let scored_by = in_order(inputs.iter().map(|input| input.batch.claims.scored_by()).collect());
    let teachers = in_order(inputs.iter().map(|input| input.batch.claims.teacher.clone()).collect());
    if teachers.len() > 1 {
        text.push_str(
            "WARNING: the scores come from more than one teacher. 100 centipawns of one need not\n\
             mean the same as 100 of another, so a network trained on this pool learns a mixture.\n\n",
        );
    }
    let validation = match settings.validation_files {
        0 => "NONE. The last records of this pool come from the same games as the\n\
              others. Judged by them, a network looks better than it is. To keep whole\n\
              batches apart, use --validation-files"
            .to_string(),
        files => format!(
            "the last {} records, {} of the pool. None of their positions\n\
             is in the rest of the pool. tal-train knows this from the manifest, so it needs\n\
             no --val (it would be --val {})\n\
             Kept apart for it: {}",
            with_commas(pool.validation),
            percent(pool.validation, pool.contents.records),
            pool.validation,
            names(&inputs[..files])
        ),
    };
    text.push_str(&format!(
        "Scores from: {}\nRecords in the pool: {}\nValidation set: {validation}\nPool: {}\nsha256: {}\n",
        scored_by.join(", and "),
        with_commas(pool.contents.records),
        settings.out.display(),
        pool.contents.sha256
    ));
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch::Claims;
    use crate::blocklist::record_key;
    use tal_core::nnue::checksum;
    use tal_core::position::Position;

    /// Nine records: a pawn on each square of the second rank, and the first
    /// one of these boards once more.
    fn nine_records() -> Vec<[u8; RECORD_BYTES]> {
        let board = |file: usize| format!("4k3/8/8/8/8/8/{}P{}/4K3 w - - 0 1", "1".repeat(file), "1".repeat(7 - file));
        [0, 1, 2, 3, 4, 5, 6, 7, 0]
            .map(|file| Position::from_fen(&board(file)).unwrap())
            .map(|pos| Record::from_position(&pos, 90, RESULT_WIN, 8, SOURCE_TAL_SELFPLAY).unwrap().to_bytes())
            .to_vec()
    }

    /// Makes a pool from these records in the folder. But between the first
    /// and the second reading, the batch and the block-list are changed.
    fn make_with_change(
        folder: &Path,
        change: impl Fn(&mut Vec<[u8; RECORD_BYTES]>),
        other_list: &BlockList,
    ) -> Result<Pool, String> {
        let mut records = nine_records();
        let path = folder.join("batch.bin");
        fs::write(&path, records.as_flattened()).unwrap();
        let claims = Claims {
            records: 9,
            checksum: checksum(records.as_flattened()),
            made_by: String::new(),
            commit: String::new(),
            evaluation: String::new(),
            blocklist: String::new(),
            teacher: String::new(),
            depth: None,
            counter_at_0: false,
            score_limit: 2_000,
            source: SOURCE_TAL_SELFPLAY,
        };
        let batch = Batch { path: path.clone(), name: String::new(), claims, manifest_sha256: String::new() };
        let mut inputs = [Input::new(batch)];
        // Three piles.
        let settings = Settings {
            out: PathBuf::new(),
            seed: 1,
            blocklist: PathBuf::new(),
            validation_files: 0,
            counter_limit: Some(COUNTER_LIMIT),
            pile_size: 3,
        };
        let piles = deal(&mut inputs, &BlockList::empty(), &settings)?;
        change(&mut records);
        fs::write(&path, records.as_flattened()).unwrap();
        let out = folder.join("pool.bin.part");
        stack(&mut inputs, &piles, other_list, &settings, &mut File::create(&out).unwrap(), &out)
    }

    #[test]
    fn a_batch_that_is_changed_while_it_is_read_spoils_the_pool() {
        let folder = std::env::temp_dir().join(format!("tal-data-pool-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let no_list = BlockList::empty();
        let changes: [(&str, fn(&mut Vec<[u8; RECORD_BYTES]>)); 8] = [
            ("another score", |records| records[4][24] ^= 1),
            ("another score of a repeat", |records| records[8][24] ^= 1),
            ("one record less", |records| records.truncate(8)),
            ("one record more", |records| records.push(records[3])),
            ("one record twice in place of another", |records| records[4] = records[5]),
            ("no longer a record", |records| records[2][8] |= 7),
            ("half of it gone", |records| records.truncate(4)),
            ("all gone", |records| records.clear()),
        ];
        let spoiled = changes.map(|(what, change)| (what, make_with_change(&folder, change, &no_list).err()));
        let unchanged = make_with_change(&folder, |_| {}, &no_list);
        // The finished pool is compared with the block-list once more. So even
        // a blocked position that was dealt onto a pile by mistake is noticed.
        let fifth = Record::from_bytes(&nine_records()[4]).unwrap();
        let blocked = make_with_change(&folder, |_| {}, &BlockList::from_keys(vec![record_key(&fifth)]));
        fs::remove_dir_all(&folder).unwrap();

        for (what, problem) in spoiled {
            assert!(problem.as_ref().is_some_and(|text| text.contains("changed while")), "{what}: {problem:?}");
        }
        let pool = unchanged.unwrap();
        assert_eq!((pool.contents.records, pool.validation), (8, 0));
        assert!(blocked.is_err());
    }
}
