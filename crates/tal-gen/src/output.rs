//! Writing the data file so that nothing half-finished can be mistaken for
//! something finished.
//!
//! While games are being played, the positions go into `<name>.part`. Only
//! when everything has worked does the file get its real name, and by then
//! its manifest already lies next to it. So a data file under its real name
//! is always complete and always has a manifest.
//!
//! Nothing is ever overwritten. A run can take a night, and a mistyped name
//! must not destroy an earlier one.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use tal_data::record::{Record, RECORD_BYTES};

/// The three files that belong to one run.
#[derive(Clone, Debug)]
pub struct Paths {
    pub data: PathBuf,
    pub part: PathBuf,
    pub manifest: PathBuf,
}

impl Paths {
    pub fn new(data: &Path) -> Paths {
        let with_ending = |ending: &str| {
            let mut name = OsString::from(data.as_os_str());
            name.push(ending);
            PathBuf::from(name)
        };
        Paths { data: data.to_path_buf(), part: with_ending(".part"), manifest: with_ending(".manifest.txt") }
    }

    /// Fails if any of the three files is already there.
    fn check_free(&self) -> Result<(), String> {
        for path in [&self.data, &self.manifest] {
            if path.exists() {
                return Err(format!("{} already exists. tal-gen never overwrites anything", path.display()));
            }
        }
        if self.part.exists() {
            return Err(format!(
                "{} already exists. Either another run is writing it right now, or an earlier run was \
                 interrupted. If no other run is using it, delete it and start again",
                self.part.display()
            ));
        }
        Ok(())
    }
}

/// The data file while it is being written.
pub struct Output {
    paths: Paths,
    file: BufWriter<File>,
    checksum: RunningChecksum,
    records: u64,
}

impl Output {
    /// Starts a new data file. Fails if anything is already there.
    pub fn create(paths: Paths) -> Result<Output, String> {
        paths.check_free()?;
        let file = create_new(&paths.part)?;
        Ok(Output { paths, file: BufWriter::new(file), checksum: RunningChecksum::new(), records: 0 })
    }

    /// Adds one game's positions to the end of the file.
    pub fn write(&mut self, records: &[Record]) -> Result<(), String> {
        for record in records {
            let bytes = record.to_bytes();
            self.file.write_all(&bytes).map_err(|e| cannot_write(&self.paths.part, e))?;
            self.checksum.add(&bytes);
            self.records += 1;
        }
        Ok(())
    }

    /// Size of the data so far.
    pub fn bytes(&self) -> u64 {
        self.records * RECORD_BYTES as u64
    }

    /// Checksum of the data so far.
    pub fn checksum(&self) -> u64 {
        self.checksum.value
    }

    /// Everything went well: writes the manifest and gives the data file its
    /// real name.
    pub fn finish(mut self, manifest: &str) -> Result<(), String> {
        // `sync_all` waits until the data is really on the disk, so a full
        // disk is noticed here and not when the file is used.
        self.file.flush().map_err(|e| cannot_write(&self.paths.part, e))?;
        self.file.get_ref().sync_all().map_err(|e| cannot_write(&self.paths.part, e))?;
        let on_disk = fs::metadata(&self.paths.part).map_err(|e| cannot_write(&self.paths.part, e))?.len();
        if on_disk != self.bytes() {
            return Err(format!(
                "{} should be {} bytes long but is {on_disk}. Is another program writing to it?",
                self.paths.part.display(),
                self.bytes()
            ));
        }

        // Renaming would quietly replace a file that appeared in the meantime.
        if self.paths.data.exists() {
            return Err(format!("{} appeared while the games were being played", self.paths.data.display()));
        }
        let mut file = create_new(&self.paths.manifest)?;
        file.write_all(manifest.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|e| cannot_write(&self.paths.manifest, e))?;
        fs::rename(&self.paths.part, &self.paths.data).map_err(|e| cannot_write(&self.paths.data, e))
    }
}

/// Creates a file, and fails if it is already there.
fn create_new(path: &Path) -> Result<File, String> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("cannot create {}: {e}", path.display()))
}

fn cannot_write(path: &Path, problem: std::io::Error) -> String {
    format!("cannot write {}: {problem}", path.display())
}

/// The FNV-1a checksum of data that arrives in pieces.
///
/// Gives exactly the number that `tal_core::nnue::checksum` gives for all the
/// data at once (there is a test). That one needs the whole file in memory,
/// which could be several gigabytes.
struct RunningChecksum {
    value: u64,
}

impl RunningChecksum {
    fn new() -> RunningChecksum {
        RunningChecksum { value: 0xcbf2_9ce4_8422_2325 }
    }

    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.value ^= u64::from(*byte);
            self.value = self.value.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use tal_core::nnue::checksum;
    use tal_core::position::Position;

    /// An empty folder of its own for each test, removed afterwards. (The
    /// tests in `run.rs` use it too.)
    pub struct Folder(PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("tal-gen-output-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        pub fn paths(&self) -> Paths {
            Paths::new(&self.0.join("data.bin"))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn records(count: i32) -> Vec<Record> {
        (0..count).map(|i| Record::from_position(&Position::startpos(), i, 1, 5, 2).unwrap()).collect()
    }

    #[test]
    fn a_finished_run_leaves_the_data_and_its_manifest() {
        let folder = Folder::new("finished");
        let paths = folder.paths();
        let mut output = Output::create(paths.clone()).unwrap();
        output.write(&records(3)).unwrap();
        output.write(&[]).unwrap();
        output.write(&records(2)).unwrap();
        // Until the end, only the unfinished file is there.
        assert!(paths.part.exists() && !paths.data.exists() && !paths.manifest.exists());

        let (bytes, sum) = (output.bytes(), output.checksum());
        output.finish("the manifest\n").unwrap();
        assert!(!paths.part.exists());
        assert_eq!(fs::read_to_string(&paths.manifest).unwrap(), "the manifest\n");

        let written = fs::read(&paths.data).unwrap();
        let expected: Vec<u8> = records(3).iter().chain(&records(2)).flat_map(|r| r.to_bytes()).collect();
        assert_eq!(written, expected);
        assert_eq!(bytes, 5 * 32);
        assert_eq!(sum, checksum(&expected));
    }

    #[test]
    fn nothing_is_ever_overwritten() {
        let folder = Folder::new("overwrite");
        let paths = folder.paths();
        for existing in [&paths.data, &paths.manifest, &paths.part] {
            fs::write(existing, "precious").unwrap();
            let problem = Output::create(paths.clone()).err().unwrap();
            assert!(problem.contains("already exists"), "{problem}");
            assert_eq!(fs::read_to_string(existing).unwrap(), "precious");
            fs::remove_file(existing).unwrap();
        }
    }

    #[test]
    fn a_file_that_appears_during_the_run_is_not_replaced() {
        let folder = Folder::new("appears");
        let paths = folder.paths();
        let output = Output::create(paths.clone()).unwrap();
        fs::write(&paths.data, "precious").unwrap();
        assert!(output.finish("the manifest").is_err());
        assert_eq!(fs::read_to_string(&paths.data).unwrap(), "precious");
        assert!(!paths.manifest.exists());
    }

    #[test]
    fn a_folder_that_does_not_exist_is_an_error() {
        let folder = Folder::new("no-folder");
        let problem = Output::create(Paths::new(&folder.0.join("missing/data.bin"))).err().unwrap();
        assert!(problem.contains("cannot create"), "{problem}");
    }

    #[test]
    fn the_checksum_does_not_depend_on_how_the_data_is_cut_up() {
        let data: Vec<u8> = (0..=255).collect();
        let mut in_pieces = RunningChecksum::new();
        for piece in data.chunks(7) {
            in_pieces.add(piece);
        }
        assert_eq!(in_pieces.value, checksum(&data));
    }
}
