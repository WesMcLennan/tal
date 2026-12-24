#!/bin/bash
# The search steps on top of the kept network, unattended, by the rules in
# matches/README.md ("The plan for the search steps on top of the network"):
#
#   join        null-move pruning and late-move reductions, both on against
#               both off, with the network on both sides
#   ladder      the candidate against Stockfish 19 set to 2200, then upwards
#               for as long as it scores above 70%
#   rfp         step 3: reverse futility pruning
#   see         step 5: static exchange evaluation
#   aspiration  step 4: aspiration windows
#
# usage:   scripts/run-v02-net.sh <part> [<part> ...]
# example: scripts/run-v02-net.sh join ladder rfp see
#
# The parts are played in the order given. What has been played is read from
# results/, so the parts may be run by separate commands, and an interrupted
# part carries on when the same command is run again. A part refuses to start
# before the parts it depends on have a result.
#
# Every match here has the same frozen program and the same kept network on
# both sides (in the ladder: on Tal's side). Nothing here tests the network
# again. The settings file for each match is written and committed just
# before it is played, because it depends on what passed before it; the rules
# for writing it are fixed here and in matches/README.md, in advance.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
source scripts/play.sh

usage() {
    echo "usage: scripts/run-v02-net.sh <part> [<part> ...]   parts: join ladder rfp see aspiration" >&2
    exit 2
}
[ "$#" -ge 1 ] || usage
for part in "$@"; do
    case "$part" in
        join | ladder | rfp | see | aspiration) ;;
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

stop() {
    say "$*"
    exit 1
}
field() { python3 -I -c "import json,sys; v=json.load(open(sys.argv[1])); print(eval(sys.argv[2]))" "$1" "$2"; }
sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }

# ---- what plays, fixed by the plan

BUILD="builds/tal-p2r1"
NET="nets/tal-r1-a1.talnet"
BUILD_SHA="75eb144b2c9bccf0035f0477229b4a6c89d7a95577d7917185a6221d3d6de372"
NET_SHA="4ea51de0d1c4f9ef76fc315e28a54b46328e01e2ca952d8e111ba7f455b940e0"

ALL_SWITCHES="UseNullMove UseLateMoveReductions UseReverseFutility UseAspiration UseSee"
# model=logistic: the 0 and 20 are ordinary Elo, the same scale used everywhere
# else in this project.
SPRT_SETTINGS="elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic"
JOIN_ID="v0.2-net-join"
JOIN_SWITCHES="UseNullMove UseLateMoveReductions"
# The three steps in the plan's order of play, each as number:name:switch:seed.
STEPS="3:rfp:UseReverseFutility:303 5:see:UseSee:305 4:aspiration:UseAspiration:304"
LADDER_LEVELS="2200 2400 2600 2800 3000"
CONTINUE_ABOVE="0.70"
# The v0.1.0 ladder match that the candidate's ladder is put side by side with.
LADDER_REFERENCE="results/v0.1.0-vs-sf19-elo2000-fast"

# ---- checks before anything is played

[ -x "$BUILD" ] || stop "Frozen build not found: $BUILD"
[ -f "$NET" ] || stop "Network file not found: $NET"
[ "$(sha256 "$BUILD")" = "$BUILD_SHA" ] ||
    stop "Refusing to run: $BUILD is not the frozen program that the plan names (sha256 $BUILD_SHA)."
[ "$(sha256 "$NET")" = "$NET_SHA" ] ||
    stop "Refusing to run: $NET is not the network of attempt 1 (sha256 $NET_SHA)."
if ! git ls-files --error-unmatch "$NET" >/dev/null 2>&1 || ! git diff --quiet HEAD -- "$NET"; then
    stop "Refusing to run: $NET must be in git, unchanged."
fi
# Only a network that its own test kept plays here.
if ! head -1 results/net-a1-verdict.txt 2>/dev/null | grep -q '^KEPT: '; then
    stop "Refusing to run: results/net-a1-verdict.txt does not say that the network of attempt 1 was kept."
fi
if pgrep -x fastchess >/dev/null; then
    stop "Refusing to run: another match (fastchess) is already running."
fi

# ---- tools

# Engine options: the network, and exactly the listed switches on.
options_for() { # <switches that are on>
    local out="option.Hash=32 option.EvalFile=$NET" sw
    for sw in $ALL_SWITCHES; do
        case " $1 " in
            *" $sw "*) out="$out option.$sw=true" ;;
            *) out="$out option.$sw=false" ;;
        esac
    done
    echo "$out"
}

# Writes a settings file if it is not there yet, and commits it if needed.
# Arguments: the file, then the text on standard input.
#
# If the file is there already, it must say exactly what would be written now.
# Otherwise something changed between two runs of this script, and the results
# would be mixed up.
settings() {
    local conf="$1" tries=0 wanted
    wanted="$(cat)"
    [ "$(sha256 "$NET")" = "$NET_SHA" ] && [ "$(sha256 "$BUILD")" = "$BUILD_SHA" ] ||
        stop "Stopping before $conf: $NET or $BUILD has changed since this script started."
    if [ ! -f "$conf" ]; then
        echo "$wanted" >"$conf.tmp"
        mv "$conf.tmp" "$conf"
    elif [ "$(cat "$conf")" != "$wanted" ]; then
        stop "Refusing to run: $conf is there already and does not say what the plan would play now. The lines that differ:
$(diff "$conf" - <<<"$wanted" | grep '^[<>]')"
    fi
    if [ -n "$(git status --porcelain -- "$conf")" ]; then
        git add "$conf"
        until git commit -q -m "Settings for $(basename "$conf" .conf), saved before the match" \
            -m "Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>" -- "$conf"; do
            tries=$((tries + 1))
            [ "$tries" -lt 5 ] || stop "could not commit $conf"
            sleep 5
        done
    fi
}

# Plays a match, and stops unless the record of the match says that this
# program and this network played it.
play_ours() { # <settings file> <match id> <both|one: how many sides have the network>
    play "$1"
    grep -qx "  sha256:     $BUILD_SHA" "results/$2/versions.txt" &&
        grep -qx "  network 1:  $NET sha256 $NET_SHA" "results/$2/versions.txt" ||
        stop "Stopping: by results/$2/versions.txt, that match was not played by $BUILD (sha256 $BUILD_SHA) with $NET (sha256 $NET_SHA)."
    if [ "$3" = "both" ]; then
        grep -qx "  network 2:  $NET sha256 $NET_SHA" "results/$2/versions.txt" ||
            stop "Stopping: by results/$2/versions.txt, the second engine did not play with $NET (sha256 $NET_SHA)."
    fi
}

# Counts read from a match summary.
crashes() { field "$1" "sum(1 for p in v['problems'] if p['kind'] != 'loss on time')"; }
timeouts() { field "$1" "sum(1 for p in v['problems'] if p['kind'] == 'loss on time')"; }
agrees() { field "$1" "v['matches_referee_count'] is True"; }
games() { field "$1" "'%d of at most %d' % (v['games_played'], v['games_expected'])"; }

# How a sequential test ended:
#   PASS         the evidence says the technique helps, and the match was clean
#   HELD         the evidence says PASS, but there was a crash or an illegal
#                move, or our count of the games does not agree with the
#                referee's. Not accepted until somebody has looked.
#   FAIL         the evidence says it does not help
#   NO DECISION  the games ran out
#   NOT PLAYED   there is no finished match
# Crashes and illegal moves void a pass. Losses on time are ordinary losses:
# they are already in the score, and are listed in the summary.
outcome() { # <match id>
    local s="results/$1/summary.json" verdict
    if [ ! -f "results/$1/DONE" ] || [ ! -f "$s" ]; then
        echo "NOT PLAYED"
        return 0
    fi
    verdict="$(field "$s" "(v.get('sprt') or {}).get('verdict', 'NO DECISION')")" || verdict="UNREADABLE"
    if [ "$verdict" = "PASS" ]; then
        if [ "$(crashes "$s")" != "0" ] || [ "$(agrees "$s")" != "True" ]; then
            verdict="HELD"
        fi
    fi
    echo "${verdict:-UNREADABLE}"
}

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
    say "$2 finished: $verdict after $(games "$s") games, crashes or illegal moves: $(crashes "$s"), losses on time: $(timeouts "$s"), count agrees with referee: $(agrees "$s")"
    case "$verdict" in
        PASS) say "$2 is accepted: on for both sides from here on." ;;
        HELD) say "$2 passed on the evidence score but is HELD, not accepted: the match was not clean. Needs a look." ;;
        FAIL | "NO DECISION") say "$2 is not accepted and stays off." ;;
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
ENGINE1_NAME=Tal-net-with-nullmove-lmr
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$(options_for "$JOIN_SWITCHES")"
ENGINE2_NAME=Tal-net-without-nullmove-lmr
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$(options_for "")"
TC=8+0.08
ROUNDS=2000
CONCURRENCY=2
SEED=306
BOOK=openings/8moves_v3.pgn
SPRT="$SPRT_SETTINGS"
CONF
    play_ours "matches/$JOIN_ID.conf" "$JOIN_ID" both
    report_test "$JOIN_ID" "the join"
}

# ---- one step

run_step() { # <step name>
    local step number name switch seed found="" id on
    case "$(outcome "$JOIN_ID")" in
        PASS) ;;
        "NOT PLAYED") stop "The join has no result yet. Play it first: scripts/run-v02-net.sh join" ;;
        FAIL | "NO DECISION" | HELD) stop "The join did not pass (it says: $(outcome "$JOIN_ID")). By the plan the steps are not played until that is understood." ;;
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
            PASS | FAIL | "NO DECISION" | HELD) ;;
            "NOT PLAYED") stop "Step $number ($name) comes before '$1' in the plan and has no result yet. Play it first." ;;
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
ENGINE1_OPTIONS="$(options_for "$on $switch")"
ENGINE2_NAME=Tal-net-without-$name
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$(options_for "$on")"
TC=8+0.08
ROUNDS=2000
CONCURRENCY=2
SEED=$seed
BOOK=openings/8moves_v3.pgn
SPRT="$SPRT_SETTINGS"
CONF
    play_ours "matches/$id.conf" "$id" both
    report_test "$id" "step $number ($name)"
}

# ---- the candidate's ladder

run_ladder() {
    local cand elo id conf s file sum
    case "$(outcome "$JOIN_ID")" in
        PASS) cand="$JOIN_SWITCHES" ;;
        FAIL | "NO DECISION" | HELD) cand="" ;;
        "NOT PLAYED") stop "The join has no result yet, so the candidate is not known. Play it first: scripts/run-v02-net.sh join" ;;
        *) stop "Cannot read the result of $JOIN_ID." ;;
    esac
    # Side by side with the v0.1.0 ladder means the same Stockfish and the same openings.
    # A file that is missing must stop this too: an empty fingerprint would
    # match any line.
    [ -f "$LADDER_REFERENCE/versions.txt" ] || stop "Not found: $LADDER_REFERENCE/versions.txt, the record of the v0.1.0 ladder match."
    for file in "$(command -v stockfish || true)" openings/8moves_v3.pgn; do
        [ -n "$file" ] && [ -f "$file" ] || stop "Not found: ${file:-the program stockfish}"
        sum="$(sha256 "$file")"
        [ "${#sum}" -eq 64 ] || stop "Could not work out the sha256 of $file."
        grep -qE "sha256:? +$sum" "$LADDER_REFERENCE/versions.txt" ||
            stop "$file is not the one that $LADDER_REFERENCE was played with, so the candidate's ladder could not be put side by side with the v0.1.0 ladder."
    done
    for elo in $LADDER_LEVELS; do
        id="v0.2c-vs-sf19-elo$elo-fast"
        conf="matches/v0.2c-ladder-sf$elo-fast.conf"
        settings "$conf" <<CONF
# The candidate's ladder: 200 games against Stockfish 19 with its strength
# dial at $elo. Same time, seed and openings as the v0.1.0 ladder
# (matches/ladder-sf2000-fast.conf). Rules: matches/README.md, "The plan for
# the search steps on top of the network".
# The candidate is the frozen program with the network and the switches that
# passed the join: ${cand:-none}
# Written by scripts/run-v02-net.sh. Network sha256: $NET_SHA
# Build sha256: $BUILD_SHA
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=$id
ENGINE1_NAME=Tal-0.2-candidate
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$(options_for "$cand")"
ENGINE2_NAME=Stockfish19-Elo$elo
ENGINE2_CMD=stockfish
ENGINE2_OPTIONS="option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=$elo"
TC=10+0.1
ROUNDS=100
CONCURRENCY=2
SEED=20261224
BOOK=openings/8moves_v3.pgn
CONF
        play_ours "$conf" "$id" one
        s="results/$id/summary.json"
        say "candidate's ladder, level $elo finished: scored $(field "$s" "round(v['score'], 4)") in $(field "$s" "v['games_played']") games, crashes or illegal moves: $(crashes "$s"), losses on time: $(timeouts "$s"), count agrees with referee: $(agrees "$s")"
        if [ "$(field "$s" "v['score'] > $CONTINUE_ABOVE")" != "True" ]; then
            say "Score is not above $CONTINUE_ABOVE, so the candidate's ladder stops at $elo."
            return 0
        fi
    done
    say "The candidate scored above $CONTINUE_ABOVE at every level. The ladder ends at $elo: the plan has no higher level."
}

# ---- play the parts that were asked for

for part in "$@"; do
    case "$part" in
        join) run_join ;;
        ladder) run_ladder ;;
        *) run_step "$part" ;;
    esac
done
say "run-v02-net.sh finished: $*"
