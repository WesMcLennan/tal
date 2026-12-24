//! Which build of `tal-gen` is at work.
//!
//! "The same seed and settings give the same file" is only true for the same
//! program. The version number does not say which one that was: it changes
//! only with a release, and every build in between carries the same number.
//! So the manifest also names the commit (the saved state of the source code
//! in git) and the checksum of the program file.

use std::fs;

use tal_core::nnue::checksum;

/// The program that is running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// The newest commit that changed anything it was made from, as found by
    /// `crates/build-commit.rs`. If the files had been changed since, a remark
    /// follows.
    /// "unknown" if there was no git to ask.
    pub commit: &'static str,
    /// The checksum of the program file. It tells two builds apart even if
    /// they say the same about the commit.
    pub checksum: u64,
}

impl Program {
    /// Looks at the program file. This has to happen at the start of a run: by
    /// the end of a long one, a newer build may have taken the file's place.
    pub fn running() -> Result<Program, String> {
        let trouble = |e| format!("cannot read the file of this program, to write down which one it is: {e}");
        let file = std::env::current_exe().and_then(fs::read).map_err(trouble)?;
        Ok(Program { commit: env!("TAL_COMMIT"), checksum: checksum(&file) })
    }
}
