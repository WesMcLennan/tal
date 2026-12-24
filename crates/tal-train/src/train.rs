//! A training run from start to finish.
//!
//! One run lives in one folder:
//!
//! * `config.txt`: every setting, the seed, and what the data file holds.
//!   Written once at the start.
//! * `log.txt`: one line per pass over the data. Lines are only ever added,
//!   never changed.
//! * `checkpoint-NNN.bin`: the complete state after pass `NNN`, with
//!   `checkpoint-000.bin` holding the random starting weights.
//!
//! The first two are published with the results, so no folder names go into
//! them, only the names of files.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tal_data::blocklist::BlockList;
use tal_data::rng::Rng;

use crate::checkpoint::{self, Checkpoint};
use crate::data::{Batches, DataFile, PartSummary, Split, SOURCE_NAMES};
use crate::optimizer::{learning_rate, AdamW};
use crate::settings::{Given, Settings};
use crate::trainer::{starting_weights, Trainer};
use crate::validation::{average_loss, decimal_answer, Baselines};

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
    /// A block-list to check the data against.
    pub blocklist: Option<PathBuf>,
}

/// How often to show on the screen that a pass is still moving.
const SHOW_PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// Starts a new run.
pub fn start(options: &Options, given: &Given) -> Result<(), String> {
    let settings = given.for_new_run()?;
    check_stop_after(options, &settings, 0)?;
    refuse_a_used_folder(&options.run)?;
    let mut data = DataFile::open(&options.data)?;
    let split = Split::new(data.examples(), settings.train, settings.validation)?;
    let manifest = read_manifest(&options.data, std::env::var("HOME").ok().as_deref())?;
    let (train, validation, blocklist) = check_data(&mut data, &split, options)?;

    let mut rng = Rng::new(settings.seed);
    let mut state = Checkpoint {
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
    state.validation_loss = validation_loss(&mut data, &split, &state, options.threads)?;

    let cannot_make = |e| format!("cannot make the run folder {}: {e}", options.run.display());
    fs::create_dir_all(&options.run).map_err(cannot_make)?;
    let config = config_text(&state, &data, &split, options.threads, &blocklist, manifest.as_deref());
    let config_path = options.run.join("config.txt");
    let cannot_write = |e| format!("cannot write {}: {e}", config_path.display());
    let mut config_file = File::create_new(&config_path).map_err(cannot_write)?;
    reserve(&config_file, &options.run)?;
    config_file.write_all(config.as_bytes()).map_err(cannot_write)?;

    let mut log = Log::create(&options.run)?;
    log.line("# Training log of tal-train: one line for each pass over the training examples.")?;
    log.line("# The loss says how far the answers are from the teacher's: 0 is perfect, lower is better.")?;
    log.line("#   training_loss    average over the pass, taken while the weights were changing")?;
    log.line("#   validation_loss  after the pass, on examples that are never trained on")?;
    log.line("#   examples/s and seconds are for the training only, without the validation")?;
    log.line("#   learning_rate    at the last step of the pass")?;
    for note in notes_about_the_data(&state, &split) {
        log.line(&format!("# {note}"))?;
    }
    log.line(&format!("# Threads: {}", options.threads))?;
    log.line("# For comparison, the validation loss of two simple ways of scoring:")?;
    for line in baselines.lines() {
        log.line(&format!("# {line}"))?;
    }
    if let Some(warning) = baselines.warning() {
        eprintln!("{warning}");
        log.line(&format!("# {warning}"))?;
    }
    log.line(TABLE_HEADER)?;
    log.line(&table_line(0, None, state.validation_loss))?;
    state.save(&options.run)?;
    run_passes(options, &mut data, &split, state, &mut log)
}

/// Goes on with a run that was interrupted or stopped.
pub fn resume(options: &Options, given: &Given) -> Result<(), String> {
    let config_path = options.run.join("config.txt");
    let config_file = File::open(&config_path)
        .map_err(|e| format!("cannot open {}, so there is no run to go on with: {e}", config_path.display()))?;
    reserve(&config_file, &options.run)?;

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
    let (train, validation, _) = check_data(&mut data, &split, options)?;
    if (train, validation) != (state.train, state.validation) {
        return Err("the contents of the data file have changed since this run was started. A run has to go \
                    on with the data it was started with"
            .to_string());
    }

    let mut log = Log::reopen(&options.run)?;
    log.line(&format!(
        "# Going on after pass {} with {} threads. Any later line above this one is done again",
        state.passes_done, options.threads
    ))?;
    run_passes(options, &mut data, &split, state, &mut log)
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
        if !trainer.weights.all_finite() {
            return Err(format!(
                "some weights are no longer normal numbers after pass {pass}, so the training has gone wrong"
            ));
        }

        state.passes_done = pass;
        state.weights = trainer.weights.clone();
        state.optimizer = trainer.optimizer.clone();
        state.rng = rng.state();
        state.validation_loss = validation_loss(data, split, &state, options.threads)?;
        // The line goes into the log before the checkpoint is saved. If the
        // run dies in between, the pass is done again and logged again, with
        // a note about it. The other way round, a line could go missing.
        let training = Training { loss: loss / examples as f64, examples, seconds, last_rate: rate };
        log.line(&table_line(pass, Some(&training), state.validation_loss))?;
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

/// The loss of the network in `state` on the validation examples.
fn validation_loss(data: &mut DataFile, split: &Split, state: &Checkpoint, threads: usize) -> Result<f64, String> {
    average_loss(data, split.validation.clone(), state.settings.lambda, threads, |record| {
        Ok(decimal_answer(&state.weights, record))
    })
}

/// Reads both parts of the data from end to end, so that anything damaged is
/// found now and not hours later. Also returns a note on the block-list.
fn check_data(
    data: &mut DataFile,
    split: &Split,
    options: &Options,
) -> Result<(PartSummary, PartSummary, String), String> {
    let (blocked, note) = match &options.blocklist {
        None => (None, "not checked by tal-train (no --blocklist was given)".to_string()),
        Some(path) => {
            let list = BlockList::load(path)?;
            if list.is_empty() {
                return Err(format!(
                    "the block-list {} is empty, so checking against it proves nothing",
                    path.display()
                ));
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let note = format!("checked against {name}: none of its {} positions is in the data", list.len());
            (Some(list), note)
        }
    };
    println!("Checking the data file ({} examples) ...", grouped(data.examples()));
    let train = data.check_part(split.train.clone(), blocked.as_ref())?;
    let validation = data.check_part(split.validation.clone(), blocked.as_ref())?;
    if train.sources[0] + validation.sources[0] > 0 {
        eprintln!("{ARTIFICIAL_WARNING}");
    }
    Ok((train, validation, note))
}

/// Shown and logged whenever artificial data is involved.
pub const ARTIFICIAL_WARNING: &str = "WARNING: this data includes ARTIFICIAL TEST DATA (source value 0). \
     A network trained on it is for testing the trainer only and must never play a recorded game.";

/// What a reader of the log should know about the data.
fn notes_about_the_data(state: &Checkpoint, split: &Split) -> Vec<String> {
    let settings = &state.settings;
    let mut notes = Vec::new();
    if state.artificial_examples() > 0 {
        notes.push(ARTIFICIAL_WARNING.to_string());
    }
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
    notes.push(format!("Validation on {} examples from the end of it.", grouped(state.validation.examples)));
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

/// Everything that is needed to do this run again.
fn config_text(
    state: &Checkpoint,
    data: &DataFile,
    split: &Split,
    threads: usize,
    blocklist: &str,
    manifest: Option<&str>,
) -> String {
    let s = &state.settings;
    let batches = Batches::new(state.train.examples, s.batch);
    let mut text = String::from("# One training run of tal-train: every setting, the seed and the data.\n");
    if state.artificial_examples() > 0 {
        let _ = writeln!(text, "# {ARTIFICIAL_WARNING}");
    }
    let mut section = |title: &str, lines: &[(&str, String)]| {
        let _ = write!(text, "\n# {title}\n");
        for (key, value) in lines {
            let _ = writeln!(text, "{key} = {value}");
        }
    };
    section(
        "Settings. Together with the data they decide the network, byte for byte",
        &[
            ("program", format!("tal-train {}", env!("CARGO_PKG_VERSION"))),
            ("network", "(768 -> 128) x 2 -> 1".to_string()),
            ("seed", s.seed.to_string()),
            ("training_examples_asked_for", s.train.to_string()),
            ("training_examples", state.train.examples.to_string()),
            ("validation_examples", s.validation.to_string()),
            ("passes", s.passes.to_string()),
            ("batch", s.batch.to_string()),
            ("batches_are_between", format!("{} and {} examples", batches.smallest(), batches.largest())),
            ("block", s.block.to_string()),
            ("learning_rate_first", s.first_rate.to_string()),
            ("learning_rate_last", s.last_rate.to_string()),
            ("weight_decay", s.decay.to_string()),
            ("lambda", s.lambda.to_string()),
            ("steps_per_pass", batches.count().to_string()),
            ("steps", (batches.count() * u64::from(s.passes)).to_string()),
        ],
    );
    section(
        "The number of threads when the run was started. It changes the speed, not the result",
        &[("threads", threads.to_string())],
    );
    section(
        "The data file",
        &[
            ("data_file", data.name().to_string()),
            ("data_bytes", data.bytes().to_string()),
            ("data_examples", data.examples().to_string()),
            ("data_examples_not_used", (split.validation.start - split.train.end).to_string()),
            ("block_list", blocklist.to_string()),
        ],
    );
    for (title, name, part) in [
        ("The training part, from the start of the file", "training", &state.train),
        ("The validation part, from the end of the file", "validation", &state.validation),
    ] {
        let mut lines = vec![(format!("{name}_checksum"), format!("{:016x} (FNV-1a, 64 bits)", part.checksum))];
        for ((value, meaning), count) in SOURCE_NAMES.iter().zip(part.sources) {
            lines.push((format!("{name}_source_{value}"), format!("{count} ({meaning})")));
        }
        lines.push((format!("{name}_result_unknown"), part.unknown_results.to_string()));
        let lines: Vec<(&str, String)> = lines.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        section(title, &lines);
    }
    match manifest {
        None => text.push_str(&format!("\n# There is no {MANIFEST} in the folder of the data file\n")),
        Some(manifest) => {
            let _ = write!(text, "\n# Copy of {MANIFEST} from the folder of the data file (~ is the home folder)\n");
            for line in manifest.lines() {
                let _ = writeln!(text, "{}", format!("| {line}").trim_end());
            }
        }
    }
    text
}

/// The notes about where the data came from, written by the tools that made
/// it (design 5.2).
const MANIFEST: &str = "MANIFEST.txt";

/// Reads the manifest next to the data file, if there is one. `home` is the
/// user's home folder. Its name is replaced by `~`, because the text is going
/// to be published and the folder is usually named after a person.
fn read_manifest(data: &Path, home: Option<&str>) -> Result<Option<String>, String> {
    let path = data.with_file_name(MANIFEST);
    match fs::read_to_string(&path) {
        Ok(text) => Ok(Some(match home {
            Some(home) if home.len() > 1 => text.replace(home.trim_end_matches('/'), "~"),
            _ => text,
        })),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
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

/// The names of the columns in the log. The columns line up, and are also
/// easy for a program to take apart at the spaces.
const TABLE_HEADER: &str = "pass  training_loss  validation_loss  examples/s   seconds  learning_rate";

/// What the log says about the training in one pass.
struct Training {
    loss: f64,
    examples: u64,
    seconds: f64,
    last_rate: f64,
}

/// One line of the table. The starting weights have a validation loss but no
/// training to report.
fn table_line(pass: u32, training: Option<&Training>, validation_loss: f64) -> String {
    let (loss, speed, seconds, rate) = match training {
        Some(t) => (
            format!("{:.8}", t.loss),
            format!("{:.0}", t.examples as f64 / t.seconds),
            format!("{:.1}", t.seconds),
            format!("{:.9}", t.last_rate),
        ),
        None => ("-".into(), "-".into(), "-".into(), "-".into()),
    };
    format!("{pass:>4}  {loss:>13}  {validation_loss:>15.8}  {speed:>10}  {seconds:>8}  {rate:>13}")
}

/// The log file. Every line also goes to the screen.
struct Log {
    file: File,
    path: PathBuf,
}

impl Log {
    fn create(run: &Path) -> Result<Log, String> {
        let path = run.join("log.txt");
        let file = File::create_new(&path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(Log { file, path })
    }

    /// Opens the log of an earlier start, to add to its end.
    fn reopen(run: &Path) -> Result<Log, String> {
        let path = run.join("log.txt");
        let problem = |e: std::io::Error| format!("cannot open {}: {e}", path.display());
        let mut file = OpenOptions::new().read(true).append(true).open(&path).map_err(problem)?;
        // If the last line was cut off in the middle, end it first.
        if file.metadata().map_err(problem)?.len() > 0 {
            let mut last = [0u8];
            file.seek(SeekFrom::End(-1)).and_then(|_| file.read_exact(&mut last)).map_err(problem)?;
            if last != *b"\n" {
                file.write_all(b"\n").map_err(problem)?;
            }
        }
        Ok(Log { file, path })
    }

    fn line(&mut self, text: &str) -> Result<(), String> {
        println!("{text}");
        self.file
            .write_all(format!("{text}\n").as_bytes())
            .map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }
}

/// A whole number with commas, so that people can read it: 50,000,000.
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;

    // Whole runs (repeating, interrupting, resuming, refusing) are tested
    // with the real program in `tests/command_line.rs`.

    #[test]
    fn long_numbers_get_commas() {
        for (number, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (16_384, "16,384"),
            (123_456, "123,456"),
            (50_000_000, "50,000,000"),
        ] {
            assert_eq!(grouped(number), text);
        }
    }

    #[test]
    fn the_table_lines_up_with_its_header() {
        let training = Training { loss: 0.012345678, examples: 50_000_000, seconds: 40.0, last_rate: 0.000993910 };
        let line = table_line(3, Some(&training), 0.01);
        assert_eq!(line, "   3     0.01234568       0.01000000     1250000      40.0    0.000993910");
        let start = table_line(0, None, 0.25);
        assert_eq!(start, "   0              -       0.25000000           -         -              -");
        for text in [&line, &start] {
            assert_eq!(text.len(), TABLE_HEADER.len());
            assert_eq!(text.split_whitespace().count(), TABLE_HEADER.split_whitespace().count());
        }
    }

    #[test]
    fn the_log_is_only_added_to() {
        let folder = TempFolder::new("log");
        assert!(Log::reopen(folder.root()).is_err(), "there is no log yet");
        let mut log = Log::create(folder.root()).unwrap();
        log.line("one").unwrap();
        drop(log);
        assert!(Log::create(folder.root()).is_err(), "an old log must not be replaced");

        // A line that was cut off half way is ended before going on.
        let path = folder.path("log.txt");
        fs::write(&path, "one\ntw").unwrap();
        Log::reopen(folder.root()).unwrap().line("three").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntw\nthree\n");
        Log::reopen(folder.root()).unwrap().line("four").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "one\ntw\nthree\nfour\n");
    }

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

    #[test]
    fn the_manifest_is_read_without_the_name_of_the_home_folder() {
        let folder = TempFolder::new("manifest");
        let data = folder.path("data.bin");
        assert_eq!(read_manifest(&data, Some("/Users/somebody")), Ok(None));
        fs::write(folder.path(MANIFEST), "from /Users/somebody/tal/x.zst\nsha256 abc\n").unwrap();
        for home in ["/Users/somebody", "/Users/somebody/"] {
            let text = read_manifest(&data, Some(home)).unwrap().unwrap();
            assert_eq!(text, "from ~/tal/x.zst\nsha256 abc\n");
        }
        // Without a home folder, or with the top folder as home, the text
        // stays as it is.
        for home in [None, Some("/"), Some("")] {
            let text = read_manifest(&data, home).unwrap().unwrap();
            assert_eq!(text, "from /Users/somebody/tal/x.zst\nsha256 abc\n");
        }
        fs::write(folder.path(MANIFEST), [0xff, 0xfe]).unwrap();
        assert!(read_manifest(&data, None).unwrap_err().contains(MANIFEST), "not text");
    }
}
