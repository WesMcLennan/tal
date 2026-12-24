#!/usr/bin/env python3
"""Puts matches side by side: were they played under the same conditions, and how
far apart are their results?

    python3 -I scripts/compare-matches.py <match> <match> [<match> ...]
    python3 -I scripts/compare-matches.py --self-test

A match is the name of a folder in results/. The path of a match folder works
too. This is what it prints:

1. The results and the search speeds. The speed of the first engine is compared
   with its speed in the last match named. If the same program was clearly slower
   in one match than in another, the laptop was probably less free there. Then
   both engines got less thinking done in the same time.
2. The speeds with many and with few pieces on the board. They show whether an
   engine can be used like that. One that is about equally fast everywhere can.
   One that is several times as fast when few pieces are left cannot: its speed
   depends on how the games went.
3. For two matches against the same opponent: how far apart the two Elo
   differences are, with the error margin of that distance.

The reading and counting is that of scripts/report-match.py. If the speeds worked
out here do not add up to the ones worked out there, nothing is printed.
"""

import importlib.util
import json
import math
import os
import re
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
# Groups by the number of pieces on the board, kings and pawns included.
GROUPS = {25: "25 or more", 17: "17 to 24", 9: "9 to 16", 2: "8 or fewer"}
# A move and the referee's note after it. Move numbers and results begin with a
# digit, so they are no moves.
MOVE = re.compile(r"([A-Za-z][^\s{}]*)\s+\{([^{}]*)\}")


def report_script():
    """scripts/report-match.py as a module (its name has a hyphen, so a plain
    import cannot find it)."""
    sys.dont_write_bytecode = True  # or Python may leave a folder __pycache__ in scripts/
    spec = importlib.util.spec_from_file_location("report_match", HERE / "report-match.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


rm = report_script()


# ---------------------------------------------------------------- reading


def look_at(folder):
    """One match: its facts as report-match.py knows them, and the games that count,
    each with the text of its moves."""
    facts = rm.look_at(folder)
    if facts["status"] == "spoiled":
        raise rm.CannotReport("this match is marked as spoiled, so it has no result")
    if facts["result"]["from"] != "summary.json":
        raise rm.CannotReport("this match has no result yet (there is no summary.json)")
    if facts["warnings"]:
        raise rm.CannotReport(facts["warnings"][0])

    saved = []
    text = (folder / "games.pgn").read_text(encoding="utf-8", errors="replace")
    for one_game in re.split(r"(?m)^(?=\[Event )", text):
        lines = one_game.splitlines(keepends=True)
        for game in rm.read_games(lines):
            saved.append({**game, "moves": "".join(line for line in lines if not line.startswith("["))})
    games = rm.games_that_count(saved, bool(facts["settings"]["sprt"]))[0]
    return {"name": facts["match"], "facts": facts, "engines": facts["settings"]["engines"], "games": games}


def work_by_pieces(games, name):
    """For each group of GROUPS: how many positions this engine counted, how many
    thousandths of a second it took, and in how many moves."""
    work = {least: [0, 0, 0] for least in GROUPS}
    for game in games:
        pieces = 32
        for number, (move, note) in enumerate(MOVE.findall(game["moves"])):
            if game["Black" if number % 2 else "White"] == name:
                # What counts, and how, is decided in one place: this asks
                # report-match.py about a "game" of this one move.
                counted = rm.read_game({}, f"{move} {{{note}}}")["work"]["White"]
                mine = work[next(least for least in GROUPS if pieces >= least)]
                for place in range(3):
                    mine[place] += counted[place]
            pieces -= "x" in move  # an "x" is a capture

    seen = [sum(column) for column in zip(*work.values())]
    sides = [game["work"][side] for game in games for side in ("White", "Black") if game[side] == name]
    if seen != [sum(column) for column in zip(*sides)][:3]:
        raise rm.CannotReport(f"the speeds of {name} by pieces do not add up to its speed in report-match.py")
    return work


# ---------------------------------------------------------------- comparing


def millions(speed):
    return "not measured" if not speed else f"{speed / 1e6:.{2 if speed >= 1e6 else 3}f}"


def speed_of(match, number):
    """Positions a second of engine 0 or 1 over all games of the match."""
    name = match["engines"][number]["name"]
    return rm.speeds(match["games"], [name], len(match["games"]))["engines"][name]["overall"]


def player(engine):
    """What has to be the same for two engines to be the same player."""
    network = engine["network"] or {}
    return engine["sha256"], rm.options_in(engine["options"]), network.get("sha256")


def against(match, last):
    """The first engine's speed against that in the last match, in words."""
    if match is last:
        return "(the last match)"
    if player(match["engines"][0]) != player(last["engines"][0]):
        return "another player"
    if not speed_of(match, 0) or not speed_of(last, 0):
        return "not measured"
    change = speed_of(match, 0) / speed_of(last, 0) - 1
    return f"{100 * abs(change):.1f}% {'slower' if change < 0 else 'faster'}"


def side_by_side(matches):
    rows = []
    for match in matches:
        result, times = match["facts"]["result"], rm.playing_times(match["games"])
        sittings = len(times["pauses"]) + 1
        rows.append([
            f"`{match['name']}`",
            f"{rm.clock(times['started'], True)} to {rm.clock(times['ended'], True)}"
            + (f", in {sittings} sittings" if sittings > 1 else ""),
            f"{result['wins']} / {result['draws']} / {result['losses']}", rm.percent(result["score"]),
            # The rules forbid quoting the Elo figure of a sequential test.
            "not quoted" if match["facts"]["settings"]["sprt"] else result["elo_text"],
            f"`{match['engines'][0]['name']}`", millions(speed_of(match, 0)), against(match, matches[-1]),
            millions(speed_of(match, 1))])
    return rm.table(["Match", "Played", "W / D / L", "Score", "Elo difference", "First engine", "Its speed",
                     "Against the last match", "Second engine's speed"], rows)


def by_pieces(matches):
    rows = []
    for match in matches:
        for engine in match["engines"]:
            work = work_by_pieces(match["games"], engine["name"])
            speeds = {least: 1000 * positions / time if time else None for least, (positions, time, _) in work.items()}
            measured = [speed for speed in speeds.values() if speed]
            rows.append([f"`{match['name']}`", f"`{engine['name']}`"]
                        + [f"{millions(speeds[least])} ({work[least][2]:,})" for least in GROUPS]
                        + [f"{max(measured) / min(measured):.2f} times" if measured else "not measured"])
    return rm.table(["Match", "Engine", *GROUPS.values(), "Fastest against slowest"], rows)


def why_no_step(first, second):
    """Why the Elo differences of these two matches cannot be subtracted, or None."""
    settings = [match["facts"]["settings"] for match in (first, second)]
    if any(each["sprt"] for each in settings):
        return "one of them is a sequential test, whose Elo figure is not quoted"
    if player(first["engines"][1]) != player(second["engines"][1]):
        return "the opponents are not the same"
    for key, what in (("time_control", "time control"), ("games_at_once", "number of games at a time"),
                      ("opening_file_sha256", "file of openings"), ("openings", "number of openings"),
                      ("seed", "random seed for the openings")):
        if settings[0][key] != settings[1][key]:
            return f"the {what} is not the same"
    if any(match["facts"]["result"]["elo"] is None for match in (first, second)):
        return "in one of them one side won every game, so there is no Elo difference"
    return None


def step(first, second):
    """How far the second Elo difference is above the first, and the two ends of
    its 95% interval.

    Each match has its own error margin. Luck in one has next to nothing to do
    with luck in the other, so both will hardly be off by a full margin in the
    worst direction at the same time. That is why the two margins are not simply
    added. They are combined like the short sides of a right-angled triangle:
    square both, add, take the root. A margin can be wider on one side than on the
    other, so this is done for each end."""
    def end(result, key, if_infinite):
        return if_infinite if result[key] is None else result[key]
    low1, high1 = end(first, "elo_low", -math.inf), end(first, "elo_high", math.inf)
    low2, high2 = end(second, "elo_low", -math.inf), end(second, "elo_high", math.inf)
    middle = second["elo"] - first["elo"]
    return (middle, middle - math.hypot(second["elo"] - low2, high1 - first["elo"]),
            middle + math.hypot(high2 - second["elo"], first["elo"] - low1))


def step_in_words(first, second):
    names = f"`{first['name']}` to `{second['name']}`"
    reason = why_no_step(first, second)
    if reason:
        return rm.paragraph(f"From {names} no step is worked out: {reason}.")
    middle, low, high = step(first["facts"]["result"], second["facts"]["result"])
    ends = ["below measuring" if end == -math.inf else "beyond measuring" if end == math.inf else rm.signed(end)
            for end in (low, high)]
    return rm.paragraph(
        f"From {names} the Elo difference changes by {rm.signed(middle)} (95% interval {ends[0]} to {ends[1]}). This "
        "is the distance between two measured differences against the same opponent, and the interval combines the "
        "error margins of both. It holds for this opponent at this time control, nothing more.")


def compare(matches):
    parts = [rm.paragraph("Speed is millions of positions searched per second, over all games that count."),
             side_by_side(matches),
             rm.paragraph("The same speeds by the number of pieces on the board, kings and pawns included. In "
                          "brackets: from how many moves."), by_pieces(matches)]
    if len(matches) == 2:
        parts.append(step_in_words(*matches))
    return "\n\n".join(parts)


# ---------------------------------------------------------------- the self-test


def self_test():
    """Tries all of this on tiny made-up matches. Returns 0 if all is well, 1 if not."""
    wrong = []

    def check(what, found, wanted):
        if found != wanted:
            wrong.append(f"{what}: found {found!r}, wanted {wanted!r}")

    def made_up(folder, name, program, dial, speed, elo, seed=7):
        """Two games. Eight captures in a row leave 24 pieces. From then on the
        opponent is four times as fast, and Tal as fast as before."""
        folder = Path(folder) / name
        folder.mkdir()
        (folder / "match.conf").write_text(
            f"MATCH_ID={name}\nENGINE1_NAME=Tal-x\nENGINE2_NAME=Fish\nTC=10+0.1\nROUNDS=1\nSEED={seed}\n"
            f'ENGINE2_OPTIONS="option.UCI_LimitStrength=true option.UCI_Elo={dial}"\n')
        (folder / "versions.txt").write_text(
            f"engine 1:     Tal-x\n  program:    builds/{program}\n  sha256:     {program}\n"
            "engine 2:     Fish\n  program:    /somewhere/stockfish\n  sha256:     ffff\n")
        (folder / "summary.json").write_text(json.dumps({
            "engine1": "Tal-x", "engine2": "Fish", "games_played": 2, "wins": 1, "draws": 1, "losses": 0,
            "score": 0.75, "elo": elo[0], "elo_low": elo[1], "elo_high": elo[2], "problems": [],
            "matches_referee_count": True}))

        def game(white, black, result):
            moves = ["1. e4 {book}", "d5 {book}"]
            for half_move in range(10):
                number = f"{2 + half_move // 2}." + ("" if half_move % 2 == 0 else "..")
                positions = speed if (white, black)[half_move % 2] == "Tal-x" else 100 if half_move < 8 else 400
                moves.append(f"{number} Rxa1 {{+0.10/7 0.500s, tl=9.000s, n={positions * 500}}}")
            tags = {"Event": "x", "Round": 1, "White": white, "Black": black, "Result": result, "Termination": "normal",
                    "GameStartTime": "2026-01-02T10:00:00 +0000", "GameEndTime": "2026-01-02T10:00:30 +0000"}
            return "".join(f'[{key} "{value}"]\n' for key, value in tags.items()) + f"\n{' '.join(moves)} {result}\n\n"
        (folder / "games.pgn").write_text(game("Tal-x", "Fish", "1-0") + game("Fish", "Tal-x", "1/2-1/2"))
        return folder

    with tempfile.TemporaryDirectory() as root:
        old = look_at(made_up(root, "old", "aaaa", 1500, 4000, (143.074, 94.481, 197.666)))
        slow = look_at(made_up(root, "slow", "aaaa", 1500, 3000, (143.074, 94.481, 197.666)))
        new = look_at(made_up(root, "new", "bbbb", 1500, 3000, (391.570, 324.428, 490.138)))
        other = look_at(made_up(root, "other", "bbbb", 1600, 3000, (391.570, 324.428, None)))
        reseeded = look_at(made_up(root, "reseeded", "bbbb", 1500, 3000, (391.570, 324.428, None), seed=8))

        check("Tal by pieces", work_by_pieces(old["games"], "Tal-x"),
              {25: [16_000_000, 4000, 8], 17: [4_000_000, 1000, 2], 9: [0, 0, 0], 2: [0, 0, 0]})
        check("the opponent by pieces", work_by_pieces(old["games"], "Fish"),
              {25: [400_000, 4000, 8], 17: [400_000, 1000, 2], 9: [0, 0, 0], 2: [0, 0, 0]})
        text = " ".join(compare([slow, old]).split())
        for part in ("| `slow` | 2 Jan 10:00 to 2 Jan 10:00 | 1 / 1 / 0 | 75.0% | +143 (95% interval +94 to +198) | "
                     "`Tal-x` | 3.00 | 25.0% slower | 0.160 |", "| 4.00 | (the last match) | 0.160 |",
                     "| `old` | `Tal-x` | 4.00 (8) | 4.00 (2) | not measured (0) | not measured (0) | 1.00 times |",
                     "| `old` | `Fish` | 0.100 (8) | 0.400 (2) | not measured (0) | not measured (0) | 4.00 times |",
                     "From `slow` to `old` the Elo difference changes by 0 (95% interval -73 to +73)."):
            check(f"it says {part!r}", part in text, True)
        text, backwards = (" ".join(compare(pair).split()) for pair in ([old, new], [new, old]))
        check("another player", "| 4.00 | another player |" in text, True)
        check("the step", "From `old` to `new` the Elo difference changes by +248 (95% interval +162 to +358)." in text,
              True)
        check("the step backwards", "changes by -248 (95% interval -358 to -162)." in backwards, True)
        check("no step among three", "From" in compare([slow, old, new]), False)
        check("another opponent", why_no_step(old, other), "the opponents are not the same")
        check("other openings", why_no_step(old, reseeded), "the random seed for the openings is not the same")
        check("a margin without an end", step(old["facts"]["result"], other["facts"]["result"])[2], math.inf)

        # A move that is not read must not go unnoticed.
        old["games"][0]["moves"] = old["games"][0]["moves"].replace("Rxa1", "?", 1)
        try:
            work_by_pieces(old["games"], "Tal-x")
            check("a move that is not read", "nothing was said", "an error")
        except rm.CannotReport:
            pass
        (Path(root) / "new" / "summary.json").unlink()
        try:
            look_at(Path(root) / "new")
            check("a match without a result", "nothing was said", "an error")
        except rm.CannotReport:
            pass

    for text in wrong:
        print(f"WRONG  {text}")
    print("self-test: FAILED" if wrong else "self-test: ok")
    return 1 if wrong else 0


# ---------------------------------------------------------------- the command


def main():
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    names = sys.argv[1:]
    if len(names) < 2 or any(name.startswith("-") for name in names):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    os.nice(19)  # leave the processor to a match that is being played
    matches = []
    for name in names:
        try:
            matches.append(look_at(Path(name) if "/" in name else rm.ROOT / "results" / name))
        except (rm.CannotReport, OSError) as problem:
            print(f"compare-matches.py: cannot compare {name}: {problem}", file=sys.stderr)
            return 1
    try:
        print(compare(matches))
    except rm.CannotReport as problem:
        print(f"compare-matches.py: {problem}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
