#!/bin/bash
# Trains the candidate networks of Phase 2, round 2, and says which one plays,
# by the rules in matches/README.md ("The plan for Phase 2, round 2"):
#
#   scripts/train-round2.sh <attempt number>
#   example: scripts/train-round2.sh 2
#
# From attempt 3 on, the program that makes the pool (tal-data) has to be named in
# front of the command, because it must be newer than the usual one:
#
#   TAL_R2_DATA_TOOL=data/bin/tal-data-<commit> scripts/train-round2.sh 3
#
# The newer one leaves out positions close to the 50-move rule if their scores were
# lowered because of it (docs/phase2-design.md, section 5.6). The script refuses a
# program or a pool that is older than this rule.
#
# 1. Builds one pool from every finished batch in data/selfplay/. The two
#    batches that round 1 kept apart (the last two by name, sf8-seed1014 and
#    sf8-seed1015) are kept apart again, so the validation loss is measured
#    on exactly the same positions as attempt 1's.
# 2. Makes three training runs that differ only in passes and batch size:
#       b4096-p20   20 passes, batch 4,096 (attempt 1's settings)
#       b4096-p30   30 passes, batch 4,096
#       b8192-p20   20 passes, batch 8,192
# 3. Takes the run whose final state has the lowest validation loss, writes
#    it as nets/tal-r2-a<N>.talnet and checks that file with the engine's own
#    arithmetic.
# 4. Prints what belongs in nets/README.md.
#
# Nothing is played and nothing is committed here. No choice is made by
# looking at games: there are none yet. Safe to interrupt: run it again and
# it carries on (a finished pool and finished runs are kept, an interrupted
# run is resumed).
#
# It uses every processor core for some minutes, so not while a match is
# being played. The training-data chain must have stopped, so that the set of
# batches cannot change under it.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

N="${1:?usage: scripts/train-round2.sh <attempt number>, for example 2}"
case "$N" in '' | *[!0-9]* | 0* | 1) echo "The attempt number must be a whole number from 2 up, got '$N'." >&2; exit 2 ;; esac

# The tools that rebuild attempt 1's pool and network byte for byte.
DATA_TOOL="${TAL_R2_DATA_TOOL:-data/bin/tal-data-0fd8a81}"
TRAIN_TOOL="${TAL_R2_TRAIN_TOOL:-data/bin/tal-train-0fd8a81}"
# Where things are. The other TAL_R2_* settings exist so that this script can be
# tried on a few batches in a scratch folder; a real run uses none of these.
BATCHES="${TAL_R2_BATCHES:-data/selfplay}"
BLOCKLIST="${TAL_R2_BLOCKLIST:-data/blocklist.bin}"
POOL="${TAL_R2_POOL:-data/pool-r2-a$N.bin}"
RUNS="${TAL_R2_RUNS:-training}"
NET="${TAL_R2_NET:-nets/tal-r2-a$N.talnet}"
SEED=1

say() { echo "$(date '+%Y-%m-%d %H:%M:%S')  $*"; }
stop() { say "$*"; exit 1; }

[ -x "$DATA_TOOL" ] || stop "Not found: $DATA_TOOL"
[ -x "$TRAIN_TOOL" ] || stop "Not found: $TRAIN_TOOL"
[ -f "$BLOCKLIST" ] || stop "Not found: $BLOCKLIST"
# An older tal-data would make a pool without the 50-move rule and not say so.
if [ "$N" -ge 3 ]; then
    case "$("$DATA_TOOL" pool --help 2>&1)" in
        *--counter-limit*) ;;
        *) stop "$DATA_TOOL is too old for attempt $N. It does not know the setting --counter-limit, so positions with wrong scores close to the 50-move rule would stay in the pool. Name a newer one: TAL_R2_DATA_TOOL=data/bin/tal-data-<commit> scripts/train-round2.sh $N" ;;
    esac
fi
if pgrep -x fastchess >/dev/null; then
    stop "Refusing to run: a match (fastchess) is being played. Training would slow both engines down."
fi
# The chain writes into data/selfplay. A trial on batches somewhere else is
# not touched by it.
# (The pattern is the one in scripts/run-match.sh: it finds the chain itself, not
# a program that only has the name of the script somewhere in its command.)
if [ "$BATCHES" = "data/selfplay" ] && pgrep -f '^([^ ]*/)?bash ([^-].*)?gen-selfplay-chain[.]sh' >/dev/null; then
    stop "Refusing to run: the training-data chain is running. Stop it first (touch data/selfplay/STOP and wait), so that the set of batches stays the same."
fi
if [ -e "$NET" ]; then
    stop "Refusing to run: $NET is there already. Attempt $N has its network; another training needs another attempt number."
fi

# ---- 1. the pool

if [ -f "$POOL" ] && grep -qx 'status: VALID' "$POOL.manifest.txt" 2>/dev/null; then
    say "pool: $POOL is there already and valid, using it"
else
    shopt -s nullglob
    batches=("$BATCHES"/*.bin)
    shopt -u nullglob
    [ "${#batches[@]}" -ge 3 ] || stop "Fewer than three finished batches in $BATCHES."
    # The last two by name are the validation batches. They must be the two of round 1.
    sorted="$(printf '%s\n' "${batches[@]}" | LC_ALL=C sort)"
    last_two="$(tail -2 <<<"$sorted" | xargs -n1 basename | tr '\n' ' ')"
    [ "$last_two" = "sf8-seed1014.bin sf8-seed1015.bin " ] ||
        stop "The last two batches by name are '$last_two', not sf8-seed1014.bin and sf8-seed1015.bin. The validation set would not be round 1's."
    say "pool: building $POOL from ${#batches[@]} batches"
    rm -f "$POOL" "$POOL.manifest.txt"
    "$DATA_TOOL" pool --out "$POOL" --seed "$SEED" --blocklist "$BLOCKLIST" --validation-files 2 "${batches[@]}" >"$POOL.log" 2>&1 ||
        stop "The pool could not be built. See $POOL.log"
    grep -qx 'status: VALID' "$POOL.manifest.txt" || stop "The pool's manifest does not say VALID. See $POOL.log"
fi
# The pool may have been there already, and an older tal-data may have made it.
if [ "$N" -ge 3 ] && ! grep -qE '^limit for the 50-move counter: [0-9]+ half-moves' "$POOL.manifest.txt"; then
    stop "$POOL was made without a limit for the 50-move counter, and attempt $N needs one. Move this file, its manifest and all of $RUNS/r2-a$N-* away, then start again."
fi
say "pool: $(grep -E '^Records in the pool' "$POOL.log" 2>/dev/null || echo "see $POOL.manifest.txt")"

# ---- 2. three training runs

# name:passes:batch
RUN_LIST="b4096-p20:20:4096 b4096-p30:30:4096 b8192-p20:20:8192"

final_loss() { # <run folder>: the validation loss after the last pass, from its log
    python3 -I - "$1/log.txt" <<'PY'
import sys
last = None
for line in open(sys.argv[1]):
    parts = line.split()
    # A pass line starts with the pass number, then training loss, then validation loss.
    if len(parts) >= 3 and parts[0].isdigit():
        last = (int(parts[0]), parts[2])
if last is None:
    sys.exit("no pass line in " + sys.argv[1])
print(last[1])
PY
}
finished() { grep -q '^# Finished after' "$1/log.txt" 2>/dev/null; }

for run in $RUN_LIST; do
    IFS=: read -r name passes batch <<<"$run"
    dir="$RUNS/r2-a$N-$name"
    if finished "$dir"; then
        say "run $name: finished already"
    elif [ -d "$dir" ] && ls "$dir"/checkpoint-*.bin >/dev/null 2>&1; then
        say "run $name: going on from its newest checkpoint"
        "$TRAIN_TOOL" train --data "$POOL" --run "$dir" --resume --blocklist "$BLOCKLIST" >>"$dir.out" 2>&1 ||
            stop "Training run $name failed. See $dir.out"
    else
        say "run $name: $passes passes, batch $batch"
        "$TRAIN_TOOL" train --data "$POOL" --run "$dir" --seed "$SEED" --blocklist "$BLOCKLIST" \
            --passes "$passes" --batch "$batch" >"$dir.out" 2>&1 ||
            stop "Training run $name failed. See $dir.out"
    fi
    finished "$dir" || stop "Training run $name did not finish. See $dir.out"
    say "run $name: validation loss after the last pass $(final_loss "$dir")"
done

# ---- 3. the one that plays

best="" best_loss=""
for run in $RUN_LIST; do
    IFS=: read -r name passes batch <<<"$run"
    loss="$(final_loss "$RUNS/r2-a$N-$name")"
    if [ -z "$best" ] || python3 -I -c "import sys; sys.exit(0 if float(sys.argv[1]) < float(sys.argv[2]) else 1)" "$loss" "$best_loss"; then
        best="$name"
        best_loss="$loss"
    fi
done
say "lowest validation loss: run $best with $best_loss. That run plays as attempt $N; the other two do not play."

best_dir="$RUNS/r2-a$N-$best"
"$TRAIN_TOOL" export --run "$best_dir" --out "$NET" >"$best_dir.export.out" 2>&1 ||
    stop "The network could not be written. See $best_dir.export.out"
"$TRAIN_TOOL" check-net --run "$best_dir" --net "$NET" --data "$POOL" >"$best_dir.check-net.out" 2>&1 ||
    stop "check-net FAILED for $NET. It must not play. See $best_dir.check-net.out"
say "network written and checked: $NET ($(stat -f %z "$NET") bytes, sha256 $(shasum -a 256 "$NET" | cut -d' ' -f1))"

# ---- 4. for the record

echo
echo "For nets/README.md, before any game:"
for run in $RUN_LIST; do
    IFS=: read -r name passes batch <<<"$run"
    echo "  run r2-a$N-$name: $passes passes, batch $batch, validation loss after the last pass $(final_loss "$RUNS/r2-a$N-$name")"
done
echo "  chosen: r2-a$N-$best"
echo "  pool: $POOL, sha256 $(shasum -a 256 "$POOL" | cut -d' ' -f1)"
# Enough lines to see where every record went: what came in, what was dropped and why,
# what is left ("records"), and how much of that is the validation set.
grep -E '^(limit for the 50-move counter|input files|records in all inputs|dropped in all, .*|records|validation set.*): ' "$POOL.manifest.txt" |
    sed 's/^/  pool manifest: /' || true
echo "  check-net, last lines:"
tail -6 "$best_dir.check-net.out" | sed 's/^/    /'
echo "  and both files of the network in the list of big and small files. This prints what belongs there:"
echo "    cargo run --release -p tal-train -- shrink --net $NET --out <new file>.talnet"
