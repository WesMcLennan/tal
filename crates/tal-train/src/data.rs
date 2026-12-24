//! The data file: splitting it, checking it, and handing out its examples in
//! a random order.
//!
//! A data file is a plain row of training examples of 32 bytes each
//! (`tal_data::record`). The real one holds about 50 million of them, 1.6
//! gigabytes, on a laptop with 8 gigabytes of memory. So the file is never
//! loaded as a whole. It is read one **block** at a time, by default about a
//! million examples (32 megabytes).
//!
//! **Two parts that never mix.** The network is trained on examples from the
//! start of the file. Examples from the end are set aside for **validation**:
//! they are never trained on, only used to see how well the network does on
//! positions it has not been shown. If it did well on the training part and
//! badly here, it would be memorising instead of finding patterns.
//!
//! That only works if the positions really are new to it, which the numbers of
//! the examples do not promise. `DataFile::check` finds out (see `overlap`).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use tal_core::nnue::RunningChecksum;
use tal_core::types::PieceType;
use tal_data::blocklist::BlockList;
use tal_data::record::{
    Record, RECORD_BYTES, RESULT_UNKNOWN, SOURCE_LICHESS_EVALS, SOURCE_STOCKFISH_LABELLED,
    SOURCE_TAL_SELFPLAY, SOURCE_TEST_DATA,
};
use tal_data::rng::Rng;

use crate::overlap::{Comparison, Overlap};

/// One example exactly as it is stored in the file.
pub type RawRecord = [u8; RECORD_BYTES];

/// How many different `source` values there are, and what they mean.
pub const SOURCES: usize = 4;
pub const SOURCE_NAMES: [(u8, &str); SOURCES] = [
    (SOURCE_TEST_DATA, "artificial test data"),
    (SOURCE_LICHESS_EVALS, "Lichess evaluations"),
    (SOURCE_TAL_SELFPLAY, "Tal self-play"),
    (SOURCE_STOCKFISH_LABELLED, "Stockfish-labelled"),
];

/// How many examples are read at a time when the order does not matter.
pub const READ_AT_ONCE: u64 = 1 << 16;

/// How many examples share one checksum in `DataFile::pages` (128 kilobytes).
const PAGE: u64 = 1 << 12;

/// An open data file.
///
/// A training run reads its file again in every pass, for hours. If another
/// program wrote into the file meanwhile, the rest of the run would use other
/// data than its records describe, and nothing would show it. So the file is
/// divided into pages, and a checksum of each page is kept from the first
/// time it is read. If a page is different later, reading it is an error.
pub struct DataFile {
    file: File,
    name: String,
    examples: u64,
    /// The checksums of the pages that have been read so far.
    pages: Vec<Option<u64>>,
}

impl DataFile {
    pub fn open(path: &Path) -> Result<DataFile, String> {
        let shown = path.display();
        let file = File::open(path).map_err(|e| format!("cannot open the data file {shown}: {e}"))?;
        let info = file.metadata().map_err(|e| format!("cannot look at the data file {shown}: {e}"))?;
        if !info.is_file() {
            return Err(format!("{shown} is not a file"));
        }
        let bytes = info.len();
        if bytes == 0 {
            return Err(format!("the data file {shown} is empty"));
        }
        if bytes % RECORD_BYTES as u64 != 0 {
            return Err(format!(
                "the data file {shown} is {bytes} bytes long, which is not a whole number of \
                 {RECORD_BYTES}-byte examples. It is damaged, cut short, or not a data file"
            ));
        }
        // Only the file's own name is remembered, not the folders it is in:
        // it ends up in records that are published.
        let name = match path.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            None => return Err(format!("{shown} is not the name of a file")),
        };
        let examples = bytes / RECORD_BYTES as u64;
        Ok(DataFile { file, name, examples, pages: vec![None; examples.div_ceil(PAGE) as usize] })
    }

    /// The file's name, without the folders.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn examples(&self) -> u64 {
        self.examples
    }

    pub fn bytes(&self) -> u64 {
        self.examples * RECORD_BYTES as u64
    }

    /// Reads the examples with these numbers (counted from 0) into `buffer`,
    /// replacing what was in it. Refuses a file that has changed since it was
    /// first read.
    pub fn read(&mut self, range: Range<u64>, buffer: &mut Vec<RawRecord>) -> Result<(), String> {
        if range.start > range.end || range.end > self.examples {
            return Err(format!(
                "examples {} to {} were asked for, but {} holds only {}",
                range.start, range.end, self.name, self.examples
            ));
        }
        // Only whole pages can be compared, so the ones at both ends are read
        // completely and cut to size afterwards.
        let start = range.start / PAGE * PAGE;
        let end = self.examples.min(range.end.next_multiple_of(PAGE));
        buffer.resize((end - start) as usize, [0; RECORD_BYTES]);
        self.file
            .seek(SeekFrom::Start(start * RECORD_BYTES as u64))
            .and_then(|_| self.file.read_exact(buffer.as_flattened_mut()))
            .map_err(|e| format!("cannot read examples {start} to {end} of {}: {e}", self.name))?;
        for (page, examples) in (start / PAGE..).zip(buffer.chunks(PAGE as usize)) {
            let sum = quick_checksum(examples);
            if *self.pages[page as usize].get_or_insert(sum) != sum {
                return Err(format!(
                    "{} changed while the program was using it, somewhere in the examples {} to {} (counted from 0). \
                     Put the file back as it was and start again. A training run can go on with --resume",
                    self.name,
                    page * PAGE,
                    page * PAGE + examples.len() as u64 - 1
                ));
            }
        }
        buffer.truncate((range.end - start) as usize);
        buffer.drain(..(range.start - start) as usize);
        Ok(())
    }

    /// Goes through a part of the file in order, `READ_AT_ONCE` examples at a
    /// time. `visit` gets the number of the first example and the examples.
    pub fn for_each_chunk(
        &mut self,
        range: Range<u64>,
        mut visit: impl FnMut(u64, &[RawRecord]) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut buffer = Vec::new();
        let mut at = range.start;
        while at < range.end {
            let end = range.end.min(at + READ_AT_ONCE);
            self.read(at..end, &mut buffer)?;
            visit(at, &buffer)?;
            at = end;
        }
        Ok(())
    }

    /// Goes once through a part of the file in a random order and hands it out
    /// in batches (see `Batches`). Every example turns up exactly once.
    ///
    /// The order is made in two steps, so that only one block has to be in
    /// memory: the blocks are taken in a random order, and the examples
    /// inside each block are shuffled. All of it comes from `rng`, which
    /// moves on every time, so each pass over the data gets a new order.
    ///
    /// This mixes well only if the file itself is already in random order.
    /// `tal-data shuffle` takes care of that.
    pub fn for_each_batch(
        &mut self,
        range: Range<u64>,
        block: u64,
        batches: &Batches,
        rng: &mut Rng,
        mut use_batch: impl FnMut(&[RawRecord]) -> Result<(), String>,
    ) -> Result<(), String> {
        let examples = range.end - range.start;
        assert!(block > 0, "blocks cannot be empty");
        assert_eq!(batches.examples(), examples, "these batches are for another number of examples");
        let mut blocks: Vec<u64> = (0..examples.div_ceil(block)).collect();
        rng.shuffle(&mut blocks);

        let mut loaded = Vec::new();
        // A batch may need examples from two blocks or more, so it is
        // collected here.
        let mut collected: Vec<RawRecord> = Vec::with_capacity(batches.largest() as usize);
        let mut done = 0;
        for number in blocks {
            let start = range.start + number * block;
            let end = range.end.min(start + block);
            self.read(start..end, &mut loaded)?;
            rng.shuffle(&mut loaded);
            let mut rest: &[RawRecord] = &loaded;
            while !rest.is_empty() {
                let size = batches.size(done) as usize;
                let (now, later) = rest.split_at(rest.len().min(size - collected.len()));
                collected.extend_from_slice(now);
                rest = later;
                if collected.len() == size {
                    use_batch(&collected)?;
                    collected.clear();
                    done += 1;
                }
            }
        }
        assert!(collected.is_empty() && done == batches.count(), "the batches do not add up");
        Ok(())
    }

    /// Reads both parts from end to end, so that anything damaged is found
    /// now and not hours later, and reports what is in them. If a block-list
    /// is given, also refuses any position that is on it. That goes for the
    /// validation part too: networks are chosen by their loss there, so test
    /// positions must not play a part in it.
    pub fn check(&mut self, split: &Split, blocked: Option<&BlockList>) -> Result<Checked, String> {
        let mut comparison = Comparison::new(split.validation.end - split.validation.start);
        let validation =
            self.check_part(split.validation.clone(), blocked, |record| comparison.validation_example(record))?;
        let train = self.check_part(split.train.clone(), blocked, |record| {
            comparison.training_example(record);
            Ok(())
        })?;
        Ok(Checked { train, validation, overlap: comparison.result() })
    }

    /// Checks one part. `visit` gets every example.
    pub fn check_part(
        &mut self,
        range: Range<u64>,
        blocked: Option<&BlockList>,
        mut visit: impl FnMut(&Record) -> Result<(), String>,
    ) -> Result<PartSummary, String> {
        let name = self.name.clone();
        let mut summary = PartSummary {
            examples: range.end - range.start,
            sources: [0; SOURCES],
            unknown_results: 0,
            checksum: 0,
        };
        let mut checksum = RunningChecksum::new();
        self.for_each_chunk(range, |first, examples| {
            checksum.add(examples.as_flattened());
            for (i, raw) in examples.iter().enumerate() {
                let problem = |what: String| {
                    format!("{name}: example number {} (counted from 0) {what}", first + i as u64)
                };
                let record = check_example(raw).map_err(|e| problem(format!("is damaged: {e}")))?;
                if blocked.is_some_and(|list| list.contains_record(&record)) {
                    return Err(problem(format!(
                        "is on the block-list of test positions, which must never be trained on: {}",
                        record.to_fen()
                    )));
                }
                summary.sources[usize::from(record.source)] += 1;
                summary.unknown_results += u64::from(record.result == RESULT_UNKNOWN);
                visit(&record).map_err(problem)?;
            }
            Ok(())
        })?;
        summary.checksum = checksum.value();
        Ok(summary)
    }
}

/// What the check of a data file found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checked {
    pub train: PartSummary,
    pub validation: PartSummary,
    /// How new the validation positions are to the network.
    pub overlap: Overlap,
}

/// What a part of the data file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartSummary {
    pub examples: u64,
    /// How many examples came from each source (see `SOURCE_NAMES`).
    pub sources: [u64; SOURCES],
    /// How many examples do not say how their game ended.
    pub unknown_results: u64,
    /// A number that changes if any byte of the part changes.
    pub checksum: u64,
}

/// Unpacks one example and refuses anything that cannot be right.
fn check_example(raw: &RawRecord) -> Result<Record, String> {
    let record = Record::from_bytes(raw)?;
    let mut kings = [0; 2];
    record.for_each_piece(|color, pt, _| kings[color.idx()] += u32::from(pt == PieceType::King));
    if kings != [1, 1] {
        return Err(format!("it has {} white and {} black kings", kings[0], kings[1]));
    }
    if usize::from(record.source) >= SOURCES {
        return Err(format!("its source value {} is not a known one", record.source));
    }
    Ok(record)
}

/// Which examples are for training and which for validation, as numbers
/// counted from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    pub train: Range<u64>,
    pub validation: Range<u64>,
}

impl Split {
    /// Takes `validation` examples from the end of the file and up to `train`
    /// examples from the start. If the file is too small for that many
    /// training examples, everything that is not for validation is used.
    pub fn new(examples: u64, train: u64, validation: u64) -> Result<Split, String> {
        if train == 0 || validation == 0 {
            return Err("there must be at least one training and one validation example".to_string());
        }
        if validation >= examples {
            return Err(format!(
                "the data file holds {examples} examples. Setting aside {validation} of them for \
                 validation would leave nothing to train on"
            ));
        }
        let first_validation = examples - validation;
        Ok(Split { train: 0..train.min(first_validation), validation: first_validation..examples })
    }

    /// Refuses to mix two parts that the maker of the data file kept apart:
    /// the last `set` examples are for validation, everything before them is
    /// for training. Using only some of either part is fine.
    pub fn respects(&self, set: u64) -> Result<(), String> {
        let border = self.validation.end - set;
        let problem = if self.train.end > border {
            format!("{} of the examples it keeps for validation would be trained on", self.train.end - border)
        } else if self.validation.start < border {
            let mixed = border - self.validation.start;
            format!("{mixed} of the examples it means for training would be used for validation")
        } else {
            return Ok(());
        };
        Err(format!(
            "{problem}. The two parts must not be mixed, because positions from the same games can be on both sides, \
             and then the validation loss looks better than it is. Leave out --val, or use --val {set}"
        ))
    }
}

/// How the examples of one pass are cut into batches.
///
/// The numbers rarely divide evenly. Making the last batch as short as it
/// comes out would be simple but harmful. The weights move by about the same
/// amount after every batch, however few examples are in it, so a last batch
/// of a single example would push the whole network towards that one
/// position. In test runs a file with one example too many ended with a loss
/// about a tenth higher. So all batches are made as equal as possible: none
/// is larger than was asked for, and no two differ by more than one example.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batches {
    examples: u64,
    count: u64,
}

impl Batches {
    /// Cuts `examples` examples into batches of at most `most`, using as few
    /// batches as possible.
    pub fn new(examples: u64, most: u32) -> Batches {
        assert!(examples > 0 && most > 0, "a pass and its batches cannot be empty");
        Batches { examples, count: examples.div_ceil(u64::from(most)) }
    }

    pub fn examples(&self) -> u64 {
        self.examples
    }

    /// How many batches there are. The weights change once for each.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// The size of batch number `number`, counted from 0. What is left over
    /// after an equal division is spread over the first batches, one each.
    fn size(&self, number: u64) -> u64 {
        self.examples / self.count + u64::from(number < self.examples % self.count)
    }

    pub fn largest(&self) -> u64 {
        self.size(0)
    }

    pub fn smallest(&self) -> u64 {
        self.size(self.count - 1)
    }
}

/// A checksum that takes eight bytes at a time, so it costs next to nothing
/// even if the whole file goes through it in every pass. It is only compared
/// with itself and never written down.
///
/// Every step can be undone: nothing is lost by the xor, by multiplying with
/// an odd number, or by mixing the upper half into the lower one. So a change
/// in one group of eight bytes always changes the result.
fn quick_checksum(examples: &[RawRecord]) -> u64 {
    let (words, _) = examples.as_flattened().as_chunks::<8>();
    words.iter().fold(1, |sum, word| {
        let mixed = (sum ^ u64::from_le_bytes(*word)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        mixed ^ (mixed >> 32)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;
    use std::fs;
    use tal_core::nnue::checksum;
    use tal_core::position::Position;
    use tal_data::blocklist::record_key;

    /// An example that carries its own number, in the move counter.
    fn numbered(number: u16) -> Record {
        let pos = Position::from_fen("4k3/8/8/8/8/8/4P3/4K3 w - - 0 1").unwrap();
        let mut record = Record::from_position(&pos, 10, RESULT_UNKNOWN, 5, SOURCE_LICHESS_EVALS).unwrap();
        record.fullmove = number;
        record
    }

    fn number_of(raw: &RawRecord) -> u16 {
        Record::from_bytes(raw).unwrap().fullmove
    }

    fn write(folder: &TempFolder, records: &[Record]) -> DataFile {
        let bytes: Vec<u8> = records.iter().flat_map(|r| r.to_bytes()).collect();
        let path = folder.path("data.bin");
        fs::write(&path, bytes).unwrap();
        DataFile::open(&path).unwrap()
    }

    #[test]
    fn files_that_cannot_be_data_are_refused() {
        let folder = TempFolder::new("data-refused");
        let error = |path: &Path| DataFile::open(path).err().expect("this should have been refused");

        assert!(error(&folder.path("missing.bin")).contains("cannot open"));
        assert!(error(folder.root()).contains("not a file"));
        fs::write(folder.path("empty.bin"), []).unwrap();
        assert!(error(&folder.path("empty.bin")).contains("empty"));
        fs::write(folder.path("short.bin"), vec![0u8; 3 * 32 - 1]).unwrap();
        assert!(error(&folder.path("short.bin")).contains("95 bytes"));
    }

    #[test]
    fn examples_are_found_by_number() {
        let folder = TempFolder::new("data-read");
        let mut data = write(&folder, &(0..100).map(numbered).collect::<Vec<_>>());
        assert_eq!((data.examples(), data.bytes(), data.name()), (100, 3200, "data.bin"));
        let mut buffer = Vec::new();
        data.read(97..100, &mut buffer).unwrap();
        assert_eq!(buffer.iter().map(number_of).collect::<Vec<_>>(), [97, 98, 99]);
        data.read(0..2, &mut buffer).unwrap();
        assert_eq!(buffer.iter().map(number_of).collect::<Vec<_>>(), [0, 1]);
        assert!(data.read(99..101, &mut buffer).is_err());
    }

    #[test]
    fn a_file_that_changes_after_it_was_read_is_noticed() {
        let folder = TempFolder::new("data-changed");
        let examples = 3 * PAGE + 100;
        let records: Vec<Record> = (0..examples as u16).map(numbered).collect();
        let mut data = write(&folder, &records);
        let mut buffer = Vec::new();
        // Read for the first time in odd portions, and again in others.
        for range in [0..1, 1..5000, 5000..examples, 0..examples, 8191..8193] {
            data.read(range.clone(), &mut buffer).unwrap();
            let numbers: Vec<u64> = buffer.iter().map(|raw| u64::from(number_of(raw))).collect();
            assert_eq!(numbers, range.collect::<Vec<_>>());
        }
        // One bit is changed, at the start, inside or at the end of the
        // second page, or in the short last one.
        let good = fs::read(folder.path("data.bin")).unwrap();
        for (number, byte, page) in [(4096, 0, 1), (6000, 24, 1), (8191, 31, 1), (examples - 1, 17, 3)] {
            let mut changed = good.clone();
            changed[number as usize * RECORD_BYTES + byte] ^= 1;
            fs::write(folder.path("data.bin"), &changed).unwrap();
            let on_page = page * PAGE..examples.min((page + 1) * PAGE);
            for range in [0..1, 4095..4096, 4096..4097, 4000..6000, 8192..8193, 12_000..examples, 0..examples] {
                let touches_it = range.start < on_page.end && range.end > on_page.start;
                let result = data.read(range.clone(), &mut buffer);
                assert_eq!(result.is_err(), touches_it, "example {number} changed, {range:?} read");
                if let Err(error) = result {
                    let place = format!("examples {} to {}", on_page.start, on_page.end - 1);
                    assert!(error.contains("changed while") && error.contains(&place), "{error}");
                }
            }
            fs::write(folder.path("data.bin"), &good).unwrap();
            data.read(0..examples, &mut buffer).unwrap();
        }
    }

    #[test]
    fn the_two_parts_never_overlap() {
        let split = |examples, train, validation| Split::new(examples, train, validation).unwrap();
        // Room to spare: the middle is not used.
        assert_eq!(split(100, 60, 10), Split { train: 0..60, validation: 90..100 });
        // An exact fit.
        assert_eq!(split(100, 90, 10), Split { train: 0..90, validation: 90..100 });
        // One too many asked for, and far too many.
        assert_eq!(split(100, 91, 10), Split { train: 0..90, validation: 90..100 });
        assert_eq!(split(100, 50_000_000, 10), Split { train: 0..90, validation: 90..100 });
        // As little as possible on either side.
        assert_eq!(split(2, 1, 1), Split { train: 0..1, validation: 1..2 });

        assert!(Split::new(100, 10, 100).unwrap_err().contains("nothing to train on"));
        assert!(Split::new(100, 10, 101).is_err());
        assert!(Split::new(100, 0, 10).is_err());
        assert!(Split::new(100, 10, 0).is_err());

        for examples in 2..40 {
            for train in 1..45 {
                for validation in 1..examples {
                    let s = split(examples, train, validation);
                    assert!(s.train.end <= s.validation.start && !s.train.is_empty());
                    assert_eq!((s.train.start, s.validation.end), (0, examples));
                    assert_eq!(s.validation.end - s.validation.start, validation);
                }
            }
        }
    }

    #[test]
    fn what_was_kept_apart_is_not_mixed() {
        // The last 30 of 100 examples are meant for validation.
        let check = |train, validation| Split::new(100, train, validation).unwrap().respects(30);
        // All of both parts, and less of the one, the other or both.
        for (train, validation) in [(70, 30), (50_000_000, 30), (10, 30), (70, 1), (69, 10), (1, 1)] {
            assert_eq!(check(train, validation), Ok(()), "{train} and {validation}");
        }
        for (train, validation, problem) in [
            // One more than there are, on either side.
            (71, 29, "1 of the examples it keeps for validation would be trained on"),
            (69, 31, "1 of the examples it means for training would be used for validation"),
            // Fewer for validation, and all others for training.
            (50_000_000, 10, "20 of the examples it keeps for validation would be trained on"),
            (50_000_000, 90, "60 of the examples it means for training would be used for validation"),
        ] {
            let error = check(train, validation).unwrap_err();
            assert!(error.starts_with(problem) && error.ends_with("or use --val 30"), "{error}");
        }
    }

    /// The numbers of the examples in each batch, in the order they came.
    fn one_pass(data: &mut DataFile, range: Range<u64>, block: u64, batch: u32, rng: &mut Rng) -> Vec<Vec<u16>> {
        let mut seen = Vec::new();
        let batches = Batches::new(range.end - range.start, batch);
        data.for_each_batch(range, block, &batches, rng, |examples| {
            seen.push(examples.iter().map(number_of).collect());
            Ok(())
        })
        .unwrap();
        seen
    }

    #[test]
    fn batches_are_as_equal_as_possible() {
        let sizes = |examples, most| {
            let batches = Batches::new(examples, most);
            let all: Vec<u64> = (0..batches.count()).map(|number| batches.size(number)).collect();
            assert_eq!(all.iter().sum::<u64>(), examples, "every example has a place");
            assert_eq!(all.iter().max(), Some(&batches.largest()));
            assert_eq!(all.iter().min(), Some(&batches.smallest()));
            assert!(batches.largest() <= u64::from(most) && batches.largest() - batches.smallest() <= 1);
            all
        };
        assert_eq!(sizes(6, 3), [3, 3]);
        assert_eq!(sizes(7, 3), [3, 2, 2]);
        assert_eq!(sizes(8, 3), [3, 3, 2]);
        assert_eq!(sizes(2, 3), [2]);
        assert_eq!(sizes(1, 1), [1]);
        // One example too many for a single batch: two halves, not 300 and 1.
        assert_eq!(sizes(301, 300), [151, 150]);
        // The numbers of round 1. Worked out by hand: 50,000,000 / 16,384 is
        // 3051.8, so 3052 batches. 3052 * 16,382 = 49,997,864, and the 2,136
        // examples left over make that many batches one larger.
        let round_1 = sizes(50_000_000, 16_384);
        assert_eq!(round_1.len(), 3052);
        assert_eq!(round_1.iter().filter(|size| **size == 16_383).count(), 2136);
        assert_eq!(round_1.iter().filter(|size| **size == 16_382).count(), 916);
    }

    #[test]
    fn a_pass_hands_out_every_training_example_exactly_once_and_nothing_else() {
        let folder = TempFolder::new("data-pass");
        let mut data = write(&folder, &(0..1000).map(numbered).collect::<Vec<_>>());
        // Blocks bigger and smaller than a batch, even and uneven divisions,
        // one block for everything.
        for (block, batch) in [(128, 32), (100, 64), (7, 50), (1000, 1000), (5000, 300), (1, 1), (33, 7)] {
            let mut rng = Rng::new(1);
            let batches = one_pass(&mut data, 0..900, block, batch, &mut rng);
            // As few batches as possible, all of nearly the same size.
            assert_eq!(batches.len(), 900usize.div_ceil(batch as usize));
            let sizes = || batches.iter().map(Vec::len);
            let (smallest, largest) = (sizes().min().unwrap(), sizes().max().unwrap());
            assert!(largest <= batch as usize && largest - smallest <= 1, "batch {batch}: {smallest} to {largest}");
            let mut seen: Vec<u16> = batches.concat();
            assert_ne!(seen, (0..900).collect::<Vec<u16>>(), "not shuffled at all");
            seen.sort_unstable();
            // Numbers 900 to 999 are the validation part here. None of them
            // may turn up.
            assert_eq!(seen, (0..900).collect::<Vec<u16>>(), "block {block}, batch {batch}");
        }
        // A part that does not start at the beginning of the file.
        let mut seen = one_pass(&mut data, 250..700, 64, 30, &mut Rng::new(1)).concat();
        seen.sort_unstable();
        assert_eq!(seen, (250..700).collect::<Vec<u16>>());
    }

    #[test]
    fn every_pass_has_its_own_order_and_the_seed_decides_it() {
        let folder = TempFolder::new("data-order");
        let mut data = write(&folder, &(0..600).map(numbered).collect::<Vec<_>>());
        let mut passes = |seed| {
            let mut rng = Rng::new(seed);
            let first = one_pass(&mut data, 0..600, 100, 40, &mut rng).concat();
            let second = one_pass(&mut data, 0..600, 100, 40, &mut rng).concat();
            (first, second)
        };
        let (first, second) = passes(7);
        assert_ne!(first, second);
        assert_eq!((first.clone(), second), passes(7));
        assert_ne!(first, passes(8).0);

        // Both kinds of mixing happen. The first hundred come from a single
        // block, but not in their old order, and the blocks are not in their
        // old order either.
        let blocks: Vec<u16> = first.chunks(100).map(|chunk| chunk[0] / 100).collect();
        for (chunk, block) in first.chunks(100).zip(&blocks) {
            assert!(chunk.iter().all(|n| n / 100 == *block));
            assert!(chunk.windows(2).any(|pair| pair[0] > pair[1]));
        }
        assert_ne!(blocks, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_problem_in_a_batch_stops_the_pass() {
        let folder = TempFolder::new("data-stop");
        let mut data = write(&folder, &(0..100).map(numbered).collect::<Vec<_>>());
        let mut calls = 0;
        let result = data.for_each_batch(0..100, 50, &Batches::new(100, 10), &mut Rng::new(1), |_| {
            calls += 1;
            if calls == 3 { Err("trouble".to_string()) } else { Ok(()) }
        });
        assert_eq!((result, calls), (Err("trouble".to_string()), 3));
    }

    #[test]
    fn each_part_is_counted_by_source_and_result() {
        let folder = TempFolder::new("data-count");
        let mut records: Vec<Record> = (0..10).map(numbered).collect();
        for (i, source) in [0, 1, 1, 2, 2, 2, 3, 3, 3, 3].into_iter().enumerate() {
            records[i].source = source;
        }
        records[4].result = 2;
        records[9].result = 0;
        let mut data = write(&folder, &records);
        let bytes = fs::read(folder.path("data.bin")).unwrap();

        // Example 6 is in neither part.
        let found = data.check(&Split { train: 0..6, validation: 7..10 }, None).unwrap();
        assert_eq!((found.train.examples, found.train.sources, found.train.unknown_results), (6, [1, 2, 3, 0], 5));
        assert_eq!(found.train.checksum, checksum(&bytes[..6 * RECORD_BYTES]));
        let part = found.validation;
        assert_eq!((part.examples, part.sources, part.unknown_results), (3, [0, 0, 0, 3], 2));
        assert_eq!(part.checksum, checksum(&bytes[7 * RECORD_BYTES..]));
    }

    #[test]
    fn the_validation_part_is_compared_with_the_training_part() {
        // A pawn moves from e2 to e3, and the king answers. The counting
        // itself is tested in `overlap`.
        let folder = TempFolder::new("data-overlap");
        let place = |fen: &str| {
            Record::from_position(&Position::from_fen(fen).unwrap(), 0, RESULT_UNKNOWN, 0, 1).unwrap()
        };
        let [e2, e3, king] = [
            "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1",
            "4k3/8/8/8/8/4P3/8/4K3 b - - 0 1",
            "8/4k3/8/8/8/4P3/8/4K3 w - - 0 1",
        ]
        .map(place);
        // The training part, one example that is not used, and the validation
        // part.
        let found = |records: &[Record]| {
            let split = Split { train: 0..2, validation: 3..records.len() as u64 };
            let overlap = write(&folder, records).check(&split, None).unwrap().overlap;
            assert_eq!((overlap.examples, overlap.looked_at), (records.len() as u64 - 3, records.len() as u64 - 3));
            (overlap.repeated, overlap.continued)
        };
        assert_eq!(found(&[e3, king, king, e2, e3, e2]), (1, 3));
        assert_eq!(found(&[king, king, e3, e2, e2]), (0, 0), "examples that are not used do not count");
        assert_eq!(found(&[king, king, e3, e3, e2]), (0, 1));
    }

    #[test]
    fn damaged_examples_are_found_and_named() {
        let folder = TempFolder::new("data-damaged");
        let good: Vec<Record> = (0..20).map(numbered).collect();
        // The same damage once in the training part (0 to 14) and once in
        // the validation part (15 to 19).
        let error_with = |change: &dyn Fn(&mut RawRecord)| {
            let [first, second] = [13, 17].map(|number| {
                let mut raw: Vec<RawRecord> = good.iter().map(Record::to_bytes).collect();
                change(&mut raw[number]);
                let path = folder.path("damaged.bin");
                fs::write(&path, raw.as_flattened()).unwrap();
                let split = Split { train: 0..15, validation: 15..20 };
                let error = DataFile::open(&path).unwrap().check(&split, None).unwrap_err();
                assert!(error.contains(&format!("example number {number} ")), "{error}");
                error.replace(&format!("number {number} "), "number N ")
            });
            assert_eq!(first, second);
            first
        };
        // The board is: white king e1 (4), pawn e2 (12), black king e8 (60).
        assert!(error_with(&|raw| raw[8] = 0x07).contains("piece kind"));
        assert!(error_with(&|raw| raw[26] = 9).contains("result"));
        // A white queen where the white king should be.
        assert!(error_with(&|raw| raw[8] = 0x04).contains("0 white and 1 black"));
        assert!(error_with(&|raw| raw[31] = 4).contains("source value 4"));
        // All zeros: no pieces at all.
        assert!(error_with(&|raw| *raw = [0; 32]).contains("0 white and 0 black"));
    }

    #[test]
    fn positions_on_the_block_list_are_refused_in_both_parts() {
        let folder = TempFolder::new("data-blocked");
        let secret = Position::from_fen("4k3/8/8/8/8/8/3P4/4K3 w - - 0 1").unwrap();
        let secret = Record::from_position(&secret, 0, RESULT_UNKNOWN, 0, SOURCE_LICHESS_EVALS).unwrap();
        let list = BlockList::from_keys(vec![record_key(&secret)]);
        let whole = Split { train: 0..15, validation: 15..20 };
        for (number, without) in [
            (3, Split { train: 4..15, validation: 15..20 }),
            (17, Split { train: 0..15, validation: 18..20 }),
        ] {
            let mut records: Vec<Record> = (0..20).map(numbered).collect();
            records[number] = secret;
            let mut data = write(&folder, &records);
            let error = data.check(&whole, Some(&list)).unwrap_err();
            let place = format!("example number {number} ");
            assert!(error.contains(&place) && error.contains("block-list"), "{error}");
            assert!(data.check(&without, Some(&list)).is_ok(), "parts that leave it out are fine");
            assert!(data.check(&whole, Some(&BlockList::empty())).is_ok(), "it is not on this list");
        }
    }
}
