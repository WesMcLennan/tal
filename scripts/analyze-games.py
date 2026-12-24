#!/usr/bin/env python3
"""Goes back over games that Tal has already played and shows where they went wrong.

Needs only Python's standard library ("-I" makes Python ignore everything
outside this file) and the local Stockfish. DIR is a work folder of your
choice; use the same one for every step:

    python3 -I scripts/analyze-games.py check
    python3 -I scripts/analyze-games.py judge  --work DIR
    python3 -I scripts/analyze-games.py engine --work DIR --name v0.1.0 \\
        --engine builds/tal-v0.1.0 --what static
    python3 -I scripts/analyze-games.py engine --work DIR --name stockfish \\
        --engine stockfish --what static
    python3 -I scripts/analyze-games.py report --work DIR

To see how another version of Tal would have handled the same positions (a new
search, or a network with --set EvalFile=nets/<file>):

    python3 -I scripts/analyze-games.py engine --work DIR --name NEW \\
        --engine builds/<program> --set Option=value --what static,moves
    python3 -I scripts/analyze-games.py judge  --work DIR
    python3 -I scripts/analyze-games.py report --work DIR

To look at other games, name the saved match on every line, for example
--match v0.2.0-vs-sf19-elo1800-fast (more than one is allowed; the first is
the main one, whose won games are sampled too). Use a new DIR for each choice.

"judge" and "engine" stop after --seconds. Run them again to go on: finished
work is kept in DIR. They use the processor, so never run them during a match.

THIS IS A DIAGNOSIS, NOT A TEST OF STRENGTH. It says what kind of mistakes
Tal makes. Only matches decide whether a new version is better. And the
positions here come from the test openings: never train on them.

Words used below:

* judge: Stockfish at full strength, searching to a fixed depth.
* score: in the judge's "pawns". +1.00 means that Stockfish would win half of
  such games against itself, not "one pawn more". Scores are cut off at 10.00;
  a forced mate counts as 10.00. Always seen from Tal's side.
* half-move: one move by one side. Positions are numbered by the half-moves
  played before them, so 0 is the starting position.
* undecided: the judge's score is between -3.00 and +3.00.
* mistake: Tal's move is not the judge's choice and costs at least 1.00,
  before it Tal was not lost (above -3.00) and after it not winning (below
  +3.00). Serious: it costs at least 3.00.
"""

import argparse
import json
import math
import random
import re
import statistics
import struct
import subprocess
import sys
import threading
import time
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LADDER_1600, LADDER_1320 = "v0.1.0-vs-sf19-elo1600-fast-replay", "v0.1.0-vs-sf19-elo1320-fast"
MATCHES = [LADDER_1600, LADDER_1320]  # looked at unless --match says otherwise; the first is the main one

QUICK, DEEP, DEEPEST = 12, 16, 20  # judge's depth: all positions, mistakes, examples
CAP = 1000            # all scores are in hundredths of a pawn from here on
UNDECIDED = 300
MISTAKE = 100
SUSPECT = 80          # looked at again at DEEP, so that borderline cases are not missed
SERIOUS = 300
WON_GAMES = 67        # won games shown to the judge, drawn at random
WON_POSITIONS = 400   # positions drawn from those games to compare versions
SPEED = 5_400_000     # positions a second that Tal v0.1.0 looked at in these games
STAGES = [("full board", 20, 24), ("middlegame", 12, 19), ("few pieces", 6, 11), ("endgame", 0, 5)]
# (match, game, move number): the positions shown in the report, checked at DEEPEST.
EXAMPLES = [(LADDER_1600, 120, 19), (LADDER_1600, 42, 14), (LADDER_1600, 30, 13), (LADDER_1600, 177, 11),
            (LADDER_1600, 123, 34), (LADDER_1600, 194, 28), (LADDER_1320, 112, 20), (LADDER_1600, 5, 35)]


# ---------------------------------------------------------------------------
# A small chess board: enough to replay games and to follow the judge's lines
# ---------------------------------------------------------------------------

WHITE, BLACK = 0, 1
FILES = "abcdefgh"
START_FEN = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"


def square_name(sq):
    return FILES[sq & 7] + str((sq >> 3) + 1)


def parse_square(text):
    return FILES.index(text[0]) + 8 * (int(text[1]) - 1)


def build_steps(deltas):
    """For every square, the squares one step away in the given directions."""
    return [[(r + dr) * 8 + f + df for df, dr in deltas if 0 <= f + df < 8 and 0 <= r + dr < 8]
            for r in range(8) for f in range(8)]


def build_rays(deltas):
    """For every square, the lines of squares a sliding piece looks along."""
    table = []
    for sq in range(64):
        rays = []
        for df, dr in deltas:
            ray, f, r = [], (sq & 7) + df, (sq >> 3) + dr
            while 0 <= f < 8 and 0 <= r < 8:
                ray.append(r * 8 + f)
                f, r = f + df, r + dr
            if ray:
                rays.append(ray)
        table.append(rays)
    return table


DIAGONAL = [(1, 1), (1, -1), (-1, 1), (-1, -1)]
STRAIGHT = [(1, 0), (-1, 0), (0, 1), (0, -1)]
KNIGHT_STEPS = build_steps([(1, 2), (2, 1), (2, -1), (1, -2), (-1, -2), (-2, -1), (-2, 1), (-1, 2)])
KING_STEPS = build_steps(DIAGONAL + STRAIGHT)
RAYS = {"B": build_rays(DIAGONAL), "R": build_rays(STRAIGHT)}
RAYS["Q"] = [RAYS["B"][s] + RAYS["R"][s] for s in range(64)]
# PAWN_TARGETS[colour][square]: where a pawn of that colour on that square can take.
PAWN_TARGETS = [build_steps([(-1, 1), (1, 1)]), build_steps([(-1, -1), (1, -1)])]
# Castling rights that end when something moves from or to one of these squares.
CASTLE_LOSS = {0: "Q", 7: "K", 4: "KQ", 56: "q", 63: "k", 60: "kq"}


class Board:
    """A position. Squares run from a1 = 0 to h8 = 63; "." is empty, capital
    letters are White. A move is (from, to, promotion letter or "")."""

    __slots__ = ("sq", "turn", "castle", "ep", "half", "full")

    def __init__(self, fen=START_FEN):
        placement, turn, castle, ep, half, full = fen.split()
        self.sq = ["."] * 64
        for row, text in enumerate(placement.split("/")):
            f = 0
            for ch in text:
                if ch.isdigit():
                    f += int(ch)
                else:
                    self.sq[(7 - row) * 8 + f] = ch
                    f += 1
        self.turn = WHITE if turn == "w" else BLACK
        self.castle = "" if castle == "-" else castle
        self.ep = None if ep == "-" else parse_square(ep)
        self.half, self.full = int(half), int(full)

    def fen(self):
        rows = []
        for r in range(7, -1, -1):
            row = "".join(self.sq[r * 8:r * 8 + 8])
            rows.append(re.sub(r"\.+", lambda m: str(len(m.group())), row))
        ep = "-" if self.ep is None else square_name(self.ep)
        return f"{'/'.join(rows)} {'wb'[self.turn]} {self.castle or '-'} {ep} {self.half} {self.full}"

    def king(self, colour):
        return self.sq.index("K" if colour == WHITE else "k")

    def attacked(self, target, by):
        """Does a piece of colour `by` attack this square?"""
        sq = self.sq
        pawn, knight, bishop, rook, queen, king = "PNBRQK" if by == WHITE else "pnbrqk"
        # A pawn attacks `target` from the squares an enemy pawn on `target` would attack.
        if any(sq[s] == pawn for s in PAWN_TARGETS[1 - by][target]):
            return True
        if any(sq[s] == knight for s in KNIGHT_STEPS[target]):
            return True
        if any(sq[s] == king for s in KING_STEPS[target]):
            return True
        for kind, slider in (("B", bishop), ("R", rook)):
            for ray in RAYS[kind][target]:
                for s in ray:
                    if sq[s] != ".":
                        if sq[s] == slider or sq[s] == queen:
                            return True
                        break
        return False

    def in_check(self):
        return self.attacked(self.king(self.turn), 1 - self.turn)

    def pseudo(self, only=None):
        """All moves, including those that leave the own king in check."""
        sq, turn, moves = self.sq, self.turn, []
        white = turn == WHITE
        for s in range(64):
            if sq[s] == "." or sq[s].isupper() != white:
                continue
            kind = sq[s].upper()
            if only and kind != only:
                continue
            if kind == "P":
                step, last, home = (8, 7, 1) if white else (-8, 0, 6)
                targets = []
                if sq[s + step] == ".":
                    targets.append(s + step)
                    if s >> 3 == home and sq[s + 2 * step] == ".":
                        targets.append(s + 2 * step)
                targets += [t for t in PAWN_TARGETS[turn][s]
                            if t == self.ep or (sq[t] != "." and sq[t].isupper() != white)]
                for t in targets:
                    moves += [(s, t, p) for p in ("qrbn" if t >> 3 == last else [""])]
            elif kind in "NK":
                moves += [(s, t, "") for t in (KNIGHT_STEPS if kind == "N" else KING_STEPS)[s]
                          if sq[t] == "." or sq[t].isupper() != white]
                if kind == "K":
                    moves += self.castling(s)
            else:
                for ray in RAYS[kind][s]:
                    for t in ray:
                        if sq[t] == ".":
                            moves.append((s, t, ""))
                            continue
                        if sq[t].isupper() != white:
                            moves.append((s, t, ""))
                        break
        return moves

    def castling(self, king):
        home, enemy, moves = 4 if self.turn == WHITE else 60, 1 - self.turn, []
        if king != home:
            return moves
        for right, way, empty in (("K", 1, 2), ("Q", -1, 3)):
            letter = right if self.turn == WHITE else right.lower()
            if (letter in self.castle and all(self.sq[home + way * i] == "." for i in range(1, empty + 1))
                    and not any(self.attacked(home + way * i, enemy) for i in range(3))):
                moves.append((home, home + 2 * way, ""))
        return moves

    def play(self, move):
        """The position after `move`, or None if it leaves the own king in check."""
        frm, to, promo = move
        new = Board.__new__(Board)
        new.sq, new.ep = self.sq[:], None
        sq, turn, kind = new.sq, self.turn, self.sq[frm].upper()
        capture = self.is_capture(move)
        sq[to], sq[frm] = sq[frm], "."
        if kind == "P" and capture and self.sq[to] == ".":
            sq[to - 8 if turn == WHITE else to + 8] = "."  # en passant
        if promo:
            sq[to] = promo.upper() if turn == WHITE else promo
        if kind == "K" and abs(to - frm) == 2:
            rook_from, rook_to = (frm + 3, frm + 1) if to > frm else (frm - 4, frm - 1)
            sq[rook_to], sq[rook_from] = sq[rook_from], "."
        if new.attacked(new.king(turn), 1 - turn):
            return None
        lost = CASTLE_LOSS.get(frm, "") + CASTLE_LOSS.get(to, "")
        new.castle = "".join(c for c in self.castle if c not in lost)
        new.turn = 1 - turn
        new.half = 0 if kind == "P" or capture else self.half + 1
        new.full = self.full + (turn == BLACK)
        if kind == "P" and abs(to - frm) == 16:
            # Like Tal and Stockfish: note the square only if a pawn can really take there.
            middle, enemy = (frm + to) // 2, "p" if turn == WHITE else "P"
            for s in PAWN_TARGETS[turn][middle]:
                if sq[s] == enemy:
                    new.ep = middle
                    if new.play((s, middle, "")):
                        break
                    new.ep = None
        return new

    def legal(self):
        return [m for m in self.pseudo() if self.play(m)]

    def is_capture(self, move):
        return self.sq[move[1]] != "." or (self.sq[move[0]] in "Pp" and move[1] == self.ep)


def to_uci(move):
    return square_name(move[0]) + square_name(move[1]) + move[2]


def from_uci(text):
    return parse_square(text[:2]), parse_square(text[2:4]), text[4:]


SAN = re.compile(r"^(?:([KQRBN])?([a-h])?([1-8])?x?([a-h][1-8])(?:=([QRBN]))?|(O-O(?:-O)?))[+#]?$")


def parse_san(board, text):
    """The one legal move that this written move means, and the position after it."""
    match = SAN.match(text)
    if not match:
        raise ValueError(f"cannot read the move {text}")
    kind, from_file, from_rank, target, promo, castle = match.groups()
    found = []
    for move in board.pseudo("K" if castle else kind or "P"):
        frm, to, letter = move
        if castle:
            fits = to - frm == (2 if castle == "O-O" else -2)
        else:
            fits = (square_name(to) == target and letter == (promo or "").lower()
                    and from_file in (None, FILES[frm & 7]) and from_rank in (None, str((frm >> 3) + 1))
                    and not (kind == "K" and abs(to - frm) == 2))
        after = board.play(move) if fits else None
        if after:
            found.append((move, after))
    if len(found) != 1:
        raise ValueError(f"{text} fits {len(found)} legal moves in {board.fen()}")
    return found[0]


def to_san(board, move):
    """Writes a move the way people do: Nf3, exd5, O-O, Qxh7#."""
    frm, to, promo = move
    kind, taking, after = board.sq[frm].upper(), board.is_capture(move), board.play(move)
    if kind == "K" and abs(to - frm) == 2:
        text = "O-O" if to > frm else "O-O-O"
    elif kind == "P":
        text = (FILES[frm & 7] + "x" if taking else "") + square_name(to) + ("=" + promo.upper() if promo else "")
    else:
        rivals = [m[0] for m in board.pseudo(kind) if m[1] == to and m[0] != frm and board.play(m)]
        hint = ""
        if rivals:
            if all(r & 7 != frm & 7 for r in rivals):
                hint = FILES[frm & 7]
            elif all(r >> 3 != frm >> 3 for r in rivals):
                hint = str((frm >> 3) + 1)
            else:
                hint = square_name(frm)
        text = kind + hint + ("x" if taking else "") + square_name(to)
    if after.in_check():
        text += "+" if after.legal() else "#"
    return text


def written_line(fen, moves, most):
    board, words = Board(fen), []
    for text in moves[:most]:
        words.append(to_san(board, from_uci(text)))
        board = board.play(from_uci(text))
    return " ".join(words)


def perft(board, depth):
    """Counts all move sequences of a given length: the standard test of move rules."""
    if depth == 0:
        return 1
    return sum(perft(after, depth - 1) for after in map(board.play, board.pseudo()) if after)


def phase(fen):
    """24 with all pieces on the board, 0 with only kings and pawns (Tal's own measure)."""
    weights = {"n": 1, "b": 1, "r": 2, "q": 4}
    return min(24, sum(weights.get(ch, 0) for ch in fen.split()[0].lower()))


def material(fen):
    """White's material minus Black's, in pawns (1, 3, 3, 5, 9)."""
    values = {"p": 1, "n": 3, "b": 3, "r": 5, "q": 9}
    return sum(values.get(ch.lower(), 0) * (1 if ch.isupper() else -1) for ch in fen.split()[0])


def king_attackers(board, colour):
    """How many enemy pieces (not pawns) attack the king of `colour` or a square next to it."""
    zone = set(KING_STEPS[board.king(colour)] + [board.king(colour)])
    count = 0
    for s, ch in enumerate(board.sq):
        if ch == "." or ch.isupper() == (colour == WHITE) or ch.upper() in "PK":
            continue
        count += any(t in zone for t in reach(board, s, ch.upper()))
    return count


def reach(board, s, kind):
    """The squares a knight, bishop, rook or queen on `s` attacks."""
    if kind == "N":
        return KNIGHT_STEPS[s]
    squares = []
    for ray in RAYS[kind][s]:
        for t in ray:
            squares.append(t)
            if board.sq[t] != ".":
                break
    return squares


# ---------------------------------------------------------------------------
# The recorded games
# ---------------------------------------------------------------------------

HEADER = re.compile(r'^\[(\w+) "(.*)"\]$')
NOTE = re.compile(r"^([+-]?(?:M\d+|\d+\.\d+))?/(\d+) (\d+\.\d+)s, tl=(-?\d+\.\d+)s, n=(\d+)(?:, (.*))?$")


def read_note(text):
    """The referee's note after a move, such as "+0.31/8 0.334s, tl=9.8s, n=1790000":
    the engine's own score and depth, time used, time left, positions looked at.
    None for a move from the opening book."""
    if text is None or text == "book":
        return None
    match = NOTE.match(text)
    if not match:
        raise ValueError(f"cannot read the note {{{text}}}")
    score, depth, used, left, nodes, remark = match.groups()
    own = mate = None
    if score and "M" in score:
        mate = int(score.split("M")[1]) * (-1 if score[0] == "-" else 1)
        own = CAP if mate > 0 else -CAP
    elif score:
        own = round(float(score) * 100)
    return {"own": own, "mate": mate, "depth": int(depth), "used": float(used), "left": float(left),
            "nodes": int(nodes), "remark": remark or ""}


class Game:
    """One recorded game, replayed move by move on the board above."""

    def __init__(self, match, number, headers, moves, result):
        self.match, self.number, self.headers, self.result = match, number, headers, result
        self.fens, self.uci, self.san, self.notes = [], [], [], []
        board = Board()
        for text, note in moves:
            move, after = parse_san(board, text)
            self.fens.append(board.fen())
            self.uci.append(to_uci(move))
            self.san.append(text)
            self.notes.append(read_note(note))
            board = after
        self.fens.append(board.fen())
        self.ending = (self.notes[-1] or {}).get("remark", "")
        self.tal = WHITE if headers["White"].startswith("Tal") else BLACK
        points = {"1-0": 1, "0-1": -1, "1/2-1/2": 0}[result] * (1 if self.tal == WHITE else -1)
        self.outcome = {1: "win", 0: "draw", -1: "loss"}[points]
        self.final = points * CAP

    def tal_moves(self, ply):
        return (ply % 2 == 0) == (self.tal == WHITE)

    def turns(self):
        """The half-moves that Tal worked out itself (not from the opening book)."""
        return [i for i, note in enumerate(self.notes) if note and self.tal_moves(i)]

    def lead(self, ply):
        """Tal's material lead in pawns."""
        return material(self.fens[ply]) * (1 if self.tal == WHITE else -1)

    def move_name(self, ply):
        return f"{ply // 2 + 1}{'.' if ply % 2 == 0 else '...'}{self.san[ply]}"


def read_pgn(path):
    headers, body = {}, []
    for line in path.read_text(encoding="utf-8").splitlines() + ['[Event "end"]']:
        match = HEADER.match(line.strip())
        if match and body:
            moves, result = [], None
            for token in re.findall(r"\{[^}]*\}|\S+", " ".join(body)):
                if token[0] == "{":
                    if moves:
                        moves[-1][1] = token[1:-1].strip()
                elif token in ("1-0", "0-1", "1/2-1/2", "*"):
                    result = token
                elif not re.match(r"^\d+\.+$", token):
                    moves.append([token, None])
            yield headers, moves, result
            headers, body = {}, []
        if match:
            headers[match.group(1)] = match.group(2)
        elif line.strip():
            body.append(line.strip())


def load_games(names):
    games = []
    for name in names:
        path = ROOT / "results" / name / "games.pgn"
        games += [Game(name, i, *parts) for i, parts in enumerate(read_pgn(path), 1)]
    return games


def matches_in(games):
    """The names of the matches, the main one first."""
    return list(dict.fromkeys(g.match for g in games))


def main_games(games):
    return [g for g in games if g.match == games[0].match]


# ---------------------------------------------------------------------------
# Talking to engines
# ---------------------------------------------------------------------------


class Engine:
    """A chess program run as a separate process and spoken to in UCI."""

    def __init__(self, program, options):
        self.process = subprocess.Popen([program], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        text=True, bufsize=1)
        self.send("uci")
        self.wait("uciok")
        for name, value in options.items():
            self.send(f"setoption name {name} value {value}")
        self.new_game()

    def send(self, text):
        self.process.stdin.write(text + "\n")
        self.process.stdin.flush()

    def wait(self, start):
        while True:
            line = self.process.stdout.readline()
            if not line:
                raise RuntimeError("the engine stopped unexpectedly")
            if line.startswith(start):
                return line

    def new_game(self):
        self.send("ucinewgame")
        self.send("isready")
        self.wait("readyok")

    def search(self, moves, limit):
        """Searches the position after `moves`. Scores are for the side to move."""
        self.send("position startpos moves " + " ".join(moves))
        self.send("go " + limit)
        answer, trail = {"cp": None, "mate": None, "depth": 0, "nodes": 0, "pv": []}, []
        while True:
            line = self.process.stdout.readline()
            if not line:
                raise RuntimeError("the engine stopped unexpectedly")
            words = line.split()
            if words and words[0] == "bestmove":
                return dict(answer, best=words[1], trail=trail)
            if "score" in words and "pv" in words and "lowerbound" not in words and "upperbound" not in words:
                at = words.index("score")
                kind, value = words[at + 1], int(words[at + 2])
                answer = {"cp": value if kind == "cp" else None, "mate": value if kind == "mate" else None,
                          "depth": int(words[words.index("depth") + 1]),
                          "nodes": int(words[words.index("nodes") + 1]), "pv": words[words.index("pv") + 1:]}
                trail.append([answer["depth"], capped(answer), answer["nodes"]])

    def close(self):
        """Ends the process, politely if it still listens."""
        try:
            self.send("quit")
            self.process.wait(timeout=5)
        except (OSError, subprocess.TimeoutExpired):
            self.process.kill()


def in_parallel(threads, program, options, work):
    """Runs work(engine) in several threads, each with its own engine process.
    An error in a thread is passed on, not lost."""
    failures = []

    def one():
        engine = Engine(program, options)
        try:
            work(engine)
        except Exception as error:
            failures.append(error)
        finally:
            engine.close()

    workers = [threading.Thread(target=one) for _ in range(threads)]
    for worker in workers:
        worker.start()
    for worker in workers:
        worker.join()
    if failures:
        raise failures[0]


def clip(score):
    """Cuts a score off at -10.00 and +10.00, so that all scores are compared alike."""
    return max(-CAP, min(CAP, score))


def capped(row):
    """A score as one number between -10.00 and +10.00 for the side to move."""
    if row["mate"] is not None:
        return CAP if row["mate"] > 0 else -CAP
    return clip(row["cp"])


def static_scores(program, options, fens):
    """The engine's evaluation without any look-ahead, from White's side. The
    positions must not be in check (Stockfish gives no answer there)."""
    text = "".join(f"setoption name {k} value {v}\n" for k, v in options.items())
    text += "".join(f"position fen {fen}\neval\n" for fen in fens) + "quit\n"
    out = subprocess.run([program], input=text, stdout=subprocess.PIPE, text=True, check=True).stdout
    tal = re.findall(r"^static evaluation \(.*\): (-?\d+) centipawns", out, re.M)
    if tal:
        scores = [int(v) * (1 if fen.split()[1] == "w" else -1) for v, fen in zip(tal, fens)]
    else:
        scores = [round(float(v.replace(" ", "")) * 100)
                  for v in re.findall(r"^NNUE evaluation\s+([+-]?\s*\d+\.\d+) \(white side\)", out, re.M)]
    if len(scores) != len(fens):
        raise RuntimeError(f"{program} answered {len(scores)} of {len(fens)} evaluation questions")
    return scores


# ---------------------------------------------------------------------------
# The judge's scores
# ---------------------------------------------------------------------------


class Scores:
    """The judge's answers, kept in DIR/judge.jsonl. Each is stored under
    (match, game, half-move, move, depth). An empty move means the position
    itself, otherwise the position after that move was played there."""

    def __init__(self, work):
        self.path, self.rows = work / "judge.jsonl", {}
        if self.path.exists():
            for line in self.path.read_text().splitlines():
                self.keep(json.loads(line))

    def keep(self, row):
        self.rows[row["match"], row["game"], row["ply"], row["move"], row["depth"]] = row

    def add(self, rows):
        with self.path.open("a") as out:
            for row in rows:
                out.write(json.dumps(row) + "\n")
                self.keep(row)

    def get(self, game, ply, move, depth):
        return self.rows.get((game.match, game.number, ply, move, depth))

    def before(self, game, ply, depth):
        """The judge's score of a position in the game, from Tal's side."""
        if ply == len(game.uci):
            return game.final
        row = self.get(game, ply, "", depth)
        return None if row is None else capped(row) * (1 if game.tal_moves(ply) else -1)

    def after(self, game, ply, move, depth):
        """The judge's score once Tal has played `move`, from Tal's side."""
        if move == game.uci[ply]:
            return self.before(game, ply + 1, depth)
        row = self.get(game, ply, move, depth)
        return None if row is None else -capped(row)

    def cost(self, game, ply, move, depth):
        """What `move` gives away, or None if the judge has not looked at it."""
        row = self.get(game, ply, "", depth)
        if row is None:
            return None
        if row["best"] == move:
            return 0
        after = self.after(game, ply, move, depth)
        return None if after is None else max(0, capped(row) - after)


def ask_judge(judge, game, ply, move, depth):
    board = Board(game.fens[ply])
    if move:
        board = board.play(from_uci(move))
    if board.legal():
        row = judge.search(game.uci[:ply] + ([move] if move else []), f"depth {depth}")
        del row["trail"]
    else:
        mated = board.in_check()
        row = {"cp": None if mated else 0, "mate": 0 if mated else None, "nodes": 0, "pv": [], "best": ""}
    return dict(row, match=game.match, game=game.number, ply=ply, move=move, depth=depth)


def plan_whole_game(game):
    for ply, note in enumerate(game.notes):
        if note:
            yield ply, "", QUICK


def plan_won_game(game):
    """Every turn of Tal's, and the position after it if Tal did not play the
    judge's move, until the judge has said +5.00 twice running. Then every
    fourth turn, to see whether the win slips."""
    winning = 0
    for turn, ply in enumerate(game.turns(), 1):
        if winning >= 2 and turn % 4:
            continue
        row = yield ply, "", QUICK
        if winning < 2:
            winning = winning + 1 if capped(row) >= 500 else 0
            if row["best"] != game.uci[ply] and ply + 1 < len(game.uci):
                yield ply + 1, "", QUICK


def plan_list(wanted):
    for item in wanted:
        yield item


def run_judge(plans, scores, program, threads, seconds):
    """Works through (game, plan) pairs. A plan asks for one position after
    another and is told each answer. Every game starts with an empty memory,
    so a game's scores do not depend on the games before it."""
    queue, lock, start, count = list(plans), threading.Lock(), time.time(), [0, 0]

    def work(judge):
        while True:
            with lock:
                if not queue or time.time() - start > seconds:
                    return
                game, plan = queue.pop(0)
            judge.new_game()
            rows, answer = [], None
            while True:
                try:
                    ply, move, depth = plan.send(answer)
                except StopIteration:
                    break
                answer = scores.get(game, ply, move, depth)
                if answer is None:
                    answer = ask_judge(judge, game, ply, move, depth)
                    rows.append(answer)
            with lock:
                scores.add(rows)
                count[0] += len(rows)
                count[1] += sum(row["nodes"] for row in rows)

    in_parallel(threads, program, {"Threads": 1, "Hash": 64}, work)
    if count[0] or queue:
        print(f"judged {count[0]} positions ({count[1] / 1e6:.1f} million looked at) in "
              f"{time.time() - start:.0f} s with {threads} threads; games still to do: {len(queue)}")
    return not queue


def suspects(game, scores):
    """Half-moves that look like mistakes at the quick depth."""
    for ply in game.turns():
        cost = scores.cost(game, ply, game.uci[ply], QUICK)
        if cost is not None and cost >= SUSPECT and scores.before(game, ply, QUICK) > -UNDECIDED \
                and scores.before(game, ply + 1, QUICK) < UNDECIDED:
            yield ply


def judge_command(args, games, scores):
    start = time.time()

    def stage(title, plans):
        print(title, flush=True)
        left = args.seconds - (time.time() - start)
        return run_judge(plans, scores, args.stockfish, args.threads, left)

    not_won = [g for g in games if g.outcome != "win"]
    done = stage(f"Lost and drawn games, every position, depth {QUICK}:", [(g, plan_whole_game(g)) for g in not_won])
    done &= stage(f"Won games drawn at random, depth {QUICK}:",
                  [(g, plan_won_game(g)) for g in won_sample(games, args.won_games)])
    if done:
        deep = [(g, plan_list([(p, "", DEEP) for ply in suspects(g, scores) for p in (ply, ply + 1)
                               if p < len(g.uci)])) for g in not_won]
        done = stage(f"Suspected mistakes, depth {DEEP}:", deep)
    if done:
        shown = [(g, plan_list([(ply, "", DEEPEST), (ply + 1, "", DEEPEST)])) for g, ply in example_positions(games)]
        done = stage(f"Example positions, depth {DEEPEST}:", shown)
    if done:
        wanted = defaultdict(set)
        fair, wrong = fair_sample(games, scores, args.won_games), mistakes(games, scores)
        for name, answers in load_answers(args.work, "moves").items():
            if args.only and name not in args.only:
                continue
            for depth, group in ((QUICK, [(g, ply) for part in fair for g, ply in part]),
                                 (DEEP, [(m["game"], m["ply"]) for m in wrong])):
                for game, ply in group:
                    row = answers.get((game.match, game.number, ply))
                    if row and scores.cost(game, ply, row["best"], depth) is None:
                        wanted[game].add((ply, row["best"], depth))
        stage("Moves chosen by other versions:", [(g, plan_list(sorted(w))) for g, w in wanted.items()])


def won_sample(games, count):
    """Won games of the main match in a random but repeatable order."""
    won = [g for g in main_games(games) if g.outcome == "win"]
    random.Random(1).shuffle(won)
    return won[:count]


def example_positions(games):
    by_number = {(g.match, g.number): g for g in games}
    for match, number, move in EXAMPLES:
        game = by_number.get((match, number))
        if game:
            yield game, 2 * (move - 1) + (game.tal == BLACK)


# ---------------------------------------------------------------------------
# Positions put to other versions, and their answers
# ---------------------------------------------------------------------------


def undecided_turns(games, scores):
    for game in games:
        for ply in game.turns():
            before = scores.before(game, ply, QUICK)
            if before is not None and abs(before) < UNDECIDED and game.notes[ply]["depth"] >= 2:
                yield game, ply


def fair_sample(games, scores, won_games):
    """Undecided positions with Tal to move, chosen without looking at whether
    Tal's move was good: all of them from the lost and drawn games, and a
    random draw from the judged won games."""
    order = sorted(games, key=lambda g: (g.match, g.number))
    not_won = list(undecided_turns([g for g in order if g.outcome != "win"], scores))
    chosen = {id(g) for g in won_sample(games, won_games)}
    won = list(undecided_turns([g for g in order if id(g) in chosen], scores))
    picked = random.Random(20261224).sample(won, min(WON_POSITIONS, len(won)))
    return not_won, sorted(picked, key=lambda p: (p[0].match, p[0].number, p[1]))


def mistakes(games, scores, depth=DEEP):
    """Confirmed mistakes in the games Tal did not win, with everything the
    tables need."""
    found = []
    for game in games:
        if game.outcome == "win":
            continue
        for ply in game.turns():
            cost = scores.cost(game, ply, game.uci[ply], depth)
            if cost is None or cost < MISTAKE:
                continue
            before, after = scores.before(game, ply, depth), scores.before(game, ply + 1, depth)
            if before > -UNDECIDED and after < UNDECIDED:
                found.append({"game": game, "ply": ply, "cost": cost, "before": before, "after": after,
                              "note": game.notes[ply], "phase": phase(game.fens[ply])})
    return found


def key_of(item):
    return item["game"].match, item["game"].number, item["ply"]


def new_cost(item, answers, scores):
    """What the move of another version would have cost instead, or None if unknown."""
    row = answers.get(key_of(item))
    return scores.cost(item["game"], item["ply"], row["best"], DEEP) if row else None


def noticed_at(item, answers):
    """Shown the position after the mistake, at which depth did a version's
    score fall by at least half of what the mistake cost, and stay there?
    None if never. The number counts from Tal's own move, like Tal's depth."""
    row = answers.get(key_of(item))
    if not row or item["note"]["own"] is None:
        return None
    line = clip(item["note"]["own"]) - item["cost"] / 2
    trail = [(depth, -score) for depth, score, _ in row["trail"]]
    return next((d + 1 for k, (d, _) in enumerate(trail) if all(score <= line for _, score in trail[k:])), None)


def answered_all(answers, wrong):
    """Has this version been asked about (nearly) all of the mistakes?"""
    known = sum(key_of(m) in answers for m in wrong)
    return known >= 0.95 * len(wrong) > 0


def kind_of_mistake(item, scores):
    """Sorts a mistake by what happens to Tal along the judge's line."""
    game, ply = item["game"], item["ply"]
    if item["phase"] <= 5:
        return "endgame"
    reply = scores.get(game, ply + 1, "", DEEP)
    if reply is None:
        return "no material lost in the judge's line"
    if reply["mate"] is not None:
        return "king attacked"
    board, sign = Board(game.fens[ply + 1]), 1 if game.tal == WHITE else -1
    change, checks = [game.lead(ply + 1) - game.lead(ply)], 0
    for number, text in enumerate(reply["pv"][:30], 2):  # half-moves counted from Tal's mistake = 1
        board = board.play(from_uci(text))
        checks += number <= 16 and board.turn == game.tal and board.in_check()
        change.append(material(board.fen()) * sign - game.lead(ply))
    if checks >= 3:
        return "king attacked"
    for at in range(len(change)):
        if all(lead <= -2 for lead in change[at:]):  # two pawns or more gone, and never won back
            inside = at + 1 <= item["note"]["depth"]
            return "material lost, starting " + ("inside" if inside else "beyond") + " Tal's depth"
    return "no material lost in the judge's line"


def load_answers(work, what):
    """{name: {(match, game, half-move): row}} from the files DIR/<what>-<name>.jsonl."""
    found = {}
    for path in sorted(work.glob(f"{what}-*.jsonl")):
        rows = map(json.loads, path.read_text().splitlines())
        found[path.stem[len(what) + 1:]] = {(r["match"], r["game"], r["ply"]): r for r in rows}
    return found


def engine_command(args, games, scores):
    options = dict(item.split("=", 1) for item in args.set)
    program = str(ROOT / args.engine) if (ROOT / args.engine).exists() else args.engine
    what = args.what.split(",")
    if "static" in what:
        fens = set()
        by_number = {(g.match, g.number): g for g in games}
        for match, number, ply, move, _ in scores.rows:
            if not move and (match, number) in by_number:
                fens.add(by_number[match, number].fens[ply])
        fens = sorted(fen for fen in fens if not Board(fen).in_check())
        values = dict(zip(fens, static_scores(program, options, fens)))
        (args.work / f"static-{args.name}.json").write_text(json.dumps(values))
        print(f"{args.name}: evaluated {len(fens)} positions without look-ahead")
    wrong = [(m["game"], m["ply"]) for m in mistakes(games, scores)]
    if "moves" in what:
        fair = fair_sample(games, scores, args.won_games)
        ask_engine(args, program, options, "moves", dict.fromkeys(fair[0] + fair[1] + wrong))
    if "after" in what:
        ask_engine(args, program, options, "after", dict.fromkeys(wrong))


def ask_engine(args, program, options, what, positions):
    """"moves": what would this program play where Tal had to move? "after":
    what does it think of the position after Tal's mistake? It looks at as
    many positions as Tal did in the game, times --effort (or --nodes)."""
    path = args.work / f"{what}-{args.name}.jsonl"
    known = load_answers(args.work, what).get(args.name, {})
    queue = [(g, ply) for g, ply in positions if (g.match, g.number, ply) not in known]
    random.Random(5).shuffle(queue)
    lock, start = threading.Lock(), time.time()

    def work(engine):
        while True:
            with lock:
                if not queue or time.time() - start > args.seconds:
                    return
                game, ply = queue.pop(0)
            note = game.notes[ply]
            nodes = args.nodes or int(max(note["nodes"], note["used"] * SPEED) * args.effort)
            engine.new_game()
            answer = engine.search(game.uci[:ply + (what == "after")], f"nodes {nodes}")
            row = {"match": game.match, "game": game.number, "ply": ply, "best": answer["best"],
                   "nodes": nodes, "trail": answer["trail"]}
            with lock, path.open("a") as out:
                out.write(json.dumps(row) + "\n")

    in_parallel(args.threads, program, dict({"Hash": 32}, **options), work)
    print(f"{args.name}, {what}: {time.time() - start:.0f} s, still to do: {len(queue)}")


# ---------------------------------------------------------------------------
# Tables
# ---------------------------------------------------------------------------


def table(title, head, rows):
    print(f"\n### {title}\n")
    print("| " + " | ".join(head) + " |")
    print("|" + "---|" * len(head))
    for row in rows:
        print("| " + " | ".join(str(cell) for cell in row) + " |")


def mean(values):
    values = list(values)
    return sum(values) / len(values) if values else float("nan")


def middle(values):
    values = list(values)
    return statistics.median(values) if values else float("nan")


def at_share(values, share):
    values = sorted(values)
    return values[min(len(values) - 1, int(share * len(values)))]


def pawns(value):
    return "?" if value is None else f"{value / 100:+.2f}"


def per_100(values, limit):
    return 100 * mean(v >= limit for v in values)


def stage_of(value):
    return next(name for name, low, high in STAGES if low <= value <= high)


def report_command(args, games, scores):
    statics = {p.stem[7:]: json.loads(p.read_text()) for p in sorted(args.work.glob("static-*.json"))}
    wrong = mistakes(games, scores)
    for item in wrong:
        item["kind"] = kind_of_mistake(item, scores)
    judged_won = [g for g in won_sample(games, args.won_games) if scores.get(g, g.turns()[0], "", QUICK)]
    report_games(games, scores, judged_won)
    report_depth(games)
    report_clock(games)
    if not judged_won and not any(scores.before(g, g.turns()[0], QUICK) is not None for g in games):
        print("\nThe judge has not looked at these games yet. Run the command 'judge' for the rest.")
        return
    report_evaluation(games, scores, judged_won, statics)
    report_mistakes(args, games, scores, wrong, statics)
    report_losses(games, scores)
    report_draws(games, scores)
    report_finishing(games, scores, judged_won)
    report_situations(games, scores, judged_won)
    report_versions(args, games, scores, wrong)
    report_examples(args, games, scores, statics)


def report_games(games, scores, judged_won):
    rows = []
    for match in matches_in(games):
        part = [g for g in games if g.match == match]
        count = Counter(g.outcome for g in part)
        rows.append([match, len(part), f"{count['win']} / {count['draw']} / {count['loss']}",
                     sum(g.outcome != "win" for g in part), sum(g.match == match for g in judged_won)])
    table("Games", ["match", "games", "won / drawn / lost", "not won: all judged", "won: judged sample"], rows)
    print(f"\nPositions judged: {Counter(key[4] for key in scores.rows if not key[3])} by depth, "
          f"plus {sum(1 for key in scores.rows if key[3])} after moves chosen by other versions.")


def report_depth(games):
    rows = []
    for match in matches_in(games):
        for name, low, high in STAGES:
            tal, other = [], []
            for game in games:
                if game.match != match:
                    continue
                for ply, note in enumerate(game.notes):
                    if note and note["depth"] > 1 and note["mate"] is None and low <= phase(game.fens[ply]) <= high:
                        (tal if game.tal_moves(ply) else other).append(note)
            depth = [n["depth"] for n in tal]
            rows.append([match, f"{name} ({low}-{high})", len(tal),
                         f"{middle(depth):.0f} ({at_share(depth, .1)}-{at_share(depth, .9)})",
                         f"{middle(n['nodes'] for n in tal) / 1e6:.2f} million",
                         f"{middle(n['used'] for n in tal):.2f} s",
                         f"{middle(n['nodes'] ** (1 / n['depth']) for n in tal):.1f}",
                         f"{middle(n['depth'] for n in other):.0f}",
                         f"{middle(n['nodes'] for n in other) / 1e6:.2f} million"])
    table("Depth by stage (moves with a forced mate or a single choice left out)",
          ["match", "stage", "Tal's moves", "Tal's depth, median (middle 80%)", "positions looked at",
           "time", "growth per half-move", "Stockfish's depth", "its positions"], rows)


def report_clock(games):
    rows = []
    for match in matches_in(games):
        for outcome in ("win", "draw", "loss"):
            part = [g for g in games if g.match == match and g.outcome == outcome]
            if not part:
                continue
            cells = []
            for number in (20, 40, 60):
                left = [g.notes[p]["left"] for g in part for p in g.turns() if p // 2 + 1 == number]
                cells.append(f"{middle(left):.1f} s (lowest {min(left):.1f}; {len(left)} games)" if left else "-")
            last = [g.notes[g.turns()[-1]]["left"] for g in part]
            share = [sum(g.notes[p]["used"] for p in g.turns()) / (10 + 0.1 * len(g.turns())) for g in part]
            rows.append([match, outcome, len(part), f"{middle(len(g.uci) / 2 for g in part):.0f}", *cells,
                         f"{middle(last):.1f} s (lowest {min(last):.1f})", f"{100 * middle(share):.0f}%"])
    table("Tal's clock (10 s + 0.1 s a move)", ["match", "result", "games", "length", "left at move 20",
          "at move 40", "at move 60", "at the end", "share of its time used"], rows)


def quiet_turns(game, scores):
    """Tal to move, not in check, and the judge's move is neither a capture nor a
    promotion, so an evaluation without look-ahead can fairly be compared."""
    for ply in game.turns():
        row, note = scores.get(game, ply, "", QUICK), game.notes[ply]
        if row is None or row["mate"] is not None or note["mate"] is not None or note["own"] is None:
            continue
        board, best = Board(game.fens[ply]), from_uci(row["best"])
        if not board.in_check() and not board.is_capture(best) and not best[2]:
            yield ply, row["cp"], note["own"]


def report_evaluation(games, scores, judged_won, statics):
    items = []
    for group, part in (("not won", [g for g in games if g.outcome != "win"]), ("won", judged_won)):
        for game in part:
            sign = 1 if game.tal == WHITE else -1
            for ply, truth, own in quiet_turns(game, scores):
                fen = game.fens[ply]
                values = {"Tal, after its search": clip(own)}
                values.update({f"{name}, no look-ahead": clip(s[fen] * sign)
                               for name, s in statics.items() if fen in s})
                items.append((group, phase(fen), truth, values, game.lead(ply), id(game)))
    names = ["Tal, after its search"] + [f"{name}, no look-ahead" for name in statics]
    everything = [("all undecided", lambda i: True), ("  from games won", lambda i: i[0] == "won"),
                  ("  from games not won", lambda i: i[0] == "not won")]
    everything += [(f"{name} ({low}-{high})", lambda i, low=low, high=high: low <= i[1] <= high)
                   for name, low, high in STAGES]
    rows = []
    for title, test in everything:
        part = [i for i in items if test(i) and abs(i[2]) <= UNDECIDED]
        for name in names:
            pairs = [(i[3][name], i[2]) for i in part if name in i[3]]
            if not pairs:
                continue
            clear = [(a, b) for a, b in pairs if abs(b) >= 100]
            rows.append([title, name, len(pairs), f"{mean(abs(a - b) for a, b in pairs) / 100:.2f}",
                         pawns(mean(a - b for a, b in pairs)), f"{correlation(pairs):.2f}",
                         f"{100 * mean((a > 0) != (b > 0) for a, b in clear):.0f}% of {len(clear)}" if clear else "-"])
    table("How far off is the evaluation? Quiet, undecided positions with Tal to move",
          ["positions", "whose score", "count", "average distance from the judge", "average tilt in Tal's favour",
           "agreement (correlation)", "names the wrong side, when the judge says 1.00 or more"], rows)
    part = [i for i in items if i[4] >= 2 and -UNDECIDED <= i[2] <= 50]
    table("More material but not better: Tal two or more pawns ahead, yet the judge says +0.50 or less",
          ["whose score", "positions", "games", "average score for Tal"],
          [["the judge", len(part), len({i[5] for i in part}), pawns(mean(i[2] for i in part))]]
          + [[name, len(own), len({i[5] for i in own}), pawns(mean(i[3][name] for i in own))]
             for name in names if (own := [i for i in part if name in i[3]])])


def correlation(pairs):
    """1 = moves in step with the judge, 0 = no connection."""
    if len(pairs) < 3:
        return float("nan")
    ma, mb = mean(a for a, _ in pairs), mean(b for _, b in pairs)
    top = sum((a - ma) * (b - mb) for a, b in pairs)
    return top / math.sqrt(sum((a - ma) ** 2 for a, _ in pairs) * sum((b - mb) ** 2 for _, b in pairs))


def report_mistakes(args, games, scores, wrong, statics):
    quick = mistakes(games, scores, QUICK)
    deep = {key_of(m) for m in wrong}
    kept = sum(key_of(m) in deep for m in quick)
    print(f"\n### Mistakes in the games Tal did not win\n\nAt depth {QUICK}: {len(quick)}. Still mistakes at depth "
          f"{DEEP}: {kept}. With borderline cases that became mistakes at depth {DEEP}: {len(wrong)}, in "
          f"{len({id(m['game']) for m in wrong})} games. Serious: {sum(m['cost'] >= SERIOUS for m in wrong)}.")
    if not wrong:
        return
    known = [m for m in wrong if m["note"]["own"] is not None]
    gap = [clip(m["note"]["own"]) - m["before"] for m in known]
    left = [m["note"]["left"] for m in wrong]
    print(f"\nTal's own score when it made them (known for {len(known)}): "
          f"0.00 or better {sum(m['note']['own'] >= 0 for m in known)}, "
          f"+1.00 or better {sum(m['note']['own'] >= 100 for m in known)}. Compared with the judge just before "
          f"the move: too rosy by 1.00 or more {sum(g >= 100 for g in gap)}, within 1.00 "
          f"{sum(-100 < g < 100 for g in gap)}, too gloomy {sum(g <= -100 for g in gap)}. Clock left: median "
          f"{middle(left):.1f} s, lowest {min(left):.1f} s. Median depth "
          f"{middle(m['note']['depth'] for m in wrong):.0f}.")
    sides = {name: [] for name in statics}
    for m in wrong:
        for name, values in statics.items():
            fen = m["game"].fens[m["ply"]]
            if fen in values:
                sides[name].append(values[fen] * (1 if m["game"].tal == WHITE else -1))
    print("\nMedian score just before the mistake: judge " + pawns(middle(m["before"] for m in wrong))
          + ", Tal after its search " + pawns(middle(m["note"]["own"] for m in known))
          + "".join(f", {name} without look-ahead {pawns(middle(v))}" for name, v in sides.items())
          + ". Just after: judge " + pawns(middle(m["after"] for m in wrong)) + ".")
    moves = {n: a for n, a in load_answers(args.work, "moves").items() if answered_all(a, wrong)}
    moves = {n: a for n, a in moves.items() if all(new_cost(m, a, scores) is not None for m in wrong)}
    after = {n: a for n, a in load_answers(args.work, "after").items() if answered_all(a, wrong)}
    for key, title in (("stage", "stage"), ("kind", "what the judge's line shows")):
        groups = defaultdict(list)
        for m in wrong:
            groups[stage_of(m["phase"]) if key == "stage" else m["kind"]].append(m)
        table(f"Mistakes by {title}",
              [title, "mistakes", "serious", "games", "median cost", *(f"{n} avoids" for n in moves),
               *(f"{n} does not notice afterwards" for n in after)],
              [[name, len(part), sum(m["cost"] >= SERIOUS for m in part), len({id(m["game"]) for m in part}),
                f"{middle(m['cost'] for m in part) / 100:.2f}",
                *(sum(new_cost(m, a, scores) < MISTAKE for m in part) for a in moves.values()),
                *(sum(noticed_at(m, a) is None for m in part) for a in after.values())]
               for name, part in sorted(groups.items(), key=lambda g: -len(g[1]))])
    rows = []
    for m in wrong:
        game, ply, note = m["game"], m["ply"], m["note"]
        instead = [to_san(Board(game.fens[ply]), from_uci(a[key_of(m)]["best"]))
                   + f" ({new_cost(m, a, scores) / 100:.2f})" for a in moves.values()]
        rows.append([short_name(game), game.move_name(ply), stage_of(m["phase"]), m["kind"], pawns(m["before"]),
                     pawns(m["after"]), pawns(note["own"]), note["depth"], f"{note['left']:.1f} s", *instead])
    table("Every one of these mistakes",
          ["match / game", "move", "stage", "what the judge's line shows", "judge before", "judge after",
           "Tal's own score", "Tal's depth", "clock left", *(f"{n} plays (cost)" for n in moves)], rows)


def short_name(game):
    level = re.search(r"elo(\d+)", game.match)
    return f"{level.group(1) if level else game.match} / {game.number}"


def report_losses(games, scores):
    """For each lost game: the last move after which the judge never again said better than -2.00."""
    rows, late = [], []
    for game in games:
        if game.outcome != "loss":
            continue
        curve = {p: scores.before(game, p, QUICK) for p in range(len(game.uci)) if game.notes[p]}
        if None in curve.values():
            continue
        last = max(p for p, value in curve.items() if value > -200)
        ply = last if game.tal_moves(last) else last - 1
        noticed = max([p for p in game.turns() if game.notes[p]["own"] is not None and game.notes[p]["own"] > -200],
                      default=ply)
        late.append((noticed - ply) // 2)
        rows.append([short_name(game), game.move_name(ply),
                     stage_of(phase(game.fens[ply])), f"{game.lead(ply):+d}", pawns(scores.before(game, ply, QUICK)),
                     pawns(scores.before(game, ply + 1, QUICK)), pawns(game.notes[ply]["own"]),
                     game.notes[ply]["depth"], f"{game.notes[ply]['left']:.1f} s", noticed // 2 + 1,
                     (len(game.uci) + 1) // 2])
    table(f"The {len(rows)} lost games: the move that lost for good (depth {QUICK})",
          ["match / game", "move", "stage", "Tal's material lead", "judge before", "judge after", "Tal's own score",
           "Tal's depth", "clock left", "last move with own score above -2.00", "game ended at move"], rows)
    if late:
        print(f"\nTal's own score fell below -2.00 for good a median of {middle(late):.0f} moves later.")


def report_draws(games, scores):
    rows = []
    for game in games:
        if game.outcome != "draw":
            continue
        best = max((scores.before(game, p, QUICK), p) for p in game.turns())
        own = max((game.notes[p]["own"], p) for p in game.turns() if game.notes[p]["own"] is not None)
        rows.append([short_name(game), (len(game.uci) + 1) // 2,
                     game.ending.replace("Draw by ", ""), f"{pawns(best[0])} at move {best[1] // 2 + 1}",
                     f"{pawns(own[0])} at move {own[1] // 2 + 1}"])
    table("The drawn games", ["match / game", "length", "drawn by", "judge's best score for Tal",
          "Tal's own best score"], rows)


def report_finishing(games, scores, judged_won):
    rows = []
    for limit in (300, 500):
        start, needed = [], []
        for game in judged_won:
            first = next((p for p in game.turns() if (scores.before(game, p, QUICK) or 0) >= limit), None)
            if first is not None:
                start.append(first // 2 + 1)
                needed.append(sum(p >= first for p in range(len(game.uci)) if game.tal_moves(p)))
        slipped = [g for g in main_games(games) if g.outcome != "win"
                   and any((scores.before(g, p, QUICK) or 0) >= limit for p in g.turns())]
        wins = sum(g.outcome == "win" for g in main_games(games))
        rows.append([pawns(limit), len(needed), f"{middle(start):.0f}" if start else "-",
                     f"{middle(needed):.0f} (90% within {at_share(needed, .9)}, longest {max(needed)})"
                     if needed else "-",
                     f"{len(slipped)} of {len(slipped) + wins}: "
                     + ", ".join(f"{g.number} ({g.outcome})" for g in slipped)])
    table("Finishing won games (main match)", ["judge first says", "won games judged", "median move when it says so",
          "Tal's moves from there to the end", "reached it but did not win"], rows)


def report_situations(games, scores, judged_won):
    """How often does Tal go wrong, depending on what the position looks like?"""
    tests = [("enemy pieces aimed at Tal's king", str(n), lambda f, n=n: min(f["attackers"], 3) == n) for n in range(4)]
    tests += [("Tal's material", "behind", lambda f: f["lead"] < 0),
              ("Tal's material", "level", lambda f: f["lead"] == 0),
              ("Tal's material", "1 or 2 pawns ahead", lambda f: 1 <= f["lead"] <= 2),
              ("Tal's material", "3 or more ahead", lambda f: f["lead"] >= 3),
              ("Tal's move", "takes a pawn", lambda f: f["takes"] == "P"),
              ("Tal's move", "takes a piece", lambda f: f["takes"] in ("N", "B", "R", "Q")),
              ("Tal's move", "takes nothing", lambda f: f["takes"] == "."),
              ("enemy queen", "on the board", lambda f: f["queen"]), ("enemy queen", "gone", lambda f: not f["queen"])]
    groups = []
    for part in ([g for g in games if g.outcome != "win"], judged_won):
        facts = []
        for game, ply in undecided_turns(part, scores):
            cost = scores.cost(game, ply, game.uci[ply], QUICK)
            if cost is None:
                continue
            board, move = Board(game.fens[ply]), from_uci(game.uci[ply])
            facts.append({"cost": cost, "lead": game.lead(ply), "takes": board.sq[move[1]].upper(),
                          "attackers": king_attackers(board, game.tal),
                          "queen": ("q" if game.tal == WHITE else "Q") in board.sq})
        groups.append(facts)
    rows = []
    for title, name, test in tests:
        cells = []
        for facts in groups:
            costs = [f["cost"] for f in facts if test(f)]
            cells += [len(costs), f"{per_100(costs, MISTAKE):.0f} / {per_100(costs, SERIOUS):.0f}" if costs else "-"]
        rows.append([title, name + (" or more" if name == "3" else ""), *cells])
    table("When does Tal go wrong? Undecided positions, "
          f"moves costing 1.00 / 3.00 or more per 100 moves (depth {QUICK})",
          ["what", "", "games not won: moves", "per 100", "won games: moves", "per 100"], rows)


def report_versions(args, games, scores, wrong):
    """The trap here: the lost and drawn games were picked because Tal went wrong
    in them, so any other program looks better there, even one of equal strength.
    Only the whole match, with won games at their true weight, is a fair test."""
    answers = load_answers(args.work, "moves")
    not_won, won = fair_sample(games, scores, args.won_games)
    pool = sum(1 for _ in undecided_turns(won_sample(games, args.won_games), scores))
    all_won = sum(g.outcome == "win" for g in main_games(games))
    weight = pool / max(1, len(won)) * all_won / max(1, args.won_games)
    rows = []
    for name, given in answers.items():
        sets = []
        for part in (not_won, won):
            costs = []
            for game, ply in part:
                row = given.get((game.match, game.number, ply))
                pair = (scores.cost(game, ply, game.uci[ply], QUICK),
                        scores.cost(game, ply, row["best"], QUICK) if row else None)
                if None not in pair:
                    costs.append((game, *pair))
            sets.append(costs)
        if len(sets[0]) + len(sets[1]) < 0.95 * (len(not_won) + len(won)):
            continue
        whole = [(g, a, b, 1.0) for g, a, b in sets[0] if g.match == games[0].match]
        whole += [(g, a, b, weight) for g, a, b in sets[1]]
        for title, part in (("games not won", [(*c, 1.0) for c in sets[0]]),
                            ("won games", [(*c, 1.0) for c in sets[1]]),
                            ("whole main match (weighted)", whole)):
            cells = [title, name, len(part)]
            for measure in (lambda v: v / 100, lambda v: 100.0 * (v >= MISTAKE), lambda v: 100.0 * (v >= SERIOUS)):
                played, new = weighted(part, 1, measure), weighted(part, 2, measure)
                low, high = error_range(part, measure)
                cells.append(f"{played:.2f} -> {new:.2f} ({low:+.2f} to {high:+.2f})")
            for limit in (MISTAKE, SERIOUS):
                gone, fresh = sum(a >= limit > b for _, a, b, _ in part), sum(b >= limit > a for _, a, b, _ in part)
                cells.append("-" if part is whole else f"{gone} / {fresh}")
            rows.append(cells)
    if rows:
        table("The same positions given to other versions: "
              f"as played -> version (95% range of the difference), depth {QUICK}",
              ["positions from", "version", "count", "average cost of a move", "moves costing 1.00+ per 100",
               "moves costing 3.00+ per 100", "1.00+: gone / new", "3.00+: gone / new"], rows)
    rows = []
    for name, given in answers.items():
        costs = [(m, new_cost(m, given, scores)) for m in wrong]
        if not answered_all(given, wrong) or any(cost is None for _, cost in costs):
            continue
        rows_of = [given[key_of(m)] for m in wrong]
        serious = [cost for m, cost in costs if m["cost"] >= SERIOUS]
        rows.append([name, sum(r["best"] == m["game"].uci[m["ply"]] for r, m in zip(rows_of, wrong)),
                     f"{middle(max([t[0] for t in r['trail']], default=0) for r in rows_of):.0f}",
                     f"{sum(cost < MISTAKE for _, cost in costs)} of {len(costs)}",
                     f"{sum(cost < MISTAKE for cost in serious)} of {len(serious)}"])
    if rows:
        table(f"Tal's {len(wrong)} mistakes given to other versions (depth {DEEP})",
              ["version", "same move again", "its median depth", "mistake avoided", "serious mistake avoided"], rows)
    for name, given in load_answers(args.work, "after").items():
        if not answered_all(given, wrong):
            continue
        found = [(m, noticed_at(m, given)) for m in wrong]
        seen = [(m, depth) for m, depth in found if depth is not None]
        reached = middle(max(t[0] for t in r["trail"]) for r in given.values())
        serious = [depth for m, depth in found if m["cost"] >= SERIOUS]
        print(f"\n{name}, shown the position after each mistake (median depth reached {reached:.0f}): its score "
              f"fell by at least half of what the mistake cost in {len(seen)} of {len(found)} cases, and did not in "
              f"{len(found) - len(seen)}. Serious mistakes not noticed: {sum(d is None for d in serious)} of "
              f"{len(serious)}. When it noticed, that took a median of "
              f"{middle(depth - m['note']['depth'] for m, depth in seen):.0f} more half-moves than Tal had looked.")


def weighted(part, column, measure):
    return sum(measure(item[column]) * item[3] for item in part) / sum(item[3] for item in part)


def error_range(part, measure, rounds=2000):
    """95% range of (version - as played), found by redrawing whole games at
    random many times. Moves of one game hang together, so games are drawn,
    not single moves."""
    by_game = defaultdict(lambda: [0.0, 0.0])
    for game, a, b, w in part:
        by_game[id(game)][0] += (measure(b) - measure(a)) * w
        by_game[id(game)][1] += w
    sums, rng, found = sorted(by_game.values()), random.Random(1), []
    for _ in range(rounds):
        drawn = rng.choices(sums, k=len(sums))
        found.append(sum(d for d, _ in drawn) / sum(w for _, w in drawn))
    found.sort()
    return found[int(0.025 * rounds)], found[int(0.975 * rounds)]


def report_examples(args, games, scores, statics):
    print(f"\n### Example positions (checked at depth {DEEPEST})")
    for game, ply in example_positions(games):
        row, reply = scores.get(game, ply, "", DEEPEST), scores.get(game, ply + 1, "", DEEPEST)
        if not row or not reply:
            continue
        note, fen = game.notes[ply], game.fens[ply]
        mate = f", mate in {abs(reply['mate'])}" if reply["mate"] else ""
        print(f"\n**{short_name(game)}, move {ply // 2 + 1}, "
              f"Tal is {'White' if game.tal == WHITE else 'Black'}**\n\n    {fen}\n\n"
              f"Played {game.move_name(ply)} (own score {pawns(note['own'])}, depth {note['depth']}, "
              f"{note['left']:.1f} s left). "
              f"Judge before: {pawns(capped(row))}, after: {pawns(-capped(reply))}{mate}. "
              f"Better: {written_line(fen, row['pv'], 5)}. "
              f"The answer: {written_line(game.fens[ply + 1], reply['pv'], 11)}.")
        sign = 1 if game.tal == WHITE else -1
        both = [f"{name} {pawns(v[fen] * sign)} before, {pawns(v[game.fens[ply + 1]] * sign)} after"
                for name, v in statics.items() if fen in v and game.fens[ply + 1] in v]
        others = [f"{name} plays {to_san(Board(fen), from_uci(a[game.match, game.number, ply]['best']))}"
                  for name, a in load_answers(args.work, "moves").items() if (game.match, game.number, ply) in a]
        if both or others:
            print("Without look-ahead: " + "; ".join(both or ["-"])
                  + ". Other versions: " + "; ".join(others or ["-"]) + ".")


# ---------------------------------------------------------------------------
# "data": do Tal's training positions contain what goes wrong in its games?
# ---------------------------------------------------------------------------


def read_records(path, wanted):
    """Unpacks 32-byte training records (docs/phase2-design.md, 5.1). Returns
    (pieces as (square, kind 0-5, colour), judge's score from White's side, Black to move)."""
    found = []
    with path.open("rb") as handle:
        for index in wanted:
            handle.seek(index * 32)
            data = handle.read(32)
            occupied, (score,), flags = struct.unpack_from("<Q", data)[0], struct.unpack_from("<h", data, 24), data[27]
            pieces, k = [], 0
            for s in range(64):
                if occupied >> s & 1:
                    half_byte = data[8 + k // 2] >> (4 * (k % 2)) & 15
                    pieces.append((s, half_byte & 7, half_byte >> 3))
                    k += 1
            found.append((pieces, -score if flags & 1 else score, flags & 1))
    return found


def record_fen(pieces, black_to_move):
    board = Board("8/8/8/8/8/8/8/8 w - - 0 30")
    for s, kind, colour in pieces:
        board.sq[s] = "PNBRQK"[kind] if colour == WHITE else "pnbrqk"[kind]
    board.turn = BLACK if black_to_move else WHITE
    return board.fen()


def chess_knowledge(fen):
    """The usual hand-typed ideas as numbers, White minus Black, in groups."""
    board, ph = Board(fen), phase(fen) / 24
    pawns_on = [[s for s in range(64) if board.sq[s] == p] for p in "Pp"]
    files = [[sum(s & 7 == f for s in own) for f in range(8)] for own in pawns_on]
    guarded = [{t for s in own for t in PAWN_TARGETS[c][s]} for c, own in enumerate(pawns_on)]
    kings = [board.king(WHITE), board.king(BLACK)]
    f = {k: [0.0, 0.0] for k in ("N", "B", "R", "Q", "press", "attackers", "shield", "open", "passed",
                                 "advanced", "lonely", "doubled", "pair", "rook files")}
    for s, ch in enumerate(board.sq):
        kind, c = ch.upper(), WHITE if ch.isupper() else BLACK
        if kind in ".PK":
            continue
        squares = reach(board, s, kind)
        f[kind][c] += sum(t not in guarded[1 - c] and (board.sq[t] == "." or board.sq[t].isupper() != (c == WHITE))
                          for t in squares)
        hits = sum(t == kings[1 - c] or t in KING_STEPS[kings[1 - c]] for t in squares)
        f["press"][c] += hits * {"N": 2, "B": 2, "R": 3, "Q": 5}[kind]
        f["attackers"][c] += hits > 0
        f["pair"][c] += kind == "B"
        if kind == "R" and not files[c][s & 7]:
            f["rook files"][c] += 1 + (not files[1 - c][s & 7])
    for c in (WHITE, BLACK):
        up, kf, kr = 1 if c == WHITE else -1, kings[c] & 7, kings[c] >> 3
        for file in range(max(0, kf - 1), min(7, kf + 1) + 1):
            f["open"][c] += not files[c][file]
            f["shield"][c] += any(s & 7 == file and (s >> 3) - kr in (up, 2 * up) for s in pawns_on[c])
        for s in pawns_on[c]:
            blocked = any(abs((p & 7) - (s & 7)) <= 1 and ((p >> 3) - (s >> 3)) * up > 0 for p in pawns_on[1 - c])
            if not blocked:
                f["passed"][c] += 1
                f["advanced"][c] += max(0, ((s >> 3) if c == WHITE else 7 - (s >> 3)) - 2) ** 2
            f["lonely"][c] += not any(files[c][n] for n in ((s & 7) - 1, (s & 7) + 1) if 0 <= n < 8)
        f["doubled"][c] = sum(max(0, n - 1) for n in files[c])
        f["pair"][c] = f["pair"][c] >= 2
        f["press together"] = f.get("press together", [0, 0])
        f["press together"][c] = f["press"][c] * max(0, f["attackers"][c] - 1)
    d = {name: both[0] - both[1] for name, both in f.items()}
    return {"piece activity": [d["N"], d["B"], d["R"], d["Q"], ph * (d["N"] + d["B"] + d["R"] + d["Q"])],
            "king safety": [ph * d["press"], ph * d["press together"], ph * d["shield"], ph * d["open"]],
            "pawns": [d["passed"], d["advanced"], (1 - ph) * d["advanced"], d["lonely"], d["doubled"]],
            "bishop pair and rook files": [d["pair"], d["rook files"]]}


def least_squares(rows, wanted):
    """The weights that bring sum(weight * number) as close as possible to the wanted scores."""
    n = len(rows[0])
    m = [[sum(r[i] * r[j] for r in rows) + (1e-6 if i == j else 0) for j in range(n)]
         + [sum(r[i] * w for r, w in zip(rows, wanted))] for i in range(n)]
    for i in range(n):
        p = max(range(i, n), key=lambda k: abs(m[k][i]))
        m[i], m[p] = m[p], m[i]
        for k in range(n):
            if k != i:
                factor = m[k][i] / m[i][i]
                m[k] = [a - factor * b for a, b in zip(m[k], m[i])]
    return [m[i][n] / m[i][i] for i in range(n)]


def data_command(args, games, scores):
    files = [args.data / f"sf8-seed{seed}.bin" for seed in (1001, 1002, 1003, 1004)]
    rng, sets = random.Random(7), []
    for path in files:
        total = path.stat().st_size // 32
        sets.append(read_records(path, sorted(rng.sample(range(total), min(args.records, total)))))
    groups = {"training positions (Tal against itself)":
              [(record_fen(p, b), score) for part in sets for p, score, b in part]}
    won = won_sample(games, args.won_games)
    not_won = [g for g in main_games(games) if g.outcome != "win"]
    for title, part in (("main match, won games", won), ("main match, games not won", not_won)):
        groups[title] = [(g.fens[p], cp * (1 if g.tal == WHITE else -1))
                         for g in part for p, cp, _ in quiet_turns(g, scores)]
    rows = []
    for title, items in groups.items():
        for name, low in (("all stages", 0), ("full board and middlegame", 12)):
            part = [(material(fen), score) for fen, score in items if phase(fen) >= low and abs(score) <= 2000]
            ahead = [(lead, score) if lead > 0 else (-lead, -score) for lead, score in part if abs(lead) >= 2]
            rows.append([title, name, len(part), f"{100 * len(ahead) / len(part):.0f}%",
                         f"{100 * sum(s <= 50 for _, s in ahead) / len(part):.1f}%",
                         f"{100 * sum(s <= -100 for _, s in ahead) / len(part):.1f}%"])
    table("More material but not better: how often?",
          ["quiet positions from", "stage", "count", "one side 2+ pawns ahead",
           "... yet at most +0.50 for that side", "... yet -1.00 or worse for it"], rows)

    # Could a few more hand-typed rules do the job? Fit them on three files, test on the fourth.
    parts = [[(record_fen(p, b), score, b) for p, score, b in part if abs(score) <= CAP] for part in sets]
    tal = [static_scores(str(ROOT / args.engine), {}, [i[0] for i in part]) for part in parts]
    judge = static_scores(args.stockfish, {}, [i[0] for i in parts[3]])
    names, numbers = [], []
    for part, typed in zip(parts, tal):
        block = []
        for (fen, _, black), value in zip(part, typed):
            ph, known = phase(fen) / 24, chess_knowledge(fen)
            names = list(known)
            block.append({"typed": [value * ph, value * (1 - ph), -1.0 if black else 1.0], **known})
        numbers.append(block)
    truth = [i[1] for i in parts[3]]
    learnt_from = [i[1] for part in parts[:3] for i in part]
    rows = []

    def add(title, guess):
        close = [(a, b) for a, b in zip(guess, truth) if abs(b) <= UNDECIDED]
        rows.append([title, f"{correlation(list(zip(guess, truth))):.2f}", f"{correlation(close):.2f}"])

    add("Tal's evaluation as typed", tal[3])
    for chosen in [[]] + [[n] for n in names] + [names]:
        def row_of(x):
            return x["typed"] + [v for name in chosen for v in x[name]]

        weights = least_squares([row_of(x) for block in numbers[:3] for x in block], learnt_from)
        extra = " + all of these" if len(chosen) == len(names) else "".join(" + " + name for name in chosen)
        add("the same, rescaled, plus who is to move" + extra,
            [sum(a * b for a, b in zip(weights, row_of(x))) for x in numbers[3]])
    add("Stockfish 19's evaluation, no look-ahead", judge)
    table(f"Agreement with Stockfish's depth-8 scores on {len(truth)} training positions kept apart "
          f"({sum(abs(t) <= UNDECIDED for t in truth)} undecided)",
          ["evaluation", "all positions", "undecided positions"], rows)


# ---------------------------------------------------------------------------
# "check": is this script itself right, and does Tal do what it announces?
# ---------------------------------------------------------------------------

PERFT = [  # positions and counts published on the Chess Programming Wiki
    (START_FEN, 3, 8902),
    ("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1", 2, 2039),
    ("8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1", 4, 43238),
    ("r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1", 3, 9467),
    ("rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8", 2, 1486),
    ("r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10", 2, 2079)]


def check_command(args):
    good = sum(perft(Board(fen), depth) == want for fen, depth, want in PERFT)
    print(f"Move rules: {good} of {len(PERFT)} published counts matched.")
    endings, wrong, announced, plies = Counter(), [], Counter(), 0
    names = sorted(p.parent.name for p in (ROOT / "results").glob("*/games.pgn"))
    everything = []
    for name in names:
        for game in load_games([name]):
            everything.append(game)
            plies += len(game.uci)
            ending = game.ending.split("(")[0].strip()
            endings[ending] += 1
            board = Board(game.fens[-1])
            if ("mates" in ending) != (not board.legal() and board.in_check()) or game.result != game.headers["Result"]:
                wrong.append((name, game.number, "ending does not fit the last position"))
            for ply in range(0, len(game.uci), 7):
                if to_san(Board(game.fens[ply]), from_uci(game.uci[ply])) != game.san[ply]:
                    wrong.append((name, game.number, ply, "written move differs"))
            for colour, player in enumerate((game.headers["White"], game.headers["Black"])):
                own = [i for i, note in enumerate(game.notes) if note and i % 2 == colour]
                first = next((k for k, i in enumerate(own) if (game.notes[i]["mate"] or 0) > 0), None)
                if player.startswith("Tal") and first is not None:
                    won = game.result == ("1-0" if colour == WHITE else "0-1") and "mates" in ending
                    announced[won and len(own) - first <= game.notes[own[first]]["mate"]] += 1
    print(f"Replayed {len(everything)} games ({plies} half-moves) from {len(names)} matches. "
          f"Problems: {wrong[:5] or 'none'}.")
    print("Endings: " + ", ".join(f"{text} {count}" for text, count in endings.most_common()) + ".")
    print(f"Mates announced by any version of Tal: {sum(announced.values())}; delivered in time: {announced[True]}.")
    if args.stockfish_check:
        engine, different, count = Engine(args.stockfish, {}), 0, 0
        for fen in random.Random(2).sample([fen for g in everything for fen in g.fens], 2000):
            engine.send(f"position fen {fen}")
            engine.send("go perft 1")
            theirs = set()
            for line in iter(engine.process.stdout.readline, ""):
                if line.startswith("Nodes searched"):
                    break
                if re.match(r"^[a-h][1-8][a-h][1-8][qrbn]?: 1$", line.strip()):
                    theirs.add(line.split(":")[0])
            different += theirs != {to_uci(m) for m in Board(fen).legal()}
            count += 1
        engine.close()
        print(f"Legal moves compared with Stockfish's in {count} positions: {different} differences.")
    if args.work and args.engine:
        search_check(args)


def search_check(args):
    """Did Tal's search overlook an answer that lay within its own depth? After a
    mistake at depth D, play the judge's answer and let the same program search
    D - 2 half-moves. If the search is sound, the score is not worse than the one
    Tal announced, because Tal had already counted on its opponent's best answer."""
    games, scores = load_games(args.match or MATCHES), Scores(args.work)
    engine = Engine(str(ROOT / args.engine), {"Hash": 32})
    gaps = []
    for m in mistakes(games, scores):
        game, ply, depth = m["game"], m["ply"], m["note"]["depth"]
        reply = scores.get(game, ply + 1, "", DEEP)
        if not reply or depth < 4 or m["note"]["own"] is None:
            continue
        if Board(game.fens[ply + 1]).play(from_uci(reply["best"])).legal():
            engine.new_game()
            found = engine.search(game.uci[:ply + 1] + [reply["best"]], f"depth {depth - 2}")
            gaps.append(capped(found) - clip(m["note"]["own"]))
    engine.close()
    print(f"Search check on {len(gaps)} mistakes: score after the judge's answer minus Tal's announced score: "
          f"median {pawns(middle(gaps))}, worse than announced by more than 0.30 in {sum(g < -30 for g in gaps)}.")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", choices=["check", "judge", "engine", "report", "data"])
    parser.add_argument("--work", type=Path, help="folder for the judge's scores and the answers")
    parser.add_argument("--match", action="append", help="a folder in results/ to look at (may be repeated)")
    parser.add_argument("--stockfish", default="stockfish", help="the judge (never limit its strength)")
    parser.add_argument("--threads", type=int, default=2)
    parser.add_argument("--seconds", type=float, default=600, help="stop starting new work after this long")
    parser.add_argument("--won-games", type=int, default=WON_GAMES)
    parser.add_argument("--only", action="append", help="judge: only the moves of this version (may be repeated)")
    parser.add_argument("--engine", help="engine, check, data: the program to ask")
    parser.add_argument("--name", help="engine: a short name for this version")
    parser.add_argument("--set", action="append", default=[], metavar="OPTION=VALUE")
    parser.add_argument("--what", default="static,moves", help="engine: static, moves, after (comma-separated)")
    parser.add_argument("--effort", type=float, default=1.0,
                        help="engine: times the positions Tal looked at in the game")
    parser.add_argument("--nodes", type=int, help="engine: a fixed number of positions instead")
    parser.add_argument("--data", type=Path, default=ROOT / "data" / "selfplay")
    parser.add_argument("--records", type=int, default=9000, help="data: positions read from each of the four files")
    parser.add_argument("--stockfish-check", action="store_true", help="check: also compare legal moves with Stockfish")
    args = parser.parse_args()
    if args.command == "check":
        return check_command(args)
    if not args.work:
        parser.error("--work is needed")
    if args.command == "engine" and not (args.engine and args.name):
        parser.error("engine needs --engine and --name")
    if args.command == "data":
        args.engine = args.engine or "builds/tal-v0.1.0"
    args.work.mkdir(parents=True, exist_ok=True)
    games, scores = load_games(args.match or MATCHES), Scores(args.work)
    commands = {"judge": judge_command, "engine": engine_command, "report": report_command, "data": data_command}
    commands[args.command](args, games, scores)
    return 0


if __name__ == "__main__":
    sys.exit(main())
