#!/bin/bash
# Plays one match from a settings file:  scripts/run-match.sh matches/<name>.conf
#
# Honesty guard: the settings file must already be committed to git, unchanged.
# That way the settings are on record before any game is played.
#
# Safe to interrupt. Run the same command again and it carries on from the
# last saved point. Everything goes to results/<MATCH_ID>/:
#
#   games.pgn             every game
#   log.txt               what fastchess printed
#   versions.txt          exact versions of everything involved
#   match.conf            copy of the settings used
#   summary.md / .json    the result, written when the match finishes
#   DONE                  marker: the match is complete
#
# Optional setting SPRT (for example "elo0=0 elo1=20 alpha=0.05 beta=0.05")
# turns the match into a sequential test: it stops as soon as the evidence
# is strong enough either way, and ROUNDS becomes the most it may play.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh

CONF="${1:?usage: scripts/run-match.sh matches/<name>.conf}"

if ! git ls-files --error-unmatch "$CONF" >/dev/null 2>&1 || ! git diff --quiet HEAD -- "$CONF"; then
    echo "Refusing to run: $CONF must be committed to git first, unchanged."
    exit 1
fi

# Settings every match file must define.
MATCH_ID="" ENGINE1_NAME="" ENGINE1_CMD="" ENGINE1_OPTIONS=""
ENGINE2_NAME="" ENGINE2_CMD="" ENGINE2_OPTIONS=""
TC="" ROUNDS="" CONCURRENCY="" SEED="" BOOK="" SPRT=""
source "$CONF"
for name in MATCH_ID ENGINE1_NAME ENGINE1_CMD ENGINE2_NAME ENGINE2_CMD TC ROUNDS CONCURRENCY SEED BOOK; do
    if [ -z "${!name}" ]; then
        echo "Setting $name is missing from $CONF"
        exit 1
    fi
done

OUT="results/$MATCH_ID"
STATE="$PWD/$OUT/fastchess-state.json"
mkdir -p "$OUT"

if [ -f "$OUT/DONE" ]; then
    echo "$MATCH_ID is already finished. See $OUT/summary.md"
    exit 0
fi

# A path with a slash is a file in this project; a bare name is looked up on PATH.
resolve() {
    case "$1" in
        */*) echo "$PWD/$1" ;;
        *) command -v "$1" || true ;;
    esac
}
E1="$(resolve "$ENGINE1_CMD")"
E2="$(resolve "$ENGINE2_CMD")"
for engine in "$E1" "$E2"; do
    if [ ! -x "$engine" ]; then
        echo "Engine program not found: '$engine'"
        exit 1
    fi
done
if [ ! -f "$BOOK" ]; then
    echo "Opening file not found: $BOOK (run scripts/setup-tools.sh)"
    exit 1
fi

# One match at a time: two at once would share the processor and spoil both.
if pgrep -x fastchess >/dev/null; then
    echo "Refusing to run: another match (fastchess) is already running."
    exit 1
fi

engine_id() { printf 'uci\nquit\n' | "$1" 2>/dev/null | grep '^id name' | head -1; }

if [ -f "$STATE" ]; then
    # The engines must be exactly the ones the match started with.
    for engine in "$E1" "$E2"; do
        if ! grep -q "sha256: *$(shasum -a 256 "$engine" | cut -d' ' -f1)" "$OUT/versions.txt"; then
            echo "Refusing to resume $MATCH_ID: $engine is not the program this match started with."
            exit 1
        fi
    done
    echo "=== resuming $MATCH_ID at $(date '+%Y-%m-%d %H:%M:%S')" | tee -a "$OUT/log.txt"
    "$FASTCHESS" -config file="$STATE" outname="$STATE" >>"$OUT/log.txt" 2>&1
else
    cp "$CONF" "$OUT/match.conf"
    {
        echo "match:        $MATCH_ID"
        echo "started:      $(date '+%Y-%m-%d %H:%M:%S %Z')"
        echo "settings:     $CONF at git commit $(git rev-parse HEAD)"
        echo "engine 1:     $ENGINE1_NAME"
        echo "  program:    ${E1#"$PWD"/}"
        echo "  reports as: $(engine_id "$E1")"
        echo "  sha256:     $(shasum -a 256 "$E1" | cut -d' ' -f1)"
        [ -f "$E1.commit" ] && echo "  built from: git commit $(cat "$E1.commit")"
        echo "engine 2:     $ENGINE2_NAME"
        echo "  program:    ${E2#"$PWD"/}"
        echo "  reports as: $(engine_id "$E2")"
        echo "  sha256:     $(shasum -a 256 "$E2" | cut -d' ' -f1)"
        [ -f "$E2.commit" ] && echo "  built from: git commit $(cat "$E2.commit")"
        echo "referee:      $("$FASTCHESS" --version | head -1)"
        echo "openings:     $BOOK sha256 $(shasum -a 256 "$BOOK" | cut -d' ' -f1)"
        echo "computer:     $(sysctl -n machdep.cpu.brand_string), macOS $(sw_vers -productVersion)"
    } >"$OUT/versions.txt"

    SPRT_ARGS=""
    if [ -n "$SPRT" ]; then
        SPRT_ARGS="-sprt $SPRT"
    fi

    echo "=== starting $MATCH_ID at $(date '+%Y-%m-%d %H:%M:%S')" | tee -a "$OUT/log.txt"
    # shellcheck disable=SC2086  # the OPTIONS variables hold several words on purpose
    "$FASTCHESS" \
        -engine cmd="$E1" name="$ENGINE1_NAME" $ENGINE1_OPTIONS \
        -engine cmd="$E2" name="$ENGINE2_NAME" $ENGINE2_OPTIONS \
        -each tc="$TC" proto=uci \
        -openings file="$PWD/$BOOK" format=pgn order=random \
        -srand "$SEED" \
        -rounds "$ROUNDS" -repeat $SPRT_ARGS \
        -concurrency "$CONCURRENCY" \
        -recover \
        -pgnout file="$PWD/$OUT/games.pgn" notation=san nodes=true timeleft=true \
        -config outname="$STATE" \
        -autosaveinterval 10 \
        -ratinginterval 20 \
        -log file="$PWD/$OUT/fastchess.log" level=warn \
        >>"$OUT/log.txt" 2>&1
fi

python3 scripts/summarize-match.py "$OUT"
touch "$OUT/DONE"
echo "=== finished $MATCH_ID at $(date '+%Y-%m-%d %H:%M:%S')" | tee -a "$OUT/log.txt"
