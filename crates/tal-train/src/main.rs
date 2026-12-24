//! `tal-train`: trains Tal's neural network.
//!
//! This file only reads the command line, calls the library next to it
//! (`lib.rs` explains what is where) and prints the answers. Every problem
//! ends the program with a message on standard error and an exit code other
//! than 0: 2 if the command line was wrong, 1 for everything else.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use tal_core::nnue::{FILE_BYTES, SMALL_FILE_BYTES};
use tal_data::console::{print, remark};
use tal_data::say;
use tal_data::sha256::sha256;
use tal_train::artificial::{self, ARTIFICIAL_WARNING};
use tal_train::check::{compare, Difference};
use tal_train::checkpoint::{self, Checkpoint};
use tal_train::data::{DataFile, Split};
use tal_train::export::write_network;
use tal_train::flags::Flags;
use tal_train::log::grouped;
use tal_train::manifest::Manifests;
use tal_train::settings::Given;
use tal_train::shrink::shrink;
use tal_train::train::{self, Options};
use tal_train::validation::{how_to_compare, Baselines};

const HELP: &str = "\
tal-train: trains Tal's neural network (see docs/phase2-design.md, section 6)

The usual order:  train, then export, then check-net.  shrink makes a smaller
file of a finished network.  baseline and make-test-data stand on their own.
The log of a finished run names the pass with the lowest validation loss.

tal-train train --data <file> --run <folder> --seed <number>
                --blocklist <file> [more settings]
    Trains a network. The data file is a row of 32-byte training examples. If
    there is a <data file>.manifest.txt next to it, it must fit the file. The
    run folder gets config.txt, log.txt and a checkpoint after every pass.
      --blocklist <file>   the list of test positions (made by tal-data
                           blocklist). The run does not start if one of them
                           is in the data
      --no-blocklist       instead of --blocklist, to go without that check.
                           For artificial data
      --train <count>      examples to train on, from the start of the file
                           (default 50000000; if the file has fewer, all but
                           the validation examples)
      --val <count>        examples to set aside for validation, from the end
                           of the file. A pool made by tal-data names its
                           validation set in its manifest. That number is the
                           default then, and one that would mix the set with
                           the training examples is refused. For other files
                           the default is 1000000. The examples should come
                           from games that are nowhere else in the file,
                           because positions from one game are nearly copies
                           of each other. The log gives a warning if many do
                           not
      --passes <count>     how often to go through the examples (default 20)
      --batch <count>      examples per change of the weights (default 16384).
                           If that does not divide evenly, all batches are made
                           a little smaller, so that they stay equal
      --lr <number>        learning rate at the first step (default 0.001)
      --final-lr <number>  learning rate at the last step (default 0.00001)
      --decay <number>     weight decay (default 0.01)
      --lambda <number>    1 = the teacher's score only, 0 = the game result
                           only, in between = a mix (default 1). An example
                           without a known result always uses the score. The
                           losses of runs with different lambdas cannot be
                           compared: a result is harder to predict than a
                           score. The log gives a second loss for that
      --block <count>      examples held in memory at a time (default 1048576,
                           which is 32 megabytes)
      --threads <count>    default: one for every processor core. Changes the
                           speed, not the result
      --stop-after <pass>  stop after this pass, to go on another time

tal-train train --data <file> --run <folder> --resume
    Goes on with a run that was stopped or interrupted, from its newest
    checkpoint. It ends with exactly the same network as a run without a
    break. The settings come from the checkpoint and cannot be changed.
    --threads, --blocklist and --stop-after can be given again.

tal-train export --run <folder> --out <file.talnet>
tal-train export --checkpoint <file> --out <file.talnet>
    Rounds the weights to whole numbers and writes the network file the engine
    reads. --run takes the end of a finished run, --checkpoint any checkpoint.
    A network trained with artificial data gets only a file name that begins
    with ARTIFICIAL-.

tal-train check-net --run <folder> --net <file.talnet> --data <file>
tal-train check-net --checkpoint <file> --net <file.talnet> --data <file>
    Shows what the engine makes of the network. Every number in the file is
    compared with its trained weight. Then the validation examples of the run
    are scored in three ways: with the trained weights, with the rounded
    weights, and with the engine's own whole-number arithmetic. Fails if the
    numbers are wrong, if the last two ways differ by more than dropped
    fractions explain, if rounding spoils the network, or if the network is of
    no use anyway.
      --threads <count>    default: one for every processor core

tal-train shrink --net <file.talnet> --out <file.talnet>
    Writes the same network into a new file of about half the size. Nothing is
    rounded. The new file is read back, and unless every number that a position
    can use is the same as in the old file, this fails. Tal plays exactly the
    same moves with either file. The two have different checksums, so what Tal
    prints when it loads a network says which of them it was.

tal-train baseline --data <file>
    Prints the validation loss of the old hand-typed evaluation, to compare a
    network with, and that of always answering \"equal\". As with train, the
    file must fit its manifest if it has one.
      --val <count>        validation examples, from the end of the file
                           (default: as for train)
      --lambda <number>    as for train (default 1). Must be the one of the
                           run that is compared with
      --threads <count>    default: one for every processor core

tal-train make-test-data --out <file> --count <count> --seed <number>
    Makes ARTIFICIAL examples for testing the trainer: random moves, scored by
    the hand-typed evaluation. Never use them for a network that will play.

tal-train help
    Prints this text.
";

/// Why the program has to stop.
enum Trouble {
    /// The command line makes no sense.
    Usage(String),
    /// The command was fine, but something went wrong.
    Failed(String),
}

fn main() -> ExitCode {
    let words: Result<Vec<String>, _> = std::env::args_os().skip(1).map(|word| word.into_string()).collect();
    let outcome = match words {
        Ok(words) => run(&words),
        Err(word) => Err(Trouble::Usage(format!("{} is not readable text", word.display()))),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(Trouble::Usage(message)) => {
            remark(&format!("tal-train: {message}\nFor help: tal-train help"));
            ExitCode::from(2)
        }
        Err(Trouble::Failed(message)) => {
            remark(&format!("tal-train: ERROR: {message}"));
            ExitCode::from(1)
        }
    }
}

fn run(words: &[String]) -> Result<(), Trouble> {
    let Some((command, rest)) = words.split_first() else {
        return Err(Trouble::Usage("no command was given".to_string()));
    };
    let wants_help = |word: &String| word == "--help" || word == "-h";
    if command == "help" || words.iter().any(wants_help) {
        print(HELP);
        return Ok(());
    }
    match command.as_str() {
        "train" => train_command(rest),
        "export" => export_command(rest),
        "check-net" => check_command(rest),
        "shrink" => shrink_command(rest),
        "baseline" => baseline_command(rest),
        "make-test-data" => test_data_command(rest),
        other => Err(Trouble::Usage(format!("there is no command '{other}'"))),
    }
}

fn train_command(words: &[String]) -> Result<(), Trouble> {
    let flags = Flags::read(
        words,
        &[
            "--data", "--run", "--seed", "--train", "--val", "--passes", "--batch", "--lr", "--final-lr", "--decay",
            "--lambda", "--block", "--threads", "--blocklist", "--stop-after",
        ],
        &["--resume", "--no-blocklist"],
    )
    .map_err(Trouble::Usage)?;
    let resume = flags.is_set("--resume");
    let read = || -> Result<(Options, Given), String> {
        match (flags.text("--blocklist"), flags.is_set("--no-blocklist")) {
            (Some(_), true) => return Err("--blocklist and --no-blocklist contradict each other".to_string()),
            // Easy to forget, and nothing would show later that it was. So
            // going without the check has to be asked for.
            (None, false) if !resume => {
                return Err("a new run needs --blocklist <file>, the list of test positions that must not be \
                            trained on, or --no-blocklist to go without that check"
                    .to_string());
            }
            _ => {}
        }
        let options = Options {
            data: flags.path("--data")?,
            run: flags.path("--run")?,
            threads: threads(&flags)?,
            stop_after: flags.number("--stop-after")?,
            blocklist: flags.text("--blocklist").map(PathBuf::from),
        };
        let given = Given {
            train: flags.number("--train")?,
            validation: flags.number("--val")?,
            passes: flags.number("--passes")?,
            batch: flags.number("--batch")?,
            block: flags.number("--block")?,
            first_rate: flags.number("--lr")?,
            last_rate: flags.number("--final-lr")?,
            decay: flags.number("--decay")?,
            lambda: flags.number("--lambda")?,
            seed: flags.number("--seed")?,
        };
        Ok((options, given))
    };
    let (options, given) = read().map_err(Trouble::Usage)?;
    if resume {
        train::resume(&options, &given).map_err(Trouble::Failed)
    } else {
        // Settings that make no sense are the command line's fault.
        given.for_new_run().map_err(Trouble::Usage)?;
        train::start(&options, &given).map_err(Trouble::Failed)
    }
}

fn export_command(words: &[String]) -> Result<(), Trouble> {
    let flags = Flags::read(words, &["--run", "--checkpoint", "--out"], &[]).map_err(Trouble::Usage)?;
    let out = flags.path("--out").map_err(Trouble::Usage)?;
    let source = chosen_source(&flags).map_err(Trouble::Usage)?;
    let export = || -> Result<(), String> {
        let state = source.load()?;
        let network = write_network(&state, &out)?;
        say!("Wrote {} ({} bytes)", out.display(), grouped(FILE_BYTES as u64));
        // The engine shows the first of these when it loads the file. The list
        // of networks and the match script go by the second.
        say!("  checksum         {:016x}", network.file_checksum());
        say!("  sha256           {}", sha256(&network.to_bytes()));
        let settings = &state.settings;
        say!("  trained          {} of {} passes, seed {}", state.passes_done, settings.passes, settings.seed);
        say!("  validation loss  {:.8} before rounding (lambda {})", state.validation_loss, settings.lambda);
        say!("It was read back from the disk and the engine's own reader accepts it.");
        say!("Next: tal-train check-net, which shows what the rounding costs.");
        warn_about_artificial_data(&state);
        Ok(())
    };
    export().map_err(Trouble::Failed)
}

fn shrink_command(words: &[String]) -> Result<(), Trouble> {
    let flags = Flags::read(words, &["--net", "--out"], &[]).map_err(Trouble::Usage)?;
    let net = flags.path("--net").map_err(Trouble::Usage)?;
    let out = flags.path("--out").map_err(Trouble::Usage)?;
    let done = shrink(&net, &out).map_err(Trouble::Failed)?;

    let (old, new) = (done.before.to_bytes(), done.after.to_bytes());
    say!("Wrote {} ({} bytes)", out.display(), grouped(new.len() as u64));
    say!("  checksum         {:016x}", done.after.file_checksum());
    say!("  sha256           {}", sha256(&new));
    say!("It was made from {} ({} bytes)", net.display(), grouped(old.len() as u64));
    say!("  checksum         {:016x}", done.before.file_checksum());
    say!("  sha256           {}", sha256(&old));
    say!("It was read back from the disk. All {} numbers that a position can use", grouped(done.compared));
    say!("are the same in both files, so Tal plays exactly the same moves with either.");
    let in_full = (new.len() - SMALL_FILE_BYTES) / 2;
    say!("{} of them do not fit into one byte. The new file has those in full.", grouped(in_full as u64));
    Ok(())
}

fn check_command(words: &[String]) -> Result<(), Trouble> {
    let flags = Flags::read(words, &["--run", "--checkpoint", "--net", "--data", "--threads"], &[])
        .map_err(Trouble::Usage)?;
    let source = chosen_source(&flags).map_err(Trouble::Usage)?;
    let net = flags.path("--net").map_err(Trouble::Usage)?;
    let data = flags.path("--data").map_err(Trouble::Usage)?;
    let threads = threads(&flags).map_err(Trouble::Usage)?;
    check_net(&source, &net, &data, threads).map_err(Trouble::Failed)
}

fn check_net(source: &Source, net: &Path, data: &Path, threads: usize) -> Result<(), String> {
    let state = source.load()?;
    let file = std::fs::read(net).map_err(|e| format!("cannot read {}: {e}", net.display()))?;

    // The examples must be the ones that were set aside in this run. In any
    // other file, or any other part, there could be examples the network was
    // trained on, and its loss would look better than it is.
    let mut data = DataFile::open(data)?;
    let split = Split::new(data.examples(), state.settings.train, state.settings.validation)?;
    let part = data.check_part(split.validation.clone(), None, |_| Ok(()))?;
    if data.bytes() != state.data_bytes || part != state.validation {
        return Err(format!("{} is not the data this network was trained with", data.name()));
    }

    let lambda = state.settings.lambda;
    let report = compare(&state.weights, &file, &mut data, split.validation, lambda, threads)?;
    say!("{} validation examples, scored in three ways:", grouped(report.examples));
    say!("  (a) the trainer's decimals with the trained weights");
    say!("  (b) the trainer's decimals with the rounded weights");
    say!("  (c) the engine's whole numbers, from the network file");
    say!("");
    say!("difference in centipawns              largest     average");
    let line = |name: &str, d: &Difference| say!("  {name:<32} {:>10.3}  {:>10.3}", d.largest, d.average);
    line("(b) against (c), must be about 1", &report.rounded_against_engine);
    line("(a) against (b)", &report.trained_against_rounded);
    line("(a) against (c), price of rounding", &report.trained_against_engine);
    say!("  largest price of rounding at: {}", report.trained_against_engine.position);
    say!("");
    say!("validation loss (lambda {lambda})");
    say!("  (a) {:.8}", report.loss_trained);
    say!("  (b) {:.8}", report.loss_rounded);
    say!("  (c) {:.8}   <- this is what will play", report.loss_engine);
    say!("      {:.8}   for always answering \"equal\"", report.loss_equal);
    warn_about_artificial_data(&state);

    let verdict = report.verdict()?;
    if (report.loss_trained - state.validation_loss).abs() > 1e-9 {
        return Err(format!(
            "the loss of (a) should be the one saved with the checkpoint, {:.12}, but it is {:.12}",
            state.validation_loss, report.loss_trained
        ));
    }
    say!("");
    say!("{verdict}");
    Ok(())
}

fn baseline_command(words: &[String]) -> Result<(), Trouble> {
    let flags = Flags::read(words, &["--data", "--val", "--lambda", "--threads"], &[]).map_err(Trouble::Usage)?;
    let path = flags.path("--data").map_err(Trouble::Usage)?;
    // The other settings play no part here; the defaults only have to pass
    // the same checks as for training.
    let given = Given {
        validation: flags.number("--val").map_err(Trouble::Usage)?,
        lambda: flags.number("--lambda").map_err(Trouble::Usage)?,
        seed: Some(0),
        ..Given::default()
    };
    given.for_new_run().map_err(Trouble::Usage)?;
    let threads = threads(&flags).map_err(Trouble::Usage)?;
    let baseline = || -> Result<(), String> {
        let mut data = DataFile::open(&path)?;
        let manifests = Manifests::find(&path, None)?;
        let settings = given.or_validation(manifests.validation_set(data.examples())?).for_new_run()?;
        let split = Split::new(data.examples(), settings.train, settings.validation)?;
        let (_, origin) = manifests.compare(&mut data)?;
        let part = data.check_part(split.validation.clone(), None, |_| Ok(()))?;
        let baselines = Baselines::measure(&mut data, split.validation, settings.lambda, threads)?;
        say!(
            "Validation loss on the last {} examples of {} (lambda {}):",
            grouped(part.examples),
            data.name(),
            settings.lambda
        );
        for line in baselines.lines() {
            say!("{line}");
        }
        say!("{}", how_to_compare(settings.lambda));
        say!("Manifest: {origin}");
        if let Some(warning) = baselines.warning() {
            remark(warning);
        }
        if part.sources[0] > 0 {
            remark(ARTIFICIAL_WARNING);
        }
        Ok(())
    };
    baseline().map_err(Trouble::Failed)
}

fn test_data_command(words: &[String]) -> Result<(), Trouble> {
    let flags = Flags::read(words, &["--out", "--count", "--seed"], &[]).map_err(Trouble::Usage)?;
    let out = flags.path("--out").map_err(Trouble::Usage)?;
    let count = flags.needed_number("--count").map_err(Trouble::Usage)?;
    let seed = flags.needed_number("--seed").map_err(Trouble::Usage)?;
    let text = artificial::write_file(&out, count, seed).map_err(Trouble::Failed)?;
    print(&text);
    Ok(())
}

/// Where to take trained weights from.
enum Source {
    /// The end of a finished run.
    Run(PathBuf),
    /// One particular checkpoint.
    Checkpoint(PathBuf),
}

fn chosen_source(flags: &Flags) -> Result<Source, String> {
    match (flags.text("--run"), flags.text("--checkpoint")) {
        (Some(run), None) => Ok(Source::Run(PathBuf::from(run))),
        (None, Some(file)) => Ok(Source::Checkpoint(PathBuf::from(file))),
        _ => Err("give either --run <folder> or --checkpoint <file>".to_string()),
    }
}

impl Source {
    fn load(&self) -> Result<Checkpoint, String> {
        match self {
            Source::Checkpoint(file) => Checkpoint::load(file),
            Source::Run(run) => {
                let newest = checkpoint::newest(run)?;
                let state = Checkpoint::load(&newest)?;
                if !state.is_finished() {
                    // Taking a half-trained network for a finished one is an
                    // easy mistake, so it has to be asked for by name.
                    return Err(format!(
                        "this run is not finished: {} of {} passes are done. To use it as it is, name the \
                         file: --checkpoint {}",
                        state.passes_done,
                        state.settings.passes,
                        newest.display()
                    ));
                }
                Ok(state)
            }
        }
    }
}

/// The number of threads: as asked, or one for every processor core.
fn threads(flags: &Flags) -> Result<usize, String> {
    let threads = match flags.number("--threads")? {
        Some(threads) => threads,
        None => std::thread::available_parallelism()
            .map_err(|e| format!("cannot find out how many processor cores there are ({e}). Give --threads"))?
            .get(),
    };
    if (1..=256).contains(&threads) {
        Ok(threads)
    } else {
        Err("--threads must be between 1 and 256".to_string())
    }
}

fn warn_about_artificial_data(state: &Checkpoint) {
    if state.artificial_examples() > 0 {
        remark(ARTIFICIAL_WARNING);
    }
}
