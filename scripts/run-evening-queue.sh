#!/bin/bash
# The match queue written on 24 December 2026: everything that is planned and
# waiting, one match after another, unattended.
#
# Start it like this, from the project folder, and leave the laptop alone:
#   nohup scripts/run-evening-queue.sh >> results/evening-queue.log 2>&1 &
#
# Order of play (matches/README.md, "The plan for the search steps on top of
# the network"):
#   1. the join: null-move pruning and late-move reductions with the network
#   2. the candidate's ladder against Stockfish 19, from 2200 upwards
#   3. step 3, reverse futility pruning
#   4. step 5, static exchange evaluation
#   5. the slow match that the v0.1.0 plan still owes (scripts/run-ladder.sh)
#   6. step 4, aspiration windows
#
# The order is not a match setting. Every match's settings are committed
# before its first game by the scripts called here, and every match uses its
# own frozen builds, its own seed and the same test openings.
#
# While this runs, NOTHING else may run on the laptop. If the
# training-data chain is running, this script asks it to stop and waits until
# it has. A part that stops with an error is written to the log, and the
# later parts still run if they do not need it.
#
# Safe to interrupt: run it again and it carries on where it was.

set -uo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-evening-queue.sh" "$@"
fi

say() { echo "$(date '+%Y-%m-%d %H:%M:%S')  evening queue: $*"; }

if pgrep -x fastchess >/dev/null; then
    say "refusing to start: a match (fastchess) is already running."
    exit 1
fi

# The training-data chain slows both engines down, and scripts/run-match.sh
# refuses to play while it runs. Its own way of stopping is the STOP file: it
# finishes the batch it is making and then ends.
if pgrep -f 'gen-selfplay-chain[.]sh' >/dev/null; then
    say "the training-data chain is running: asking it to stop after its current batch"
    touch data/selfplay/STOP
    waited=0
    while pgrep -f 'gen-selfplay-chain[.]sh' >/dev/null; do
        if [ "$waited" -ge 3600 ]; then
            say "the training-data chain did not stop within an hour. Not starting."
            exit 1
        fi
        sleep 20
        waited=$((waited + 20))
    done
    say "the training-data chain has stopped"
fi

part() {
    # part <name> <command...>: run one part, log how it ended, never stop the queue.
    local name="$1"
    shift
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

say "started"

part "the join" scripts/run-v02-net.sh join
part "the candidate's ladder" scripts/run-v02-net.sh ladder
part "step 3, reverse futility pruning" scripts/run-v02-net.sh rfp
part "step 5, static exchange evaluation" scripts/run-v02-net.sh see
part "the slow ladder match of v0.1.0" scripts/run-ladder.sh
part "step 4, aspiration windows" scripts/run-v02-net.sh aspiration

say "complete"
