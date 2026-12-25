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

Everything else exists to make those three correct and fast.

Tal has two ways to do the third one. The older way uses chess values that were
typed in by hand (section 5). The newer way is a small **neural network**,
trained to copy the scores of Stockfish, a far stronger engine (sections 11 to
14). On 24 December 2026 the first trained network made Tal stronger. Section 14
says how that was measured.

Tal is split into two parts:

- `tal-core`: all the chess thinking. It may not touch files, the internet
  or the clock. That way the same code can later be turned into
  **WebAssembly** (a format web browsers can run) for a "play Tal in your
  browser" page.
- `tal`: a small program wrapped around the core that talks to chess apps.

Three more programs, `tal-gen`, `tal-data` and `tal-train`, are only for making
a neural network. A fourth one, `tal-exam`, looks for Tal's weaknesses (section
15). You do not need them to play.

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
square, the four straight lines through it: its file, its rank and its two
diagonals, each cut in two halves at the square. Put a rook on d1, with pieces
on b1 and g1. Along its rank it attacks c1 and b1 on one side, and e1, f1 and g1
on the other.

Both sides come out of one subtraction. Take the occupied squares above the
rook as a number and subtract the nearest occupied square below it. As in sums
on paper, the subtraction has to borrow, and the borrowing changes exactly the
squares from one blocker to the other. This known idea is called **obstruction
difference**. Since 24 December 2026 it replaces walking along the lines square
by square. Tal plays the same, only faster. A test compares the two ways for
every possible arrangement of blockers.

## 2. Generating moves (`movegen.rs`)

Tal first lists **pseudo-legal** moves: right for the piece, but maybe
leaving your own king in check, like moving a pinned knight. Then, to test
one, it asks: would my king be attacked after this? Three things decide that:
where the king will be, which squares will be occupied, and which enemy pieces
will be left. All three can be worked out from the board as it is now. If the
answer is yes, the move is thrown away without ever being played. Otherwise Tal
copies the position and plays the move on the copy. What survives is exactly
the legal moves.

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
score?" An agreed question and answer like that is called an **interface**. It
means the scorer can be swapped without changing the search. That is what
happens when Tal plays with its neural network (section 11).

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

**The laptop is part of the measurement.** If something else uses the processor
during a match, the engines look less far in the same time, and the result says
less. Such a match is called **disturbed**, and it is played again. Losses on
time do not show it reliably. On one disturbed evening Tal's slowest block of 20
games was 55% slower than its fastest, and Tal lost no game on time. So the
newest plan also looks at the speed: how many positions per second the
unchanged side looked at, in every block of 20 games.

**A loss on time has two very different causes,** and one number tells them
apart: how much time was left when the program began the move. With plenty left,
something held the program up, for example a busy laptop or a bug. With hardly
any left, the program had spent its time badly earlier in the game.

**Measuring something weaker than the measuring stick.** The play page
(`PLAYING.md`) has four levels at which Tal is weakened on purpose. What Elo do
they have? Stockfish's dial cannot be set below 1320, and some of the levels may
be far weaker. If a level loses nearly every game there, the score says only
"much weaker": in 200 games, 2 wins instead of 1 change the result by about 120
Elo. So the plan lets each level play the next one down, and only the upper end
plays Stockfish. The gaps are added up, like measuring a deep well with several
sticks tied together. Every knot adds some error, so the margin grows: margins
of 30 and 40 make 50 (the root of the sum of the squares). The plan is at the end
of `matches/README.md`. No level has played yet (as of 24 December 2026).

## 10. The v0.2 candidates (`search.rs`, `see.rs`)

**Status on 24 December 2026: two of the five techniques below have passed their
match, null-move pruning and late-move reductions. The other three have not been
tested yet.** All five are written, the code **compiles** (turns into a program
the computer can run), and it passes its tests. In a fresh build all five are
still switched OFF. Only what has passed is to be switched on in version 0.2.0,
which does not exist yet. Whatever these techniques bring is a gain by **code
change**: nothing in this section is trained.

Each one is meant to **spend less time on moves that probably do not
matter**, to leave more time for the ones that do. Skipping lines without
fully searching them is called **pruning**.

First, two numbers they all lean on. Tal's search already uses these today.
**Alpha** is the score you are already sure of. **Beta** is the most your
opponent has to allow. Say your opponent has a line elsewhere that holds you
to +1 pawn. Then beta is +1. If you find a move worth +3 here, they will
avoid this position. So you can stop looking at it. That stop is called a
**cutoff**.

**Null-move pruning** (passed its match). Imagine skipping your turn and letting
the opponent move twice. That is not legal; it is a thought experiment. If the
position is still at or above beta after giving away a free move, a real move
should do at least as well, so the search stops there. A much shallower search
does the check, so it is cheap. The danger is **zugzwang**: positions, mostly
king-and-pawn endgames, where every move makes things worse. So the code never
tries this with only king and pawns, in check, or twice in a row.

**Principal variation search and late-move reductions** (one switch, passed its
match). The "principal variation" is the best line found so far. Moves are
sorted so the most promising come first. So for each move after the first, the
search asks a cheap yes-or-no question: "does this beat the best so far?"
Usually the answer is no, and one strong reply proves it. Only on a yes does it
search the move properly. Late-move reductions go further: moves far down the
list are also searched less deeply. A yes means searching again at full depth.
But a good move that wrongly gets a no is missed. That is the risk, and it is
why a match had to decide. Captures, promotions, checks, killer moves, the first
three moves and replies to check are never reduced.

**Reverse futility pruning** (not tested yet). With six plies or fewer left to
search, this would stop if the evaluation is already far above beta before any
move is made. "Far" means one pawn per ply left. It is never used in check. It
needs the yes-or-no searches above and does almost nothing without them.

**Aspiration windows** (not tested yet). Tal searches one ply deeper each pass,
and the score often changes little between passes. With this on, it would guess
that the score will stay within a quarter of a pawn. Last score +0.50? Search
only from +0.25 to +0.75, which should let more moves be dismissed quickly. If
the guess is wrong, it would widen the range and try again.

**Static exchange evaluation (SEE)** (not tested yet). "If I take here, and they
take back, and I take back... who comes out ahead?" SEE answers by counting,
with no search. Queen takes a pawn, a pawn takes the queen: +1, then -9. Bad
trade. The cheapest piece captures first, and either side may stop. It is an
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
- **Step 0.** The development build with all switches off plays v0.1.0 for 400
  games, at 8 seconds + 0.08 per move. They should be level, within the error
  margin. If not, stop and check the setup before going on. They were level: 137
  wins, 131 draws and 132 losses (50.6%, +4 Elo, error margin -24 to +32). The
  two programs have 513,824 and 495,088 bytes. Neither has a network.

### What came out so far

Both tests were played on 24 December 2026, at 8 seconds + 0.08 per move, with
the typed-in values of section 5 on both sides. They could have gone on for
4,000 games. Null-move pruning passed after 144, late-move reductions after 120.

**How big the gains are, we do not say.** A test that stops as soon as it is
convinced tends to stop on a lucky run, so its Elo figure would flatter. The
size is measured later, in matches of a fixed length.

Neither has played together with the neural network of section 11 yet. That is
the next match. It is needed because both passed with the typed-in values only,
and the network judges positions differently. What is safe to skip with one
evaluation need not be safe with the other.

If they pass with it too, the other three are tested, with the network from the
start. Two of these, reverse futility pruning and aspiration windows, compare
scores with fixed limits: one pawn per ply left, and a quarter of a pawn. Those
limits were chosen for the typed-in scores, and the network's scores are on
another scale.

## 11. The neural network (`nnue.rs`, `net_eval.rs`)

**Status on 24 December 2026: the first trained network has passed its match and
is kept** (section 14). It lies in a file of its own, `nets/tal-r1-a1.talnet`. A
fresh build of Tal still uses the typed-in values of section 5 until you give it
that file. `PLAYING.md`, section 5, says how.

**What it replaces.** The evaluation answers one question without looking ahead:
who is better here, and by how much? The typed-in one is a list of about 500
numbers. Apart from counting how many pieces are left, it looks at every piece
by itself. A knight on e4 gets +22 whether or not a pawn can chase it away. A
rook gets nothing extra for an open file. Such things could be typed in too,
rule by rule. A network is the other way: its numbers are found from examples.

A **neural network** is a long calculation with many adjustable numbers in it.
They are called **weights**. Tal's network has 98,689 of them. The position goes
in at one end and a score comes out at the other, in three steps, called
**layers**:

1. **The input layer** is 768 yes-or-no questions. Is one of my knights on f3?
   Is an enemy pawn on e5? There is one for each colour, kind of piece and
   square (2 x 6 x 64). In the start position 32 of the answers are yes. That
   is all the network is told. It knows nothing about castling rights, for
   example, or how close the 50-move rule is.
2. **The middle layer** is 128 running totals. Each question has its own row of
   128 weights, and every yes adds its row to the totals. This is done twice,
   once from the seat of the player to move and once from the opponent's. For
   Black the board is flipped top to bottom, so a black knight on f6 is "my
   knight on f3" to Black.
3. **The output layer** makes one number out of these 2 x 128 totals. Each total
   is cut off at both ends: below 0 counts as 0, above 1 counts as 1. Then it is
   squared and multiplied by one more weight. The sum of all of them is the
   score for the player to move.

Cutting off the totals looks like a detail, but everything hangs on it. Without
that step (and the squaring), the network would be one long sum in which every
piece counts by itself. That is just another set of piece-square tables. With
it, a total can react to pieces *together*. One of them could come alive only
when a knight stands on e5 and no enemy pawn can attack it. Nobody decides what
the totals stand for, and often nobody can tell.

**Why it is fast enough.** The search asks for millions of scores a second. The
slow part is the middle layer: one row of 128 numbers for every piece on the
board, and all of it twice. But from one position to the next very little
changes. After Nf3 only two answers are different: the knight has left g1 and
has arrived on f3. So Tal remembers the totals of 16 positions it scored before,
starts from a close one, takes one row away and adds another. A capture changes
three answers. In trials on 24 December 2026, at least 99.7% of all scores were
worked out like this, with a little under four changed answers on average.
Networks made for this trick are called **NNUE** ("efficiently updatable neural
network"). Yu Nasu published the idea in 2018 for shogi, a relative of chess.

Even so, a network costs time. In the 400-game match of section 14 Tal looked at
5.52 million positions a second with it and 6.53 million without. So the network
has to judge well enough to make up for that. The match says that it does. (Both have
become faster since. How much faster has to be measured on a quiet laptop.)

**Two versions, one answer.** `nnue.rs` works out the score in the slow and
simple way, which is easy to check. `net_eval.rs` does it the quick way. Tests
compare the two on long random games, on unrelated positions and inside real
searches. Every score has to be exactly the same.

## 12. Training positions (`crates/tal-gen`, `crates/tal-data`)

To find good weights, millions of examples are needed: positions with a good
score next to each. The scores come from a **teacher**. That is Stockfish 19,
running as a separate program. The positions come from Tal's own games.

**Tal plays itself.** `tal-gen` begins each game with 8 random half-moves, so
that the games differ. Then Tal plays both sides and looks at 5,000 positions
for every move. No clock is involved. So the same **seed** (the starting number
for all random choices) always gives the same games.

Not every position is worth saving. Positions in check are left out, and so are
those where the best move is a capture or a promotion. In the middle of an
exchange, a score says little about the board as it stands. (In a game, the
quiescence search of section 6 takes care of that.) Positions with a mate in
sight or a lead of more than 20 pawns are left out too. Stockfish scores the
rest at depth 6 or 8. `tal-data pool` then joins the games into one file, throws
out positions that occur twice, and shuffles what is left. It also checks that
the scores make sense: a side that is clearly ahead must usually have won.

**The block-list.** Tal's test matches start from a fixed set of openings
(section 9). If the network had studied those positions, the test would flatter
it, like an exam whose questions were known beforehand. So `tal-data` plays
through all 34,700 test openings and writes down every position in them. This
is the **block-list**: 164,195 different positions that must never be used for
training.

**Why mirror images are on it too.** Swap the colours of all pieces, flip the
board top to bottom, and let the other player move. That is the **mirror
image** of a position. After 1.e4 there is a white pawn on e4 and Black is to
move. In the mirror image there is a black pawn on e5 and White is to move. To
us those are two positions. To the network they are one and the same, because it
looks from the seat of the player to move: *the enemy king's pawn has gone two
squares, and it is my turn*. So training on a mirror image would give away the
exam question just as well. With the mirror images the list has 328,096 entries.
(Not quite twice as many, because some mirror images are test positions
themselves.)

The first version of the list did not have them. A second look at the code found
the gap. By then 5 such positions were among the 1.86 million made so far. They
are thrown out when the games are joined.

One limit remains. The test openings are ordinary openings, so Tal's training
games also reach positions that come *after* them. Those are not blocked.

**Why some older positions are left out.** A game is a draw after 50 moves by
each side without a capture or a pawn move. Stockfish knows how far that count
has come, and moves its scores towards 0 as the draw comes near. The network
sees only the board. To it, the same board would then have two different right
answers. So since 24 December 2026 Stockfish is always told that the count is 0.
From the batches made before, `tal-data pool` leaves out the positions in which
the count had reached 40 half-moves: nearly 4% of the 12.6 million positions in
them.

**Manifests.** Next to every data file lies a **manifest**, a note that says how
the file was made: program, settings, seed, what was left out and why. It also
holds a **checksum**, a number worked out from the whole file. If anything in
the file changes, the number does not fit any more.

(`tal-data` can also read a large public file of scored positions from the
chess site Lichess. That file has not been downloaded.)

## 13. The trainer (`crates/tal-train`)

**Training** means searching for good weights. In the beginning they are random,
so the network's answers are nonsense. Then the trainer repeats four steps,
thousands of times:

1. Take a **batch** of positions, 4,096 at a time for the network Tal has now,
   and let the network score them.
2. Compare the answers with Stockfish's.
3. Work out for every single weight: would the answers come closer if it were a
   little larger, or a little smaller?
4. Move each weight a tiny step in the better direction.

For Tal's first network it went through 6,921,668 positions 20 times. That took
33,800 of these steps.

**The loss.** One number says how far the answers are from the teacher's: the
**loss**. 0 would be perfect. The scores are turned into chances of winning
before they are compared. Otherwise the difference between +9 and +10, which
hardly matters, would count as much as the one between 0 and +1.

**This is copying.** Working from a teacher's answers is called **supervised
learning**. It is not **reinforcement learning** yet. That would mean: Tal plays,
sees what wins, trains on that, plays again, and so on, round and round. Here
Tal does play the games, but only to find positions. Who won them is saved, but
it plays no part in the training. At best, this network will come close to
Stockfish's quick opinion of a position.

**Memorising, and how to catch it.** A network can also learn its examples by
heart, like a student who knows the answers but not the subject. The loss on
those examples keeps falling, but on new positions the network gets no better.
So some games are set aside before the training and never trained on. They are
the **validation set**, and the loss on them is the one that counts.

These have to be whole games. Two positions from one game are often only a move
or two apart, so they are nearly the same. In a trial, one network was measured
both ways. Its loss was 0.0063 on new positions from the games it had trained
on, and 0.0098 on games it had never seen. The first number flatters. The second
is honest.

The validation loss is also used to choose between settings, and between several
trained networks. That is fair, because it happens before any match game. Three
networks were trained in the first round, one with batches of 4,096 positions
and two with batches of 16,384. The third one also had fewer positions to train
on, 4,462,665 instead of 6,921,668. Their validation losses were 0.00583,
0.00633 and 0.00659. The typed-in values had 0.01516 on the same positions. The
network with the lowest loss was chosen. The other two have never played.

**Into the engine.** During training the weights are decimals. The engine
calculates with whole numbers, which is faster and gives the same score on every
computer. So `tal-train export` rounds the weights and writes them into a file
of 197,420 bytes. `tal-train check-net` then scores the validation set in both
ways. That shows whether the engine really uses the network that was trained,
and what the rounding costs. `PLAYING.md` says how to load such a file.

**The same network in half the bytes.** The file also has a small form. One byte
can hold a whole number from -128 to 127, and nearly all numbers of the network
are that small. So the small form spends one byte on each of them instead of
two. The few that do not fit, 392 in Tal's first network, get a mark in their
place and stand in full in a list at the end. The weights for inputs that can
never be on, a pawn on the first or the last rank, are not stored at all. Nothing
is rounded a second time, so it is the same network and Tal plays the same
moves. For the first network the small file has 95,420 bytes instead of 197,420.
`tal-train shrink` makes it and checks every number. So far only the play page
uses it.

Everything can be repeated. The same positions, settings and seed give the same
network, byte for byte, even if the training was interrupted on the way.

## 14. Did it work? (`matches/README.md`, `RESULTS.md`)

A low loss shows that the network copies its teacher well. It does not show that
Tal plays better. The network may be wrong in just the positions that decide
games, or it may be too slow. Only games can tell. The rules for them were
written down and saved before there was any network:

1. **A trial** of 20 games. Are there crashes, illegal moves or losses on time?
   If so, stop and find the cause. The score decides nothing.
2. **The test.** Tal with the network plays Tal with the typed-in values. Same
   program, same search, same time. It is a sequential test like the ones in
   section 10, but the question is finer: does this look more like "no gain at
   all" or like "a gain of 10 Elo"? It ends after 4,000 games at the latest. No
   clear yes means the typed-in values stay.
3. **Only after a yes**, two more matches: 400 games to measure how big the gain
   is, and 200 games against Stockfish, because two versions of Tal share the
   same blind spots.

The first network went through all of this on 24 December 2026, at 10 seconds +
0.1 per move:

| Match | What came out |
|---|---|
| Trial, 20 games | Clean: no crashes, illegal moves or losses on time |
| The test | A yes (PASS) after 208 games |
| 400 games against Tal with the typed-in values | 90.2%, which is +387 Elo (error margin +342 to +442) |
| 200 games against Stockfish 19 set to 2000 | 90.5%. Tal 0.1.0 (495,088 bytes), with the typed-in values, scored 69.5% against the same setting |

**So the first trained network made Tal stronger.** The gain is labelled
**training**, to keep it apart from gains through **code changes**. What played
was a program of 569,840 bytes with a network of 197,420 bytes.

What this does not show:

- **It is no rating.** The 2000 is a number on Stockfish's dial (section 9).
- **The +387 flatters.** It was measured against Tal itself, and two versions of
  one engine share blind spots. Against Stockfish set to 2000, in 200 games each
  at the same 10 seconds + 0.1 per move, the Elo difference was +143 without the
  network (error margin +94 to +198) and +392 with it (+324 to +490). So there
  the step is +248, with an error margin of +162 to +358. That margin is wider
  than the other two, because the luck of both matches is in it.
- **The outside judge is not independent.** Stockfish 19 was also the network's
  teacher.
- **It is one network from one training run.** Another one could do better or
  worse.

Every network that plays a match is listed in `nets/README.md`, failures
included. That matters, because a useless network would still pass about 1 time
in 20, by luck. Whoever tries twenty of them can expect to see one pass. So a
success is always reported together with the number of tries. This network passed
on the first try. A second one has been trained since, on more positions. It has
not played yet (as of the afternoon of 24 December 2026).

## 15. The grandmaster exam (`crates/tal-exam`)

A match says how strong Tal is. It does not say what Tal does wrong. The exam
looks for that. It takes one position from each of many games between
**grandmasters** (players with chess's highest title) and lets Tal choose a move.
Then Stockfish scores the position after Tal's move and the position after the
grandmaster's move. The difference is called the loss here too, but it is another
one than in section 13: it is counted in centipawns, for a single move. The
report lists the worst cases, so that a person can see what they have in common.

Three things it is not:

- **It is no Elo.** Only matches decide whether one version is better.
- **It is no training data.** An exam proves nothing if the pupil has practised
  the questions.
- **The judge is not perfect.** At a fixed depth, Stockfish is wrong now and then.
  So a single case needs a second look.

## 16. Testing the tests

The project's full check runs about 900 tests. A test that passes says little
until somebody has seen it fail. On 24 December 2026 every finished piece of
work went to a second reader whose only job was to break it. Two lessons came
out of that.

**A test is only worth something if it can fail.** To find out, put a mistake
into the code on purpose and see whether a test complains. If none does, the
rule is not tested, however many tests there are. The scripts for the next
search steps had 19 tests. A second reader took six of the scripts' own checks
out on purpose, all six at once. One of them: the scripts no longer looked
whether the network was the right file. All 19 tests still passed. Now there are
28 tests, and each of 18 such mistakes is noticed by one of them.

**A check must not use the code that it checks.** If you copy a phone number
wrongly and then compare it with your own copy, it looks right. You have to look
at the original again. `tal-train check-net` compares a network file with the
numbers that came out of the training. For some hours it read the file with the
engine's own reader, which takes the numbers in the same order as the writer.
The second reader broke that order on purpose, and all 8 tests still passed:
writer and reader were wrong in the same way. Now `check-net` reads the bytes
by itself, and 6 of its 9 tests fail when the order is broken.

## What Tal does not have yet

These help other engines but are unproven for Tal. Each can be added later and
measured on its own: looking deeper after a check, a hash table with several
entries per slot, typed-in rules for pawn structure and king safety, faster rook
and bishop moves, using more than one processor core, and an opening book
(stored opening moves). The three techniques in section 10 that have not been
tested are written, but they count as "not in Tal" until they pass.

One thing is missing that the project is aiming for. Tal's network was trained
on a teacher's answers. An engine that gets better by playing itself, training
on who won and playing again (section 13), does not exist here yet.

## Words used in this guide

**The board and the rules**

- **Bit and byte**: a single 0 or 1; a group of eight of them. A megabyte is about a million bytes.
- **Bitboard**: one 64-bit number that marks each square yes or no.
- **FEN**: one line of text that describes a position.
- **Half-move (ply)**: one player's single turn.
- **Hash**: one number used as a position's fingerprint.
- **Obstruction difference**: finding how far a piece can slide with one subtraction.
- **Perft**: counting all move sequences to a fixed depth to test the rules.
- **PGN**: the standard text format for a whole game.
- **Position**: where the pieces stand, plus whose turn it is and the other small print.
- **Pseudo-legal move**: right for the piece, but may leave your king in check.
- **XOR**: a way to mix numbers where doing it twice undoes it.
- **Zobrist hashing**: building a hash by mixing one fixed number for each fact about the position.

**Evaluation**

- **Centipawn**: one hundredth of a pawn.
- **Evaluation**: scoring a position without looking ahead.
- **Material**: the total value of the pieces on the board.
- **Neural network**: a calculation with many weights that are found from examples instead of typed in. Tal's first one made it stronger.
- **Piece-square table**: a bonus or penalty for a piece on each square.
- **Tapered evaluation**: blending middlegame and endgame scores.

**Search**

- **Alpha and beta**: the score you are sure of; the most the opponent has to allow.
- **Alpha-beta**: minimax that skips moves which cannot change the answer.
- **Aspiration window**: a narrow range of scores to search, guessed from the last pass (not tested yet).
- **Cutoff**: stopping early because the opponent would avoid this position.
- **Depth**: how many half-moves ahead the search looks.
- **Iterative deepening**: searching 1 deep, then 2, then 3, until time runs out.
- **Killer move**: a quiet move that just worked in a nearby line.
- **Late-move reduction**: a shallower look at moves far down the list (passed its match).
- **Minimax**: judging a move by the opponent's best reply.
- **Move ordering**: trying the most promising moves first.
- **Node**: one position visited during a search.
- **Null move**: skipping a turn, as a thought experiment (passed its match).
- **Principal variation**: the best line found so far.
- **Pruning**: skipping lines without fully searching them.
- **Quiescence search**: following captures until the trades are over.
- **Quiet move**: a move that is not a capture or promotion.
- **Reverse futility pruning**: stopping when already far above beta (not tested yet).
- **Soft limit and hard limit**: when to stop going deeper; when to stop at once.
- **Static exchange evaluation (SEE)**: counting who wins a run of captures on one square (not tested yet).
- **Transposition table (hash table)**: the search's memory of positions already seen.
- **Zugzwang**: any move makes your position worse.

**Training a network**

- **Batch**: the positions the trainer looks at before it moves the weights once.
- **Block-list**: positions that must never be used for training, because Tal is tested on them.
- **Checksum**: a number worked out from a whole file, to notice if anything in it changes.
- **Layer**: one of the steps a neural network takes from the position to the score.
- **Loss**: how far the network's answers are from the teacher's. 0 is perfect. (In the exam of section 15: how much worse Tal's move is than a grandmaster's.)
- **Manifest**: the note next to a data file that says how it was made.
- **Mirror image**: a position with the colours swapped, the board flipped and the other player to move.
- **NNUE**: a neural network that is quick to update when only a few pieces move.
- **Reinforcement learning**: playing, training on what wins, playing again, and so on (Tal does not do this yet).
- **Seed**: the starting number for all random choices. The same seed gives the same choices.
- **Supervised learning**: copying a teacher's answers.
- **Teacher**: the program whose scores are copied. Here it is Stockfish.
- **Training**: searching for weights that bring the answers closer to the teacher's.
- **Validation set**: games set aside to judge a network on, never trained on.
- **Weight**: one of the adjustable numbers inside a neural network.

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
