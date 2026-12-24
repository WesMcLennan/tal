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
#
# An engine plays with a neural network if its options contain
# option.EvalFile=<path>. The path is relative to the project folder and cannot
# contain a space, because the options are separated by spaces.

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

# --- Neural networks
#
# A match must never quietly run with the wrong evaluation. So the network file
# is checked before the first game and written down in versions.txt with its
# fingerprint (sha256: any change to the file changes it). It is checked again
# when the match is resumed, and once more when the last game is over: fastchess
# has the engine read the file anew before every game, so a file replaced in the
# middle of a match would change the player half way.

refuse() {
    echo "Refusing to run $MATCH_ID: $*" >&2
    exit 1
}

# Prints the path of the network in a list of engine options, or nothing if
# there is none. The list is split into words the same way as for fastchess
# below.
network_in() {
    local word name path="" found=""
    for word in $1; do
        name="${word%%=*}"
        case "$(printf '%s' "$name" | tr '[:upper:]' '[:lower:]')" in
            *eval*) ;;
            *) continue ;;
        esac
        # fastchess leaves out an option that the engine does not list under
        # exactly this name, capitals included. It only puts a warning in its
        # log and plays on, with the wrong evaluation.
        [ "$name" = option.EvalFile ] || refuse "'$name' is not how to choose a network. Write option.EvalFile=<path>."
        [ -z "$found" ] || refuse "option.EvalFile is there twice."
        found=yes
        path="${word#*=}"
    done
    [ -n "$found" ] || return 0
    for word in $1; do
        case "$word" in
            dir=*) refuse "with $word the engine would look for its network in another folder." ;;
            *=*) ;;
            *) refuse "'$word' in the engine options has no '='. Options are separated by spaces, so the path of a network cannot contain a space. Rename the file or its folder." ;;
        esac
    done
    case "$path" in
        "" | "<empty>") refuse "option.EvalFile has no value. Leave it out to play with the hand-typed evaluation." ;;
        /*) refuse "the path of a network must be relative to the project folder: $path" ;;
    esac
    [ -f "$path" ] || refuse "there is no network file $path in the project folder."
    echo "$path"
}
NETWORK1="$(network_in "$ENGINE1_OPTIONS")"
NETWORK2="$(network_in "$ENGINE2_OPTIONS")"

# Lets the engine load its network once, from the same folder and with the same
# path as in the match. This also catches an older Tal that has never heard of
# EvalFile: it would say nothing and play with the hand-typed evaluation.
check_engine_loads() { # <engine program> <path of its network, or nothing>
    [ -n "$2" ] || return 0
    local answer
    answer="$(printf 'setoption name EvalFile value %s\nquit\n' "$2" | "$1" 2>&1 || true)"
    if ! grep -qF "info string evaluation: network $2, checksum " <<<"$answer"; then
        refuse "${1#"$PWD"/} did not confirm that it loaded $2. It said: ${answer:-nothing}"
    fi
}

# The line about a network in versions.txt. Nothing if there is no network.
network_line() { # <engine number> <path of its network, or nothing>
    [ -n "$2" ] || return 0
    echo "  network $1:  $2 sha256 $(shasum -a 256 "$2" | cut -d' ' -f1)"
}

# Stops unless the networks are the ones in versions.txt: the same paths for
# the same engines, and the same bytes in the files.
check_networks() { # <what to say if they are not>
    local recorded now
    recorded="$(grep '^  network [12]: ' "$OUT/versions.txt" || true)"
    now="$(network_line 1 "$NETWORK1" && network_line 2 "$NETWORK2")"
    if [ "$now" != "$recorded" ]; then
        printf '%s\nWhen the match started:\n%s\nNow:\n%s\n' "$1" "${recorded:-  no network}" "${now:-  no network}" >&2
        exit 1
    fi
}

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
    check_networks "Refusing to resume $MATCH_ID: the networks are not the ones this match started with."
    echo "=== resuming $MATCH_ID at $(date '+%Y-%m-%d %H:%M:%S')" | tee -a "$OUT/log.txt"
    "$FASTCHESS" -config file="$STATE" outname="$STATE" >>"$OUT/log.txt" 2>&1
else
    check_engine_loads "$E1" "$NETWORK1"
    check_engine_loads "$E2" "$NETWORK2"
    cp "$CONF" "$OUT/match.conf"
    {
        echo "match:        $MATCH_ID"
        echo "started:      $(date '+%Y-%m-%d %H:%M:%S %Z')"
        echo "settings:     $CONF at git commit $(git rev-parse HEAD)"
        echo "engine 1:     $ENGINE1_NAME"
        echo "  program:    ${E1#"$PWD"/}"
        echo "  reports as: $(engine_id "$E1")"
        echo "  sha256:     $(shasum -a 256 "$E1" | cut -d' ' -f1)"
        network_line 1 "$NETWORK1"
        [ -f "$E1.commit" ] && echo "  built from: git commit $(cat "$E1.commit")"
        echo "engine 2:     $ENGINE2_NAME"
        echo "  program:    ${E2#"$PWD"/}"
        echo "  reports as: $(engine_id "$E2")"
        echo "  sha256:     $(shasum -a 256 "$E2" | cut -d' ' -f1)"
        network_line 2 "$NETWORK2"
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

check_networks "Not writing a result for $MATCH_ID: a network changed while the match was being played."
python3 scripts/summarize-match.py "$OUT"
touch "$OUT/DONE"
echo "=== finished $MATCH_ID at $(date '+%Y-%m-%d %H:%M:%S')" | tee -a "$OUT/log.txt"
