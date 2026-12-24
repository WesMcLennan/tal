#!/bin/bash
# Plays one match from a settings file:  scripts/run-match.sh matches/<name>.conf
#
# Honesty guard: the settings file must already be committed to git, unchanged.
# That way the settings are on record before any game is played. The same goes
# for every neural network that plays.
#
# Safe to interrupt. Run the same command again and it carries on from the
# last saved point. Everything goes to results/<MATCH_ID>/:
#
#   games.pgn             every game
#   log.txt               what fastchess printed
#   versions.txt          exact versions of everything involved, and the sizes
#                         of the programs and networks in bytes
#   match.conf            copy of the settings used
#   network-1.talnet      copy of the neural network of engine 1, if it has one,
#   network-2.talnet      and of engine 2. The match is played with these copies.
#   summary.md / .json    the result, written when the match finishes
#   DONE                  marker: the match is complete
#   SPOILED               marker: the match can never have a result. Says why.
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

# Says why there will be no match, and stops. This goes to standard error,
# because the scripts that play several matches in a row throw the normal output
# away, and then nobody would know why they stopped.
refuse() {
    echo "Refusing to run ${MATCH_ID:-$CONF}: $*" >&2
    exit 1
}

if ! git ls-files --error-unmatch "$CONF" >/dev/null 2>&1 || ! git diff --quiet HEAD -- "$CONF"; then
    refuse "its settings must be committed to git first, unchanged."
fi

# Settings every match file must define, and settings it may leave out.
NEEDED="MATCH_ID ENGINE1_NAME ENGINE1_CMD ENGINE2_NAME ENGINE2_CMD TC ROUNDS CONCURRENCY SEED BOOK"
OPTIONAL="ENGINE1_OPTIONS ENGINE2_OPTIONS SPRT"
MATCH_ID="" ENGINE1_NAME="" ENGINE1_CMD="" ENGINE1_OPTIONS=""
ENGINE2_NAME="" ENGINE2_CMD="" ENGINE2_OPTIONS=""
TC="" ROUNDS="" CONCURRENCY="" SEED="" BOOK="" SPRT=""
# A misspelt name would be ignored, and a second line for the same setting would
# replace the first one, both without a word.
seen=" "
for name in $(sed -nE 's/^[[:space:]]*([A-Za-z_][A-Za-z0-9_]*)=.*/\1/p' "$CONF"); do
    case " $NEEDED $OPTIONAL " in *" $name "*) ;; *) refuse "$name is not a setting of a match, but it is in $CONF." ;; esac
    case "$seen" in *" $name "*) refuse "$name is there twice in $CONF." ;; esac
    seen+="$name "
done
source "$CONF"
for name in $NEEDED; do
    [ -n "${!name}" ] || refuse "the setting $name is missing from $CONF."
done
# It becomes part of the paths of the network copies described below, and
# fastchess's engine options cannot hold a path with a space in it.
case "$MATCH_ID" in
    *[[:space:]]*) refuse "a MATCH_ID cannot contain a space." ;;
esac

OUT="results/$MATCH_ID"
STATE="$PWD/$OUT/fastchess-state.json"
mkdir -p "$OUT"

# What is in the results folder must come from these very settings. If they were
# changed after the match had started, its result would now pass for theirs.
if [ -f "$OUT/match.conf" ] && ! cmp -s "$CONF" "$OUT/match.conf"; then
    refuse "$OUT was started with other settings than $CONF has now (compare $OUT/match.conf). For other settings, use another MATCH_ID."
fi
# git keeps a result, but not the marker DONE. Without this, a finished match
# would be played a second time in a fresh copy of the project.
if [ -f "$OUT/summary.json" ] && [ ! -f "$OUT/DONE" ] && [ ! -f "$STATE" ]; then
    refuse "$OUT already holds a result, but no marker that says the match is finished (git does not keep it). If the match was finished on another copy of the project: touch $OUT/DONE"
fi
if [ -f "$OUT/DONE" ]; then
    echo "$MATCH_ID is already finished. See $OUT/summary.md"
    exit 0
fi
if [ -f "$OUT/SPOILED" ]; then
    refuse "$(cat "$OUT/SPOILED")"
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
    [ -x "$engine" ] || refuse "engine program not found: '$engine'"
done
[ -f "$BOOK" ] || refuse "opening file not found: $BOOK (run scripts/setup-tools.sh)"

sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }

# How many bytes a file has. A program can be a link to the real file, as
# Homebrew's stockfish is. Then the real file is what counts. (`wc` puts spaces
# in front of the number.)
bytes_of() { wc -c <"$1" | tr -d ' '; }

# --- Engine options
#
# A match must never quietly run with other settings than the ones on record.

# Stops unless each word in a list of engine options is of a kind that makes
# sense. The list is split into words in the same way as for fastchess below.
check_words() { # <engine options>
    local word name seen=" "
    for word in $1; do
        name="${word%%=*}"
        case "$word" in
            option.?*=*) ;; # an option of the engine
            args=* | depth=* | dir=* | nodes=* | plies=* | restart=*) ;; # for fastchess itself
            st=* | tc=* | timemargin=*) # fastchess overwrites these with TC
                refuse "'$name' in the options of one engine has no effect. TC sets the time for both."
                ;;
            *=*) refuse "'$name' does not belong in the engine options. An option of the engine is written option.<name>=<value>." ;;
            *) refuse "'$word' in the engine options has no '='. Options are separated by spaces, so neither a name nor a path can contain a space." ;;
        esac
        case "$seen" in *" $name "*) refuse "$name is there twice in the options of one engine." ;; esac
        seen+="$name "
    done
}

# Stops unless the engine has every option it is given and allows the value.
#
# fastchess compares the options with the list an engine prints after `uci`. If
# one is not on it (capitals count), or its value is not allowed, fastchess
# leaves it out, puts a warning in its log and plays on. A match that was meant
# to test a setting would then be played without it.
check_options() { # <engine program> <engine options>
    local program="${1#"$PWD"/}" listed word name value about min max
    listed="$(printf 'uci\nquit\n' | "$1" 2>/dev/null || true)"
    for word in $2; do
        case "$word" in option.*) ;; *) continue ;; esac
        name="${word%%=*}" value="${word#*=}"
        name="${name#option.}"
        # What the engine says about it: "spin default 16 min 1 max 1024".
        about="$(awk -v start="option name $name type " \
            'index($0, start) == 1 { print substr($0, length(start) + 1); exit }' <<<"$listed")"
        case "$about" in
            string*) ;; # any text will do
            check*)
                [ "$value" = true ] || [ "$value" = false ] ||
                    refuse "$program wants 'true' or 'false' for $name, not '$value'."
                ;;
            spin*)
                min="${about##* min }" max="${about##* max }"
                min="${min%% *}" max="${max%% *}"
                [[ "$value" =~ ^-?[0-9]+$ ]] && [ "$value" -ge "$min" ] && [ "$value" -le "$max" ] ||
                    refuse "$program wants a whole number from $min to $max for $name, not '$value'."
                ;;
            combo*)
                [[ "$about " == *" var $value "* ]] || refuse "$program does not allow '$value' for $name."
                ;;
            button*)
                [ "$value" = true ] || refuse "$name of $program is a button. To press it, write option.$name=true."
                ;;
            *) refuse "$program has no option called '$name'." ;;
        esac
    done
}

# --- Neural networks
#
# A match must never quietly run with the wrong evaluation either, and that is
# easier to get wrong: fastchess has the engines read their networks again before
# every game. If that were the file in nets/, anything that changed it during the
# match (training again, going to another version in git) would change the player
# half way through. If the file were gone, the engine would lose all the games
# that are left within seconds.
#
# So every match is played with its own copies, which nobody has a reason to
# touch. What they were is written in versions.txt, with a fingerprint (sha256:
# any change to the file changes it). Should a copy differ from that later on,
# nobody can tell any more which games were played with what. Then the match is
# spoiled: it never gets a result, not even if the copy is put right again.

# Prints the path of the network in a list of engine options, or nothing if
# there is none.
network_in() { # <engine options>
    local word path="" folder=""
    for word in $1; do
        case "$word" in
            option.EvalFile= | "option.EvalFile=<empty>")
                refuse "option.EvalFile has no value. Leave it out to play with the hand-typed evaluation."
                ;;
            option.EvalFile=*) path="${word#*=}" ;;
            dir=*) folder="$word" ;;
        esac
    done
    [ -n "$path" ] || return 0
    [ -z "$folder" ] || refuse "with $folder the engine would look for its network in another folder."
    case "$path" in
        /*) refuse "the path of a network must be relative to the project folder: $path" ;;
    esac
    [ -f "$path" ] || refuse "there is no network file $path in the project folder."
    echo "$path"
}

own_copy() { echo "$OUT/network-$1.talnet"; } # <engine number>

# Makes the match's own copy of a network. What plays must be in git, byte for
# byte, because a result is worth nothing if nobody can find out what was playing.
make_own_copy() { # <engine number> <path of its network, or nothing>
    local copy
    copy="$(own_copy "$1")"
    rm -f "$copy"
    [ -n "$2" ] || return 0
    cp "$2" "$copy"
    git cat-file blob "HEAD:./$2" 2>/dev/null | cmp -s - "$copy" ||
        refuse "the network $2 must be committed to git first, unchanged."
    chmod a-w "$copy"
}

# Prints a list of engine options for fastchess: the same words, but with the
# path of the match's own copy instead of the path in the settings.
with_own_copy() { # <engine number> <engine options>
    local word
    for word in $2; do
        case "$word" in option.EvalFile=*) word="option.EvalFile=$(own_copy "$1")" ;; esac
        printf '%s ' "$word"
    done
}

# Starts the engine once in the way the match will: from the same folder, with
# the same options, then a new game and a search with a clock. After all that, it
# has to say that it is using the network. (`eval` is a command of Tal's that is
# not part of UCI.) This finds a damaged file. It would also find a Tal that takes
# the network and then forgets it, or one that lists the option and ignores it.
#
# If the engine has a warning about the network, it is kept in WARNING1 or
# WARNING2, for versions.txt.
WARNING1="" WARNING2=""
check_network_is_used() { # <engine number> <engine program> <path of its network, or nothing> <options with the copy>
    [ -n "$3" ] || return 0
    local copy commands word answer
    copy="$(own_copy "$1")"
    commands=$'uci\n'
    for word in $4; do
        case "$word" in option.*)
            word="${word#option.}"
            commands+="setoption name ${word%%=*} value ${word#*=}"$'\n'
            ;;
        esac
    done
    commands+=$'ucinewgame\nisready\nposition startpos\ngo wtime 1000 btime 1000 winc 10 binc 10\neval\nquit\n'
    answer="$(printf '%s' "$commands" | "$2" 2>&1 || true)"
    grep -qF "static evaluation (network $copy, checksum " <<<"$answer" ||
        refuse "${2#"$PWD"/} does not use the network $3. The last thing it said was: $(tail -3 <<<"$answer")"
    printf -v "WARNING$1" '%s' "$(sed -n 's/^info string WARNING: //p' <<<"$answer")"
}

# The line about a network in versions.txt. Nothing if there is no network.
network_line() { # <engine number> <path of its network, or nothing> <file to take the fingerprint of>
    [ -n "$2" ] || return 0
    echo "  network $1:  $2 sha256 $(sha256 "$3")"
}

# Of the lines about networks (from versions.txt, for example), prints the part
# that counts: up to the end of the fingerprint. Whatever follows it, such as
# the size of the file, is for people.
up_to_fingerprint() { sed -nE 's/^(  network [12]: .* sha256 [0-9a-f]{64}).*/\1/p'; }

# Stops unless the settings still name the networks in versions.txt: the same
# paths for the same engines, and the same bytes in the files. If they do not,
# nothing has gone wrong yet, so this refusal is not for ever.
check_same_networks() {
    local recorded now
    recorded="$(up_to_fingerprint <"$OUT/versions.txt")"
    now="$({ network_line 1 "$NETWORK1" "$NETWORK1" && network_line 2 "$NETWORK2" "$NETWORK2"; } | up_to_fingerprint)"
    [ "$now" = "$recorded" ] || refuse "the networks are not the ones it started with. Put them back to resume it.
When the match started:
${recorded:-  no network}
Now:
${now:-  no network}"
}

spoil() { # <why>
    {
        echo "This match is spoiled. $1"
        echo "Noticed on $(date '+%Y-%m-%d %H:%M:%S'). It can never have a result."
        echo "To play it again, commit settings with another MATCH_ID."
    } >"$OUT/SPOILED"
    echo "$MATCH_ID: $(cat "$OUT/SPOILED")" >&2
    exit 1
}

# Spoils the match unless its own copies are still what versions.txt says.
check_own_copies() {
    local number recorded copy
    for number in 1 2; do
        grep -q "^  network $number: " "$OUT/versions.txt" || continue
        recorded="$(grep "^  network $number: " "$OUT/versions.txt" | up_to_fingerprint)"
        copy="$(own_copy "$number")"
        [ -f "$copy" ] || spoil "$copy is gone, so some games may have been played without it."
        [ -n "$recorded" ] && [ "$(sha256 "$copy")" = "${recorded##* }" ] ||
            spoil "$copy is not the network the match started with, so some games may have been played with another one."
    done
}

# For when fastchess ends before the match does, for example because somebody
# interrupted it. Ends this script with the same exit code.
not_over() { # <exit code of fastchess>
    echo "$MATCH_ID is not over: fastchess, the referee, stopped with exit code $1." >&2
    echo "What it said is in $OUT/log.txt. Run the same command again to carry on." >&2
    exit "$1"
}

check_words "$ENGINE1_OPTIONS"
check_words "$ENGINE2_OPTIONS"
NETWORK1="$(network_in "$ENGINE1_OPTIONS")"
NETWORK2="$(network_in "$ENGINE2_OPTIONS")"

# One match at a time: two at once would share the processor and spoil both.
if pgrep -x fastchess >/dev/null; then
    refuse "another match (fastchess) is already running."
fi
# The script that makes training data pauses for a match, but only between two of
# its batches, and one batch takes minutes. (The pattern finds the script itself,
# not a shell whose command only mentions it.)
if pgrep -f '^([^ ]*/)?bash ([^-].*)?gen-selfplay-chain[.]sh' >/dev/null; then
    refuse "training data is being made (scripts/gen-selfplay-chain.sh), which slows both engines down. Stop that first: touch data/selfplay/STOP, then wait until it has ended."
fi

engine_id() { printf 'uci\nquit\n' | "$1" 2>/dev/null | grep '^id name' | head -1; }

if [ -f "$STATE" ]; then
    # The engines must be exactly the ones the match started with.
    for engine in "$E1" "$E2"; do
        grep -q "sha256: *$(sha256 "$engine")" "$OUT/versions.txt" ||
            refuse "$engine is not the program this match started with."
    done
    check_own_copies
    check_same_networks
    echo "=== resuming $MATCH_ID at $(date '+%Y-%m-%d %H:%M:%S')" | tee -a "$OUT/log.txt"
    "$FASTCHESS" -config file="$STATE" outname="$STATE" >>"$OUT/log.txt" 2>&1 || not_over $?
else
    check_options "$E1" "$ENGINE1_OPTIONS"
    check_options "$E2" "$ENGINE2_OPTIONS"
    # If the match is refused from here on, it leaves no copies behind.
    trap 'rm -f "$(own_copy 1)" "$(own_copy 2)"' EXIT
    make_own_copy 1 "$NETWORK1"
    make_own_copy 2 "$NETWORK2"
    PLAYED1="$(with_own_copy 1 "$ENGINE1_OPTIONS")"
    PLAYED2="$(with_own_copy 2 "$ENGINE2_OPTIONS")"
    check_network_is_used 1 "$E1" "$NETWORK1" "$PLAYED1"
    check_network_is_used 2 "$E2" "$NETWORK2" "$PLAYED2"
    trap - EXIT

    cp "$CONF" "$OUT/match.conf"
    {
        echo "match:        $MATCH_ID"
        echo "started:      $(date '+%Y-%m-%d %H:%M:%S %Z')"
        echo "settings:     $CONF at git commit $(git rev-parse HEAD)"
        echo "engine 1:     $ENGINE1_NAME"
        echo "  program:    ${E1#"$PWD"/}"
        echo "  reports as: $(engine_id "$E1")"
        echo "  sha256:     $(sha256 "$E1")"
        echo "  size:       $(bytes_of "$E1") bytes"
        network_line 1 "$NETWORK1" "$(own_copy 1)"
        [ -z "$NETWORK1" ] || echo "  net 1 size: $(bytes_of "$(own_copy 1)") bytes"
        [ -z "$WARNING1" ] || echo "  warning:    $WARNING1"
        [ -f "$E1.commit" ] && echo "  built from: git commit $(cat "$E1.commit")"
        echo "engine 2:     $ENGINE2_NAME"
        echo "  program:    ${E2#"$PWD"/}"
        echo "  reports as: $(engine_id "$E2")"
        echo "  sha256:     $(sha256 "$E2")"
        echo "  size:       $(bytes_of "$E2") bytes"
        network_line 2 "$NETWORK2" "$(own_copy 2)"
        [ -z "$NETWORK2" ] || echo "  net 2 size: $(bytes_of "$(own_copy 2)") bytes"
        [ -z "$WARNING2" ] || echo "  warning:    $WARNING2"
        [ -f "$E2.commit" ] && echo "  built from: git commit $(cat "$E2.commit")"
        echo "referee:      $("$FASTCHESS" --version | head -1)"
        echo "openings:     $BOOK sha256 $(sha256 "$BOOK")"
        echo "computer:     $(sysctl -n machdep.cpu.brand_string), macOS $(sw_vers -productVersion)"
    } >"$OUT/versions.txt"

    SPRT_ARGS=""
    if [ -n "$SPRT" ]; then
        SPRT_ARGS="-sprt $SPRT"
    fi

    echo "=== starting $MATCH_ID at $(date '+%Y-%m-%d %H:%M:%S')" | tee -a "$OUT/log.txt"
    # shellcheck disable=SC2086  # the PLAYED variables hold several words on purpose
    "$FASTCHESS" \
        -engine cmd="$E1" name="$ENGINE1_NAME" $PLAYED1 \
        -engine cmd="$E2" name="$ENGINE2_NAME" $PLAYED2 \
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
        >>"$OUT/log.txt" 2>&1 || not_over $?
fi

check_own_copies
python3 scripts/summarize-match.py "$OUT"
touch "$OUT/DONE"
echo "=== finished $MATCH_ID at $(date '+%Y-%m-%d %H:%M:%S')" | tee -a "$OUT/log.txt"
