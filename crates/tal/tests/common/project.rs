//! A tiny copy of the project, for the tests of the scripts that play matches.
//!
//! No games are played there. It is made in a temporary folder, with the real
//! scripts and the real `tal` program, and a small script that stands in for
//! fastchess, the referee. For every "game" the stand-in does what fastchess does
//! before a real one: it starts both engines and sends them their options, so
//! they read their network files again. Then, instead of playing, it asks each
//! which evaluation it is using and writes the answer down.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{constant_network, finish, material_network, Finished, TemporaryFolder, TAL};

/// The fingerprints (sha256) of the two network files in the copy. They were not
/// worked out with Tal: a separate Python script built the same two files from
/// the description in `docs/phase2-design.md`.
pub const CONSTANT_SHA256: &str = "b6476e9149fb2417aedb1b410d0c94f1cac4f8f9900bea96c8d7edc237399fc3";
pub const MATERIAL_SHA256: &str = "4331fdd0d807106058ad95b22e8f4818bfe1095440ec795b32fd356167b75d3b";

/// Plays two "games". Whatever a test wants to happen in between, for example a
/// file being replaced, is in `REFEREE_ALSO`.
const STAND_IN_REFEREE: &str = r#"#!/bin/bash
if [ "$1" = --version ]; then echo "a stand-in for fastchess"; exit 0; fi
{ printf '%s\n' "$PWD" "$@"; echo "=== end of call"; } >>"$REFEREE_CALLS"

for word in "$@"; do
    case "$word" in outname=*) state="${word#outname=}" ;; esac
done
words=("$@")
if [ "$1" = -config ]; then
    # Resuming: everything about the match is in the saved state.
    words=()
    while IFS= read -r word; do words+=("$word"); done <"$state"
fi
printf '%s\n' "${words[@]}" >"$state"

game() {
    local word program="" commands="" setting
    for word in "${words[@]}" -end; do
        case "$word" in
            cmd=*) program="${word#cmd=}" commands="" ;;
            option.*=*)
                setting="${word#option.}"
                commands+="setoption name ${setting%%=*} value ${setting#*=}"$'\n'
                ;;
            -*)
                if [ -n "$program" ]; then
                    { printf '%sucinewgame\neval\nquit\n' "$commands" | "$program" 2>&1; } | tail -1 >>tools/games.txt
                    program=""
                fi
                ;;
            file=*/games.pgn) cp tools/two-games.pgn "${word#file=}" ;;
        esac
    done
}
game
eval "$REFEREE_ALSO"
game
"#;

/// What the stand-in referee writes down as the games: engine One wins the first
/// one and the second one is a draw.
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
pub const OLD_ENGINE: &str = r#"#!/bin/bash
while read -r line; do
    case "$line" in
        uci) printf 'id name Old\noption name Hash type spin default 16 min 1 max 1024\nuciok\n' ;;
        quit) exit 0 ;;
    esac
done
"#;

/// Stands in for an engine with options of kinds that Tal does not have.
const ODD_ENGINE: &str = r#"#!/bin/bash
while read -r line; do
    case "$line" in
        uci)
            echo "id name Odd"
            echo "option name Contempt type spin default 0 min -100 max 100"
            echo "option name Skill.Level type spin default 20 max 20 min 0"
            echo "option name Style type combo default Solid var Solid var Risky"
            echo "option name Book File type string default <empty>"
            echo "option name Note type string default <empty>"
            echo "option name Clear type button"
            echo "option name Colour type colour default red"
            echo "uciok" ;;
        quit) exit 0 ;;
    esac
done
"#;

/// Where a file of the real project is. The tests only read there.
pub fn in_real_project(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(name)
}

/// A tiny copy of the project.
pub struct Project {
    _folder: TemporaryFolder,
    pub root: PathBuf,
}

impl Project {
    pub fn new() -> Project {
        let folder = TemporaryFolder::new();
        // The real project lives in a folder with a space in its name.
        let root = folder.path().join("a project");
        let project = Project { _folder: folder, root };

        for name in [
            "build-release.sh",
            "env.sh",
            "net-common.sh",
            "play.sh",
            "read-decision.py",
            "report-match.py",
            "run-evening-queue.sh",
            "run-ladder.sh",
            "run-match.sh",
            "run-net-experiment.sh",
            "run-net-round2.sh",
            "run-overnight.sh",
            "run-v02-net.sh",
            "run-v02-steps.sh",
            "run-v03-steps.sh",
            "summarize-match.py",
        ] {
            project.copy_real(&format!("scripts/{name}"));
        }
        project.write("nets/constant.talnet", &constant_network().to_bytes());
        project.write("nets/material.talnet", &material_network().to_bytes());
        project.write("openings/book.pgn", b"");
        project.write("tools/two-games.pgn", TWO_GAMES.as_bytes());
        project.write_program("builds/tal", &fs::read(TAL).unwrap());
        project.write_program("builds/old", OLD_ENGINE.as_bytes());
        project.write_program("builds/odd", ODD_ENGINE.as_bytes());
        project.write_program("tools/fastchess", STAND_IN_REFEREE.as_bytes());
        // The scripts ask `pgrep` whether another match is running, and `ps`
        // what else the computer is busy with. These tests must not depend on
        // that, so here the answers are always no and nothing.
        project.write_program("tools/bin/pgrep", b"#!/bin/bash\nexit 1\n");
        project.write_program("tools/bin/ps", b"#!/bin/bash\n");
        project.git(&["init", "-q", "-b", "main"]);
        project.commit("nets");
        project
    }

    /// Another project that is the same as this one is now, with everything that
    /// has been played. So a test can try several ways for it to go on.
    pub fn copy(&self) -> Project {
        let folder = TemporaryFolder::new();
        let root = folder.path().join("a project");
        let mut command = Command::new("cp");
        command.arg("-Rp").arg(&self.root).arg(&root);
        let run = finish(command, "");
        assert_eq!(run.code, Some(0), "{}", run.err);
        // A match that was broken off goes on from its saved state, and that names
        // the folder of the project. The copy has to go on in its own.
        let [old, new] = [&self.root, &root].map(|path| path.to_str().unwrap());
        for played in fs::read_dir(root.join("results")).into_iter().flatten() {
            let state = played.unwrap().path().join("fastchess-state.json");
            if let Ok(text) = fs::read_to_string(&state) {
                fs::write(&state, text.replace(old, new)).unwrap();
            }
        }
        Project { _folder: folder, root }
    }

    pub fn write(&self, name: &str, bytes: &[u8]) {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    pub fn write_program(&self, name: &str, bytes: &[u8]) {
        self.write(name, bytes);
        fs::set_permissions(self.root.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Takes a file over from the real project, to the same place in this one. It
    /// keeps its permissions: a script that nobody may start is no use here either.
    pub fn copy_real(&self, name: &str) {
        let (real, copy) = (in_real_project(name), self.root.join(name));
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::copy(&real, copy).unwrap_or_else(|problem| panic!("{}: {problem}", real.display()));
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap_or_default()
    }

    pub fn exists(&self, name: &str) -> bool {
        self.root.join(name).exists()
    }

    pub fn git(&self, args: &[&str]) {
        let mut command = Command::new("git");
        command.args(args);
        let run = finish(self.at_home(command), "");
        assert_eq!(run.code, Some(0), "git {args:?}: {}", run.err);
    }

    /// Saves everything in one folder to git.
    pub fn commit(&self, folder: &str) {
        self.git(&["add", folder]);
        self.git(&["commit", "-q", "-m", folder]);
    }

    /// Makes a command run inside this project, cut off from the settings of
    /// whoever runs the tests.
    pub fn at_home(&self, mut command: Command) -> Command {
        command.current_dir(&self.root).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            command.env_remove(name);
        }
        for name in ["GIT_AUTHOR", "GIT_COMMITTER"] {
            command.env(format!("{name}_NAME"), "test").env(format!("{name}_EMAIL"), "test@tal.invalid");
        }
        command
    }

    /// Writes and commits a settings file for a match called `id`.
    pub fn settle(&self, id: &str, program1: &str, options1: &str, options2: &str) {
        let text = format!(
            "MATCH_ID={id}\n\
             ENGINE1_NAME=One\nENGINE1_CMD={program1}\nENGINE1_OPTIONS=\"{options1}\"\n\
             ENGINE2_NAME=Two\nENGINE2_CMD=builds/tal\nENGINE2_OPTIONS=\"{options2}\"\n\
             TC=1+0.01\nROUNDS=1\nCONCURRENCY=1\nSEED=1\nBOOK=openings/book.pgn\n"
        );
        self.write(&format!("matches/{id}.conf"), text.as_bytes());
        self.commit("matches");
    }

    /// Plays the match with the settings `matches/<id>.conf`, using the real
    /// script.
    pub fn play(&self, id: &str, referee_also: &str) -> Finished {
        self.run("run-match.sh", &[&format!("matches/{id}.conf")], referee_also)
    }

    /// Runs one of the real scripts. `referee_also` is what the stand-in referee
    /// does between the two games of every match; `exit 1` makes it look like an
    /// interruption.
    pub fn run(&self, script: &str, args: &[&str], referee_also: &str) -> Finished {
        self.run_with(&[], script, args, referee_also)
    }

    /// The same, with these variables set in front of the command.
    pub fn run_with(&self, variables: &[(&str, &str)], script: &str, args: &[&str], referee_also: &str) -> Finished {
        let mut command = Command::new("/bin/bash");
        let path = format!("{}:{}", self.root.join("tools/bin").display(), std::env::var("PATH").unwrap());
        command
            .arg(format!("scripts/{script}"))
            .args(args)
            .env("PATH", path)
            // Tells the scripts that run for hours that something already keeps
            // the Mac awake.
            .env("TAL_AWAKE", "1")
            .env("FASTCHESS", self.root.join("tools/fastchess"))
            .env("REFEREE_CALLS", self.root.join("tools/calls.txt"))
            .env("REFEREE_ALSO", referee_also);
        // Whoever runs the tests may have set these.
        for name in ["CARGO_TARGET_DIR", "TAL_LADDER_FAST_ONLY", "TAL_V02_LAST_STEP"] {
            command.env_remove(name);
        }
        command.envs(variables.iter().copied());
        finish(self.at_home(command), "")
    }

    /// Runs `run-match.sh` and checks that it refuses to start, says why where
    /// people can see it, and leaves no trace of a match behind.
    pub fn expect_refusal(&self, id: &str, complaint: &str) {
        let calls = self.referee_calls().len();
        let run = self.play(id, "");
        assert_eq!(run.code, Some(1), "{id}: {}{}", run.out, run.err);
        assert_eq!(run.out, "", "{id}");
        assert!(run.err.starts_with("Refusing to run ") && run.err.contains(complaint), "{id}: {}", run.err);
        assert_eq!(self.referee_calls().len(), calls, "{id}: the referee was started");
        let left: Vec<_> = fs::read_dir(self.root.join("results").join(id)).into_iter().flatten().collect();
        assert!(left.is_empty(), "{id}: {left:?}");
    }

    /// The words of every call to the referee so far. The first word of each is
    /// the folder it was started in.
    pub fn referee_calls(&self) -> Vec<Vec<String>> {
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

    /// What the engines said about their evaluation, in every game so far: two
    /// lines for each game, engine 1 first.
    pub fn evaluations_used(&self) -> Vec<String> {
        self.read("tools/games.txt").lines().map(String::from).collect()
    }
}
