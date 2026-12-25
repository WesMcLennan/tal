//! Tests for `run-v03-steps.sh`, which plays the three v0.3 search steps and the
//! ladder after them, and for what the evening queue does with it. They are a part
//! of `match_chains.rs` and use its made-up project and referee.
//!
//! What they expect is written down from the plan (matches/README.md, "The plan
//! for the v0.3 search steps"), not from the script.

use super::*;

/// The new frozen program that the plan names, and the techniques that only this
/// one has.
const NEW_BUILD: &str = "builds/tal-v0.3-dev";
const NEW_SWITCHES: [&str; 3] = ["UseHopelessMoves", "UseBetterHistory", "UseBetterClock"];

/// The three steps in the plan's order of play.
const NEW_STEPS: [Step; 3] = [
    Step { name: "hopeless", id: "v0.3-step1-hopeless", switch: "UseHopelessMoves", seed: "311" },
    Step { name: "history", id: "v0.3-step2-history", switch: "UseBetterHistory", seed: "312" },
    Step { name: "clock", id: "v0.3-step3-clock", switch: "UseBetterClock", seed: "313" },
];
const NEW_PARTS: [&str; 4] = ["hopeless", "history", "clock", "ladder"];

/// What is on for both sides in step 1 if the join, step 3 and step 5 of the older
/// plan have passed.
const OLDER_ONES: [&str; 4] = ["UseNullMove", "UseLateMoveReductions", "UseReverseFutility", "UseSee"];

/// The settings of step 1 by the plan in that case.
const HOPELESS_SETTINGS: &str = r#"
MATCH_ID=v0.3-step1-hopeless
ENGINE1_NAME=Tal-net-with-hopeless
ENGINE1_CMD=builds/tal-v0.3-dev
ENGINE1_OPTIONS="option.Hash=32 option.EvalFile=nets/tal-r1-a1.talnet option.UseNullMove=true option.UseLateMoveReductions=true option.UseReverseFutility=true option.UseAspiration=false option.UseSee=true option.UseHopelessMoves=true option.UseBetterHistory=false option.UseBetterClock=false"
ENGINE2_NAME=Tal-net-without-hopeless
ENGINE2_CMD=builds/tal-v0.3-dev
ENGINE2_OPTIONS="option.Hash=32 option.EvalFile=nets/tal-r1-a1.talnet option.UseNullMove=true option.UseLateMoveReductions=true option.UseReverseFutility=true option.UseAspiration=false option.UseSee=true option.UseHopelessMoves=false option.UseBetterHistory=false option.UseBetterClock=false"
TC=8+0.08
ROUNDS=2000
CONCURRENCY=2
SEED=311
BOOK=openings/8moves_v3.pgn
SPRT="elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic"
"#;

/// What `bench` says without a network, in every program that searches as the plan
/// wants it. And a made-up answer for a bench with the network.
const PLAIN: &str = "total 236965677 nodes";
const WITH_NETWORK: &str = "total 2839889 nodes";

/// Stands in for a frozen program. It is Tal, except that its `bench`, which would
/// take half a minute, says the first of these two when it is asked for nothing
/// else, and otherwise the second. It writes down what it was asked.
fn frozen(name: &str, plain: &str, with_network: &str) -> String {
    format!(
        "#!/bin/bash\n# {name}\nif [ \"${{!#}}\" = bench ]; then\n\
         printf '%s\\n' \"$0\" \"$@\" >>tools/benches.txt\n\
         if [ $# -gt 1 ]; then echo '{with_network}'; else echo '{plain}'; fi\nexit\nfi\n\
         exec builds/tal \"$@\"\n"
    )
}

/// Fills in the fingerprint of the new program in the one place where it stands.
/// Until the program is frozen, it is empty.
pub fn fill_in_the_fingerprint(project: &Project, sha256: &str) {
    let file = "scripts/net-common.sh";
    let text = project.read(file);
    let places: Vec<&str> = text.lines().filter(|line| line.starts_with("V03_BUILD_SHA=")).collect();
    assert_eq!(places.len(), 1, "{places:?}");
    project.write(file, text.replace(places[0], &format!("V03_BUILD_SHA=\"{sha256}\"")).as_bytes());
}

/// The real matches/README.md, in which the plan has its date. Somebody fills that in
/// before the first game.
fn dated_plan() -> String {
    let text = fs::read_to_string(in_real_project("matches/README.md")).unwrap();
    text.replace("<date and time of the commit>", "24 December 2026, 21:00")
}

/// Saves the plan with its date, and the scripts as they are, in git.
fn fix_the_rules(project: &Project) {
    project.write("matches/README.md", dated_plan().as_bytes());
    shell(project, "git add scripts matches/README.md; git diff --cached --quiet || git commit -q -m 'the rules'");
}

/// Does what has to be done before the first game: puts this program where the new
/// frozen one belongs, fills in its fingerprint and the date of the plan, and saves
/// both in git.
fn freeze(project: &Project, program: &str) {
    project.write_program(NEW_BUILD, program.as_bytes());
    fill_in_the_fingerprint(project, &fingerprint(&project.root.join(NEW_BUILD)));
    fix_the_rules(project);
}

/// Adds the new program to a project, and stand-ins with a quick `bench` for both.
fn add_the_new_program(project: &Project) {
    project.write_program(PLANNED_BUILD, frozen("the older program", PLAIN, WITH_NETWORK).as_bytes());
    stands_in_for(project, PLANNED_BUILD, PLANNED_BUILD_SHA256);
    freeze(project, &frozen("the new program", PLAIN, WITH_NETWORK));
}

/// Writes down how a test of the older plan ended, without playing it. That is
/// quicker, and `run-v03-steps.sh` reads nothing else about these tests. (The test
/// of the whole evening plays them.)
fn write_result(project: &Project, id: &str, end: End) {
    let (verdict, games, crashes, agrees) = match end {
        End::Fail => ("FAIL", 300, "", true),
        End::NoDecision => ("NO DECISION", 4000, "", true),
        End::TooEarly => ("NO DECISION", 300, "", true),
        End::Crash | End::IllegalMove => ("PASS", 300, "{\"kind\": \"crash or disconnect\", \"engine\": \"Tal\"}", true),
        End::WrongCount => ("PASS", 300, "", false),
        End::Pass | End::LossOnTime => ("PASS", 300, "", true),
    };
    let summary = format!(
        "{{\"sprt\": {{\"verdict\": \"{verdict}\"}}, \"games_played\": {games}, \"games_expected\": 4000, \
         \"problems\": [{crashes}], \"matches_referee_count\": {agrees}}}"
    );
    project.write(&format!("results/{id}/summary.json"), summary.as_bytes());
    project.write(&format!("results/{id}/DONE"), b"");
}

/// A project with the new program, in which the join has passed, and steps 3 and 5
/// of the older plan have ended in this way.
fn after_the_older_steps(rfp: End, see: End) -> Project {
    let project = ready_for_the_steps();
    add_the_new_program(&project);
    write_result(&project, JOIN, End::Pass);
    write_result(&project, STEPS[0].id, rfp);
    write_result(&project, STEPS[1].id, see);
    project
}

/// Asks for these parts. The script has to end with this code. Returns the log.
fn play_new(project: &Project, parts: &[&str], code: i32) -> String {
    let run = project.run("run-v03-steps.sh", parts, AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(code), ""), "{parts:?}: {}", run.out);
    run.out
}

/// The same, and checks that no game is played, that nothing is written, and that
/// the log says why.
fn expect_nothing_new(project: &Project, parts: &[&str], complaint: &str) {
    let state = || (matches_played(project), files_in(project, "matches"), files_in(project, "results"));
    let before = state();
    let log = play_new(project, parts, 1);
    assert!(log.contains(complaint), "{parts:?}, {complaint}: {log}");
    assert!(state() == before, "{parts:?}, {complaint}: it played or wrote something all the same. {log}");
}

/// The matches of this plan that have been played so far.
fn new_matches(project: &Project) -> Vec<String> {
    matches_played(project).into_iter().filter(|id| id.starts_with("v0.3")).collect()
}

/// The options that the plan gives Tal in these matches: all eight switches by
/// their names.
fn eight_options(network: &str, on: &[&str]) -> String {
    let newer = NEW_SWITCHES.map(|switch| format!(" option.{switch}={}", on.contains(&switch)));
    options_with(network, on) + &newer.concat()
}

/// The settings of a step by the plan, with this network and these switches on for
/// both sides.
fn new_step_settings(step: &Step, network: &str, on: &[&str]) -> BTreeMap<String, String> {
    with(
        step_settings(step, on),
        &[
            ("ENGINE1_CMD", NEW_BUILD),
            ("ENGINE1_OPTIONS", &eight_options(network, &[on, &[step.switch]].concat())),
            ("ENGINE2_CMD", NEW_BUILD),
            ("ENGINE2_OPTIONS", &eight_options(network, on)),
        ],
    )
}

/// The match of the next candidate's ladder at this level.
fn next_match(level: u32) -> String {
    format!("v0.3c-vs-sf19-elo{level}-fast")
}

/// Its settings by the plan: those of the last candidate's ladder, but for the
/// player.
fn next_ladder_settings(level: u32, network: &str, on: &[&str]) -> BTreeMap<String, String> {
    with(
        ladder_settings(level, &JOINED),
        &[
            ("MATCH_ID", &next_match(level)),
            ("ENGINE1_NAME", "Tal-v0.3-candidate"),
            ("ENGINE1_CMD", NEW_BUILD),
            ("ENGINE1_OPTIONS", &eight_options(network, on)),
        ],
    )
}

/// The last comment of a game that this side lost on time, in the words of the
/// real referee. It had `left` milliseconds when it began the move, and the move
/// came 41 milliseconds too late.
fn late_move(side: &str, left: u32) -> String {
    let used = left + 41;
    format!("{{0.00/11 {}.{:03}s, tl=-0.041s, n=10553, {side} loses on time (41ms overrun)}}", used / 1000, used % 1000)
}

/// Makes an engine (1 or 2) run out of time in a made-up match, in one of the games
/// that it lost for each of these numbers: how many milliseconds it had left when
/// it began the move that came too late.
fn run_out_of_time(project: &Project, id: &str, engine: usize, left: &[u32]) {
    lose_by(project, id, engine, "out of time", left.len());
    let file = format!("tools/{id}.pgn");
    let (mut text, mut left) = (String::new(), left.iter());
    for game in project.read(&file).split("[Event ").skip(1) {
        let mut game = format!("[Event {game}");
        if game.contains("\"out of time\"") {
            let left = *left.next().unwrap();
            let moves = if game.contains("[Result \"0-1\"]") {
                format!("1. e4 {{book}} e5 {{book}} 2. Nf3 {}", late_move("White", left))
            } else {
                format!("1. e4 {{book}} e5 {{book}} 2. Nf3 {{+0.10/9 0.200s, tl=5.000s, n=1000}} Nc6 {}", late_move("Black", left))
            };
            game = game.replace("\"out of time\"", "\"time forfeit\"").replace("1. e4 {book}", &moves);
        }
        text += &game;
    }
    project.write(&file, text.as_bytes());
}

/// Gives the engines a speed in the made-up games of a match: engine 1 and engine 2,
/// in thousands of positions a second, for one block of 20 games after the other.
fn play_at_speeds(project: &Project, id: &str, blocks: &[[u32; 2]]) {
    let file = format!("tools/{id}.pgn");
    let mut text = String::new();
    for (number, game) in project.read(&file).split("[Event ").skip(1).enumerate() {
        let [new, old] = blocks[number / 20];
        let (white, black) = if number % 2 == 0 { (new, old) } else { (old, new) };
        let work = |speed: u32| format!("{{+0.10/9 0.200s, tl=5.000s, n={}}}", 200 * speed);
        let moves = format!("1. e4 {{book}} e5 {{book}} 2. Nf3 {} Nc6 {}", work(white), work(black));
        text += &format!("[Event {}", game.replace("1. e4 {book}", &moves));
    }
    project.write(&file, text.as_bytes());
}

/// Plays a step that is cut off once and then carries on.
fn play_with_an_interruption(project: &Project, part: &str) -> String {
    let run = project.run("run-v03-steps.sh", &[part], "exit 3");
    assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{part}: {}", run.out);
    play_new(project, &[part], 0)
}

/// Writes down what somebody has decided about a match, and saves it in git.
fn decide(project: &Project, id: &str, decision: &str, repeated: &str) {
    let text = format!("match: {id}\ndecision: {decision}\ndate: 27 December 2026\nreason: We looked at it.\n{repeated}");
    write_decision(project, id, &text);
}

fn write_decision(project: &Project, id: &str, text: &str) {
    let file = format!("results/{id}/decision.txt");
    project.write(&file, text.as_bytes());
    shell(project, &format!("git add {file} && git commit -q -m 'A decision about {id}'"));
}

/// How the log quotes such a decision.
fn decided(id: &str, decision: &str) -> String {
    format!("DECIDED after a look at {id} (results/{id}/decision.txt): {decision}. 27 December 2026. Reason: We looked at it.")
}

/// What the log says about step 4 of the older plan before it plays anything.
fn aspiration_is(says: &str, state: &str) -> String {
    format!("Step 4 of the older plan (aspiration windows) says: {says}. So that technique is {state}.")
}

#[test]
fn step_1_is_played_as_the_plan_says() {
    let project = after_the_older_steps(End::Pass, End::Pass);
    make_up_test(&project, NEW_STEPS[0].id, End::Pass);
    let log = play_new(&project, &["hopeless"], 0);
    let expected = [
        &aspiration_is("NOT PLAYED", "off here"),
        "step 0: comparing the new program with the older one, without games. This takes a minute or two.",
        "step 0 finished: both programs look at the same positions (236965677 without a network, 2839889 with \
         nets/tal-r1-a1.talnet and UseNullMove UseLateMoveReductions UseReverseFutility UseSee). See results/v0.3-step0-bench.txt",
        &format!("step 1 (hopeless) finished: PASS after 300 of at most 4000 games, {CLEAN}"),
        "step 1 (hopeless): speed of the side without the new technique: the saved games do not say",
        "step 1 (hopeless) is accepted: on for both sides from here on. (One of three tests in this plan. Each has a 5% \
         chance of passing a technique that does nothing.)",
        "run-v03-steps.sh finished: hopeless",
    ];
    assert_eq!(without_times(&log), expected);

    // The settings are the plan's, name exactly what plays, and were in git before
    // the first game.
    let id = NEW_STEPS[0].id;
    let text = project.read(&format!("matches/{id}.conf"));
    assert_eq!(settings_in(&text), settings_in(HOPELESS_SETTINGS), "{text}");
    let sha256 = fingerprint(&project.root.join(NEW_BUILD));
    assert!(text.contains(&sha256) && text.contains(PLANNED_NETWORK_SHA256), "{text}");
    expect_saved_before_the_match(&project, id);
    let versions = project.read(&format!("results/{id}/versions.txt"));
    assert_eq!(versions.matches(&format!("  sha256:     {sha256}\n")).count(), 2, "{versions}");
    assert_eq!(versions.matches(&format!("{PLANNED_NETWORK} sha256 {PLANNED_NETWORK_SHA256}")).count(), 2, "{versions}");
}

/// Step 0 of the plan: with the new techniques off, the new program has to search
/// exactly like the older one.
#[test]
fn nothing_is_played_unless_both_programs_search_alike() {
    let ready = after_the_older_steps(End::Fail, End::Pass);
    make_up_test(&ready, NEW_STEPS[0].id, End::Pass);
    make_up_test(&ready, NEW_STEPS[1].id, End::Pass);
    let failed = "Nothing is played until the cause is found.";
    for (plain, with_network, complaint) in [
        ("total 236965678 nodes", WITH_NETWORK, "bench must give 236965677. builds/tal-p2r1 gave 236965677, builds/tal-v0.3-dev gave 236965678."),
        (PLAIN, "total 2839890 nodes", "builds/tal-p2r1 gave 2839889 and builds/tal-v0.3-dev gave 2839890. They must be equal."),
        (PLAIN, "tal: ERROR: cannot use the network", "builds/tal-p2r1 gave 2839889 and builds/tal-v0.3-dev gave no answer."),
    ] {
        let project = ready.copy();
        freeze(&project, &frozen("the new program", plain, with_network));
        for _ in 0..2 {
            let log = play_new(&project, &["hopeless"], 1);
            assert!(log.contains("Step 0 failed: ") && log.contains(complaint) && log.contains(failed), "{complaint}: {log}");
        }
        // Somebody can find that out before he starts the evening queue.
        expect_nothing_new(&project, &["check"], complaint);
        assert_eq!(new_matches(&project), [""; 0]);
        assert!(!project.exists("matches/v0.3-step1-hopeless.conf"));
        expect_nothing_new(&project, &["history"], "If step 1 has not been played yet, play it first");
    }
    // Both give the same number, but not that of v0.1.0. Or neither says anything.
    for plain in ["total 236965670 nodes", "nothing"] {
        let project = ready.copy();
        project.write_program(PLANNED_BUILD, frozen("the older program", plain, WITH_NETWORK).as_bytes());
        stands_in_for(&project, PLANNED_BUILD, PLANNED_BUILD_SHA256);
        freeze(&project, &frozen("the new program", plain, WITH_NETWORK));
        let log = play_new(&project, &["hopeless"], 1);
        assert!(log.contains("Step 0 failed: without a network, bench must give 236965677."), "{plain}: {log}");
        assert_eq!(new_matches(&project), [""; 0]);
    }
    // The older program is another one, even if it gives the right numbers.
    let project = ready.copy();
    project.write_program(PLANNED_BUILD, frozen("another older program", PLAIN, WITH_NETWORK).as_bytes());
    expect_nothing_new(&project, &["hopeless"], "builds/tal-p2r1 is not the frozen program that the plan names");

    // Both programs are asked the same: once with nothing else, and once with the
    // kept network and what has passed (here not step 3).
    let project = ready;
    let run = project.run("run-v03-steps.sh", &["hopeless"], "exit 3");
    assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{}", run.out);
    let with_network = "setoption name EvalFile value nets/tal-r1-a1.talnet\nsetoption name UseNullMove value true\n\
                        setoption name UseLateMoveReductions value true\nsetoption name UseReverseFutility value false\n\
                        setoption name UseAspiration value false\nsetoption name UseSee value true\nbench\n";
    let asked = format!("{PLANNED_BUILD}\nbench\n{NEW_BUILD}\nbench\n{PLANNED_BUILD}\n{with_network}{NEW_BUILD}\n{with_network}");
    assert_eq!(project.read("tools/benches.txt"), asked);
    let record = project.read("results/v0.3-step0-bench.txt");
    let new = fingerprint(&project.root.join(NEW_BUILD));
    for part in [PLANNED_BUILD_SHA256, PLANNED_NETWORK_SHA256, &new, "236965677       236965677\n", "2839889         2839889\n"] {
        assert!(record.contains(part), "{part}: {record}");
    }
    // This is asked before the first game, and not again when the match goes on or
    // when the next step begins.
    play_new(&project, &["hopeless", "history"], 0);
    assert_eq!(project.read("tools/benches.txt"), asked);
    assert_eq!(new_matches(&project), [NEW_STEPS[0].id, NEW_STEPS[0].id, NEW_STEPS[1].id]);
}

#[test]
fn nothing_is_played_without_the_program_that_the_plan_names() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    let too_old = "[ \"$1\" != uci ] || { builds/tal uci | grep -v UseBetterClock; exit; }";
    let too_old = frozen("too old", PLAIN, WITH_NETWORK).replace("# too old\n", &format!("{too_old}\n"));
    type Change<'a> = &'a dyn Fn(&Project);
    let cases: [(Change, &str); 5] = [
        // This is how it is until somebody has frozen the program.
        (&|project| fill_in_the_fingerprint(project, ""), "the fingerprint (sha256) of the new frozen program is not filled in yet"),
        (&|project| fill_in_the_fingerprint(project, PLANNED_BUILD_SHA256), "is not the frozen program that the plan names"),
        (&|project| drop(shell(project, &format!("rm {NEW_BUILD}"))), "Frozen build not found: builds/tal-v0.3-dev"),
        (&|project| drop(shell(project, &format!("echo '# changed' >>{NEW_BUILD}"))), "is not the frozen program that the plan names"),
        (&|project| freeze(project, &too_old), "builds/tal-v0.3-dev has no option UseBetterClock."),
    ];
    for (number, (change, complaint)) in cases.into_iter().enumerate() {
        let project = ready.copy();
        change(&project);
        expect_nothing_new(&project, &["check"], complaint);
        for part in if number == 0 { &NEW_PARTS[..] } else { &NEW_PARTS[..1] } {
            expect_nothing_new(&project, &[part], complaint);
        }
    }

    // While another match is being played, nothing is started.
    ready.write_program("tools/bin/pgrep", b"#!/bin/bash\nexit 0\n");
    expect_nothing_new(&ready, &["hopeless"], "another match (fastchess) is already running");
    // Wrong words are not taken for anything else.
    for words in [&[][..], &["join"], &["hopeless", "hopless"]] {
        let run = ready.run("run-v03-steps.sh", words, AS_MADE_UP);
        assert_eq!((run.code, run.out.as_str()), (Some(2), ""), "{words:?}: {}", run.err);
        assert!(run.err.contains("usage: scripts/run-v03-steps.sh <part>"), "{words:?}: {}", run.err);
    }
    assert_eq!(new_matches(&ready), [""; 0]);
}

#[test]
fn the_check_says_everything_at_once_and_plays_nothing() {
    // Nothing has been played yet, and everything that somebody has to bring is
    // there. What is still to come is no fault.
    let project = ready_for_the_steps();
    add_the_new_program(&project);
    let state = || (matches_played(&project), files_in(&project, "matches"), files_in(&project, "results"));
    let before = state();
    let waits = "What these steps wait for: the join says NOT PLAYED, step 3 (rfp) NOT PLAYED, step 5 (see) NOT PLAYED. Step 4 (aspiration) \
                 may come later. It says NOT PLAYED, and the technique is on only after a PASS.";
    let kept = "The kept network as things stand: nets/tal-r1-a1.talnet.";
    let not_tried = "Step 0 was not tried. To try it before the first match: scripts/run-v03-steps.sh check";
    assert_eq!(without_times(&play_new(&project, &["quick-check"], 0)), [waits, kept, not_tried, "run-v03-steps.sh finished: quick-check"]);
    assert!(!project.exists("tools/benches.txt"), "the quick check is not quick");
    let step_0 = [
        "step 0: comparing the new program with the older one, without games. This takes a minute or two.",
        "step 0 finished: both programs look at the same positions (236965677 without a network, 2839889 with \
         nets/tal-r1-a1.talnet and none of the techniques).",
    ];
    let log = play_new(&project, &["check"], 0);
    assert_eq!(without_times(&log), [waits, kept, step_0[0], step_0[1], "run-v03-steps.sh finished: check"]);
    assert!(state() == before, "the check wrote or played something");

    // Attempt 2 has begun and has no verdict. That is still to come as well.
    project.write("results/net-a2-trial/match.conf", b"it has begun\n");
    let log = play_new(&project, &["check"], 0);
    assert!(log.contains("not known, because network attempt 2 has begun and has no final verdict yet"), "{log}");
    assert!(log.contains("Step 0 was not tried, because the kept network is not known."), "{log}");

    // All of this is missing, and one look at the log is enough to know it.
    let change = format!(
        "rm {NEW_BUILD} {PLANNED_BUILD} tools/fastchess; rm -r results/net-a2-trial; \
         echo '# another version' >>tools/bin/stockfish; echo >>{PLANNED_NETWORK}"
    );
    shell(&project, &change);
    fill_in_the_fingerprint(&project, "");
    let log = play_new(&project, &["check"], 1);
    for complaint in [
        "the fingerprint (sha256) of the new frozen program is not filled in yet",
        "Frozen build not found: builds/tal-v0.3-dev. To make it: scripts/build-release.sh v0.3-dev",
        "Frozen build not found: builds/tal-p2r1",
        "/tools/fastchess, the referee.",
        "tools/bin/stockfish is not the one that results/v0.1.0-vs-sf19-elo2000-fast was played with",
        "nets/tal-r1-a1.talnet is not the network of attempt 1",
        "Not everything is there. The lines above say what is missing.",
    ] {
        assert!(log.contains(complaint), "{complaint}: {log}");
    }
}

#[test]
fn without_the_older_steps_nothing_is_played() {
    // The join has not been played, or it did not pass.
    let project = ready_for_the_steps();
    add_the_new_program(&project);
    for part in NEW_PARTS {
        expect_nothing_new(&project, &[part], "The join has no result yet. Play it first: scripts/run-v02-net.sh join");
    }
    for (end, says, parts) in [
        (End::Fail, "FAIL", &NEW_PARTS[..]),
        (End::NoDecision, "NO DECISION", &["hopeless"]),
        (End::Crash, "HELD (crash or illegal move)", &["hopeless"]),
    ] {
        write_result(&project, JOIN, end);
        let complaint = format!("The join did not pass (it says: {says}). By the plan none of the v0.3 steps is played then.");
        for part in parts {
            expect_nothing_new(&project, &[part], &complaint);
        }
    }
    // Nobody knows yet whether it passed. That is something else.
    for (end, says) in [(End::WrongCount, "HELD (count of games disagrees)"), (End::TooEarly, "ENDED TOO EARLY")] {
        write_result(&project, JOIN, end);
        let complaint = format!("The join has no final result (it says: {says}). The v0.3 steps wait until somebody has looked at that match.");
        expect_nothing_new(&project, &["hopeless"], &complaint);
    }

    // Step 3 and step 5 come first. Both need an answer, but not a yes.
    write_result(&project, JOIN, End::Pass);
    let first = |number: u32, name: &str| format!("Step {number} of the older plan ({name}) comes before the v0.3 steps and has no result yet.");
    let look = |number: u32, name: &str| format!("Step {number} of the older plan ({name}) comes before the v0.3 steps, and it says: ");
    expect_nothing_new(&project, &["hopeless"], &first(3, "rfp"));
    for (rfp, see, complaint) in [
        (End::Fail, None, first(5, "see")),
        (End::WrongCount, None, look(3, "rfp") + "HELD (count of games disagrees). Until somebody has looked"),
        (End::Pass, Some(End::TooEarly), look(5, "see") + "ENDED TOO EARLY. Until somebody has looked"),
    ] {
        write_result(&project, STEPS[0].id, rfp);
        if let Some(end) = see {
            write_result(&project, STEPS[1].id, end);
        }
        expect_nothing_new(&project, &["hopeless"], &complaint);
    }
}

#[test]
fn all_three_steps_are_played_in_order_whatever_the_others_gave() {
    let [hopeless, history, _] = &NEW_STEPS;
    for (older, ends, on_later) in [
        ((End::Pass, End::Pass), [End::Pass, End::Pass, End::Pass], [&[hopeless.switch][..], &[hopeless.switch, history.switch]]),
        // A technique that has not passed stays off, whether it is an older one or a
        // new one. A pass with a crash or an illegal move is not a pass.
        ((End::NoDecision, End::Pass), [End::Fail, End::Pass, End::NoDecision], [&[], &[history.switch]]),
        ((End::Crash, End::Fail), [End::Crash, End::IllegalMove, End::Fail], [&[], &[]]),
    ] {
        let project = after_the_older_steps(older.0, older.1);
        for (step, end) in NEW_STEPS.iter().zip(ends) {
            make_up_test(&project, step.id, end);
        }
        let first = "matches/v0.3-step1-hopeless.conf must be in git, unchanged: it says which network plays. If step 1 has not been played yet, play it first";
        for part in ["history", "clock", "ladder"] {
            expect_nothing_new(&project, &[part], first);
        }
        play_new(&project, &["hopeless"], 0);
        let not_played = "Step 2 (history) comes before 'clock' in the plan and has no final result: v0.3-step2-history has not been played to the end.";
        expect_nothing_new(&project, &["clock"], not_played);
        play_new(&project, &["history"], 0);
        let not_played = "Step 3 (clock) comes before 'ladder' in the plan and has no final result: v0.3-step3-clock has not been played to the end.";
        expect_nothing_new(&project, &["ladder"], not_played);
        play_new(&project, &["clock"], 0);
        assert_eq!(new_matches(&project), NEW_STEPS.map(|step| step.id));

        let mut base = JOINED.to_vec();
        for (step, end) in STEPS.iter().zip([older.0, older.1]) {
            base.extend(matches!(end, End::Pass).then_some(step.switch));
        }
        for (step, new) in NEW_STEPS.iter().zip([&[][..], on_later[0], on_later[1]]) {
            let on = [&base[..], new].concat();
            assert_eq!(settings_of(&project, step.id), new_step_settings(step, PLANNED_NETWORK, &on), "{older:?}, {ends:?}");
            expect_saved_before_the_match(&project, step.id);
        }

        // Asked again for all of it, it plays nothing and changes nothing.
        let state = || (matches_played(&project), shell(&project, "git rev-parse HEAD"), files_in(&project, "results"));
        let before = state();
        play_new(&project, &["hopeless", "history", "clock"], 0);
        assert!(state() == before, "the second run changed something");
    }
}

#[test]
fn the_log_says_how_each_step_ended() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    let id = NEW_STEPS[0].id;
    let owed = "OWED: step 1b, because step 1 says: ";
    for (end, code, says, may_go_on, step_1b) in [
        (End::Pass, 0, "is accepted: on for both sides from here on.", true, false),
        // A loss on time is an ordinary loss in this step.
        (End::LossOnTime, 0, "is accepted: on for both sides from here on.", true, false),
        (End::Fail, 0, "is not accepted and stays off.", true, true),
        (End::NoDecision, 0, "is not accepted and stays off.", true, true),
        (End::Crash, 0, "is HELD, not accepted: there was a crash or an illegal move. It stays off. Needs a look.", true, false),
        // It was cut off once, and that explains a wrong count. Somebody has to look.
        (End::WrongCount, 0, "is HELD, neither accepted nor off. Somebody has to look at it.", false, false),
    ] {
        let project = ready.copy();
        make_up_test(&project, id, end);
        make_up_test(&project, NEW_STEPS[1].id, End::Fail);
        make_up_test(&project, NEW_STEPS[2].id, End::Fail);
        let log = if may_go_on { play_new(&project, &["hopeless"], code) } else { play_with_an_interruption(&project, "hopeless") };
        assert!(log.contains(&format!("step 1 (hopeless) {says}")) || log.contains(says), "{end:?}: {log}");
        // Step 1b needs a switch that does not exist yet. So it is only said that it
        // is owed, and once more after the last step.
        assert_eq!(log.contains(owed), step_1b, "{end:?}: {log}");
        if !may_go_on {
            let complaint = "Step 1 (hopeless) comes before 'history' in the plan and has no final result: v0.3-step1-hopeless says: ";
            expect_nothing_new(&project, &["history"], complaint);
        } else if matches!(end, End::Fail | End::LossOnTime) {
            let log = play_new(&project, &["history", "clock"], 0);
            assert_eq!(log.matches(owed).count(), usize::from(step_1b), "{end:?}: {log}");
        }
    }
}

#[test]
fn all_steps_have_the_network_that_is_kept_when_step_1_begins() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    for step in &NEW_STEPS {
        make_up_test(&ready, step.id, End::Pass);
    }
    make_up_level(&ready, 2200, 100, 0);
    make_up_score(&ready, &next_match(2200), 100, 0);
    play_parts(&ready, &["ladder"]);
    add_the_new_network(&ready);
    make_up_attempt_2(&ready, 2200);

    // Attempt 2 was not played, or its test did not keep its network.
    let network_of = |project: &Project, step: &Step| settings_of(project, step.id) == new_step_settings(step, NEW_NETWORK, &OLDER_ONES);
    for end in [None, Some(End::Fail), Some(End::NoDecision)] {
        let project = ready.copy();
        if let Some(end) = end {
            make_up_test(&project, "net-a2-sprt", end);
            play_attempt(&project, &["2"], 0);
        }
        play_new(&project, &["hopeless"], 0);
        assert_eq!(settings_of(&project, NEW_STEPS[0].id), new_step_settings(&NEW_STEPS[0], PLANNED_NETWORK, &OLDER_ONES), "{end:?}");
    }

    // It ended without a verdict: its trial was not clean, or its pass is held, or
    // its test had no result. Nothing has been shown for its network, so the one that
    // was kept before plays. The log says so.
    let run = ready.run("run-net-round2.sh", &["2"], "exit 3");
    assert_eq!(run.code, Some(4), "{}{}", run.out, run.err);
    for (end, verdict) in [
        (None, "STOPPED AFTER TRIAL"),
        (Some(End::Crash), "HELD"),
        (Some(End::WrongCount), "HELD"),
        (Some(End::TooEarly), "NO VERDICT"),
    ] {
        let project = ready.copy();
        match end {
            None => lose_by(&project, "net-a2-trial", 1, "abandoned", 1),
            Some(end) => make_up_test(&project, "net-a2-sprt", end),
        }
        play_attempt(&project, &["2"], 1);
        let log = play_new(&project, &["hopeless"], 0);
        let passed_over = format!(
            "These steps are played with nets/tal-r1-a1.talnet, the network that was kept before: network attempt 2 ended without \
             a verdict (results/net-a2-verdict.txt says: {verdict}). So nothing has been shown for its network."
        );
        assert!(without_times(&log).contains(&passed_over.as_str()), "{end:?}: {log}");
        assert_eq!(settings_of(&project, NEW_STEPS[0].id), new_step_settings(&NEW_STEPS[0], PLANNED_NETWORK, &OLDER_ONES), "{end:?}");
    }

    // It is under way, or its verdict cannot be read. Nobody knows which network is
    // kept, so step 1 waits.
    let waits = "Step 1 waits: network attempt 2 has begun and has no final verdict yet (results/net-a2-verdict.txt)";
    let project = ready.copy();
    expect_nothing_new(&project, &["hopeless"], waits);
    for text in ["", "KEPT", "The test said PASS.\n"] {
        project.write("results/net-a2-verdict.txt", text.as_bytes());
        expect_nothing_new(&project, &["hopeless"], waits);
    }

    // Its test kept it. Then it plays on both sides in all three steps, and in the
    // ladder.
    let project = ready.copy();
    play_attempt(&project, &["2"], 0);
    // But only the very file that was tested.
    let another = "Refusing to run: the network that attempt 2 tested must be in git, unchanged: nets/tal-r2-a2.talnet";
    project.write(NEW_NETWORK, &constant_network().to_bytes());
    expect_nothing_new(&project, &["hopeless"], another);
    project.commit("nets");
    expect_nothing_new(&project, &["hopeless"], another);
    project.write(NEW_NETWORK, &material_network().to_bytes());
    project.commit("nets");

    // A later attempt was kept as well. Its file may be called as it likes, because the
    // record of its test says which one it is.
    let third = "nets/tal-r3-a3.talnet";
    let later = project.copy();
    later.write(third, &material_network().to_bytes());
    later.commit("nets");
    later.write("results/net-a3-verdict.txt", b"KEPT: the test said PASS and was clean.\n");
    expect_nothing_new(&later, &["hopeless"], "results/net-a3-sprt/versions.txt does not say which network attempt 3 tested");
    let record = later.read("results/net-a2-sprt/versions.txt").replace(NEW_NETWORK, third);
    later.write("results/net-a3-sprt/versions.txt", record.as_bytes());
    play_new(&later, &["hopeless"], 0);
    assert_eq!(settings_of(&later, NEW_STEPS[0].id), new_step_settings(&NEW_STEPS[0], third, &OLDER_ONES));

    let log = play_new(&project, &NEW_PARTS, 0);
    assert!(network_of(&project, &NEW_STEPS[0]), "{log}");
    let all = [&OLDER_ONES[..], &NEW_SWITCHES].concat();
    for (step, on) in NEW_STEPS.iter().zip([4, 5, 6]) {
        assert_eq!(settings_of(&project, step.id), new_step_settings(step, NEW_NETWORK, &all[..on]));
        assert!(project.read(&format!("matches/{}.conf", step.id)).contains(MATERIAL_SHA256));
    }
    assert_eq!(settings_of(&project, "v0.3c-ladder-sf2200-fast"), next_ladder_settings(2200, NEW_NETWORK, &all));
    assert!(log.contains("The networks differ too, so a real difference is training and code change together."), "{log}");

    // Attempt 2 is kept after step 1 has begun. The network stays what it was.
    let project = ready;
    project.write("results/net-a2-verdict.txt", b"NO VERDICT: the test ended after 300 games.\n");
    let run = project.run("run-v03-steps.sh", &["hopeless"], "exit 3");
    assert_eq!(run.code, Some(4), "{}{}", run.out, run.err);
    play_attempt(&project, &["2"], 0);
    let log = play_new(&project, &["hopeless"], 0);
    // But only this very file. A changed one does not play in the later steps.
    let right = fs::read(project.root.join(PLANNED_NETWORK)).unwrap();
    let another = "Refusing to run: the network that matches/v0.3-step1-hopeless.conf names must be in git, unchanged: nets/tal-r1-a1.talnet";
    project.write(PLANNED_NETWORK, b"another network\n");
    for _ in 0..2 {
        expect_nothing_new(&project, &["history"], another);
        shell(&project, "git add nets; git diff --cached --quiet || git commit -q -m 'another network'");
    }
    project.write(PLANNED_NETWORK, &right);
    project.commit("nets");
    let log = log + &play_new(&project, &NEW_PARTS[1..], 0);
    for (step, on) in NEW_STEPS.iter().zip([4, 5, 6]) {
        assert_eq!(settings_of(&project, step.id), new_step_settings(step, PLANNED_NETWORK, &all[..on]));
    }
    assert_eq!(settings_of(&project, "v0.3c-ladder-sf2200-fast"), next_ladder_settings(2200, PLANNED_NETWORK, &all));
    assert!(log.contains("The network is the same, so a real difference is a code change."), "{log}");
}

/// Step 4 of the older plan may be played before these steps or after them.
#[test]
fn aspiration_windows_are_on_as_soon_as_they_have_passed() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    for step in &NEW_STEPS {
        make_up_test(&ready, step.id, End::Pass);
    }
    let with_aspiration = [&OLDER_ONES[..], &["UseAspiration"]].concat();

    // Before.
    for (end, on, says) in [
        (End::Pass, &with_aspiration[..], aspiration_is("PASS", "on here")),
        (End::Fail, &OLDER_ONES, aspiration_is("FAIL", "off here")),
        // Nobody knows yet whether this one has passed. Then it is off, and the log
        // says so.
        (End::WrongCount, &OLDER_ONES, aspiration_is("HELD (count of games disagrees)", "off here")),
    ] {
        let project = ready.copy();
        write_result(&project, STEPS[2].id, end);
        let log = play_new(&project, &["hopeless"], 0);
        assert_eq!(without_times(&log)[0], says, "{log}");
        assert_eq!(settings_of(&project, NEW_STEPS[0].id), new_step_settings(&NEW_STEPS[0], PLANNED_NETWORK, on), "{end:?}");
        assert_eq!(project.read("tools/benches.txt").matches("UseAspiration value true").count(), if on.len() == 5 { 2 } else { 0 });
    }

    // They pass while step 1 is cut short. Its settings are on record, so they stay
    // as they are, and the match goes on with them. The next step has them on.
    let project = ready;
    let run = project.run("run-v03-steps.sh", &["hopeless"], "exit 3");
    assert_eq!(run.code, Some(4), "{}{}", run.out, run.err);
    write_result(&project, STEPS[2].id, End::Pass);
    let log = play_new(&project, &["hopeless", "history"], 0);
    let too_late = aspiration_is("PASS", "off here all the same, because the settings of this match were written before that");
    assert_eq!(without_times(&log)[0], too_late, "{log}");
    assert_eq!(settings_of(&project, NEW_STEPS[0].id), new_step_settings(&NEW_STEPS[0], PLANNED_NETWORK, &OLDER_ONES));
    let on = [&with_aspiration[..], &["UseHopelessMoves"]].concat();
    assert_eq!(settings_of(&project, NEW_STEPS[1].id), new_step_settings(&NEW_STEPS[1], PLANNED_NETWORK, &on));

    // Settings that have them on although they have not passed are not the plan's.
    let project = after_the_older_steps(End::Pass, End::Pass);
    let conf = "matches/v0.3-step1-hopeless.conf";
    let run = project.run("run-v03-steps.sh", &["hopeless"], "exit 3");
    assert_eq!(run.code, Some(4), "{}{}", run.out, run.err);
    fs::remove_dir_all(project.root.join("results/v0.3-step1-hopeless")).unwrap();
    project.write(conf, project.read(conf).replace("UseAspiration=false", "UseAspiration=true").as_bytes());
    project.commit("matches");
    let log = play_new(&project, &["hopeless"], 1);
    assert!(log.contains(&format!("{conf} is there already and does not say what the plan would play now")), "{log}");
}

/// The side without the new technique (engine 2) is the same program as before. If
/// it loses more than 4 games on time or by a crash, the laptop was disturbed.
#[test]
fn a_disturbed_step_is_played_once_more_and_the_replay_counts() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    let id = NEW_STEPS[0].id;
    let replay = &format!("{id}-replay");
    make_up_test(&ready, NEW_STEPS[1].id, End::Fail);
    // The first match says yes and the replay says no, and the other way round.
    for (first, second, first_says, on) in [
        (End::Pass, End::Fail, "PASS", &OLDER_ONES[..]),
        (End::Fail, End::Pass, "FAIL", &[&OLDER_ONES[..], &["UseHopelessMoves"]].concat()),
    ] {
        let project = ready.copy();
        make_up_test(&project, id, first);
        lose_by(&project, id, 2, "time forfeit", 5);
        make_up_test(&project, replay, second);
        let log = play_new(&project, &["hopeless", "history"], 0);
        assert_eq!(new_matches(&project), [id, replay, NEW_STEPS[1].id]);
        let why = "The side without the new technique lost 5 games on time and 0 by a crash (more than 4 in all)";
        let disturbed = format!(
            "DISTURBED: {id}, which says {first_says} after 300 of at most 4000 games, crashes or illegal moves: 0, losses on time: 5 \
             (5 by Tal-net-without-hopeless), count agrees with referee: True. {why}. By the plan it decides nothing. The match is \
             played once more, with the same settings and seed, as {replay}. That one counts, whatever its result."
        );
        assert!(without_times(&log).contains(&disturbed.as_str()), "{log}");
        // Only the replay's result is given as the step's.
        let accepted = matches!(second, End::Pass);
        assert_eq!(log.contains("step 1 (hopeless) is accepted"), accepted, "{log}");
        assert_eq!(log.matches("step 1 (hopeless) finished: ").count(), 1, "{log}");
        assert_eq!(log.contains("OWED: step 1b"), !accepted, "{log}");
        assert_eq!(settings_of(&project, NEW_STEPS[1].id), new_step_settings(&NEW_STEPS[1], PLANNED_NETWORK, on));

        // The replay is the same match, but for its name, and says what it is.
        let changes = [("MATCH_ID", replay.as_str())];
        assert_eq!(settings_of(&project, replay), with(settings_in(HOPELESS_SETTINGS), &changes));
        let text = project.read(&format!("matches/{replay}.conf"));
        let header = format!(
            "# REPLAY of {id} (matches/{id}.conf).\n\
             # Same engines, options, time, seed and openings. Only the name differs.\n\
             # Why: that match was disturbed. {why}.\n"
        );
        assert!(text.starts_with(&header) && text.contains("\"The plan for the v0.3 search steps\""), "{text}");
        expect_saved_before_the_match(&project, replay);

        // Asked again, it plays nothing and says the same, but for step 0, which is
        // over.
        let again = play_new(&project, &["hopeless", "history"], 0);
        let before: Vec<&str> = without_times(&log).into_iter().filter(|line| !line.starts_with("step 0")).collect();
        assert_eq!(without_times(&again), before);
        assert_eq!(new_matches(&project).len(), 3);
    }
}

#[test]
fn only_the_side_without_the_new_technique_makes_a_step_disturbed() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    let id = NEW_STEPS[0].id;
    let (new, old) = (1, 2);
    for (problems, disturbed, says) in [
        (&[(old, "time forfeit", 4)][..], false, "PASS"),
        (&[(old, "time forfeit", 5)], true, ""),
        // On time and by a crash are counted together.
        (&[(old, "time forfeit", 3), (old, "abandoned", 2)], true, ""),
        // This is no sign of a disturbed laptop, but no clean pass either.
        (&[(old, "time forfeit", 3), (old, "abandoned", 1)], false, "HELD (crash or illegal move)"),
        (&[(old, "illegal move", 5)], false, "HELD (crash or illegal move)"),
        // What the side with the new technique does wrong may be its fault.
        (&[(new, "time forfeit", 30)], false, "PASS"),
        (&[(new, "abandoned", 9)], false, "HELD (crash or illegal move)"),
    ] {
        let project = ready.copy();
        make_up_test(&project, id, End::Pass);
        for (engine, ending, count) in problems {
            lose_by(&project, id, *engine, ending, *count);
        }
        make_up_test(&project, &format!("{id}-replay"), End::NoDecision);
        let log = play_new(&project, &["hopeless"], 0);
        assert_eq!(log.contains("DISTURBED: "), disturbed, "{problems:?}: {log}");
        assert_eq!(new_matches(&project).len(), 1 + usize::from(disturbed), "{problems:?}: {log}");
        let says = if disturbed { "NO DECISION" } else { says };
        assert!(log.contains(&format!("step 1 (hopeless) finished: {says} after ")), "{problems:?}: {log}");
    }

    // A replay that is disturbed too: everything after it waits.
    let project = ready;
    let replay = &format!("{id}-replay");
    make_up_test(&project, id, End::Pass);
    lose_by(&project, id, old, "abandoned", 5);
    make_up_test(&project, replay, End::Pass);
    lose_by(&project, replay, old, "time forfeit", 6);
    let both = format!(
        "{id} decides nothing (DISTURBED), and neither does its replay (DISTURBED. The side without the new technique lost 6 games on \
         time and 0 by a crash (more than 4 in all)). The cause has to be found."
    );
    for _ in 0..2 {
        let log = play_new(&project, &["hopeless"], 1);
        assert!(without_times(&log).last().unwrap().starts_with(&format!("Stopping: {both} Somebody has to look at it.")), "{log}");
        assert_eq!(new_matches(&project), [id, replay]);
    }
    expect_nothing_new(&project, &["history"], &format!("Step 1 (hopeless) comes before 'history' in the plan and has no final result: {both}"));

    // And one that was cut short is not an answer yet.
    fs::remove_file(project.root.join(format!("results/{replay}/DONE"))).unwrap();
    expect_nothing_new(&project, &["history"], &format!("{id} decides nothing (DISTURBED), and {replay} has not been played to the end."));
}

/// The other sign of a disturbed laptop: the side without the new technique was more
/// than 20% slower than in its fastest 20 games, in more than one in ten of the blocks
/// of 20 games. The 300 games here are 15 blocks.
#[test]
fn a_step_is_disturbed_if_the_side_without_the_new_technique_was_slow() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    let (id, replay) = (NEW_STEPS[0].id, &format!("{}-replay", NEW_STEPS[0].id));
    let blocks = |slow: usize, speeds: [u32; 2]| -> Vec<[u32; 2]> { (0..15).map(|number| if number < slow { speeds } else { [1000, 1000] }).collect() };
    for (speeds, disturbed, says) in [
        (blocks(0, [0, 0]), false, "its slowest block of 20 games was 0% slower than its fastest"),
        (blocks(1, [500, 500]), false, "its slowest block of 20 games was 50% slower than its fastest"),
        (blocks(14, [801, 801]), false, "its slowest block of 20 games was 20% slower than its fastest"),
        // If only the side with the new technique is slow, that is its own doing.
        (blocks(14, [300, 990]), false, "its slowest block of 20 games was 1% slower than its fastest"),
        (blocks(2, [1000, 799]), true, "in 2 of 15 blocks of 20 games it was more than 20% slower than in its fastest block"),
        (blocks(14, [500, 500]), true, "in 14 of 15 blocks of 20 games it was more than 20% slower than in its fastest block"),
    ] {
        let project = ready.copy();
        make_up_test(&project, id, End::Pass);
        play_at_speeds(&project, id, &speeds);
        make_up_test(&project, replay, End::NoDecision);
        let log = play_new(&project, &["hopeless"], 0);
        assert_eq!(new_matches(&project).len(), 1 + usize::from(disturbed), "{says}: {log}");
        if disturbed {
            let why = format!("The side without the new technique was slow: {says}. By the plan it decides nothing.");
            assert!(log.contains(&format!("DISTURBED: {id}, which says PASS")) && log.contains(&why), "{says}: {log}");
            assert!(log.contains("step 1 (hopeless) finished: NO DECISION after "), "{says}: {log}");
            assert!(project.read(&format!("matches/{replay}.conf")).contains(&format!("# Why: that match was disturbed. The side without the new technique was slow: {says}.\n")));
        } else {
            let speed = format!("step 1 (hopeless): speed of the side without the new technique: {says}");
            assert!(without_times(&log).contains(&speed.as_str()), "{says}: {log}");
            assert!(log.contains("step 1 (hopeless) finished: PASS after "), "{says}: {log}");
        }
    }
}

/// A match without a result is played once more from the start, with other openings: by
/// the plan 1000 is added to its seed.
#[test]
fn a_step_without_a_result_is_played_once_more_with_another_seed() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    let (id, replay) = (NEW_STEPS[0].id, &format!("{}-replay", NEW_STEPS[0].id));
    make_up_test(&ready, NEW_STEPS[1].id, End::Fail);
    let with_hopeless = [&OLDER_ONES[..], &["UseHopelessMoves"]].concat();
    let too_early = "It ended without a decision, but not all its games were played";
    for (first, second, first_says, why, on) in [
        (End::TooEarly, End::Pass, "ENDED TOO EARLY", too_early, &with_hopeless[..]),
        (End::TooEarly, End::Fail, "ENDED TOO EARLY", too_early, &OLDER_ONES),
        // This match was never cut off, so nothing explains the wrong count.
        (
            End::WrongCount,
            End::NoDecision,
            "HELD (count of games disagrees)",
            "It says PASS, but our count of the games does not agree with the referee's: the two counts of its games are 2 apart after \
             0 interruption(s), and the plan allows 4 for each",
            &OLDER_ONES,
        ),
    ] {
        let project = ready.copy();
        make_up_test(&project, id, first);
        make_up_test(&project, replay, second);
        let log = play_new(&project, &["hopeless", "history"], 0);
        assert_eq!(new_matches(&project), [id, replay, NEW_STEPS[1].id]);
        assert!(log.contains(&format!("NO RESULT: {id}, which says {first_says} after 300 of at most 4000 games, ")), "{log}");
        let once_more = format!(". {why}. By the plan it decides nothing. The match is played once more, with the same settings but seed 1311, as {replay}.");
        assert!(log.contains(&once_more), "{log}");
        assert_eq!(settings_of(&project, NEW_STEPS[1].id), new_step_settings(&NEW_STEPS[1], PLANNED_NETWORK, on), "{log}");

        let changes = [("MATCH_ID", replay.as_str()), ("SEED", "1311")];
        assert_eq!(settings_of(&project, replay), with(settings_in(HOPELESS_SETTINGS), &changes));
        let text = project.read(&format!("matches/{replay}.conf"));
        let header = format!(
            "# REPLAY of {id} (matches/{id}.conf).\n\
             # Same engines, options and time. The seed is another one, so the openings are others too.\n\
             # Why: that match has no result. {why}.\n"
        );
        assert!(text.starts_with(&header), "{text}");
        expect_saved_before_the_match(&project, replay);
        // Asked again, it plays nothing more.
        play_new(&project, &["hopeless", "history"], 0);
        assert_eq!(new_matches(&project).len(), 3);
    }

    // Neither has a result: everything after it waits. A third time is not planned.
    let project = ready.copy();
    make_up_test(&project, id, End::TooEarly);
    make_up_test(&project, replay, End::WrongCount);
    let neither = format!("{id} decides nothing (NO RESULT), and neither does its replay (NO RESULT. It says PASS, but our count of the games");
    for _ in 0..2 {
        let log = play_new(&project, &["hopeless"], 1);
        assert!(log.contains(&format!("Stopping: {neither}")), "{log}");
        assert_eq!(new_matches(&project), [id, replay]);
    }
    expect_nothing_new(&project, &["history"], &format!("has no final result: {neither}"));

    // A match that is spoiled can never have a result.
    let project = ready;
    make_up_test(&project, id, End::Pass);
    make_up_test(&project, replay, End::Fail);
    let run = project.run("run-v03-steps.sh", &["hopeless"], "exit 3");
    assert_eq!(run.code, Some(4), "{}{}", run.out, run.err);
    fs::remove_file(project.root.join(format!("results/{id}/network-1.talnet"))).unwrap();
    assert!(play_new(&project, &["hopeless"], 4).contains("This match is spoiled."));
    let log = play_new(&project, &["hopeless"], 0);
    let why = format!("This match is spoiled. results/{id}/network-1.talnet is gone, so some games may have been played without it");
    assert!(log.contains(&format!("NO RESULT: {id}. {why}. By the plan it decides nothing.")), "{log}");
    assert!(log.contains("step 1 (hopeless) finished: FAIL after 300"), "{log}");
    assert_eq!(settings_of(&project, replay)["SEED"], "1311");
}

/// A busy laptop explains a loss on time. It does not explain an illegal move, or a
/// crash of the side with the new technique.
#[test]
fn what_a_match_has_shown_is_not_forgotten_because_it_is_played_once_more() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    let (id, replay) = (NEW_STEPS[0].id, &format!("{}-replay", NEW_STEPS[0].id));
    make_up_test(&ready, NEW_STEPS[1].id, End::Fail);
    let (new, old) = (1, 2);
    let held = "step 1 (hopeless) passed on the evidence score but is HELD, not accepted: in the match before the replay there was an illegal \
                move, or the side with the new technique crashed.";
    for (first, problems, second, on) in [
        (End::Pass, &[(old, "time forfeit", 5), (new, "illegal move", 3)][..], End::Pass, false),
        (End::Pass, &[(old, "time forfeit", 5), (new, "abandoned", 2)], End::Pass, false),
        (End::Fail, &[(old, "abandoned", 5), (old, "illegal move", 1)], End::Pass, false),
        (End::TooEarly, &[(new, "abandoned", 1)], End::Pass, false),
        // This is what a busy laptop does.
        (End::Pass, &[(old, "time forfeit", 5), (old, "abandoned", 1), (new, "time forfeit", 2)], End::Pass, true),
    ] {
        let project = ready.copy();
        make_up_test(&project, id, first);
        for (engine, ending, count) in problems {
            lose_by(&project, id, *engine, ending, *count);
        }
        make_up_test(&project, replay, second);
        let log = play_new(&project, &["hopeless", "history"], 0);
        assert_eq!(new_matches(&project), [id, replay, NEW_STEPS[1].id], "{problems:?}");
        assert_eq!(log.contains(held), !on, "{problems:?}: {log}");
        assert_eq!(log.contains("step 1 (hopeless) is accepted"), on, "{problems:?}: {log}");
        let on = if on { &[&OLDER_ONES[..], &["UseHopelessMoves"]].concat()[..] } else { &OLDER_ONES };
        assert_eq!(settings_of(&project, NEW_STEPS[1].id), new_step_settings(&NEW_STEPS[1], PLANNED_NETWORK, on), "{problems:?}");
    }

    // In step 3 the clock can run down. In a disturbed match that proves nothing, but
    // the log names it. In one that was not disturbed it is what the plan calls faulty.
    let id = NEW_STEPS[2].id;
    make_up_test(&ready, NEW_STEPS[0].id, End::Fail);
    play_new(&ready, &["hopeless", "history"], 0);
    make_up_test(&ready, &format!("{id}-replay"), End::Pass);
    for (first, lost_by_the_old_side, says) in [
        (End::Pass, 5, "step 3 (clock) is accepted: on for both sides from here on."),
        (End::TooEarly, 0, "step 3 (clock) passed on the evidence score but is HELD for good: with less than 0.22 seconds left,"),
    ] {
        let project = ready.copy();
        make_up_test(&project, id, first);
        run_out_of_time(&project, id, new, &[210]);
        lose_by(&project, id, old, "time forfeit", lost_by_the_old_side);
        let log = play_new(&project, &["clock"], 0);
        let named = format!(
            "{id} decides nothing, but the side with the new clock rule lost on time there. This is how much time it had left when it \
             began the move: round 2 (0.210 seconds)"
        );
        assert!(without_times(&log).contains(&named.as_str()) && log.contains(says), "{first:?}: {log}");
    }
}

/// A replay can take as long as the match itself. Whoever has asked the queue to stop
/// does not wait for that.
#[test]
fn a_replay_does_not_begin_once_somebody_has_asked_the_queue_to_stop() {
    let project = ready_for_the_evening();
    add_the_new_program(&project);
    let mut evening = make_up_the_evening(&project);
    let (id, replay) = (NEW_STEPS[0].id, &format!("{}-replay", NEW_STEPS[0].id));
    make_up_test(&project, id, End::Pass);
    lose_by(&project, id, 2, "time forfeit", 5);
    make_up_test(&project, replay, End::Fail);
    // Somebody asks for it during step 1, and that match is disturbed.
    let during_step_1 = format!("case \"$state\" in */{id}/*) {ASK_TO_STOP} ;; esac; {AS_MADE_UP}");
    let run = project.run("run-evening-queue.sh", &[], &during_step_1);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    assert!(run.out.contains("results/evening-queue.STOP is there, so the replay is not played now."), "{}", run.out);
    let log = whole_queue_log(&run.out);
    assert_eq!(log[log.len() - 2..], ["START v0.3 step 1, skipping hopeless moves", &asked_to_stop(8)], "{}", run.out);
    evening.push(id.to_string());
    assert_eq!(matches_played(&project), evening);
    assert!(!project.exists(&format!("matches/{replay}.conf")));

    // Without that request it goes on where it was.
    fs::remove_file(project.root.join("results/evening-queue.STOP")).unwrap();
    play_new(&project, &["hopeless"], 0);
    assert_eq!(new_matches(&project), [id, replay]);
}

/// Step 3 changes the clock rule itself. So its pass is held if the side with the
/// new rule lost a game on time. What decides is how much time it had left when it
/// began the move that came too late: 0.22 seconds is what the rule keeps back.
#[test]
fn a_pass_of_the_clock_step_is_held_if_the_new_rule_lost_on_time() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    let [hopeless, history, clock] = &NEW_STEPS;
    // These two lost on time as well, with little time left. That holds nothing.
    for step in [hopeless, history] {
        make_up_test(&ready, step.id, End::Pass);
        run_out_of_time(&ready, step.id, 1, &[100]);
    }
    make_up_level(&ready, 2200, 100, 0);
    make_up_score(&ready, &next_match(2200), 100, 0);
    play_parts(&ready, &["ladder"]);
    play_new(&ready, &["hopeless", "history"], 0);

    let never = "is HELD for good: with less than 0.22 seconds left, the new rule had let the clock run down. It stays off, \
                 and by the plan this pass never counts later.";
    let repeats = "OWED by the plan: give Tal the position before each of these moves again, 100 times, with the same time on the clock";
    let unknown = "a saved game does not say how much time was left. Somebody has to find that out first.";
    let accepted = "is accepted: on for both sides from here on.";
    struct Case<'a> {
        new_side: &'a [u32],
        old_side: &'a [u32],
        says: &'a str,
        games: &'a str,
        ladder: Option<&'a [&'a str]>, // what is on in the ladder, if it is played
    }
    let without = &[&OLDER_ONES[..], &["UseHopelessMoves", "UseBetterHistory"]].concat()[..];
    let with_clock = &[without, &["UseBetterClock"]].concat()[..];
    for case in [
        Case { new_side: &[], old_side: &[100, 300], says: accepted, games: "", ladder: Some(with_clock) },
        Case { new_side: &[219], old_side: &[], says: never, games: "round 2 (0.219 seconds)", ladder: Some(without) },
        // Once is enough, however good the others look.
        Case { new_side: &[1500, 60, 300], old_side: &[], says: never, games: "round 2 (1.500 seconds), round 4 (0.060 seconds), round 6 (0.300 seconds)", ladder: Some(without) },
        Case { new_side: &[220], old_side: &[50], says: repeats, games: "round 2 (0.220 seconds)", ladder: None },
        Case { new_side: &[1500, 300], old_side: &[], says: repeats, games: "round 2 (1.500 seconds), round 4 (0.300 seconds)", ladder: None },
    ] {
        let project = ready.copy();
        make_up_test(&project, clock.id, End::Pass);
        run_out_of_time(&project, clock.id, 1, case.new_side);
        run_out_of_time(&project, clock.id, 2, case.old_side);
        let log = play_new(&project, &["clock"], 0);
        assert!(log.contains(case.says), "{}: {log}", case.says);
        assert!(log.contains(case.games), "{}: {log}", case.games);
        assert_eq!(log.contains("is HELD, neither accepted nor off."), case.ladder.is_none(), "{}: {log}", case.says);
        match case.ladder {
            Some(on) => {
                play_new(&project, &["ladder"], 0);
                assert_eq!(settings_of(&project, "v0.3c-ladder-sf2200-fast"), next_ladder_settings(2200, PLANNED_NETWORK, on), "{}", case.says);
            }
            None => {
                let complaint = "Step 3 (clock) comes before 'ladder' in the plan and has no final result: v0.3-step3-clock says: HELD (positions have to be repeated).";
                expect_nothing_new(&project, &["ladder"], complaint);
            }
        }
        // It stays like this, however often somebody asks.
        assert_eq!(without_times(&play_new(&project, &["clock"], 0)), without_times(&log));
    }

    // A game that does not say how much time was left: somebody has to look. But if
    // another one shows that the clock had run down, that is the answer.
    for (new_side, says, waits) in [(&[300][..], unknown, true), (&[100], never, false)] {
        let project = ready.copy();
        make_up_test(&project, clock.id, End::Pass);
        lose_by(&project, clock.id, 1, "time forfeit", 1);
        run_out_of_time(&project, clock.id, 1, new_side);
        let log = play_new(&project, &["clock"], 0);
        assert!(log.contains(says) && log.contains("round 2 (not in the saved game)"), "{new_side:?}: {log}");
        if waits {
            expect_nothing_new(&project, &["ladder"], "v0.3-step3-clock says: HELD (a loss on time that nobody can judge).");
        }
    }

    // Without a pass there is nothing to hold.
    let project = ready.copy();
    make_up_test(&project, clock.id, End::Fail);
    run_out_of_time(&project, clock.id, 1, &[100]);
    let log = play_new(&project, &["clock"], 0);
    assert!(log.contains("step 3 (clock) is not accepted and stays off."), "{log}");
    assert!(log.contains("round 1 (0.100 seconds)"), "{log}");

    // A pass whose games do not add up waits for somebody. If there was a loss on time
    // as well, the repeats are owed too, and the log says both. It does not wait if the
    // clock had run down: then the answer is no, whatever the count.
    let count = "step 3 (clock): our count of the games does not agree with the referee's.";
    for (left, says, waits) in [
        (&[][..], "HELD (count of games disagrees)", true),
        (&[300], "HELD (count of games disagrees, and losses on time have to be judged)", true),
        (&[100], "HELD (the new rule had let the clock run down)", false),
    ] {
        let project = ready.copy();
        make_up_test(&project, clock.id, End::WrongCount);
        run_out_of_time(&project, clock.id, 1, left);
        let log = play_with_an_interruption(&project, "clock");
        assert!(log.contains(&format!("step 3 (clock) finished: {says} after ")), "{left:?}: {log}");
        assert_eq!((log.contains(count), log.contains(repeats)), (waits, waits && !left.is_empty()), "{left:?}: {log}");
        if waits {
            let complaint = format!("Step 3 (clock) comes before 'ladder' in the plan and has no final result: v0.3-step3-clock says: {says}.");
            expect_nothing_new(&project, &["ladder"], &complaint);
        }
    }

    // When somebody has given Tal these positions again, he writes down how it went.
    let project = ready.copy();
    make_up_test(&project, clock.id, End::Pass);
    run_out_of_time(&project, clock.id, 1, &[1500, 300]);
    play_new(&project, &["clock"], 0);
    let first = "repeated: round 2, 1.500 seconds left, 100 times, 0 too late\n";
    for (repeated, why) in [
        ("", "it has no line 'repeated:' for the move that came too late in round 2 with 1.500 seconds left"),
        (first, "it has no line 'repeated:' for the move that came too late in round 4 with 0.300 seconds left"),
    ] {
        decide(&project, clock.id, "accepted", repeated);
        let complaint = format!("HELD (positions have to be repeated). Until somebody has looked at that match, nobody knows whether its technique is on (results/{}/decision.txt does not count: {why}).", clock.id);
        expect_nothing_new(&project, &["ladder"], &complaint);
    }
    decide(&project, clock.id, "accepted", &format!("{first}repeated: round 4, 0.300 seconds left, 120 times, 0 too late\n"));
    let log = play_new(&project, &["clock", "ladder"], 0);
    assert_eq!(log.matches(&decided(clock.id, "accepted")).count(), 2, "{log}");
    assert!(log.contains("step 3 (clock) is accepted: on for both sides from here on."), "{log}");
    assert_eq!(settings_of(&project, "v0.3c-ladder-sf2200-fast"), next_ladder_settings(2200, PLANNED_NETWORK, with_clock));
}

/// Some results wait until somebody has looked. What he decides stands in a file in
/// git, and the plan goes on from there. Nobody has to change a script or a result.
#[test]
fn what_somebody_has_decided_about_a_held_step_counts() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    let (id, replay) = (NEW_STEPS[0].id, &format!("{}-replay", NEW_STEPS[0].id));
    make_up_test(&ready, id, End::WrongCount);
    make_up_test(&ready, NEW_STEPS[1].id, End::Fail);
    let log = play_with_an_interruption(&ready, "hopeless");
    let look = format!("is HELD, neither accepted nor off. Somebody has to look at it. What he decides goes into results/{id}/decision.txt");
    assert!(log.contains(&look), "{log}");
    let waits = "Step 1 (hopeless) comes before 'history' in the plan and has no final result: v0.3-step1-hopeless says: HELD (count of games disagrees).";
    expect_nothing_new(&ready, &["history"], waits);

    // A file that is not in git does not count, and neither does one that says
    // something else.
    let right = format!("match: {id}\ndecision: accepted\ndate: 27 December 2026\nreason: We looked at it.\n");
    ready.write(&format!("results/{id}/decision.txt"), right.as_bytes());
    expect_nothing_new(&ready, &["history"], &format!("(results/{id}/decision.txt does not count: it must be in git, unchanged)."));
    write_decision(&ready, id, &right.replace("step1", "step2"));
    expect_nothing_new(&ready, &["history"], &format!("(results/{id}/decision.txt does not count: it is about another match, v0.3-step2-hopeless)."));

    // Accepted: on from here on. Off: off from here on.
    for (decision, on, says) in [
        ("accepted", &[&OLDER_ONES[..], &["UseHopelessMoves"]].concat()[..], "step 1 (hopeless) is accepted: on for both sides from here on."),
        ("off", &OLDER_ONES, "step 1 (hopeless) is not accepted and stays off."),
    ] {
        let project = ready.copy();
        decide(&project, id, decision, "");
        let log = play_new(&project, &["hopeless", "history"], 0);
        assert_eq!(log.matches(&decided(id, decision)).count(), 2, "{log}");
        assert!(log.contains(says), "{log}");
        assert_eq!(new_matches(&project), [id, id, NEW_STEPS[1].id]);
        assert_eq!(settings_of(&project, NEW_STEPS[1].id), new_step_settings(&NEW_STEPS[1], PLANNED_NETWORK, on));
    }

    // Two matches that decide nothing: there is nothing to accept, but the technique
    // can be left off, and then the others are played.
    let project = after_the_older_steps(End::Pass, End::Pass);
    make_up_test(&project, NEW_STEPS[1].id, End::Pass);
    for id in [id, replay] {
        make_up_test(&project, id, End::Pass);
        lose_by(&project, id, 2, "time forfeit", 5);
    }
    play_new(&project, &["hopeless"], 1);
    decide(&project, replay, "accepted", "");
    expect_nothing_new(&project, &["history"], "decision.txt does not count: a match that decides nothing cannot be accepted)");
    decide(&project, replay, "off", "");
    let log = play_new(&project, &["hopeless", "history"], 0);
    assert_eq!(log.matches(&decided(replay, "off")).count(), 2, "{log}");
    assert_eq!(settings_of(&project, NEW_STEPS[1].id), new_step_settings(&NEW_STEPS[1], PLANNED_NETWORK, &OLDER_ONES));

    // A result that does not wait stays what it is.
    for (end, says) in [(End::Fail, "is not accepted and stays off."), (End::Crash, "is HELD, not accepted: there was a crash")] {
        let project = after_the_older_steps(End::Pass, End::Pass);
        make_up_test(&project, id, end);
        play_new(&project, &["hopeless"], 0);
        decide(&project, id, "accepted", "");
        let log = play_new(&project, &["hopeless"], 0);
        let nothing = format!("results/{id}/decision.txt changes nothing: this result does not wait for a decision.");
        assert!(without_times(&log).contains(&nothing.as_str()) && log.contains(says), "{end:?}: {log}");
    }
}

/// The older plan and round 2 have results that wait, too. Their scripts read the same
/// file, so nobody can be told two different things.
#[test]
fn what_somebody_has_decided_counts_in_the_older_plans_too() {
    let ready = ready_for_the_steps();
    make_up_test(&ready, JOIN, End::WrongCount);
    make_up_test(&ready, STEPS[0].id, End::Fail);
    assert_eq!(ready.run("run-v02-net.sh", &["join"], "exit 3").code, Some(4));
    play_parts(&ready, &["join"]);
    expect_no_part(&ready, &["rfp"], "The join did not pass (it says: HELD (count of games disagrees))");

    let project = ready.copy();
    decide(&project, JOIN, "accepted", "");
    let log = play_parts(&project, &["join", "rfp"]);
    assert!(log.contains(&decided(JOIN, "accepted")) && log.contains("the join is accepted: on for both sides from here on."), "{log}");
    assert_eq!(settings_of(&project, STEPS[0].id), step_settings(&STEPS[0], &JOINED));
    let project = ready;
    decide(&project, JOIN, "off", "");
    let log = play_parts(&project, &["join"]);
    assert!(log.contains(&decided(JOIN, "off")) && log.contains("the join is not accepted and stays off."), "{log}");
    expect_no_part(&project, &["rfp"], "The join did not pass (it says: OFF (decided after a look at the match))");
    add_the_new_program(&project);
    let none = "The join did not pass (it says: OFF (decided after a look at the match)). By the plan none of the v0.3 steps is played then.";
    expect_nothing_new(&project, &["hopeless"], none);

    // Round 2: the test of a new network.
    let test = "net-a2-sprt";
    let ready = ready_for_attempt_2(End::Pass);
    make_up_test(&ready, test, End::WrongCount);
    let cut_off = format!("case \"$state\" in */{test}/*) exit 3 ;; esac; {AS_MADE_UP}");
    assert_eq!(ready.run("run-net-round2.sh", &["2"], &cut_off).code, Some(4));
    play_attempt(&ready, &["2"], 1);
    assert!(verdict_of_attempt_2(&ready).starts_with("HELD: "));
    let project = ready.copy();
    decide(&project, test, "off", "");
    let log = play_attempt(&project, &["2"], 0);
    let verdict = "NOT KEPT: decided after a look at the test (results/net-a2-sprt/decision.txt). The kept network stays.\n";
    assert!(verdict_of_attempt_2(&project) == verdict && log.contains(&decided(test, "off")), "{log}");
    let project = ready;
    make_up_level(&project, 2200, 100, 0);
    play_parts(&project, &["ladder"]);
    decide(&project, test, "accepted", "");
    let log = play_attempt(&project, &["2"], 0);
    let kept = "KEPT: the test said PASS and was accepted after a look at it (results/net-a2-sprt/decision.txt) (attempt 2 of 2";
    assert!(verdict_of_attempt_2(&project).starts_with(kept) && log.contains(&decided(test, "accepted")), "{log}");
}

/// Nobody can decide against the plan: a file that does not fit it is not taken for a
/// decision. The rules are in matches/README.md, "When somebody has looked at a held
/// result".
#[test]
fn a_decision_has_to_fit_the_plan() {
    let project = Project::new();
    let read = |verdict: &str, problems: &str, count: &str, text: &str, clock_rule: &str| {
        let summary = format!(
            "{{\"engine1\": \"New\", \"engine2\": \"Old\", \"sprt\": {{\"verdict\": \"{verdict}\"}}, \"problems\": [{problems}], {count}}}"
        );
        project.write("results/a-match/summary.json", summary.as_bytes());
        project.write("results/a-match/decision.txt", text.as_bytes());
        shell(&project, &format!("python3 -I scripts/read-decision.py results/a-match {clock_rule}"))
    };
    let agrees = "\"matches_referee_count\": true, \"games_apart\": 0, \"interruptions\": 0";
    let apart = |games: u32, interruptions: u32| {
        format!("\"matches_referee_count\": false, \"games_apart\": {games}, \"interruptions\": {interruptions}")
    };
    let accepted = "# What we found out.\nmatch: a-match\ndecision: accepted\ndate: today\nreason: It is: fine.\n";
    let off = &accepted.replace("accepted", "off");
    let yes = "accepted today. Reason: It is: fine.";

    // What the text of the file has to be like.
    let no_reason = &accepted.replace("reason: It is: fine.\n", "");
    for (text, answer) in [
        (accepted, yes),
        (off, "off today. Reason: It is: fine."),
        ("", "refused there is no line 'match:'"),
        (no_reason, "refused there is no line 'reason:'"),
        (&accepted.replace("It is: fine.", ""), "refused this line cannot be read, or it is there twice: 'reason:'"),
        (&(accepted.to_string() + "decision: off\n"), "refused this line cannot be read, or it is there twice: 'decision: off'"),
        (&(accepted.to_string() + "repeated: 100 times\n"), "refused this line cannot be read, or it is there twice: 'repeated: 100 times'"),
        (&accepted.replace("a-match", "b-match"), "refused it is about another match, b-match"),
        (&accepted.replace("accepted", "yes"), "refused the decision has to be 'accepted' or 'off', not 'yes'"),
    ] {
        assert_eq!(read("PASS", "", agrees, text, ""), answer, "{text}");
    }

    // What can be accepted. To leave a technique off is always possible.
    let crash = "{\"engine\": \"Old\", \"kind\": \"crash or disconnect\"}";
    for (verdict, problems, count, answer) in [
        ("PASS", "", &apart(4, 1), yes),
        ("PASS", "", &apart(8, 2), yes),
        ("PASS", "", &apart(5, 1), "refused the two counts of its games are 5 apart after 1 interruption(s), and the plan allows 4 for each"),
        ("PASS", "", &apart(2, 0), "refused the two counts of its games are 2 apart after 0 interruption(s), and the plan allows 4 for each"),
        ("PASS", "", &apart(0, 0), "refused the two counts of its games are 0 apart after 0 interruption(s), and the plan allows 4 for each"),
        ("PASS", "", &"\"matches_referee_count\": null, \"games_apart\": null, \"interruptions\": 1".to_string(), "refused the referee left no count of its own in log.txt"),
        ("PASS", "", &"\"matches_referee_count\": false".to_string(), "refused summary.json was written by an older version of scripts/summarize-match.py, so it does not say how far the two counts are apart. Run that script on the match again"),
        ("NO DECISION", "", &agrees.to_string(), "refused only a PASS can be accepted, and the evidence of this match does not say PASS"),
        ("PASS", crash, &apart(4, 1), "refused there was a crash or an illegal move, and by the plan such a pass never counts"),
    ] {
        assert_eq!(read(verdict, problems, count, accepted, ""), answer, "{verdict}, {problems}, {count}");
        assert_eq!(read(verdict, problems, count, off, ""), "off today. Reason: It is: fine.");
    }

    // A test of a new clock rule: every move that came too late has to be repeated.
    let late = |engine: &str, round: u32, left: &str| {
        format!("{{\"engine\": \"{engine}\", \"kind\": \"loss on time\", \"round\": \"{round}\", \"clock_before_move_ms\": {left}}}")
    };
    let line = |round: u32, left: &str, times: u32, late: u32| format!("repeated: round {round}, {left} seconds left, {times} times, {late} too late\n");
    let two = [late("New", 7, "300"), late("New", 9, "null"), late("Old", 8, "10")].join(", ");
    for (repeated, answer) in [
        (line(7, "0.300", 100, 0) + &line(9, "0.220", 100, 0), yes),
        (String::new(), "refused it has no line 'repeated:' for the move that came too late in round 7 with 0.300 seconds left"),
        (line(7, "0.301", 100, 0), "refused it has no line 'repeated:' for the move that came too late in round 7 with 0.300 seconds left"),
        (line(7, "0.300", 100, 0), "refused it has no line 'repeated:' for the move that came too late in round 9"),
        (line(7, "0.300", 100, 0) + &line(9, "0.219", 100, 0), "refused in round 9 the clock had run down to less than 0.22 seconds, and by the plan such a pass never counts"),
        (line(7, "0.300", 99, 0), "refused the position in round 7 was repeated 99 times, and the plan asks for 100"),
        (line(7, "0.300", 100, 1), "refused an answer in round 7 came too late again. By the plan Tal has a bug then, and the technique stays off"),
        (line(7, "0.300", 100, 0) + &line(9, "0.220", 100, 0) + &line(8, "0.300", 100, 0), "refused it has a line 'repeated:' for a move in round 8 that did not come too late"),
    ] {
        assert_eq!(read("PASS", &two, agrees, &(accepted.to_string() + &repeated), "220"), answer, "{repeated}");
    }
}

#[test]
fn the_next_candidate_climbs_from_where_the_last_one_stopped() {
    let ready = after_the_older_steps(End::Pass, End::Pass);
    for (step, end) in NEW_STEPS.iter().zip([End::Fail, End::Pass, End::Fail]) {
        make_up_test(&ready, step.id, end);
    }
    play_new(&ready, &["hopeless", "history", "clock"], 0);
    let waits = "The next candidate's ladder begins where the last candidate's ladder stopped, and that one has no last level yet: ";
    expect_nothing_new(&ready, &["ladder"], waits);

    // The last candidate stopped at 2400. The next one gets one level further.
    let project = ready;
    make_up_level(&project, 2200, 160, 0);
    make_up_level(&project, 2400, 100, 0);
    play_parts(&project, &["ladder"]);
    make_up_score(&project, &next_match(2400), 140, 1);
    make_up_score(&project, &next_match(2600), 140, 0);

    // It needs the same Stockfish.
    shell(&project, "cp -p tools/bin/stockfish tools/saved && echo '# another version' >>tools/bin/stockfish");
    let another = "stockfish is not the one that results/v0.2c-vs-sf19-elo2400-fast was played with";
    expect_nothing_new(&project, &["ladder"], another);
    shell(&project, "mv tools/saved tools/bin/stockfish");

    // Everything that has passed is on, and nothing else. That does not change
    // half way up, not even if something passes in the meantime.
    let run = project.run("run-v03-steps.sh", &["ladder"], "exit 3");
    assert_eq!(run.code, Some(4), "{}{}", run.out, run.err);
    write_result(&project, STEPS[2].id, End::Pass);
    let log = play_new(&project, &["ladder"], 0);
    let expected = [
        aspiration_is("PASS", "off here all the same, because the settings of this match were written before that"),
        format!("next candidate's ladder, level 2400 finished: scored 0.7025 in 200 games, {CLEAN}"),
        "At 2400 both candidates played the same match: the last one scored 0.5 (v0.2c-vs-sf19-elo2400-fast), the next one 0.7025 \
         (v0.3c-vs-sf19-elo2400-fast). The network is the same, so a real difference is a code change. But 200 games each leave wide \
         margins: nothing is claimed beyond the 95% intervals in the two summaries."
            .to_string(),
        format!("next candidate's ladder, level 2600 finished: scored 0.7 in 200 games, {CLEAN}"),
        "Score is not above 0.70, so the next candidate's ladder stops at 2600.".to_string(),
        "run-v03-steps.sh finished: ladder".to_string(),
    ];
    assert_eq!(without_times(&log), expected);
    let on = [&OLDER_ONES[..], &["UseBetterHistory"]].concat();
    for level in [2400, 2600] {
        assert_eq!(settings_of(&project, &format!("v0.3c-ladder-sf{level}-fast")), next_ladder_settings(level, PLANNED_NETWORK, &on));
        expect_saved_before_the_match(&project, &next_match(level));
    }
    let ladder: Vec<String> = new_matches(&project).into_iter().filter(|id| id.starts_with("v0.3c")).collect();
    assert_eq!(ladder, [next_match(2400), next_match(2400), next_match(2600)]);
}

#[test]
fn the_next_ladder_needs_a_pass_and_an_undisturbed_match() {
    // None of the three has passed: there is no next candidate, and that is no
    // fault. (A pass that is held is not a pass.)
    let ready = after_the_older_steps(End::Pass, End::Pass);
    make_up_level(&ready, 2200, 100, 0);
    play_parts(&ready, &["ladder"]);
    let project = ready.copy();
    for (step, end) in NEW_STEPS.iter().zip([End::Fail, End::Crash, End::Pass]) {
        make_up_test(&project, step.id, end);
    }
    run_out_of_time(&project, NEW_STEPS[2].id, 1, &[90]);
    let log = play_new(&project, &NEW_PARTS, 0);
    let none = "The ladder of the next candidate is not played: none of the three v0.3 steps passed, so there is no next candidate.";
    assert!(without_times(&log).contains(&none), "{log}");
    assert_eq!(new_matches(&project), NEW_STEPS.map(|step| step.id));

    // A match against Stockfish that was disturbed is played once more, as in the
    // older plan.
    let project = ready;
    for (step, end) in NEW_STEPS.iter().zip([End::Pass, End::Fail, End::Fail]) {
        make_up_test(&project, step.id, end);
    }
    let (id, replay) = (&next_match(2200), &format!("{}-replay", next_match(2200)));
    make_up_score(&project, id, 180, 0);
    lose_by(&project, id, 2, "time forfeit", 5);
    make_up_score(&project, replay, 120, 0);
    let log = play_new(&project, &NEW_PARTS, 0);
    assert_eq!(new_matches(&project)[3..], [id.clone(), replay.clone()]);
    assert!(log.contains(&format!("DISTURBED: {id}. Stockfish lost 5 games on time (more than 4).")), "{log}");
    assert!(log.contains(&format!("the next one 0.6 ({replay})")), "{log}");
}

/// Once step 1 has been played, no other program may go on in its place, not even
/// if its fingerprint is filled in.
#[test]
fn a_new_freeze_does_not_go_on_with_the_results_of_the_old_one() {
    let project = after_the_older_steps(End::Pass, End::Pass);
    for step in &NEW_STEPS {
        make_up_test(&project, step.id, End::Pass);
    }
    play_new(&project, &["hopeless"], 0);

    // The record of the match has to name this program, and this network on both sides.
    let record = "results/v0.3-step1-hopeless/versions.txt";
    let right = project.read(record);
    for (old, new, complaint) in [
        (fingerprint(&project.root.join(NEW_BUILD)).as_str(), CONSTANT_SHA256, "that match was not played by builds/tal-v0.3-dev"),
        ("  network 1:  nets/tal-r1-a1", "  network 1:  nets/other", "that match was not played by builds/tal-v0.3-dev"),
        ("  network 2:  nets/tal-r1-a1", "  network 2:  nets/other", "the second engine did not play with nets/tal-r1-a1.talnet"),
    ] {
        assert!(right.contains(old), "{right}");
        project.write(record, right.replace(old, new).as_bytes());
        expect_nothing_new(&project, &["hopeless"], &format!("Stopping: by {record}, {complaint}"));
        expect_nothing_new(&project, &["history"], &format!("has no final result: by {record}, v0.3-step1-hopeless was not played by"));
    }
    project.write(record, right.as_bytes());

    freeze(&project, &frozen("another new program", PLAIN, WITH_NETWORK));
    expect_nothing_new(&project, &["history"], "v0.3-step1-hopeless was not played by builds/tal-v0.3-dev");
    expect_nothing_new(&project, &["hopeless"], "is there already and does not say what the plan would play now");
}

/// The program is asked for before every part. But a part can be two matches, one after
/// the other.
#[test]
fn a_program_that_changes_during_a_step_does_not_play_its_replay() {
    let project = after_the_older_steps(End::Pass, End::Pass);
    let id = NEW_STEPS[0].id;
    make_up_test(&project, id, End::Pass);
    lose_by(&project, id, 2, "time forfeit", 5);
    make_up_test(&project, &format!("{id}-replay"), End::Pass);
    let run = project.run("run-v03-steps.sh", &["hopeless"], &format!("echo '# changed' >>{NEW_BUILD}; {AS_MADE_UP}"));
    assert_eq!((run.code, run.err.as_str()), (Some(1), ""), "{}", run.out);
    let complaint = format!("Stopping before matches/{id}-replay.conf: {PLANNED_NETWORK} or {NEW_BUILD} has changed since this script started.");
    assert!(run.out.contains(&complaint), "{}", run.out);
    assert_eq!(new_matches(&project), [id]);
}

/// A plan is worth something only if it was fixed before the first game. So was
/// everything that carries it out.
#[test]
fn nothing_is_played_before_the_plan_and_the_scripts_are_fixed() {
    let project = after_the_older_steps(End::Pass, End::Pass);
    make_up_test(&project, NEW_STEPS[0].id, End::Pass);
    make_up_test(&project, NEW_STEPS[1].id, End::Pass);
    let refused = |complaint: &str| {
        for part in ["hopeless", "check", "quick-check"] {
            expect_nothing_new(&project, &[part], complaint);
        }
    };
    // The heading as it is until somebody fills in the date.
    let plan = dated_plan();
    let heading = plan.lines().find(|line| line.starts_with("## The plan for the v0.3 search steps (fixed on ")).unwrap();
    let undated = "## The plan for the v0.3 search steps (fixed on <date and time of the commit>, before any of these games)";
    project.write("matches/README.md", plan.replace(heading, undated).as_bytes());
    project.commit("matches/README.md");
    refused("in matches/README.md the heading of the plan for the v0.3 search steps has no date yet.");
    project.write("matches/README.md", plan.as_bytes());
    refused("must be in git, unchanged, before the first game. These are not: matches/README.md");
    project.commit("matches/README.md");
    shell(&project, "echo '# changed' >>scripts/net-common.sh; echo '# changed' >>scripts/summarize-match.py");
    refused("These are not: scripts/net-common.sh scripts/summarize-match.py");
    project.commit("scripts");
    shell(&project, "git rm -q --cached scripts/read-decision.py; git commit -q -m 'without one'");
    refused("These are not: scripts/read-decision.py");
    project.commit("scripts");

    // Later nobody asks for it any more: this file is also the place for other plans.
    play_new(&project, &["hopeless"], 0);
    shell(&project, "echo 'Another plan.' >>matches/README.md; echo '# changed' >>scripts/play.sh");
    play_new(&project, &["hopeless", "history"], 0);
}

#[test]
fn the_exit_code_of_a_step_says_whether_asking_again_can_help() {
    let project = after_the_older_steps(End::Pass, End::Pass);
    project.write_program("tools/bin/sleep", SLEEP.as_bytes());
    // git cannot save the settings: 3. Nothing is played.
    let hook = ".git/hooks/pre-commit";
    project.write_program(hook, b"#!/bin/bash\nexit 1\n");
    let run = project.run("run-v03-steps.sh", &["hopeless"], AS_MADE_UP);
    assert_eq!(run.code, Some(3), "{}{}", run.out, run.err);
    assert_eq!(new_matches(&project), [""; 0]);
    // The referee ends too early: 4. The match goes on when it is asked again.
    fs::remove_file(project.root.join(hook)).unwrap();
    let id = NEW_STEPS[0].id;
    let run = project.run("run-v03-steps.sh", &["hopeless"], "exit 3");
    assert_eq!((run.code, run.err.as_str()), (Some(4), ""), "{}", run.out);
    assert!(run.out.contains(&format!("could not play matches/{id}.conf to the end")), "{}", run.out);
    make_up_test(&project, id, End::Pass);
    play_new(&project, &["hopeless"], 0);
    assert_eq!(new_matches(&project), [id, id]);
    assert_eq!(project.referee_calls().last().unwrap()[1], "-config");
}

// ---- The evening queue

/// All that the queue says about itself, without how busy the laptop was.
fn whole_queue_log(log: &str) -> Vec<&str> {
    let lines = without_times(log).into_iter().filter_map(|line| line.strip_prefix("evening queue: "));
    lines.map(|line| line.split(" (load averages: ").next().unwrap()).collect()
}

const NOTICE: &str = "the v0.3 steps at the end of the list cannot be played like this: the lines above say what is missing for them. \
                      Everything before them is played all the same. Do not put it right while a match is being played: \
                      building a program slows both engines down. Stop the queue first: touch results/evening-queue.STOP";

#[test]
fn the_evening_goes_straight_on_with_the_v0_3_steps() {
    let project = ready_for_the_evening();
    add_the_new_program(&project);
    let mut evening = make_up_the_evening(&project);
    for (step, end) in NEW_STEPS.iter().zip([End::Pass, End::Fail, End::Pass]) {
        make_up_test(&project, step.id, end);
    }
    make_up_score(&project, &next_match(2200), 100, 0);
    evening.extend(NEW_STEPS.map(|step| step.id.to_string()));
    evening.push(next_match(2200));

    let run = project.run("run-evening-queue.sh", &[], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let mut expected = evening_log([&[0]; 8]);
    expected.pop();
    for part in [
        "v0.3 step 1, skipping hopeless moves",
        "v0.3 step 2, the better history table",
        "v0.3 step 3, better use of the clock",
        "the next candidate's ladder",
    ] {
        expected.extend([format!("START {part}"), format!("END   {part}: finished")]);
    }
    expected.push("complete. Parts finished: 12. Parts that stopped: 0.".to_string());
    assert_eq!(whole_queue_log(&run.out), expected, "{}", run.out);
    assert_eq!(matches_played(&project), evening);
    // Step 4 of the older plan was played before them and passed, so it is on.
    let on = [&OLDER_ONES[..], &["UseAspiration"]].concat();
    assert_eq!(settings_of(&project, NEW_STEPS[0].id), new_step_settings(&NEW_STEPS[0], PLANNED_NETWORK, &on));
}

/// The matches that were planned for the evening must never wait for the v0.3
/// steps or stop because of them.
#[test]
fn without_the_new_program_the_evening_is_played_all_the_same() {
    let ready = ready_for_the_evening();
    add_the_new_program(&ready);
    let evening = make_up_the_evening(&ready);
    type Change<'a> = &'a dyn Fn(&Project);
    let cases: [(Change, &str); 2] = [
        (
            &|project| fill_in_the_fingerprint(project, ""),
            "the fingerprint of builds/tal-v0.3-dev is not filled in (V03_BUILD_SHA in scripts/net-common.sh)",
        ),
        (&|project| fs::remove_file(project.root.join(NEW_BUILD)).unwrap(), "builds/tal-v0.3-dev is not there"),
    ];
    for (change, why) in cases {
        let project = ready.copy();
        change(&project);
        let run = project.run("run-evening-queue.sh", &[], AS_MADE_UP);
        assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
        let mut expected = evening_log([&[0]; 8]);
        expected.insert(0, NOTICE.to_string());
        let left_out = format!(
            "LEFT OUT: the three v0.3 steps and the next candidate's ladder, because {why}. When that is put right, start the \
             queue again, or run: scripts/run-v03-steps.sh hopeless history clock ladder"
        );
        expected.insert(expected.len() - 1, left_out);
        assert_eq!(whole_queue_log(&run.out), expected, "{}", run.out);
        assert_eq!(matches_played(&project), evening);
    }

    // The program is there, but it does not search like the older one. The queue
    // still gets to its end.
    freeze(&ready, &frozen("the new program", "total 1 nodes", WITH_NETWORK));
    let run = ready.run("run-evening-queue.sh", &[], AS_MADE_UP);
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);
    let end = "complete. Parts finished: 8. Parts that stopped: 4 (v0.3 step 1, skipping hopeless moves; v0.3 step 2, the better \
               history table; v0.3 step 3, better use of the clock; the next candidate's ladder).";
    assert_eq!(whole_queue_log(&run.out).last(), Some(&end), "{}", run.out);
    assert!(run.out.contains("Step 0 failed: "), "{}", run.out);
    assert_eq!(matches_played(&ready), evening);
}

// ---- The summary of a match

/// The summary says for every loss on time how much time that side had left when
/// it began the move that came too late.
#[test]
fn the_summary_says_how_much_time_was_left_before_a_lost_move() {
    let game = |round: u32, tags: &str, result: &str, ending: &str, moves: &str| {
        format!(
            "[Event \"?\"]\n[Round \"{round}\"]\n[White \"One\"]\n[Black \"Two\"]\n[Result \"{result}\"]\n{tags}\
             [Termination \"{ending}\"]\n\n{moves} {result}\n\n"
        )
    };
    let opening = "1. e4 {book} e5 {book} 2. Nf3 {+0.31/9 0.150s, tl=0.138s, n=1000} Nc6 {-0.20/9 0.100s, tl=5.250s, n=1000}";
    let late = "0.00/11 0.179s, tl=-0.041s, n=10553";
    let never_came = "Nc6 {-0.20/9 0.100s, tl=5.250s, n=1000, White loses on time (100ms overrun)}";
    let games = [
        // This game was cut off with its match and played again. So it does not count,
        // but it is listed all the same.
        game(1, "", "0-1", "time forfeit", &format!("{opening} 3. Bc4 {{{late}, White loses on time (41ms overrun)}}")),
        // The late move is in the game: 0.179 seconds less 0.041.
        game(1, "", "0-1", "time forfeit", &format!("{opening} 3. Bb5 {{{late}, White loses on time (41ms overrun)}}")),
        game(2, "", "1-0", "time forfeit", &format!("{opening} 3. Bb5 {{+0.31/9 0.100s, tl=1.000s, n=9}} a6 {{{late}, Black loses on time (41ms overrun)}}")),
        // No answer came. The last comment is about the other side's move, and White
        // had 0.138 seconds left after its own last one.
        game(3, "", "0-1", "time forfeit", &opening.replace("Nc6 {-0.20/9 0.100s, tl=5.250s, n=1000}", never_came)),
        // The same when Black begins.
        game(4, "[FEN \"4k3/8/8/8/8/8/8/4K3 b - - 0 1\"]\n", "1-0", "time forfeit", &format!("1... Kd7 {{{late}, Black loses on time (41ms overrun)}}")),
        // The first move after the opening never came, or the referee said nothing.
        game(5, "", "0-1", "time forfeit", "1. e4 {book} e5 {book, White loses on time (100ms overrun)}"),
        game(6, "", "0-1", "time forfeit", "1. e4 e5"),
        // Not a loss on time.
        game(7, "", "0-1", "abandoned", "1. e4 {book, White disconnects}"),
    ];
    let project = Project::new();
    project.write("tools/two-games.pgn", games.concat().as_bytes());
    project.settle("late", "builds/tal", "", "");
    let run = project.play("late", "");
    assert_eq!((run.code, run.err.as_str()), (Some(0), ""), "{}", run.out);

    let read = "import json; print([p.get('clock_before_move_ms', '-') for p in json.load(open('results/late/summary.json'))['problems']])";
    assert_eq!(shell(&project, &format!("python3 -I -c \"{read}\"")), "[138, 138, 138, 138, None, None, '-', 138]");
    let summary = project.read("results/late/summary.md");
    for row in [
        "| Game | Round | What | Who | Clock before that move | Referee's note |",
        "| 1 | 1 | loss on time | One | 0.138 s | White loses on time (41ms overrun) |",
        "| 2 | 2 | loss on time | Two | 0.138 s | Black loses on time (41ms overrun) |",
        "| 6 | 6 | loss on time | One | not in the saved game | time forfeit |",
        "| 7 | 7 | crash or disconnect | One |  | White disconnects |",
        "| not counted | 1 | loss on time | One | 0.138 s | White loses on time (41ms overrun) |",
    ] {
        assert!(summary.lines().any(|line| line == row), "{row}: {summary}");
    }
}
