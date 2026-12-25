#!/usr/bin/env python3
"""Writes the section of RESULTS.md about a match, from the files in its folder.

    python3 -I scripts/report-match.py <match id> [<match id> ...]
    python3 -I scripts/report-match.py --speed-only <match id> ...
    python3 -I scripts/report-match.py --json <match id> ...
    python3 -I scripts/report-match.py --self-test

A match id is the name of a folder in results/. The path of a match folder
works too. --speed-only prints only the speed check. --json prints the same
facts for other scripts: always a list with one entry per match. null means "not
recorded". As in summary.json it can also mean an Elo figure that is beyond
measuring. "elo_text" says which.

Numbers in RESULTS.md come from a script, never from a tally by eye. This is
that script. Where it takes them from:

* match.conf     the settings the match was played with
* versions.txt   the programs, the networks, their sizes and the git commits
* summary.json   the score, the Elo difference, the verdict of a sequential
                 test, and the problems (made by scripts/summarize-match.py)
* games.pgn      the times and the speeds. The results in it are counted too,
                 but only to check summary.json. That count is printed only
                 if there is no summary.json.
* DONE, SPOILED  whether the match is over, or can never have a result

What none of them says is printed as "not recorded". Nothing is guessed.

It only reads. It goes through the games once, with the text of one game in
memory at a time, and at the lowest priority. So it can look at a match that is
still being played.
"""

import argparse
import json
import math
import os
import re
import shlex
import signal
import statistics
import sys
import textwrap
from collections import Counter
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BLOCK = 20        # games in one block of the speed check
TOO_FAR = 0.10    # a block is marked if it is more than this far from the median
MOST_ROWS = 20    # with more blocks than this, only the marked ones get a row in the table
PAUSE = 60        # so many seconds without a game are called a pause
LOPSIDED = 10     # with fewer points than this for one side, the usual error margin is only rough
WIDTH = 78        # characters in a line of RESULTS.md

# What the referee saves with a move is the last count of positions that the
# engine had printed. When engines print one, as of 24 December 2026:
# * Tal: after each search depth it finishes, and once more when it stops in the
#   middle of one (crates/tal/src/last_info.rs). The builds v0.1.0, v0.2-dev and
#   p2r1 are older than that file. What they did in the middle of a depth is lost.
# * Stockfish 19: once more when it stops. In 5,889 moves of the ladder matches
#   its own clock at that moment was within 5 ms of the referee's in 98%.
# If that changes, change it here.
HOW_IT_COUNTS = {
    "Tal": "Tal searches one move deep, then two, then three and so on. The builds v0.1.0, v0.2-dev and p2r1 print "
           "their count only after a finished step. What they searched in the step that their clock cut short is "
           "missing, so their true speed is higher than shown. Later builds print the full count when they stop. That "
           "alone makes them look faster than those three.",
    "Stockfish": "Stockfish prints a last count when it stops, so hardly anything is missing there.",
}
# The speed also depends on the positions. In the ladder matches at 1320 and 1600
# (the replay), Stockfish searched 1.8 times as many positions a second with 9 to
# 16 pieces on the board as with 25 or more, and about 3 times as many with 8 or
# fewer. Tal 0.1.0 was about equally fast everywhere, but with its move ordering
# switched off it searched about twice as many with 16 or fewer.
TWO_CAUSES = ("whether the laptop or the positions made a block fast or slow. Some engines search much faster when few "
              "pieces are left on the board (Stockfish about three times as fast).")


class CannotReport(Exception):
    """There is nothing to report on. The text says why."""


# ---------------------------------------------------------------- reading


def read_settings(text):
    """match.conf as a dictionary. The lines are read the way bash reads them."""
    settings = {}
    for line in text.splitlines():
        try:
            words = shlex.split(line, comments=True)
        except ValueError:  # a quote that is never closed
            continue
        if words and "=" in words[0]:
            name, value = words[0].split("=", 1)
            settings[name] = value
    return settings


def purpose_in(text):
    """What a settings file says the match is for: the first paragraph of the
    comment at its top, without the remarks that are in every such file."""
    always_there = ("Saved to git", "Do not edit", "Written by")
    lines = []
    for line in text.splitlines():
        words = line.lstrip("#").strip()
        if not line.startswith("#") or (lines and not words):
            break
        if words and not words.startswith(always_there):
            lines.append(words)
    sentences = re.split(r"(?<=[.?!]) ", " ".join(lines))
    return " ".join(s for s in sentences if not s.startswith(always_there)) or None


def read_versions(text):
    """versions.txt as a dictionary. The indented lines about each engine are in
    dictionaries of their own, "engine 1" and "engine 2"."""
    versions = {"engine 1": {}, "engine 2": {}}
    engine = {}
    for line in text.splitlines():
        match = re.match(r"( *)([a-z][a-z0-9 ]*): *(.*?) *$", line)
        if not match:
            continue
        indent, name, value = match.groups()
        if indent:
            engine[name] = value or None
        elif name in ("engine 1", "engine 2"):
            engine = versions[name]
            engine["name"] = value or None
        else:
            versions[name] = value or None
    return versions


TAG = re.compile(r'^\[(\w+) "(.*)"\]\s*$')
TOKEN = re.compile(r"\{([^{}]*)\}|([^\s{}]+)")
MOVE_NUMBER = re.compile(r"^\d+\.+$")
USED = re.compile(r"^\S*/\d+ (\d+\.\d+)s")
COUNT = re.compile(r", n=(\d+)")
FINISHED = ("1-0", "0-1", "1/2-1/2")
# The referee's word for how a game ended, and the word in summary.json.
PROBLEMS = {
    "time forfeit": "loss on time",
    "illegal move": "illegal move",
    "abandoned": "crash or disconnect",
    "unterminated": "crash or disconnect",
}


def moment(text):
    """A time from the PGN, such as 2026-01-02T10:00:00 +0000."""
    try:
        return datetime.strptime(text or "", "%Y-%m-%dT%H:%M:%S %z")
    except ValueError:
        return None


def read_game(tags, text):
    """What the report needs of one saved game.

    After every move there is a note by the referee, for example
        {+0.54/7 0.214s, tl=9.986s, n=1286478}
    This is the engine's score and depth, the time the move took by the referee's
    clock, the time left, and the last count of positions the engine printed.
    Moves from the opening file have the note "book". If the engine printed
    nothing, the note ends in "n=0". Then the count is unknown, not zero.
    """
    # For each side: positions, thousandths of a second, moves with a count,
    # moves without one.
    work = {"White": [0, 0, 0, 0], "Black": [0, 0, 0, 0]}
    half_moves = 0
    note = word = ""
    for comment, token in TOKEN.findall(text):
        if token:
            word = token
            if MOVE_NUMBER.match(token):
                if token.endswith("...") and half_moves == 0:
                    half_moves = 1  # this game starts with a move by Black
            elif token not in FINISHED and token != "*":
                half_moves += 1
            continue
        note = comment
        if comment == "book" or half_moves == 0:
            continue
        mine = work["White" if half_moves % 2 else "Black"]
        used, count = USED.match(comment), COUNT.search(comment)
        if used and count and int(count[1]) > 0:
            mine[0] += int(count[1])
            mine[1] += round(1000 * float(used[1]))
            mine[2] += 1
        else:
            mine[3] += 1

    white, black, result = tags.get("White"), tags.get("Black"), tags.get("Result")
    return {
        "round": tags.get("Round"),
        "White": white,
        "Black": black,
        "result": result,
        "winner": {"1-0": white, "0-1": black}.get(result),
        "loser": {"1-0": black, "0-1": white}.get(result),
        "problem": PROBLEMS.get(tags.get("Termination")),
        "note": note.rsplit(", ", 1)[-1],  # the last note also says how the game ended
        "start": moment(tags.get("GameStartTime")),
        "end": moment(tags.get("GameEndTime")),
        "work": work,
        "whole": result is not None and word == result,  # a saved game ends with its result
    }


def read_games(lines):
    """Goes through a PGN file line by line and yields its games in the order
    they were saved, which is the order in which they finished."""
    tags, moves = {}, []
    for line in lines:
        if line.startswith("["):
            if moves:
                yield read_game(tags, " ".join(moves))
                tags, moves = {}, []
            tag = TAG.match(line)
            if tag:
                tags[tag[1]] = tag[2]
        elif line.strip():
            moves.append(line)
    if tags or moves:
        yield read_game(tags, " ".join(moves))


# ---------------------------------------------------------------- counting


def games_that_count(games, sequential):
    """Leaves out the same games as scripts/summarize-match.py and the referee.
    Returns the games that count, how many were left out because they were
    played again, and how many because the other game of the pair is missing.

    If a match is interrupted, the unfinished pair of games is played again, so
    only the last game with the same round and the same White counts. A
    sequential test counts whole pairs only.
    """
    last = {(game["round"], game["White"]): place for place, game in enumerate(games)}
    kept = [game for place, game in enumerate(games) if last[game["round"], game["White"]] == place]
    played_again, alone = len(games) - len(kept), 0
    if sequential:
        finished = Counter(game["round"] for game in kept if game["result"] in FINISHED)
        pairs = [game for game in kept if finished[game["round"]] == 2]
        kept, alone = pairs, len(kept) - len(pairs)
    return kept, played_again, alone


def tally(games, name):
    """Wins, draws, losses and score of the engine with this name."""
    wins = sum(game["winner"] == name for game in games)
    draws = sum(game["result"] == "1/2-1/2" for game in games)
    losses = sum(game["loser"] == name for game in games)
    played = wins + draws + losses
    return {"games": played, "wins": wins, "draws": draws, "losses": losses,
            "score": (wins + draws / 2) / played if played else None}


def problems_in(games, kept):
    """The games that ended in a crash, an illegal move or a loss on time, as a
    list like the one in summary.json."""
    number = {id(game): place for place, game in enumerate(kept, 1)}
    found = [
        {"game": number.get(id(game), "not counted"), "round": game["round"], "kind": game["problem"],
         "engine": game["loser"] or "unknown", "detail": game["note"], "counted": id(game) in number}
        for game in games if game["problem"]
    ]
    return sorted(found, key=lambda problem: not problem["counted"])


def playing_times(games):
    """When the first saved game started, when the last one ended, and the
    pauses in between, when no saved game was being played."""
    spans = sorted((game["start"], game["end"]) for game in games if game["start"] and game["end"])
    if not spans:
        return {"started": None, "ended": None, "seconds": None, "pauses": []}
    pauses, busy_until = [], spans[0][1]
    for start, end in spans:
        if (start - busy_until).total_seconds() > PAUSE:
            pauses.append({"from": busy_until, "to": start})
        busy_until = max(busy_until, end)
    return {"started": spans[0][0], "ended": busy_until,
            "seconds": round((busy_until - spans[0][0]).total_seconds()), "pauses": pauses}


def speeds(games, names, size):
    """How many positions a second each engine searched: in all these games
    together, and in blocks of this size.

    The speed is all the positions an engine counted divided by all the time it
    took for those moves. So a long think weighs more than a quick move.
    """
    def measure(part, name):
        work = [game["work"][side] for game in part for side in ("White", "Black") if game[side] == name]
        positions, thousandths, moves, no_count = [sum(column) for column in zip(*work)] or (0, 0, 0, 0)
        return (1000 * positions / thousandths if thousandths else None), moves, no_count

    blocks = []
    for first in range(0, len(games), size):
        part = games[first:first + size]
        times = playing_times(part)
        blocks.append({"first_game": first + 1, "last_game": first + len(part), "started": times["started"],
                       "ended": times["ended"], "engines": {n: {"speed": measure(part, n)[0]} for n in names}})
    engines = {}
    for name in names:
        overall, moves, no_count = measure(games, name)
        cells = [block["engines"][name] for block in blocks]
        measured = [cell["speed"] for cell in cells if cell["speed"]]
        median = statistics.median(measured) if measured else None
        for cell in cells:
            cell["off_median"] = cell["speed"] / median - 1 if cell["speed"] else None
            cell["marked"] = bool(cell["speed"]) and abs(cell["off_median"]) > TOO_FAR
        engines[name] = {"overall": overall, "median_of_blocks": median, "blocks_measured": len(measured),
                         "blocks_marked": sum(cell["marked"] for cell in cells),
                         "moves_measured": moves, "moves_without_count": no_count}
    return {"unit": "positions per second", "games_in_a_block": size, "engines": engines, "blocks": blocks}


def cautious_end(score, games):
    """For a lopsided score: the end of the error margin that lies nearer to
    "level", in Elo, by a more careful method (a Wilson 95% interval)."""
    z = 1.96
    better = max(score, 1 - score)
    middle = better + z * z / (2 * games)
    spread = z * math.sqrt(better * (1 - better) / games + z * z / (4 * games * games))
    low = (middle - spread) / (1 + z * z / games)
    elo = -400 * math.log10(1 / low - 1)
    return elo if score > 0.5 else -elo


# ---------------------------------------------------------------- the facts


def engine_facts(number, conf, versions):
    """Everything on record about engine 1 or 2, before it plays."""
    noted = versions[f"engine {number}"]
    options = conf.get(f"ENGINE{number}_OPTIONS", "" if conf else None)
    network = None
    if noted.get(f"network {number}"):
        path, _, sha256 = noted[f"network {number}"].partition(" sha256 ")
        network = {"file": path, "sha256": sha256 or None, "bytes": bytes_in(noted.get(f"net {number} size"))}
    elif "EvalFile" in options_in(options):
        network = {"file": options_in(options)["EvalFile"], "sha256": None, "bytes": None}
    commit = noted.get("built from")
    calls_itself = noted.get("reports as")
    return {
        "name": conf.get(f"ENGINE{number}_NAME") or noted.get("name"),
        "program": noted.get("program") or conf.get(f"ENGINE{number}_CMD"),
        "calls_itself": re.sub(r"^id name ", "", calls_itself) if calls_itself else None,
        "sha256": noted.get("sha256"),
        "bytes": bytes_in(noted.get("size")),
        "commit": commit.replace("git commit ", "") if commit else None,
        "options": options,
        "network": network,
        "warning": noted.get("warning"),
    }


def bytes_in(text):
    """The number in "569840 bytes", or None."""
    match = re.match(r"^(\d+) bytes$", text or "")
    return int(match[1]) if match else None


def options_in(text):
    """Engine options as a dictionary, without the "option." that the referee
    wants in front of them."""
    words = [re.sub(r"^option\.", "", word) for word in (text or "").split()]
    return dict(word.split("=", 1) for word in words if "=" in word)


def whole_number(text):
    """A whole number from a settings file, or None."""
    return int(text) if text and re.match(r"^\d+$", text) else None


def facts_of(match, done, spoiled, conf_text, versions_text, summary_text, games, block=BLOCK):
    """All facts about one match. The texts of files that do not exist are None,
    and so is `games` if there is no games.pgn."""
    warnings = []
    conf = read_settings(conf_text or "")
    versions = read_versions(versions_text or "")
    engines = [engine_facts(1, conf, versions), engine_facts(2, conf, versions)]
    summary = {}
    if summary_text is not None:
        try:
            summary = json.loads(summary_text)
        except ValueError:
            summary = None
        if not isinstance(summary, dict):
            # Empty or cut off, for example because the computer went off just then.
            warnings.append("summary.json is there, but it cannot be read. To write it again from the saved games: "
                            f"python3 scripts/summarize-match.py results/{match}")
            summary = {}
    for engine, name in zip(engines, ("engine1", "engine2")):
        engine["name"] = engine["name"] or summary.get(name)
    names = [engine["name"] for engine in engines]
    if None in names:
        raise CannotReport("neither match.conf nor summary.json says which engines played")

    # The games. A match that is being played may be in the middle of saving one.
    saved = list(games or [])
    being_saved = bool(saved) and not saved[-1]["whole"]
    if being_saved:
        saved.pop()
    cut_off = sum(not game["whole"] for game in saved)
    if cut_off:
        warnings.append(f"Cut off, although more games follow in games.pgn: {many(cut_off, 'saved game')}.")
    sequential = bool(conf.get("SPRT"))
    kept, played_again, alone = games_that_count(saved, sequential)
    count = tally(kept, names[0])
    seen = problems_in(saved, kept)

    if summary:
        result = {"from": "summary.json", "games": summary.get("games_played")}
        for key in ("wins", "draws", "losses", "score", "elo", "elo_low", "elo_high"):
            result[key] = summary.get(key)
        problems = summary.get("problems")
        result["elo_text"] = elo_text(summary)
        if games is None:
            warnings.append("There is no games.pgn, so summary.json could not be checked.")
        else:
            warnings += disagreements(result, count, problems, seen)
    else:
        result = {"from": "the saved games, counted by this script", **count,
                  "elo": None, "elo_low": None, "elo_high": None, "elo_text": None}
        problems = seen
        if done:
            warnings.append("The match is marked DONE but has no usable summary.json. This script counted the saved "
                            "games itself. scripts/summarize-match.py makes the missing file.")
    agrees = summary.get("matches_referee_count")
    if agrees is False:
        warnings.append("The count of the saved games does not agree with the referee's own count. Do not trust "
                        "this result until that is explained (see summary.md).")
    result["elo_cautious_end"] = None
    if None not in (result["elo"], result["score"], result["games"]):
        fewer_points = min(result["score"], 1 - result["score"]) * result["games"]
        if fewer_points < LOPSIDED:
            result["elo_cautious_end"] = cautious_end(result["score"], result["games"])
    result["sprt"] = summary.get("sprt")

    settings_file, _, commit = (versions.get("settings") or "").partition(" at git commit ")
    book, _, book_sha256 = (versions.get("openings") or "").partition(" sha256 ")
    rounds = whole_number(conf.get("ROUNDS"))
    return {
        "match": match,
        "status": "spoiled" if spoiled is not None else "finished" if done else "not finished",
        "spoiled_because": " ".join(spoiled.split()) if spoiled is not None else None,
        "warnings": warnings,
        "tested": what_was_tested(engines, sequential),
        "settings": {
            "engines": engines,
            "time_control": conf.get("TC"),
            "games_planned": 2 * rounds if rounds else summary.get("games_expected"),
            "games_saved": len(saved),
            "games_played_again": played_again,
            "games_without_their_pair": alone,
            "game_being_saved": being_saved,
            "openings": rounds,
            "opening_file": conf.get("BOOK") or book or None,
            "opening_file_sha256": book_sha256 or None,
            "seed": whole_number(conf.get("SEED")),
            "games_at_once": whole_number(conf.get("CONCURRENCY")),
            "sprt": conf.get("SPRT"),
            **playing_times(saved),
            "settings_file": settings_file or None,
            "settings_commit": commit or None,
            "purpose": purpose_in(conf_text or ""),
            "referee": versions.get("referee"),
            "computer": versions.get("computer"),
        },
        "result": result,
        "problems": {"list": problems, "count_agrees_with_referee": agrees},
        "speed": speeds(kept, names, block),
        "kind_of_gain": None,
    }


def disagreements(result, count, problems, seen):
    """Compares summary.json with the saved games. One text for each difference."""
    found = []
    same = all(result[key] == count[key] for key in ("games", "wins", "draws", "losses"))
    if same and result["score"] is not None and count["score"] is not None:
        same = abs(result["score"] - count["score"]) < 1e-9
    if not same:
        found.append(f"summary.json and the saved games do not agree. summary.json: {score_line(result)}. "
                     f"Counted from the saved games: {score_line(count)}. The numbers below are those of "
                     "summary.json. Do not trust them until this is explained.")

    def in_short(problem):
        place = f"game {problem.get('game')}" if problem.get("counted", True) else "a game that does not count"
        return f"{problem.get('kind')} by {problem.get('engine')} in {place} (round {problem.get('round')})"

    ours, theirs = Counter(map(in_short, seen)), Counter(map(in_short, problems or []))
    for text in ours - theirs:
        found.append(f"The saved games show a problem that is not in summary.json: {text}.")
    for text in theirs - ours:
        found.append(f"summary.json lists a problem that the saved games do not show: {text}.")
    return found


def make_of(engine):
    """"Tal", "Stockfish" or None, by what the program calls itself."""
    calls_itself = engine["calls_itself"] or engine["name"]
    return next((make for make in HOW_IT_COUNTS if calls_itself.startswith(make)), None)


def dial_of(engine):
    """The rating that Stockfish was told to play at, or None."""
    options = options_in(engine["options"])
    limited = make_of(engine) == "Stockfish" and options.get("UCI_LimitStrength") == "true"
    return options.get("UCI_Elo") if limited else None


def what_was_tested(engines, sequential):
    """One plain sentence, worked out from the settings."""
    first, second = engines
    ending = ""
    if sequential:
        ending = ", in a sequential test (SPRT): one that stops as soon as the evidence is strong enough"
    same_program = first["program"] == second["program"]
    if first["sha256"] and second["sha256"]:
        same_program = first["sha256"] == second["sha256"]

    if not same_program:
        def called(engine):
            if dial_of(engine):
                return (f"{engine['calls_itself'] or 'Stockfish'} with its strength dial (`UCI_Elo`) set to "
                        f"{dial_of(engine)}")
            with_network = f", with the neural network `{engine['network']['file']}`," if engine["network"] else ""
            if make_of(first) == make_of(second):
                return f"`{engine['name']}` (the program `{engine['program']}`{with_network.rstrip(',')})"
            return f"`{engine['name']}`{with_network}"
        return f"This match tested {called(first)} against {called(second)}{ending}."

    options = [options_in(engine["options"]) for engine in engines]
    different = [name for name in {**options[0], **options[1]} if options[0].get(name) != options[1].get(name)]
    if not different:
        return f"This match tested one program against itself with the same options on both sides{ending}."

    def with_options(engine, mine):
        parts = []
        if "EvalFile" in different:
            parts.append(f"neural network `{mine['EvalFile']}`" if "EvalFile" in mine else "no network set")
        others = " ".join(f"{name}={mine[name]}" for name in different if name in mine and name != "EvalFile")
        if others:
            parts.append(f"`{others}`")
        elif set(different) != {"EvalFile"}:
            parts.append("the program's defaults")
        return f"`{engine['name']}` ({', '.join(parts)})"
    return (f"This match tested one program against itself with different settings: {with_options(first, options[0])} "
            f"against {with_options(second, options[1])}{ending}.")


# ---------------------------------------------------------------- the words


def paragraph(text, first="", others=""):
    """Breaks a text into lines as long as the others in RESULTS.md."""
    # A line that begins with "12." or "-" would become a list in Markdown, so
    # keep such a word on the same line as the word before it.
    text = re.sub(r" (?=(?:\d+[.)]|[-+*#>|=]+)(?: |$))", "\u00a0", " ".join(text.split()))
    return textwrap.fill(text, WIDTH, initial_indent=first, subsequent_indent=others,
                         break_long_words=False, break_on_hyphens=False).replace("\u00a0", " ")


def bullet(text):
    return paragraph(text, "- ", "  ")


def table(head, rows):
    lines = ["| " + " | ".join(str(cell).replace("|", "\\|") for cell in line) + " |" for line in [head] + rows]
    return "\n".join([lines[0], "|" + "---|" * len(head)] + lines[1:])


def known(value, form="{}"):
    """The value in this form, or "not recorded"."""
    return "not recorded" if value is None else form.format(value)


def many(count, one, more=None):
    """"1 game", "20 games", "not recorded games"."""
    return f"{known(count, '{:,}')} {one if count == 1 else more or one + 's'}"


def listed(parts):
    """"a", "a and b", "a, b and c"."""
    return " and ".join(filter(None, [", ".join(parts[:-1]), parts[-1]])) if parts else ""


def percent(score):
    return known(None if score is None else 100 * score, "{:.1f}%")


def signed(elo):
    """+330, -12 or 0."""
    return re.sub(r"^[+-]0$", "0", f"{elo:+.0f}")


def score_line(result):
    return (f"{many(result['wins'], 'win')}, {many(result['draws'], 'draw')}, "
            f"{many(result['losses'], 'loss', 'losses')} in {many(result['games'], 'game')}, "
            f"{percent(result['score'])}")


def elo_text(summary):
    """The Elo difference and its error margin in the words of RESULTS.md. In
    summary.json an empty (null) value means that it is infinite."""
    if any(key not in summary for key in ("elo", "elo_low", "elo_high")):
        return None
    if summary["elo"] is None:
        return "cannot be measured (one side won every game)"
    low = "below measuring" if summary["elo_low"] is None else signed(summary["elo_low"])
    high = "beyond measuring" if summary["elo_high"] is None else signed(summary["elo_high"])
    return f"{signed(summary['elo'])} (95% interval {low} to {high})"


def clock(time, with_date=False):
    return known(time and (f"{time.day} {time:%b} " if with_date else "") + f"{time:%H:%M}")


def long_date(time):
    return f"{time.day} {time:%B %Y}"


def duration(seconds):
    """A length of time in words, rounded to minutes."""
    minutes = round(seconds / 60)
    if minutes < 2:
        return many(round(seconds), "second")
    hours, minutes = divmod(minutes, 60)
    return " ".join(filter(None, [hours and many(hours, "hour"), minutes and many(minutes, "minute")]))


def report(facts, speed_only=False):
    """The section for RESULTS.md."""
    settings, status = facts["settings"], facts["status"]
    ended = {"finished": "", "not finished": ": NOT FINISHED", "spoiled": ": SPOILED"}[status]
    parts = [f"### `{facts['match']}`{ended}"]
    if status == "not finished":
        planned = known(settings["games_planned"], "{:,}")
        parts.append(paragraph(f"**NOT FINISHED. So far {known(facts['result']['games'], '{:,}')} of "
                               f"{'at most ' if settings['sprt'] else ''}{planned} games. "
                               "Nothing below is a result yet.**"))
    if status == "spoiled":
        parts.append(paragraph("**SPOILED. This match can never have a result. Nothing below is one.** The file "
                               f"SPOILED says: \"{facts['spoiled_because']}\""))
    parts += [paragraph(f"**WARNING:** {warning}") for warning in facts["warnings"]]
    if not speed_only:
        parts += [paragraph(facts["tested"]), *settings_part(facts), *result_part(facts), *problems_part(facts)]
    parts += speed_part(facts)
    if not speed_only:
        parts.append("Kind of gain: code change / training / measurement only **[TO FILL IN: keep one]**")
    return "\n\n".join(parts)


def settings_part(facts):
    settings = facts["settings"]
    engines = settings["engines"]
    code = "`{}`".format

    def row(title, cell):
        return [title] + [cell(engine) for engine in engines]

    def commit(engine):
        # Only programs of this project come with the commit they were built from.
        ours = engine["program"] and not engine["program"].startswith("/")
        return code(engine["commit"][:12]) if engine["commit"] else "not recorded" if ours else "not our program"

    def options(engine):
        if engine["options"] is None:
            return "not recorded"
        words = " ".join(f"{name}={value}" for name, value in options_in(engine["options"]).items())
        return code(words) if words else "none set"

    def network(engine):
        if not engine["network"]:
            return "none set"
        return f"`{engine['network']['file']}`, sha256 {known(engine['network']['sha256'], '`{}`')}"

    def size(*files):
        """The bytes of all these files together."""
        sizes = [file["bytes"] for file in files]
        return known(None if None in sizes else sum(sizes), "{:,} bytes")

    rows = [
        row("Name in this match", lambda e: code(e["name"])),
        row("Program", lambda e: known(e["program"], "`{}`")),
        row("Calls itself", lambda e: known(e["calls_itself"])),
        row("Built from git commit", commit),
        row("Fingerprint of the file (start of its sha256)", lambda e: known(e["sha256"] and e["sha256"][:12], "`{}`")),
        row("Options", options),
    ]
    if any(engine["network"] for engine in engines):
        rows.append(row("Neural network", network))
    # The first matches have no sizes on record.
    if any(engine["bytes"] for engine in engines):
        rows.append(row("Size of the program", size))
        if any(engine["network"] for engine in engines):
            # Stockfish has networks too, but they are inside its program file.
            rows.append(row("Size of the network file",
                            lambda e: size(e["network"]) if e["network"] else "no network file"))
            rows.append(row("Size of both together", lambda e: size(e, e["network"]) if e["network"] else size(e)))
    if any(engine["warning"] for engine in engines):
        rows.append(row("Warning when it was loaded", lambda e: e["warning"] or "none"))

    time_control = known(settings["time_control"])
    base = re.match(r"^([\d.]+)\+([\d.]+)$", time_control)
    if base:
        time_control += f" (each side starts with {base[1]} seconds and gets {base[2]} more per move)"
    planned = known(settings["games_planned"], "{:,}")
    games = (f"Games: {'at most ' if settings['sprt'] else ''}{planned} planned, "
             f"{known(facts['result']['games'], '{:,}')} played, {known(settings['games_at_once'])} at a time.")
    for left_out, why in ((settings["games_played_again"], "played again after an interruption"),
                          (settings["games_without_their_pair"], "the other game of the pair is missing")):
        if left_out:
            games += f" Not counted: {many(left_out, 'more saved game')} ({why})."
    if settings["game_being_saved"]:
        games += " Not counted: one game that was just being saved."
    where = known(settings["settings_file"], "`{}`")
    if settings["settings_file"]:
        commit_of_file = settings["settings_commit"]
        where += f" at git commit {known(commit_of_file and commit_of_file[:12], '`{}`')}"
    where += f". It says: \"{settings['purpose']}\"" if settings["purpose"] else "."
    lines = [f"Time control: {time_control}."]
    if settings["sprt"]:
        lines.append(f"Sequential test (SPRT): `{settings['sprt']}`. The referee looks at the evidence after every "
                     "pair of games and stops as soon as it is strong enough, for or against.")
    lines += [
        games,
        f"Openings: {'up to ' if settings['sprt'] else ''}{known(settings['openings'], '{:,}')} from "
        f"{known(settings['opening_file'], '`{}`')}, picked with random seed {known(settings['seed'])} (the same seed "
        "picks the same ones again), each played twice with colours swapped.",
        when_played(settings),
        f"Settings file: {where}",
        f"Referee: {known(settings['referee'])}. Computer: {known(settings['computer'])}.",
    ]
    return ["**Settings**", table(["", "Engine 1", "Engine 2"], rows), "\n".join(map(bullet, lines))]


def when_played(settings):
    start, end = settings["started"], settings["ended"]
    if not start:
        return "Played: not recorded."
    same_day = start.date() == end.date()
    until = f" to {clock(end)}" if same_day else f", to {long_date(end)}, {clock(end)}"
    text = f"Played {long_date(start)}, {clock(start)}{until}: {duration(settings['seconds'])}"
    if not settings["pauses"]:
        return text + ", without a pause of more than a minute."
    pauses = [f"{clock(p['from'], not same_day)} to {clock(p['to'], not same_day)}" for p in settings["pauses"]]
    lost = duration(sum((p["to"] - p["from"]).total_seconds() for p in settings["pauses"]))
    return f"{text}, of which {lost} without a game ({listed(pauses)})."


def result_part(facts):
    settings, result = facts["settings"], facts["result"]
    first, second = settings["engines"]
    against_other = make_of(first) == "Tal" and make_of(second) != "Tal"
    who = "Tal" if against_other else f"`{first['name']}`"
    dial, program = dial_of(second), second["calls_itself"] or "Stockfish"
    opponent = f"{program} set to {dial}" if dial else f"`{second['name']}`"
    time_control = known(settings["time_control"])
    count = (f"{many(result['wins'], 'win')}, {many(result['draws'], 'draw')} and "
             f"{many(result['losses'], 'loss', 'losses')} in {many(result['games'], 'game')}")

    if facts["status"] != "finished" and not result["games"]:
        return ["**Result**", "No finished game has been saved yet."]
    if facts["status"] != "finished":
        text = (f"Not a result, only a count of the games so far: {who} has {count} against {opponent} at time control "
                f"{time_control}, which is {percent(result['score'])}. Source: {result['from']}. Elo difference: "
                f"{known(result['elo_text'])}.")
        if settings["sprt"]:
            text += " Verdict of the sequential test (SPRT): not recorded."
        return ["**Result**", paragraph(text)]

    text = f"**{who} scored {percent(result['score'])} against {opponent} at time control {time_control}**: {count}. "
    text += f"Elo difference (the score turned into a strength gap): {known(result['elo_text'])}."
    if dial:
        text += f" The {dial} is the number on Stockfish's own dial, not a human rating."
    if result["elo_cautious_end"] is not None:
        end = "lower" if result["score"] > 0.5 else "upper"
        text += (f" With a score this lopsided, the {end} end of that interval is too confident: a more cautious "
                 f"method (a Wilson interval) puts it near {signed(result['elo_cautious_end'])}.")
    if against_other:
        head, players = ["Match", "Opponent"], [f"{program}, `UCI_Elo` {dial}" if dial else opponent]
    else:
        head, players = ["Match", "First engine", "Second engine"], [f"`{first['name']}`", f"`{second['name']}`"]
    row = [f"`{facts['match']}`", *players, time_control, known(result["games"], "{:,}"),
           " / ".join(known(result[key]) for key in ("wins", "draws", "losses")), percent(result["score"]),
           # By the plan (matches/README.md) the Elo figure of a sequential test is
           # not quoted as the size of a gain. `sequential_part` says why.
           "not quoted" if settings["sprt"] else known(result["elo_text"])]
    parts = ["**Result**", paragraph(text),
             table(head + ["Time", "Games", "W / D / L", "Score", "Elo difference"], [row])]
    if settings["sprt"]:
        parts.append(sequential_part(settings["sprt"], result["sprt"], facts["problems"]["list"]))
    return parts


def sequential_part(setting, sprt, problems):
    """What a sequential test said, and what that does and does not mean."""
    chosen = options_in(setting)
    not_quoted = ("Do not quote the Elo difference above as the size of the gain. A test that stops as soon as it is "
                  "convinced tends to stop on a lucky run.")
    if not sprt:
        lines = ["**Sequential test (SPRT): NO DECISION.** The referee printed no evidence score.", not_quoted]
        return "\n".join(map(bullet, lines))
    # The referee has three scales. Only "logistic" is the Elo used everywhere else.
    model = chosen.get("model", "normalized")
    unit = "Elo" if model == "logistic" else f"Elo on the \"{model}\" scale"
    gain = f"a gain of {sprt['elo1']:g} {unit}"
    no_gain = "no gain at all" if sprt["elo0"] == 0 else f"a gain of {sprt['elo0']:g} {unit}"

    def by_luck(name):
        return f"about {100 * float(chosen[name]):g} times in 100" if name in chosen else "now and then"
    meaning = {
        "PASS": f"these games fit {gain} much better than {no_gain}, but that does not say how big the gain is, and "
                f"a change that brings {no_gain} would still pass a test like this {by_luck('alpha')}.",
        "FAIL": f"these games fit {no_gain} much better than {gain}, but that does not prove that the change is "
                f"useless or harmful, and one that brings {gain} would still fail a test like this {by_luck('beta')}.",
        "NO DECISION": "the games ran out before the evidence was strong enough either way, so the change is not shown "
                       "to be better, but it is not shown to be useless either.",
    }.get(sprt["verdict"], "not recorded.")
    lines = [
        f"**Sequential test (SPRT): {sprt['verdict']}.** The evidence score (log-likelihood ratio, LLR) is "
        f"{sprt['llr']:.2f}. {sprt['upper']:.2f} or more is a pass, {sprt['lower']:.2f} or less a fail.",
        f"In plain words: {meaning}",
        not_quoted,
    ]
    if problems and sprt["verdict"] == "PASS":
        lines.append("There are problem games, listed below. The rules in `matches/README.md` say when a PASS does not "
                     "count because of them.")
    return "\n".join(map(bullet, lines))


def problems_part(facts):
    problems, agrees = facts["problems"]["list"], facts["problems"]["count_agrees_with_referee"]
    parts = ["**Problems** (crashes, illegal moves, losses on time, disconnects, stalls)"]
    if problems is None:
        parts.append("Not recorded.")
    elif not problems:
        parts.append("None.")
    else:
        names = [engine["name"] for engine in facts["settings"]["engines"]]
        lines = []
        for name in names + sorted({problem["engine"] for problem in problems} - set(names)):
            kinds = Counter(problem["kind"] for problem in problems if problem["engine"] == name)
            plural = {"loss on time": "losses on time", "crash or disconnect": "crashes, disconnects or stalls"}
            texts = [many(n, kind, plural.get(kind)) for kind, n in kinds.most_common()]
            lines.append(bullet(f"`{name}`: {listed(texts) or 'none'}."))
        parts.append("\n".join(lines))
        parts.append(table(["Game", "Round", "Engine", "What happened", "Referee's note"], [
            [p["game"], p["round"], f"`{p['engine']}`", p["kind"], p["detail"]] for p in problems]))
        parts.append(paragraph("In the score, each of these games is a loss for the engine named"
                               + (", except those not counted." if any(not p.get("counted", True) for p in problems)
                                  else ".")))
    if facts["status"] == "not finished" and agrees is None:
        parts.append(paragraph("Whether our count agrees with the referee's is checked when the match is over."))
    else:
        parts.append(paragraph({
            True: "Our count of the saved games agrees with the referee's own count.",
            False: "**Our count of the saved games DOES NOT AGREE with the referee's own count.**",
        }.get(agrees, "Whether our count agrees with the referee's own count: not recorded.")))
    return parts


def speed_part(facts):
    speed = facts["speed"]
    engines, blocks = speed["engines"], speed["blocks"]
    names = list(engines)
    title = "**Speed check: was the laptop quiet?**"
    if not any(engines[name]["overall"] for name in names):
        return [title, paragraph("Not measured: there is no game yet with a count of positions in it.")]

    def in_millions(value, name):
        """Millions a second, with at least three figures that mean something."""
        size = math.floor(math.log10(engines[name]["overall"] / 1e6))
        return f"{value / 1e6:.{max(2, 2 - size)}f}"

    def cell(block, name, with_percent=True):
        mine = block["engines"][name]
        if not mine["speed"]:
            return "not measured"
        text = in_millions(mine["speed"], name)
        if with_percent:
            text += f" ({100 * mine['off_median']:+.1f}%)" if mine["marked"] else ""
        return f"**{text}**" if mine["marked"] else text

    def games_in(block):
        first, last = block["first_game"], block["last_game"]
        return f"{first:,} to {last:,}" if last > first else f"{first:,}"

    def row(block):
        count = block["last_game"] - block["first_game"] + 1
        few = f" (only {count})" if count < speed["games_in_a_block"] else ""
        played = f"{clock(block['started'], with_dates)} to {clock(block['ended'], with_dates)}"
        return [games_in(block) + few, played] + [cell(block, name) for name in names]

    def total(key):
        return [in_millions(engines[name][key], name) if engines[name][key] else "not measured" for name in names]

    parts = [title, paragraph(
        "Millions of positions searched per second: all the positions an engine counted, divided by all the time it "
        f"took. One block is {speed['games_in_a_block']} games, in the order they finished. Bold: more than "
        f"{100 * TOO_FAR:.0f}% away from the median (the middle value) of that engine's blocks.")]
    times = facts["settings"]
    with_dates = bool(times["started"]) and times["started"].date() != times["ended"].date()
    shown = blocks
    if len(blocks) > MOST_ROWS:
        for name in names:
            parts.append(paragraph(f"`{name}`, all {len(blocks)} blocks in order: "
                                   + ", ".join(cell(block, name, with_percent=False) for block in blocks) + "."))
        parts.append(paragraph("The table shows only the marked blocks."))
        shown = [block for block in blocks if any(block["engines"][name]["marked"] for name in names)]
    rows = [row(block) for block in shown]
    rows.append([f"All {blocks[-1]['last_game']:,} together", ""] + total("overall"))
    rows.append(["Median of the blocks", ""] + total("median_of_blocks"))
    parts.append(table(["Games", "Played"] + [f"`{name}`" for name in names], rows))

    marks = [f"{engines[name]['blocks_marked']} of {engines[name]['blocks_measured']} for `{name}`" for name in names]
    text = "Marked blocks: none."
    if any(engines[name]["blocks_marked"] for name in names):
        text = f"Marked blocks: {listed(marks)}."
        both = [block for block in blocks if all(block["engines"][name]["marked"] for name in names)
                and len({block["engines"][name]["off_median"] > 0 for name in names}) == 1]
        if both:
            where = f" (games {listed([games_in(block) for block in both])})" if len(both) <= 5 else ""
            text += (f" In {many(len(both), 'block')}{where} both engines are marked in the same direction. They play "
                     "the same games on the same laptop, so either can be the cause.")
    makes = set(map(make_of, facts["settings"]["engines"]))
    missing = [TWO_CAUSES] + [text for make, text in HOW_IT_COUNTS.items() if make in makes]
    for name in names:
        lost, moves = engines[name]["moves_without_count"], engines[name]["moves_measured"]
        if lost:
            missing.append(f"Left out: {lost:,} of the {lost + moves:,} moves of `{name}`, for which it printed no "
                           "count at all.")
    if len(makes) == 2:
        missing.append("The two programs count in their own ways, so compare each column only with itself.")
    parts.append("\n".join(bullet(line) for line in [
        text, f"What this means for the result: {speed_meaning(speed)}",
        f"What could not be measured: {' '.join(missing)}"]))
    return parts


def speed_meaning(speed):
    """What the speeds say about trusting the result, in one sentence. The
    numbers cannot show more than this, so neither does the sentence."""
    if len(speed["blocks"]) == 1:
        return ("there is only one block, so there is nothing to compare it with, and this check cannot say whether "
                "the speed changed during the match.")
    if any(engine["blocks_marked"] for engine in speed["engines"].values()):
        return ("the speed was not steady, and if the laptop was the cause, parts of this match were in effect played "
                "with more or less thinking than the rest, which the error margin of the score does not cover.")
    return (f"no block is more than {100 * TOO_FAR:.0f}% off, so nothing here speaks against the result, but a "
            "slowdown that lasted the whole match would show only as a lower total than in other matches of the same "
            "program.")


# ---------------------------------------------------------------- the self-test

TEST_CONF = """\
# Made-up match: does the self-test work? It is not a
# real match. Saved to git before the match is played.
# Do not edit afterwards.
#
# A second paragraph.
MATCH_ID=made-up
ENGINE1_NAME=Tal-x
ENGINE1_CMD=builds/tal-x
ENGINE1_OPTIONS="option.Hash=32 option.EvalFile=nets/x.talnet"
ENGINE2_NAME=Fish-1500   # a remark
ENGINE2_CMD=stockfish
ENGINE2_OPTIONS="option.UCI_LimitStrength=true option.UCI_Elo=1500"
TC=10+0.1
ROUNDS=3
CONCURRENCY=2
SEED=7
BOOK=openings/some.pgn
"""
TEST_VERSIONS = """\
match:        made-up
started:      2026-01-02 23:58:00 UTC
settings:     matches/made-up.conf at git commit 0123456789abcdef
engine 1:     Tal-x
  program:    builds/tal-x
  reports as: id name Tal 0.0.1
  sha256:     aaaaaaaaaaaaaaaa
  size:       1000000 bytes
  network 1:  nets/x.talnet sha256 bbbbbbbbbbbbbbbb
  net 1 size: 234567 bytes
  built from: git commit fedcba9876543210
engine 2:     Fish-1500
  program:    /somewhere/stockfish
  reports as: id name Stockfish 19
  sha256:     cccccccccccccccc
  size:       99771448 bytes
referee:      fastchess 1.8.3
"""


def made_up_game(place, white, result, start, end, moves, ending="normal"):
    black = "Fish-1500" if white == "Tal-x" else "Tal-x"
    return (f'[Event "x"]\n[Round "{place}"]\n[White "{white}"]\n[Black "{black}"]\n[Result "{result}"]\n'
            f'[GameStartTime "2026-01-0{start} +0000"]\n[GameEndTime "2026-01-0{end} +0000"]\n'
            f'[Termination "{ending}"]\n\n{moves} {result}\n\n')


# Tal-x wins, wins on time (first try, played again after a pause), wins, draws,
# and one more game is just being saved.
TEST_GAMES = "".join([
    made_up_game(1, "Tal-x", "1-0", "2T23:58:00", "2T23:58:30",
                 "1. e4 {book} e5 {book} 2. Nf3 {+0.10/7 0.500s, tl=9.600s, n=2000000}\n"
                 "Nc6 {-0.10/9 1.000s, tl=9.100s, n=300000} 3. Bb5 {+M1/2 0.000s, tl=9.700s, n=54, White mates}"),
    made_up_game(1, "Fish-1500", "0-1", "2T23:58:00", "2T23:58:50",
                 "1. d4 {book} 1... d5 {-0.20/8 0.250s, tl=9.850s, n=1000000}\n"
                 "2. c4 {+0.20/9 9.950s, tl=-0.007s, n=2985000, White loses on time (7ms overrun)}", "time forfeit"),
    made_up_game(1, "Fish-1500", "0-1", "3T00:10:00", "3T00:10:40",
                 "1. d4 {book} d5 {-0.20/8 0.250s, tl=9.850s, n=1500000}\n"
                 "2. c4 {/0 0.393s, tl=0.000s, n=0, Black mates}"),
    made_up_game(2, "Tal-x", "1/2-1/2", "3T00:10:41", "3T00:11:00",
                 "1. e4 {0.00/8 0.250s, tl=9.850s, n=500000} e5 {0.00/9 1.000s, tl=9.100s, n=300000, "
                 "Draw by 3-fold repetition}"),
    made_up_game(2, "Fish-1500", "1-0", "3T00:10:41", "3T00:11:30", "1. e4 {+0.10/9 1.0")[:-7],
])
TEST_SUMMARY = {
    "engine1": "Tal-x", "engine2": "Fish-1500", "games_played": 3, "wins": 2, "draws": 1, "losses": 0,
    "problems": [{"game": "not counted", "round": "1", "kind": "loss on time", "engine": "Fish-1500",
                  "detail": "White loses on time (7ms overrun)", "counted": False}],
    "score": 2.5 / 3, "elo": 279.6, "elo_low": 12.4, "elo_high": None, "matches_referee_count": True,
}


def self_test():
    """Tries the reading and counting on a tiny made-up match. Returns 0 if all
    is well and 1 if not."""
    wrong = []

    def check(what, found, wanted):
        if found != wanted:
            wrong.append(f"{what}: found {found!r}, wanted {wanted!r}")

    conf = read_settings(TEST_CONF)
    check("a setting in quotes", conf["ENGINE1_OPTIONS"], "option.Hash=32 option.EvalFile=nets/x.talnet")
    check("a setting with a remark", conf["ENGINE2_NAME"], "Fish-1500")
    check("the purpose", purpose_in(TEST_CONF), "Made-up match: does the self-test work? It is not a real match.")
    versions = read_versions(TEST_VERSIONS)
    check("versions, plain line", versions["referee"], "fastchess 1.8.3")
    check("versions, engine line", versions["engine 1"]["network 1"], "nets/x.talnet sha256 bbbbbbbbbbbbbbbb")

    games = list(read_games(TEST_GAMES.splitlines(keepends=True)))
    check("games in the file", len(games), 5)
    check("whole games", [game["whole"] for game in games], [True, True, True, True, False])
    check("work of White", games[0]["work"]["White"], [2000054, 500, 2, 0])
    check("work of Black", games[0]["work"]["Black"], [300000, 1000, 1, 0])
    check("a move without a count", games[2]["work"]["White"], [0, 0, 0, 1])
    black_starts = read_game({}, "1... e5 {0.00/8 0.250s, tl=9.8s, n=5} 2. d4 {0.00/8 0.100s, tl=9.8s, n=7} *")
    check("a game that Black starts", black_starts["work"], {"White": [7, 100, 1, 0], "Black": [5, 250, 1, 0]})
    whole = games[:4]
    kept, played_again, alone = games_that_count(whole, False)
    check("the game that was played again", ([id(game) for game in kept], played_again, alone),
          ([id(whole[place]) for place in (0, 2, 3)], 1, 0))
    check("whole pairs only", [len(games_that_count(whole, True)[0]), *games_that_count(whole, True)[1:]], [2, 1, 1])
    check("the tally", tally(kept, "Tal-x"), {"games": 3, "wins": 2, "draws": 1, "losses": 0, "score": 2.5 / 3})
    check("the problems", problems_in(whole, kept), TEST_SUMMARY["problems"])
    times = playing_times(whole)
    check("the time it took", (times["seconds"], len(times["pauses"])), (780, 1))

    speed = speeds(kept, ["Tal-x", "Fish-1500"], 1)
    tal, fish = speed["engines"]["Tal-x"], speed["engines"]["Fish-1500"]
    check("overall speed", (round(tal["overall"]), round(fish["overall"])), (4000054, 300000))
    check("median", round(tal["median_of_blocks"]), 4000108)
    check("marked blocks", [block["engines"]["Tal-x"]["marked"] for block in speed["blocks"]], [False, True, True])
    check("blocks without a count", (fish["blocks_measured"], fish["moves_without_count"]), (2, 1))

    def facts(summary, done=True, spoiled=None, conf=TEST_CONF, versions=TEST_VERSIONS, pgn=TEST_GAMES):
        text = json.dumps(summary) if isinstance(summary, dict) else summary
        return facts_of("made-up", done, spoiled, conf, versions, text,
                        list(read_games(pgn.splitlines(keepends=True))), block=1)
    good = facts(TEST_SUMMARY)
    text = " ".join(report(good).split())
    check("warnings", good["warnings"], [])
    for part in ("**Tal scored 83.3% against Stockfish 19 set to 1500 at time control 10+0.1**: 2 wins, 1 draw and "
                 "0 losses in 3 games.", "+280 (95% interval +12 to beyond measuring)", "sha256 `bbbbbbbbbbbbbbbb`",
                 "| Size of the program | 1,000,000 bytes | 99,771,448 bytes |",
                 "| Size of the network file | 234,567 bytes | no network file |",
                 "| Size of both together | 1,234,567 bytes | 99,771,448 bytes |",
                 "| `made-up` | Stockfish 19, `UCI_Elo` 1500 | 10+0.1 | 3 | 2 / 1 / 0 | 83.3% | +280 (95% ",
                 "of which 11 minutes without a game (2 Jan 23:58 to 3 Jan 00:10)", "**6.00 (+50.0%)**",
                 "| 2 | 3 Jan 00:10 to 3 Jan 00:10 |", "`Fish-1500`: 1 loss on time.",
                 "agrees with the referee's own count",
                 "Kind of gain: code change / training / measurement only"):
        check(f"the section says {part!r}", part in text, True)
    check("the JSON can be read back", json.loads(as_json([good]))[0]["result"]["wins"], 2)
    without = "\n".join(line for line in TEST_VERSIONS.splitlines() if "size:" not in line)
    check("a record without sizes", "Size" in report(facts(TEST_SUMMARY, versions=without)), False)
    text = report(facts(TEST_SUMMARY, versions=TEST_VERSIONS.replace("  net 1 size: 234567 bytes\n", "")))
    check("one size is missing", ["| Size of the network file | not recorded | no network file |" in text,
                                  "| Size of both together | not recorded | 99,771,448 bytes |" in text], [True, True])

    bad = facts({**TEST_SUMMARY, "wins": 3, "problems": []})
    check("two disagreements", [warning.split(".")[0] for warning in bad["warnings"]],
          ["summary", "The saved games show a problem that is not in summary"])
    check("a warning line", "**WARNING:** summary.json and the saved games do not agree." in report(bad), True)
    for broken in ("", '{"wins": 2', "[]", "null"):
        check(f"a summary.json that says {broken!r}", facts(broken)["warnings"][0], "summary.json is there, but it "
              "cannot be read. To write it again from the saved games: python3 scripts/summarize-match.py "
              "results/made-up")
    check("not finished", report(facts(None, done=False)).splitlines()[0], "### `made-up`: NOT FINISHED")
    check("spoiled", report(facts(None, spoiled="A network\nis gone.")).splitlines()[0], "### `made-up`: SPOILED")
    sprt = {"verdict": "PASS", "llr": 2.96, "lower": -2.94, "upper": 2.94, "elo0": 0.0, "elo1": 10.0}
    conf = TEST_CONF + 'SPRT="elo0=0 elo1=10 alpha=0.05 beta=0.05 model=logistic"\n'
    for verdict in (sprt, None):
        text = " ".join(report(facts({**TEST_SUMMARY, "sprt": verdict}, conf=conf)).split())
        check("no Elo figure in the table", "| 3 | 2 / 1 / 0 | 83.3% | not quoted |" in text, True)
        check("the reason for that", "Do not quote the Elo difference above as the size of the gain. A test that "
              "stops as soon as it is convinced tends to stop on a lucky run." in text, True)
    check("a sequential test without evidence", "**Sequential test (SPRT): NO DECISION.**" in text, True)
    text = " ".join(report(facts({**TEST_SUMMARY, "sprt": sprt}, conf=conf)).split())
    check("a sequential test", "**Sequential test (SPRT): PASS.** The evidence score (log-likelihood ratio, LLR) is "
          "2.96. 2.94 or more is a pass, -2.94 or less a fail." in text, True)
    check("its meaning", "a gain of 10 Elo much better than no gain at all" in text, True)
    check("a pass with a problem game", "There are problem games, listed below." in text, True)

    text = report(facts(TEST_SUMMARY, conf=None))
    check("no settings file", "| Options | not recorded | not recorded |" in text, True)
    text = report(facts(TEST_SUMMARY, versions=None, conf=TEST_CONF.replace("Fish", "Stockfish")))
    check("no versions file", "| `made-up` | Stockfish, `UCI_Elo` 1500 |" in text, True)
    check("no game yet", "No finished game has been saved yet." in report(facts(None, done=False, pgn="")), True)
    pgn = "".join(made_up_game(place, "Tal-x", "1-0", "2T23:58:00", "2T23:58:30",
                               f"1. e4 {{0.00/8 1.000s, tl=9.0s, n={millions}000000}}")
                  for place, millions in enumerate([4] + 20 * [2] + [1], 1))
    text = " ".join(report(facts(None, pgn=pgn)).split())
    check("many blocks", "all 22 blocks in order: **4.00**, 2.00, 2.00," in text, True)
    check("only the marked ones in the table", ["| 1 | 23:58 to 23:58 | **4.00 (+100.0%)** | not measured |" in text,
                                                "| 2 | 23:58" in text, "| 22 | 23:58" in text], [True, False, True])

    check("the cautious end", (round(cautious_end(0.99, 200)), round(cautious_end(0.01, 200))), (573, -573))
    lines = paragraph("word " * 15 + "is 1. Next").splitlines()
    check("no accidental list", [line[:4] for line in lines], ["word", "is 1"])

    for text in wrong:
        print(f"WRONG  {text}")
    print("self-test: FAILED" if wrong else "self-test: ok")
    return 1 if wrong else 0


# ---------------------------------------------------------------- the command


def read_text(path):
    """The text of a file, or None if there is no such file."""
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except FileNotFoundError:
        return None


def look_at(folder):
    """Reads a match folder. The games come last: if the match ends meanwhile,
    the report says "not finished", which was true when it was asked for."""
    if not folder.is_dir():
        raise CannotReport(f"there is no folder {folder}")
    done = (folder / "DONE").exists()
    texts = [read_text(folder / name) for name in ("SPOILED", "match.conf", "versions.txt", "summary.json")]
    games = None
    if (folder / "games.pgn").exists():
        with open(folder / "games.pgn", encoding="utf-8", errors="replace") as lines:
            games = list(read_games(lines))
    return facts_of(folder.name, done, *texts, games)


def as_json(reports):
    return json.dumps(reports, indent=2, default=lambda time: time.isoformat())


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("matches", nargs="*", metavar="MATCH", help="name of a folder in results/, or its path")
    parser.add_argument("--json", action="store_true", help="print the facts as JSON")
    parser.add_argument("--speed-only", action="store_true", help="print only the speed check")
    parser.add_argument("--self-test", action="store_true", help="check this script on a made-up match")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if not args.matches:
        parser.error("which match? Give the name of a folder in results/.")

    signal.signal(signal.SIGPIPE, signal.SIG_DFL)  # end quietly if the output goes to something like `head`
    os.nice(19)  # leave the processor to a match that is being played
    reports, failed = [], False
    for name in args.matches:
        try:
            reports.append(look_at(Path(name) if "/" in name else ROOT / "results" / name))
        except (CannotReport, OSError) as problem:
            print(f"report-match.py: no report on {name}: {problem}", file=sys.stderr)
            failed = True
    if args.json:
        wanted = ("match", "status", "spoiled_because", "warnings", "speed")
        print(as_json([{key: facts[key] for key in wanted} for facts in reports] if args.speed_only else reports))
    elif reports:
        print("\n\n".join(report(facts, args.speed_only) for facts in reports))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
