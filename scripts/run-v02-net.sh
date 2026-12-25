#!/bin/bash
# The search steps on top of the kept network, unattended, by the rules in
# matches/README.md ("The plan for the search steps on top of the network"):
#
#   join        null-move pruning and late-move reductions, both on against
#               both off, with the network on both sides
#   ladder      the candidate against Stockfish 19 set to 2200, then upwards
#               for as long as it scores above 70%
#   pair        the network alone, with no technique on, in the ladder's match
#               at 2200. Only if the join passed: otherwise that match has been
#               played already, by the ladder.
#   rfp         step 3: reverse futility pruning
#   see         step 5: static exchange evaluation
#   aspiration  step 4: aspiration windows
#   check       plays nothing. Looks whether all that the other parts need is
#               there and is the right thing.
#
# usage:   scripts/run-v02-net.sh <part> [<part> ...]
# example: scripts/run-v02-net.sh join ladder rfp see
#
# The parts are played in the order given. What has been played is read from
# results/, so the parts may be run by separate commands, and an interrupted
# part carries on when the same command is run again. A part refuses to start
# before the parts it depends on have a result.
#
# A match against Stockfish that was disturbed (Stockfish lost more than 4 games
# on time, or crashed) decides nothing. It is played once more at once, and the
# replay counts. If that one was disturbed too, the part stops.
#
# How it ends (the exit code): 0 when everything asked for is finished, 1 when
# it has a reason not to go on, which is in the log. After 3 (git could not
# save the settings of a match) and 4 (a match could not be played to the end)
# the same command can simply be run again.
#
# Every match here has the same frozen program and the same kept network on
# both sides (against Stockfish: on Tal's side). Nothing here tests the network
# again. The settings file for each match is written and committed just
# before it is played, because it depends on what passed before it; the rules
# for writing it are fixed here, in scripts/net-common.sh and in
# matches/README.md, in advance.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
source scripts/play.sh
source scripts/net-common.sh

usage() {
    echo "usage: scripts/run-v02-net.sh <part> [<part> ...]   parts: join ladder pair rfp see aspiration check" >&2
    exit 2
}
[ "$#" -ge 1 ] || usage
for part in "$@"; do
    case "$part" in
        join | ladder | pair | rfp | see | aspiration | check) ;;
        *)
            echo "Unknown part '$part'." >&2
            usage
            ;;
    esac
done

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-v02-net.sh" "$@"
fi

# ---- what plays, fixed by the plan

# The network and the program are named in scripts/net-common.sh.
PLAYERS="$NET=$NET_SHA $BUILD=$BUILD_SHA"
# model=logistic: the 0 and 20 are ordinary Elo, the same scale used everywhere
# else in this project.
SPRT_SETTINGS="elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic"
# The three steps in the plan's order of play, each as number:name:switch:seed.
STEPS="3:rfp:UseReverseFutility:303 5:see:UseSee:305 4:aspiration:UseAspiration:304"

# ---- checks before anything is played

check_program
check_first_network
# Only a network that its own test kept plays here.
was_kept 1 ||
    stop "Refusing to run: results/net-a1-verdict.txt does not say that the network of attempt 1 was kept."
check_no_match_is_running

# The switches that are on for both sides when a step plays: the joined ones,
# and every step that passed before it in the plan's order.
accepted_before() { # <step name>
    local out="" step number name switch seed
    if [ "$(outcome "$JOIN_ID")" = "PASS" ]; then
        out="$JOIN_SWITCHES"
    fi
    for step in $STEPS; do
        IFS=: read -r number name switch seed <<<"$step"
        if [ "$name" = "$1" ]; then
            break
        fi
        if [ "$(outcome "v0.2-net-step$number-$name")" = "PASS" ]; then
            out="$out $switch"
        fi
    done
    echo "${out# }"
}

# One line for the log about a sequential test that has just been played.
report_test() { # <match id> <what it was>
    local s="results/$1/summary.json" verdict
    verdict="$(outcome "$1")"
    say "$2 finished: $verdict after $(games "$s") games, $(problems "$s")"
    say_decision "$1"
    case "$verdict" in
        PASS) say "$2 is accepted: on for both sides from here on." ;;
        "$UNCLEAN") say "$2 passed on the evidence score but is HELD, not accepted: there was a crash or an illegal move. Needs a look." ;;
        "$MISCOUNTED") say "$2 passed on the evidence score but is HELD, neither accepted nor off: our count of the games does not agree with the referee's. Needs a look." ;;
        FAIL | "NO DECISION" | "$SET_ASIDE") say "$2 is not accepted and stays off." ;;
        "ENDED TOO EARLY") stop "$2 ended without a decision, but not all its games were played. That is no result. Needs a look." ;;
        *) stop "Cannot read the result of $1 (it says: $verdict)." ;;
    esac
}

# ---- the join

run_join() {
    settings "matches/$JOIN_ID.conf" <<CONF
# The join: do null-move pruning and late-move reductions make Tal stronger
# when it plays with the network? Both on against both off, the network on
# both sides. Sequential test (SPRT). Rules: matches/README.md, "The plan for
# the search steps on top of the network".
# Written by scripts/run-v02-net.sh. Network sha256: $NET_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=$JOIN_ID
ENGINE1_NAME=$NAME_WITH
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$(options_for "$NET" "$JOIN_SWITCHES")"
ENGINE2_NAME=$NAME_WITHOUT
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$(options_for "$NET" "")"
TC=8+0.08
ROUNDS=2000
CONCURRENCY=2
SEED=306
BOOK=openings/8moves_v3.pgn
SPRT="$SPRT_SETTINGS"
CONF
    play_ours "matches/$JOIN_ID.conf" "$JOIN_ID" "$NET" "$NET_SHA" "$NET" "$NET_SHA"
    report_test "$JOIN_ID" "the join"
}

# ---- one step

run_step() { # <step name>
    local step number name switch seed found="" id on
    case "$(outcome "$JOIN_ID")" in
        PASS) ;;
        "NOT PLAYED") stop "The join has no result yet. Play it first: scripts/run-v02-net.sh join" ;;
        FAIL | "NO DECISION" | "$UNCLEAN" | "$MISCOUNTED" | "ENDED TOO EARLY" | "$SET_ASIDE")
            stop "The join did not pass (it says: $(outcome "$JOIN_ID")). By the plan the steps are not played until that is understood."
            ;;
        *) stop "Cannot read the result of $JOIN_ID." ;;
    esac
    for step in $STEPS; do
        IFS=: read -r number name switch seed <<<"$step"
        if [ "$name" = "$1" ]; then
            found="yes"
            break
        fi
        # The plan's order: a step plays only after the steps before it.
        case "$(outcome "v0.2-net-step$number-$name")" in
            PASS | FAIL | "NO DECISION" | "$UNCLEAN" | "$SET_ASIDE") ;;
            "NOT PLAYED") stop "Step $number ($name) comes before '$1' in the plan and has no result yet. Play it first." ;;
            "$MISCOUNTED" | "ENDED TOO EARLY")
                stop "Step $number ($name) comes before '$1' in the plan, and it says: $(outcome "v0.2-net-step$number-$name"). Until somebody has looked at that match, nobody knows whether $switch is on in '$1'."
                ;;
            *) stop "Cannot read the result of v0.2-net-step$number-$name." ;;
        esac
    done
    [ "$found" = "yes" ] || stop "No such step: $1"

    id="v0.2-net-step$number-$name"
    on="$(accepted_before "$name")"
    settings "matches/$id.conf" <<CONF
# Step $number on top of the network: does $switch make Tal stronger?
# Sequential test (SPRT). Rules: matches/README.md, "The plan for the search
# steps on top of the network". The network is on both sides.
# Switches that passed before this step are on for both sides: ${on:-none}
# Written by scripts/run-v02-net.sh. Network sha256: $NET_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=$id
ENGINE1_NAME=Tal-net-with-$name
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$(options_for "$NET" "$on $switch")"
ENGINE2_NAME=Tal-net-without-$name
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$(options_for "$NET" "$on")"
TC=8+0.08
ROUNDS=2000
CONCURRENCY=2
SEED=$seed
BOOK=openings/8moves_v3.pgn
SPRT="$SPRT_SETTINGS"
CONF
    play_ours "matches/$id.conf" "$id" "$NET" "$NET_SHA" "$NET" "$NET_SHA"
    report_test "$id" "step $number ($name)"
}

# ---- the candidate's ladder

# What would go wrong if Stockfish or the openings were others by now.
OTHER_LADDER="the candidate's ladder would not be the match of the v0.1.0 ladder"

ladder_text() { # <level>
    cat <<CONF
# The candidate's ladder: 200 games against Stockfish 19 with its strength
# dial at $1. Same time, seed and openings as the v0.1.0 ladder
# (matches/ladder-sf2000-fast.conf). Rules: matches/README.md, "The plan for
# the search steps on top of the network".
# The candidate is the frozen program with the network and the switches that
# passed the join: ${CANDIDATE_SWITCHES:-none}
# Written by scripts/run-v02-net.sh. Network sha256: $NET_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
CONF
    stockfish_settings "$(ladder_match "$1")" "$CANDIDATE" "$NET" "$CANDIDATE_SWITCHES" "$1"
}

run_ladder() {
    local level text
    find_candidate
    check_opponent "$LADDER_REFERENCE" "$OTHER_LADDER"
    for level in $LADDER_LEVELS; do
        text="$(ladder_text "$level")"
        play_against_stockfish "$(ladder_conf "$level")" "$(ladder_match "$level")" "candidate's ladder, level $level" "$NET" "$NET_SHA" "$text"
        [ -n "$COUNTS" ] || stop "Stopping: $WAITING."
        case "$(above_limit "$COUNTS")" in
            True) ;;
            False)
                say "Score is not above $CONTINUE_ABOVE, so the candidate's ladder stops at $level."
                return 0
                ;;
            *) stop "Cannot read the score of $COUNTS." ;;
        esac
    done
    say "The candidate scored above $CONTINUE_ABOVE at every level. The ladder ends at $level: the plan has no higher level."
}

# ---- the pair at 2200

PAIR_LEVEL="2200"

pair_text() { # <match id> <the ladder's match that it is compared with>
    cat <<CONF
# The pair at $PAIR_LEVEL: the network alone, with no technique on, in the match that
# the candidate's ladder played at $PAIR_LEVEL. Same Stockfish, time, seed and
# openings as $2 (results/$2/match.conf),
# so the two results differ only in the two joined techniques.
# Rules: matches/README.md, "The pair at 2200".
# Written by scripts/run-v02-net.sh. Network sha256: $NET_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
CONF
    stockfish_settings "$1" "$NAME_WITHOUT" "$NET" "" "$PAIR_LEVEL"
}

# For the log: one of the two results, with its margins.
at_the_pair_level() { # <match id>
    local s="results/$1/summary.json"
    echo "$(field "$s" "v['engine1']") scored $(score_of "$1") in $(field "$s" "v['games_played']") games, Elo $(elo_of "$s" elo) (95% interval $(elo_of "$s" elo_low) to $(elo_of "$s" elo_high))"
}

run_pair() {
    local id="net-a1-vs-sf19-elo$PAIR_LEVEL-fast" ladder text
    find_candidate
    if [ -z "$CANDIDATE_SWITCHES" ]; then
        say "The pair at $PAIR_LEVEL is not played: the join did not pass (it says: $(outcome "$JOIN_ID")). So the candidate is the network alone, and the ladder's own match at $PAIR_LEVEL is that match."
        return 0
    fi
    find_level "$PAIR_LEVEL"
    [ -n "$COUNTS" ] ||
        stop "The pair at $PAIR_LEVEL is played after the candidate's ladder, and the ladder has no result at $PAIR_LEVEL yet: $WAITING."
    ladder="$COUNTS"
    check_opponent "results/$ladder" "the two results at $PAIR_LEVEL would differ in more than the two techniques"
    text="$(pair_text "$id" "$ladder")"
    play_against_stockfish "matches/net-a1-vs-sf$PAIR_LEVEL-fast.conf" "$id" "the pair at $PAIR_LEVEL (the network alone)" "$NET" "$NET_SHA" "$text"
    [ -n "$COUNTS" ] || stop "Stopping: $WAITING."
    say "At $PAIR_LEVEL, the two results that differ only in the two joined techniques: $(at_the_pair_level "$ladder"); $(at_the_pair_level "$COUNTS"). Nothing is claimed beyond these intervals."
}

# ---- play the parts that were asked for

for part in "$@"; do
    case "$part" in
        check)
            [ -x "$FASTCHESS" ] || stop "Not found: $FASTCHESS, the referee."
            check_opponent "$LADDER_REFERENCE" "$OTHER_LADDER"
            ;;
        join) run_join ;;
        ladder) run_ladder ;;
        pair) run_pair ;;
        *) run_step "$part" ;;
    esac
done
say "run-v02-net.sh finished: $*"
