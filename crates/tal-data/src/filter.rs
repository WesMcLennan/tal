//! The `filter-lichess` command: turns the Lichess evaluations file into
//! training examples.
//!
//! `stream.rs` applies rules 1 to 5 of the design's section 5.3. This file
//! applies the last two, turns each score to the mover's point of view, packs
//! the position into a 32-byte record, and deals the records into 64 buckets
//! (see `buckets.rs`).
//!
//! None of the settings has a default, because a wrong one would quietly
//! spoil the data. The most dangerous one is whose point of view the scores
//! are from, so that one is even checked against the data while reading. If
//! the data disagrees with the setting, or gives no clear answer, the run
//! ends with an error and its manifest says INVALID, and `shuffle` will
//! refuse to touch the result. If the data clearly says the opposite of the
//! setting, the run does not even go on to the end of the file.

use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};

use crate::blocklist::BlockList;
use crate::buckets::{BucketWriter, MANIFEST_NAME};
use crate::input::InputFile;
use crate::lichess::{Reason, SCORE_CUTOFF};
use crate::manifest::{bare_name, Manifest, Program, INCOMPLETE, INVALID, VALID};
use crate::openings::load_list;
use crate::point_of_view::ScoresFrom;
use crate::pretty::with_commas;
use crate::record::{Record, RESULT_UNKNOWN, SOURCE_LICHESS_EVALS};
use crate::sha256::sha256;
use crate::stream::{read_stream, Candidate, Report};

/// Everything the person running the command decides.
#[derive(Clone, Debug)]
pub struct Settings {
    pub blocklist: PathBuf,
    /// Rule 6: positions searched less deeply than this are dropped.
    pub min_depth: u8,
    pub scores_from: ScoresFrom,
    pub seed: u64,
    /// The folder for the buckets. It must be empty or not exist yet.
    pub out: PathBuf,
    /// Which file the input comes from.
    pub input: InputFile,
}

/// Rules 6 and 7, and the conversion into a training example. Answers with
/// the example, or with the rule the position breaks.
pub fn finish(
    candidate: &Candidate<'_>,
    min_depth: u8,
    scores_from: ScoresFrom,
    list: &BlockList,
) -> Result<Result<Record, Reason>, String> {
    if candidate.depth < u64::from(min_depth) {
        return Ok(Err(Reason::TooShallow));
    }
    let score = scores_from.to_mover(candidate.cp, candidate.pos.side_to_move());
    let mut record = Record::from_position(
        candidate.pos,
        i32::try_from(score).map_err(|_| format!("a score of {score} got past rule 3, which is a bug"))?,
        RESULT_UNKNOWN,
        candidate.depth.min(255) as u8,
        SOURCE_LICHESS_EVALS,
    )?;
    // The file does not say how far into a game a position is. 0 means
    // "unknown"; the board code would have filled in a 1.
    record.fullmove = 0;
    if list.contains_record(&record) {
        return Ok(Err(Reason::Blocked));
    }
    Ok(Ok(record))
}

/// Reads the stream, writes the buckets, and judges the run as a whole.
pub fn run(input: impl BufRead, settings: &Settings) -> Result<Report, String> {
    let program = Program::running()?;
    let list = load_list(&settings.blocklist)?;
    if list.is_empty() {
        return Err(format!(
            "{} is an empty block-list. It would let the test openings into the training data",
            settings.blocklist.display()
        ));
    }
    prepare_folder(&settings.out)?;
    let manifest_path = settings.out.join(MANIFEST_NAME);
    // If the run is interrupted, this is what remains.
    start_manifest(settings, &list, INCOMPLETE, &program).save(&manifest_path)?;

    let mut buckets = BucketWriter::create(&settings.out, settings.seed)?;
    let reading = read_stream(input, None, Some(settings.scores_from), |candidate| {
        match finish(&candidate, settings.min_depth, settings.scores_from, &list)? {
            Ok(record) => buckets.add(&record).map(|()| None),
            Err(reason) => Ok(Some(reason)),
        }
    })?;
    let contents = buckets.finish()?;

    let mut problems = reading.problems();
    // If reading was broken off, the reason is among the problems already.
    if reading.lines != settings.input.lines && !reading.gave_up() {
        problems.push(format!(
            "{} lines were read, but the file must have {}. Either the input was cut short, or this is not the \
             file it is said to be",
            with_commas(reading.lines),
            with_commas(settings.input.lines)
        ));
    }
    let finding = reading.check.finding();
    match &finding {
        Err(why) => problems.push(format!("the point of view of the scores is not clear: {why}")),
        Ok(found) if *found != settings.scores_from => problems.push(format!(
            "WRONG POINT OF VIEW: the setting says '{}', but the data says the scores are from '{}'{}",
            settings.scores_from.word(),
            found.word(),
            reading.broken_off()
        )),
        Ok(_) => {}
    }
    if reading.kept == 0 {
        problems.push("not a single position was kept".to_string());
    }
    if contents.total() != reading.kept {
        problems.push("the buckets do not hold as many records as were kept, which is a bug".to_string());
    }

    let status = if problems.is_empty() { VALID } else { INVALID };
    let mut manifest = start_manifest(settings, &list, status, &program);
    for (i, problem) in problems.iter().enumerate() {
        manifest.add(&format!("problem {}", i + 1), problem);
    }
    for (i, warning) in reading.warnings().iter().enumerate() {
        manifest.add(&format!("warning {}", i + 1), warning);
    }
    manifest.add("lines read", reading.lines);
    for reason in Reason::ALL {
        manifest.add(&format!("dropped by {}", reason.label()), reading.dropped(reason));
    }
    manifest.add("kept", reading.kept);
    manifest.add("point of view found in the data", finding.map_or("not clear", ScoresFrom::word));
    for (group, share) in reading.check.percentages() {
        manifest.add(&format!("score sign, {group}"), share);
    }
    manifest.add("score sign, left out because the score is 0", reading.check.zeros());
    contents.describe(&mut manifest);
    manifest.save(&manifest_path)?;

    let text = format!(
        "Lines read: {}\n\n{}\n{}{}\nBuckets and manifest are in {}\n",
        with_commas(reading.lines),
        reading.rules_table(&[], "kept"),
        reading.check.report(),
        reading.examples_table(),
        settings.out.display()
    );
    Ok(Report { text, problems })
}

/// The first part of the manifest: the settings.
fn start_manifest(settings: &Settings, list: &BlockList, status: &str, program: &Program) -> Manifest {
    let mut manifest = Manifest::new("filter-lichess", status, program);
    settings.input.describe(&mut manifest);
    manifest.add("block-list file", bare_name(&settings.blocklist));
    manifest.add("block-list keys", list.len());
    manifest.add("block-list sha256", sha256(&list.to_bytes()));
    manifest.add("depth cut-off", settings.min_depth);
    manifest.add("score cut-off", SCORE_CUTOFF);
    manifest.add("point of view of the scores, as set", settings.scores_from.word());
    manifest.add("seed", settings.seed);
    manifest
}

/// Makes the folder for the buckets. Refuses one that has something in it.
fn prepare_folder(folder: &Path) -> Result<(), String> {
    let trouble = |e: std::io::Error| format!("cannot use the folder {}: {e}", folder.display());
    fs::create_dir_all(folder).map_err(trouble)?;
    if fs::read_dir(folder).map_err(trouble)?.next().is_some() {
        return Err(format!(
            "the folder {} is not empty. Nothing is overwritten: move it away or choose another name",
            folder.display()
        ));
    }
    Ok(())
}
