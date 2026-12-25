#!/bin/bash
# The three v0.3 search steps and the ladder after them, unattended, by the rules
# in matches/README.md ("The plan for the v0.3 search steps"):
#
#   hopeless   step 1: skipping hopeless moves
#   history    step 2: the better history table
#   clock      step 3: better use of the clock
#   ladder     the next candidate, with every technique that has passed, against
#              Stockfish 19. Only if at least one of the three steps passed.
#   check      plays nothing. Says everything at once that is missing, and tries
#              step 0 of the plan as things stand. That takes a minute or two.
#   quick-check   the same without step 0. The evening queue asks this.
#
# usage:   scripts/run-v03-steps.sh <part> [<part> ...]
# example: scripts/run-v03-steps.sh hopeless history clock ladder
#
# The parts are played in the order given. What has been played is read from
# results/, so the parts may be run by separate commands, and an interrupted
# part carries on when the same command is run again. A part refuses to start
# before everything that comes before it in the plan has a result.
#
# All of this is played by a new frozen program, because the older ones do not have
# these techniques. scripts/net-common.sh names it (V03_BUILD). Before the first
# game it has to show that it plays exactly like the older program as long as the
# new techniques are off (step 0 of the plan).
#
# A match that was disturbed decides nothing, and neither does one that ended without
# a result. It is played once more at once, and the replay counts. If the replay
# decides nothing either, the part stops.
#
# Some results wait until somebody has looked at the match. What he decides goes into
# results/<match id>/decision.txt (matches/README.md, "When somebody has looked at a
# held result"). Then the same command goes on.
#
# How it ends (the exit code): 0 when everything asked for is finished, 1 when
# it has a reason not to go on, which is in the log, 2 when the words after its
# name are wrong. After 3 (git could not save the settings of a match) and 4 (a
# match could not be played to the end, or somebody wants the queue to stop) the same
# command can simply be run again.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
source scripts/play.sh
source scripts/net-common.sh

usage() {
    echo "usage: scripts/run-v03-steps.sh <part> [<part> ...]   parts: hopeless history clock ladder check quick-check" >&2
    exit 2
}
[ "$#" -ge 1 ] || usage
for part in "$@"; do
    case "$part" in
        hopeless | history | clock | ladder | check | quick-check) ;;
        *)
            echo "Unknown part '$part'." >&2
            usage
            ;;
    esac
done

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-v03-steps.sh" "$@"
fi

# ---- what plays, fixed by the plan

# scripts/net-common.sh begins with the program of the older plan and the five
# techniques that it has. They are needed here to read that plan's results.
OLDER_BUILD="$BUILD" OLDER_BUILD_SHA="$BUILD_SHA" OLDER_SWITCHES="$ALL_SWITCHES"
# From here on the shared functions mean the new program, and every settings file
# names all eight techniques, on or off.
BUILD="$V03_BUILD" BUILD_SHA="$V03_BUILD_SHA"
ALL_SWITCHES="$OLDER_SWITCHES UseHopelessMoves UseBetterHistory UseBetterClock"

# Calls a shared function that has to mean the older plan's program.
for_the_older_plan() { # <function> [<its arguments>]
    local BUILD="$OLDER_BUILD" BUILD_SHA="$OLDER_BUILD_SHA" ALL_SWITCHES="$OLDER_SWITCHES"
    "$@"
}

# The three steps in the plan's order of play, each as number:name:switch:seed.
STEPS="1:hopeless:UseHopelessMoves:311 2:history:UseBetterHistory:312 3:clock:UseBetterClock:313"
# Those of the older plan that come before them, and the one that may come later.
OLDER_STEPS="3:rfp:UseReverseFutility 5:see:UseSee"
ASPIRATION="v0.2-net-step4-aspiration"
FIRST_STEP="v0.3-step1-hopeless"
CLOCK_STEP="v0.3-step3-clock"
# model=logistic: the 0 and 20 are ordinary Elo, the same scale used everywhere
# else in this project.
SPRT_SETTINGS="elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic"

# How many positions `bench` looks at without a network and with every newer
# technique off. This number has been the same since v0.1.0.
PLAIN_BENCH="236965677"

# The clock rule keeps 0.2 seconds back, and 0.02 for the way of a move to the
# referee (crates/tal-core/src/timeman.rs). In milliseconds.
KEPT_BACK="220"

# The laptop was disturbed if the side without the new technique was slow: if in more
# than this share of the blocks of 20 games it searched this much fewer positions a
# second than in its fastest block.
MOST_SLOW_BLOCKS="0.10"
SLOW="0.20"

# Whoever wants the evening queue to stop makes this file (scripts/run-evening-queue.sh).
QUEUE_STOP="results/evening-queue.STOP"

# The plan, and every script that carries it out. All of them have to be in git, as
# they are here, before the first game.
RULES="matches/README.md scripts/run-v03-steps.sh scripts/net-common.sh scripts/play.sh scripts/env.sh
    scripts/run-match.sh scripts/summarize-match.py scripts/report-match.py scripts/read-decision.py"

# ---- checks before anything is played

check_date() {
    grep -q '^## The plan for the v0[.]3 search steps (fixed on [0-9]' matches/README.md ||
        stop "Refusing to run: in matches/README.md the heading of the plan for the v0.3 search steps has no date yet. A plan is fixed before its first game."
}

check_rules_in_git() {
    local file changed=""
    for file in $RULES; do
        in_git "$file" || changed="$changed $file"
    done
    [ -z "$changed" ] ||
        stop "Refusing to run: the plan and the scripts that carry it out must be in git, unchanged, before the first game. These are not:$changed"
}

check_fingerprint() {
    [ -n "$BUILD_SHA" ] ||
        stop "Refusing to run: the fingerprint (sha256) of the new frozen program is not filled in yet (V03_BUILD_SHA in scripts/net-common.sh)."
}

# A program that was frozen too early would not have the new techniques.
check_techniques() {
    local listed switch
    listed="$("$BUILD" uci </dev/null 2>/dev/null || true)"
    for switch in $ALL_SWITCHES; do
        grep -q "^option name $switch type check " <<<"$listed" ||
            stop "Refusing to run: $BUILD has no option $switch. It was built from an older state of the project."
    done
}

check_new_program() {
    check_fingerprint
    check_program
    check_techniques
}

# ---- how a match of a step ended

# Besides the results of `outcome_as_played` in scripts/net-common.sh there are these.
# With the first two a match decides nothing. By the plan it is played once more.
DISTURBED="DISTURBED"
NO_RESULT="NO RESULT"
# A PASS that never switches the technique on.
SHOWED_A_BUG="HELD (crash or illegal move before the replay)"
RAN_DOWN="HELD (the new rule had let the clock run down)"
# A PASS that waits until somebody has looked at the match, like $MISCOUNTED.
MISCOUNTED_AND_LATE="HELD (count of games disagrees, and losses on time have to be judged)"
REPEATS_OWED="HELD (positions have to be repeated)"
UNEXPLAINED="HELD (a loss on time that nobody can judge)"

# The side without the new technique (engine 2) is the same program as before. So if
# something is wrong with that side, the laptop was disturbed. There are two signs.
# This is the first: it lost more games on time or by a crash than
# $MOST_LOST_ON_TIME. Says nothing if it did not. What goes wrong on the other side
# may be the fault of the new technique, so it never makes a match disturbed.
lost_by_the_old_side() { # <match id>
    python3 -I - "results/$1/summary.json" "$MOST_LOST_ON_TIME" <<'PYTHON'
import json
import sys

summary = json.load(open(sys.argv[1]))
most = int(sys.argv[2])
kinds = [p["kind"] for p in summary["problems"] if p["engine"] == summary["engine2"]]
on_time = kinds.count("loss on time")
crashes = kinds.count("crash or disconnect")
if on_time + crashes > most:
    print(f"The side without the new technique lost {on_time} games on time and {crashes} by a crash (more than {most} in all)")
PYTHON
}

# The second sign: that side was slow. scripts/report-match.py works out how many
# positions it searched in a second, in every block of 20 games. The first word here
# is the answer, and the rest says why:
#   SLOW      it was slow in too many blocks (see $MOST_SLOW_BLOCKS)
#   STEADY    it was not
#   UNKNOWN   nobody can tell from the saved games. Then this sign is not there.
speed_of_the_old_side() { # <match id>
    python3 -I - "$1" "$MOST_SLOW_BLOCKS" "$SLOW" <<'PYTHON'
import json
import subprocess
import sys

match, most_slow_blocks, slow = sys.argv[1], float(sys.argv[2]), float(sys.argv[3])
command = [sys.executable, "-I", "scripts/report-match.py", "--json", "--speed-only", match]
report = subprocess.run(command, capture_output=True, text=True)
if report.returncode != 0:
    print("UNKNOWN scripts/report-match.py could not work it out")
    sys.exit()
speed = json.loads(report.stdout)[0]["speed"]
engine = json.load(open(f"results/{match}/summary.json"))["engine2"]

# Whole blocks only. A few games alone can be fast or slow by chance.
size = speed["games_in_a_block"]
speeds = [b["engines"][engine]["speed"] for b in speed["blocks"] if b["last_game"] - b["first_game"] + 1 == size]
speeds = [s for s in speeds if s]
if len(speeds) < 2:
    print("UNKNOWN the saved games do not say")
    sys.exit()
fastest = max(speeds)
slow_blocks = sum(s < (1 - slow) * fastest for s in speeds)
if slow_blocks > most_slow_blocks * len(speeds):
    print(f"SLOW in {slow_blocks} of {len(speeds)} blocks of {size} games it was more than {slow:.0%} slower than in its fastest block")
else:
    print(f"STEADY its slowest block of {size} games was {1 - min(speeds) / fastest:.0%} slower than its fastest")
PYTHON
}

# Why a match was disturbed. Says nothing if it was not.
why_disturbed() { # <match id>
    local lost speed
    lost="$(lost_by_the_old_side "$1")"
    speed="$(speed_of_the_old_side "$1")"
    case "$speed" in
        SLOW*) echo "${lost:+$lost. }The side without the new technique was slow: ${speed#SLOW }" ;;
        *) echo "$lost" ;;
    esac
}

# What shows a bug, and not a busy laptop: an illegal move by either side, or a crash
# of the side with the new technique. This counts them.
bugs_in() { # <match id>
    field "results/$1/summary.json" "sum(1 for p in v['problems'] if p['kind'] == 'illegal move' or p['kind'] != 'loss on time' and p['engine'] == v['engine1'])"
}

# The plan's extra rule for the clock step. What decides is how much time the side
# with the new clock rule had left when it began the moves that came too late.
# scripts/summarize-match.py has worked that out for every loss on time. The first
# word here is the answer, and then come the games:
#   NONE      it lost no game on time
#   LOW       at least once it had less than $KEPT_BACK left. So the rule had let
#             the clock run down into the time that it is meant to keep back.
#   UNKNOWN   the saved games do not always say how much it had left
#   ENOUGH    it always had $KEPT_BACK or more left
late_moves() { # <match id>
    python3 -I - "results/$1/summary.json" "$KEPT_BACK" <<'PYTHON'
import json
import sys

summary = json.load(open(sys.argv[1]))
kept_back = int(sys.argv[2])
late = [p for p in summary["problems"] if p["engine"] == summary["engine1"] and p["kind"] == "loss on time"]
left = [p.get("clock_before_move_ms") for p in late]
if not late:
    answer = "NONE"
elif any(ms is not None and ms < kept_back for ms in left):
    answer = "LOW"
elif None in left:
    answer = "UNKNOWN"
else:
    answer = "ENOUGH"
games = [f"round {p['round']} ({'not in the saved game' if ms is None else f'{ms / 1000:.3f} seconds'})" for p, ms in zip(late, left)]
print(answer, ", ".join(games))
PYTHON
}

# What the plan makes of one match of a step, looked at alone. Afterwards
#   RESULT   is how it ended
#   WHY      says why, if it decides nothing
#   LATE     is the answer of late_moves, for the clock step
judge() { # <match id>
    WHY="" LATE=""
    if [ -f "results/$1/SPOILED" ]; then
        RESULT="$NO_RESULT" WHY="$(head -1 "results/$1/SPOILED" | sed 's/[.]$//')"
        return 0
    fi
    RESULT="$(outcome_as_played "$1")"
    [ "$RESULT" != "NOT PLAYED" ] || return 0
    if ! program_on_record "$1" || ! network_on_record "$1" 1 "$KEPT_NET" "$KEPT_SHA" ||
        ! network_on_record "$1" 2 "$KEPT_NET" "$KEPT_SHA"; then
        RESULT="NOT OURS"
        return 0
    fi
    case "$1" in "$CLOCK_STEP"*) LATE="$(late_moves "$1")" ;; esac

    WHY="$(why_disturbed "$1")"
    if [ -n "$WHY" ]; then
        RESULT="$DISTURBED"
        return 0
    fi
    case "$RESULT:$LATE" in
        "ENDED TOO EARLY:"*) RESULT="$NO_RESULT" WHY="It ended without a decision, but not all its games were played" ;;
        "PASS:LOW"* | "$MISCOUNTED:LOW"*) RESULT="$RAN_DOWN" ;;
        "PASS:ENOUGH"*) RESULT="$REPEATS_OWED" ;;
        "PASS:UNKNOWN"*) RESULT="$UNEXPLAINED" ;;
        "$MISCOUNTED:"*)
            # By the plan somebody may accept this only if interruptions explain it.
            # Otherwise the match has no result.
            WHY="$(python3 -I scripts/read-decision.py --count "results/$1")"
            if [ -n "$WHY" ]; then
                RESULT="$NO_RESULT" WHY="It says PASS, but our count of the games does not agree with the referee's: $WHY"
            else
                case "$LATE" in ENOUGH* | UNKNOWN*) RESULT="$MISCOUNTED_AND_LATE" ;; esac
            fi
            ;;
    esac
}

# ---- how a step ended

# What the plan makes of a step. Afterwards
#   RESULT     is how it ended. It is PASS only if the technique is on from here on.
#   COUNTS     is the match that this comes from: the step's match or, if that one
#              decides nothing, its replay
#   AGAIN      is $DISTURBED or $NO_RESULT if the step's match decides nothing, and
#              otherwise empty. WHY_AGAIN says why, and LATE_BEFORE is its late_moves.
#   LATE       is the answer of late_moves for the match that counts
#   DECISION   and SAID are what somebody has decided, see find_decision
#   WAITING    says why there is no final result yet. It is empty if there is one.
# The network has to be known before (find_network).
find_step_result() { # <match id of the step>
    local kept_back=""
    COUNTS="$1" AGAIN="" WHY_AGAIN="" LATE_BEFORE="" DECISION="" SAID="" WAITING=""
    judge "$1"
    case "$RESULT" in
        "$DISTURBED" | "$NO_RESULT")
            AGAIN="$RESULT" WHY_AGAIN="$WHY" LATE_BEFORE="$LATE"
            COUNTS="$1-replay"
            judge "$COUNTS"
            ;;
    esac

    case "$RESULT" in
        PASS | "$MISCOUNTED" | "$MISCOUNTED_AND_LATE" | "$REPEATS_OWED" | "$UNEXPLAINED")
            # A bug that showed in the first match is not forgotten, however clean the
            # replay was. (A match that is spoiled has no summary to look at.) A clock
            # that had run down is one too, but not in a disturbed match: on a busy
            # laptop every move can take longer than the rule had planned.
            if [ -n "$AGAIN" ] && [ -f "results/$1/summary.json" ] && [ "$(bugs_in "$1")" != "0" ]; then
                RESULT="$SHOWED_A_BUG"
            else
                case "$AGAIN:$LATE_BEFORE" in "$NO_RESULT:LOW"*) RESULT="$RAN_DOWN" ;; esac
            fi
            ;;
    esac

    case "$RESULT" in
        PASS | FAIL | "NO DECISION" | "$UNCLEAN" | "$RAN_DOWN" | "$SHOWED_A_BUG") return 0 ;;
        "NOT PLAYED")
            WAITING="${AGAIN:+$1 decides nothing ($AGAIN), and }$COUNTS has not been played to the end"
            return 0
            ;;
        "NOT OURS")
            WAITING="by results/$COUNTS/versions.txt, $COUNTS was not played by $BUILD (sha256 $BUILD_SHA) with $KEPT_NET (sha256 $KEPT_SHA) on both sides"
            return 0
            ;;
        "$DISTURBED" | "$NO_RESULT")
            WAITING="$1 decides nothing ($AGAIN), and neither does its replay ($RESULT. $WHY). The cause has to be found"
            ;;
        "$MISCOUNTED" | "$MISCOUNTED_AND_LATE" | "$REPEATS_OWED" | "$UNEXPLAINED")
            WAITING="$COUNTS says: $RESULT. Until somebody has looked at that match, nobody knows whether its technique is on"
            ;;
        *) stop "Cannot read the result of $COUNTS (it says: $RESULT)." ;;
    esac

    # This waits until somebody has looked. Has he?
    [ "$1" != "$CLOCK_STEP" ] || kept_back="$KEPT_BACK"
    find_decision "$COUNTS" $kept_back
    case "$RESULT:$DECISION" in
        *:off) RESULT="$SET_ASIDE" WAITING="" ;;
        "$DISTURBED:accepted" | "$NO_RESULT:accepted")
            DECISION="refused" SAID="a match that decides nothing cannot be accepted"
            ;;
        *:accepted) RESULT="PASS" WAITING="" ;;
    esac
    [ "$DECISION" != "refused" ] || WAITING="$WAITING (results/$COUNTS/decision.txt does not count: $SAID)"
}

# ---- what comes before a part

# The network of all three steps and of the ladder is the one that is kept when the
# settings of step 1 are written. After that, those settings say which one it is.
# Afterwards KEPT_NET is the network and KEPT_SHA its sha256.
find_network() { # <part>
    local conf="matches/$FIRST_STEP.conf"
    if [ "$1" = "hopeless" ] && [ ! -f "$conf" ]; then
        find_kept_network
        [ -n "$KEPT" ] || stop "Step 1 waits: $WAITING."
        say_if_passed_over
    else
        [ "$1" = "hopeless" ] || in_git "$conf" ||
            stop "$conf must be in git, unchanged: it says which network plays. If step 1 has not been played yet, play it first: scripts/run-v03-steps.sh hopeless"
        KEPT_NET="$(sed -nE 's/^ENGINE1_OPTIONS=.* option[.]EvalFile=([^ ]+) .*/\1/p' "$conf")"
        KEPT_SHA="$(sed -nE 's/^# .* Network sha256: ([0-9a-f]{64})$/\1/p' "$conf")"
        in_git "$KEPT_NET" && [ "$(sha256 "$KEPT_NET")" = "$KEPT_SHA" ] ||
            stop "Refusing to run: the network that $conf names must be in git, unchanged: $KEPT_NET (sha256 $KEPT_SHA)."
    fi
    PLAYERS="$KEPT_NET=$KEPT_SHA $BUILD=$BUILD_SHA"
}

# For the log, after find_kept_network.
say_if_passed_over() {
    [ -z "$PASSED_OVER" ] ||
        say "These steps are played with $KEPT_NET, the network that was kept before: network $PASSED_OVER. So nothing has been shown for its network."
}

# Goes through everything that comes before a part in the plan, and stops if
# anything there has no final result. Afterwards ON is the switches of the
# techniques that have passed, and PASSED the names of the v0.3 steps among them.
go_through_the_plan() { # <part that comes next>
    local step number name switch seed result
    ON="$JOIN_SWITCHES" PASSED=""

    result="$(outcome "$JOIN_ID")"
    say_decision "$JOIN_ID"
    case "$result" in
        PASS) ;;
        "NOT PLAYED") stop "The join has no result yet. Play it first: scripts/run-v02-net.sh join" ;;
        "$MISCOUNTED" | "ENDED TOO EARLY")
            stop "The join has no final result (it says: $result). The v0.3 steps wait until somebody has looked at that match. What he decides goes into results/$JOIN_ID/decision.txt."
            ;;
        *) stop "The join did not pass (it says: $result). By the plan none of the v0.3 steps is played then." ;;
    esac

    for step in $OLDER_STEPS; do
        IFS=: read -r number name switch <<<"$step"
        result="$(outcome "v0.2-net-step$number-$name")"
        say_decision "v0.2-net-step$number-$name"
        case "$result" in
            PASS) ON="$ON $switch" ;;
            FAIL | "NO DECISION" | "$UNCLEAN" | "$SET_ASIDE") ;;
            "NOT PLAYED") stop "Step $number of the older plan ($name) comes before the v0.3 steps and has no result yet. Play it first: scripts/run-v02-net.sh $name" ;;
            *) stop "Step $number of the older plan ($name) comes before the v0.3 steps, and it says: $result. Until somebody has looked at that match, nobody knows whether $switch is on. What he decides goes into results/v0.2-net-step$number-$name/decision.txt." ;;
        esac
    done

    find_network "$1"

    for step in $STEPS; do
        IFS=: read -r number name switch seed <<<"$step"
        if [ "$name" = "$1" ]; then
            break
        fi
        find_step_result "v0.3-step$number-$name"
        [ -z "$WAITING" ] || stop "Step $number ($name) comes before '$1' in the plan and has no final result: $WAITING."
        say_what_was_decided "$COUNTS"
        if [ "$RESULT" = "PASS" ]; then
            ON="$ON $switch" PASSED="$PASSED $name"
        fi
    done
}

# Step 4 of the older plan (aspiration windows) may be played before the v0.3 steps
# or after them. If it has passed, it is on. But it can pass while a match of
# this plan is cut short, and the settings of a match are never changed once they
# are written. So a match that has its settings keeps what they say.
add_aspiration() { # <settings file>
    local says state="off here"
    says="$(outcome "$ASPIRATION")"
    say_decision "$ASPIRATION"
    if [ "$says" = "PASS" ]; then
        if [ ! -f "$1" ] || grep -q "option.UseAspiration=true" "$1"; then
            ON="$ON UseAspiration" state="on here"
        else
            state="off here all the same, because the settings of this match were written before that"
        fi
    fi
    say "Step 4 of the older plan (aspiration windows) says: $says. So that technique is $state."
}

# ---- step 0

# The number of positions that `bench` looks at. It searches twelve fixed positions,
# always in the same way. So this number is a fingerprint of how a program searches.
bench_total() { # <program> [<commands for it to carry out before that> ...]
    local program="$1"
    shift
    { "$program" "$@" bench 2>/dev/null || true; } | sed -nE 's/^total ([0-9]+) nodes$/\1/p'
}

# Step 0 of the plan: as long as the new techniques are off, the new program must
# search exactly like the older one. Otherwise nothing is played.
run_step_0() { # [<file to write the numbers into>]
    local switch value commands older new older_net new_net
    for_the_older_plan check_program
    commands=("setoption name EvalFile value $KEPT_NET")
    for switch in $OLDER_SWITCHES; do
        case " $ON " in *" $switch "*) value="true" ;; *) value="false" ;; esac
        commands+=("setoption name $switch value $value")
    done
    say "step 0: comparing the new program with the older one, without games. This takes a minute or two."
    older="$(bench_total "$OLDER_BUILD")"
    new="$(bench_total "$BUILD")"
    older_net="$(bench_total "$OLDER_BUILD" "${commands[@]}")"
    new_net="$(bench_total "$BUILD" "${commands[@]}")"
    {
        echo "Step 0 of the plan for the v0.3 search steps (matches/README.md), $(date '+%Y-%m-%d %H:%M:%S')."
        echo "How many positions \"bench\" looked at:"
        echo
        printf '%-42s%-16s%s\n' "" "older program" "new program" \
            "no network, no newer technique" "${older:-no answer}" "${new:-no answer}" \
            "kept network, techniques that had passed" "${older_net:-no answer}" "${new_net:-no answer}"
        echo
        echo "older program: $OLDER_BUILD sha256 $OLDER_BUILD_SHA"
        echo "new program:   $BUILD sha256 $BUILD_SHA"
        echo "kept network:  $KEPT_NET sha256 $KEPT_SHA"
        echo "techniques:    ${ON:-none}"
    } >"${1:-/dev/null}"
    [ "$older" = "$PLAIN_BENCH" ] && [ "$new" = "$PLAIN_BENCH" ] ||
        stop "Step 0 failed: without a network, bench must give $PLAIN_BENCH. $OLDER_BUILD gave ${older:-no answer}, $BUILD gave ${new:-no answer}. Nothing is played until the cause is found."
    [ -n "$older_net" ] && [ "$older_net" = "$new_net" ] ||
        stop "Step 0 failed: with $KEPT_NET and the techniques that have passed (${ON:-none}), $OLDER_BUILD gave ${older_net:-no answer} and $BUILD gave ${new_net:-no answer}. They must be equal. Nothing is played until the cause is found."
    say "step 0 finished: both programs look at the same positions ($new without a network, $new_net with $KEPT_NET and ${ON:-none of the techniques}).${1:+ See $1}"
}

# ---- one step

step_text() { # <number> <match id> <name> <switch> <seed>
    cat <<CONF
# v0.3 step $1: does $4 make Tal stronger? Sequential test
# (SPRT). Rules: matches/README.md, "The plan for the v0.3 search steps". The
# same program and the same network are on both sides.
# Switches that passed before this step are on for both sides: $ON
# Written by scripts/run-v03-steps.sh. Network sha256: $KEPT_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=$2
ENGINE1_NAME=Tal-net-with-$3
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$(options_for "$KEPT_NET" "$ON $4")"
ENGINE2_NAME=Tal-net-without-$3
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$(options_for "$KEPT_NET" "$ON")"
TC=8+0.08
ROUNDS=2000
CONCURRENCY=2
SEED=$5
BOOK=openings/8moves_v3.pgn
SPRT="$SPRT_SETTINGS"
CONF
}

# The settings of the replay of a step whose match decides nothing (see AGAIN).
step_replay_text() { # <match id> <its settings file> <seed of the replay> <text of its settings>
    local why="that match was disturbed" same="Same engines, options, time, seed and openings. Only the name differs."
    if [ "$AGAIN" = "$NO_RESULT" ]; then
        why="that match has no result" same="Same engines, options and time. The seed is another one, so the openings are others too."
    fi
    cat <<CONF
# REPLAY of $1 ($2).
# $same
# Why: $why. $WHY_AGAIN.
# By the plan it decides nothing. This replay counts, whatever its result.
# Rules: matches/README.md, "The plan for the v0.3 search steps".
CONF
    sed -n -e "s/^MATCH_ID=.*/&-replay/" -e "s/^SEED=.*/SEED=$3/" -e '/^# Written by /,$p' <<<"$4"
}

# Plays a match of a step, or carries on with it. If it is spoiled, it can never be
# played to the end. Then the plan says what comes next.
play_unless_spoiled() { # <settings file> <match id>
    [ -f "results/$2/SPOILED" ] || play_ours "$1" "$2" "$KEPT_NET" "$KEPT_SHA" "$KEPT_NET" "$KEPT_SHA"
}

# By the plan a match that decides nothing is played once more: with the same seed if
# it was disturbed, and with 1000 added to it if it has no result.
play_the_replay() { # <match id> <its settings file> <its seed> <text of its settings>
    local seed="$3" same="the same settings and seed" says="" s="results/$1/summary.json"
    if [ "$AGAIN" = "$NO_RESULT" ]; then
        seed=$(($3 + 1000)) same="the same settings but seed $seed"
    fi
    [ ! -f "$s" ] || says=", which says $(outcome_as_played "$1") after $(games "$s") games, $(problems "$s")"
    say "$AGAIN: $1$says. $WHY_AGAIN. By the plan it decides nothing. The match is played once more, with $same, as $1-replay. That one counts, whatever its result."
    case "$LATE_BEFORE" in
        "" | NONE*) ;;
        *) say "$1 decides nothing, but the side with the new clock rule lost on time there. This is how much time it had left when it began the move: ${LATE_BEFORE#* }" ;;
    esac
    # A replay can take as long as the match itself. Whoever has asked the evening
    # queue to stop does not want to wait for that.
    if [ -e "$QUEUE_STOP" ] && [ ! -f "results/$1-replay/DONE" ]; then
        say "$QUEUE_STOP is there, so the replay is not played now. Without that file the same command goes on with it."
        exit 4
    fi
    settings "matches/$1-replay.conf" <<<"$(step_replay_text "$1" "$2" "$seed" "$4")"
    play_unless_spoiled "matches/$1-replay.conf" "$1-replay"
}

# What the plan owes after step 1 did not pass. That cannot be played here.
say_if_step_1b_is_owed() {
    find_step_result "$FIRST_STEP"
    case "$RESULT" in
        FAIL | "NO DECISION")
            say "OWED: step 1b, because step 1 says: $RESULT. By the plan futility pruning is then tested alone (seed 314), after step 3. The program has no switch for it yet. So that needs the switch, a new frozen program and step 0 again. This script does not play it."
            ;;
    esac
}

# The log's lines about a step that has just been played.
report_step() { # <number> <name>
    local what="step $1 ($2)" s="results/$COUNTS/summary.json" games="${LATE#* }" speed passed look
    if [ -f "$s" ]; then
        speed="$(speed_of_the_old_side "$COUNTS")"
        say "$what finished: $RESULT after $(games "$s") games, $(problems "$s")"
        say "$what: speed of the side without the new technique: ${speed#* }"
    fi
    case "$LATE" in
        "" | NONE*) ;;
        *) say "$what: losses on time by the side with the new clock rule, and how much time it had left when it began the move: $games" ;;
    esac
    say_what_was_decided "$COUNTS"
    passed="$what passed on the evidence score but is HELD"
    look="Somebody has to look at it. What he decides goes into results/$COUNTS/decision.txt (matches/README.md, \"When somebody has looked at a held result\")."
    case "$RESULT" in
        PASS) say "$what is accepted: on for both sides from here on. (One of three tests in this plan. Each has a 5% chance of passing a technique that does nothing.)" ;;
        FAIL | "NO DECISION" | "$SET_ASIDE") say "$what is not accepted and stays off." ;;
        "$UNCLEAN") say "$passed, not accepted: there was a crash or an illegal move. It stays off. Needs a look." ;;
        "$SHOWED_A_BUG") say "$passed, not accepted: in the match before the replay there was an illegal move, or the side with the new technique crashed. A busy laptop does not explain that. It stays off until the cause is found." ;;
        "$RAN_DOWN") say "$passed for good: with less than 0.22 seconds left, the new rule had let the clock run down. It stays off, and by the plan this pass never counts later. A repaired rule is a new test, the second and last one, with its own line in matches/README.md." ;;
        "$MISCOUNTED" | "$MISCOUNTED_AND_LATE" | "$REPEATS_OWED" | "$UNEXPLAINED") say "$passed, neither accepted nor off. $look" ;;
        *) stop "Stopping: $WAITING. $look" ;;
    esac
    # What is open about a pass that waits. It can be more than one thing.
    case "$RESULT" in "$MISCOUNTED" | "$MISCOUNTED_AND_LATE")
        say "$what: our count of the games does not agree with the referee's. By the plan the pass can still be accepted: the match was interrupted, and the two counts are not further apart than that explains." ;;
    esac
    case "$RESULT:$LATE" in "$MISCOUNTED_AND_LATE:"* | "$REPEATS_OWED:"* | "$UNEXPLAINED:"*)
        say "$what: OWED by the plan: give Tal the position before each of these moves again, 100 times, with the same time on the clock ($games, in results/$COUNTS/games.pgn). If no answer comes too late, the pass counts. If one does, Tal has a bug and the technique stays off. This script does not do that." ;;
    esac
    case "$RESULT:$LATE" in "$MISCOUNTED_AND_LATE:UNKNOWN"* | "$UNEXPLAINED:"*)
        say "$what: a saved game does not say how much time was left. Somebody has to find that out first. Less than 0.22 seconds would mean that the pass never counts." ;;
    esac
}

run_step() { # <step name>
    local step number name switch seed id conf text
    for step in $STEPS; do
        IFS=: read -r number name switch seed <<<"$step"
        if [ "$name" = "$1" ]; then
            break
        fi
    done
    id="v0.3-step$number-$name"
    conf="matches/$id.conf"
    go_through_the_plan "$name"
    add_aspiration "$conf"
    if [ "$id" = "$FIRST_STEP" ] && [ ! -f "results/$id/match.conf" ]; then
        check_date
        check_rules_in_git
        run_step_0 "results/v0.3-step0-bench.txt"
    fi

    text="$(step_text "$number" "$id" "$name" "$switch" "$seed")"
    settings "$conf" <<<"$text"
    play_unless_spoiled "$conf" "$id"
    find_step_result "$id"
    if [ -n "$AGAIN" ]; then
        play_the_replay "$id" "$conf" "$seed" "$text"
        find_step_result "$id"
    fi
    report_step "$number" "$name"
    # Step 1b comes after step 3, so the last step says it once more.
    case "$name" in hopeless | clock) say_if_step_1b_is_owed ;; esac
}

# ---- the ladder of the next candidate

NEXT_CANDIDATE="Tal-v0.3-candidate"
next_ladder_match() { echo "v0.3c-vs-sf19-elo$1-fast"; }             # <level>
next_ladder_conf() { echo "matches/v0.3c-ladder-sf$1-fast.conf"; }   # <level>

next_ladder_text() { # <level> <the last match of the last candidate's ladder>
    cat <<CONF
# The next candidate's ladder: 200 games against Stockfish 19 with its strength
# dial at $1. Same time, seed and openings as the last candidate's ladder, which
# ended with $2 (results/$2/match.conf).
# Rules: matches/README.md, "The plan for the v0.3 search steps".
# The next candidate is the frozen program with the network of the three steps
# and every technique that has passed: $ON
# Written by scripts/run-v03-steps.sh. Network sha256: $KEPT_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
CONF
    stockfish_settings "$(next_ladder_match "$1")" "$NEXT_CANDIDATE" "$KEPT_NET" "$ON" "$1"
}

run_ladder() {
    local first last level text difference
    go_through_the_plan ladder
    if [ -z "$PASSED" ]; then
        say "The ladder of the next candidate is not played: none of the three v0.3 steps passed, so there is no next candidate."
        return 0
    fi
    # It begins where the last candidate's ladder stopped.
    for_the_older_plan find_candidate
    for_the_older_plan find_last_level
    [ -n "$LAST_LEVEL" ] ||
        stop "The next candidate's ladder begins where the last candidate's ladder stopped, and that one has no last level yet: $WAITING."
    first="$LAST_LEVEL" last="$COUNTS"
    check_opponent "results/$last" "the two candidates could not be compared"
    add_aspiration "$(next_ladder_conf "$first")"

    for level in $LADDER_LEVELS; do
        [ "$level" -ge "$first" ] || continue
        text="$(next_ladder_text "$level" "$last")"
        play_against_stockfish "$(next_ladder_conf "$level")" "$(next_ladder_match "$level")" "next candidate's ladder, level $level" "$KEPT_NET" "$KEPT_SHA" "$text"
        [ -n "$COUNTS" ] || stop "Stopping: $WAITING."
        if [ "$level" = "$first" ]; then
            difference="The network is the same, so a real difference is a code change."
            [ "$KEPT_NET" = "$NET" ] ||
                difference="The networks differ too, so a real difference is training and code change together."
            say "At $level both candidates played the same match: the last one scored $(score_of "$last") ($last), the next one $(score_of "$COUNTS") ($COUNTS). $difference But 200 games each leave wide margins: nothing is claimed beyond the 95% intervals in the two summaries."
        fi
        case "$(above_limit "$COUNTS")" in
            True) ;;
            False)
                say "Score is not above $CONTINUE_ABOVE, so the next candidate's ladder stops at $level."
                return 0
                ;;
            *) stop "Cannot read the score of $COUNTS." ;;
        esac
    done
    say "The next candidate scored above $CONTINUE_ABOVE at every level. The ladder ends at $level: the plan has no higher level."
}

# ---- the check that plays nothing

# Says everything at once that somebody has to put right. Each question is asked in
# brackets of its own, so that a "no" does not end the script.
run_check() { # <check or quick-check>
    local missing=""
    if [ "$1" = "check" ]; then
        # Step 0 would slow down a match that is being played.
        check_no_match_is_running
    fi
    (check_date) || missing="yes"
    (check_rules_in_git) || missing="yes"
    if [ -n "$BUILD_SHA" ]; then
        (check_program && check_techniques) || missing="yes"
    else
        (check_fingerprint) || missing="yes"
        [ -x "$BUILD" ] || say "Frozen build not found: $BUILD. To make it: scripts/build-release.sh ${BUILD#builds/tal-}"
    fi
    (for_the_older_plan check_program) || missing="yes"
    [ -x "$FASTCHESS" ] || { say "Not found: $FASTCHESS, the referee." && missing="yes"; }
    (check_opponent "$LADDER_REFERENCE" "the next candidate's ladder would not be the match of the last one") || missing="yes"

    # What is still to be played is not missing. It is only said here.
    say "What these steps wait for: the join says $(outcome "$JOIN_ID"), step 3 (rfp) $(outcome "v0.2-net-step3-rfp"), step 5 (see) $(outcome "v0.2-net-step5-see"). Step 4 (aspiration) may come later. It says $(outcome "$ASPIRATION"), and the technique is on only after a PASS."
    if [ -f "matches/$FIRST_STEP.conf" ]; then
        (find_network check && say "The network of these steps, by the settings of step 1: $KEPT_NET.") || missing="yes"
    else
        (find_kept_network && say_if_passed_over && say "The kept network as things stand: ${KEPT_NET:-not known, because $WAITING}.") || missing="yes"
    fi

    if [ "$1" = "quick-check" ]; then
        say "Step 0 was not tried. To try it before the first match: scripts/run-v03-steps.sh check"
    elif [ -n "$missing" ]; then
        say "Step 0 was not tried, because something is missing."
    else
        (try_step_0) || missing="yes"
    fi
    [ -z "$missing" ] || stop "Not everything is there. The lines above say what is missing."
}

# Step 0 with the network that is the kept one now, and the techniques that have
# passed by now. Before the first game it is asked again.
try_step_0() {
    local step number name switch
    if [ -f "matches/$FIRST_STEP.conf" ]; then
        find_network check
    else
        find_kept_network
        if [ -z "$KEPT" ]; then
            say "Step 0 was not tried, because the kept network is not known."
            return 0
        fi
    fi
    ON=""
    [ "$(outcome "$JOIN_ID")" != "PASS" ] || ON="$JOIN_SWITCHES"
    for step in $OLDER_STEPS 4:aspiration:UseAspiration; do
        IFS=: read -r number name switch <<<"$step"
        [ "$(outcome "v0.2-net-step$number-$name")" != "PASS" ] || ON="$ON $switch"
    done
    run_step_0
}

# ---- play the parts that were asked for

for part in "$@"; do
    case "$part" in
        check | quick-check)
            run_check "$part"
            continue
            ;;
    esac
    check_new_program
    check_no_match_is_running
    case "$part" in
        ladder) run_ladder ;;
        *) run_step "$part" ;;
    esac
done
say "run-v03-steps.sh finished: $*"
