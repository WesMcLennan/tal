#!/usr/bin/env python3
"""How strong are the weakened levels of the play page? The rules and the sums.

    python3 -I scripts/levels-report.py             what the matches say: a section
                                                    for RESULTS.md, and the
                                                    sentences for the page
    python3 -I scripts/levels-report.py --next      which match the plan wants next
    python3 -I scripts/levels-report.py --match ID  one line about a match, for a log
    python3 -I scripts/levels-report.py --self-test

The plan is in matches/README.md, "The plan for the levels of the play page".
scripts/run-levels.sh plays the matches. What comes next depends on the scores, so
after every match it asks this script. That way each rule of the plan about scores
is written down once, here.

The reading and checking of a match is that of scripts/report-match.py.
"""

import importlib.util
import math
import sys
from pathlib import Path
from typing import NamedTuple

HERE = Path(__file__).resolve().parent
RESULTS = HERE.parent / "results"

# ---------------------------------------------------------------- the plan

RUN = "levels-1"                                  # played with builds/tal-level-1
LEVELS = ["Hard", "Medium", "Easy", "Beginner"]   # the strongest first
SETTINGS = [1320, 1600, 1800, 2000, 2200]         # of the strength dial
DIAL = "Stockfish 19"                             # the program with the dial
TC, TIME = "10+0.1", "10 seconds + 0.1 per move"  # in the settings of a match, and in words
UP_ABOVE = 0.70        # with a higher score, a level plays the next setting too
DOWN_ABOVE = 0.30      # with a higher score at 1320, the next weaker level plays there
COUNTS_ABOVE = 0.15    # with a lower score, a match against Stockfish says too little
MOST_LOST_ON_TIME = 4  # if Stockfish loses more games on time, the match was disturbed


def pair(upper, lower):
    """The name of the match between two levels."""
    return f"{RUN}-{upper.lower()}-vs-{lower.lower()}"


def dial(level, setting):
    """The name of the match of a level against Stockfish at this setting."""
    return f"{RUN}-{level.lower()}-vs-sf19-elo{setting}-fast"


class Stop(Exception):
    """Nothing more can be played or worked out until somebody has looked. The text
    says why."""


class Match(NamedTuple):
    """A match that was played to the end, seen from its first player."""
    name: str
    wins: int
    draws: int
    losses: int
    disturbed: str = ""  # why its score decides nothing. Empty: it counts.

    @property
    def games(self):
        return self.wins + self.draws + self.losses

    @property
    def score(self):
        return (self.wins + self.draws / 2) / self.games


class Wanted(NamedTuple):
    """A match that the plan wants to be played."""
    kind: str      # "pair" or "dial"
    first: str     # a level
    second: str    # the next weaker level, or the setting of the dial
    name: str
    why: str = ""  # why it is played a second time


def result(played, name):
    """The match that counts under this name, or None if there is none yet. If the
    match itself decides nothing, its replay counts."""
    match, replay = played.get(name), played.get(f"{name}-replay")
    if match and not match.disturbed:
        return match
    if replay and replay.disturbed:
        raise Stop(f"{name} has no result, and its replay decides nothing either: {replay.disturbed}. "
                   "Find the cause before anything more is played.")
    return replay


def next_match(played):
    """What the plan wants to be played next, or None if everything is played."""
    def wanted(kind, first, second, name):
        if name in played:  # and it was disturbed
            return Wanted(kind, first, second, f"{name}-replay", played[name].disturbed)
        return Wanted(kind, first, second, name)

    for upper, lower in zip(LEVELS, LEVELS[1:]):
        if not result(played, pair(upper, lower)):
            return wanted("pair", upper, lower, pair(upper, lower))
    for level in LEVELS:
        for setting in SETTINGS:
            match = result(played, dial(level, setting))
            if not match:
                return wanted("dial", level, str(setting), dial(level, setting))
            if match.score <= UP_ABOVE:
                break
        if result(played, dial(level, SETTINGS[0])).score <= DOWN_ABOVE:
            break
    return None


# ---------------------------------------------------------------- the sums


class Number(NamedTuple):
    """Where a level stands on Stockfish's strength dial."""
    value: float
    low: float   # the two ends of the 95% margin
    high: float
    games: int   # all games it was worked out from
    how: str


def elo(score):
    """The score turned into a strength gap."""
    return -400 * math.log10(1 / score - 1)


def gap(match):
    """The Elo difference in a match and the two ends of its 95% margin. None if one
    side won every game: then the difference has no size.

    The margin is Wilson's. Close to 0% and 100% it is more careful than the usual
    one, which summary.json has. In between, the two are nearly the same.
    """
    if match.score in (0, 1):
        return None
    z, n = 1.96, match.games
    middle = match.score + z * z / (2 * n)
    spread = z * math.sqrt(match.score * (1 - match.score) / n + z * z / (4 * n * n))
    low, high = ((middle + side * spread) / (1 + z * z / n) for side in (-1, 1))
    return elo(match.score), elo(low), elo(high)


def by_its_own_match(played, level):
    """The number of a level from its match against Stockfish, or None if it has none
    that counts.

    The other levels hang on the strongest one. So its matches count even with a low
    score: the dial has no lower setting that would say more.
    """
    too_little = 0 if level == LEVELS[0] else COUNTS_ABOVE
    counting = []
    for setting in SETTINGS:
        match = result(played, dial(level, setting))
        if match and too_little < match.score < 1:
            counting.append((abs(match.score - 0.5), setting, match))
    if not counting:
        return None
    _, setting, match = min(counting)
    value, low, high = (setting + difference for difference in gap(match))
    return Number(value, low, high, match.games, f"{rm.percent(match.score)} against {DIAL} set to {setting}")


def by_the_chain(above, upper, match):
    """The number of a level from that of the level above it, whose name is `upper`,
    and from the match between the two. None if that cannot be worked out.

    The errors of the two have nothing to do with each other, so they add up as the
    root of the sum of the squares. This level is at the lower end of its margin if
    the one above is at its lower end and the gap at its upper one.
    """
    if not (above and match and gap(match)):
        return None
    step, least, most = gap(match)
    value = above.value - step
    return Number(value, value - math.hypot(above.value - above.low, most - step),
                  value + math.hypot(above.high - above.value, step - least), above.games + match.games,
                  f"{upper} less {step:.0f}, the gap between the two")


def apart(one, other):
    """How far two numbers for the same level are apart, and how far luck alone can put
    them, if both ways are right. That is the 95% margin of the difference: the two
    margins added up as above, each at the end that points to the other number."""
    lower, upper = sorted([one, other])
    return upper.value - lower.value, math.hypot(upper.value - upper.low, lower.high - lower.value)


def numbers(played):
    """For every level, the strongest first: its number (or None), and the same by the
    chain, if its number does not come from the chain anyway."""
    found, above, upper = {}, None, None
    for level in LEVELS:
        own = by_its_own_match(played, level)
        chained = by_the_chain(above, upper, result(played, pair(upper, level))) if upper else None
        found[level] = (own, chained) if own else (chained, None)
        above, upper = found[level][0], level
    return found


# ---------------------------------------------------------------- reading


def report_script():
    """scripts/report-match.py as a module (its name has a hyphen, so a plain
    import cannot find it)."""
    sys.dont_write_bytecode = True  # or Python may leave a folder __pycache__ in scripts/
    spec = importlib.util.spec_from_file_location("report_match", HERE / "report-match.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


rm = report_script()


def finished(name):
    """Was this match played to the end? Its summary is written then, and not before.
    (The marker DONE says the same, but git does not keep it.)"""
    return (RESULTS / name / "summary.json").exists()


def facts_about(name, first, second):
    """All that is on record about a match of the plan that was played to the end. If
    it has no result, or is not the match that the plan means, that is an error."""
    facts = rm.look_at(RESULTS / name)
    problems = facts["problems"]
    level, opponent = facts["settings"]["engines"]
    options, others = rm.options_in(level["options"]), rm.options_in(opponent["options"])
    if facts["status"] == "spoiled":
        raise Stop(f"{name} has no result. {facts['spoiled_because']}")
    if facts["warnings"]:
        raise Stop(f"{name}: {facts['warnings'][0]}")
    if (options.get("Level") != first or second not in (others.get("Level"), others.get("UCI_Elo"))
            or facts["settings"]["time_control"] != TC):
        raise Stop(f"by results/{name}/match.conf, {name} was not played between {first} and {second} at {TC}.")
    if "UCI_Elo" in others and opponent["calls_itself"] != DIAL:
        raise Stop(f"by results/{name}/versions.txt, {first} played {opponent['calls_itself']} and not {DIAL}.")
    if facts["result"]["games"] != facts["settings"]["games_planned"]:
        raise Stop(f"{name} has {facts['result']['games']} finished games instead of "
                   f"{facts['settings']['games_planned']}, so it has no result.")
    if problems["count_agrees_with_referee"] is not True:
        raise Stop(f"{name}: our count of the games was not confirmed by the referee's, so it has no result.")
    for problem in problems["list"]:
        if problem["engine"] != opponent["name"] or "Level" in others:
            raise Stop(f"{name}, round {problem['round']}: {problem['kind']} by {problem['engine']} "
                       f"({problem['detail']}). By the plan the match has no result, and the cause has to be found.")
    return facts


def why_disturbed(facts):
    """Why the score of a match against Stockfish decides nothing. Empty if it does."""
    kinds = [problem["kind"] for problem in facts["problems"]["list"]]
    on_time = kinds.count("loss on time")
    if len(kinds) > on_time:
        return "Stockfish crashed or made an illegal move"
    if on_time > MOST_LOST_ON_TIME:
        return f"Stockfish lost {on_time} games on time (more than {MOST_LOST_ON_TIME})"
    return ""


def read_all():
    """Every match of the plan that was played to the end, and all facts about them,
    both by name."""
    planned = [(pair(upper, lower), upper, lower) for upper, lower in zip(LEVELS, LEVELS[1:])]
    planned += [(dial(level, setting), level, str(setting)) for level in LEVELS for setting in SETTINGS]
    played, facts = {}, {}
    for planned_name, first, second in planned:
        for name in (planned_name, f"{planned_name}-replay"):
            if not finished(name):
                continue
            try:
                facts[name] = facts_about(name, first, second)
            except Stop as problem:
                # A match without a result can be played again, by hand and by the
                # rules of the plan. Then the replay counts.
                if name.endswith("-replay") or not finished(f"{name}-replay"):
                    raise
                played[name] = Match(name, 0, 0, 0, disturbed=str(problem))
                continue
            score = facts[name]["result"]
            played[name] = Match(name, score["wins"], score["draws"], score["losses"], why_disturbed(facts[name]))

    for player, option in (("the levels", "Level"), ("Stockfish", "UCI_Elo")):
        kinds = {(engine["sha256"], (engine["network"] or {}).get("sha256"))
                 for match in facts.values() for engine in match["settings"]["engines"]
                 if option in rm.options_in(engine["options"])}
        if len(kinds) > 1:
            raise Stop(f"by versions.txt, {player} played with different programs or networks in these matches: "
                       + ", ".join(facts))
    return played, facts


# ---------------------------------------------------------------- the words


def about(value):
    """Rounded to the nearest 10: more would claim a precision that is not there. What
    is said about a number has to fit the number as it is shown, so comparisons in the
    texts use this one too."""
    return 10 * round(value / 10)


def for_the_page(number):
    """What the page may say about a level (`measured` in crates/tal-web/src/levels.rs):
    the number, and all that it depends on. "Luck alone", because the margin covers
    nothing else."""
    value, below = about(number.value), ""
    if value < SETTINGS[0]:
        below = f", worked out below the dial's lowest setting, {SETTINGS[0]}"
    return (f"About {value} on the strength dial of the chess program {DIAL} at {TIME}{below} ({number.games:,} test "
            f"games; luck alone could make it {about(number.low)} to {about(number.high)}). Not a human rating.")


def both_ways(level, own, chained):
    """The two numbers of a level that has both, and whether they fit together."""
    difference, luck = map(about, apart(own, chained))
    verdict = "the chain is probably off here" if difference > luck else "this says nothing against the chain"
    return (f"{level}: about {about(own.value)} by its own match ({about(own.low)} to {about(own.high)}), about "
            f"{about(chained.value)} by the chain ({about(chained.low)} to {about(chained.high)}). They are about "
            f"{difference} apart, and luck alone explains up to about {luck}. So {verdict}.")


def in_one_line(match):
    """A match for a log or a table: what happened, and the gap with its margin."""
    if not match.games:
        return "", "", "no result"
    counted = f"{match.wins} / {match.draws} / {match.losses}"
    if not gap(match):
        return counted, rm.percent(match.score), "cannot be measured (one side won every game)"
    value, low, high = gap(match)
    return counted, rm.percent(match.score), f"{rm.signed(value)} (95% margin {rm.signed(low)} to {rm.signed(high)})"


def report(played, facts):
    """The section for RESULTS.md, and the sentences for the page."""
    found, wanted = numbers(played), next_match(played)
    parts = ["### The levels of the play page"]
    if wanted:
        parts.append(rm.paragraph(f"**NOT FINISHED.** The plan still wants `{wanted.name}`. Until everything is "
                                  "played, nothing here is a result."))
    rows = []
    for level, (number, _) in found.items():
        if number:
            rows.append([level, f"about {about(number.value)}", f"{about(number.low)} to {about(number.high)}",
                         number.how, f"{number.games:,}"])
        else:
            rows.append([level, "no number", "", "one side won every game of a match it depends on, or no match "
                         "against Stockfish counts", ""])
    parts.append(rm.table(["Level", f"On {DIAL}'s strength dial", "95% margin", "How", "Games"], rows))

    # The bytes of the program and of the network, from the record of any match.
    engine = next((engine for match in facts.values() for engine in match["settings"]["engines"]
                   if "Level" in rm.options_in(engine["options"])), None)
    if engine:
        parts.append(rm.paragraph(
            f"Played by `{engine['program']}`, {rm.known(engine['bytes'], '{:,}')} bytes, with the network "
            f"`{engine['network']['file']}`, {rm.known(engine['network']['bytes'], '{:,}')} bytes, at {TIME}. The "
            "levels answer at once and use no hash table."))

    parts.append("**The matches these numbers come from**")
    rows = [[f"`{match.name}`", match.games or "", *in_one_line(match),
             f"does not count: {match.disturbed}" if match.disturbed else ""] for match in played.values()]
    head = ["Match", "Games", "W / D / L of the first player", "Score", "Elo difference", "Remark"]
    parts.append(rm.table(head, rows))
    parts.append(rm.paragraph(
        "The margins are worked out by Wilson's method. When a score is lopsided it is more careful than that of the "
        "match reports, so the two can differ a little."))

    both = [(level, own, chained) for level, (own, chained) in found.items() if chained]
    if both:
        parts.append("**Both ways, where both are open**")
        parts.append("\n".join(rm.bullet(both_ways(*level)) for level in both))

    parts.append("**What these numbers do not say**")
    parts.append("\n".join(rm.bullet(text) for text in (
        "They are not human ratings, and not ratings of chess.com, of Lichess or of a list of engines.",
        f"Stockfish has no setting below {SETTINGS[0]}. Down there the scale is only our own: as far below "
        f"{SETTINGS[0]} as the matches between our levels say.",
        "All four levels are the same program. By general experience, which is not measured here, a gap between such "
        "players looks bigger than against others. Then a number from the chain is more likely too low than too high.",
        "Every test game starts after eight ready-made moves for each side. On the page a level plays these moves "
        "itself, and can go wrong there already. So there it may be a little weaker.",
        "The margins cover luck and none of these points.")))

    if not wanted:
        parts.append("**For the page** (`measured` in `crates/tal-web/src/levels.rs`)")
        parts += [f"{level}:\n\n    {for_the_page(number)}" for level, (number, _) in reversed(list(found.items()))
                  if number]
        parts.append(rm.paragraph(
            "They make the words beside the board about twice as long. So `.level-words` in `web/play.html` then needs "
            "more room on a wide window (about 16em), or the list of moves jumps when somebody moves the slider."))
    return "\n\n".join(parts)


# ---------------------------------------------------------------- the self-test


def self_test():
    """Tries the rules and the sums on made-up results. Returns 0 if all is well, 1 if
    not. (Reading real files is tested by crates/tal/tests/levels_script.rs.)"""
    wrong = []

    def check(what, found, wanted):
        if found != wanted:
            wrong.append(f"{what}: found {found!r}, wanted {wanted!r}")

    def made_up(scores):
        """Matches with these scores in percent, without draws."""
        return {name: Match(name, round(games * score / 100), 0, games - round(games * score / 100))
                for name, score in scores.items() for games in [200 if "sf19" in name else 400]}

    def play(scores):
        """Plays by the rules. `scores` has the score of every match that may come up.
        Returns the names of the matches in the order they were played, and all of them."""
        played = {}
        while True:
            wanted = next_match(played)
            if not wanted:
                return list(played), played
            played.update(made_up({wanted.name: scores[wanted.name]}))

    pairs = {pair("Hard", "Medium"): 90, pair("Medium", "Easy"): 80, pair("Easy", "Beginner"): 75}
    hard, medium, easy = ({setting: dial(level, setting) for setting in SETTINGS} for level in LEVELS[:3])

    # Which matches are played.
    order, _ = play({**pairs, hard[1320]: 70, medium[1320]: 30})
    check("70% does not lead up, and 30% not down", order, [*pairs, hard[1320], medium[1320]])
    order, _ = play({**pairs, hard[1320]: 30})
    check("only Hard, if it scores 30%", order, [*pairs, hard[1320]])
    order, _ = play({**pairs, hard[1320]: 71, hard[1600]: 20, medium[1320]: 31, easy[1320]: 3})
    check("71% leads up, and 31% down", order, [*pairs, hard[1320], hard[1600], medium[1320], easy[1320]])
    order, _ = play({**pairs, **{dial(level, setting): 99 for level in LEVELS for setting in SETTINGS}})
    check("the climb ends at the last setting", len(order), 3 + 4 * 5)

    # A disturbed match is played once more, and not a third time.
    played = made_up({**pairs, hard[1320]: 50})
    played[hard[1320]] = played[hard[1320]]._replace(disturbed="Stockfish slept")
    replay = f"{hard[1320]}-replay"
    check("a disturbed match", next_match(played), Wanted("dial", "Hard", "1320", replay, "Stockfish slept"))
    played.update(made_up({replay: 10}))
    check("the replay counts", (result(played, hard[1320]).score, next_match(played)), (0.1, None))
    spoiled = {name: match for name, match in played.items() if name != hard[1320]}
    check("a replay of a match that was never finished", next_match(spoiled), None)
    played[replay] = played[replay]._replace(disturbed="Stockfish slept again")
    try:
        next_match(played)
        check("a disturbed replay", "nothing was said", "an error")
    except Stop as problem:
        check("a disturbed replay", "Stockfish slept again" in str(problem), True)

    # One match. For 50 of 100 games Wilson's interval is known: 40.4% to 59.6%.
    ends = [1 / (1 + 10 ** (-value / 400)) for value in gap(Match("", 50, 0, 50))]
    check("Wilson's interval", [round(end, 3) for end in ends], [0.5, 0.404, 0.596])
    check("the usual gaps", [round(elo(score)) for score in (0.25, 0.5, 0.76, 0.9)], [-191, 0, 200, 382])
    check("a draw is half a win", gap(Match("", 40, 20, 40))[0], 0)
    check("no size", (gap(Match("", 9, 0, 0)), gap(Match("", 0, 0, 9))), (None, None))

    # From the matches to the numbers. Medium scores 16%, so its own match counts.
    # Easy hangs on Medium, and Beginner on Easy.
    _, played = play({**pairs, hard[1320]: 80, hard[1600]: 40, medium[1320]: 31, easy[1320]: 15})
    found = numbers(played)
    check("the match nearest to 50% counts", found["Hard"][0].how, "40.0% against Stockfish 19 set to 1600")
    check("Hard", round(found["Hard"][0].value, 1), round(1600 + elo(0.4), 1))
    check("Medium, by its own match", round(found["Medium"][0].value, 1), round(1320 + elo(0.31), 1))
    check("Medium, by the chain", round(found["Medium"][1].value, 1), round(1600 + elo(0.4) - elo(0.9), 1))
    check("15% is too little", (round(found["Easy"][0].value, 1), found["Easy"][1]),
          (round(1320 + elo(0.31) - elo(0.8), 1), None))
    check("Beginner", (round(found["Beginner"][0].value, 1), found["Beginner"][0].games),
          (round(1320 + elo(0.31) - elo(0.8) - elo(0.75), 1), 200 + 400 + 400))
    margins = [found[level][0].high - found[level][0].low for level in ("Medium", "Easy", "Beginner")]
    check("the margin grows down the chain", margins == sorted(margins) and margins[0] < margins[2], True)
    above = Number(1000, 970, 1030, 200, "")
    link = Match("", 200, 0, 200)
    step = gap(link)[2]
    check("two margins together", round(by_the_chain(above, "Easy", link).low, 6),
          round(1000 - math.hypot(30, step), 6))
    # The gap of a lopsided match has a wide upper end. That makes the lower end of this level the wide one.
    lopsided = by_the_chain(above, "Easy", Match("", 390, 0, 10))
    check("the right ends", lopsided.value - lopsided.low > lopsided.high - lopsided.value, True)
    # The ends that count are those between the two numbers: 30 below 1100 and 40 above 1000.
    one, other = Number(1100, 1070, 1200, 200, ""), Number(1000, 700, 1040, 600, "")
    check("two ways to a number", (apart(one, other), apart(other, one)), ((100, 50), (100, 50)))

    # Without an end to hang on there is no number.
    _, played = play({**pairs, pair("Medium", "Easy"): 100, hard[1320]: 50, medium[1320]: 20})
    check("a gap without a size", [bool(number) for number, _ in numbers(played).values()], [True, True, False, False])
    _, played = play({**pairs, hard[1320]: 0})
    check("nothing to hang the chain on", [number for number, _ in numbers(played).values()], [None] * 4)
    _, played = play({**pairs, hard[1320]: 5})
    found = numbers(played)
    check("the other levels hang on Hard, however weak it is",
          [round(number.value, 1) for number, _ in found.values()][:2],
          [round(1320 + elo(0.05), 1), round(1320 + elo(0.05) - elo(0.9), 1)])

    # The words.
    check("rounded", (about(1234.9), about(1235.1), about(996)), (1230, 1240, 1000))
    check("for the page, below the dial", for_the_page(Number(903, 818, 984, 1000, "")),
          "About 900 on the strength dial of the chess program Stockfish 19 at 10 seconds + 0.1 per move, worked out "
          "below the dial's lowest setting, 1320 (1,000 test games; luck alone could make it 820 to 980). Not a human "
          "rating.")
    check("for the page, on the dial", for_the_page(Number(1400, 1350, 1450, 200, "")),
          "About 1400 on the strength dial of the chess program Stockfish 19 at 10 seconds + 0.1 per move (200 test "
          "games; luck alone could make it 1350 to 1450). Not a human rating.")
    check("1316 is shown as 1320, and that is on the dial",
          ["below" in for_the_page(Number(value, 1270, 1370, 200, "")) for value in (1314, 1316)], [True, False])
    fits, does_not = (both_ways("Easy", one, Number(value, value - 40, value + 40, 600, "")) for value in (1054, 1036))
    check("the chain fits", fits,
          "Easy: about 1100 by its own match (1070 to 1200), about 1050 by the chain (1010 to 1090). They are about 50 "
          "apart, and luck alone explains up to about 50. So this says nothing against the chain.")
    check("the chain does not fit", "They are about 60 apart, and luck alone explains up to about 50. So the chain is "
          "probably off here." in does_not, True)
    _, played = play({**pairs, hard[1320]: 60, medium[1320]: 25})
    text = " ".join(report(played, {}).split())
    for part in ("| Hard | about 1390 | 1340 to 1440 | 60.0% against Stockfish 19 set to 1320 | 200 |",
                 "| `levels-1-hard-vs-medium` | 400 | 360 / 0 / 40 | 90.0% | +382 (95% margin +325 to +438) | |",
                 "- Medium: about 1130 by its own match (1070 to 1180), about 1010 by the chain (930 to 1080). They "
                 "are about 120 apart, and luck alone explains up to about 90. So the chain is probably off here.",
                 "Beginner: About 700 on the strength dial ", "Hard: About 1390 on the strength dial "):
        check(f"it says {part!r}", part in text, True)
    del played[medium[1320]]
    text = " ".join(report(played, {}).split())
    check("not finished", ("NOT FINISHED.** The plan still wants `levels-1-medium-vs-sf19-elo1320-fast`" in text,
                           "For the page" in text), (True, False))

    for text in wrong:
        print(f"WRONG  {text}")
    print("self-test: FAILED" if wrong else "self-test: ok")
    return 1 if wrong else 0


# ---------------------------------------------------------------- the command


def main():
    words = sys.argv[1:]
    if words == ["--self-test"]:
        return self_test()
    if words not in ([], ["--next"]) and not (len(words) == 2 and words[0] == "--match"):
        print(__doc__.strip(), file=sys.stderr)
        return 2
    try:
        played, facts = read_all()
        if not words:
            print(report(played, facts))
        elif words == ["--next"]:
            wanted = next_match(played)
            print(" ".join(wanted).strip() if wanted else "finished")
        elif words[1] in facts:
            counted, score, difference = in_one_line(played[words[1]])
            trouble = ", ".join(f"{problem['kind']} by {problem['engine']}" for problem in
                                facts[words[1]]["problems"]["list"])
            print(f"scored {score} ({counted}), Elo difference {difference}. Went wrong: {trouble or 'nothing'}")
        else:
            raise Stop(f"{words[1]} is not a match of the plan that was played to the end")
    except (Stop, rm.CannotReport, OSError) as problem:
        print(f"levels-report.py: {problem}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
