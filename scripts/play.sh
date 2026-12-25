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

# One network, one attempt: stops the script if this network has already played in
# any other match. The settings files are searched too. They are in git, so they
# still know about a match whose results folder is gone.
#
# A network can be stored in two files, a big and a small one. Their fingerprints
# (sha256) are different, but Tal plays the same moves with either. So this looks
# for both. Which files belong together is in nets/README.md, in the table with
# the columns: network, file (big or small), bytes, checksum, sha256, bench. A
# network without both of its files there does not play, because nobody could tell
# whether it is a new one. If a network can be stored in one way only, its row has
# to say so, with the words "the only form".
stop_if_it_has_played() { # <attempt number> <network file> <its sha256>
    local files same other
    # All files with the same name as this one in that table: sha256, then the
    # words in the column "file".
    files="$(awk -F ' *[|] *' -v this="$3" '
        $3 ~ /^(big|small)/ && length($6) == 64 { files[$2] = files[$2] $6 " " $3 "\n" }
        END { for (name in files) if (index(files[name], this)) printf "%s", files[name] }
    ' nets/README.md)"
    same="$(cut -d ' ' -f 1 <<<"$files" | sort -u)"
    if [ "$(wc -l <<<"$same")" -lt 2 ] && ! grep -q "the only form" <<<"$files"; then
        say "Refusing to run: nets/README.md does not list both files of $2 (sha256 $3), the big one and the small one. They are the same network, so nobody can tell whether it has already played as the other file. \"tal-train shrink\" makes the small file and prints the sha256 of both. (If there is no other form of this network, its row has to say \"the only form\".)"
        exit 1
    fi
    for other in results/*/versions.txt matches/*.conf; do
        [ -f "$other" ] || continue
        case "$other" in "results/net-a$1-"* | "matches/net-a$1-"*) continue ;; esac
        # grep looks for each line of $same.
        if grep -qF "$same" "$other"; then
            say "Refusing to run: this network already played, see $other. The same network is never tested twice."
            exit 1
        fi
    done
}
