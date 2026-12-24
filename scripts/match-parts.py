#!/usr/bin/env python3
"""A match's result and search speed, part by part.

    python3 -I scripts/match-parts.py <match>
    python3 -I scripts/match-parts.py <match> <last game of part 1> [<last game of part 2> ...]

Without numbers the parts are the sittings: the match is cut wherever no game
was being played for a while (the same pauses scripts/report-match.py lists).
With numbers, for example `5 80`, the parts are games 1 to 5, 6 to 80, and 81
to the last game.

Games are numbered in the order they finished, and a game that was played
again after an interruption is left out, exactly as scripts/report-match.py
does it. This script uses that script's own reading and counting, and it
refuses to print anything if its parts do not add up to the whole match.

What it is for: saying plainly what a pause or a disturbance did to a match.
What it is not for: picking the part that looks best. A match's result is the
result of all its games.
"""

import importlib.util
import math
import os
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent


def report_script():
    """scripts/report-match.py as a module (its name has a hyphen, so a plain
    import cannot find it)."""
    spec = importlib.util.spec_from_file_location("report_match", HERE / "report-match.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def cut_at_pauses(rm, saved, kept):
    """The games that count, one list for each sitting."""
    pauses = rm.playing_times(saved)["pauses"]
    parts = [[] for _ in range(len(pauses) + 1)]
    for game in kept:
        if game["start"] is None:
            raise rm.CannotReport("a saved game has no start time, so the sittings cannot be told apart")
        parts[sum(pause["to"] <= game["start"] for pause in pauses)].append(game)
    return [part for part in parts if part]


def cut_at_numbers(rm, kept, ends):
    if ends != sorted(set(ends)) or ends[0] < 1 or ends[-1] >= len(kept):
        raise rm.CannotReport(f"the numbers must rise and lie between 1 and {len(kept) - 1}")
    edges = [0] + ends + [len(kept)]
    return [kept[first:last] for first, last in zip(edges, edges[1:])]


def main():
    if len(sys.argv) < 2 or sys.argv[1].startswith("-"):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    os.nice(19)  # leave the processor to a match that is being played
    rm = report_script()
    name = sys.argv[1]
    folder = Path(name) if "/" in name else rm.ROOT / "results" / name
    try:
        ends = [int(word) for word in sys.argv[2:]]
        facts = rm.look_at(folder)
        names = [engine["name"] for engine in facts["settings"]["engines"]]
        with open(folder / "games.pgn", encoding="utf-8", errors="replace") as lines:
            saved = list(rm.read_games(lines))
        if saved and not saved[-1]["whole"]:
            saved.pop()  # a game that is being saved right now
        kept = rm.games_that_count(saved, bool(facts["settings"]["sprt"]))[0]
        parts = cut_at_numbers(rm, kept, ends) if ends else cut_at_pauses(rm, saved, kept)

        whole = rm.tally(kept, names[0])
        tallies = [rm.tally(part, names[0]) for part in parts]
        for key in ("games", "wins", "draws", "losses"):
            if sum(tally[key] for tally in tallies) != whole[key]:
                raise rm.CannotReport(f"the parts do not add up to the match ({key})")
        if sum(map(len, parts)) != len(kept):
            raise rm.CannotReport("the parts do not add up to the match (games without a result)")
    except ValueError:
        print("match-parts.py: after the match come whole numbers, the last game of each part", file=sys.stderr)
        return 2
    except (rm.CannotReport, OSError) as problem:
        print(f"match-parts.py: nothing to report on {name}: {problem}", file=sys.stderr)
        return 1

    overall = rm.speeds(kept, names, max(1, len(kept)))["engines"]

    def in_millions(value, engine):
        """Millions a second, in the same form as scripts/report-match.py."""
        if not value or not overall[engine]["overall"]:
            return "not measured"
        size = math.floor(math.log10(overall[engine]["overall"] / 1e6))
        return f"{value / 1e6:.{max(2, 2 - size)}f}"

    def row(label, part, tally):
        times = rm.playing_times(part)
        speed = rm.speeds(part, names, max(1, len(part)))["engines"]
        played = f"{rm.clock(times['started'], True)} to {rm.clock(times['ended'], True)}" if label else ""
        return [label or f"All {len(part):,} together", played,
                f"{tally['wins']} / {tally['draws']} / {tally['losses']}", rm.percent(tally["score"])
                ] + [in_millions(speed[engine]["overall"], engine) for engine in names]

    rows, first = [], 1
    for part, tally in zip(parts, tallies):
        last = first + len(part) - 1
        rows.append(row(f"{first:,} to {last:,}" if last > first else f"{first:,}", part, tally))
        first = last + 1
    rows.append(row("", kept, whole))

    cut = "after the games given" if ends else "at its pauses"
    print(f"`{facts['match']}` ({facts['status']}), cut {cut}. W / D / L and score are `{names[0]}`'s. Speed is "
          "millions of positions searched per second. Games are numbered in the order they finished.\n")
    print(rm.table(["Games", "Played", "W / D / L", "Score"] + [f"`{engine}`" for engine in names], rows))
    return 0


if __name__ == "__main__":
    sys.exit(main())
