#!/bin/bash
# Tests one trained network, unattended, by the rules in matches/README.md
# ("The plan for Phase 2, round 1"):
#
#   1. trial    20 games, network against hand-typed evaluation. Does a
#               match with a network run cleanly? Its score decides nothing.
#   2. test     sequential test (SPRT), 0 against 10 Elo, at most 4,000 games.
#   3. only after a PASS:
#      confirm  400 games against the hand-typed evaluation (the Elo figure)
#      outside  200 games against Stockfish at the last level of the v0.1.0
#               ladder, same settings, seed and openings as that match
#
# usage:   scripts/run-net-experiment.sh <attempt number> <network file> <frozen build>
# example: scripts/run-net-experiment.sh 1 nets/tal-r1-a1.talnet builds/tal-p2r1
#
# Both sides are the same frozen build. The network is the only difference.
# The settings file for each match is written and committed just before it
# is played; the rules for writing it are fixed here, in advance.
#
# Safe to interrupt: run the same command again and it carries on.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
source scripts/play.sh

N="${1:?usage: scripts/run-net-experiment.sh <attempt number> <network file> <frozen build>}"
NET="${2:?missing the network file, for example nets/tal-r1-a1.talnet}"
BUILD="${3:?missing the frozen build, for example builds/tal-p2r1}"

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-net-experiment.sh" "$@"
fi

stop() { say "$*"; exit 1; }
field() { python3 -I -c "import json,sys; v=json.load(open(sys.argv[1])); print(eval(sys.argv[2]))" "$1" "$2"; }

# ---- checks before anything is played

case "$N" in ''|*[!0-9]*|0*) stop "The attempt number must be a whole number from 1 up, got '$N'." ;; esac
[[ "$NET" =~ ^nets/[A-Za-z0-9._-]+\.talnet$ ]] || stop "The network must be given as nets/<name>.talnet, without spaces, not as '$NET'."
[[ "$BUILD" =~ ^builds/[A-Za-z0-9._-]+$ ]] || stop "The build must be a frozen one, given as builds/tal-<label>, not as '$BUILD'."
[ -f "$NET" ] || stop "Network file not found: $NET"
[ -x "$BUILD" ] && [ -f "$BUILD.commit" ] || stop "Frozen build not found: $BUILD (make it with scripts/build-release.sh)"

# The network's exact bytes must be on record before it plays.
if ! git ls-files --error-unmatch "$NET" >/dev/null 2>&1 || ! git diff --quiet HEAD -- "$NET"; then
    stop "Refusing to run: $NET must be committed to git first, unchanged."
fi
sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
NET_SHA="$(sha256 "$NET")"
BUILD_SHA="$(sha256 "$BUILD")"
if ! git diff --quiet HEAD -- nets/README.md ||
    ! grep -qE "^\| *$N *\|.*$(basename "$NET").*$NET_SHA" nets/README.md; then
    stop "Refusing to run: the table in nets/README.md (committed) must have a row for attempt $N that names $(basename "$NET") and its sha256 $NET_SHA."
fi

# The program must search exactly like v0.1.0 when no network is loaded (the plan
# says so). How many positions `bench` visits is the fingerprint of the search.
# This takes about half a minute, so not while a match is being played.
if pgrep -x fastchess >/dev/null; then
    stop "Refusing to run: another match (fastchess) is already running."
fi
bench="$("$BUILD" bench 2>&1)" || stop "Refusing to run: $BUILD bench failed. It said: $(tail -3 <<<"$bench")"
if ! grep -qx "total 236965677 nodes" <<<"$bench"; then
    stop "Refusing to run: without a network, $BUILD bench must give 'total 236965677 nodes', the number of v0.1.0. It gave '$(grep '^total ' <<<"$bench")'."
fi

# One network, one attempt. A network that has already played in any other match
# may not be tested again. The settings files are searched too: they are in git,
# so they still know about a match whose results folder is gone.
for other in results/*/versions.txt matches/*.conf; do
    [ -f "$other" ] || continue
    case "$other" in results/net-a"$N"-* | matches/net-a"$N"-*) continue ;; esac
    if grep -q "$NET_SHA" "$other"; then
        stop "Refusing to run: this network already played, see $other. The same network is never tested twice."
    fi
done

ME="Tal-net-a$N"
OLD="Tal-handtyped"
WITH_NET="option.Hash=32 option.EvalFile=$NET"
WITHOUT="option.Hash=32"
VERDICT_FILE="results/net-a$N-verdict.txt"

# Writes a settings file if it is not there yet, and commits it if needed.
# Arguments: file, then the text on standard input.
#
# If the file is there already, it must say exactly what would be written now.
# Otherwise this attempt was started with another network or build, or with
# settings that are not the plan's, and the results would be mixed up.
settings() {
    local conf="$1" tries=0 wanted
    wanted="$(cat)"
    [ "$(sha256 "$NET")" = "$NET_SHA" ] && [ "$(sha256 "$BUILD")" = "$BUILD_SHA" ] ||
        stop "Stopping before $conf: $NET or $BUILD has changed since this script started."
    if [ ! -f "$conf" ]; then
        echo "$wanted" >"$conf.tmp"
        mv "$conf.tmp" "$conf"
    elif [ "$(cat "$conf")" != "$wanted" ]; then
        stop "Refusing to run: $conf is there already and does not say what attempt $N would play with this network, this build and the plan's settings. Another network or build needs another attempt number. The difference (< in the file, > expected):
$(diff "$conf" - <<<"$wanted" | grep '^[<>]')"
    fi
    if [ -n "$(git status --porcelain -- "$conf")" ]; then
        # While another git command is at work in this folder, neither of these
        # two can do anything. So both are tried again.
        until git add "$conf" &&
            git commit -q -m "Settings for $(basename "$conf" .conf), saved before the match" \
                -m "Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>" -- "$conf"; do
            tries=$((tries + 1))
            [ "$tries" -lt 5 ] || stop "could not commit $conf"
            sleep 5
        done
    fi
}

# Plays a match of this attempt, and stops unless the record of the match says
# that this network and this build played it. What follows a fingerprint or the
# name of the network in its line, for example a size, is for people and makes
# no difference.
play_ours() { # <settings file> <match id>
    play "$1"
    grep -qE "^  network 1: +${NET//./[.]}([ ,(].*)? sha256 $NET_SHA([^0-9a-f]|\$)" "results/$2/versions.txt" &&
        grep -qE "^  sha256: +$BUILD_SHA([^0-9a-f]|\$)" "results/$2/versions.txt" ||
        stop "Stopping: by results/$2/versions.txt, that match was not played by $NET (sha256 $NET_SHA) and $BUILD (sha256 $BUILD_SHA)."
}

# Counts for the keep-or-discard rule, read from a match summary.
crashes() { field "$1" "sum(1 for p in v['problems'] if p['kind'] != 'loss on time')"; }
my_timeouts() { field "$1" "sum(1 for p in v['problems'] if p['kind'] == 'loss on time' and p['engine'] == '$ME')"; }
all_timeouts() { field "$1" "sum(1 for p in v['problems'] if p['kind'] == 'loss on time')"; }
agrees() { field "$1" "v['matches_referee_count'] is True"; }
# "20 of 20"
games() { field "$1" "'%d of %d' % (v['games_played'], v['games_expected'])"; }
all_played() { field "$1" "v['games_played'] == v['games_expected']"; }
problems() { # one line about everything that went wrong in a match
    echo "crashes or illegal moves: $(crashes "$1"), losses on time by the network side: $(my_timeouts "$1") (all sides: $(all_timeouts "$1")), count agrees with referee: $(agrees "$1")"
}
clean() { # <summary>: true if nothing went wrong that the plan forbids
    [ "$(crashes "$1")" = "0" ] && [ "$(my_timeouts "$1")" = "0" ] && [ "$(agrees "$1")" = "True" ]
}

elo() { field "$1" "'beyond measuring' if v['$2'] is None else '%+.1f' % v['$2']"; } # <summary> <which>

# At a 5% error rate about one useless network in twenty passes, so a PASS is
# never reported without the number of attempts.
ATTEMPTS="attempt $N of $(grep -cE '^\| *[0-9]+ *\|' nets/README.md) listed in nets/README.md"

# ---- 1. trial

settings "matches/net-a$N-trial.conf" <<CONF
# Network attempt $N, trial: 20 games to confirm that a match with a network
# runs cleanly. Its score decides nothing. Rules: matches/README.md.
# Written by scripts/run-net-experiment.sh. Network sha256: $NET_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=net-a$N-trial
ENGINE1_NAME=$ME
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$WITH_NET"
ENGINE2_NAME=$OLD
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$WITHOUT"
TC=10+0.1
ROUNDS=10
CONCURRENCY=2
SEED=$((1000 * N + 1))
BOOK=openings/8moves_v3.pgn
CONF
play_ours "matches/net-a$N-trial.conf" "net-a$N-trial"
t="results/net-a$N-trial/summary.json"
say "trial finished: $(games "$t") games, $(problems "$t")"
if ! clean "$t" || [ "$(all_played "$t")" != "True" ]; then
    echo "STOPPED AFTER TRIAL: the trial was not clean. Find the cause before any test." >"$VERDICT_FILE"
    say "The trial was not clean. Stopping before the test: the cause has to be found first."
    exit 2
fi

# ---- 2. the test

settings "matches/net-a$N-sprt.conf" <<CONF
# Network attempt $N, the test: does the trained network make Tal stronger
# than the hand-typed evaluation? Sequential test (SPRT). Rules: matches/README.md.
# Written by scripts/run-net-experiment.sh. Network sha256: $NET_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=net-a$N-sprt
ENGINE1_NAME=$ME
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$WITH_NET"
ENGINE2_NAME=$OLD
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$WITHOUT"
TC=10+0.1
ROUNDS=2000
CONCURRENCY=2
SEED=$((1000 * N + 2))
BOOK=openings/8moves_v3.pgn
SPRT="elo0=0 elo1=10 alpha=0.05 beta=0.05 model=logistic"
CONF
play_ours "matches/net-a$N-sprt.conf" "net-a$N-sprt"
s="results/net-a$N-sprt/summary.json"
verdict="$(field "$s" "(v.get('sprt') or {}).get('verdict', 'NO DECISION')")"
say "test finished: $verdict after $(games "$s") games, $(problems "$s")"

# Without a decision, the plan has an answer only for a test that ran out of games.
if [ "$verdict" = "NO DECISION" ] && [ "$(all_played "$s")" != "True" ]; then
    echo "NO VERDICT: the test ended after $(games "$s") games without a decision. Find the cause." >"$VERDICT_FILE"
    say "The test ended early without a decision. That is no result. Needs a look."
    exit 2
fi
if [ "$verdict" != "PASS" ]; then
    echo "NOT KEPT: the test said $verdict. The hand-typed evaluation stays." >"$VERDICT_FILE"
    say "Not kept ($verdict). The hand-typed evaluation stays. No further matches for this attempt."
    exit 0
fi
if ! clean "$s"; then
    echo "HELD: the test said PASS but was not clean ($ATTEMPTS). Nothing is switched on until the cause is found. $(problems "$s")" >"$VERDICT_FILE"
    say "PASS on the evidence score, but HELD: the match was not clean. Needs a look."
    exit 2
fi
echo "KEPT: the test said PASS and was clean ($ATTEMPTS; at a 5% error rate about one useless network in twenty passes). Losses on time by the other side, which counted as wins: $(($(all_timeouts "$s") - $(my_timeouts "$s")))." >"$VERDICT_FILE"
say "Kept: $ATTEMPTS. Playing the two confirmation matches."

# ---- 3a. confirmation against the hand-typed evaluation

settings "matches/net-a$N-confirm.conf" <<CONF
# Network attempt $N, confirmation: 400 games against the hand-typed
# evaluation, for the Elo figure. Played only after the test passed.
# Written by scripts/run-net-experiment.sh. Network sha256: $NET_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=net-a$N-confirm
ENGINE1_NAME=$ME
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$WITH_NET"
ENGINE2_NAME=$OLD
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$WITHOUT"
TC=10+0.1
ROUNDS=200
CONCURRENCY=2
SEED=$((1000 * N + 3))
BOOK=openings/8moves_v3.pgn
CONF
play_ours "matches/net-a$N-confirm.conf" "net-a$N-confirm"
c="results/net-a$N-confirm/summary.json"
say "confirmation finished: $(games "$c") games, score $(field "$c" "round(v['score'], 4)"), Elo $(elo "$c" elo) (95% interval $(elo "$c" elo_low) to $(elo "$c" elo_high)), $(problems "$c")"
# The plan's rule for the sentence "training made Tal stronger".
if [ "$(field "$c" "(v['elo_low'] or 0) > 0 or v['wins'] == v['games_played']")" = "True" ]; then
    claim="The confirmation match allows the sentence 'training made Tal stronger': the whole 95% interval is above zero."
else
    claim="The confirmation match does NOT allow the sentence 'training made Tal stronger': the 95% interval is not all above zero."
fi
if ! clean "$c" || [ "$(all_played "$c")" != "True" ]; then
    claim="$claim But the match was not clean. Find the cause before anybody uses its result."
fi
echo "CONFIRMATION: Elo $(elo "$c" elo) (95% interval $(elo "$c" elo_low) to $(elo "$c" elo_high)), $(games "$c") games. $claim" >>"$VERDICT_FILE"
say "$claim"

# ---- 3b. outside check against Stockfish, at the last level of the v0.1.0 ladder

last="" complete="no"
for elo in 1320 1600 1800 2000; do
    id="v0.1.0-vs-sf19-elo$elo-fast"
    # Level 1600 was replayed because its first run was disturbed; the replay counts.
    [ "$elo" = "1600" ] && id="v0.1.0-vs-sf19-elo1600-fast-replay"
    [ -f "results/$id/DONE" ] || break
    last="$elo"
    if [ "$(field "results/$id/summary.json" "v['score'] > 0.70")" != "True" ] || [ "$elo" = "2000" ]; then
        complete="yes"
        break
    fi
done
if [ "$complete" != "yes" ]; then
    say "The v0.1.0 ladder is not finished (last level done: ${last:-none}), so the outside check cannot be set up yet. Finish the ladder, then run this command again."
    exit 3
fi

# Side by side means the same Stockfish and the same openings.
for file in "$(command -v stockfish)" openings/8moves_v3.pgn; do
    grep -qE "sha256:? +$(sha256 "$file")" "results/$id/versions.txt" ||
        stop "$file is not the one that results/$id was played with, so the outside check could not be put side by side with it."
done

settings "matches/net-a$N-vs-sf$last-fast.conf" <<CONF
# Network attempt $N, outside check: 200 games against Stockfish 19 with its
# strength dial at $last, the last level of the v0.1.0 ladder. Same time,
# seed and openings as matches/ladder-sf$last-fast.conf, so the two results
# can be put side by side. Played only after the test passed.
# Written by scripts/run-net-experiment.sh. Network sha256: $NET_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=net-a$N-vs-sf19-elo$last-fast
ENGINE1_NAME=$ME
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$WITH_NET"
ENGINE2_NAME=Stockfish19-Elo$last
ENGINE2_CMD=stockfish
ENGINE2_OPTIONS="option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=$last"
TC=10+0.1
ROUNDS=100
CONCURRENCY=2
SEED=20261224
BOOK=openings/8moves_v3.pgn
CONF
play_ours "matches/net-a$N-vs-sf$last-fast.conf" "net-a$N-vs-sf19-elo$last-fast"
o="results/net-a$N-vs-sf19-elo$last-fast/summary.json"
outside="scored $(field "$o" "round(v['score'], 4)") against Stockfish 19 set to $last ($(games "$o") games); v0.1.0 scored $(field "results/$id/summary.json" "round(v['score'], 4)") in the same match. $(problems "$o")"
echo "OUTSIDE CHECK: $outside" >>"$VERDICT_FILE"
say "outside check finished: $outside"
say "network attempt $N complete"
