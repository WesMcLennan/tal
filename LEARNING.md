# How Tal works, in plain words

This file explains every major part of Tal for someone who has never written
a chess engine. Read it top to bottom once; each part builds on the one before.
Words in **bold** are terms worth knowing. File names point to where the code
lives, under `crates/tal-core/src/`.

## The big picture

A chess engine does three things, over and over:

1. **Generate moves**: list what is allowed in a position.
2. **Search**: look ahead through those moves and the replies to them.
3. **Evaluate**: when it has to stop looking ahead, judge who is better.

Everything else exists to make those three correct and fast. Tal currently
has no learning in it at all. Every number it uses was typed in by hand.

Tal is split into two parts:

- `tal-core`: all the chess thinking. It is not allowed to touch files, the
  network, threads or the clock. That restriction means the same code can
  later be compiled to **WebAssembly** (a format web browsers can run) for a
  "play Tal in your browser" page.
- `tal`: a small program wrapped around the core that talks to chess apps.

## 1. The board (`bitboard.rs`, `position.rs`)

A computer stores numbers as rows of **bits** (ones and zeros). A 64-bit
number has exactly as many bits as a chess board has squares. So one number
can answer a yes/no question about every square at once. "Where are the white
pawns?" is one number with a 1 on each square that has a white pawn. That
number is called a **bitboard**.

Tal keeps eight bitboards: one per piece kind (pawn, knight, bishop, rook,
queen, king) and one per colour. "White knights" is the knight bitboard
combined with the white bitboard. Questions like "which of these squares hold
an enemy piece?" become a single machine instruction, which is why nearly all
serious engines work this way.

A **position** is the bitboards plus the small print of chess: whose turn it
is, which castling moves are still allowed, whether an en passant capture is
possible, and two counters (moves since the last capture or pawn move, and
the move number).

Positions are written as text in a standard format called **FEN**. The start
position is `rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1`.

### Sliding pieces

Knights and kings are easy: for each square, the squares they attack never
change, so Tal works them out once and looks them up. Bishops, rooks and
queens are harder, because other pieces block them. Tal stores, for every
square and each of the 8 directions, the full **ray** to the edge of the
board. To find where a rook attacks, it takes each of its 4 rays, finds the
first piece in the way, and cuts the ray off just past it.

(Faster methods exist, such as "magic bitboards". Tal uses the simple one
for now because it is easy to check by hand. Swapping it later is a
self-contained change whose speed-up can be measured.)

## 2. Generating moves (`movegen.rs`)

Tal generates **pseudo-legal** moves: moves that follow how each piece moves,
without yet checking whether they leave your own king in check. Then, to
test one, it copies the position, plays the move on the copy, and asks "is my
king attacked now?". If yes, the move is thrown away. What survives is
exactly the legal moves.

Copying the whole position for every move sounds wasteful, but a position is
only about 150 bytes, and it means there is no "undo a move" code to get
wrong.

The special rules all live here: castling (not out of, through, or into
check), en passant, and promotion to any of four pieces.

## 3. Proving the rules are right (`perft.rs`)

How do you know a move generator has no mistakes? With **perft**: play every
legal move, then every reply, and so on to a fixed depth, and count the
positions at the end. The correct counts for famous test positions are
published. From the start position, 5 half-moves deep, there are exactly
4,865,609 positions. If Tal's count matches exactly, it handles every rule
correctly. If it is off by one, there is a bug somewhere.

Tal matches the published count on six positions, including ones built to
stress castling, en passant, promotion and pins.

## 4. Game rules that need history (`game.rs`, `zobrist.rs`)

Some rules depend on what happened earlier: the same position occurring
three times is a draw. Comparing whole boards would be slow, so every
position gets a **hash**: one 64-bit number that works as its fingerprint.

The method is called **Zobrist hashing**. Every (colour, piece, square)
combination gets its own fixed random number. A position's hash is all the
numbers that apply to it, mixed together with an operation called XOR. XOR
has a handy property: doing it twice undoes it. So when a knight moves, Tal
mixes out the number for its old square and mixes in the number for its new
one. Two quick steps instead of recomputing everything.

`game.rs` keeps the list of past hashes and decides how a game stands:
checkmate, stalemate, draw by repetition, draw by the 50-move rule, or draw
because nobody has enough pieces left to give mate.

## 5. Evaluation (`eval.rs`)

When the search has to stop, something must say who is better. Tal's first
evaluation has two ingredients:

- **Material**: add up piece values. Pawn 100, knight 320, bishop 330,
  rook 500, queen 900. The unit is the **centipawn** (a hundredth of a pawn).
- **Piece-square tables**: a small bonus or penalty for each piece on each
  square. Knights get a bonus in the centre and a penalty in the corner.
  Pawns get a bonus for advancing. That is all the "chess knowledge" Tal has.

The king needs two tables. In the middlegame it should hide behind its
pawns. In the endgame it should march to the centre. Tal blends the two
depending on how many pieces are left. This is called a **tapered**
evaluation.

The search does not know any of this. It only knows an **interface** (Rust
calls it a **trait**): "give me a position, I give you a score". That is
deliberate. Later, a small neural network can provide the score instead, and
the search will not need to change.

## 6. Search (`search.rs`)

This is where the strength comes from.

**Minimax.** Try a move, then the opponent's best reply, then your best reply
to that, and so on. Assume both sides always choose what is best for them.
The move that leads to the best outcome you can *force* is the one to play.

**Alpha-beta.** Minimax looks at far too many positions. Alpha-beta gives
the same answer while skipping most of them. The idea: suppose you already
found a move that wins a pawn. You look at a second move and see that the
opponent has a reply that wins your queen. You can stop looking at that
second move right there. It does not matter what else the opponent could
do, because that one reply is already enough to make you reject it.

**Iterative deepening.** Tal searches 1 half-move deep, then 2, then 3, and
so on until time runs out. That sounds like repeated work, but each level
takes several times longer than the one before, so the earlier ones cost
little. And it means there is always a finished answer ready.

**Quiescence search.** If the search stopped at a fixed depth, it might stop
right after "queen takes pawn" and think it won a pawn, without seeing that
the queen gets taken back. So at the end of the normal search Tal keeps
going, but only with captures, until the position is quiet. Then it
evaluates.

**Transposition table** (`tt.rs`). The same position can be reached by
different move orders. The table is a big array that remembers positions
already searched: the score, how deep the search was, and the best move. The
position's hash picks the slot. Tal uses 16 megabytes by default.

**Move ordering.** Alpha-beta skips the most when the best move is tried
first. Tal tries, in order: the best move remembered from last time, then
captures (biggest victim taken by smallest attacker first), then "killer
moves" (quiet moves that just worked in a similar position), then everything
else ranked by how often it has worked so far.

Each of the last three can be switched off with a setting, so anyone can
measure what it is worth. The results are in `RESULTS.md`.

## 7. Time management (`timeman.rs`)

In a timed game Tal has to decide how long to think. It plans for about 30
more moves and sets two limits. The **soft limit** means "do not start a
deeper search after this". The **hard limit** means "stop right now". The
core cannot read a clock, so the outer program hands it one.

## 8. Talking to chess apps (`crates/tal/src/main.rs`)

Chess apps and engines talk in a text language called **UCI** (Universal
Chess Interface). The app sends lines like `position startpos moves e2e4`
and `go wtime 60000 btime 60000`. The engine answers `bestmove e7e5`. Because
Tal speaks UCI, it works in any chess app that supports it.

The search runs on a second **thread** (a second line of work happening at
the same time), so the main one can keep listening for a "stop" command.

## 9. Measuring strength (`scripts/`, `matches/`, `RESULTS.md`)

Strength is measured by playing games, not by anything Tal says about
itself. A referee program called **fastchess** makes two engines play.
Every match has a settings file in `matches/` that is saved to git *before*
the match starts, so settings cannot be adjusted after seeing results.

- Each opening is played twice, once with each colour, so neither side gets
  lucky with the opening.
- Both engines get the same time and the same memory.
- The openings come from a public set that is used for testing only.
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

Version 0.1.0 looks at far more positions than it needs to. These five
techniques all do the same kind of thing: **spend less time on moves that
almost certainly do not matter, so the same clock buys a deeper look at the
ones that do.** Each has a switch and stays off until a match shows it helps.

First, one idea they all lean on. During a search Tal carries two numbers:
**alpha**, the best score it is already sure of, and **beta**, the most the
opponent will ever allow. A move scoring above beta is "too good": the
opponent would have steered away earlier, so Tal can stop looking at that
position. That stop is called a **cutoff**.

**Null-move pruning.** Imagine Tal skips its turn and lets the opponent move
twice. That is not legal, it is a thought experiment. If Tal's position is
still above beta even after giving away a free move, a real move would
surely do at least as well, so Tal stops there. The check is done with a
much shallower search, so it is cheap. The danger is **zugzwang**: rare
positions, almost always with only kings and pawns left, where every move
makes things worse and passing would be best. So Tal never tries it with
only king and pawns, never in check, and never twice in a row.

**Principal variation search and late-move reductions** (one switch). Tal
sorts moves so the most promising come first. So after the first move, it
only asks a cheap yes-or-no question about each later move: "does this beat
the best so far?" Usually the answer is no, and that is quick to prove. Only
on a yes does it search the move properly. That is principal variation
search. Late-move reductions go further: moves far down the list are also
searched less deeply. If one of them surprises Tal with a yes, it is
searched again at full depth, so nothing is lost but a little time.
Captures, promotions, checks and moves while in check are never reduced,
because that is where tactics hide.

**Reverse futility pruning.** Near the end of a search, if Tal's position is
already far above beta without making any move at all, it stops. "Far" means
one pawn for every ply (half-move) of depth left. Only used in yes-or-no
searches, never in check.

**Aspiration windows.** Tal searches one ply deeper each pass, and the score
rarely changes much between passes. So it guesses the next score will be
within a quarter of a pawn of the last one and searches only that narrow
range, which lets more moves be dismissed quickly. If the guess is wrong,
it widens the range and tries again.

**Static exchange evaluation (SEE).** "If I take here, and they take back,
and I take back... who comes out ahead?" SEE answers that with arithmetic
alone: it lists who can capture on the square, cheapest piece first, and
lets each side stop when going on would lose material. Tal uses the answer
to skip captures that simply lose material in quiescence search, and to try
them last in the main search.

### How each one is tested

A plain 200-game match cannot see a gain of 20 Elo: its error margin is
about 45. So these use a **sequential test** (SPRT, "sequential probability
ratio test"). After every pair of games the referee asks: do the results so far look
more like "no gain at all" or like "a gain of 20 Elo"? It keeps a running
evidence score. When the score is strongly one way or the other, it stops.
A big gain is confirmed in a couple of hundred games; a useless change is
thrown out without wasting thousands.

Both sides are the same program with one switch different, so the switch is
the only possible cause of a difference.

Two checks guard the test itself:

- **`bench`.** Typing `bench` makes Tal search twelve fixed positions and
  print how many positions it visited. With every new switch off, the count
  must be exactly what v0.1.0 would visit. That shows the new code changes
  nothing until it is switched on.
- **Step 0.** The development build with all switches off plays v0.1.0 for
  400 games. They should come out level. If not, the test setup is broken
  and nothing measured with it can be trusted.

## What Tal does not have yet

Each of these is a known technique that would make it stronger. They are
left out on purpose so that each can be added later and measured on its own:
check extensions, a hash table with several entries per slot,
pawn-structure and king-safety evaluation, faster slider attacks, and any
form of learning. The five techniques in section 10 are written but count
as "not in Tal" until their tests pass.
