#!/usr/bin/env python3
"""Reads what somebody has decided about a match whose result is held.

    python3 -I scripts/read-decision.py results/<match id> [<milliseconds>]
    python3 -I scripts/read-decision.py --count results/<match id>

Some results wait until somebody has looked at the match. What he decides stands in
results/<match id>/decision.txt, in lines like these:

    match: v0.3-step3-clock
    decision: accepted
    date: 27 December 2026
    reason: The laptop made a backup while this game was played.
    repeated: round 2, 0.300 seconds left, 100 times, 0 too late

The rules are in matches/README.md, "When somebody has looked at a held result".
Nobody can decide against them: this checks the file and prints one line, a word
and then a sentence for the log.

    accepted   the PASS counts
    off        the technique stays off
    refused    the file does not count. The sentence says why.

The milliseconds are given only for a test of a new clock rule. They are the time
that this rule keeps back. Then a PASS can be accepted only with a line "repeated"
for every move of engine 1 that came too late.

With --count it reads no decision. It only says why the count of the games, which does
not agree with the referee's, cannot be accepted. It prints nothing if it can.
"""

import json
import re
import sys
from pathlib import Path

NEEDED = ("match", "decision", "date", "reason")
REPEATED = re.compile(r"round (\d+), (\d+\.\d{3}) seconds left, (\d+) times, (\d+) too late")

# Two numbers of the plan. When the referee carries on after an interruption, it can
# skip an opening and play another one twice, so the counts may differ a little.
MOST_GAMES_APART = 4  # for each interruption
REPEATS = 100  # of every position in which a move came too late


class Refused(Exception):
    """The file does not count. The text says why."""


def read_lines(text):
    """The four needed lines as a dict, and the lines "repeated" as a list."""
    fields, repeated = {}, []
    for line in text.splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        name, _, value = (part.strip() for part in line.partition(":"))
        if name == "repeated" and REPEATED.fullmatch(value):
            game, seconds, times, late = REPEATED.fullmatch(value).groups()
            repeated.append({"round": game, "left": round(1000 * float(seconds)), "times": int(times), "late": int(late)})
        elif name in NEEDED and value and name not in fields:
            fields[name] = value
        else:
            raise Refused(f"this line cannot be read, or it is there twice: '{line.strip()}'")
    missing = [name for name in NEEDED if name not in fields]
    if missing:
        raise Refused(f"there is no line '{missing[0]}:'")
    return fields, repeated


def check_count(summary):
    """A count of games that does not agree with the referee's needs an explanation."""
    if summary["matches_referee_count"] is True:
        return
    if "games_apart" not in summary:
        raise Refused(
            "summary.json was written by an older version of scripts/summarize-match.py, so it does not say how far "
            "the two counts are apart. Run that script on the match again"
        )
    apart, interruptions = summary["games_apart"], summary["interruptions"]
    if apart is None:
        raise Refused("the referee left no count of its own in log.txt")
    if interruptions == 0 or apart > MOST_GAMES_APART * interruptions:
        raise Refused(
            f"the two counts of its games are {apart} apart after {interruptions} interruption(s), "
            f"and the plan allows {MOST_GAMES_APART} for each"
        )


def check_late_moves(summary, repeated, kept_back):
    """Every move of engine 1 that came too late needs its 100 repeats."""
    for problem in summary["problems"]:
        if problem["engine"] != summary["engine1"] or problem["kind"] != "loss on time":
            continue
        known = problem["clock_before_move_ms"]
        where = f"round {problem['round']}"
        found = [line for line in repeated if line["round"] == problem["round"] and known in (None, line["left"])]
        if not found:
            time = "" if known is None else f" with {known / 1000:.3f} seconds left"
            raise Refused(f"it has no line 'repeated:' for the move that came too late in {where}{time}")
        line = found[0]
        repeated.remove(line)
        if line["left"] < kept_back:
            raise Refused(f"in {where} the clock had run down to less than {kept_back / 1000} seconds, and by the plan such a pass never counts")
        if line["times"] < REPEATS:
            raise Refused(f"the position in {where} was repeated {line['times']} times, and the plan asks for {REPEATS}")
        if line["late"] > 0:
            raise Refused(f"an answer in {where} came too late again. By the plan Tal has a bug then, and the technique stays off")
    if repeated:
        raise Refused(f"it has a line 'repeated:' for a move in round {repeated[0]['round']} that did not come too late")


def decision_in(folder, kept_back):
    """The decision, and a sentence about it."""
    fields, repeated = read_lines((folder / "decision.txt").read_text(errors="replace"))
    if fields["match"] != folder.name:
        raise Refused(f"it is about another match, {fields['match']}")
    if fields["decision"] not in ("accepted", "off"):
        raise Refused(f"the decision has to be 'accepted' or 'off', not '{fields['decision']}'")
    if fields["decision"] == "accepted":
        summary = json.loads((folder / "summary.json").read_text())
        if (summary.get("sprt") or {}).get("verdict") != "PASS":
            raise Refused("only a PASS can be accepted, and the evidence of this match does not say PASS")
        if any(problem["kind"] != "loss on time" for problem in summary["problems"]):
            raise Refused("there was a crash or an illegal move, and by the plan such a pass never counts")
        check_count(summary)
        if kept_back is not None:
            check_late_moves(summary, repeated, kept_back)
    return fields["decision"], f"{fields['date']}. Reason: {fields['reason']}"


def main():
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    if sys.argv[1] == "--count":
        try:
            check_count(json.loads((Path(sys.argv[2]) / "summary.json").read_text()))
        except Refused as problem:
            print(problem)
        return
    kept_back = int(sys.argv[2]) if len(sys.argv) == 3 else None
    try:
        word, sentence = decision_in(Path(sys.argv[1]), kept_back)
    except (Refused, OSError, ValueError, KeyError) as problem:
        word, sentence = "refused", f"{problem}"
    print(word, sentence)


if __name__ == "__main__":
    main()
