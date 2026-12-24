//! Cargo runs this small program before it compiles one of the tools (`tal-data`,
//! `tal-gen`, `tal-train` and `tal-exam`, but not the engine `tal`). It asks
//! git which commit (saved state of the source code) is being compiled, so that
//! the notes these tools leave behind can say which version of them was at work.
//!
//! It never stops a build. Somebody may have a plain copy of the files, without
//! git. Then the answer is "unknown", and the notes say so.

use std::env::var;
use std::path::Path;
use std::process::Command;

fn main() {
    let package = var("CARGO_MANIFEST_DIR").expect("cargo always sets this");
    let project = Path::new(&package).join("../..");
    let own = format!("crates/{}", var("CARGO_PKG_NAME").expect("cargo always sets this"));
    // Everything the tool is made from, seen from the project's folder. (For
    // `tal-data` the last one is there twice, which does no harm.)
    let mut sources = vec![
        "Cargo.toml",
        "Cargo.lock",
        "crates/build-commit.rs",
        "crates/tal-core",
        "crates/tal-data",
        own.as_str(),
    ];
    // `tal-exam` also uses parts of `tal-gen`.
    if own == "crates/tal-exam" {
        sources.push("crates/tal-gen");
    }

    // Normally cargo runs this once and remembers the answer. These lines tell
    // it when to ask again: if a source file changes, or if git moves to
    // another commit. Git writes a line into "logs/HEAD" whenever it does.
    for source in &sources {
        println!("cargo:rerun-if-changed={}", project.join(source).display());
    }
    for name in ["HEAD", "logs/HEAD"] {
        let file = git(&project, &["rev-parse", "--git-path", name]).map(|file| project.join(file));
        // If a file is missing, cargo would ask again every time.
        if let Some(file) = file.filter(|file| file.exists()) {
            println!("cargo:rerun-if-changed={}", file.display());
        }
    }
    println!("cargo:rustc-env=TAL_COMMIT={}", commit(&project, &sources).unwrap_or(String::from("unknown")));
}

/// The newest commit that changed any of the sources. Commits that only touch
/// other parts of the project are passed over: the program is still the same.
/// If the files have been changed since, a remark says so.
fn commit(project: &Path, sources: &[&str]) -> Option<String> {
    // If this is a plain copy that happens to lie inside another project, that
    // project's commits have nothing to do with it.
    let top = git(project, &["rev-parse", "--show-toplevel"])?;
    if Path::new(&top).canonicalize().ok()? != project.canonicalize().ok()? {
        return None;
    }
    let about_sources = |question: &[&str]| git(project, &[question, &["--"], sources].concat());
    let commit = about_sources(&["log", "-1", "--format=%H"]).filter(|hash| !hash.is_empty())?;
    let changes = about_sources(&["status", "--porcelain"])?;
    Some(if changes.is_empty() { commit } else { format!("{commit} plus changes that are in no commit") })
}

/// What git answers. `None` if there is no git, or if it has no answer.
fn git(project: &Path, question: &[&str]) -> Option<String> {
    // "No optional locks": only look, and never get in the way of another git
    // command that is running.
    let mut command = Command::new("git");
    let done = command.arg("--no-optional-locks").arg("-C").arg(project).args(question).output().ok()?;
    let answer = String::from_utf8(done.stdout).ok()?;
    done.status.success().then(|| answer.trim_end().to_string())
}
