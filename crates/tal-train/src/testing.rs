//! A helper for tests only: a folder that cleans up after itself.
//!
//! It is not part of the program. The tests inside `src/` and the ones in
//! `tests/` both use this one file.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// A new, empty folder among the system's temporary files. It is deleted,
/// with everything in it, when the test is over.
pub struct TempFolder {
    root: PathBuf,
}

impl TempFolder {
    pub fn new(name: &str) -> TempFolder {
        // The process number and a counter keep tests that run at the same
        // time out of each other's way.
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let number = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("tal-train-test-{}-{number}-{name}", std::process::id()));
        fs::create_dir_all(&root).expect("cannot make a temporary folder");
        TempFolder { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path of a file or folder inside it.
    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        // If this fails there is nothing sensible left to do.
        let _ = fs::remove_dir_all(&self.root);
    }
}
