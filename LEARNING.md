# How Tal works, in plain words

This file explains every major part of Tal for someone who has never written
a chess engine. Read it top to bottom once; each part builds on the one before.
Words in **bold** are terms worth knowing, and most are listed again in the
glossary at the end. File names point to where the code lives, under
`crates/tal-core/src/` unless the name says otherwise.

## The big picture

A chess engine does three things, over and over:

1. **Generate moves**: list what is allowed in a position.
2. **Search**: look ahead through those moves and the replies to them.
3. **Evaluate**: when it has to stop looking ahead, judge who is better.

Everything else exists to make those three correct and fast. Tal currently
has no learning in it at all. Its chess values were typed in by hand.

Tal is split into two parts:

- `tal-core`: all the chess thinking. It may not touch files, the internet
  or the clock. That way the same code can later be turned into
  **WebAssembly** (a format web browsers can run) for a "play Tal in your
  browser" page.
- `tal`: a small program wrapped around the core that talks to chess apps.

## 1. The board (`bitboard.rs`, `position.rs`)

A computer stores numbers as rows of **bits** (ones and zeros). A 64-bit
number has exactly as many bits as a chess board has squares. So one number
can answer a yes/no question about every square at once. "Where are the white
pawns?" is one number with a 1 on each square that has a white pawn. That
number is called a **bitboard**.

Tal keeps eight bitboards: one per piece kind (pawn, knight, bishop, rook,
queen, king) and one per colour. "White knights" means the squares marked on
both the knight and the white bitboard. At the start: b1 and g1. The computer
checks all 64 squares in one tiny step, so it is fast. Most chess engines
work this way.

A **position** is the bitboards, a plain list of what is on each square, and
the small print: whose turn it is, castling rights, any en passant capture,
the move number, and how many single turns have passed since the last capture
or pawn move (for the 50-move rule).

A position can be written as one line of text called **FEN**. Capitals are
White, small letters are Black, and digits count empty squares. It starts at
the 8th rank. The start position is
`rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1`.

### Sliding pieces

Knights and kings are easy: for each square, the squares they attack never
change, so Tal works them out once and looks them up. Bishops, rooks and
queens are harder, because other pieces block them. Tal stores, for every
square and each of the 8 directions, the full **ray**: all the squares from
there to the edge of the board. Each of a rook's 4 rays is cut just past the
first piece in the way. Rook on a1, pawn on a4: going up, it attacks a2, a3
and a4.

(Faster methods exist, such as "magic bitboards". Tal uses the simple one
for now because it is easy to check by hand. Swapping it later is a
self-contained change whose speed-up can be measured.)

## 2. Generating moves (`movegen.rs`)

Tal first lists **pseudo-legal** moves: right for the piece, but maybe
leaving your own king in check, like moving a pinned knight. Then, to test
one, it copies the position, plays the move on the copy, and asks "is my
king attacked now?". If yes, the move is thrown away. What survives is
exactly the legal moves.

Copying the whole position for every move sounds wasteful, but it is tiny:
about as much data as two lines of text. And with no "undo a move" code,
there is less to get wrong.

The special moves are listed here too: castling (not out of, through, or into
check), en passant, and promotion to any of four pieces.

## 3. Proving the rules are right (`perft.rs`)

How do you know a move generator has no mistakes? With **perft**: play every
legal move, then every reply, and so on to a fixed depth, and count the move
sequences. Depth is counted in **half-moves**, also called **plies**: one
**ply** is one player's single turn. White has 20 first moves and Black has
20 replies, so 2 plies deep the count is 400. At 5 plies it is 4,865,609.

The correct counts for famous test positions are published. If Tal's count
is off by even one, there is a bug somewhere. Matching on several positions
is strong evidence that the moves are right.

Tal matches the published count on six positions, including ones built to
stress castling, en passant, promotion and pins. Perft does not test the draw
rules; those have their own tests.

## 4. Game rules that need history (`game.rs`, `zobrist.rs`)

Some rules depend on what happened earlier: the same position occurring
three times is a draw. Comparing whole boards would be slow, so every
position gets a **hash**: one 64-bit number that works as its fingerprint.

The method is called **Zobrist hashing**. "White knight on g1" gets its own
fixed, random-looking number. So does every other piece on every square, and
so do the turn, the castling rights and en passant. The hash mixes together
all the numbers that apply, using an operation called **XOR**. Mixing a
number in twice with XOR removes it again. So for a quiet Nf3, Tal mixes out
"knight on g1", mixes in "knight on f3" and flips the turn. There is no need
to start over.

`game.rs` keeps the past hashes and can spot checkmate, stalemate and the
other draws: repetition, the 50-move rule, and too few pieces left to give
mate. The search also checks for these itself. A mate scores huge, and a
quicker mate scores higher. A draw scores 0. In the search, a single repeat
already counts as a draw, because a side that can repeat once can do it again.

## 5. Evaluation (`eval.rs`)

When the search has to stop, something must say who is better. Tal's first
evaluation has two ingredients:

- **Material**: add up piece values. Pawn 100, knight 320, bishop 330,
  rook 500, queen 900. The unit is the **centipawn** (a hundredth of a pawn).
- **Piece-square tables**: a small bonus or penalty for each piece on each
  square. A knight on e4 gets +22; on a1 it gets -50. Pawns mostly gain by
  advancing. That is all the "chess knowledge" in the evaluation.

Kings and pawns have two tables each. In the middlegame a white king scores
best on g1 or b1; in the endgame, in the centre. (Tal cannot see whether
pawns shelter the king.) Tal blends the two scores depending on how many
pieces are left. This is called a **tapered** evaluation.

The search sees none of this. It only asks: "here is a position, what is the
score?" An agreed question and answer like that is called an **interface**.
It means the scorer can be swapped later, say for a small **neural network**
(a scorer trained on examples), without changing the search.

## 6. Search (`search.rs`)

This is the part that looks ahead.

**Minimax.** Qxb7 wins a pawn, but one reply traps your queen. Assume your
opponent will find it. So judge each move by the best reply to it, judge each
reply by your best answer, and so on. Play the move with the best outcome you
can *force*.

**Alpha-beta.** Minimax looks at far too many positions. Alpha-beta gives
the same answer while skipping most of them. The idea: suppose you already
found a move that wins a pawn. You look at a second move and see that the
opponent has a reply that wins your queen. You can stop looking at that
second move right there. It does not matter what else the opponent could
do, because that one reply is already enough to make you reject it.

**Iterative deepening.** Tal searches 1 ply deep, then 2, then 3, and so on
until time runs out. That sounds like repeated work, but each level usually
takes several times longer than the one before, so the earlier ones cost
little. And it means there is always a finished answer ready.

**Quiescence search.** If the search stopped at a fixed depth, it might stop
right after "queen takes pawn" and think it won a pawn, without seeing that
the queen gets taken back. So Tal keeps going with only captures and pawns
becoming queens. Either side may stop and take the current score, because
nobody is forced to capture. This stage does not notice checks or checkmates.

**Transposition table** (`tt.rs`), also called the **hash table**.
1.d4 Nf6 2.c4 and 1.c4 Nf6 2.d4 reach the same position. The table remembers
positions already searched. It is a long row of slots, each holding a score,
how deep the search was, and the best move if one was found. The position's
hash picks the slot. A new position overwrites the old one there. The table
uses 16 megabytes of memory by default.

**Move ordering.** Alpha-beta skips the most when the best move is tried
first. Tal tries, in order: the best move remembered from last time; captures
(pawn takes queen before queen takes pawn); promotions; "killer moves"; then
the rest, ranked by how well they have worked so far. A **killer move** is a
**quiet move** (not a capture or promotion) that just worked in a nearby line.

The last three have off switches, so anyone can measure what each is worth.
In our tests (`RESULTS.md`), quiescence search and move ordering clearly
helped. For the table the result was unclear: 60 games were too few to tell.

## 7. Time management (`timeman.rs`)

In a timed game Tal has to decide how long to think. It plans for about 30
more moves. With 60 seconds left and none added per move, that gives a
**soft limit** of 2 seconds. Once half of that is used, Tal starts no deeper
search. At the **hard limit**, here 8 seconds, it stops at once. If time is
added after each move, Tal plans to use most of that too. The core cannot
read a clock, so the outer program hands it one.

## 8. Talking to chess apps (`crates/tal/src/main.rs`)

Chess apps and engines talk in a text language called **UCI** (Universal
Chess Interface). The app sends `position startpos moves e2e4`, then
`go wtime 60000 btime 60000` (60 seconds each, in thousandths of a second).
The engine answers `bestmove e7e5`. Tal should work in any chess app that
supports UCI. So far only the referee program in section 9 has been tried.

The search runs on a second **thread** (a second line of work happening at
the same time), so the main one can keep listening for a "stop" command.

## 9. Measuring strength (`scripts/`, `matches/`, `RESULTS.md`)

Strength is measured by playing games, not by anything Tal says about
itself. A referee program called **fastchess** makes two engines play.
Each match's settings (in `matches/`) are saved in **git**, a record of every
change to the project, *before* the match starts. So nobody can quietly
adjust them after seeing results.

- Each opening is played twice, once with each colour, so neither side gets
  lucky with the opening.
- Both engines get the same time and the same memory.
- The openings come from a public set that is used for testing only. The
  referee plays them. Tal has no opening moves stored.
- Every game is saved as a **PGN** file (the standard text format for chess
  games) in `results/`.

**Elo** is a way to turn a match score into a strength difference. A 64%
score is about 100 Elo better; 76% is about 200. Every Elo number in this
project comes with an **error margin**, because a few hundred games can only
pin strength down roughly. With 200 games the margin is about plus or minus
45 Elo when the engines are close, and much wider when one side wins almost
everything.

One caution: Stockfish's strength dial (`UCI_Elo`) is not a human rating.
"Tal beat Stockfish set to 1320" does not mean "Tal is rated above 1320".

## 10. The v0.2 candidates (`search.rs`, `see.rs`)

**Status: none of this is part of Tal yet.** The five techniques below are
written, the code **compiles** (turns into a program the computer can run),
and it passes its tests. But all five are switched OFF, and no match has
tested whether any of them helps. Each will be switched on only if it passes
its own match.

Each one is meant to **spend less time on moves that probably do not
matter**, to leave more time for the ones that do. Skipping lines without
fully searching them is called **pruning**.

First, two numbers they all lean on. Tal's search already uses these today.
**Alpha** is the score you are already sure of. **Beta** is the most your
opponent has to allow. Say your opponent has a line elsewhere that holds you
to +1 pawn. Then beta is +1. If you find a move worth +3 here, they will
avoid this position. So you can stop looking at it. That stop is called a
**cutoff**.

**Null-move pruning.** Imagine skipping your turn and letting the opponent
move twice. That is not legal; it is a thought experiment. If the position is
still at or above beta after giving away a free move, a real move should do
at least as well, so the search would stop there. A much shallower search
does the check, so it is meant to be cheap. The danger is **zugzwang**:
positions, mostly king-and-pawn endgames, where every move makes things
worse. So the code never tries this with only king and pawns, in check, or
twice in a row.

**Principal variation search and late-move reductions** (one switch). The
"principal variation" is the best line found so far. Moves are sorted so the
most promising come first. So for each move after the first, the search would
ask a cheap yes-or-no question: "does this beat the best so far?" Usually the
answer is no, and one strong reply proves it. Only on a yes would it search
the move properly. Late-move reductions go further: moves far down the list
would also be searched less deeply. A yes means searching again at full
depth. But a good move that wrongly gets a no is missed. That is the risk,
and it is why a match has to decide. Captures, promotions, checks, killer
moves, the first three moves and replies to check are never reduced.

**Reverse futility pruning.** With six plies or fewer left to search, this
would stop if the evaluation is already far above beta before any move is
made. "Far" means one pawn per ply left. It is never used in check. It needs
the yes-or-no searches above and does almost nothing without them.

**Aspiration windows.** Tal searches one ply deeper each pass, and the score
often changes little between passes. With this on, it would guess that the
score will stay within a quarter of a pawn. Last score +0.50? Search only
from +0.25 to +0.75, which should let more moves be dismissed quickly. If the
guess is wrong, it would widen the range and try again.

**Static exchange evaluation (SEE).** "If I take here, and they take back,
and I take back... who comes out ahead?" SEE answers by counting, with no
search. Queen takes a pawn, a pawn takes the queen: +1, then -9. Bad trade.
The cheapest piece captures first, and either side may stop. It is an
estimate; for example, it ignores pins. With the switch on, losing captures
would be skipped in quiescence search and tried last in the main search.

### How each one is tested

A plain 200-game match cannot see a gain of 20 Elo: its error margin is
about 45. So these use a **sequential test** (SPRT, "sequential probability
ratio test"). After every pair of games the referee asks: do the results so
far look more like "no gain at all" or like "a gain of 20 Elo"? It keeps a
running evidence score. The match stops when the evidence is strong either
way, or at 4,000 games. No clear yes means the switch stays off. Even a clear
verdict can be wrong: a change that does nothing would still pass about 1
time in 20.

Both sides are the same program with one switch different, so only that
switch, or luck, can cause a difference.

Two checks guard the test itself:

- **`bench`.** Typing `bench` makes Tal search twelve fixed positions and
  print how many positions it visited. With all five switches off, the count
  is exactly the same as version 0.1.0's. This is evidence that the new code
  changes nothing until it is switched on.
- **Step 0.** The development build with all switches off plays v0.1.0 for
  400 games. They should be level, within the error margin. If not, stop and
  check the setup before going on.

## What Tal does not have yet

These help other engines but are unproven for Tal. Each can be added later
and measured on its own: looking deeper after a check, a hash table with
several entries per slot, judging pawn structure and king safety, faster rook
and bishop moves, using more than one processor core, an opening book (stored
opening moves), and any form of learning. The five techniques in section 10
are written but count as "not in Tal" until they pass their matches.

## Words used in this guide

**The board and the rules**

- **Bit and byte**: a single 0 or 1; a group of eight of them. A megabyte is about a million bytes.
- **Bitboard**: one 64-bit number that marks each square yes or no.
- **FEN**: one line of text that describes a position.
- **Half-move (ply)**: one player's single turn.
- **Hash**: one number used as a position's fingerprint.
- **Perft**: counting all move sequences to a fixed depth to test the rules.
- **PGN**: the standard text format for a whole game.
- **Position**: where the pieces stand, plus whose turn it is and the other small print.
- **Pseudo-legal move**: right for the piece, but may leave your king in check.
- **Ray**: all squares in one direction from a square to the board edge.
- **XOR**: a way to mix numbers where doing it twice undoes it.
- **Zobrist hashing**: building a hash by mixing one fixed number for each fact about the position.

**Evaluation**

- **Centipawn**: one hundredth of a pawn.
- **Evaluation**: scoring a position without looking ahead.
- **Material**: the total value of the pieces on the board.
- **Neural network**: a scorer trained on examples (Tal has none).
- **Piece-square table**: a bonus or penalty for a piece on each square.
- **Tapered evaluation**: blending middlegame and endgame scores.

**Search**

- **Alpha and beta**: the score you are sure of; the most the opponent has to allow.
- **Alpha-beta**: minimax that skips moves which cannot change the answer.
- **Aspiration window**: a narrow range of scores to search, guessed from the last pass (switched off).
- **Cutoff**: stopping early because the opponent would avoid this position.
- **Depth**: how many half-moves ahead the search looks.
- **Iterative deepening**: searching 1 deep, then 2, then 3, until time runs out.
- **Killer move**: a quiet move that just worked in a nearby line.
- **Late-move reduction**: a shallower look at moves far down the list (switched off).
- **Minimax**: judging a move by the opponent's best reply.
- **Move ordering**: trying the most promising moves first.
- **Node**: one position visited during a search.
- **Null move**: skipping a turn, as a thought experiment (switched off).
- **Principal variation**: the best line found so far.
- **Pruning**: skipping lines without fully searching them.
- **Quiescence search**: following captures until the trades are over.
- **Quiet move**: a move that is not a capture or promotion.
- **Reverse futility pruning**: stopping when already far above beta (switched off).
- **Soft limit and hard limit**: when to stop going deeper; when to stop at once.
- **Static exchange evaluation (SEE)**: counting who wins a run of captures on one square (switched off).
- **Transposition table (hash table)**: the search's memory of positions already seen.
- **Zugzwang**: any move makes your position worse.

**Programs and testing**

- **Bench**: a fixed set of 12 searches whose position count acts as a fingerprint.
- **Compile**: turn written code into a program the computer can run.
- **Elo**: a strength difference worked out from match scores.
- **Error margin (95% interval)**: the range the true value probably lies in.
- **Fastchess**: the referee program that runs the matches.
- **Git**: a record of every change to the project's files.
- **Interface**: an agreed question and answer between two parts of a program.
- **Opening book**: stored opening moves (Tal has none).
- **SPRT (sequential test)**: a match that stops once the evidence is strong enough.
- **Thread**: a second line of work running at the same time.
- **Time control, such as 10+0.1**: seconds at the start plus seconds added per move.
- **UCI**: the text language between chess apps and engines.
- **WebAssembly**: a program format web browsers can run.
