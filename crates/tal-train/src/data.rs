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

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use tal_core::types::PieceType;
use tal_data::blocklist::BlockList;
use tal_data::record::{
    Record, RECORD_BYTES, RESULT_UNKNOWN, SOURCE_LICHESS_EVALS, SOURCE_STOCKFISH_LABELLED,
    SOURCE_TAL_SELFPLAY,
};
use tal_data::rng::Rng;

/// One example exactly as it is stored in the file.
pub type RawRecord = [u8; RECORD_BYTES];

/// The `source` value of artificial data made by `tal-train make-test-data`.
/// Such data is for testing the trainer. It must never be used for a network
/// that will play.
pub const SOURCE_TEST_DATA: u8 = 0;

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

/// An open data file.
pub struct DataFile {
    file: File,
    name: String,
    examples: u64,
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
        Ok(DataFile { file, name, examples: bytes / RECORD_BYTES as u64 })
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
    /// replacing what was in it.
    pub fn read(&mut self, range: Range<u64>, buffer: &mut Vec<RawRecord>) -> Result<(), String> {
        if range.start > range.end || range.end > self.examples {
            return Err(format!(
                "examples {} to {} were asked for, but {} holds only {}",
                range.start, range.end, self.name, self.examples
            ));
        }
        buffer.resize((range.end - range.start) as usize, [0; RECORD_BYTES]);
        self.file
            .seek(SeekFrom::Start(range.start * RECORD_BYTES as u64))
            .and_then(|_| self.file.read_exact(buffer.as_flattened_mut()))
            .map_err(|e| format!("cannot read examples {} to {} of {}: {e}", range.start, range.end, self.name))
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

    /// Reads a part of the file from end to end, refuses anything damaged,
    /// and reports what is in it. If a block-list is given, also refuses any
    /// position that is on it.
    pub fn check_part(&mut self, range: Range<u64>, blocked: Option<&BlockList>) -> Result<PartSummary, String> {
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
            }
            Ok(())
        })?;
        summary.checksum = checksum.value();
        Ok(summary)
    }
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

/// The same checksum as `tal_core::nnue::checksum` (FNV-1a, 64 bits), for
/// data that arrives in portions.
pub struct RunningChecksum(u64);

impl RunningChecksum {
    pub fn new() -> RunningChecksum {
        RunningChecksum(0xcbf2_9ce4_8422_2325)
    }

    pub fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub fn value(&self) -> u64 {
        self.0
    }
}

impl Default for RunningChecksum {
    fn default() -> Self {
        RunningChecksum::new()
    }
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
    fn a_part_is_counted_by_source_and_result() {
        let folder = TempFolder::new("data-count");
        let mut records: Vec<Record> = (0..10).map(numbered).collect();
        for (i, source) in [0, 1, 1, 2, 2, 2, 3, 3, 3, 3].into_iter().enumerate() {
            records[i].source = source;
        }
        records[4].result = 2;
        records[9].result = 0;
        let mut data = write(&folder, &records);

        let all = data.check_part(0..10, None).unwrap();
        assert_eq!((all.examples, all.sources, all.unknown_results), (10, [1, 2, 3, 4], 8));
        assert_eq!(all.checksum, checksum(&fs::read(folder.path("data.bin")).unwrap()));

        let part = data.check_part(3..7, None).unwrap();
        assert_eq!((part.examples, part.sources, part.unknown_results), (4, [0, 0, 3, 1], 3));
        assert_ne!(part.checksum, all.checksum);
    }

    #[test]
    fn damaged_examples_are_found_and_named() {
        let folder = TempFolder::new("data-damaged");
        let good: Vec<Record> = (0..20).map(numbered).collect();
        let error_with = |change: &dyn Fn(&mut RawRecord)| {
            let mut raw: Vec<RawRecord> = good.iter().map(Record::to_bytes).collect();
            change(&mut raw[13]);
            let path = folder.path("damaged.bin");
            fs::write(&path, raw.as_flattened()).unwrap();
            let error = DataFile::open(&path).unwrap().check_part(0..20, None).unwrap_err();
            assert!(error.contains("example number 13 "), "{error}");
            error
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
    fn positions_on_the_block_list_are_refused() {
        let folder = TempFolder::new("data-blocked");
        let mut records: Vec<Record> = (0..20).map(numbered).collect();
        let secret = Position::from_fen("4k3/8/8/8/8/8/3P4/4K3 w - - 0 1").unwrap();
        records[17] = Record::from_position(&secret, 0, RESULT_UNKNOWN, 0, SOURCE_LICHESS_EVALS).unwrap();
        let mut data = write(&folder, &records);

        let list = BlockList::from_keys(vec![record_key(&records[17])]);
        assert!(data.check_part(0..17, Some(&list)).is_ok());
        let error = data.check_part(0..20, Some(&list)).unwrap_err();
        assert!(error.contains("example number 17 ") && error.contains("block-list"), "{error}");
        assert!(data.check_part(0..20, Some(&BlockList::empty())).is_ok());
    }

    #[test]
    fn the_running_checksum_equals_the_one_in_the_core() {
        let bytes: Vec<u8> = (0..1000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut running = RunningChecksum::new();
        for portion in bytes.chunks(37) {
            running.add(portion);
        }
        assert_eq!(running.value(), checksum(&bytes));
        assert_eq!(RunningChecksum::new().value(), checksum(&[]));
    }
}
