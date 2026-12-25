#!/usr/bin/env python3
"""Reads a finished match and writes its result.

    python3 scripts/summarize-match.py results/<MATCH_ID>

Everything is counted straight from the saved games (games.pgn), independently
of the referee's own report, so the two can be compared. Writes summary.md
(for people) and summary.json (for scripts) into the same folder.

The numbers:

* score      = (wins + draws / 2) / games, from engine 1's side
* Elo gap    = -400 * log10(1 / score - 1)
* 95% interval: the score's standard error is worked out from the spread of
  the individual game results (1, 0.5 or 0), the score is moved 1.96 standard
  errors each way, and both ends are converted to Elo.
* clock before that move = for a loss on time, how much time that side had left
  when it began the move that came too late. summary.json has it in thousandths
  of a second (clock_before_move_ms). null means that the saved game does not say.
* interruptions = how often the match was carried on after it had been cut off.
* games_apart   = how far our count of the games and the referee's are apart: the
  differences in wins, draws and losses added up. 0 if they agree. null if the
  referee printed no count. The plan in matches/README.md needs these two if a
  test says PASS and the two counts do not agree.
"""

import json
import math
import re
import sys
from pathlib import Path

HEADER = re.compile(r'^\[(\w+) "(.*)"\]\s*$')


def read_conf(path):
    """Reads KEY=value lines from the copied settings file."""
    settings = {}
    for line in path.read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        settings[key.strip()] = value.strip().strip('"')
    return settings


def read_games(path):
    """Returns one dict of PGN headers per game, plus the game's closing comment."""
    games = []
    current = None
    body = []
    for line in path.read_text(errors="replace").splitlines():
        match = HEADER.match(line)
        if match:
            if match.group(1) == "Event":
                if current is not None:
                    current["_body"] = " ".join(body)
                    games.append(current)
                current = {}
                body = []
            if current is not None:
                current[match.group(1)] = match.group(2)
        elif current is not None and line.strip():
            body.append(line.strip())
    if current is not None:
        current["_body"] = " ".join(body)
        games.append(current)
    return games


def elo(score):
    if score <= 0.0:
        return float("-inf")
    if score >= 1.0:
        return float("inf")
    return -400.0 * math.log10(1.0 / score - 1.0)


def fmt_elo(value):
    if math.isinf(value):
        return "beyond measuring" if value > 0 else "below measuring"
    return f"{value:+.0f}"


def ending_comment(body):
    """The last {...} comment in the moves says how the game ended.

    It looks like "+M1/2 0.000s, tl=0.538s, n=113, Black mates": engine
    details first, then the referee's note. Only the note is wanted.
    """
    comments = re.findall(r"\{([^{}]*)\}", body)
    if not comments:
        return ""
    return comments[-1].split(",")[-1].strip()


def clock_before_lost_move(game):
    """How much time the side that lost on time had left when it began the move
    that came too late, in milliseconds. None if the saved game does not say.

    The referee writes a comment after every move, and more in the last one:

        {0.00/11 0.179s, tl=-0.041s, n=10553, Black loses on time (41ms overrun)}

    That move took 0.179 seconds, and 0.041 of them were too many. So Black had
    0.138 seconds when it began: the time used less the overrun.

    But if no move has come 0.1 seconds after the time was up, the referee waits
    no longer. Then the late move is not in the game, and the last comment is
    about the opponent's move before it. In that case the loser's own last
    comment has the answer: "tl" is the time left after a move.
    """
    comments = re.findall(r"\{([^{}]*)\}", game["_body"])
    note = re.search(r"(White|Black) loses on time \((\d+)ms overrun\)", comments[-1] if comments else "")
    if not note:
        return None
    loser, overrun = note.group(1), int(note.group(2))
    # Every move has exactly one comment ("book" in the opening), so their number
    # says whose move was the last one.
    begins, other = ("Black", "White") if " b " in game.get("FEN", "") else ("White", "Black")
    moved_last = begins if len(comments) % 2 == 1 else other
    if moved_last == loser:
        used = re.match(r"\S*/\d+ (\d+\.\d+)s", comments[-1])
        return round(1000 * float(used.group(1))) - overrun if used else None
    left = re.search(r" tl=(\d+\.\d+)s", comments[-2]) if len(comments) > 1 else None
    return round(1000 * float(left.group(1))) if left else None


def drop_replayed_games(games):
    """Handles games that were played twice because the match was interrupted.

    If a match is stopped part-way through an opening pair, the referee throws
    that pair away and replays it after the restart, but the first attempt is
    already in the PGN file. The referee counts only the replay, so we do the
    same: for each (round, who was White) keep the last game. Returns the kept
    games and how many were set aside.
    """
    last = {}
    for index, game in enumerate(games):
        last[(game.get("Round"), game.get("White"))] = index
    keep = sorted(last.values())
    return [games[i] for i in keep], len(games) - len(keep)


def referee_totals(log_text):
    """Finds the referee's own final count in its printed report, if any."""
    found = re.findall(r"Games: (\d+), Wins: (\d+), Losses: (\d+), Draws: (\d+)", log_text)
    if not found:
        return None
    games, wins, losses, draws = (int(x) for x in found[-1])
    return {"games": games, "wins": wins, "losses": losses, "draws": draws}


def sprt_verdict(log_text, ran_out_of_games):
    """Reads the referee's last evidence score and decides PASS, FAIL or NO DECISION.

    The referee prints lines such as
        LLR: 2.95 (100.2%) (-2.94, 2.94) [0.00, 20.00]
    The first number is the evidence so far ("log-likelihood ratio"). The pair
    in round brackets is where the test stops: at or below the first number
    the change has failed, at or above the second it has passed.

    We compare the numbers ourselves. The referee's own closing sentence is not
    used, because this version can print "H1 was accepted" (a pass) when the
    games simply ran out.

    The referee prints the score rounded to two decimals. If it stopped the
    match itself, a score printed exactly at a limit did cross it. If instead
    the games ran out, a score printed exactly at a limit may be a hair
    short, so that case is called NO DECISION.
    """
    found = re.findall(
        r"LLR: (-?[\d.]+) \(-?[\d.]+%\) \((-?[\d.]+), (-?[\d.]+)\) \[(-?[\d.]+), (-?[\d.]+)\]", log_text
    )
    if not found:
        return None
    llr, lower, upper, elo0, elo1 = (float(x) for x in found[-1])
    if llr > upper or (llr == upper and not ran_out_of_games):
        verdict = "PASS"
    elif llr < lower or (llr == lower and not ran_out_of_games):
        verdict = "FAIL"
    else:
        verdict = "NO DECISION"
    return {"verdict": verdict, "llr": llr, "lower": lower, "upper": upper, "elo0": elo0, "elo1": elo1}


def classify(game):
    """Sorts a game's ending into a plain category."""
    text = (game.get("Termination", "") + " " + ending_comment(game["_body"])).lower()
    if "time" in text:
        return "loss on time"
    if "illegal" in text:
        return "illegal move"
    if any(word in text for word in ("disconnect", "crash", "stall", "abandon", "terminat")) and "normal" not in text:
        return "crash or disconnect"
    if "adjudicat" in text:
        return "adjudicated by referee"
    return "normal"


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(sys.argv[1])
    conf = read_conf(folder / "match.conf")
    hero = conf["ENGINE1_NAME"]
    rival = conf["ENGINE2_NAME"]
    expected_games = int(conf["ROUNDS"]) * 2

    every_game = read_games(folder / "games.pgn")
    games, replayed = drop_replayed_games(every_game)

    # A sequential test stops the moment the evidence is strong enough. An
    # opening pair that was only half played at that moment is in the saved
    # games but not in the referee's count (the referee counts whole pairs).
    # Set those games aside, so both counts describe the same games.
    half_pair_games = 0
    if conf.get("SPRT"):
        finished_in_round = {}
        for game in games:
            if game.get("Result", "*") in ("1-0", "0-1", "1/2-1/2"):
                finished_in_round[game.get("Round")] = finished_in_round.get(game.get("Round"), 0) + 1
        kept = [game for game in games if finished_in_round.get(game.get("Round"), 0) == 2]
        half_pair_games = len(games) - len(kept)
        games = kept
    wins = draws = losses = unfinished = 0
    endings = {}
    problems = []
    for number, game in enumerate(games, start=1):
        result = game.get("Result", "*")
        hero_is_white = game.get("White") == hero
        if result == "1/2-1/2":
            draws += 1
            loser = None
        elif result in ("1-0", "0-1"):
            hero_won = (result == "1-0") == hero_is_white
            if hero_won:
                wins += 1
                loser = rival
            else:
                losses += 1
                loser = hero
        else:
            unfinished += 1
            loser = None
        kind = classify(game)
        endings[kind] = endings.get(kind, 0) + 1
        if kind in ("loss on time", "illegal move", "crash or disconnect"):
            problems.append(
                {
                    "game": number,
                    "round": game.get("Round", "?"),
                    "kind": kind,
                    "engine": loser or "unknown",
                    "detail": ending_comment(game["_body"]) or game.get("Termination", ""),
                    "counted": True,
                }
            )
            if kind == "loss on time":
                problems[-1]["clock_before_move_ms"] = clock_before_lost_move(game)

    # Games left out of the count above (replayed after an interruption, or
    # half of an unfinished pair) are still checked for crashes, illegal moves
    # and losses on time. A crash is a crash whether or not the game counted.
    counted_ids = {id(game) for game in games}
    for game in every_game:
        result = game.get("Result", "*")
        if id(game) in counted_ids or result not in ("1-0", "0-1"):
            continue
        kind = classify(game)
        if kind in ("loss on time", "illegal move", "crash or disconnect"):
            problems.append(
                {
                    "game": "not counted",
                    "round": game.get("Round", "?"),
                    "kind": kind,
                    "engine": game.get("Black") if result == "1-0" else game.get("White"),
                    "detail": ending_comment(game["_body"]) or game.get("Termination", ""),
                    "counted": False,
                }
            )
            if kind == "loss on time":
                problems[-1]["clock_before_move_ms"] = clock_before_lost_move(game)

    played = wins + draws + losses
    lines = [f"# {conf['MATCH_ID']}", ""]
    summary = {
        "match": conf["MATCH_ID"],
        "engine1": hero,
        "engine2": rival,
        "games_expected": expected_games,
        "games_played": played,
        "games_unfinished": unfinished,
        "wins": wins,
        "draws": draws,
        "losses": losses,
        "problems": problems,
        "games_replayed_after_interruption": replayed,
        "games_set_aside_from_unfinished_pairs": half_pair_games,
    }

    lines += [
        f"- **{hero}** against **{rival}**",
        f"- Time control: {conf['TC']} for each side (base seconds + seconds added per move)",
        f"- Engine 1 options: `{conf.get('ENGINE1_OPTIONS', '')}`",
        f"- Engine 2 options: `{conf.get('ENGINE2_OPTIONS', '')}`",
        f"- Openings: {conf['BOOK']}, {conf['ROUNDS']} picked with random seed {conf['SEED']}, each played twice with colours swapped",
        f"- Games at once: {conf['CONCURRENCY']}",
        f"- Games played: {played} of {expected_games}" + (f" ({unfinished} unfinished)" if unfinished else ""),
    ]
    if replayed:
        lines.append(
            f"- The match was interrupted and restarted. {replayed} game(s) had been played from "
            "an opening pair that was not finished; the referee replayed those pairs and counted "
            "only the replay. The earlier attempts are still in games.pgn but are not counted here."
        )
    if half_pair_games:
        lines.append(
            f"- The test stopped while {half_pair_games} game(s) belonged to an opening pair whose "
            "other game was not finished. The referee counts whole pairs only, so those games are "
            "in games.pgn but are not counted here either."
        )
    lines.append("")

    if played > 0:
        score = (wins + 0.5 * draws) / played
        variance = (
            wins * (1.0 - score) ** 2 + draws * (0.5 - score) ** 2 + losses * (0.0 - score) ** 2
        ) / played
        stderr = math.sqrt(variance / played)
        low = max(0.0, score - 1.96 * stderr)
        high = min(1.0, score + 1.96 * stderr)
        summary.update(
            {
                "score": score,
                "elo": None if math.isinf(elo(score)) else elo(score),
                "elo_low": None if math.isinf(elo(low)) else elo(low),
                "elo_high": None if math.isinf(elo(high)) else elo(high),
            }
        )
        lines += [
            f"## Result for {hero}",
            "",
            "| Wins | Draws | Losses | Score |",
            "|---|---|---|---|",
            f"| {wins} | {draws} | {losses} | {wins + 0.5 * draws:g} / {played} = {100 * score:.1f}% |",
            "",
        ]
        if wins == played or losses == played:
            lines.append(
                "Elo difference: cannot be measured from this match, because one side won every game."
            )
        else:
            lines.append(
                f"Elo difference: **{fmt_elo(elo(score))}** "
                f"(95% interval {fmt_elo(elo(low))} to {fmt_elo(elo(high))}), from {played} games."
            )
        lines.append("")

    lines += ["## How the games ended", "", "| Ending | Games |", "|---|---|"]
    for kind in sorted(endings, key=lambda k: -endings[k]):
        lines.append(f"| {kind} | {endings[kind]} |")
    lines.append("")

    lines += ["## Crashes, illegal moves and losses on time", ""]
    if problems:
        lines += ["| Game | Round | What | Who | Clock before that move | Referee's note |", "|---|---|---|---|---|---|"]
        for p in problems:
            clock = ""
            if p["kind"] == "loss on time":
                left = p["clock_before_move_ms"]
                clock = "not in the saved game" if left is None else f"{left / 1000:.3f} s"
            lines.append(f"| {p['game']} | {p['round']} | {p['kind']} | {p['engine']} | {clock} | {p['detail']} |")
        for engine in (hero, rival):
            count = sum(1 for p in problems if p["engine"] == engine)
            lines.append("")
            lines.append(f"{engine}: {count} problem game(s).")
    else:
        lines.append("None.")
    lines.append("")

    # The referee's own final report, copied word for word, and a cross-check:
    # our count from the saved games must equal the referee's count.
    log = folder / "log.txt"
    agrees = interruptions = games_apart = None
    if log.exists():
        text = log.read_text(errors="replace")
        # scripts/run-match.sh writes such a line whenever it carries on.
        interruptions = len(re.findall(r"^=== resuming ", text, re.MULTILINE))
        if conf.get("SPRT"):
            sprt = sprt_verdict(text, played >= expected_games)
            summary["sprt"] = sprt
            lines += ["## Sequential test (SPRT)", ""]
            if sprt is None:
                lines.append("**NO DECISION**: the referee printed no evidence score.")
            else:
                lines += [
                    f"Settings: `{conf['SPRT']}`, at most {expected_games} games.",
                    "",
                    f"**{sprt['verdict']}**. Evidence score (LLR) {sprt['llr']:.2f}; the test passes at "
                    f"{sprt['upper']:.2f} or more and fails at {sprt['lower']:.2f} or less.",
                    "",
                    "The evidence score is updated after each pair of games (one opening, both "
                    "colours). "
                    "A pass means the games are much better explained by a real gain than by no gain. "
                    "The Elo figure above is not the size of the gain: a test that stops as soon as "
                    "it is convinced tends to stop on a lucky run, which makes the gap look too big.",
                ]
            lines.append("")
        start = text.rfind("Results of ")
        if start != -1:
            block = text[start:].split("Finished match")[0].rstrip(" -\n")
            lines += ["## fastchess's own final report (copied as printed)", "", "```", block, "```", ""]
        totals = referee_totals(text)
        if totals is not None:
            ours = {"games": played, "wins": wins, "losses": losses, "draws": draws}
            agrees = totals == ours
            games_apart = sum(abs(totals[kind] - ours[kind]) for kind in ("wins", "draws", "losses"))
            if agrees:
                lines.append("Cross-check: the count from the saved games matches the referee's count.")
            else:
                lines.append(
                    f"**CROSS-CHECK FAILED**: the saved games give {wins} wins, {draws} draws, "
                    f"{losses} losses from {played} games, but the referee reported "
                    f"{totals['wins']} wins, {totals['draws']} draws, {totals['losses']} losses "
                    f"from {totals['games']} games. Do not trust this result until explained. "
                    f"The two counts are {games_apart} game(s) apart, and the match was carried on "
                    f"{interruptions} time(s) after it had been cut off."
                )
            lines.append("")

        # Every kind of warning the referee printed, counted, so nothing is hidden.
        warnings = {}
        for line in text.splitlines():
            if line.startswith("Warning;"):
                kind = re.sub(r" - move \S+ from ", " (from ", line[len("Warning;"):].strip())
                kind = kind + ")" if "(from " in kind else kind
                warnings[kind] = warnings.get(kind, 0) + 1
        lines += ["## Referee warnings", ""]
        if warnings:
            lines += ["| Warning | Times |", "|---|---|"]
            for kind in sorted(warnings, key=lambda k: -warnings[k]):
                lines.append(f"| {kind} | {warnings[kind]} |")
            lines += [
                "",
                '"Bestmove does not match beginning of last PV" is harmless: the engine played a '
                "different move from the last line it printed. Weakened Stockfish does this on "
                "purpose. Tal does it when its time runs out part-way through a deeper search that "
                "had already found a better move.",
            ]
        else:
            lines.append("None.")
        lines.append("")
    summary["matches_referee_count"] = agrees
    summary["games_apart"] = games_apart
    summary["interruptions"] = interruptions

    (folder / "summary.md").write_text("\n".join(lines))
    (folder / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
