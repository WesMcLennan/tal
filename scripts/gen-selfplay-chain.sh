#!/bin/bash
# Makes training positions in batches, unattended, until told to stop:
#
#   scripts/gen-selfplay-chain.sh <tal-gen program> <first seed> [label depth] [network] [in-turn]
#
# Start it like this, from the project folder, so that its messages are kept:
#   nohup scripts/gen-selfplay-chain.sh data/bin/tal-gen-<commit> <seed> 6 \
#       nets/<name>.talnet in-turn >> data/selfplay/chain.log 2>&1 &
#
# Each batch is one run of "tal-gen selfplay": Tal plays itself, and the
# local Stockfish (full strength, fixed depth) scores every saved position.
# A batch has its own seed and its own files under data/selfplay/, so a batch
# is either complete or absent. Seeds count up from the first seed; a seed
# that was used already is skipped, so the chain can be restarted.
#
# There are three sorts of batches. The name of the file says which it is:
#
#   sf<depth>-seed<N>.bin      the hand-typed evaluation plays both sides
#   sf<depth>-mix-seed<N>.bin  a network plays against the hand-typed evaluation
#   sf<depth>-net-seed<N>.bin  a network plays both sides
#
# Without a network, the chain makes the first sort. With a network as the fourth
# argument it makes the third. With the word "in-turn" after the network it makes
# all three, one after the other. Then the seed alone decides, by what is left
# over when it is divided by 3: nothing for the first sort, 1 for the second and
# 2 for the third. So a chain that is started again carries on in the same way.
#
# A seed counts as used if a batch of any of the three sorts has it, with any
# label depth, finished or not. The same seed gives the same random openings, and
# no two batches should begin their games alike. If a batch is moved out of
# data/selfplay/, leave its manifest there. Then its seed still counts as used.
# The network must be in git, unchanged, so that the record of the data points at
# exact bytes.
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

GEN="${1:?usage: scripts/gen-selfplay-chain.sh <tal-gen program> <first seed> [label depth] [network] [in-turn]}"
SEED="${2:?missing the first seed, for example 1001}"
DEPTH="${3:-8}"
NET="${4:-}"
ORDER="${5:-}"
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
# Bash would take 0040 for 32, and 008 for a mistake.
case "$SEED" in ''|*[!0-9]*|0?*) say "the first seed must be a whole number, without a zero in front, not '$SEED'"; exit 1 ;; esac
case "$DEPTH" in ''|*[!0-9]*|0*) say "the label depth must be a whole number from 1 up, without a zero in front, not '$DEPTH'"; exit 1 ;; esac
mkdir -p "$OUT"

# Who plays the games: the hand-typed evaluation, a network that is on record, or
# both. "kind" is the part of the file name that says so.
kind=""
PLAYED_BY="the hand-typed evaluation"
if [ -n "$NET" ]; then
    [[ "$NET" =~ ^nets/[A-Za-z0-9._-]+\.talnet$ ]] || { say "the network must be given as nets/<name>.talnet, not as '$NET'"; exit 1; }
    [ -f "$NET" ] || { say "network file not found: $NET"; exit 1; }
    if ! git ls-files --error-unmatch "$NET" >/dev/null 2>&1 || ! git diff --quiet HEAD -- "$NET"; then
        say "the network $NET must be in git first, unchanged"
        exit 1
    fi
    kind="-net"
    PLAYED_BY="the network $NET (sha256 $(shasum -a 256 "$NET" | cut -d' ' -f1))"
fi
case "$ORDER" in
    "") ;;
    in-turn)
        [ -n "$NET" ] || { say "in-turn needs a network: two of the three sorts of batches are played with it"; exit 1; }
        # An older program would only fail at the first batch of the second sort.
        case "$("$GEN" --help 2>&1)" in
            *--opponent*) ;;
            *) say "$GEN is too old for in-turn: it does not know the setting --opponent"; exit 1 ;;
        esac
        PLAYED_BY="three pairings in turn: hand-typed against itself, $PLAYED_BY against hand-typed, and this network against itself"
        ;;
    *) say "the fifth argument can only be the word in-turn, not '$ORDER'"; exit 1 ;;
esac

# Whether there is any file of a batch with this seed: of any sort, with any label
# depth, finished or not.
is_used() {
    local file
    for file in "$OUT"/sf*-seed"$1".bin*; do
        if [ -e "$file" ]; then return 0; fi
    done
    return 1
}

say "chain started: program $GEN (sha256 $(shasum -a 256 "$GEN" | cut -d' ' -f1)), first seed $SEED, Stockfish depth $DEPTH, $GAMES_PER_BATCH games a batch, games played with $PLAYED_BY"

net="$NET" opponent="" pairing=""
while true; do
    if [ -f "$OUT/STOP" ]; then
        say "STOP file found. Chain stopped cleanly. Next unused seed: $SEED"
        exit 0
    fi
    if pgrep -x fastchess >/dev/null; then
        sleep 60
        continue
    fi
    if is_used "$SEED"; then
        SEED=$((SEED + 1))
        continue
    fi
    if [ "$ORDER" = in-turn ]; then
        case $((SEED % 3)) in
            0) kind=""     net=""     opponent=""           pairing=" (hand-typed against itself)" ;;
            1) kind="-mix" net="$NET" opponent="hand-typed" pairing=" (network against hand-typed)" ;;
            2) kind="-net" net="$NET" opponent=""           pairing=" (network against itself)" ;;
        esac
    fi
    file="$OUT/sf$DEPTH$kind-seed$SEED.bin"
    threads="$(cat "$OUT/THREADS" 2>/dev/null || echo 3)"
    case "$threads" in ''|*[!0-9]*|0) threads=3 ;; esac
    start="$(date +%s)"
    # ${net:+...}: the two words "--net <file>" if a network plays, else nothing.
    if ! "$GEN" selfplay --out "$file" --games "$GAMES_PER_BATCH" --seed "$SEED" \
        --blocklist "$BLOCKLIST" --label-engine stockfish --label-depth "$DEPTH" \
        --threads "$threads" ${net:+--net "$net"} ${opponent:+--opponent "$opponent"} \
        >"$OUT/last-batch.log" 2>&1; then
        say "batch with seed $SEED FAILED. Last lines of its output:"
        tail -5 "$OUT/last-batch.log"
        exit 1
    fi
    records=$(( $(stat -f %z "$file") / 32 ))
    say "seed $SEED done$pairing: $records positions in $(( $(date +%s) - start )) s with $threads threads"
    SEED=$((SEED + 1))
done

# The chain never ends here if all goes well. But after some mistakes, such as a sum
# that cannot be worked out, bash leaves the loop and carries on below it.
say "THE CHAIN BROKE OFF at seed $SEED. Nobody asked it to stop. Bash says why, in the lines above this one"
exit 1
