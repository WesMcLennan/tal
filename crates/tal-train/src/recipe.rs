//! The fixed parts of the training recipe, and which version of the program
//! this is.
//!
//! Three things decide what network comes out: the data, the settings on the
//! command line (`settings`), and numbers that are written in the program
//! itself, such as the range of the random starting weights. A record that
//! leaves out the third kind is not enough to do a run again. This is not
//! just a worry: two versions of this trainer that differed only in the
//! starting weights once wrote identical records and made different networks.
//!
//! So the third kind is listed here, taken from the very constants the
//! program works with. The list goes into `config.txt`. Its **fingerprint**,
//! a number that changes if anything on the list changes, goes into every
//! checkpoint, so that a run is never continued with another recipe.
//!
//! What such a list cannot hold is a change to the sums themselves. For that
//! there is the version number at the start of every checkpoint, and a test
//! that fails if a short run no longer gives the same bytes as before.

use std::fs;

use tal_core::nnue::{checksum, HIDDEN, INPUTS, SCALE};

use crate::maths::EXP_TERMS;
use crate::network::LANES;
use crate::optimizer::{BETA1, BETA2, EPSILON, LIMITED, WEIGHT_LIMIT};
use crate::trainer::{MOST_PIECES, PIECE, START_B1, START_W1, START_W2};

/// The fixed parts of the recipe, as names and values for `config.txt`.
pub fn fixed_parts() -> Vec<(&'static str, String)> {
    let random = |(low, high): (f64, f64)| format!("random between {low} and {high}");
    let groups = ["W1", "b1", "W2", "b2"].into_iter().zip(LIMITED);
    let limited: Vec<&str> = groups.filter(|(_, limited)| *limited).map(|(name, _)| name).collect();
    vec![
        ("network", format!("({INPUTS} -> {HIDDEN}) x 2 -> 1")),
        ("score_scale", SCALE.to_string()),
        ("start_w1", random(START_W1)),
        ("start_b1", random(START_B1)),
        ("start_w2", random(START_W2)),
        ("start_b2", "0".to_string()),
        ("optimiser", "AdamW, weight decay on every weight".to_string()),
        ("beta1", BETA1.to_string()),
        ("beta2", BETA2.to_string()),
        ("epsilon", EPSILON.to_string()),
        ("weight_limit", format!("{WEIGHT_LIMIT} either way for {}", limited.join(", "))),
        ("learning_rate_curve", "half a cosine wave, from the first step to the last".to_string()),
        // These three decide in which order numbers are added up, and with it
        // how the last digits are rounded.
        ("examples_per_piece", format!("{PIECE}, more if there would be over {MOST_PIECES} pieces")),
        ("sums_side_by_side", LANES.to_string()),
        ("terms_in_exp", EXP_TERMS.to_string()),
    ]
}

/// A number that changes if any fixed part of the recipe changes.
pub fn fingerprint() -> u64 {
    let lines: Vec<String> = fixed_parts().iter().map(|(name, value)| format!("{name} = {value}\n")).collect();
    checksum(lines.concat().as_bytes())
}

/// Which version of `tal-train` is at work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// The newest commit that changed anything it was built from, as found by
    /// `crates/build-commit.rs`. "unknown" if it was built outside the
    /// project's git repository.
    pub commit: String,
    /// The checksum of the program file. It tells two builds apart even if
    /// they say the same about the commit.
    pub checksum: u64,
}

impl Program {
    /// The program that is running right now.
    pub fn running() -> Result<Program, String> {
        let path = std::env::current_exe().map_err(|e| format!("cannot find out which program file this is: {e}"))?;
        let bytes = fs::read(&path).map_err(|e| format!("cannot read the program file {}: {e}", path.display()))?;
        Ok(Program { commit: env!("TAL_COMMIT").to_string(), checksum: checksum(&bytes) })
    }

    /// Names and values for `config.txt`.
    pub fn parts(&self) -> [(&'static str, String); 3] {
        [
            ("program", format!("tal-train {}", env!("CARGO_PKG_VERSION"))),
            ("program_commit", self.commit.clone()),
            ("program_checksum", format!("{:016x} (FNV-1a, 64 bits)", self.checksum)),
        ]
    }

    /// The same in one line, for the log.
    pub fn line(&self) -> String {
        let version = env!("CARGO_PKG_VERSION");
        format!("Program: tal-train {version}, commit {}, file checksum {:016x}", self.commit, self.checksum)
    }

    /// A warning if nobody could build exactly this program again.
    pub fn warning(&self) -> Option<String> {
        let is_a_commit = self.commit.len() == 40 && self.commit.bytes().all(|b| b.is_ascii_hexdigit());
        (!is_a_commit).then(|| {
            format!(
                "WARNING: this tal-train was not built from a commit (commit: {}), so nobody can build it again \
                 and repeat this run. For a network that will play, commit everything first and build again.",
                self.commit
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixed_parts_are_the_ones_in_the_design() {
        // Typed in from design 3.1, 3.3 and 6.3, and from the comments where
        // the design leaves the choice to the trainer. If a number is changed
        // on purpose, it has to be changed here too, and old checkpoints can
        // then no longer be continued.
        let expected = [
            "network = (768 -> 128) x 2 -> 1",
            "score_scale = 400",
            "start_w1 = random between -0.035 and 0.035",
            "start_b1 = random between 0 and 0.1",
            "start_w2 = random between -0.5 and 0.5",
            "start_b2 = 0",
            "optimiser = AdamW, weight decay on every weight",
            "beta1 = 0.9",
            "beta2 = 0.999",
            "epsilon = 0.00000001",
            "weight_limit = 1.98 either way for W1, b1, W2",
            "learning_rate_curve = half a cosine wave, from the first step to the last",
            "examples_per_piece = 256, more if there would be over 64 pieces",
            "sums_side_by_side = 16",
            "terms_in_exp = 14",
        ];
        let found: Vec<String> = fixed_parts().iter().map(|(name, value)| format!("{name} = {value}")).collect();
        assert_eq!(found, expected);
        assert_eq!(fingerprint(), checksum(format!("{}\n", expected.join("\n")).as_bytes()));
    }

    #[test]
    fn a_program_that_cannot_be_built_again_says_so() {
        let program = |commit: &str| Program { commit: commit.to_string(), checksum: 0x12 };
        let commit = "bc6680bc84e79363b6c6f539834f289d5b0bd7ac";
        assert_eq!(program(commit).warning(), None);
        for bad in ["unknown", "", &format!("{commit} plus changes that are in no commit")] {
            assert!(program(bad).warning().unwrap().starts_with("WARNING: "), "{bad}");
        }
        let line = program(commit).line();
        assert!(line.contains(commit) && line.ends_with("file checksum 0000000000000012"), "{line}");
    }

    #[test]
    fn the_running_program_is_found() {
        // Here that is the test program.
        let running = Program::running().unwrap();
        let bytes = fs::read(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(running.checksum, checksum(&bytes));
        assert!(!running.commit.is_empty());
    }
}
