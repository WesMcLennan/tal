#!/bin/bash
# Runs everything that is queued, one match at a time, on an idle laptop:
#
#   1. The replay of ladder level 1600 (see matches/ladder-sf1600-fast-replay.conf).
#   2. The rest of the v0.1.0 ladder, by its original rules. The step-up
#      decision at 1600 uses the REPLAY's score, because the first run was
#      disturbed. If the replay is 70% or less, the ladder stops at 1600 and
#      the slow confirmation match is played at 1600.
#   3. The v0.2 search steps (scripts/run-v02-steps.sh).
#
# Safe to interrupt: run it again and it carries on.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-overnight.sh" "$@"
fi

say() { echo "$(date '+%Y-%m-%d %H:%M:%S')  $*"; }

scripts/run-match.sh matches/ladder-sf1600-fast-replay.conf >/dev/null
replay="$(python3 -I -c "import json; print(json.load(open('results/v0.1.0-vs-sf19-elo1600-fast-replay/summary.json'))['score'])")"
say "level 1600 replay finished: Tal scored $replay"

if python3 -I -c "import sys; sys.exit(0 if $replay > 0.70 else 1)"; then
    scripts/run-ladder.sh
else
    say "Replay score is not above 0.70, so the ladder stops at 1600."
    scripts/run-match.sh matches/slow-sf1600.conf >/dev/null
    say "ladder complete (stopped at 1600)"
fi

say "starting the v0.2 search steps"
scripts/run-v02-steps.sh
say "overnight run complete"
