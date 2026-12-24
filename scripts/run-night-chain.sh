#!/bin/bash
# The quiet block: every recorded match that is waiting, one after another,
# unattended.
#
#   scripts/run-night-chain.sh [<attempt number> <network file> <frozen build>]
#
# Start it like this, from the project folder, and leave the laptop alone:
#   nohup scripts/run-night-chain.sh 1 nets/NAME.talnet builds/tal-p2r1 \
#       >> results/night-chain.log 2>&1 &
#
# Order of play:
#   1. The fast ladder levels that v0.1.0 has not finished, by the ladder's own
#      rule (scripts/run-ladder.sh: up a level only after a score above 70%).
#   2. v0.2 steps 0, 1 and 2: the self-check, null-move pruning and late-move
#      reductions (scripts/run-v02-steps.sh).
#   3. If a network is named: the network experiment
#      (scripts/run-net-experiment.sh, plan in matches/README.md).
#   4. The slow confirmation match at the last ladder level.
#   5. The remaining v0.2 steps.
#
# The order is not a match setting. Every match's settings are committed
# before its first game by the scripts called here, and no result depends on
# what was played before it: each match uses its own frozen builds, its own
# seed and the same test openings.
#
# Why this order (decided 24 December 2026, before any of these matches): the
# ladder tells us Tal's level; the two search techniques are finished and are
# the surest gain (docs/research/README.md); the network's test can take from
# one hour to many.
#
# While this runs, NOTHING else may run on the laptop. The
# script refuses to start while the training-data chain or a match is running.
# A part that stops with an error is written to the log, and the later parts
# still run if they do not need it.

set -uo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

ATTEMPT="${1:-}"
NET="${2:-}"
BUILD="${3:-}"
if [ -n "$ATTEMPT" ] && { [ -z "$NET" ] || [ -z "$BUILD" ]; }; then
    echo "usage: scripts/run-night-chain.sh [<attempt number> <network file> <frozen build>]" >&2
    exit 2
fi

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-night-chain.sh" "$@"
fi

say() { echo "$(date '+%Y-%m-%d %H:%M:%S')  night chain: $*"; }

if pgrep -x fastchess >/dev/null; then
    say "refusing to start: a match (fastchess) is already running."
    exit 1
fi
if pgrep -f 'gen-selfplay-chain[.]sh' >/dev/null; then
    say "refusing to start: the training-data chain is running. Stop it first (touch data/selfplay/STOP and wait)."
    exit 1
fi

part() {
    # part <name> <command...>: run one part, log how it ended, never stop the chain.
    local name="$1"; shift
    say "START $name"
    "$@"
    local code=$?
    if [ "$code" -eq 0 ]; then
        say "END   $name: finished"
    else
        say "END   $name: STOPPED with exit code $code (see the lines above)"
    fi
    return 0
}

say "started. Network attempt: ${ATTEMPT:-none}${NET:+, network $NET, build $BUILD}"

part "fast ladder levels" env TAL_LADDER_FAST_ONLY=1 scripts/run-ladder.sh
part "v0.2 steps 0 to 2" env TAL_V02_LAST_STEP=2 scripts/run-v02-steps.sh
if [ -n "$ATTEMPT" ]; then
    part "network experiment, attempt $ATTEMPT" scripts/run-net-experiment.sh "$ATTEMPT" "$NET" "$BUILD"
fi
part "slow ladder match" scripts/run-ladder.sh
part "v0.2 steps 3 to 5" scripts/run-v02-steps.sh
if [ -n "$ATTEMPT" ]; then
    # The experiment's last match needs the ladder finished. If the ladder was
    # not finished when the experiment ran, this plays what is still missing;
    # everything already played is skipped.
    part "network experiment, attempt $ATTEMPT, anything still missing" scripts/run-net-experiment.sh "$ATTEMPT" "$NET" "$BUILD"
fi

say "complete"
