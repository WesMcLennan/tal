#!/bin/bash
# Makes training positions in batches, unattended, until told to stop:
#
#   scripts/gen-selfplay-chain.sh <tal-gen program> <first seed> [label depth] [network]
#
# Start it like this, from the project folder, so that its messages are kept:
#   nohup scripts/gen-selfplay-chain.sh data/bin/tal-gen-<commit> <seed> 6 \
#       nets/<name>.talnet >> data/selfplay/chain.log 2>&1 &
#
# Each batch is one run of "tal-gen selfplay": Tal plays itself, and the
# local Stockfish (full strength, fixed depth) scores every saved position.
# A batch has its own seed and its own files under data/selfplay/, so a batch
# is either complete or absent. Seeds count up from the first seed; a seed
# whose file already exists is skipped, so the chain can be restarted.
#
# With a network as the fourth argument, Tal plays the games with that network
# as its evaluation and not with the hand-typed one. The network must be in
# git, unchanged, so that the record of the data points at exact bytes. Such
# batches are called sf<depth>-net-seed<N>.bin, so that the two kinds cannot
# be mixed up. Give them seeds that no other batch has used.
#
# This is not a measurement: games use a fixed number of positions per move
# and no clock, so the result is the same on a busy laptop as on an idle one.
# But it uses the processor, so it would spoil a match. It waits while a
# match is being played, and matches should not be started while it runs.
#
# To stop it cleanly:      touch data/selfplay/STOP
#   (the batch in progress finishes first; remove the file to run again)
# Games played at once:    the number in data/selfplay/THREADS, read before
#   each batch (default 3). It changes the speed, never the data.
#
# The test openings are kept out by the block-list (data/blocklist.bin, made
# with "tal-data blocklist"). The chain refuses to start without it.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

GEN="${1:?usage: scripts/gen-selfplay-chain.sh <tal-gen program> <first seed> [label depth] [network]}"
SEED="${2:?missing the first seed, for example 1001}"
DEPTH="${3:-8}"
NET="${4:-}"
GAMES_PER_BATCH=3000
OUT="data/selfplay"
BLOCKLIST="data/blocklist.bin"

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/gen-selfplay-chain.sh" "$@"
fi

say() { echo "$(date '+%Y-%m-%d %H:%M:%S')  $*"; }

[ -x "$GEN" ] || { say "tal-gen program not found: $GEN"; exit 1; }
[ -f "$BLOCKLIST" ] || { say "block-list not found: $BLOCKLIST (make it with tal-data blocklist)"; exit 1; }
command -v stockfish >/dev/null || { say "stockfish is not installed"; exit 1; }
case "$SEED" in ''|*[!0-9]*) say "the seed must be a whole number"; exit 1 ;; esac
case "$DEPTH" in ''|*[!0-9]*) say "the label depth must be a whole number"; exit 1 ;; esac
mkdir -p "$OUT"

# Who plays the games: the hand-typed evaluation, or a network that is on record.
KIND=""
PLAYED_BY="the hand-typed evaluation"
if [ -n "$NET" ]; then
    [[ "$NET" =~ ^nets/[A-Za-z0-9._-]+\.talnet$ ]] || { say "the network must be given as nets/<name>.talnet, not as '$NET'"; exit 1; }
    [ -f "$NET" ] || { say "network file not found: $NET"; exit 1; }
    if ! git ls-files --error-unmatch "$NET" >/dev/null 2>&1 || ! git diff --quiet HEAD -- "$NET"; then
        say "the network $NET must be in git first, unchanged"
        exit 1
    fi
    KIND="-net"
    PLAYED_BY="the network $NET (sha256 $(shasum -a 256 "$NET" | cut -d' ' -f1))"
fi

say "chain started: program $GEN (sha256 $(shasum -a 256 "$GEN" | cut -d' ' -f1)), first seed $SEED, Stockfish depth $DEPTH, $GAMES_PER_BATCH games a batch, games played with $PLAYED_BY"

while [ ! -f "$OUT/STOP" ]; do
    if pgrep -x fastchess >/dev/null; then
        sleep 60
        continue
    fi
    file="$OUT/sf$DEPTH$KIND-seed$SEED.bin"
    if [ -e "$file" ] || [ -e "$file.part" ]; then
        SEED=$((SEED + 1))
        continue
    fi
    threads="$(cat "$OUT/THREADS" 2>/dev/null || echo 3)"
    case "$threads" in ''|*[!0-9]*|0) threads=3 ;; esac
    start="$(date +%s)"
    # ${NET:+...}: the two words "--net <file>" if a network was given, else nothing.
    if ! "$GEN" selfplay --out "$file" --games "$GAMES_PER_BATCH" --seed "$SEED" \
        --blocklist "$BLOCKLIST" --label-engine stockfish --label-depth "$DEPTH" \
        --threads "$threads" ${NET:+--net "$NET"} >"$OUT/last-batch.log" 2>&1; then
        say "batch with seed $SEED FAILED. Last lines of its output:"
        tail -5 "$OUT/last-batch.log"
        exit 1
    fi
    records=$(( $(stat -f %z "$file") / 32 ))
    say "seed $SEED done: $records positions in $(( $(date +%s) - start )) s with $threads threads"
    SEED=$((SEED + 1))
done

say "STOP file found. Chain stopped cleanly. Next unused seed: $SEED"
