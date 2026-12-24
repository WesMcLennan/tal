//! Reading a file of training examples, one after the other.
//!
//! Every such file is built the same way, whether it is a bucket, a pool or
//! games Tal played against itself: one 32-byte record after the other, with
//! nothing before, between or after them.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::record::{Record, RECORD_BYTES};

pub struct RecordFile {
    input: BufReader<File>,
    name: String,
    total: u64,
    /// How many records lie behind us, read or skipped.
    passed: u64,
}

impl RecordFile {
    /// Opens a file and makes sure that it holds whole records only.
    pub fn open(path: &Path) -> Result<RecordFile, String> {
        let name = path.display().to_string();
        let file = File::open(path).map_err(|e| format!("cannot read {name}: {e}"))?;
        let bytes = file.metadata().map_err(|e| format!("cannot read {name}: {e}"))?.len();
        if bytes % RECORD_BYTES as u64 != 0 {
            return Err(format!(
                "{name} is {bytes} bytes long, which is not a whole number of {RECORD_BYTES}-byte records. It is \
                 damaged, or something else"
            ));
        }
        let input = BufReader::with_capacity(1 << 20, file);
        Ok(RecordFile { input, name, total: bytes / RECORD_BYTES as u64, passed: 0 })
    }

    /// How many records the file holds.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// How many records are still to come.
    pub fn left(&self) -> u64 {
        self.total - self.passed
    }

    /// Goes to the record that has `before` others before it.
    pub fn go_to(&mut self, before: u64) -> Result<(), String> {
        if before > self.total {
            return Err(format!("{} holds {} records, so there is no place {before} in it", self.name, self.total));
        }
        self.input
            .seek(SeekFrom::Start(before * RECORD_BYTES as u64))
            .map_err(|e| format!("cannot read {}: {e}", self.name))?;
        self.passed = before;
        Ok(())
    }

    /// The next record, or `None` after the last one. A damaged record is an
    /// error.
    pub fn next_record(&mut self) -> Result<Option<Record>, String> {
        let Some(bytes) = self.next_bytes()? else {
            return Ok(None);
        };
        Record::from_bytes(&bytes).map(Some).map_err(|e| format!("{}, record {}: {e}", self.name, self.passed))
    }

    /// The 32 bytes of the next record as they are, or `None` after the last
    /// one. Nobody has looked at them: they may be damaged.
    pub fn next_bytes(&mut self) -> Result<Option<[u8; RECORD_BYTES]>, String> {
        if self.left() == 0 {
            return Ok(None);
        }
        self.passed += 1;
        let mut bytes = [0; RECORD_BYTES];
        self.input.read_exact(&mut bytes).map_err(|e| format!("cannot read {}: {e}", self.name))?;
        Ok(Some(bytes))
    }
}
