# Shared by the scripts that play several matches in a row. Use with:
#   source scripts/play.sh
#
# Such a script runs for hours with nobody watching. What it prints is saved in
# a log, and that is all anybody will know about the night. So the log must say
# why a match was not played, and stay short enough to be read.

# One line for the log, with the time in front.
say() { echo "$(date '+%Y-%m-%d %H:%M:%S')  $*"; }

# Plays one match, or carries on with it. If it cannot be played to the end, says
# why and stops the whole script: what comes next depends on its result.
#
# The normal output of run-match.sh is long, and all of it is in results/ anyway,
# so it is thrown away here. Reasons for stopping come as standard error. They
# go into the log, all of them and in full.
play() { # <settings file>
    local reason code=0
    reason="$(scripts/run-match.sh "$1" 2>&1 >/dev/null)" || code=$?
    if [ "$code" -ne 0 ]; then
        say "could not play $1 to the end (exit code $code):"
    fi
    [ -z "$reason" ] || echo "$reason"
    [ "$code" -eq 0 ] || exit 4
}
