//! Cargo runs this small program before it compiles `tal-train`. It finds
//! out which commit of the project is being built, so that every training run
//! can write down which version of the program made it (see `src/recipe.rs`).
//!
//! It never stops a build. Somebody may be building from a plain copy of the
//! files, without git. Then the answer is "unknown", and the records say so.

use std::path::Path;
use std::process::Command;

/// Everything `tal-train` is built from, seen from the project folder.
const BUILT_FROM: [&str; 5] = ["Cargo.toml", "Cargo.lock", "crates/tal-core", "crates/tal-data", "crates/tal-train"];

fn main() {
    let here = std::env::var("CARGO_MANIFEST_DIR").expect("cargo always sets this");
    let project = Path::new(&here).join("../..");

    // Tell cargo when to ask again: when a source file changes, and when git
    // has moved to another commit. Git keeps its position in `HEAD` and a
    // line about every move in `logs/HEAD`.
    for name in BUILT_FROM {
        println!("cargo:rerun-if-changed={}", project.join(name).display());
    }
    for name in ["HEAD", "logs/HEAD"] {
        let path = git(&project, &["rev-parse", "--git-path", name]).map(|path| project.join(path));
        // Cargo would take a missing file for a changed one, every time.
        if let Some(path) = path.filter(|path| path.exists()) {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let commit = commit(&project).unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=TAL_TRAIN_COMMIT={commit}");
}

/// The newest commit that changed anything the program is built from, with a
/// remark if the files have been changed since. `None` if git cannot tell.
fn commit(project: &Path) -> Option<String> {
    // A copy of the project inside some other repository must not be given
    // the commit of that repository.
    let top = git(project, &["rev-parse", "--show-toplevel"])?;
    if Path::new(&top).canonicalize().ok()? != project.canonicalize().ok()? {
        return None;
    }
    let ask = |words: &[&str]| git(project, &[words, &["--"], &BUILT_FROM].concat());
    let newest = ask(&["log", "-1", "--format=%H"]).filter(|commit| !commit.is_empty())?;
    let changes = ask(&["status", "--porcelain"])?;
    Some(if changes.is_empty() { newest } else { format!("{newest} plus changes that are in no commit") })
}

/// What git answers, or `None` if there is no git or it has no answer.
fn git(project: &Path, words: &[&str]) -> Option<String> {
    // Without "optional locks" git only looks and never gets in the way of
    // another git command.
    let output = Command::new("git").arg("--no-optional-locks").arg("-C").arg(project).args(words).output().ok()?;
    let answer = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| answer.trim_end().to_string())
}
