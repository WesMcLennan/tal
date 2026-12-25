# Shared by the three scripts that play matches with the kept network:
#
#   scripts/run-v02-net.sh     the join, the candidate's ladder, the pair at
#                              2200 and the three search steps
#   scripts/run-net-round2.sh  a new network against the kept one
#   scripts/run-v03-steps.sh   the three v0.3 search steps and the ladder of the
#                              next candidate
#
# Use with:
#   source scripts/play.sh
#   source scripts/net-common.sh
#
# They all read the same results: how the join ended, how far the candidate's
# ladder went, whether a match against Stockfish was disturbed. They must never
# read them in different ways. So each of these rules is written once, here.
# The rules themselves are in matches/README.md.

stop() {
    say "$*"
    exit 1
}
field() { python3 -I -c "import json,sys; v=json.load(open(sys.argv[1])); print(eval(sys.argv[2]))" "$1" "$2"; }
sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
# Is this file in git, and exactly as it is here?
in_git() { git ls-files --error-unmatch "$1" >/dev/null 2>&1 && git diff --quiet HEAD -- "$1"; }

# ---- what plays, fixed by the plans

# The frozen program that plays every match of both plans.
BUILD="builds/tal-p2r1"
BUILD_SHA="75eb144b2c9bccf0035f0477229b4a6c89d7a95577d7917185a6221d3d6de372"
# The network of attempt 1. It is on Tal's side in the join, the steps, the
# candidate's ladder and the pair, whether or not a newer one is kept by then.
NET="nets/tal-r1-a1.talnet"
NET_SHA="4ea51de0d1c4f9ef76fc315e28a54b46328e01e2ca952d8e111ba7f455b940e0"

ALL_SWITCHES="UseNullMove UseLateMoveReductions UseReverseFutility UseAspiration UseSee"
JOIN_ID="v0.2-net-join"
JOIN_SWITCHES="UseNullMove UseLateMoveReductions"
# The two versions of Tal that play the join. They keep these names in the
# candidate's ladder and in the pair at 2200. In round 2 a player is called after
# its network instead (scripts/run-net-round2.sh).
NAME_WITH="Tal-net-with-nullmove-lmr"
NAME_WITHOUT="Tal-net-without-nullmove-lmr"

LADDER_LEVELS="2200 2400 2600 2800 3000"
CONTINUE_ABOVE="0.70"
# The last match of the v0.1.0 ladder. The candidate's ladder is the same match at
# higher levels, so it needs the same Stockfish and the same openings.
LADDER_REFERENCE="results/v0.1.0-vs-sf19-elo2000-fast"

# The frozen program of the v0.3 steps and of the ladder after them, and its
# fingerprint (sha256). The fingerprint stands nowhere else. While it is empty,
# scripts/run-v03-steps.sh refuses to run, and scripts/run-evening-queue.sh
# leaves those parts out. scripts/build-release.sh v0.3-dev makes the program and
# prints the fingerprint. It belongs between these quotes, committed to git.
V03_BUILD="builds/tal-v0.3-dev"
V03_BUILD_SHA=""

# ---- checks before anything is played

check_program() {
    [ -x "$BUILD" ] || stop "Frozen build not found: $BUILD"
    [ "$(sha256 "$BUILD")" = "$BUILD_SHA" ] ||
        stop "Refusing to run: $BUILD is not the frozen program that the plan names (sha256 $BUILD_SHA)."
}

check_first_network() {
    [ -f "$NET" ] || stop "Network file not found: $NET"
    [ "$(sha256 "$NET")" = "$NET_SHA" ] ||
        stop "Refusing to run: $NET is not the network of attempt 1 (sha256 $NET_SHA)."
    in_git "$NET" || stop "Refusing to run: $NET must be in git, unchanged."
}

# Did the test of this attempt keep its network? The first line of its verdict
# says so.
was_kept() { # <attempt number>
    head -1 "results/net-a$1-verdict.txt" 2>/dev/null | grep -q '^KEPT: '
}

check_no_match_is_running() {
    if pgrep -x fastchess >/dev/null; then
        stop "Refusing to run: another match (fastchess) is already running."
    fi
}

# Stops unless Stockfish and the openings here are the ones that this match was
# played with. A file that is missing must stop this too: an empty fingerprint
# would match any line.
check_opponent() { # <folder of the match> <what would go wrong, for the log>
    local file sum
    [ -f "$1/versions.txt" ] || stop "Not found: $1/versions.txt, the record of that match."
    for file in "$(command -v stockfish || true)" openings/8moves_v3.pgn; do
        [ -n "$file" ] && [ -f "$file" ] || stop "Not found: ${file:-the program stockfish}"
        sum="$(sha256 "$file")"
        [ "${#sum}" -eq 64 ] || stop "Could not work out the sha256 of $file."
        grep -qE "sha256:? +$sum" "$1/versions.txt" ||
            stop "$file is not the one that $1 was played with, so $2."
    done
}

# ---- settings files

# Engine options: a network, and exactly the listed switches on.
options_for() { # <network> <switches that are on>
    local out="option.Hash=32 option.EvalFile=$1" sw
    for sw in $ALL_SWITCHES; do
        case " $2 " in
            *" $sw "*) out="$out option.$sw=true" ;;
            *) out="$out option.$sw=false" ;;
        esac
    done
    echo "$out"
}

# Writes a settings file if it is not there yet, and commits it if needed.
# Arguments: the file, then the text on standard input.
#
# If the file is there already, it must say exactly what would be written now.
# Otherwise something changed between two runs of this script, and the results
# would be mixed up.
#
# What plays must stay the same from the first match to the last. The script
# that uses this file names it in PLAYERS, in words of the form
# <file>=<its sha256>.
settings() {
    local conf="$1" tries=0 wanted id player
    wanted="$(cat)"
    for player in $PLAYERS; do
        [ "$(sha256 "${player%=*}")" = "${player##*=}" ] ||
            stop "Stopping before $conf: $(sed -E 's/=[0-9a-f]+//g; s/ / or /g' <<<"$PLAYERS") has changed since this script started."
    done
    # A match that has begun had its settings in git before its first game. If
    # they are not there now, they were lost later (another branch, for example).
    # To write and save them again would put "saved before the match" on record
    # with a time after it.
    id="$(sed -n 's/^MATCH_ID=//p' <<<"$wanted")"
    if [ -f "results/$id/match.conf" ] && ! in_git "$conf"; then
        stop "Refusing to run: the match $id has begun, but its settings, $conf, are missing from git here, or were changed. Put back the file as it was saved before the match. To find it: git log --all -- $conf"
    fi
    if [ ! -f "$conf" ]; then
        echo "$wanted" >"$conf.tmp"
        mv "$conf.tmp" "$conf"
    elif [ "$(cat "$conf")" != "$wanted" ]; then
        stop "Refusing to run: $conf is there already and does not say what the plan would play now. The lines that differ:
$(diff "$conf" - <<<"$wanted" | grep '^[<>]')"
    fi
    # While another git command is at work in this folder, neither of these two
    # can do anything. So both are tried again, a few times.
    while ! in_git "$conf"; do
        if git add "$conf" &&
            git commit -q -m "Settings for $(basename "$conf" .conf), saved before the match" \
                -m "Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>" -- "$conf"; then
            break
        fi
        tries=$((tries + 1))
        if [ "$tries" -ge 5 ]; then
            say "could not commit $conf"
            exit 3
        fi
        sleep 5
    done
}

# ---- who played, by the record of a match

# Does the record of a match (versions.txt) name this program, and this network
# for this engine? What follows a fingerprint or the name of a network in its
# line, for example a size, is for people and makes no difference.
program_on_record() { # <match id>
    grep -qE "^  sha256: +$BUILD_SHA([^0-9a-f]|\$)" "results/$1/versions.txt"
}
network_on_record() { # <match id> <number of the engine> <network> <its sha256>
    grep -qE "^  network $2: +${3//./[.]}([ ,(].*)? sha256 $4([^0-9a-f]|\$)" "results/$1/versions.txt"
}

# Plays a match, and stops unless the record of the match says that the frozen
# program and these networks played it. The second network is left out if the
# second engine is not Tal.
play_ours() { # <settings file> <match id> <network 1> <its sha256> [<network 2> <its sha256>]
    play "$1"
    program_on_record "$2" && network_on_record "$2" 1 "$3" "$4" ||
        stop "Stopping: by results/$2/versions.txt, that match was not played by $BUILD (sha256 $BUILD_SHA) with $3 (sha256 $4)."
    if [ "$#" -gt 4 ]; then
        network_on_record "$2" 2 "$5" "$6" ||
            stop "Stopping: by results/$2/versions.txt, the second engine did not play with $5 (sha256 $6)."
    fi
}

# ---- what a match says

# Read from the summary of a match.
crashes() { field "$1" "sum(1 for p in v['problems'] if p['kind'] != 'loss on time')"; }
agrees() { field "$1" "v['matches_referee_count'] is True"; }
all_played() { field "$1" "v['games_played'] == v['games_expected']"; }
games() { field "$1" "'%d of at most %d' % (v['games_played'], v['games_expected'])"; }
elo_of() { field "$1" "'beyond measuring' if v['$2'] is None else '%+.1f' % v['$2']"; } # <summary> <elo, elo_low or elo_high>

# Everything that went wrong in a match, for the log. It says who it was,
# because a loss on time by one side is a win for the other.
problems() { # <summary.json>
    python3 -I - "$1" <<'PYTHON'
import json
import sys
from collections import Counter

summary = json.load(open(sys.argv[1]))


def count(on_time):
    engines = Counter(p["engine"] for p in summary["problems"] if (p["kind"] == "loss on time") == on_time)
    who = ", ".join(f"{number} by {engine}" for engine, number in sorted(engines.items()))
    return f"{sum(engines.values())} ({who})" if who else "0"


line = (f"crashes or illegal moves: {count(on_time=False)}, losses on time: {count(on_time=True)}, "
        f"count agrees with referee: {summary['matches_referee_count'] is True}")
if summary.get("games_replayed_after_interruption"):
    line += f", games played again after an interruption: {summary['games_replayed_after_interruption']}"
print(line)
PYTHON
}

# ---- sequential tests

# How a sequential test ended:
#   PASS             the evidence says the technique helps, and the match was
#                    clean
#   $UNCLEAN         the evidence says PASS, but there was a crash or an illegal
#                    move. By the plan such a pass switches nothing on.
#   $MISCOUNTED      the evidence says PASS, but our count of the games does not
#                    agree with the referee's. By the plan nothing that depends
#                    on it is played until somebody has looked. (A harmless
#                    cause is known: when a match is cut off and carries on, the
#                    referee can skip an opening and play another one twice.)
#   FAIL             the evidence says it does not help
#   NO DECISION      the games ran out
#   ENDED TOO EARLY  neither a decision nor all the games: no answer at all
#   NOT PLAYED       there is no finished match
# Losses on time are ordinary losses: they are already in the score, and are
# listed in the summary.
UNCLEAN="HELD (crash or illegal move)"
MISCOUNTED="HELD (count of games disagrees)"
outcome_as_played() { # <match id>
    local s="results/$1/summary.json" verdict
    if [ ! -f "results/$1/DONE" ] || [ ! -f "$s" ]; then
        echo "NOT PLAYED"
        return 0
    fi
    verdict="$(field "$s" "(v.get('sprt') or {}).get('verdict', 'NO DECISION')")" || verdict="UNREADABLE"
    if [ "$verdict" = "PASS" ]; then
        if [ "$(crashes "$s")" != "0" ]; then
            verdict="$UNCLEAN"
        elif [ "$(agrees "$s")" != "True" ]; then
            verdict="$MISCOUNTED"
        fi
    elif [ "$verdict" = "NO DECISION" ] && [ "$(all_played "$s")" != "True" ]; then
        verdict="ENDED TOO EARLY"
    fi
    echo "${verdict:-UNREADABLE}"
}

# $MISCOUNTED and ENDED TOO EARLY wait until somebody has looked at the match. What
# he decides stands in results/<match id>/decision.txt. matches/README.md, "When
# somebody has looked at a held result", says what he may decide, and
# scripts/read-decision.py checks that. Afterwards
#   DECISION   is accepted, off, or refused if the file does not count. It is empty
#              if there is no such file.
#   SAID       is the reason for the decision, or why the file does not count
find_decision() { # <match id> [<what a new clock rule keeps back, in milliseconds>]
    local file="results/$1/decision.txt"
    DECISION="" SAID=""
    if [ ! -f "$file" ]; then
        return 0
    elif in_git "$file"; then
        read -r DECISION SAID <<<"$(python3 -I scripts/read-decision.py "results/$1" ${2:+"$2"})"
    else
        DECISION="refused" SAID="it must be in git, unchanged"
    fi
}

# How a sequential test ended, with what somebody has decided about it. That can
# turn the two results that wait into PASS or into this one, which leaves the
# technique off. Every other result stays what it is, whatever the file says.
SET_ASIDE="OFF (decided after a look at the match)"
outcome() { # <match id>
    local result
    result="$(outcome_as_played "$1")"
    DECISION="" SAID=""
    case "$result" in
        "$MISCOUNTED" | "ENDED TOO EARLY")
            find_decision "$1"
            case "$DECISION" in
                accepted) result="PASS" ;;
                off) result="$SET_ASIDE" ;;
            esac
            ;;
    esac
    echo "$result"
}

# For the log: what find_decision has found. Says nothing if there is no such file.
say_what_was_decided() { # <match id>
    case "$DECISION" in
        accepted | off) say "DECIDED after a look at $1 (results/$1/decision.txt): $DECISION. $SAID" ;;
        refused) say "results/$1/decision.txt does not count: $SAID." ;;
        *)
            [ ! -f "results/$1/decision.txt" ] ||
                say "results/$1/decision.txt changes nothing: this result does not wait for a decision."
            ;;
    esac
}
say_decision() { # <match id of a test whose result `outcome` gives>
    # Without $( ), because what it finds on the way is needed here.
    outcome "$1" >/dev/null
    say_what_was_decided "$1"
}

# Who the candidate is depends on the join. Afterwards CANDIDATE is its name and
# CANDIDATE_SWITCHES the switches it has on. Stops if nobody knows yet.
find_candidate() {
    case "$(outcome "$JOIN_ID")" in
        PASS) CANDIDATE_SWITCHES="$JOIN_SWITCHES" CANDIDATE="$NAME_WITH" ;;
        FAIL | "NO DECISION" | "$UNCLEAN" | "$SET_ASIDE") CANDIDATE_SWITCHES="" CANDIDATE="$NAME_WITHOUT" ;;
        "NOT PLAYED") stop "The join has no result yet, so the candidate is not known. Play it first: scripts/run-v02-net.sh join" ;;
        "$MISCOUNTED" | "ENDED TOO EARLY")
            stop "The join says: $(outcome "$JOIN_ID"). Until somebody has looked at that match, nobody knows whether the candidate has the two techniques."
            ;;
        *) stop "Cannot read the result of $JOIN_ID." ;;
    esac
}

# ---- matches against Stockfish

# The settings of a match against Stockfish 19 with its strength dial at this
# level: those of the v0.1.0 ladder (matches/ladder-sf2000-fast.conf), but for
# the player and the level. The candidate's ladder, the pair at 2200 and the
# outside check of round 2 all take them from here. So these matches can only
# differ in the player.
stockfish_settings() { # <match id> <name of the player> <its network> <its switches that are on> <level>
    cat <<CONF
MATCH_ID=$1
ENGINE1_NAME=$2
ENGINE1_CMD=$BUILD
ENGINE1_OPTIONS="$(options_for "$3" "$4")"
ENGINE2_NAME=Stockfish19-Elo$5
ENGINE2_CMD=stockfish
ENGINE2_OPTIONS="option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=$5"
TC=10+0.1
ROUNDS=100
CONCURRENCY=2
SEED=20261224
BOOK=openings/8moves_v3.pgn
CONF
}

# A match against Stockfish is disturbed if Stockfish lost more games on time
# than this, or if anything else went wrong with it: a crash, an illegal move, a
# lost connection. In the quiet matches it lost 0 to 2 of 200 games on time. What
# goes wrong on Tal's side never makes a match disturbed.
MOST_LOST_ON_TIME=4

# Says why a match was disturbed. Says nothing if it was not. Stockfish is
# engine 2 in all of these matches.
disturbance() { # <summary.json>
    python3 -I - "$1" "$MOST_LOST_ON_TIME" <<'PYTHON'
import json
import sys

summary = json.load(open(sys.argv[1]))
most = int(sys.argv[2])
kinds = [p["kind"] for p in summary["problems"] if p["engine"] == summary["engine2"]]
on_time = kinds.count("loss on time")
other = len(kinds) - on_time

reasons = []
if on_time > most:
    reasons.append(f"Stockfish lost {on_time} games on time (more than {most})")
if other:
    reasons.append(f"Stockfish crashed or made an illegal move ({other} in all)")
print(" and ".join(reasons))
PYTHON
}

# How a match against Stockfish stands:
#   COUNTS      it was played to the end, and its score counts
#   DISTURBED   it was played to the end, but its score decides nothing
#   NO RESULT   not all its games were played, or our count of them does not
#               agree with the referee's, or its summary cannot be read
#   NOT OURS    its record names another program or another network
#   NOT PLAYED  it was not played to the end
state_of() { # <match id> <network that Tal should have> <its sha256>
    local s="results/$1/summary.json" why
    if [ ! -f "results/$1/DONE" ]; then
        echo "NOT PLAYED"
    elif ! program_on_record "$1" || ! network_on_record "$1" 1 "$2" "$3"; then
        echo "NOT OURS"
    elif [ ! -f "$s" ] || ! why="$(disturbance "$s")"; then
        echo "NO RESULT"
    elif [ -n "$why" ]; then
        echo "DISTURBED"
    elif [ "$(all_played "$s")" = "True" ] && [ "$(agrees "$s")" = "True" ]; then
        echo "COUNTS"
    else
        echo "NO RESULT"
    fi
}

# Which match has the result that counts: the match itself, or its replay if it
# was disturbed. Afterwards COUNTS is the id of that match. If there is no
# result yet, COUNTS is empty and WAITING says why.
find_result() { # <match id> <network that Tal should have> <its sha256>
    local id="$1" state
    COUNTS="" WAITING=""
    state="$(state_of "$id" "$2" "$3")"
    if [ "$state" = "DISTURBED" ]; then
        id="$1-replay"
        state="$(state_of "$id" "$2" "$3")"
        case "$state" in
            "NOT PLAYED")
                WAITING="$1 was disturbed, and its replay has not been played to the end"
                return 0
                ;;
            DISTURBED)
                WAITING="$1 was disturbed, and so was its replay. Neither decides anything, and the cause has to be found"
                return 0
                ;;
        esac
    fi
    case "$state" in
        COUNTS) COUNTS="$id" ;;
        "NOT PLAYED") WAITING="$id has not been played to the end" ;;
        "NOT OURS") WAITING="by results/$id/versions.txt, $id was not played by $BUILD (sha256 $BUILD_SHA) with $2 (sha256 $3)" ;;
        *) WAITING="not all games of $id were played, or our count of them does not agree with the referee's. Its score decides nothing until somebody has looked" ;;
    esac
}

# The settings of the replay of a disturbed match. Only the name of the match
# and the first lines of the comment are not those of the match itself.
replay_text() { # <match id> <its settings file> <why it was disturbed> <text of its settings>
    cat <<CONF
# REPLAY of $1 ($2).
# Same engines, options, time, seed and openings. Only the name differs.
# Why: that match was disturbed. $3.
# By the plan its score decides nothing. This replay counts, whatever its score.
# Rules: matches/README.md, "A disturbed ladder match".
CONF
    sed -n -e "s/^MATCH_ID=.*/&-replay/" -e '/^# Written by /,$p' <<<"$4"
}

# For the log: the score of a match, and everything that went wrong in it.
score_of() { field "results/$1/summary.json" "round(v['score'], 4)"; } # <match id>
scored() { # <match id>
    local s="results/$1/summary.json"
    echo "scored $(score_of "$1") in $(field "$s" "v['games_played']") games, $(problems "$s")"
}

# Plays a match against Stockfish by the plan's rule for disturbed matches: such
# a match decides nothing and is played once more at once, under its name with
# "-replay" added and with the same settings and seed. The replay counts,
# whatever its score. Afterwards COUNTS is the id of the match that counts. If
# there is none, because the replay was disturbed too, for example, COUNTS is
# empty and WAITING says why. Then the script has to stop.
play_against_stockfish() { # <settings file> <match id> <what it is, for the log> <Tal's network> <its sha256> <text of its settings>
    local conf="$1" id="$2" what="$3" why own
    settings "$conf" <<<"$6"
    play_ours "$conf" "$id" "$4" "$5"
    say "$what finished: $(scored "$id")"
    if [ "$(state_of "$id" "$4" "$5")" = "DISTURBED" ]; then
        why="$(disturbance "results/$id/summary.json")"
        say "DISTURBED: $id. $why. By the plan its score of $(score_of "$id") decides nothing. The match is played once more, with the same settings and seed, as $id-replay. That one counts, whatever its score."
        conf="${conf%.conf}-replay.conf"
        settings "$conf" <<<"$(replay_text "$id" "$1" "$why" "$6")"
        play_ours "$conf" "$id-replay" "$4" "$5"
        say "$what, replay finished: $(scored "$id-replay")"
        if [ "$(state_of "$id-replay" "$4" "$5")" = "DISTURBED" ]; then
            say "DISTURBED: $id-replay too. $(disturbance "results/$id-replay/summary.json"). By the plan its score of $(score_of "$id-replay") decides nothing either."
        fi
    fi
    find_result "$id" "$4" "$5"
    [ -n "$COUNTS" ] || return 0
    own="$(field "results/$COUNTS/summary.json" "sum(1 for p in v['problems'] if p['engine'] == v['engine1'] and p['kind'] != 'loss on time')")"
    [ "$own" = "0" ] ||
        say "Crashes or illegal moves by Tal in $COUNTS: $own. By the plan each of them is a loss, as the referee scored it, and the match counts."
}

# ---- the candidate's ladder

ladder_match() { echo "v0.2c-vs-sf19-elo$1-fast"; }        # <level>
ladder_conf() { echo "matches/v0.2c-ladder-sf$1-fast.conf"; } # <level>

# The ladder goes up from a level only if this says True.
above_limit() { field "results/$1/summary.json" "v['score'] > $CONTINUE_ABOVE"; } # <match id>

# Which match has the candidate's result at this level: sets COUNTS and WAITING
# as find_result does. The match must be the one that the candidate, as the join
# has it now, would play. Call find_candidate first.
find_level() { # <level>
    find_result "$(ladder_match "$1")" "$NET" "$NET_SHA"
    [ -n "$COUNTS" ] || return 0
    if [ "$(grep -v '^#' "results/$COUNTS/match.conf")" != "$(stockfish_settings "$COUNTS" "$CANDIDATE" "$NET" "$CANDIDATE_SWITCHES" "$1")" ]; then
        WAITING="by results/$COUNTS/match.conf, $COUNTS was not played with the settings that the plan gives the candidate now"
        COUNTS=""
    fi
}

# The last level that the candidate's ladder has played: the first one at which
# it did not score above the limit, or the highest one of all. Afterwards
# LAST_LEVEL is that level, and COUNTS the match that has its result. If the
# ladder has no last level yet, LAST_LEVEL is empty and WAITING says why.
find_last_level() {
    local elo
    LAST_LEVEL=""
    for elo in $LADDER_LEVELS; do
        find_level "$elo"
        [ -n "$COUNTS" ] || return 0
        case "$(above_limit "$COUNTS")" in
            True) ;;
            False)
                LAST_LEVEL="$elo"
                return 0
                ;;
            *) stop "Cannot read the score of $COUNTS." ;;
        esac
    done
    LAST_LEVEL="$elo"
}

# ---- the kept network

# Which network is the kept one now: that of the newest attempt whose test kept
# it. Afterwards KEPT is the number of that attempt, KEPT_NET its network and
# KEPT_SHA the sha256 of that.
#
# The first line of an attempt's verdict says how it ended. If it ended without a
# verdict (its trial was not clean, its pass is held, or its test broke off),
# nothing has been shown for its network. By the plan for the v0.3 steps the one
# that was kept before it plays then, and PASSED_OVER says so for the log. But if
# an attempt has begun and there is no verdict yet, or one that nobody can read,
# KEPT is empty and WAITING says why.
#
# (scripts/run-net-round2.sh is stricter about the attempts before its own: it
# waits for a pass that is held. There the kept network is the opponent.)
find_kept_network() {
    local record number newest=1 verdict says
    WAITING="" PASSED_OVER=""
    for record in results/net-a*-trial/match.conf results/net-a*-verdict.txt; do
        number="${record#results/net-a}"
        number="${number%%-*}"
        case "$number" in '' | *[!0-9]*) continue ;; esac
        [ "$number" -le "$newest" ] || newest="$number"
    done
    for ((KEPT = newest; KEPT >= 1; KEPT--)); do
        verdict="results/net-a$KEPT-verdict.txt"
        # There may be no attempt with this number.
        [ -f "$verdict" ] || [ -f "results/net-a$KEPT-trial/match.conf" ] || continue
        says="$(head -1 "$verdict" 2>/dev/null || true)"
        case "$says" in
            "KEPT: "*) break ;;
            "NOT KEPT: "*) ;;
            "STOPPED AFTER TRIAL: "* | "HELD: "* | "NO VERDICT: "*)
                PASSED_OVER="${PASSED_OVER:+$PASSED_OVER, and }attempt $KEPT ended without a verdict ($verdict says: ${says%%:*})"
                ;;
            *)
                WAITING="network attempt $KEPT has begun and has no final verdict yet ($verdict), so nobody knows which network is the kept one"
                KEPT=""
                return 0
                ;;
        esac
    done
    case "$KEPT" in
        0) stop "Refusing to run: no attempt has a verdict (results/net-a<number>-verdict.txt) that says its network was kept." ;;
        1)
            check_first_network
            KEPT_NET="$NET" KEPT_SHA="$NET_SHA"
            ;;
        *)
            # The record of its test says which file that is. Its name need not begin
            # like that of attempt 2.
            record="results/net-a$KEPT-sprt/versions.txt"
            read -r KEPT_NET KEPT_SHA <<<"$(sed -nE 's/^  network 1: +([^ ,(]+)([ ,(].*)? sha256 ([0-9a-f]{64})([^0-9a-f].*)?$/\1 \3/p' "$record" 2>/dev/null)"
            [ -n "$KEPT_SHA" ] || stop "Refusing to run: $record does not say which network attempt $KEPT tested."
            in_git "$KEPT_NET" && [ "$(sha256 "$KEPT_NET")" = "$KEPT_SHA" ] ||
                stop "Refusing to run: the network that attempt $KEPT tested must be in git, unchanged: $KEPT_NET (sha256 $KEPT_SHA)."
            ;;
    esac
}
