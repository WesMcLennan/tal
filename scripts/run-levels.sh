#!/bin/bash
# How strong are the weakened levels of the play page? This plays the matches
# that find out, one after another, unattended. The rules are in
# matches/README.md, "The plan for the levels of the play page".
#
#   scripts/run-levels.sh check   plays nothing. Looks whether all that the
#                                 matches need is there and is the right thing.
#   scripts/run-levels.sh         does the same, and then plays.
#
# The program that plays has to be frozen first, once:
#   scripts/build-release.sh level-1 tal-level
#
# It is started by hand, before the evening queue, from the project folder:
#   nohup scripts/run-levels.sh >> results/levels.log 2>&1 &
# Read results/levels.log a minute later. If something is not in order, it says
# so there at once and has not started. While it runs, NOTHING else may run on
# the laptop, which stays on its power cable with the lid open.
#
# Which match comes next depends on the scores. So after every match this script
# asks scripts/levels-report.py, where the rules about scores are. The settings
# of a match are written and saved in git just before it is played. What has been
# played is read from results/. So after an interruption the same command carries
# on where it was. At the end the result is printed into the log.
#
# To stop it after the match that is playing now:
#   touch results/levels.STOP
# To stop it at once, end the referee, which saves the match it is playing:
#   pkill -x fastchess
#
# How it ends (the exit code): 0 when everything is played, or when it was asked
# to stop. 1 when it has a reason not to go on, which is in the log. After 3 (git
# could not save the settings of a match) and 4 (a match was not played to the
# end) the same command can simply be run again.

set -euo pipefail
cd "$(dirname "$0")/.."
source scripts/env.sh
source scripts/play.sh

if [ "$#" -gt 1 ] || [ "${1:-check}" != check ]; then
    echo "usage: scripts/run-levels.sh [check]" >&2
    exit 2
fi

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-levels.sh" "$@"
fi

stop() {
    say "$*"
    exit 1
}
sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
# Is this file in git, and exactly as it is here?
in_git() { git ls-files --error-unmatch "$1" >/dev/null 2>&1 && git diff --quiet HEAD -- "$1"; }

STOP="results/levels.STOP"
stop_if_asked() {
    [ -e "$STOP" ] || return 0
    say "$STOP is there, so this ends here. To carry on, run the same command again."
    exit 0
}

# ---- what plays, fixed by the plan

BUILD="builds/tal-level-1"
NET="nets/tal-r1-a1.talnet" # the network of the play page
NET_SHA="4ea51de0d1c4f9ef76fc315e28a54b46328e01e2ca952d8e111ba7f455b940e0"
BOOK="openings/8moves_v3.pgn"
# A match of the v0.1.0 ladder. Stockfish and the openings have to be the same.
LADDER_REFERENCE="results/v0.1.0-vs-sf19-elo2000-fast"

options_of() { # <level>
    local seed
    case "$1" in Beginner) seed=1 ;; Easy) seed=2 ;; Medium) seed=3 ;; Hard) seed=4 ;; esac
    echo "option.EvalFile=$NET option.Level=$1 option.Seed=$seed"
}

# ---- one at a time

# This is the lock of scripts/run-evening-queue.sh, so the two can never play at
# the same time. How it works is written there. The programs started from here
# do not get it (9>&-).
exec 9>>results/evening-queue.lock
code=0
lockf -s -t 0 9 || code=$?
case "$code" in
    0) ;;
    75) stop "Not starting: the evening queue, or another copy of this script, is running already." ;;
    *) stop "Not starting: cannot find out whether the evening queue is running." ;;
esac
pause() { sleep "$1" 9>&-; } # <seconds>

# ---- is everything there?

if pgrep -x fastchess >/dev/null; then
    stop "Not starting: a match (fastchess) is already running."
fi

# git saves the settings of every match just before it is played. For that it has
# to be on the right branch, and not in the middle of something else.
[ "$(git symbolic-ref --short -q HEAD)" = "main" ] ||
    stop "Not starting: git is not on the branch main here, where the settings of the matches belong."
for unfinished in MERGE_HEAD CHERRY_PICK_HEAD REVERT_HEAD; do
    if git rev-parse -q --verify "$unfinished" >/dev/null; then
        stop "Not starting: git has an unfinished merge, cherry-pick or revert here ($unfinished). Finish it or undo it first."
    fi
done

[ -x "$BUILD" ] && [ -s "$BUILD.commit" ] ||
    stop "Not starting: the frozen program is missing: $BUILD, with $BUILD.commit. To make it: scripts/build-release.sh level-1 tal-level"
BUILD_SHA="$(sha256 "$BUILD")"
[ -f "$NET" ] && [ "$(sha256 "$NET")" = "$NET_SHA" ] ||
    stop "Not starting: $NET is not the network of the play page (sha256 $NET_SHA)."
in_git "$NET" || stop "Not starting: $NET must be in git, unchanged."
# The page may have got another network since the plan was written. Then these
# matches would measure a player that is no longer there.
grep -qF "NETWORK=\"\${1:-$NET}\"" scripts/build-web.sh ||
    stop "Not starting: the play page is no longer built with $NET (see NETWORK in scripts/build-web.sh)."
for file in "$(command -v stockfish || true)" "$BOOK"; do
    [ -f "$file" ] || stop "Not starting: not found: ${file:-the program stockfish}"
    grep -qE "sha256:? +$(sha256 "$file")\$" "$LADDER_REFERENCE/versions.txt" ||
        stop "Not starting: $file is not the one that $LADDER_REFERENCE was played with."
done
[ -x "$FASTCHESS" ] || stop "Not starting: the referee is missing: $FASTCHESS (run scripts/setup-tools.sh)"

# Every level makes one move, and says which network it uses.
for level in Beginner Easy Medium Hard; do
    answer="$(printf '%s\n' uci "setoption name EvalFile value $NET" "setoption name Level value $level" \
        "position startpos" go eval quit | "$BUILD" 2>&1)" || answer="$answer (It ended with an error.)"
    case "$answer" in
        *"bestmove "*"static evaluation (network $NET, checksum "*) ;;
        *) stop "Not starting: $BUILD does not play the level $level with $NET. The last it said was: $(tail -3 <<<"$answer")" ;;
    esac
done

case "$(pmset -g ps)" in
    *"'AC Power'"*) ;;
    *) stop "Not starting: the laptop runs on its battery. Connect the power cable." ;;
esac

# ---- a quiet laptop

# The next four functions are those of scripts/run-evening-queue.sh, where they are
# explained.

LONGEST_WAIT=$((8 * 60 * 60)) # seconds

chain_is_running() { pgrep -f '^([^ ]*/)?bash ([^-].*)?gen-selfplay-chain[.]sh' >/dev/null; }

# All running programs, the busiest first: percent of one processor core, path.
programs() { LC_ALL=C ps -Aro pcpu=,comm=; }

# Names the programs of ours that would take processor time from a match.
our_busy_programs() {
    programs | awk '
        {
            percent = $1
            sub(/^ *[0-9.]+ +/, "")
            path = name = $0
            sub(/.*\//, "", name)
        }
        percent >= 5 && !seen[name] && (path ~ /^[^\/]+\// || path ~ /^(\/private)?\/tmp\// ||
            path ~ /\/target\/(debug|release)\// ||
            name ~ /^(cargo|rustc|clang|ld|[Pp]ython[0-9.]*|node|deno|claude|stockfish|fastchess|tal|tal-.*)$/) {
            seen[name] = 1
            names = names ", " name
        }
        END { print substr(names, 3) }'
}

# For the log, so that a disturbed match can be told from a quiet one later.
state_of_the_laptop() {
    echo "load averages:$(uptime | sed 's/.*load averages*://'); busiest programs: $(programs | awk '
        NR <= 3 {
            percent = $1
            sub(/^ *[0-9.]+ +/, "")
            sub(/.*\//, "")
            printf "%s%s %d%%", (NR > 1 ? ", " : ""), $0, percent
        }')"
}

# Asks the training-data chain to stop, if it is running, and waits until it has.
# It looks for this file after every batch.
wait_for_the_chain() {
    local waited=0
    chain_is_running || return 0
    say "The training-data chain is running: asking it to stop after its current batch."
    touch data/selfplay/STOP
    while chain_is_running; do
        stop_if_asked
        [ "$waited" -lt "$LONGEST_WAIT" ] ||
            stop "The training-data chain did not stop within eight hours. Not starting."
        pause 60
        waited=$((waited + 60))
    done
    say "The training-data chain has stopped. Before it can be started again: rm data/selfplay/STOP"
}

# Returns when nothing of ours is busy. Before the first match that has to hold for
# two minutes, because somebody who compiles again and again makes pauses. Between
# two matches one look is enough, as long as it finds nothing.
quiet_looks_wanted=3
wait_until_quiet() {
    local busy quiet=0 waited=0 next_report=0
    while :; do
        stop_if_asked
        busy="$(our_busy_programs)"
        if [ -z "$busy" ]; then
            quiet=$((quiet + 1))
            [ "$quiet" -lt "$quiet_looks_wanted" ] || break
        else
            quiet=0
            quiet_looks_wanted=3
            [ "$waited" -lt "$LONGEST_WAIT" ] ||
                stop "The laptop has been busy for eight hours, now with: $busy. A match would be worth nothing like this."
            if [ "$waited" -ge "$next_report" ]; then
                say "Waiting for a quiet laptop. Busy now: $busy"
                next_report=$((waited + 1800))
            fi
        fi
        pause 60
        waited=$((waited + 60))
    done
    quiet_looks_wanted=1
}

# ---- one match

# Asks which match the plan wants next. KIND is "pair" (LEVEL against the next
# weaker one, OTHER), "dial" (LEVEL against Stockfish set to OTHER) or "finished".
# If the match is played a second time, WHY says why.
ask_for_the_next_match() {
    local wanted
    wanted="$(python3 -I scripts/levels-report.py --next 2>&1)" || stop "$wanted"
    read -r KIND LEVEL OTHER ID WHY <<<"$wanted"
    case "$KIND" in
        pair | dial | finished) ;;
        *) stop "Cannot make sense of what scripts/levels-report.py says: $wanted" ;;
    esac
}

# Prints the settings of that match, as the plan fixes them.
settings() {
    local about name program options rounds seed
    case "$KIND" in
        pair)
            about="# How far apart are two levels of the play page? 400 games between $LEVEL and
# the next weaker one, $OTHER."
            name="Tal-level-$OTHER" program="$BUILD" options="$(options_of "$OTHER")" rounds=200
            case "$LEVEL" in Hard) seed=401 ;; Medium) seed=402 ;; Easy) seed=403 ;; esac
            ;;
        dial)
            about="# How strong is the level $LEVEL of the play page? 200 games against Stockfish 19
# with its strength dial at $OTHER."
            name="Stockfish19-Elo$OTHER" program="stockfish" rounds=100 seed=20261224
            options="option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=$OTHER"
            ;;
    esac
    [ -z "$WHY" ] || about="$about
# Played a second time, because the first match was disturbed:
# $WHY."
    cat <<CONF
$about
#
# Rules: matches/README.md, "The plan for the levels of the play page".
# Written by scripts/run-levels.sh, and saved to git before the match is played.
# Do not edit afterwards.
# Sha256 of $BUILD: $BUILD_SHA
# Sha256 of $NET: $NET_SHA
MATCH_ID=$ID
ENGINE1_NAME=Tal-level-$LEVEL
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$(options_of "$LEVEL")"
ENGINE2_NAME=$name
ENGINE2_CMD=$program
ENGINE2_OPTIONS="$options"
TC=10+0.1
ROUNDS=$rounds
CONCURRENCY=2
SEED=$seed
BOOK=$BOOK
CONF
}

# Writes the settings of a match and saves them in git, unless that is done
# already.
save_settings() { # <settings file> <what it has to say>
    local conf="$1" wanted="$2" tries=0
    # A match that has begun had its settings in git before its first game. If
    # they are not there now, they were lost later. To save them again would put
    # "saved before the match" on record with a time after it.
    if [ -f "results/$ID/match.conf" ] && ! in_git "$conf"; then
        stop "The match $ID has begun, but its settings, $conf, are missing from git here, or were changed. Put back the file as it was saved before the match. To find it: git log --all -- $conf"
    fi
    if [ ! -f "$conf" ]; then
        echo "$wanted" >"$conf.tmp"
        mv "$conf.tmp" "$conf"
    elif [ "$(cat "$conf")" != "$wanted" ]; then
        stop "$conf is there already and does not say what would be played now. The lines that differ:
$(diff "$conf" - <<<"$wanted" | grep '^[<>]')"
    fi
    # While another git command is at work in this folder, this one can do
    # nothing. So it is tried again, a few times.
    while ! in_git "$conf"; do
        if git add "$conf" &&
            git commit -q -m "Settings for $ID, saved before the match" \
                -m "Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>" -- "$conf"; then
            break
        fi
        tries=$((tries + 1))
        if [ "$tries" -ge 5 ]; then
            say "could not commit $conf"
            exit 3
        fi
        pause 5
    done
}

# ---- all of them

ask_for_the_next_match
if [ "${1:-}" = check ]; then
    say "check: all that the matches need is there. The plan wants next: ${ID:-nothing, everything is played}"
    if chain_is_running; then
        say "check: the training-data chain is running. Before the first match it will be asked to stop."
    fi
    busy="$(our_busy_programs)"
    [ -z "$busy" ] || say "check: the laptop is busy with: $busy. The first match will wait until it is quiet."
    exit 0
fi

rm -f "$STOP" # a request that is still here was meant for an earlier run
[ "$KIND" = finished ] || wait_for_the_chain
last=""
while [ "$KIND" != finished ]; do
    [ "$ID" != "$last" ] || stop "$ID was played, but scripts/levels-report.py wants it again. Needs a look."
    wait_until_quiet
    save_settings "matches/$ID.conf" "$(settings)"
    say "START $ID ($(state_of_the_laptop))"
    play "matches/$ID.conf" 9>&-
    line="$(python3 -I scripts/levels-report.py --match "$ID" 2>&1)" || stop "$line"
    say "END   $ID: $line ($(state_of_the_laptop))"
    last="$ID"
    ask_for_the_next_match
done
say "Everything in the plan is played. For RESULTS.md and for the page:"
python3 -I scripts/levels-report.py
