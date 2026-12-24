//! Manifests: the notes that say where a data file came from.
//!
//! The tools that make training data write a text file next to each data file,
//! called `<data file>.manifest.txt`. It says how the data was made, and ends
//! with the size and a checksum of the finished file. A copy of it goes into
//! the record of every training run, because "trained on pool.bin" means
//! nothing to anybody who does not know what was in that file.
//!
//! A manifest is only worth copying if it belongs to the file. So its size and
//! checksum are compared with the data before anything else happens. That
//! also finds a file that was damaged or cut short while being copied.
//!
//! The design (5.2) also mentions `data/MANIFEST.txt`, for the big download
//! the data was made from. If there is a file of that name in the folder, it
//! is copied too. It cannot be compared with anything, and the record says
//! that it is about the folder.
//!
//! One more thing is taken from a manifest: how many examples at the end of the
//! file are its **validation set**. In a pool of self-play games these come from
//! whole games that are nowhere else in the file. Any other number would mix
//! the two parts, and then the validation loss looks better than it is. So if
//! the manifest also gives a checksum of these examples, it is compared too.

use std::fs;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Path, PathBuf};

use tal_core::nnue::RunningChecksum;
use tal_data::manifest::{VALIDATION_LINE, VALIDATION_SHA256_LINE};
use tal_data::sha256::Sha256;

use crate::data::DataFile;

/// The name of the notes about a whole folder.
const ABOUT_THE_FOLDER: &str = "MANIFEST.txt";

/// The path of the manifest that belongs to a data file.
pub fn path_for(data: &Path) -> PathBuf {
    let mut name = data.as_os_str().to_owned();
    name.push(".manifest.txt");
    PathBuf::from(name)
}

/// One manifest, ready to be copied into the record of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// Its file name, without the folder.
    pub name: String,
    pub text: String,
}

/// The manifests found for a data file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifests {
    /// The one that belongs to the data file.
    pub own: Option<Manifest>,
    /// The one about its folder.
    pub folder: Option<Manifest>,
}

impl Manifests {
    /// Looks for the manifests of a data file. `home` is the user's home
    /// folder. Its name is replaced by `~`, because the text is going to be
    /// published and the folder is usually named after a person.
    pub fn find(data: &Path, home: Option<&str>) -> Result<Manifests, String> {
        Ok(Manifests { own: read(&path_for(data), home)?, folder: read(&data.with_file_name(ABOUT_THE_FOLDER), home)? })
    }

    /// Compares the data file with its own manifest. Returns whether that
    /// proves where the data came from, and a line about it for the records.
    /// A manifest that does not fit is an error.
    pub fn compare(&self, data: &mut DataFile) -> Result<(bool, String), String> {
        let Some(manifest) = &self.own else {
            return Ok((false, "none was found next to the data file".to_string()));
        };
        let name = &manifest.name;
        let compared = manifest.compare(data)?;
        if let Some(set) = self.validation_set(data.examples())? {
            manifest.compare_validation_set(data, set)?;
        }
        Ok(match compared {
            Some(what) => (true, format!("{name} gives the same {what} as the data file has")),
            None => (false, format!("{name} gives no checksum, so it may belong to another file")),
        })
    }

    /// How many examples at the end of the data file are meant for validation,
    /// if its manifest says so. `examples` is how many there are in the file. If
    /// that is not more than the validation set, the file is only a small sample
    /// that cannot be divided in this way, and the answer is `None`.
    pub fn validation_set(&self, examples: u64) -> Result<Option<u64>, String> {
        let Some(manifest) = &self.own else { return Ok(None) };
        // The last such line is about the finished file, as in `compare`.
        let Some((name, value)) = manifest.lines(&[VALIDATION_LINE]).next_back() else { return Ok(None) };
        let set = value.parse().map_err(|_| format!("{}: '{name}: {value}' is not a number", manifest.name))?;
        Ok(Some(set).filter(|set| (1..examples).contains(set)))
    }
}

/// Reads one manifest. That there is none is not an error.
fn read(path: &Path, home: Option<&str>) -> Result<Option<Manifest>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let text = match home {
        Some(home) if home.len() > 1 => text.replace(home.trim_end_matches('/'), "~"),
        _ => text,
    };
    Ok(Some(Manifest { name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(), text }))
}

impl Manifest {
    /// The names and values of all lines `name = value` (the style of
    /// `tal-gen` and of this program) or `name: value` (the style of
    /// `tal-data`) with one of the given names.
    fn lines<'a>(&'a self, names: &'a [&str]) -> impl DoubleEndedIterator<Item = (&'a str, &'a str)> {
        self.text
            .lines()
            .filter_map(|line| line.split_once([':', '=']))
            .map(|(name, value)| (name.trim(), value.trim()))
            .filter(|(name, _)| names.contains(name))
    }

    /// Makes sure that this manifest belongs to `data`. Returns which checksum
    /// was compared, or `None` if the manifest has none. (The size is compared
    /// too, but it proves little.)
    ///
    /// The two tools have different names for the same things. And if data was
    /// made in several steps, the manifest may quote those of the earlier
    /// steps, in either style. The last size and the last checksum are the
    /// ones of the finished file.
    pub fn compare(&self, data: &mut DataFile) -> Result<Option<&'static str>, String> {
        if let Some((_, status)) = self.lines(&["status"]).find(|(_, status)| *status != "VALID") {
            return Err(format!("{} says that this data must not be used: its status is {status}", self.name));
        }
        let mut compared = None;
        for names in [["data_bytes", "bytes"], ["data_checksum_fnv1a", "sha256"]] {
            let Some((name, expected)) = self.lines(&names).next_back() else { continue };
            let (what, found) = match name {
                "data_checksum_fnv1a" => ("FNV-1a checksum", fnv1a_of(data)?),
                "sha256" => ("SHA-256 checksum", sha256_of(data, 0..data.examples())?),
                _ => ("size", data.bytes().to_string()),
            };
            if !found.eq_ignore_ascii_case(expected) {
                return Err(format!(
                    "{} is not the file that {} describes: its {what} should be {expected}, but it is {found}. \
                     One of the two was changed or damaged, or they do not belong together",
                    data.name(),
                    self.name
                ));
            }
            if what != "size" {
                compared = Some(what);
            }
        }
        Ok(compared)
    }

    /// Makes sure that the last `set` examples are the validation set that this
    /// manifest means, if it gives a checksum of them. Nothing else would show
    /// that the number is wrong: the file as a whole is still the right one.
    fn compare_validation_set(&self, data: &mut DataFile, set: u64) -> Result<(), String> {
        let Some((name, expected)) = self.lines(&[VALIDATION_SHA256_LINE]).next_back() else { return Ok(()) };
        let examples = data.examples();
        let found = sha256_of(data, examples - set..examples)?;
        if found.eq_ignore_ascii_case(expected) {
            return Ok(());
        }
        Err(format!(
            "{} says that the last {set} examples of {} are its validation set, but they are not. '{name}' should be \
             {expected}, but it is {found}. With a wrong number, positions from the same games would be in both parts",
            self.name,
            data.name()
        ))
    }
}

/// The checksum of a whole data file as `tal-gen` writes it.
fn fnv1a_of(data: &mut DataFile) -> Result<String, String> {
    let mut sum = RunningChecksum::new();
    let everything = 0..data.examples();
    data.for_each_chunk(everything, |_, examples| {
        sum.add(examples.as_flattened());
        Ok(())
    })?;
    Ok(format!("{:016x}", sum.value()))
}

/// The checksum of these examples as `tal-data` writes it.
fn sha256_of(data: &mut DataFile, which: Range<u64>) -> Result<String, String> {
    let mut sum = Sha256::new();
    data.for_each_chunk(which, |_, examples| {
        sum.update(examples.as_flattened());
        Ok(())
    })?;
    Ok(sum.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;

    /// 3 examples of 32 bytes. What is in them plays no part here.
    fn data_file(folder: &TempFolder) -> DataFile {
        fs::write(folder.path("data.bin"), [7u8; 96]).unwrap();
        DataFile::open(&folder.path("data.bin")).unwrap()
    }

    // Both worked out with other programs: `shasum -a 256`, and a few lines of
    // Python for FNV-1a.
    const SHA: &str = "d37df6f5b7150e69fc713077a1c0e220862c5271667d6661e2b5c0f5b0752ffc";
    const FNV: &str = "c8896e731a742a05";

    fn manifest(text: &str) -> Manifest {
        Manifest { name: "data.bin.manifest.txt".to_string(), text: text.to_string() }
    }

    #[test]
    fn a_manifest_is_compared_with_its_file() {
        let folder = TempFolder::new("manifest-compare");
        let mut data = data_file(&folder);
        let mut compare = |text: &str| manifest(text).compare(&mut data);

        // The two styles the tools use.
        let by_gen = format!("# remark: status = none\nseed = 1\ndata_bytes = 96\ndata_checksum_fnv1a = {FNV}\n");
        assert_eq!(compare(&by_gen), Ok(Some("FNV-1a checksum")));
        let by_data = format!(
            "[filter]\nstatus: VALID\ninput sha256: not given\nbytes: 5\nsha256: 00\n\n\
             [shuffle]\nstatus: VALID\nbytes: 96\nsha256: {SHA}\n"
        );
        assert_eq!(compare(&by_data), Ok(Some("SHA-256 checksum")));
        // One that quotes the manifest of an earlier step in the other style.
        // Only the end is about this file.
        let earlier_gen = by_gen.replace("= 96", "= 5").replace(FNV, "00");
        let earlier_data = by_data.replace(": 96", ": 5").replace(SHA, "00");
        assert_eq!(compare(&format!("{earlier_gen}\n{by_data}")), Ok(Some("SHA-256 checksum")));
        assert_eq!(compare(&format!("{earlier_data}\n{by_gen}")), Ok(Some("FNV-1a checksum")));
        assert!(compare(&format!("{by_data}\n{earlier_gen}")).unwrap_err().contains("size should be 5"));

        // Anything that does not fit is refused, and the message says what.
        for (text, message) in [
            (by_gen.replace("= 96", "= 97"), "size should be 97, but it is 96"),
            (by_gen.replace(&FNV[..4], "0000"), "FNV-1a checksum should be 0000"),
            (by_data.replace(&SHA[..4], "0000"), "SHA-256 checksum should be 0000"),
            (by_data.replace("[shuffle]\nstatus: VALID", "[shuffle]\nstatus: INCOMPLETE"), "status is INCOMPLETE"),
            (by_data.replace("[filter]\nstatus: VALID", "[filter]\nstatus: INVALID"), "status is INVALID"),
        ] {
            let error = compare(&text).unwrap_err();
            assert!(error.contains(message) && error.contains("data.bin.manifest.txt"), "{message}: {error}");
        }

        // Nothing to compare, or only the size: that proves nothing.
        assert_eq!(compare("made by hand on a rainy day\n"), Ok(None));
        assert_eq!(compare("bytes: 96\n"), Ok(None));
    }

    #[test]
    fn the_size_of_the_validation_set_is_read() {
        // The file has 100 examples.
        let read = |text: &str| Manifests { own: Some(manifest(text)), folder: None }.validation_set(100);
        let line = |value: &str| format!("[pool]\nvalidation set, records at the end: {value}\nbytes: 3200\n");
        assert_eq!(read(&line("30")), Ok(Some(30)));
        assert_eq!(read(&line("1")), Ok(Some(1)));
        assert_eq!(read(&line("99")), Ok(Some(99)));
        // A sample too small for the validation set that the rules ask for.
        assert_eq!(read(&line("100")), Ok(None));
        assert_eq!(read(&line("1000000")), Ok(None));
        // No games were kept apart, or nobody says anything about it.
        assert_eq!(read(&line("0")), Ok(None));
        assert_eq!(read("[pool]\nvalidation set: none, the last records come from the same games\n"), Ok(None));
        assert_eq!(read("seed = 1\n"), Ok(None));
        assert_eq!(Manifests { own: None, folder: Some(manifest(&line("30"))) }.validation_set(100), Ok(None));
        // If the manifest quotes that of an earlier step, the end counts.
        assert_eq!(read(&format!("{}\n{}", line("30"), line("40"))), Ok(Some(40)));

        for wrong in ["", "many", "-5", "30.0"] {
            let error = read(&line(wrong)).unwrap_err();
            assert!(error.contains("data.bin.manifest.txt") && error.contains("not a number"), "{wrong}: {error}");
        }
    }

    #[test]
    fn a_wrong_size_of_the_validation_set_is_noticed() {
        let folder = TempFolder::new("manifest-validation");
        // Three examples: 32 times 1, 32 times 2 and 32 times 3.
        fs::write(folder.path("data.bin"), [[1u8; 32], [2; 32], [3; 32]].concat()).unwrap();
        let mut data = DataFile::open(&folder.path("data.bin")).unwrap();
        let mut compare = |text: &str| Manifests { own: Some(manifest(text)), folder: None }.compare(&mut data);
        // The checksums of the last one and of the last two, from `shasum -a 256`.
        let one = "648aa5c579fb30f38af744d97d6ec840c7a91277a499a0d780f3e7314eca090b";
        let two = "27f32fbbfac2fbbbce58b10752144b5a7446d4b91e4ba90ffdee305e915980e8";
        let text = |set: u64, sum: &str| {
            format!("[pool]\nvalidation set, records at the end: {set}\nvalidation set, sha256 of these records: {sum}\n")
        };
        assert!(compare(&text(1, one)).is_ok() && compare(&text(2, two)).is_ok());
        for (set, sum) in [(1, two), (2, one), (2, "")] {
            let error = compare(&text(set, sum)).unwrap_err();
            assert!(error.contains(&format!("the last {set} examples of data.bin")) && error.contains("not"), "{error}");
        }
        // Without the checksum there is nothing to compare with. And in a small
        // sample of the file there is no such set.
        assert!(compare("[pool]\nvalidation set, records at the end: 2\n").is_ok());
        assert!(compare(&text(3, one)).is_ok());
    }

    #[test]
    fn the_right_manifests_are_found() {
        let folder = TempFolder::new("manifest-find");
        let data = folder.path("data.bin");
        let find = |home| Manifests::find(&data, home).unwrap();
        assert_eq!(find(None), Manifests { own: None, folder: None });

        fs::write(folder.path("other.bin.manifest.txt"), "about another file").unwrap();
        fs::write(folder.path("MANIFEST.txt"), "about the folder").unwrap();
        fs::write(folder.path("data.bin.manifest.txt"), "from /Users/somebody/tal/x.zst\n").unwrap();
        let found = find(Some("/Users/somebody"));
        assert_eq!(found.own, Some(manifest("from ~/tal/x.zst\n")), "the name of the home folder is private");
        assert_eq!(found.folder.unwrap().text, "about the folder");
        assert_eq!(find(Some("/Users/somebody/")).own, Some(manifest("from ~/tal/x.zst\n")));
        // Without a home folder, or with the top folder as home, the text
        // stays as it is.
        for home in [None, Some("/"), Some("")] {
            assert_eq!(find(home).own, Some(manifest("from /Users/somebody/tal/x.zst\n")));
        }

        fs::write(folder.path("data.bin.manifest.txt"), [0xff, 0xfe]).unwrap();
        assert!(Manifests::find(&data, None).unwrap_err().contains("data.bin.manifest.txt"), "not text");
    }
}
