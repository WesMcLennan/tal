//! Tests for `run-levels.sh`, which measures the weakened levels of the play page,
//! and for `levels-report.py`, which has the plan's rules about scores and the sums.
//!
//! No games are played here, as in `match_script.rs`. A test makes up how each
//! match ends, and looks at what the script does then.

#![cfg(unix)]

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::project::*;
use common::*;

/// What `run-levels.sh` plays with.
const PROGRAM: &str = "builds/tal-level-1";
const NETWORK: &str = "nets/tal-r1-a1.talnet";
const OPENINGS: &str = "openings/8moves_v3.pgn";
/// The record that says which Stockfish and which openings are the right ones.
const LADDER_RECORD: &str = "results/v0.1.0-vs-sf19-elo2000-fast/versions.txt";

// The fingerprints (sha256) that the script wants, except that of the program,
// which it takes as it is.
const NETWORK_SHA256: &str = "4ea51de0d1c4f9ef76fc315e28a54b46328e01e2ca952d8e111ba7f455b940e0";
const STOCKFISH_SHA256: &str = "4f75fb47deaa8a29ddaaae206ab5edc6ebdfa9441e0e0fca3f15b95d9dae1c0f";
const OPENINGS_SHA256: &str = "5835239f88cc2c7511b177c32392a69f3ede21819cf0616f80a7f907cd21d17e";

/// Stands in for the program `tal-level`. The real one is tested in
/// `crates/tal-web/tests/level_program.rs`.
const LEVEL_PROGRAM: &str = r#"#!/bin/bash
network=""
while read -r line; do
    case "$line" in
        uci)
            echo "id name Weakened Tal"
            echo "option name Level type combo default Easy var Beginner var Easy var Medium var Hard"
            echo "option name Seed type spin default 0 min 0 max 2147483647"
            echo "option name EvalFile type string default <empty>"
            echo "uciok" ;;
        "setoption name EvalFile value "*) network="${line#setoption name EvalFile value }" ;;
        isready) echo "readyok" ;;
        go*) echo "bestmove e2e4" ;;
        eval) echo "static evaluation (network $network, checksum 0123456789abcdef): 1 centipawns" ;;
        quit) exit ;;
    esac
done
"#;

/// Stands in for Stockfish, with the limits of the real one.
const STOCKFISH: &str = r#"#!/bin/bash
while read -r line; do
    case "$line" in
        uci)
            echo "id name Stockfish 19"
            echo "option name Hash type spin default 16 min 1 max 33554432"
            echo "option name Threads type spin default 1 min 1 max 1024"
            echo "option name UCI_LimitStrength type check default false"
            echo "option name UCI_Elo type spin default 1320 min 1320 max 3190"
            echo "uciok" ;;
        quit) exit ;;
    esac
done
"#;

/// Makes the stand-in referee end every match in the way that was made up for it.
/// Like the real one, it writes down the names of the players that it was told.
/// It must not have the script's lock (the open file number 9), or a referee that
/// is left over could keep the next copy of the script from starting.
const AS_MADE_UP: &str = r#"
{ : >&9; } 2>/dev/null && echo "the referee has the lock" >>tools/mistakes.txt
id="$(basename "$(dirname "$state")")"
names=()
for word in "${words[@]}"; do case "$word" in name=*) names+=("${word#name=}") ;; esac; done
[ -f "tools/$id.txt" ] || { echo "nothing was made up for $id"; exit 9; }
sed -e "s/\"First\"/\"${names[0]}\"/" -e "s/\"Second\"/\"${names[1]}\"/" "tools/$id.pgn" >tools/two-games.pgn
cat "tools/$id.txt"
"#;

/// Stands in for `sleep`: the time goes by at once. It writes down how long it was
/// asked to wait. What happens in the meantime is in `MEANWHILE`. After 1,000 times
/// it asks the script to stop: a test should fail, not hang, if the script waits for
/// ever.
const SLEEP: &str = r#"#!/bin/bash
echo "$*" >>tools/naps.txt
eval "$MEANWHILE"
[ "$(wc -l <tools/naps.txt)" -lt 1000 ] || touch results/levels.STOP
"#;

/// Stands in for the report script: it always wants the same match. It gives up after
/// five times, for the same reason. What it says about that match comes after this.
const WANTS_IT_AGAIN: &str = r#"
import sys
if "--next" in sys.argv:
    with open("tools/asked.txt", "a") as file: file.write("x")
    with open("tools/asked.txt") as file: asked = len(file.read())
    sys.exit(print("pair Hard Medium levels-1-hard-vs-medium" if asked < 5 else "finished"))
"#;

/// Stands in for `pgrep`: it looks in `tools/running.txt`, which has one command
/// line for every running program.
const PGREP: &str = "#!/bin/bash\n[ \"$1\" != -x ] || set -- -f \"^([^ ]*/)?$2( |$)\"\n\
                     grep -qE -- \"$2\" tools/running.txt 2>/dev/null\n";

/// The training-data chain in that list.
const CHAIN: &str = "/bin/bash /home/tal/scripts/gen-selfplay-chain.sh data/bin/tal-gen 2021 6\n";

/// Runs a command for bash in the project's folder. It has to work. Returns what
/// it printed.
fn shell(project: &Project, command: &str) -> String {
    let mut bash = Command::new("bash");
    bash.args(["-c", command]);
    let run = finish(project.at_home(bash), "");
    assert_eq!(run.code, Some(0), "{command}: {}{}", run.out, run.err);
    run.out.trim_end().to_string()
}

/// A project in which `run-levels.sh` can play. The laptop is on its power cable
/// and has nothing else to do.
///
/// The script wants one exact network, Stockfish and file of openings, and knows
/// them by their fingerprints. The last two are not in git, so there are stand-ins
/// here, and a `shasum` that gives each of them the fingerprint of the file it
/// stands in for. As soon as a stand-in changes, it is just another file.
fn ready() -> Project {
    let project = Project::new();
    for name in ["run-levels.sh", "levels-report.py", "report-match.py", "build-web.sh"] {
        project.copy_real(&format!("scripts/{name}"));
    }
    project.copy_real(LADDER_RECORD);
    project.write_program(PROGRAM, LEVEL_PROGRAM.as_bytes());
    project.write(&format!("{PROGRAM}.commit"), b"0123456789abcdef\n");
    project.write(NETWORK, &constant_network().to_bytes());
    project.write(OPENINGS, b"[Event \"they stand in for the test openings\"]\n");
    project.write_program("tools/bin/stockfish", STOCKFISH.as_bytes());
    let mut table = String::new();
    for (stand_in, wanted) in
        [(NETWORK, NETWORK_SHA256), ("tools/bin/stockfish", STOCKFISH_SHA256), (OPENINGS, OPENINGS_SHA256)]
    {
        table += &format!("s/^{}/{wanted}/\n", fingerprint(&project, stand_in));
    }
    project.write("tools/fingerprints.sed", table.as_bytes());
    let real = shell(&project, "command -v shasum");
    let shasum = format!("#!/bin/bash\n{real} \"$@\" | sed -f tools/fingerprints.sed\n");
    project.write_program("tools/bin/shasum", shasum.as_bytes());

    project.write_program("tools/bin/pmset", b"#!/bin/bash\necho \"Now drawing from 'AC Power'\"\n");
    project.write_program("tools/bin/sleep", SLEEP.as_bytes());
    project.write_program("tools/bin/pgrep", PGREP.as_bytes());
    project.write("matches/README.md", b"the rules\n");
    project.write("data/selfplay/THREADS", b"3\n");
    project.commit("nets");
    project.commit("matches");
    project
}

fn fingerprint(project: &Project, file: &str) -> String {
    shell(project, &format!("shasum -a 256 {file}"))[..64].to_string()
}

/// The names of the matches in the plan.
fn between(stronger: &str, weaker: &str) -> String {
    format!("levels-1-{stronger}-vs-{weaker}")
}

fn at(setting: u32, level: &str) -> String {
    format!("levels-1-{level}-vs-sf19-elo{setting}-fast")
}

/// What goes wrong in a made-up match.
#[derive(Clone, Copy)]
enum Trouble {
    /// The second player loses this many of its lost games on time.
    SecondOnTime(usize),
    /// The first player crashes in one of the games that it loses.
    FirstCrashes,
}

/// Makes up how a match ends: wins, draws and losses of its first player.
fn make_up(project: &Project, id: &str, [wins, draws, losses]: [usize; 3], trouble: Option<Trouble>) {
    let count = wins + draws + losses;
    let mut pgn = String::new();
    for game in 0..count {
        let first_is_white = game % 2 == 0;
        let (white, black) = if first_is_white { ("First", "Second") } else { ("Second", "First") };
        let result = match (game < wins, game < wins + draws) {
            (true, _) => ["0-1", "1-0"][usize::from(first_is_white)],
            (_, true) => "1/2-1/2",
            _ => ["1-0", "0-1"][usize::from(first_is_white)],
        };
        let ending = match trouble {
            Some(Trouble::SecondOnTime(games)) if game < games => "time forfeit",
            Some(Trouble::FirstCrashes) if game + 1 == count => "abandoned",
            _ => "normal",
        };
        pgn += &format!(
            "[Event \"?\"]\n[Round \"{}\"]\n[White \"{white}\"]\n[Black \"{black}\"]\n[Result \"{result}\"]\n\
             [Termination \"{ending}\"]\n\n1. e4 {{book}} {result}\n\n",
            game / 2 + 1
        );
    }
    project.write(&format!("tools/{id}.pgn"), pgn.as_bytes());
    let count = format!("Games: {count}, Wins: {wins}, Losses: {losses}, Draws: {draws}, Points: 0.0 (0.00 %)\n");
    project.write(&format!("tools/{id}.txt"), count.as_bytes());
}

/// The three matches between two levels, in the order of the plan. The stronger
/// one scores 87.5%, 77.5% and 75%.
fn make_up_the_pairs(project: &Project) -> [String; 3] {
    let ids = [between("hard", "medium"), between("medium", "easy"), between("easy", "beginner")];
    for (id, games) in ids.iter().zip([[340, 20, 40], [300, 20, 80], [290, 20, 90]]) {
        make_up(project, id, games, None);
    }
    ids
}

fn run(project: &Project, referee_also: &str) -> Finished {
    project.run("run-levels.sh", &[], referee_also)
}

/// Runs the script to the end of the plan, without a complaint.
fn run_to_the_end(project: &Project) -> Finished {
    let run = run(project, AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert!(run.out.contains("Everything in the plan is played."), "{}", run.out);
    assert_eq!(project.read("tools/mistakes.txt"), "");
    run
}

/// Runs the script. It has to stop for a reason that its log gives.
fn expect_stop(project: &Project, code: i32, reason: &str) {
    let run = run(project, AS_MADE_UP);
    assert_eq!(run.code, Some(code), "{reason}: {}{}", run.out, run.err);
    assert!(run.out.contains(reason), "{reason}: {}{}", run.out, run.err);
}

/// The matches that the referee was asked to play, in order. A match that was
/// interrupted and carried on is there twice.
fn matches_played(project: &Project) -> Vec<String> {
    let id = |call: &Vec<String>| {
        let state = call.iter().find_map(|word| word.strip_prefix("outname="));
        let folder = Path::new(state.expect("no file for the state of the match")).parent().unwrap();
        folder.file_name().unwrap().to_str().unwrap().to_string()
    };
    project.referee_calls().iter().map(id).collect()
}

/// Asks which match the plan wants next.
fn ask(project: &Project) -> Finished {
    let mut command = Command::new("python3");
    // -B: leave no files of Python's own beside the scripts.
    command.args(["-I", "-B", "scripts/levels-report.py", "--next"]);
    finish(project.at_home(command), "")
}

/// Replaces the first `old` in a file. It has to be there. If `old` is empty, `new`
/// goes to the start of the file, and the file need not exist yet.
fn change(project: &Project, file: &str, old: &str, new: &str) {
    let text = project.read(file);
    assert!(text.contains(old), "no '{old}' in {file}");
    project.write(file, text.replacen(old, new, 1).as_bytes());
}

/// The lines of a log without the date and time in front, and without how busy the
/// laptop was.
fn log_lines(log: &str) -> Vec<&str> {
    let without_time = |line| if str::starts_with(line, "20") { &line[21..] } else { line };
    log.lines().map(|line| without_time(line).split(" (load averages: ").next().unwrap()).collect()
}

#[test]
fn the_rules_and_the_sums_pass_their_self_test() {
    let mut command = Command::new("python3");
    command.args(["-I", "-B"]).arg(in_real_project("scripts/levels-report.py")).arg("--self-test");
    let run = finish(command, "");
    assert_eq!((run.code, run.out.as_str()), (Some(0), "self-test: ok\n"), "{}", run.err);
}

#[test]
fn the_matches_are_played_in_the_order_of_the_plan() {
    let project = ready();
    let [first, second, third] = make_up_the_pairs(&project);
    // Hard scores more than 70% at the first setting, so it plays the next one too.
    // It scored more than 30%, so Medium gets its turn. Medium scores less, and the
    // plan ends there.
    make_up(&project, &at(1320, "hard"), [150, 10, 40], None);
    make_up(&project, &at(1600, "hard"), [60, 20, 120], None);
    make_up(&project, &at(1320, "medium"), [45, 10, 145], None);
    let log = run_to_the_end(&project).out;
    let order = [first.clone(), second, third, at(1320, "hard"), at(1600, "hard"), at(1320, "medium")];
    assert_eq!(matches_played(&project), order, "{log}");
    // Before the first match the laptop has to be quiet for two minutes. Between two
    // matches one look is enough.
    assert_eq!(project.read("tools/naps.txt"), "60\n60\n");
    let lines = log_lines(&log);
    assert_eq!(
        lines[..2],
        [
            format!("START {first}"),
            format!(
                "END   {first}: scored 87.5% (340 / 20 / 40), Elo difference +338 (95% margin +287 to +389). \
                 Went wrong: nothing"
            )
        ],
        "{log}"
    );

    // The settings are the ones in the plan. They were saved in git, each in a step
    // of its own.
    let program = fingerprint(&project, PROGRAM);
    let fingerprints = format!("# Sha256 of {PROGRAM}: {program}\n# Sha256 of {NETWORK}: {NETWORK_SHA256}\n");
    let rules = "#\n# Rules: matches/README.md, \"The plan for the levels of the play page\".\n\
                 # Written by scripts/run-levels.sh, and saved to git before the match is played.\n\
                 # Do not edit afterwards.\n";
    let pair = format!(
        "# How far apart are two levels of the play page? 400 games between Hard and\n\
         # the next weaker one, Medium.\n{rules}{fingerprints}\
         MATCH_ID={first}\n\
         ENGINE1_NAME=Tal-level-Hard\nENGINE1_CMD={PROGRAM}\n\
         ENGINE1_OPTIONS=\"option.EvalFile={NETWORK} option.Level=Hard option.Seed=4\"\n\
         ENGINE2_NAME=Tal-level-Medium\nENGINE2_CMD={PROGRAM}\n\
         ENGINE2_OPTIONS=\"option.EvalFile={NETWORK} option.Level=Medium option.Seed=3\"\n\
         TC=10+0.1\nROUNDS=200\nCONCURRENCY=2\nSEED=401\nBOOK={OPENINGS}\n"
    );
    assert_eq!(project.read(&format!("matches/{first}.conf")), pair);
    let id = at(1600, "hard");
    let dial = format!(
        "# How strong is the level Hard of the play page? 200 games against Stockfish 19\n\
         # with its strength dial at 1600.\n{rules}{fingerprints}\
         MATCH_ID={id}\n\
         ENGINE1_NAME=Tal-level-Hard\nENGINE1_CMD={PROGRAM}\n\
         ENGINE1_OPTIONS=\"option.EvalFile={NETWORK} option.Level=Hard option.Seed=4\"\n\
         ENGINE2_NAME=Stockfish19-Elo1600\nENGINE2_CMD=stockfish\n\
         ENGINE2_OPTIONS=\"option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=1600\"\n\
         TC=10+0.1\nROUNDS=100\nCONCURRENCY=2\nSEED=20261224\nBOOK={OPENINGS}\n"
    );
    assert_eq!(project.read(&format!("matches/{id}.conf")), dial);
    let seeds = shell(&project, "sed -n 's/^SEED=//p' matches/levels-1-*-vs-[a-m]*.conf | sort | tr '\\n' ' '");
    assert_eq!(seeds, "401 402 403");
    let options = "sed -n 's/^ENGINE._OPTIONS=.*\\(Level=.*\\)\"/\\1/p' matches/*.conf | sort -u";
    let options = shell(&project, options);
    let wanted = ["Beginner option.Seed=1", "Easy option.Seed=2", "Hard option.Seed=4", "Medium option.Seed=3"];
    assert_eq!(options.lines().collect::<Vec<_>>(), wanted.map(|text| format!("Level={text}")));
    assert_eq!(shell(&project, "git status --short matches"), "");
    let message = shell(&project, &format!("git log --format=%B -- matches/{id}.conf"));
    assert!(message.starts_with(&format!("Settings for {id}, saved before the match\n")), "{message}");

    // Then the result. Hard and Medium have matches of their own that count. Easy
    // hangs on Medium, and Beginner on Easy. (The sums have their self-test. These
    // four numbers were worked out apart from the script, from the scores 35%, 25%,
    // 77.5% and 75%.) The sizes of what played are next to them.
    let report = shell(&project, "python3 -I scripts/levels-report.py");
    assert!(log.trim_end().ends_with(&report), "{log}");
    for part in ["Hard | about 1490 |", "Medium | about 1130 |", "Easy | about 910 |", "Beginner | about 720 |"] {
        assert!(report.contains(&format!("\n| {part}")), "{part}: {report}");
    }
    let bytes = |file: &str| fs::metadata(project.root.join(file)).unwrap().len();
    let sizes = format!(
        "Played by `{PROGRAM}` {} bytes with the network `{NETWORK}` {} bytes at 10 seconds + 0.1 per move.",
        bytes(PROGRAM),
        bytes(NETWORK)
    );
    let report = report.replace(',', "").split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(report.contains(&sizes), "{sizes}: {report}");

    // Started again, it plays nothing and says the same. So it does not stop the
    // training data either.
    project.write("tools/running.txt", CHAIN.as_bytes());
    let again = run_to_the_end(&project).out;
    assert!(!project.exists("data/selfplay/STOP"));
    assert_eq!(log_lines(&again)[..], lines[lines.len() - log_lines(&again).len()..], "{again}");
    assert_eq!(matches_played(&project), order);
}

#[test]
fn a_disturbed_match_against_stockfish_is_played_once_more() {
    let project = ready();
    let pairs = make_up_the_pairs(&project);
    let disturbed = at(1320, "hard");
    let replay = format!("{disturbed}-replay");
    make_up(&project, &disturbed, [120, 0, 80], Some(Trouble::SecondOnTime(5)));
    make_up(&project, &replay, [50, 0, 150], Some(Trouble::SecondOnTime(5)));

    // The replay is disturbed as well. Then nobody knows what is wrong, and nothing
    // more is played, however often the script is started.
    let reason = format!("{disturbed} has no result, and its replay decides nothing either: Stockfish lost 5 games");
    let order = [&pairs[..], &[disturbed.clone(), replay.clone()]].concat();
    for _ in 0..2 {
        expect_stop(&project, 1, &reason);
        assert_eq!(matches_played(&project), order);
    }
    // It has the same settings as the first match, and says why it is there.
    let settings = |id: &str| project.read(&format!("matches/{id}.conf"));
    let why = "# Played a second time, because the first match was disturbed:\n\
               # Stockfish lost 5 games on time (more than 4).\n";
    assert!(settings(&replay).contains(why), "{}", settings(&replay));
    assert_eq!(settings(&replay).replace(why, "").replace(&replay, &disturbed), settings(&disturbed));

    // Four games lost on time are not too many. The replay counts, whatever its
    // score: with 25%, no weaker level plays Stockfish.
    shell(&project, &format!("rm -r results/{replay}"));
    make_up(&project, &replay, [50, 0, 150], Some(Trouble::SecondOnTime(4)));
    let run = run_to_the_end(&project);
    assert_eq!(matches_played(&project), [&order[..], &[replay.clone()]].concat());
    assert!(run.out.contains("Went wrong: loss on time by Stockfish19-Elo1320, loss on time by"), "{}", run.out);
    let report = run.out.split_whitespace().collect::<Vec<_>>().join(" ");
    for part in ["| Hard | about 1130 |", "does not count: Stockfish lost 5 games on time (more than 4) |"] {
        assert!(report.contains(part), "{part}: {report}");
    }
}

#[test]
fn a_mistake_by_a_level_stops_everything() {
    let project = ready();
    let pairs = make_up_the_pairs(&project);
    make_up(&project, &at(1320, "hard"), [40, 0, 160], None);
    make_up(&project, &pairs[1], [300, 20, 80], Some(Trouble::FirstCrashes));
    let reason = "round 200: crash or disconnect by Tal-level-Medium";
    for _ in 0..2 {
        expect_stop(&project, 1, reason);
        assert_eq!(matches_played(&project), pairs[..2]);
    }

    // Somebody has found the cause, and it was not the program. They play the match
    // again by the rules for a match without a result, and the script carries on.
    let replay = format!("{}-replay", pairs[1]);
    make_up(&project, &replay, [280, 20, 100], None);
    let settings = project.read(&format!("matches/{}.conf", pairs[1]));
    let settings = settings.replace(&pairs[1], &replay).replace("SEED=402", "SEED=1402");
    project.write(&format!("matches/{replay}.conf"), settings.as_bytes());
    project.commit("matches");
    let by_hand = project.play(&replay, AS_MADE_UP);
    assert_eq!(by_hand.code, Some(0), "{}{}", by_hand.out, by_hand.err);
    let run = run_to_the_end(&project);
    let order = [pairs[0].clone(), pairs[1].clone(), replay.clone(), pairs[2].clone(), at(1320, "hard")];
    assert_eq!(matches_played(&project), order);
    // Both are listed.
    for row in [
        format!("| `{}` |  |  |  | no result | does not count: {}, {reason} ", pairs[1], pairs[1]),
        format!("| `{replay}` | 400 | 280 / 20 / 100 |"),
    ] {
        assert!(run.out.contains(&row), "{row}: {}", run.out);
    }
}

/// The score of a match counts only if everything on record about it is there, fits
/// together and fits the plan. Here something in the record of a finished match is
/// changed, one thing after another.
#[test]
fn a_match_counts_only_if_its_record_is_in_order() {
    let project = ready();
    let [pair, ..] = make_up_the_pairs(&project);
    let dial = at(1320, "hard");
    make_up(&project, &dial, [40, 0, 160], None);
    run_to_the_end(&project);
    shell(&project, "cp -Rp results tools/results");
    assert_eq!(ask(&project).out, "finished\n");
    let sum_up = |id: &str| shell(&project, &format!("python3 scripts/summarize-match.py results/{id}"));
    let put_back = |id: &str| shell(&project, &format!("rm -r results/{id}; cp -Rp tools/results/{id} results"));

    // The first game that Hard lost against Stockfish. (In games.pgn the first
    // "normal" is how the first game of all ended, which Hard won in both matches.)
    let lost = |ending: &str| {
        format!(
            "[Round \"21\"]\n[White \"Tal-level-Hard\"]\n[Black \"Stockfish19-Elo1320\"]\n\
             [Result \"0-1\"]\n[Termination \"{ending}\"]"
        )
    };
    let not_the_pair = "was not played between Hard and Medium at 10+0.1.";
    let different = "the levels played with different programs or networks in these matches: ";
    // The match, the file in its folder, what is changed there, and the complaint.
    for (id, file, old, new, complaint) in [
        (&pair, "SPOILED", "", "A network is gone.", "has no result. A network is gone."),
        // What the referee counted, what it saved, and what was made of it.
        (&pair, "log.txt", "Wins: 340, Losses: 40", "Wins: 339, Losses: 41", "does not agree with the referee's own"),
        (&pair, "log.txt", "Games: 400, Wins", "nothing", "was not confirmed by the referee's, so it has no result."),
        (&pair, "summary.json", "\"wins\": 340", "\"wins\": 341", "summary.json and the saved games do not agree."),
        (&pair, "match.conf", "ROUNDS=200", "ROUNDS=201", "has 400 finished games instead of 402, so it has no"),
        // A fault of a level, whichever side it was on.
        (&pair, "games.pgn", "normal", "abandoned", "round 1: crash or disconnect by Tal-level-Medium"),
        (&pair, "games.pgn", "normal", "illegal move", "round 1: illegal move by Tal-level-Medium"),
        (&dial, "games.pgn", &lost("normal"), &lost("time forfeit"), "round 21: loss on time by Tal-level-Hard"),
        // Another match than the plan means.
        (&pair, "match.conf", "Level=Hard", "Level=Easy", not_the_pair),
        (&pair, "match.conf", "Level=Medium", "Level=Easy", not_the_pair),
        (&pair, "match.conf", "TC=10+0.1", "TC=60+0.6", not_the_pair),
        (&dial, "match.conf", "UCI_Elo=1320", "UCI_Elo=1600", "was not played between Hard and 1320 at 10+0.1."),
        // Another player than in the other matches, or another opponent.
        (&pair, "versions.txt", "  sha256:     ", "  sha256:     0", different),
        (&dial, "versions.txt", "a1.talnet sha256 ", "a1.talnet sha256 0", different),
        (&dial, "versions.txt", "Stockfish 19", "Stockfish 18", "Hard played Stockfish 18 and not Stockfish 19."),
        // A summary that was cut off, and one that says nothing.
        (&pair, "summary.json", "\n}", "", "summary.json is there, but it cannot be read."),
        (&dial, "summary.json", "", "[]\n", "summary.json is there, but it cannot be read."),
    ] {
        change(&project, &format!("results/{id}/{file}"), old, new);
        if file == "games.pgn" || file == "log.txt" {
            sum_up(id);
        }
        let answer = ask(&project);
        assert_eq!((answer.code, answer.out.as_str()), (Some(1), ""), "{complaint}: {}", answer.err);
        assert!(answer.err.contains(id.as_str()) && answer.err.contains(complaint), "{complaint}: {}", answer.err);
        put_back(id);
    }
    assert_eq!(ask(&project).out, "finished\n");

    // A fault of Stockfish is no fault of the level. The match is played once more.
    for ending in ["abandoned", "illegal move"] {
        change(&project, &format!("results/{dial}/games.pgn"), "normal", ending);
        sum_up(&dial);
        let wanted = format!("dial Hard 1320 {dial}-replay Stockfish crashed or made an illegal move\n");
        assert_eq!(ask(&project).out, wanted, "{ending}");
        put_back(&dial);
    }

    // The laptop went off while a summary was being written. Everything stops, and
    // the reason has the command that helps.
    project.write(&format!("results/{pair}/summary.json"), b"");
    let command = format!("python3 scripts/summarize-match.py results/{pair}");
    expect_stop(&project, 1, &format!("To write it again from the saved games: {command}\n"));
    shell(&project, &command);
    let order = matches_played(&project);
    run_to_the_end(&project);
    assert_eq!(matches_played(&project), order);
}

#[test]
fn an_interrupted_match_is_carried_on() {
    let project = ready();
    let pairs = make_up_the_pairs(&project);
    make_up(&project, &at(1320, "hard"), [40, 0, 160], None);
    let settings = format!("matches/{}.conf", pairs[0]);

    let interrupted = run(&project, "exit 1");
    assert_eq!(interrupted.code, Some(4), "{}{}", interrupted.out, interrupted.err);
    assert!(interrupted.out.contains(&format!("could not play {settings} to the end")), "{}", interrupted.out);

    // Not with another program, and not if the settings are not in git any more.
    let new_program = "cp builds/tal-level-1 tools/kept; echo '# new' >>builds/tal-level-1";
    let lost = format!("git rm -q {settings}; git commit -qm lost");
    for (change, complaint, undo) in [
        (new_program, "does not say what would be played now", "cp tools/kept builds/tal-level-1"),
        (&lost, "are missing from git here, or were changed.", "git revert --no-edit HEAD"),
    ] {
        shell(&project, change);
        expect_stop(&project, 1, complaint);
        shell(&project, undo);
        assert_eq!(matches_played(&project).len(), 1, "{complaint}");
    }

    run_to_the_end(&project);
    let [first, second, third] = pairs;
    assert_eq!(matches_played(&project), [first.clone(), first, second, third, at(1320, "hard")]);
    assert_eq!(project.referee_calls()[1][1], "-config");
}

#[test]
fn settings_that_git_cannot_save_are_not_played() {
    let project = ready();
    project.write_program(".git/hooks/pre-commit", b"#!/bin/bash\nexit 1\n");
    expect_stop(&project, 3, "could not commit matches/levels-1-hard-vs-medium.conf");
    assert_eq!(matches_played(&project), [""; 0]);
}

#[test]
fn nothing_is_played_if_something_is_not_in_order() {
    let conflict = "git checkout -qb other; echo a >x; git add x; git commit -qm a; \
                    git checkout -q main; echo b >x; git add x; git commit -qm b; ! git merge -q other";
    let new_page = "sed 's/tal-r1-a1/tal-r9-a9/' scripts/build-web.sh >tools/x; cat tools/x >scripts/build-web.sh";
    // A program that takes the network and then does not play with it.
    let without = "sed 's/network .network/hand-typed/' builds/tal-level-1 >tools/x; cat tools/x >builds/tal-level-1";
    // One that knows all levels but the last.
    let three = "sed 's/isready)/\"setoption name Level value Hard\") exit ;; isready)/' builds/tal-level-1 \
                 >tools/x; cat tools/x >builds/tal-level-1";
    for (change, complaint) in [
        ("git checkout -qb other", "git is not on the branch main here"),
        (conflict, "git has an unfinished merge, cherry-pick or revert here (MERGE_HEAD)."),
        ("rm builds/tal-level-1.commit", "the frozen program is missing: builds/tal-level-1"),
        ("echo >>nets/tal-r1-a1.talnet", "nets/tal-r1-a1.talnet is not the network of the play page"),
        ("git rm -q --cached nets/tal-r1-a1.talnet", "nets/tal-r1-a1.talnet must be in git, unchanged."),
        (new_page, "the play page is no longer built with nets/tal-r1-a1.talnet"),
        ("echo '# another version' >>tools/bin/stockfish", "tools/bin/stockfish is not the one that"),
        ("rm openings/8moves_v3.pgn", "not found: openings/8moves_v3.pgn"),
        ("rm tools/fastchess", "the referee is missing: "),
        (without, "builds/tal-level-1 does not play the level Beginner with nets/tal-r1-a1.talnet."),
        (three, "builds/tal-level-1 does not play the level Hard with nets/tal-r1-a1.talnet."),
        ("printf '#!/bin/bash\\necho Battery Power\\n' >tools/bin/pmset", "the laptop runs on its battery"),
        ("echo '/home/tal/tools/fastchess -engine' >tools/running.txt", "a match (fastchess) is already running."),
    ] {
        let project = ready();
        make_up_the_pairs(&project);
        shell(&project, change);
        let head = shell(&project, "git rev-parse HEAD");
        for args in [&["check"][..], &[]] {
            let run = project.run("run-levels.sh", args, AS_MADE_UP);
            assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{change}: {}", run.out);
            let lines = log_lines(&run.out);
            assert!(lines[0].starts_with("Not starting: ") && lines[0].contains(complaint), "{change}: {}", run.out);
        }
        assert_eq!(matches_played(&project), [""; 0], "{change}");
        assert_eq!(shell(&project, "git rev-parse HEAD"), head, "{change}");
    }
}

#[test]
fn it_never_runs_beside_the_evening_queue_or_another_copy() {
    // While the first match is being played, somebody starts both.
    let project = ready();
    make_up_the_pairs(&project);
    let meanwhile = "for script in run-levels.sh run-evening-queue.sh; do \
                     scripts/$script >>tools/second.txt 2>&1; echo \"exit code $?\" >>tools/second.txt; done; \
                     touch results/levels.STOP\n";
    let run = run(&project, &format!("{meanwhile}{AS_MADE_UP}"));
    let expected = [
        "Not starting: the evening queue, or another copy of this script, is running already.",
        "exit code 1",
        "evening queue: refusing to start: another copy of this queue is running already.",
        "exit code 1",
    ];
    let second = project.read("tools/second.txt");
    assert_eq!(log_lines(&second), expected);

    // Then somebody asks the first one to stop, and it does so after the match.
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert!(run.out.contains("results/levels.STOP is there, so this ends here."), "{}", run.out);
    assert_eq!(matches_played(&project), [between("hard", "medium")]);
    // Started again it carries on: that request was meant for the last time.
    make_up(&project, &at(1320, "hard"), [40, 0, 160], None);
    run_to_the_end(&project);
    assert_eq!(matches_played(&project).len(), 4);
    project.copy_real(".gitignore");
    let own = "results/levels.STOP\nresults/levels.log\nresults/evening-queue.lock";
    assert_eq!(shell(&project, &format!("git check-ignore {}", own.replace('\n', " "))), own);
}

#[test]
fn it_waits_until_the_laptop_has_nothing_else_to_do() {
    let project = ready();
    make_up_the_pairs(&project);
    make_up(&project, &at(1320, "hard"), [40, 0, 160], None);
    project.write("tools/running.txt", CHAIN.as_bytes());
    project.write_program("tools/bin/ps", b"#!/bin/bash\ncat tools/ps.txt\n");
    project.write("tools/ps.txt", b" 97.3 /Users/tal/.rustup/toolchains/stable/bin/rustc\n 88.0 stockfish\n");

    // To look costs nothing: it changes nothing and plays nothing.
    let check = project.run("run-levels.sh", &["check"], AS_MADE_UP);
    assert_eq!((check.code, check.err.as_str()), (Some(0), ""), "{}", check.out);
    let expected = [
        "check: all that the matches need is there. The plan wants next: levels-1-hard-vs-medium",
        "check: the training-data chain is running. Before the first match it will be asked to stop.",
        "check: the laptop is busy with: rustc, stockfish. The first match will wait until it is quiet.",
    ];
    assert_eq!(log_lines(&check.out), expected);
    assert!(!project.exists("data/selfplay/STOP") && !project.exists("tools/naps.txt"));
    assert_eq!(shell(&project, "git status --short matches"), "");

    // The chain ends a minute after it was asked to. The compiler needs one minute
    // more. Then the laptop has to be quiet for two minutes. Between two matches
    // one look is enough, so nothing else is waited for.
    let meanwhile = "case $(($(wc -l <tools/naps.txt))) in \
                     1) [ -f data/selfplay/STOP ] && : >tools/running.txt ;; 2) : >tools/ps.txt ;; esac";
    let run = project.run_with(&[("MEANWHILE", meanwhile)], "run-levels.sh", &[], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let expected = [
        "The training-data chain is running: asking it to stop after its current batch.",
        "The training-data chain has stopped. Before it can be started again: rm data/selfplay/STOP",
        "Waiting for a quiet laptop. Busy now: rustc, stockfish",
        "START levels-1-hard-vs-medium",
    ];
    assert_eq!(log_lines(&run.out)[..4], expected, "{}", run.out);
    assert_eq!(project.read("tools/naps.txt"), "60\n".repeat(2 + 2));
    assert_eq!(matches_played(&project).len(), 4);
}

#[test]
fn it_does_not_wait_for_ever() {
    // The training data goes on and on. Somebody loses patience.
    let project = ready();
    project.write("tools/running.txt", CHAIN.as_bytes());
    let run = project.run_with(&[("MEANWHILE", "touch results/levels.STOP")], "run-levels.sh", &[], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let expected = [
        "The training-data chain is running: asking it to stop after its current batch.",
        "results/levels.STOP is there, so this ends here. To carry on, run the same command again.",
    ];
    assert_eq!(log_lines(&run.out), expected);

    // Nobody is there. The limit is eight hours, and here it is two minutes.
    change(&project, "scripts/run-levels.sh", "LONGEST_WAIT=$((8 * 60 * 60))", "LONGEST_WAIT=120");
    project.write("tools/naps.txt", b"");
    expect_stop(&project, 1, "The training-data chain did not stop within eight hours. Not starting.");
    assert_eq!(project.read("tools/naps.txt"), "60\n60\n");
    // The same if the laptop is never quiet.
    project.write("tools/running.txt", b"");
    project.write_program("tools/bin/ps", b"#!/bin/bash\necho ' 88.0 stockfish'\n");
    project.write("tools/naps.txt", b"");
    expect_stop(&project, 1, "The laptop has been busy for eight hours, now with: stockfish. ");
    assert_eq!(project.read("tools/naps.txt"), "60\n60\n");
    assert_eq!(matches_played(&project), [""; 0]);
}

#[test]
fn it_does_not_go_on_with_a_report_that_makes_no_sense() {
    // Stand-ins for the report script: one that does not get enough of the same match,
    // one that finds something wrong with it, and one that says something else.
    let again = WANTS_IT_AGAIN;
    for (report, reason, matches) in [
        (format!("{again}print('fine')"), "was played, but scripts/levels-report.py wants it again. Needs a look.", 1),
        (format!("{again}sys.exit('it is wrong')"), "it is wrong", 1),
        ("print('hello')".into(), "Cannot make sense of what scripts/levels-report.py says: hello", 0),
    ] {
        let project = ready();
        make_up_the_pairs(&project);
        project.write("scripts/levels-report.py", report.as_bytes());
        expect_stop(&project, 1, reason);
        assert_eq!(matches_played(&project).len(), matches, "{reason}");
    }
}

/// `scripts/build-release.sh level-1 tal-level` freezes the program that plays here.
#[test]
fn another_program_than_tal_can_be_frozen() {
    let project = Project::new();
    let cargo = "#!/bin/bash\nmkdir -p target/release\necho new >target/release/tal\n\
                 echo weakened >target/release/tal-level\nchmod +x target/release/*\n";
    project.write_program("tools/bin/cargo", cargo.as_bytes());
    let run = project.run("build-release.sh", &["level-1", "tal-level"], "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert_eq!(project.read("builds/tal-level-1"), "weakened\n");
    assert_eq!(project.read("builds/tal-level-1.commit").trim(), shell(&project, "git rev-parse HEAD"));

    let run = project.run("build-release.sh", &["level-2", "tal-levle"], "");
    assert_eq!(run.code, Some(1), "{}", run.out);
    assert!(run.out.contains("This project has no program called tal-levle."), "{}", run.out);
    assert!(!project.exists("builds/tal-level-2"));
}
