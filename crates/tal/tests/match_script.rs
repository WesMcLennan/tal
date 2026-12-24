//! Tests for how `scripts/run-match.sh` treats neural networks.
//!
//! The rule it has to enforce: a match never runs with the wrong evaluation,
//! and the record says exactly which network played.
//!
//! No games are played here. Each test builds a tiny copy of the project in a
//! temporary folder, with the real script and the real `tal` program, and a
//! small script that stands in for fastchess, the referee. The stand-in only
//! writes down how it was called and leaves behind the files that fastchess
//! would.

// The script needs bash, git and python3, as the project itself does.
#![cfg(unix)]

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;

/// The fingerprints (sha256) of the two network files used here. They were not
/// worked out with Tal: a separate Python script built the same two files from
/// the description in `docs/phase2-design.md`.
const CONSTANT_SHA256: &str = "b6476e9149fb2417aedb1b410d0c94f1cac4f8f9900bea96c8d7edc237399fc3";
const MATERIAL_SHA256: &str = "4331fdd0d807106058ad95b22e8f4818bfe1095440ec795b32fd356167b75d3b";

const STAND_IN_REFEREE: &str = r#"#!/bin/bash
if [ "$1" = --version ]; then echo "a stand-in for fastchess"; exit 0; fi
{ printf '%s\n' "$PWD" "$@"; echo "=== end of call"; } >>"$REFEREE_CALLS"
for word in "$@"; do
    case "$word" in
        outname=*) : >"${word#outname=}" ;;
        file=*/games.pgn) cp tools/two-games.pgn "${word#file=}" ;;
    esac
done
eval "$REFEREE_ALSO"
"#;

const TWO_GAMES: &str = r#"[Event "?"]
[Round "1"]
[White "One"]
[Black "Two"]
[Result "1-0"]

1. e4 e5 {White mates} 1-0

[Event "?"]
[Round "1"]
[White "Two"]
[Black "One"]
[Result "1/2-1/2"]

1. e4 e5 {Draw by stalemate} 1/2-1/2
"#;

/// Stands in for an engine that has never heard of networks. Like any UCI
/// engine it ignores what it does not understand.
const OLD_ENGINE: &str = r#"#!/bin/bash
while read -r line; do
    case "$line" in
        uci) printf 'id name Old\nuciok\n' ;;
        quit) exit 0 ;;
    esac
done
"#;

/// A tiny copy of the project.
struct Project {
    _folder: TemporaryFolder,
    root: PathBuf,
}

impl Project {
    fn new() -> Project {
        let folder = TemporaryFolder::new();
        // The real project lives in a folder with a space in its name.
        let root = folder.path().join("a project");
        let project = Project { _folder: folder, root };

        let real_scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts");
        for name in ["run-match.sh", "env.sh", "summarize-match.py"] {
            project.write(&format!("scripts/{name}"), &fs::read(real_scripts.join(name)).unwrap());
        }
        project.write("nets/constant.talnet", &constant_network().to_bytes());
        project.write("nets/material.talnet", &material_network().to_bytes());
        project.write("openings/book.pgn", b"");
        project.write("tools/two-games.pgn", TWO_GAMES.as_bytes());
        project.write_program("builds/tal", &fs::read(TAL).unwrap());
        project.write_program("builds/old", OLD_ENGINE.as_bytes());
        project.write_program("tools/fastchess", STAND_IN_REFEREE.as_bytes());
        // The script asks `pgrep` whether another match is running. These
        // tests must not depend on that, so here the answer is always no.
        project.write_program("tools/bin/pgrep", b"#!/bin/bash\nexit 1\n");
        project.git(&["init", "-q"]);
        project
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn write_program(&self, name: &str, bytes: &[u8]) {
        self.write(name, bytes);
        fs::set_permissions(self.root.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap_or_default()
    }

    fn exists(&self, name: &str) -> bool {
        self.root.join(name).exists()
    }

    fn git(&self, args: &[&str]) {
        let mut command = Command::new("git");
        command.args(["-c", "user.name=test", "-c", "user.email=test@tal.invalid"]).args(args);
        let run = finish(self.at_home(command), "");
        assert_eq!(run.code, Some(0), "git {args:?}: {}", run.err);
    }

    /// Makes a command run inside this project, cut off from the settings of
    /// whoever runs the tests.
    fn at_home(&self, mut command: Command) -> Command {
        command.current_dir(&self.root).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            command.env_remove(name);
        }
        command
    }

    /// Writes and commits a settings file for a match called `id`.
    fn settle(&self, id: &str, program1: &str, options1: &str, options2: &str) {
        let text = format!(
            "MATCH_ID={id}\n\
             ENGINE1_NAME=One\nENGINE1_CMD={program1}\nENGINE1_OPTIONS=\"{options1}\"\n\
             ENGINE2_NAME=Two\nENGINE2_CMD=builds/tal\nENGINE2_OPTIONS=\"{options2}\"\n\
             TC=1+0.01\nROUNDS=1\nCONCURRENCY=1\nSEED=1\nBOOK=openings/book.pgn\n"
        );
        self.write(&format!("matches/{id}.conf"), text.as_bytes());
        self.git(&["add", "matches"]);
        self.git(&["commit", "-q", "-m", "settings"]);
    }

    /// Runs the real script. `referee_also` is what the stand-in referee does
    /// at the end of its turn; `exit 1` makes it look like an interruption.
    fn play(&self, id: &str, referee_also: &str) -> Finished {
        let mut command = Command::new("/bin/bash");
        let path = format!("{}:{}", self.root.join("tools/bin").display(), std::env::var("PATH").unwrap());
        command
            .args(["scripts/run-match.sh", &format!("matches/{id}.conf")])
            .env("PATH", path)
            .env("FASTCHESS", self.root.join("tools/fastchess"))
            .env("REFEREE_CALLS", self.root.join("tools/calls.txt"))
            .env("REFEREE_ALSO", referee_also);
        finish(self.at_home(command), "")
    }

    /// The words of every call to the referee so far. The first word of each is
    /// the folder it was started in.
    fn referee_calls(&self) -> Vec<Vec<String>> {
        let text = self.read("tools/calls.txt");
        let mut calls = Vec::new();
        let mut call = Vec::new();
        for line in text.lines() {
            if line == "=== end of call" {
                calls.push(std::mem::take(&mut call));
            } else {
                call.push(line.to_string());
            }
        }
        calls
    }
}

#[test]
fn the_networks_are_recorded_and_handed_to_the_referee() {
    let project = Project::new();
    project.settle(
        "nets",
        "builds/tal",
        "option.Hash=8 option.EvalFile=nets/constant.talnet",
        "option.EvalFile=nets/material.talnet option.Hash=8",
    );
    let run = project.play("nets", "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert!(project.exists("results/nets/DONE") && project.exists("results/nets/summary.md"));

    // Each network stands under its own engine, with the right fingerprint.
    let versions = project.read("results/nets/versions.txt");
    let (first, second) = versions.split_once("\nengine 2: ").expect("two engines");
    let line1 = format!("  network 1:  nets/constant.talnet sha256 {CONSTANT_SHA256}");
    let line2 = format!("  network 2:  nets/material.talnet sha256 {MATERIAL_SHA256}");
    assert!(first.lines().any(|line| line == line1), "{versions}");
    assert!(second.lines().any(|line| line == line2), "{versions}");
    assert_eq!(versions.matches("network").count(), 2, "{versions}");

    // The referee starts the engines in its own folder, so that must be the
    // project folder for the paths to work.
    let calls = project.referee_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(Path::new(&calls[0][0]), project.root);
    for option in ["option.EvalFile=nets/constant.talnet", "option.EvalFile=nets/material.talnet"] {
        assert!(calls[0].iter().any(|word| word == option), "{:?}", calls[0]);
    }
}

#[test]
fn a_match_without_networks_runs_as_before() {
    let project = Project::new();
    project.settle("plain", "builds/old", "option.Hash=8", "");
    assert_eq!(project.play("plain", "exit 1").code, Some(1));
    assert!(!project.exists("results/plain/DONE"));
    // It can be resumed, and nothing is said about networks.
    let run = project.play("plain", "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    assert!(project.exists("results/plain/DONE"));
    assert_eq!(project.referee_calls().len(), 2);
    assert!(!project.read("results/plain/versions.txt").contains("network"));
}

#[test]
fn a_match_is_resumed_only_with_the_networks_it_started_with() {
    let project = Project::new();
    let with_constant = "option.EvalFile=nets/constant.talnet";
    let constant = constant_network().to_bytes();
    let material = material_network().to_bytes();
    project.settle("nets", "builds/tal", with_constant, "");
    let run = project.play("nets", "exit 1");
    assert_eq!(run.code, Some(1));
    assert_eq!(project.referee_calls().len(), 1);

    let refused = |what: &str, complaint: &str| {
        let run = project.play("nets", "");
        assert_eq!(run.code, Some(1), "{what}: {}", run.out);
        assert!(run.err.contains(complaint), "{what}: {}", run.err);
        assert_eq!(project.referee_calls().len(), 1, "{what}: the referee was started");
        assert!(!project.exists("results/nets/DONE"), "{what}");
    };

    // Another network under the same name.
    project.write("nets/constant.talnet", &material);
    refused("another file", "Refusing to resume");
    let run = project.play("nets", "");
    assert!(run.err.contains(CONSTANT_SHA256) && run.err.contains(MATERIAL_SHA256), "{}", run.err);

    // No file at all.
    fs::remove_file(project.root.join("nets/constant.talnet")).unwrap();
    refused("no file", "there is no network file nets/constant.talnet");
    project.write("nets/constant.talnet", &constant);

    // The right file, but the settings now say something else.
    project.settle("nets", "builds/tal", "option.EvalFile=nets/material.talnet", "");
    refused("another path", "Refusing to resume");
    project.settle("nets", "builds/tal", "", "");
    refused("the network left out", "Refusing to resume");
    project.settle("nets", "builds/tal", "", with_constant);
    refused("the network given to the other engine", "Refusing to resume");
    project.settle("nets", "builds/tal", with_constant, with_constant);
    refused("a network for both engines", "Refusing to resume");

    // With everything as it was, it carries on from the saved state.
    project.settle("nets", "builds/tal", with_constant, "");
    let run = project.play("nets", "");
    assert_eq!(run.code, Some(0), "{}{}", run.out, run.err);
    let calls = project.referee_calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1][1], "-config");
    assert!(project.exists("results/nets/DONE"));
}

#[test]
fn a_network_replaced_during_the_match_spoils_the_result() {
    let project = Project::new();
    project.settle("nets", "builds/tal", "", "option.EvalFile=nets/constant.talnet");
    let run = project.play("nets", "cp nets/material.talnet nets/constant.talnet");
    assert_eq!(run.code, Some(1), "{}", run.out);
    assert!(run.err.contains("changed while the match was being played"), "{}", run.err);
    assert!(!project.exists("results/nets/DONE") && !project.exists("results/nets/summary.md"));
}

#[test]
fn nothing_starts_if_something_is_wrong_with_a_network() {
    let project = Project::new();
    project.write("my nets/constant.talnet", &constant_network().to_bytes());
    let mut damaged = constant_network().to_bytes();
    damaged[1_000] ^= 1;
    project.write("nets/damaged.talnet", &damaged);
    let absolute = format!("option.EvalFile={}", TAL.replace(' ', "_"));

    let good = "option.EvalFile=nets/constant.talnet";
    let twice = format!("{good} option.Hash=8 {good}");
    let elsewhere = format!("dir=/tmp {good}");
    let cases = [
        ("missing", "builds/tal", "option.EvalFile=nets/missing.talnet", "there is no network file nets/missing.talnet"),
        ("folder", "builds/tal", "option.EvalFile=nets", "there is no network file nets"),
        ("damaged", "builds/tal", "option.EvalFile=nets/damaged.talnet", "the network file is damaged"),
        ("space", "builds/tal", "option.EvalFile=my nets/constant.talnet", "cannot contain a space"),
        ("absolute", "builds/tal", &absolute, "must be relative to the project folder"),
        ("no-value", "builds/tal", "option.EvalFile=", "has no value"),
        ("empty", "builds/tal", "option.EvalFile=<empty>", "has no value"),
        ("no-equals-sign", "builds/tal", "option.EvalFile", "has no '='"),
        ("capitals", "builds/tal", "option.evalfile=nets/constant.talnet", "Write option.EvalFile"),
        ("misspelt", "builds/tal", "option.EvalFiel=nets/constant.talnet", "Write option.EvalFile"),
        ("no-prefix", "builds/tal", "EvalFile=nets/constant.talnet", "Write option.EvalFile"),
        ("twice", "builds/tal", &twice, "is there twice"),
        ("elsewhere", "builds/tal", &elsewhere, "in another folder"),
        // The most dangerous one: an older Tal would play the whole match with
        // its hand-typed evaluation and never say a word.
        ("old-engine", "builds/old", good, "builds/old did not confirm that it loaded nets/constant.talnet"),
    ];
    for (id, program1, options1, complaint) in cases {
        project.settle(id, program1, options1, "option.Hash=8");
        let run = project.play(id, "");
        assert_eq!(run.code, Some(1), "{id}: {}{}", run.out, run.err);
        assert!(run.err.contains("Refusing to run") && run.err.contains(complaint), "{id}: {}", run.err);
        assert!(!project.exists(&format!("results/{id}/versions.txt")), "{id}");
    }

    // The second engine is checked in the same way.
    project.settle("second", "builds/tal", good, "option.EvalFile=nets/missing.talnet");
    let run = project.play("second", "");
    assert_eq!(run.code, Some(1));
    assert!(run.err.contains("there is no network file nets/missing.talnet"), "{}", run.err);

    assert_eq!(project.referee_calls().len(), 0, "the referee was started");
}
