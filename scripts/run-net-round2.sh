#!/bin/bash
# The matches of one attempt of round 2, unattended, by the rules in
# matches/README.md ("The plan for Phase 2, round 2"): a new network against the
# kept one.
#
#   1. trial    20 games. Does a match with the new network run cleanly? Its
#               score decides nothing.
#   2. test     sequential test (SPRT), 0 against 10 Elo, at most 4,000 games
#   3. only after a PASS:
#      confirm  400 games against the kept network (the Elo figure)
#      outside  200 games against Stockfish 19 at the last level of the
#               candidate's ladder, with that match's settings, seed and openings
#
# usage:   scripts/run-net-round2.sh <attempt number, 2 or more> [check]
# example: scripts/run-net-round2.sh 2
#
# With "check" it plays nothing. It looks whether all that the attempt needs is
# there and is the right thing.
#
# The new network is nets/tal-r2-a<attempt number>.talnet, the file that
# scripts/train-round2.sh writes. If it is not there, there is nothing to play.
# The other side has the newest network that was kept before this attempt.
#
# Both sides are the same frozen program with the search of the candidate, which
# depends on how the join ended (scripts/run-v02-net.sh). So the network is the
# only difference, and a gain is training. The settings file for each match is
# written and committed just before it is played; the rules for writing it are
# fixed here and in scripts/net-common.sh, in advance.
#
# Safe to interrupt: run the same command again and it carries on.
#
# How it ends (the exit code): 0 when the attempt is finished or there is nothing
# to play, 1 when it has a reason not to go on, which is in the log, 2 when the
# words after its name are wrong. After 3 (git could not save the settings of a
# match) and 4 (a match could not be played to the end) the same command can
# simply be run again.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
source scripts/play.sh
source scripts/net-common.sh

usage() {
    echo "usage: scripts/run-net-round2.sh <attempt number, 2 or more> [check]" >&2
    exit 2
}
case "$#:${2:-}" in
    1:) ONLY_CHECK="no" ;;
    2:check) ONLY_CHECK="yes" ;;
    *) usage ;;
esac
N="$1"
case "$N" in '' | *[!0-9]* | 0* | 1) usage ;; esac

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-net-round2.sh" "$@"
fi

# ---- is there a new network?

NEW="nets/tal-r2-a$N.talnet"
if [ ! -e "$NEW" ]; then
    why="it was not trained, or it does not play by the loss rule"
    # Neither would be true if the file has only gone missing.
    if git ls-files --error-unmatch "$NEW" >/dev/null 2>&1; then
        why="the file is in git, but it is gone from this folder (to put it back: git checkout -- $NEW)"
    fi
    say "Attempt $N has no network (there is no $NEW): $why. Nothing to play."
    exit 0
fi

# ---- checks before anything is played

check_no_match_is_running
check_program

# The row of an attempt in the list of networks must name its file and its exact
# bytes, and the list must be in git: what plays is on record before it plays.
# One row, because two could say different things. Afterwards ROW is that row.
check_listed() { # <attempt number> <network> <its sha256>
    local name="${2##*/}"
    in_git nets/README.md || stop "Refusing to run: nets/README.md, the list of networks, must be in git, unchanged."
    ROW="$(grep -E "^\| *$1 *\|" nets/README.md |
        grep -E "(^|[^A-Za-z0-9._-])${name//./[.]}([^A-Za-z0-9._-]|\$)" |
        grep -E "(^|[^0-9a-f])$3([^0-9a-f]|\$)" || true)"
    [ -n "$ROW" ] ||
        stop "Refusing to run: the table in nets/README.md must have a row for attempt $1 that names $name and its sha256 $3."
    [ "$(wc -l <<<"$ROW")" -eq 1 ] ||
        stop "Refusing to run: nets/README.md has more than one row for attempt $1 with this network. Only one of them can be right."
}

in_git "$NEW" || stop "Refusing to run: $NEW must be in git, unchanged."
NEW_SHA="$(sha256 "$NEW")"
[ "${#NEW_SHA}" -eq 64 ] || stop "Could not work out the sha256 of $NEW."
check_listed "$N" "$NEW" "$NEW_SHA"

# By the plan a network whose validation loss is not lower than attempt 1's does
# not play. Then its file should not be in nets/ at all. In case it is, this
# looks at the figure in its row. The column for the loss begins like this there:
# 0.00584 / 0.01516. That is the network's, and then the hand-typed evaluation's. A
# remark may follow. Anything else is not guessed at: it could be the figures of
# all three training runs. Then nobody can tell whether the network may play, so it
# does not play until somebody has put the row right.
LOSS_OF_ATTEMPT_1="0.00584"
loss="$(cut -d'|' -f7 <<<"$ROW" | tr -d ' *`' | sed -nE 's#^([0-9]+[.][0-9]+)(/[0-9]+[.][0-9]+([^0-9/].*)?)?$#\1#p')"
if [ -z "$loss" ]; then
    stop "Refusing to run: the validation loss in the row of attempt $N in nets/README.md does not read like 0.00584 / 0.01516, so nobody can tell whether the network may play by the loss rule. That column has to begin with the network's own figure. Put it right and commit the file."
elif ! awk -v loss="$loss" -v limit="$LOSS_OF_ATTEMPT_1" 'BEGIN { exit !(loss + 0 < limit + 0) }'; then
    say "Attempt $N does not play by the loss rule: by nets/README.md its validation loss is $loss, not lower than attempt 1's $LOSS_OF_ATTEMPT_1. Nothing to play."
    exit 0
fi

# The kept network: that of the newest attempt before this one whose test kept it.
KEPT=""
for ((k = N - 1; k >= 1; k--)); do
    if was_kept "$k"; then
        KEPT="$k"
        break
    fi
    # It may still be kept if its test is not over, if its pass is held, or if its
    # test ended without any result: by the plan that one is played again.
    if [ -f "results/net-a$k-trial/match.conf" ] && [ ! -f "results/net-a$k-verdict.txt" ] ||
        grep -qE '^(HELD|NO VERDICT): ' "results/net-a$k-verdict.txt" 2>/dev/null; then
        stop "Refusing to run: attempt $k has begun and has no final verdict yet (results/net-a$k-verdict.txt), so nobody knows which network is the kept one."
    fi
done
case "$KEPT" in
    '') stop "Refusing to run: no attempt before $N has a verdict (results/net-a<number>-verdict.txt) that says its network was kept." ;;
    1)
        check_first_network
        KEPT_NET="$NET" KEPT_SHA="$NET_SHA"
        ;;
    *)
        KEPT_NET="nets/tal-r2-a$KEPT.talnet"
        in_git "$KEPT_NET" || stop "Refusing to run: $KEPT_NET must be in git, unchanged."
        KEPT_SHA="$(sha256 "$KEPT_NET")"
        ;;
esac
check_listed "$KEPT" "$KEPT_NET" "$KEPT_SHA"
say "Attempt $N: $NEW against the kept network, $KEPT_NET (attempt $KEPT)."

# One network, one attempt. A network that has already played may not be tested
# again under a new number. The settings files are searched too: they are in git,
# so they still know about a match whose results folder is gone. Once the attempt
# has begun this is not asked any more: a network that was kept plays elsewhere
# later on.
if [ ! -f "results/net-a$N-trial/match.conf" ]; then
    for other in results/*/versions.txt matches/*.conf; do
        [ -f "$other" ] || continue
        case "$other" in "results/net-a$N-"* | "matches/net-a$N-"*) continue ;; esac
        if grep -q "$NEW_SHA" "$other"; then
            stop "Refusing to run: this network already played, see $other. The same network is never tested twice."
        fi
    done
fi

if [ "$ONLY_CHECK" = "yes" ]; then
    [ -x "$FASTCHESS" ] || stop "Not found: $FASTCHESS, the referee."
    check_opponent "$LADDER_REFERENCE" "the outside check would not be the match of the candidate's ladder"
    # Before every match scripts/run-match.sh asks the program whether it uses its
    # network. A file that it cannot read is better found now.
    for net in "$NEW" "$KEPT_NET"; do
        answer="$(printf 'setoption name EvalFile value %s\neval\nquit\n' "$net" | "$BUILD" 2>&1 || true)"
        grep -qF "static evaluation (network $net, checksum " <<<"$answer" ||
            stop "Refusing to run: $BUILD does not use the network $net. The last thing it said was: $(tail -3 <<<"$answer")"
    done
    say "run-net-round2.sh finished: attempt $N has everything it needs"
    exit 0
fi

# ---- tools

find_candidate

# A player of round 2 is called after its network, and its search is that of the
# candidate. So if the join passed, "Tal-net-a1" is the player here that the
# candidate's ladder calls "Tal-net-with-nullmove-lmr". The "Tal-net-a1" of round 1
# had the two techniques off.
ME="Tal-net-a$N"
OTHER="Tal-net-a$KEPT"
TRIAL="net-a$N-trial"
TEST="net-a$N-sprt"
CONFIRM="net-a$N-confirm"
VERDICT_FILE="results/net-a$N-verdict.txt"
PLAYERS="$NEW=$NEW_SHA $KEPT_NET=$KEPT_SHA $BUILD=$BUILD_SHA"

# At a 5% error rate about one useless network in twenty passes, so a PASS is
# never reported without the number of attempts.
ATTEMPTS="attempt $N of $(grep -cE '^\| *[0-9]+ *\|' nets/README.md) listed in nets/README.md"

# The settings of a match of the new network against the kept one. Both sides are
# the same program with the same switches. Only the network differs.
network_settings() { # <what it is, as comment lines> <match id> <rounds> <seed> [<SPRT settings>]
    cat <<CONF
$1
# Rules: matches/README.md, "The plan for Phase 2, round 2".
# Both sides have the search of the candidate. Switches that are on:
# ${CANDIDATE_SWITCHES:-none}
# Written by scripts/run-net-round2.sh. New network sha256: $NEW_SHA
# Kept network (attempt $KEPT) sha256: $KEPT_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=$2
ENGINE1_NAME=$ME
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$(options_for "$NEW" "$CANDIDATE_SWITCHES")"
ENGINE2_NAME=$OTHER
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$(options_for "$KEPT_NET" "$CANDIDATE_SWITCHES")"
TC=10+0.1
ROUNDS=$3
CONCURRENCY=2
SEED=$4
BOOK=openings/8moves_v3.pgn
CONF
    [ -z "${5:-}" ] || echo "SPRT=\"$5\""
}

# Plays such a match, or carries on with it.
play_against_the_kept_network() { # <what it is, as comment lines> <match id> <rounds> <seed> [<SPRT settings>]
    local text
    text="$(network_settings "$@")"
    settings "matches/$2.conf" <<<"$text"
    play_ours "matches/$2.conf" "$2" "$NEW" "$NEW_SHA" "$KEPT_NET" "$KEPT_SHA"
}

# Losses on time by the side with the new network, and by the other side. The
# second figure stands beside the words "which counted as wins". So it leaves out
# a game that did not count, like one whose pair was not finished.
my_timeouts() { field "$1" "sum(1 for p in v['problems'] if p['kind'] == 'loss on time' and p['engine'] == v['engine1'])"; }
other_timeouts() { field "$1" "sum(1 for p in v['problems'] if p['kind'] == 'loss on time' and p['engine'] == v['engine2'] and p['counted'])"; }

# Did nothing go wrong that the plan forbids? That is a crash or an illegal move
# by either side, a loss on time by the side with the new network, or a count of
# games that does not agree with the referee's.
clean() { # <summary.json>
    [ "$(crashes "$1")" = "0" ] && [ "$(my_timeouts "$1")" = "0" ] && [ "$(agrees "$1")" = "True" ]
}

# "400 of 400"
played() { field "$1" "'%d of %d' % (v['games_played'], v['games_expected'])"; }

# Is the whole 95% interval of a match above zero? The summary has two intervals:
# ours, and the one in the referee's report that is copied into it. The more
# cautious one counts, which is the one that begins lower. Prints True or False,
# and where that one begins. (If every game was won, no interval can be worked
# out, and this says True, as the script of round 1 does.)
above_zero() { # <match id>
    python3 -I - "results/$1" <<'PYTHON'
import json
import math
import re
import sys

folder = sys.argv[1]
summary = json.load(open(f"{folder}/summary.json"))
ours = summary["elo_low"]
if ours is None:
    ours = math.inf if summary["wins"] == summary["games_played"] else -math.inf
ends = [ours]
for elo, margin in re.findall(r"^Elo: (\S+) \+/- (\S+), nElo", open(f"{folder}/summary.md").read(), re.M)[-1:]:
    ends.append(float(elo) - float(margin))
lowest = min(end for end in ends if not math.isnan(end))
print(lowest > 0, "begins at %+.2f" % lowest if math.isfinite(lowest) else "cannot be measured")
PYTHON
}

say "Both sides have the search of the candidate. Switches that are on: ${CANDIDATE_SWITCHES:-none}."

# ---- 1. trial

play_against_the_kept_network "\
# Network attempt $N, trial: 20 games to confirm that a match with the new
# network runs cleanly. Its score decides nothing." \
    "$TRIAL" 10 $((1000 * N + 1))
s="results/$TRIAL/summary.json"
say "trial finished: $(played "$s") games, $(problems "$s")"
if ! clean "$s" || [ "$(all_played "$s")" != "True" ]; then
    echo "STOPPED AFTER TRIAL: the trial was not clean. Find the cause before any test." >"$VERDICT_FILE"
    stop "The trial was not clean. Stopping before the test: the cause has to be found first."
fi

# ---- 2. the test

play_against_the_kept_network "\
# Network attempt $N, the test: does the new network make Tal stronger than the
# kept one? Sequential test (SPRT)." \
    "$TEST" 2000 $((1000 * N + 2)) "elo0=0 elo1=10 alpha=0.05 beta=0.05 model=logistic"
s="results/$TEST/summary.json"
verdict="$(outcome "$TEST")"
say "test finished: $verdict after $(games "$s") games, $(problems "$s")"
say_decision "$TEST"

held() { # <why, for the log>
    echo "HELD: the test said PASS but was not clean ($ATTEMPTS). Nothing is switched on until the cause is found. $(problems "$s")" >"$VERDICT_FILE"
    stop "The test passed on the evidence score but is HELD, $1. Needs a look."
}
case "$verdict" in
    PASS)
        # In the rules of round 1 this holds a pass too.
        [ "$(my_timeouts "$s")" = "0" ] || held "not kept: the side with the new network lost on time"
        ;;
    "$UNCLEAN") held "not kept: there was a crash or an illegal move" ;;
    "$MISCOUNTED") held "neither kept nor discarded: our count of the games does not agree with the referee's" ;;
    FAIL)
        echo "NOT KEPT: the test said FAIL. The kept network stays." >"$VERDICT_FILE"
        say "Not kept (FAIL). The kept network stays. No further matches for this attempt."
        exit 0
        ;;
    "NO DECISION")
        echo "NOT KEPT: the test said NO DECISION, not shown to be better. The kept network stays." >"$VERDICT_FILE"
        say "Not kept (NO DECISION, not shown to be better). The kept network stays. No further matches for this attempt."
        exit 0
        ;;
    "$SET_ASIDE")
        echo "NOT KEPT: decided after a look at the test (results/$TEST/decision.txt). The kept network stays." >"$VERDICT_FILE"
        say "Not kept, as decided after a look at the test. The kept network stays. No further matches for this attempt."
        exit 0
        ;;
    "ENDED TOO EARLY")
        echo "NO VERDICT: the test ended after $(games "$s") games without a decision. Find the cause." >"$VERDICT_FILE"
        stop "The test ended without a decision, but not all its games were played. That is no result. Needs a look."
        ;;
    *) stop "Cannot read the result of $TEST (it says: $verdict)." ;;
esac
why_kept="was clean"
[ "$(outcome_as_played "$TEST")" = "PASS" ] || why_kept="was accepted after a look at it (results/$TEST/decision.txt)"
echo "KEPT: the test said PASS and $why_kept ($ATTEMPTS; at a 5% error rate about one useless network in twenty passes). Losses on time by the other side, which counted as wins: $(other_timeouts "$s")." >"$VERDICT_FILE"
say "Kept: $ATTEMPTS. Playing the two confirmation matches."

# ---- 3a. confirmation against the kept network

play_against_the_kept_network "\
# Network attempt $N, confirmation: 400 games against the kept network, for the
# Elo figure. Played only after the test passed." \
    "$CONFIRM" 200 $((1000 * N + 3))
s="results/$CONFIRM/summary.json"
interval="Elo $(elo_of "$s" elo) (95% interval $(elo_of "$s" elo_low) to $(elo_of "$s" elo_high))"
say "confirmation finished: $(played "$s") games, score $(score_of "$CONFIRM"), $interval, $(problems "$s")"
# The plan's rule for the sentence "the new network made Tal stronger".
answer="$(above_zero "$CONFIRM")"
case "$answer" in
    "True "*) claim="The confirmation match allows the sentence 'the new network made Tal stronger': the whole 95% interval is above zero" ;;
    "False "*) claim="The confirmation match does NOT allow the sentence 'the new network made Tal stronger': the 95% interval is not all above zero" ;;
    *) stop "Cannot read the interval of $CONFIRM." ;;
esac
claim="$claim (the more cautious one in its summary, ours or the referee's, ${answer#* })."
if ! clean "$s" || [ "$(all_played "$s")" != "True" ]; then
    claim="$claim But the match was not clean. Find the cause before anybody uses its result."
fi
echo "CONFIRMATION: $interval, $(played "$s") games. Losses on time by the other side, which counted as wins: $(other_timeouts "$s"). $claim" >>"$VERDICT_FILE"
say "$claim"

# ---- 3b. outside check against Stockfish, at the last level of the candidate's ladder

find_last_level
if [ -z "$LAST_LEVEL" ]; then
    echo "OUTSIDE CHECK: not played yet, because the candidate's ladder has no last level yet: $WAITING." >>"$VERDICT_FILE"
    stop "The outside check waits, because the candidate's ladder has no last level yet: $WAITING. When the ladder has one, run this command again."
fi
ladder="$COUNTS"
OUTSIDE="net-a$N-vs-sf19-elo$LAST_LEVEL-fast"

# Which Stockfish and which openings are here matters only as long as there is a
# game left to play. A match that is over does not change any more. When this
# script is asked again later, it still has to say how that match went.
state="$(state_of "$OUTSIDE" "$NEW" "$NEW_SHA")"
[ "$state" != "DISTURBED" ] || state="$(state_of "$OUTSIDE-replay" "$NEW" "$NEW_SHA")"
if [ "$state" = "NOT PLAYED" ]; then
    check_opponent "results/$ladder" "the outside check could not be put side by side with it"
fi

outside_text() { # <match id>
    cat <<CONF
# Network attempt $N, outside check: 200 games against Stockfish 19 with its
# strength dial at $LAST_LEVEL, the last level of the candidate's ladder. Same time, seed
# and openings as $ladder (results/$ladder/match.conf),
# so the two results differ only in the network. Played only after the test passed.
# Rules: matches/README.md, "The plan for Phase 2, round 2".
# The switches of the candidate that are on: ${CANDIDATE_SWITCHES:-none}
# Written by scripts/run-net-round2.sh. New network sha256: $NEW_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
CONF
    stockfish_settings "$1" "$ME" "$NEW" "$CANDIDATE_SWITCHES" "$LAST_LEVEL"
}
text="$(outside_text "$OUTSIDE")"
play_against_stockfish "matches/net-a$N-vs-sf$LAST_LEVEL-fast.conf" "$OUTSIDE" "outside check" "$NEW" "$NEW_SHA" "$text"
if [ -z "$COUNTS" ]; then
    # What was played decides nothing, but it is on record all the same.
    listed=""
    for id in "$OUTSIDE" "$OUTSIDE-replay"; do
        [ ! -f "results/$id/summary.json" ] || listed="$listed $id $(scored "$id")."
    done
    echo "OUTSIDE CHECK: no result yet: $WAITING.$listed" >>"$VERDICT_FILE"
    stop "Stopping: $WAITING."
fi
s="results/$COUNTS/summary.json"
outside="scored $(score_of "$COUNTS") against Stockfish 19 set to $LAST_LEVEL ($(played "$s") games); the candidate, with the network of attempt 1, scored $(score_of "$ladder") in the same match ($ladder). $(problems "$s")"
[ "$COUNTS" = "$OUTSIDE" ] ||
    outside="$outside. This is the replay, $COUNTS. The first match was disturbed: its score of $(score_of "$OUTSIDE") decides nothing. In it: $(problems "results/$OUTSIDE/summary.json")"
echo "OUTSIDE CHECK: $outside" >>"$VERDICT_FILE"
say "outside check: $outside"
say "network attempt $N complete"
