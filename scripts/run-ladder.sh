#!/bin/bash
# Plays the pre-agreed "ladder" for Tal v0.1.0, start to finish, unattended:
#
#   1. The 200-game fast match against Stockfish set to 1320.
#   2. If Tal scored MORE than 70%, the same match at 1600. Then 1800. Then 2000.
#      Stop at the first level where Tal scores 70% or less (or after 2000).
#   3. One slow confirmation match (60 games) at the last level played.
#
# These rules were fixed and committed before the first game. See
# matches/README.md. Safe to interrupt: run it again and it resumes.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

LEVELS="1320 1600 1800 2000"
CONTINUE_ABOVE="0.70"
last=""

for elo in $LEVELS; do
    conf="matches/ladder-sf$elo-fast.conf"
    scripts/run-match.sh "$conf" >/dev/null
    last="$elo"
    id="$(grep '^MATCH_ID=' "$conf" | cut -d= -f2)"
    score="$(python3 -c "import json; print(json.load(open('results/$id/summary.json'))['score'])")"
    echo "$(date '+%Y-%m-%d %H:%M:%S')  level $elo finished: Tal scored $score"
    if ! python3 -c "import sys; sys.exit(0 if $score > $CONTINUE_ABOVE else 1)"; then
        echo "Score is not above $CONTINUE_ABOVE, so the ladder stops at $elo."
        break
    fi
done

echo "$(date '+%Y-%m-%d %H:%M:%S')  starting the slow confirmation match at level $last"
scripts/run-match.sh "matches/slow-sf$last.conf" >/dev/null
echo "$(date '+%Y-%m-%d %H:%M:%S')  ladder complete"
