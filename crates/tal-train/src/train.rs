//! A training run from start to finish.
//!
//! One run lives in one folder:
//!
//! * `config.txt`: every setting, the seed, and what the data file holds
//!   (see `config`).
//! * `log.txt`: one line per pass over the data (see `log`).
//! * `checkpoint-NNN.bin`: the complete state after pass `NNN`, with
//!   `checkpoint-000.bin` holding the random starting weights.
//!
//! The first two are published with the results, so no folder names go into
//! them, only the names of files.

use std::fmt::Write as _;
use std::fs::{self, File, TryLockError};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tal_core::nnue::checksum;
use tal_core::position::Position;
use tal_data::blocklist::BlockList;
use tal_data::record::{Record, RESULT_UNKNOWN};
use tal_data::rng::Rng;

use crate::artificial::ARTIFICIAL_WARNING;
use crate::checkpoint::{self, Checkpoint};
use crate::config::{check_config, config_text, Start};
use crate::data::{Batches, Checked, DataFile, Split};
use crate::log::{check_log, grouped, table_header, table_line, Log, Training};
use crate::manifest::Manifests;
use crate::mirror::mirror;
use crate::optimizer::{learning_rate, AdamW};
use crate::overlap::Overlap;
use crate::recipe::{self, Program};
use crate::settings::{Given, Settings};
use crate::trainer::{starting_weights, Trainer};
use crate::validation::{decimal_answer, how_to_compare, Baselines, Losses};

/// Everything about a run that does not change its result.
#[derive(Clone, Debug)]
pub struct Options {
    /// The file with the training examples.
    pub data: PathBuf,
    /// The folder of this run.
    pub run: PathBuf,
    pub threads: usize,
    /// Stop after this pass, to go on another time.
    pub stop_after: Option<u32>,
    /// The block-list to compare the data with. For a new run, `None` means
    /// that somebody asked for no comparison.
    pub blocklist: Option<PathBuf>,
}

/// How often to show on the screen that a pass is still moving.
const SHOW_PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// Starts a new run.
pub fn start(options: &Options, given: &Given) -> Result<(), String> {
    let settings = given.for_new_run()?;
    check_stop_after(options, &settings, 0)?;
    refuse_a_used_folder(&options.run)?;
    let program = Program::running()?;
    let mut data = DataFile::open(&options.data)?;
    let split = Split::new(data.examples(), settings.train, settings.validation)?;
    let manifests = Manifests::find(&options.data, std::env::var("HOME").ok().as_deref())?;
    println!("Checking the data file ({} examples) ...", grouped(data.examples()));
    let (origin_is_known, origin) = manifests.compare(&mut data)?;
    let blocklist = read_blocklist(options)?;
    let Checked { train, validation, overlap } = data.check(&split, blocklist.as_ref().map(|blocked| &blocked.list))?;

    let mut rng = Rng::new(settings.seed);
    let mut state = Checkpoint {
        recipe: recipe::fingerprint(),
        settings,
        data_bytes: data.bytes(),
        train,
        validation,
        passes_done: 0,
        steps_done: 0,
        weights: starting_weights(&mut rng),
        optimizer: AdamW::new(),
        rng: rng.state(),
        validation_loss: 0.0,
    };
    // Worked out before the folder is made, so that data the evaluations
    // cannot handle does not leave a half-started run behind.
    let baselines = Baselines::measure(&mut data, split.validation.clone(), settings.lambda, options.threads)?;
    let losses = losses(&mut data, &split, &state, options.threads)?;
    state.validation_loss = losses.validation;

    let cannot_make = |e| format!("cannot make the run folder {}: {e}", options.run.display());
    fs::create_dir_all(&options.run).map_err(cannot_make)?;
    let start = Start {
        program: &program,
        threads: options.threads,
        data_name: data.name(),
        origin: &origin,
        blocklist: &blocklist.as_ref().map_or("not compared (--no-blocklist)".to_string(), Blocked::line),
        overlap: &overlap,
        manifests: &manifests,
    };
    let config = config_text(&state, &start);
    let config_path = options.run.join("config.txt");
    let cannot_write = |e| format!("cannot write {}: {e}", config_path.display());
    let mut config_file = File::create_new(&config_path).map_err(cannot_write)?;
    reserve(&config_file, &options.run)?;
    // `sync_all` waits until the text is really on the disk. Otherwise a flat
    // battery could leave an empty file behind.
    config_file.write_all(config.as_bytes()).and_then(|_| config_file.sync_all()).map_err(cannot_write)?;

    let mut log = Log::create(&options.run)?;
    log.line("# Training log of tal-train: one line for each pass over the training examples.")?;
    log.line("# The loss says how far the answers are from the teacher's: 0 is perfect, lower is better.")?;
    log.line("#   training_loss    average over the pass, taken while the weights were changing")?;
    log.line("#   validation_loss  after the pass, on the examples set aside at the end of the data file")?;
    if losses.score_only.is_some() {
        log.line("#   score_only_loss  the same, but against the teacher's score alone, as if lambda were 1")?;
    }
    log.line("#   examples/s and seconds are for the training only, without the validation")?;
    log.line("#   learning_rate    at the last step of the pass")?;
    log.line(&format!("# {}", how_to_compare(settings.lambda)))?;
    log.line(&format!("# {}", program.line()))?;
    if let Some(warning) = program.warning() {
        log.warning(&warning)?;
    }
    if state.artificial_examples() > 0 {
        log.warning(ARTIFICIAL_WARNING)?;
    }
    for note in notes_about_the_data(&state, &split) {
        log.line(&format!("# {note}"))?;
    }
    log_overlap(&mut log, &overlap)?;
    log.line(&format!("# Manifest: {origin}"))?;
    log.line(&format!("# Block-list: {}", start.blocklist))?;
    if state.real_examples() > 0 {
        if !origin_is_known {
            log.warning(ORIGIN_WARNING)?;
        }
        if blocklist.is_none() {
            log.warning(BLOCKLIST_WARNING)?;
        }
    }
    log.line(&format!("# Threads: {}", options.threads))?;
    log.line("# For comparison, the validation loss of two simple ways of scoring:")?;
    for line in baselines.lines() {
        log.line(&format!("# {line}"))?;
    }
    if let Some(warning) = baselines.warning() {
        log.warning(warning)?;
    }
    log.line(&table_header(settings.lambda))?;
    log.line(&table_line(0, None, &losses))?;
    log.settle()?;
    state.save(&options.run)?;
    run_passes(options, &mut data, &split, state, &mut log)
}

/// Goes on with a run that was interrupted or stopped.
pub fn resume(options: &Options, given: &Given) -> Result<(), String> {
    let config_path = options.run.join("config.txt");
    let cannot_open = |e| format!("cannot open {}, so there is no run to go on with: {e}", config_path.display());
    let mut config_file = File::open(&config_path).map_err(cannot_open)?;
    reserve(&config_file, &options.run)?;
    let mut config = String::new();
    config_file.read_to_string(&mut config).map_err(cannot_open)?;

    let path = checkpoint::newest(&options.run)?;
    let state = Checkpoint::load(&path).map_err(|e| {
        format!("{e}\nTo go on from the pass before it, delete that file. Everything after it is then done again")
    })?;
    if path.file_name().is_none_or(|name| name != checkpoint::file_name(state.passes_done).as_str()) {
        return Err(format!(
            "{} holds the state after pass {}, so it has the wrong name",
            path.display(),
            state.passes_done
        ));
    }
    given.must_agree_with(&state.settings)?;
    if state.recipe != recipe::fingerprint() {
        return Err(other_recipe(&config));
    }
    check_config(&config, &state)?;
    check_log(&options.run, &state)?;
    if state.is_finished() {
        println!("Nothing to do: all {} passes of this run are done.", state.settings.passes);
        return Ok(());
    }
    check_stop_after(options, &state.settings, state.passes_done)?;

    let mut data = DataFile::open(&options.data)?;
    if data.bytes() != state.data_bytes {
        return Err(format!(
            "the data file is {} bytes long, but this run was started with one of {} bytes. A run has to \
             go on with the data it was started with",
            data.bytes(),
            state.data_bytes
        ));
    }
    let split = Split::new(data.examples(), state.settings.train, state.settings.validation)?;
    println!("Checking the data file ({} examples) ...", grouped(data.examples()));
    let blocklist = read_blocklist(options)?;
    let found = data.check(&split, blocklist.as_ref().map(|blocked| &blocked.list))?;
    if (found.train, found.validation) != (state.train, state.validation) {
        return Err("the contents of the data file have changed since this run was started. A run has to go \
                    on with the data it was started with"
            .to_string());
    }

    let program = Program::running()?;
    let mut log = Log::reopen(&options.run)?;
    log.line(&format!(
        "# Going on after pass {} with {} threads. Any later line above this one is done again",
        state.passes_done, options.threads
    ))?;
    log.line(&format!("# {}", program.line()))?;
    if let Some(warning) = program.warning() {
        log.warning(&warning)?;
    }
    if !program.parts().iter().all(|(name, value)| config.contains(&format!("\n{name} = {value}\n"))) {
        log.warning(OTHER_PROGRAM_WARNING)?;
    }
    if state.artificial_examples() > 0 {
        log.warning(ARTIFICIAL_WARNING)?;
    }
    if let Some(blocklist) = &blocklist {
        log.line(&format!("# Block-list: {}", blocklist.line()))?;
    }
    run_passes(options, &mut data, &split, state, &mut log)
}

/// Logged when a run goes on with another build of the program.
const OTHER_PROGRAM_WARNING: &str = "WARNING: this run was started by another build of tal-train (config.txt says \
     which one). Both have the same fixed recipe, but only the program that started a run is certain to end it with \
     the network its records describe.";

/// Explains why a run cannot go on with this version of the program: the
/// fixed parts of its recipe have changed. `config` is the run's own record.
fn other_recipe(config: &str) -> String {
    let changed: Vec<String> = recipe::fixed_parts()
        .iter()
        .map(|(name, value)| format!("{name} = {value}"))
        .filter(|line| !config.lines().any(|old| old == line))
        .collect();
    format!(
        "this run was started by a version of tal-train with other fixed parts of the recipe, so this version would \
         turn it into a network that no record describes. Go on with the program named in config.txt, or start a new \
         run in another folder. New or different in this version: {}",
        if changed.is_empty() { "nothing that config.txt could show".to_string() } else { changed.join("; ") }
    )
}

/// Does all the passes that are still missing.
fn run_passes(
    options: &Options,
    data: &mut DataFile,
    split: &Split,
    mut state: Checkpoint,
    log: &mut Log,
) -> Result<(), String> {
    let settings = state.settings;
    let examples = split.train.end - split.train.start;
    let batches = Batches::new(examples, settings.batch);
    let steps_per_pass = batches.count();
    let all_steps = steps_per_pass * u64::from(settings.passes);
    if state.steps_done != steps_per_pass * u64::from(state.passes_done) {
        return Err(format!(
            "the checkpoint does not add up: {} steps in {} passes of {steps_per_pass} steps",
            state.steps_done, state.passes_done
        ));
    }

    let mut trainer =
        Trainer::new(state.weights.clone(), state.optimizer.clone(), batches.largest() as usize);
    let mut rng = Rng::from_state(state.rng);
    while !state.is_finished() {
        let pass = state.passes_done + 1;
        let started = Instant::now();
        let mut last_shown = started;
        let mut loss = 0.0;
        let mut seen = 0;
        let mut rate = settings.first_rate;
        data.for_each_batch(split.train.clone(), settings.block, &batches, &mut rng, |batch| {
            rate = learning_rate(state.steps_done, all_steps, settings.first_rate, settings.last_rate);
            loss += trainer.step(batch, settings.lambda, rate, settings.decay, options.threads)?;
            state.steps_done += 1;
            seen += batch.len() as u64;
            if last_shown.elapsed() >= SHOW_PROGRESS_EVERY {
                last_shown = Instant::now();
                println!(
                    "  pass {pass} of {}: {} of {} examples, {} a second, training loss so far {:.8}",
                    settings.passes,
                    grouped(seen),
                    grouped(examples),
                    grouped((seen as f64 / started.elapsed().as_secs_f64()) as u64),
                    loss / seen as f64
                );
            }
            Ok(())
        })?;
        let seconds = started.elapsed().as_secs_f64();

        state.passes_done = pass;
        state.weights = trainer.weights.clone();
        state.optimizer = trainer.optimizer.clone();
        state.rng = rng.state();
        let losses = losses(data, split, &state, options.threads)?;
        state.validation_loss = losses.validation;
        // First the log, then the checkpoint (`log` explains why).
        let training = Training { loss: loss / examples as f64, examples, seconds, last_rate: rate };
        log.line(&table_line(pass, Some(&training), &losses))?;
        log.settle()?;
        let saved = state.save(&options.run)?;

        if state.is_finished() {
            log.line(&format!("# Finished after {pass} passes"))?;
            println!("The final state is in {}", saved.display());
        } else if options.stop_after == Some(pass) {
            log.line(&format!("# Stopped after pass {pass} of {}, as asked with --stop-after", settings.passes))?;
            println!("Go on with the same command plus --resume");
            return Ok(());
        }
    }
    Ok(())
}

/// How the network in `state` does on the validation examples.
fn losses(data: &mut DataFile, split: &Split, state: &Checkpoint, threads: usize) -> Result<Losses, String> {
    Losses::measure(data, split.validation.clone(), state.settings.lambda, threads, |record| {
        Ok(decimal_answer(&state.weights, record))
    })
}

/// Logged when nobody can tell later what a network was trained on.
const ORIGIN_WARNING: &str = "WARNING: no manifest proves where this data came from, so the records of this run \
     cannot say what the network was trained on. A data file belongs together with the .manifest.txt that was \
     written when it was made.";

/// Logged when real data is used without the comparison.
const BLOCKLIST_WARNING: &str = "WARNING: the data was not compared with the block-list, so positions from the test \
     openings may be in it. Test matches would then make the network look better than it is.";

/// The largest share of validation examples that may have something in common
/// with the training part (see `overlap`) without a warning.
const OVERLAP_LIMIT: f64 = 0.1;

/// Logged if too many positions are in both parts.
const REPEATED_WARNING: &str = "WARNING: many validation examples are not new to the network, because their \
     positions, or the mirror images of them, are in the training part too. The validation loss then looks better \
     than it should, and cannot show whether the network only memorises. Perhaps the same data was joined into this \
     file twice.";

/// Logged if too many games are in both parts.
const SAME_GAMES_WARNING: &str = "WARNING: many validation examples come from the same games as training examples. \
     Positions from one game are nearly copies of each other, so the validation loss looks better than it should, and \
     cannot show whether the network only memorises. If the data was made from games, the examples at the end of the \
     file should come from whole games that are nowhere else in it.";

/// Says how new the validation positions are to the network.
fn log_overlap(log: &mut Log, overlap: &Overlap) -> Result<(), String> {
    let share = |part: u64, whole: u64| part as f64 / whole as f64;
    let repeated = share(overlap.repeated, overlap.examples);
    log.line(&format!(
        "# Of the {} validation examples, {} ({:.1}%) show the network a position that is in the training part too",
        grouped(overlap.examples),
        grouped(overlap.repeated),
        100.0 * repeated
    ))?;
    if repeated > OVERLAP_LIMIT {
        log.warning(REPEATED_WARNING)?;
    }
    let continued = share(overlap.continued, overlap.looked_at);
    log.line(&format!(
        "# Of {} that were looked at more closely, {} ({:.1}%) are one move away from a position in the training part",
        grouped(overlap.looked_at),
        grouped(overlap.continued),
        100.0 * continued
    ))?;
    if continued > OVERLAP_LIMIT {
        log.warning(SAME_GAMES_WARNING)?;
    }
    Ok(())
}

/// The block-list, and what to call it in the records.
struct Blocked {
    name: String,
    list: BlockList,
}

impl Blocked {
    /// What the records say once the data has passed. The checksum is the one
    /// that `tal-gen` writes into its manifests too.
    fn line(&self) -> String {
        let bytes = self.list.to_bytes();
        let sum = checksum(&bytes[..bytes.len() - 8]);
        format!("{} ({} positions, checksum {sum:016x}): none of them is in the data", self.name, self.list.len())
    }
}

/// Reads the block-list, if one was given. A list that is known to lack
/// something is refused, because the data would pass the comparison with it
/// all the same.
///
/// The first version of `tal-data blocklist` left out the mirror images of
/// the test positions, which the network cannot tell from the positions
/// themselves. Its lists look just like good ones, but one position gives
/// them away. The test openings begin with the usual starting position, so it
/// is on the list. Then its mirror image has to be there too.
fn read_blocklist(options: &Options) -> Result<Option<Blocked>, String> {
    let Some(path) = &options.blocklist else { return Ok(None) };
    let list = BlockList::load(path)?;
    if list.is_empty() {
        return Err(format!("the block-list {} is empty, so comparing with it proves nothing", path.display()));
    }
    let start = Record::from_position(&Position::startpos(), 0, RESULT_UNKNOWN, 0, 0)?;
    if list.contains_record(&start) && !list.contains_record(&mirror(&start)) {
        return Err(format!(
            "the block-list {} lacks the mirror images of the test positions (colours swapped, board turned upside \
             down). To the network they are the same positions. Make the list again with 'tal-data blocklist'",
            path.display()
        ));
    }
    Ok(Some(Blocked { name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), list }))
}

/// What a reader of the log should know about the data.
fn notes_about_the_data(state: &Checkpoint, split: &Split) -> Vec<String> {
    let settings = &state.settings;
    let mut notes = Vec::new();
    let used = state.train.examples;
    let mut training = format!("Training on {} examples from the start of the data file.", grouped(used));
    if used < settings.train {
        let _ = write!(
            training,
            " That is all there are: {} were asked for, but the file has no more besides the validation examples.",
            grouped(settings.train)
        );
    }
    notes.push(training);
    let unused = split.validation.start - split.train.end;
    if unused > 0 {
        notes.push(format!(
            "{} examples between the training and the validation part are not used.",
            grouped(unused)
        ));
    }
    notes.push(format!("Validation on {} examples from the end of the data file.", grouped(state.validation.examples)));
    notes.push(format!(
        "Examples that do not say how the game ended: {} of {} for training, {} of {} for validation. \
         They use the score alone, whatever lambda is.",
        grouped(state.train.unknown_results),
        grouped(state.train.examples),
        grouped(state.validation.unknown_results),
        grouped(state.validation.examples)
    ));
    notes
}

/// Makes sure that no other `tal-train` is working in the same run folder.
/// The two would write into each other's files.
///
/// The mark is a lock on `config.txt`. It lasts for as long as the file stays
/// open, which is until the program ends. The system then takes it away, even
/// after a crash, so it can never be left behind by mistake.
fn reserve(config: &File, run: &Path) -> Result<(), String> {
    match config.try_lock() {
        Ok(()) => Ok(()),
        Err(TryLockError::WouldBlock) => {
            Err(format!("another tal-train is working in {} right now. Wait for it or stop it first", run.display()))
        }
        Err(TryLockError::Error(e)) => Err(format!("cannot reserve {} for this program: {e}", run.display())),
    }
}

/// A new run must not mix its files with those of an old one.
fn refuse_a_used_folder(run: &Path) -> Result<(), String> {
    let has_records = ["config.txt", "log.txt"].iter().any(|name| run.join(name).exists());
    let has_checkpoint = checkpoint::newest(run).is_ok();
    let problem = match (has_checkpoint, has_records) {
        (true, _) => "already holds a training run. Go on with it by adding --resume, or choose another folder",
        // Interrupted in the first moments, before anything was trained.
        (false, true) => {
            "holds a training run that was interrupted before its first checkpoint, so there is nothing to go on \
             from. Delete that folder and start again, or choose another one"
        }
        (false, false) => return Ok(()),
    };
    Err(format!("{} {problem}", run.display()))
}

fn check_stop_after(options: &Options, settings: &Settings, done: u32) -> Result<(), String> {
    match options.stop_after {
        Some(stop) if stop <= done => {
            Err(format!("--stop-after {stop} makes no sense: {done} passes are already done"))
        }
        Some(stop) if stop > settings.passes => {
            Err(format!("--stop-after {stop} makes no sense: the run has only {} passes", settings.passes))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;

    // Whole runs (repeating, interrupting, resuming, refusing) are tested
    // with the real program in `tests/command_line.rs`.

    #[test]
    fn a_folder_with_a_run_in_it_is_refused_with_the_right_advice() {
        let folder = TempFolder::new("used-folder");
        // A folder that is not there yet, an empty one, and one with
        // something else in it.
        assert_eq!(refuse_a_used_folder(&folder.path("new")), Ok(()));
        assert_eq!(refuse_a_used_folder(folder.root()), Ok(()));
        fs::write(folder.path("notes.txt"), "mine").unwrap();
        assert_eq!(refuse_a_used_folder(folder.root()), Ok(()));

        fs::write(folder.path("config.txt"), "").unwrap();
        let error = refuse_a_used_folder(folder.root()).unwrap_err();
        assert!(error.contains("Delete that folder") && !error.contains("--resume"), "{error}");
        fs::write(folder.path("checkpoint-000.bin"), "").unwrap();
        assert!(refuse_a_used_folder(folder.root()).unwrap_err().contains("--resume"));
        fs::remove_file(folder.path("config.txt")).unwrap();
        assert!(refuse_a_used_folder(folder.root()).unwrap_err().contains("--resume"));
    }
}
