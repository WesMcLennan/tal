#!/bin/bash
# The match queue written on 24 December 2026: everything that is planned and
# waiting, one match after another, unattended.
#
# Start it like this, from the project folder:
#   nohup scripts/run-evening-queue.sh >> results/evening-queue.log 2>&1 &
# and read results/evening-queue.log a minute later. If something is not in
# order, it says so there at once and has not started. Then leave the laptop
# alone, on its power cable and with the lid open: a closed lid puts it to
# sleep, and no script can prevent that.
#
# Order of play (matches/README.md, the end of "The plan for Phase 2, round 2"):
#   1. the join: null-move pruning and late-move reductions with the network
#   2. the candidate's ladder against Stockfish 19, from 2200 upwards
#   3. the pair at 2200: the network alone, in the ladder's match at 2200
#   4. network attempt 2 against the kept network, if there is a new network
#      (scripts/run-net-round2.sh)
#   5. step 3, reverse futility pruning
#   6. step 5, static exchange evaluation
#   7. the slow match that the v0.1.0 plan still owes (scripts/run-ladder.sh)
#   8. step 4, aspiration windows
# and then, by "The plan for the v0.3 search steps" (scripts/run-v03-steps.sh):
#   9. v0.3 step 1, skipping hopeless moves
#  10. v0.3 step 2, the better history table
#  11. v0.3 step 3, better use of the clock
#  12. the ladder of the next candidate, if at least one of these three passed
# The last four need a new frozen program. If it is not there when the queue gets
# to them, they are left out, and the log says so.
#
# The order is not a match setting. Every match's settings are committed
# before its first game by the scripts called here, and every match uses its
# own frozen builds, its own seed and the same test openings.
#
# While this runs, NOTHING else may run on the laptop. If the
# training-data chain is running, this script asks it to stop and waits until
# it has. Before every part it also waits until no compiler, engine, agent or
# other program of ours is at work.
#
# A part that is cut short is tried again, up to three times in all. A part
# that stops for good is written to the log, and the later parts still run if
# they do not need it.
#
# To stop the queue after the part that is playing now:
#   touch results/evening-queue.STOP
# (If a v0.3 step has to be played once more, that replay is not begun any more.)
# To stop it at once, do that first and then end the referee, which saves the
# match it is playing:
#   touch results/evening-queue.STOP; pkill -x fastchess
# (To end only the referee is not enough: the queue takes that for a fault and
# plays on.) Start the queue again and it carries on where it was.
#
# How it ends (the exit code): 0 when it got to the end of the list or was asked
# to stop, 1 when it did not start or gave up. The last line of the log says how
# many parts finished.

set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
source scripts/env.sh

# Keep the Mac awake for as long as this script runs.
if [ -z "${TAL_AWAKE:-}" ] && command -v caffeinate >/dev/null; then
    TAL_AWAKE=1 exec caffeinate -i "$PWD/scripts/run-evening-queue.sh" "$@"
fi

STOP="results/evening-queue.STOP"
finished=0
stopped=0
stopped_names=""

say() { echo "$(date '+%Y-%m-%d %H:%M:%S')  evening queue: $*"; }
refuse() {
    say "refusing to start: $*"
    exit 1
}
tally() { echo "Parts finished: $finished. Parts that stopped: $stopped${stopped_names:+ (${stopped_names#; })}."; }
stop_if_asked() {
    [ -e "$STOP" ] || return 0
    say "$STOP is there, so the queue ends here. $(tally) To carry on, start the queue again."
    exit 0
}

# ---- one copy at a time

# lockf puts a lock on the open file number 9. The lock lasts for as long as the
# file is open, so it is gone as soon as this script is, however it ends. The
# programs started from here do not get the file (9>&-): one of them may be left
# over when this script is killed, and must not keep the lock.
exec 9>>results/evening-queue.lock
lockf -s -t 0 9
case $? in
    0) ;;
    75) refuse "another copy of this queue is running already." ;;
    *) refuse "cannot find out whether another copy of this queue is running." ;;
esac
pause() { sleep "$1" 9>&-; } # <seconds>

# A request to stop that is still here was meant for an earlier run.
rm -f "$STOP"

# ---- is everything there that the night needs?

# All of this is looked at now, while somebody is still here to put it right,
# and before the training-data chain is asked to stop.

if pgrep -x fastchess >/dev/null; then
    refuse "a match (fastchess) is already running."
fi

# The settings of every match are saved in git just before it is played. So git
# must be on the right branch, and not in the middle of something that keeps it
# from saving one file.
[ "$(git symbolic-ref --short -q HEAD)" = "main" ] ||
    refuse "git is not on the branch main here, where the settings of the matches belong."
for unfinished in MERGE_HEAD CHERRY_PICK_HEAD REVERT_HEAD; do
    if git rev-parse -q --verify "$unfinished" >/dev/null; then
        refuse "git has an unfinished merge, cherry-pick or revert here ($unfinished). Finish it or undo it first."
    fi
done
# While a git command changes something, it keeps this file for a moment. If the
# file stays, a git command was cut off, and no other can save anything.
git_lock="$(git rev-parse --git-path index.lock)"
for try in 1 2 3; do
    [ -e "$git_lock" ] || break
    pause 5
done
[ ! -e "$git_lock" ] ||
    refuse "git cannot save anything while $git_lock is there. If no other git command is at work here, one was cut off and left it: remove the file."

scripts/run-v02-net.sh check 9>&- || refuse "the line above says why."
scripts/run-net-round2.sh 2 check 9>&- || refuse "the line above says why."

# The slow match is the only one that these two scripts know nothing about.
SLOW_SETTINGS="matches/slow-sf2000.conf"
SLOW_BUILD="builds/tal-v0.1.0"
git ls-files --error-unmatch "$SLOW_SETTINGS" >/dev/null 2>&1 && git diff --quiet HEAD -- "$SLOW_SETTINGS" ||
    refuse "the settings of the slow match, $SLOW_SETTINGS, must be in git, unchanged."
[ -x "$SLOW_BUILD" ] || refuse "the program of the slow match is missing: $SLOW_BUILD"
sum="$(shasum -a 256 "$SLOW_BUILD" | cut -d' ' -f1)"
[ "${#sum}" -eq 64 ] && grep -qE "^  sha256: +$sum" results/v0.1.0-vs-sf19-elo2000-fast/versions.txt ||
    refuse "$SLOW_BUILD is not the program that played the v0.1.0 ladder."

free_kb="$(df -Pk . | awk 'NR == 2 { print $4 }')"
[ "${free_kb:-0}" -ge 5000000 ] || refuse "less than 5 GB of the disk is free."
case "$(pmset -g ps)" in
    *"'AC Power'"*) ;;
    *) refuse "the laptop runs on its battery, which does not last for a night. Connect the power cable." ;;
esac

# The v0.3 steps come last, and nothing else on the list needs them. So nothing that
# is missing for them keeps the queue from starting. It is only said here.
scripts/run-v03-steps.sh quick-check 9>&- ||
    say "the v0.3 steps at the end of the list cannot be played like this: the lines above say what is missing for them. Everything before them is played all the same. Do not put it right while a match is being played: building a program slows both engines down. Stop the queue first: touch $STOP"

# ---- a quiet laptop

# To wait longer costs nothing, and to give up costs the night. So this gives up
# only when the night is over.
LONGEST_WAIT=$((8 * 60 * 60)) # seconds

# The training-data chain slows both engines down, and scripts/run-match.sh
# refuses to play while it runs. Its own way of stopping is the STOP file: it
# finishes the batch it is making and then ends. (The pattern is the one in
# scripts/run-match.sh. It finds the chain itself, not a program that only has
# the name of the script somewhere in its command.)
chain_is_running() { pgrep -f '^([^ ]*/)?bash ([^-].*)?gen-selfplay-chain[.]sh' >/dev/null; }

if chain_is_running; then
    say "the training-data chain is running: asking it to stop after its current batch"
    touch data/selfplay/STOP
    waited=0
    while chain_is_running; do
        stop_if_asked
        if [ "$waited" -ge "$LONGEST_WAIT" ]; then
            say "the training-data chain did not stop within eight hours. Not starting."
            exit 1
        fi
        pause 60
        waited=$((waited + 60))
    done
    say "the training-data chain has stopped. Before it can be started again: rm data/selfplay/STOP"
fi

# All running programs, the busiest first: percent of one processor core, path.
programs() { LC_ALL=C ps -Aro pcpu=,comm=; }

# Names the programs that would take processor time from a match: compilers,
# engines, the referee of another match, Python, JavaScript, Claude while its
# agents work, and everything that was started from a temporary folder or by a
# path like target/release/tal or ./tal. Those are ours. The programs of macOS
# and the apps are not in the list, because one of them is always busy.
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

# Returns when nothing of ours has been busy for two minutes: somebody who
# compiles again and again makes pauses.
wait_until_quiet() {
    local busy quiet=0 waited=0 next_report=0
    while :; do
        stop_if_asked
        busy="$(our_busy_programs)"
        if [ -z "$busy" ]; then
            quiet=$((quiet + 1))
            [ "$quiet" -lt 3 ] || return 0
        else
            quiet=0
            if [ "$waited" -ge "$LONGEST_WAIT" ]; then
                say "the laptop has been busy for eight hours, now with: $busy. A match would be worth nothing like this, so the queue ends here. $(tally)"
                exit 1
            fi
            if [ "$waited" -ge "$next_report" ]; then
                say "waiting for a quiet laptop. Busy now: $busy"
                next_report=$((waited + 1800))
            fi
        fi
        pause 60
        waited=$((waited + 60))
    done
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

# ---- the parts

# part <name> <command...>: runs one part and logs how it ended. A part that
# stops does not stop the queue. In the scripts that play matches, exit codes 1
# and 2 mean that there is a reason not to go on, and asking again would not
# change that. Any other code but 0 may come from a fault that passes: the
# referee ended early, or git was busy. So the same command is run again, twice
# at most, and carries on where the part was.
part() {
    local name="$1" delay code
    shift
    for delay in 60 600 0; do
        wait_until_quiet
        say "START $name ($(state_of_the_laptop))"
        "$@" 9>&-
        code=$?
        if [ "$code" -eq 0 ]; then
            say "END   $name: finished ($(state_of_the_laptop))"
            finished=$((finished + 1))
            return 0
        fi
        if [ "$code" -le 2 ] || [ "$delay" -eq 0 ]; then
            break
        fi
        stop_if_asked
        say "$name was cut short with exit code $code (see the lines above). Trying again in $delay seconds."
        pause "$delay"
    done
    say "END   $name: STOPPED with exit code $code (see the lines above)"
    stopped=$((stopped + 1))
    stopped_names="$stopped_names; $name"
}

# Says why the v0.3 steps cannot begin: their frozen program is not there yet, or its
# fingerprint has not been filled in. Says nothing if both are there.
no_v03_program() {
    (
        source scripts/net-common.sh
        if [ -z "$V03_BUILD_SHA" ]; then
            echo "the fingerprint of $V03_BUILD is not filled in (V03_BUILD_SHA in scripts/net-common.sh)"
        elif [ ! -x "$V03_BUILD" ]; then
            echo "$V03_BUILD is not there"
        fi
    )
}

say "started"

part "the join" scripts/run-v02-net.sh join
part "the candidate's ladder" scripts/run-v02-net.sh ladder
part "the pair at 2200" scripts/run-v02-net.sh pair
part "network attempt 2" scripts/run-net-round2.sh 2
part "step 3, reverse futility pruning" scripts/run-v02-net.sh rfp
part "step 5, static exchange evaluation" scripts/run-v02-net.sh see
part "the slow ladder match of v0.1.0" scripts/run-ladder.sh
part "step 4, aspiration windows" scripts/run-v02-net.sh aspiration

missing="$(no_v03_program)"
if [ -z "$missing" ]; then
    part "v0.3 step 1, skipping hopeless moves" scripts/run-v03-steps.sh hopeless
    part "v0.3 step 2, the better history table" scripts/run-v03-steps.sh history
    part "v0.3 step 3, better use of the clock" scripts/run-v03-steps.sh clock
    part "the next candidate's ladder" scripts/run-v03-steps.sh ladder
else
    say "LEFT OUT: the three v0.3 steps and the next candidate's ladder, because $missing. When that is put right, start the queue again, or run: scripts/run-v03-steps.sh hopeless history clock ladder"
fi

say "complete. $(tally)"
