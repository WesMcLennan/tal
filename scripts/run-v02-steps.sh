#!/bin/bash
# Tests the v0.2 search techniques one at a time, unattended, by the rules in
# matches/README.md ("The plan for Tal v0.2"):
#
#   step 0  the development build with every new switch off, against v0.1.0
#   step 1  null-move pruning
#   step 2  late-move reductions with principal variation search
#   step 3  reverse futility pruning
#   step 4  aspiration windows
#   step 5  static exchange evaluation
#
# Each step is a sequential test (SPRT): the build with the new technique on
# plays the same build with it off. Techniques that already passed are on for
# both sides. A technique that does not pass stays off for the later steps.
#
# The settings file for each step is written and committed just before its
# match, because it depends on which earlier steps passed. The rules for
# writing it are fixed here and in matches/README.md, in advance.
#
# Safe to interrupt: run it again and it carries on.
#
# With TAL_V02_LAST_STEP=2 in front of the command it ends after step 2.
#
# PLAN AMENDED ON 24 DECEMBER 2026 (matches/README.md, "The plan for the search
# steps on top of the network"): steps 3 to 5 are played with the network on
# both sides, by scripts/run-v02-net.sh. This script never plays them: it ends
# after step 2 whatever TAL_V02_LAST_STEP says.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
source scripts/play.sh

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-v02-steps.sh" "$@"
fi

BUILD="builds/tal-v0.2-dev"
if [ ! -x "$BUILD" ]; then
    echo "Build it first: scripts/build-release.sh v0.2-dev"
    exit 1
fi

LAST_STEP="${TAL_V02_LAST_STEP:-5}"
case "$LAST_STEP" in
    [0-5]) ;;
    *) echo "TAL_V02_LAST_STEP must be a step from 0 to 5, not '$LAST_STEP'."; exit 1 ;;
esac

# Steps 3 to 5 have moved (see the top of this file).
MOVED=""
if [ "$LAST_STEP" -gt 2 ]; then
    LAST_STEP=2
    MOVED="yes"
fi

STEPS="1:nullmove:UseNullMove 2:lmr:UseLateMoveReductions 3:rfp:UseReverseFutility 4:aspiration:UseAspiration 5:see:UseSee"
ALL_SWITCHES="UseNullMove UseLateMoveReductions UseReverseFutility UseAspiration UseSee"
# model=logistic: the 0 and 20 are ordinary Elo, the same scale used everywhere
# else in this project.
SPRT_SETTINGS="elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic"

# Engine options with exactly the listed switches on.
options_for() {
    local out="option.Hash=32" sw
    for sw in $ALL_SWITCHES; do
        case " $1 " in
            *" $sw "*) out="$out option.$sw=true" ;;
            *) out="$out option.$sw=false" ;;
        esac
    done
    echo "$out"
}

field() { python3 -I -c "import json,sys; v=json.load(open(sys.argv[1])); print(eval(sys.argv[2]))" "$1" "$2"; }

# ---- step 0
play matches/v0.2-step0-selfcheck.conf
s0="results/v0.2-step0-selfcheck/summary.json"
level="$(field "$s0" "v['elo_low'] is not None and v['elo_high'] is not None and v['elo_low'] <= 0 <= v['elo_high']")"
clean="$(field "$s0" "sum(1 for p in v['problems'] if p['kind'] != 'loss on time') == 0 and v['matches_referee_count'] is True")"
say "step 0 finished: score $(field "$s0" "round(v['score'], 3)"), level within margin: $level, clean: $clean"
if [ "$level" != "True" ] || [ "$clean" != "True" ]; then
    say "Step 0 did not come out level and clean. Stopping: the test setup needs looking at first."
    exit 2
fi

# ---- steps 1 to 5
accepted=""
for step in $STEPS; do
    IFS=: read -r number name switch <<<"$step"
    if [ "$number" -gt "$LAST_STEP" ]; then
        if [ -n "$MOVED" ]; then
            say "stopping before step $number: steps 3 to 5 are played with the network, by scripts/run-v02-net.sh (plan amended on 24 December 2026)."
        else
            say "stopping before step $number. The rest is left for later (TAL_V02_LAST_STEP)."
        fi
        exit 0
    fi
    id="v0.2-step$number-$name"
    conf="matches/$id.conf"
    if [ ! -f "$conf" ]; then
        cat >"$conf.tmp" <<CONF
# v0.2 step $number: does $switch make Tal stronger? Sequential test (SPRT).
# Written by scripts/run-v02-steps.sh by the rules in matches/README.md.
# Switches that passed earlier steps are on for both sides:${accepted:- none}
# Saved to git before the match is played. Do not edit afterwards.
MATCH_ID=$id
ENGINE1_NAME=Tal-dev-with-$name
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$(options_for "$accepted $switch")"
ENGINE2_NAME=Tal-dev-without-$name
ENGINE2_CMD=$BUILD
ENGINE2_OPTIONS="$(options_for "$accepted")"
TC=8+0.08
ROUNDS=2000
CONCURRENCY=2
SEED=$((300 + number))
BOOK=openings/8moves_v3.pgn
SPRT="$SPRT_SETTINGS"
CONF
        mv "$conf.tmp" "$conf"
    fi
    # Commit the settings if they are not committed yet (also covers a run
    # that was interrupted between writing the file and committing it).
    if [ -n "$(git status --porcelain -- "$conf")" ]; then
        tries=0
        # While another git command is at work in this folder, neither of these
        # two can do anything. So both are tried again.
        until git add "$conf" &&
            git commit -q -m "Settings for $id, saved before the match" \
                -m "Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>" -- "$conf"; do
            tries=$((tries + 1))
            [ "$tries" -lt 5 ] || { say "could not commit $conf"; exit 3; }
            sleep 5
        done
    fi

    play "$conf"
    summary="results/$id/summary.json"
    verdict="$(field "$summary" "(v.get('sprt') or {}).get('verdict', 'NO DECISION')")"
    # Crashes and illegal moves void a pass. Losses on time are ordinary
    # losses: they are already in the score, and are listed in the summary.
    problems="$(field "$summary" "sum(1 for p in v['problems'] if p['kind'] != 'loss on time')")"
    timeouts="$(field "$summary" "len(v['problems']) - sum(1 for p in v['problems'] if p['kind'] != 'loss on time')")"
    say "step $number ($name) finished: $verdict, games $(field "$summary" "v['games_played']"), crashes or illegal moves: $problems, losses on time: $timeouts"

    agrees="$(field "$summary" "v['matches_referee_count']")"
    if [ "$verdict" = "PASS" ] && [ "$problems" = "0" ] && [ "$agrees" = "True" ]; then
        accepted="$accepted $switch"
    elif [ "$verdict" = "PASS" ]; then
        say "step $number passed on the evidence score but is HELD, not accepted: crashes or illegal moves $problems, count agrees with referee: $agrees. Needs a look."
    fi
    if [ "$number" = "2" ] && [ "${accepted%"$switch"}" = "$accepted" ]; then
        say "Step 2 was not accepted. Step 3 builds on it, so stopping here to look for a bug."
        break
    fi
done

say "accepted switches:${accepted:- none}"
echo "${accepted# }" >results/v0.2-accepted.txt
say "v0.2 steps complete"
