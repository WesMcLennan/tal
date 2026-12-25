# Phase 2, round 1: technical design

**Status: approved to build on 23 December 2026 ("Start Phase 2"). Round 1 is
built and has its answer: on 24 December 2026 the first trained network
(attempt 1) passed its test and is kept. The matches are in `RESULTS.md`.**
(changed 24 December 2026: this said that nothing had played a recorded game)

Deliberate limits of round 1, so nobody mistakes them for oversights: the
network is small (128 totals) and looks only at where the pieces are; it
trains on the teacher's score alone (the game result is recorded, but its
weight is 0); and the search is the unchanged v0.1.0 search. Bigger networks,
result mixing and the play-train-test loop come after round 1 has an answer.
(changed 24 December 2026: this gave "has no results" as the reason for the
weight of 0. That is true of the Lichess file only. Tal's own games, which
round 1 uses now, have results. Their weight is 0 all the same)

This is the working contract for everyone (people and AI agents) writing
Phase 2 code. It fixes things
exactly enough that separately written parts fit together. The beginner
explanation is in `LEARNING.md`, sections 11 to 14 (changed 24 December 2026:
it is written now).

If code and this file disagree, that is a bug in one of them. Fix it and say
which in the commit message. Places marked "changed 24 December 2026" were
brought into line with what was built and reviewed that night. No rule of the
experiment (section 8) was changed.

## 1. What round 1 is

One question: **does one round of training make Tal measurably stronger?**

- A small neural network replaces the hand-typed evaluation. The search does
  not change.
- The network is trained on positions scored by Stockfish. This is **supervised
  learning** (copying a teacher's answers). It is not reinforcement learning,
  and nobody may call it that. (changed 24 December 2026: "positions that
  already carry a score" was true of the Lichess file only)
- The answer comes from games against the old evaluation, under rules written
  down before the first game (`matches/README.md`). Training error decides
  nothing.

Rules that apply to every part:

- **Original code.** No code copied from Stockfish, bullet, or any other
  engine or trainer. Published ideas and maths are fine; say where an idea
  comes from in a comment.
- **`crates/tal-core` stays pure:** no outside libraries, no file, network,
  thread or clock code, and nothing the compiler cannot check for memory
  safety. `scripts/check.sh` enforces this by searching the source text, so
  do not even write the forbidden words in comments.
- **Tools outside the core use the standard library only.** No outside
  libraries anywhere in round 1.
- **Every network that plays a recorded game is listed** in
  `nets/README.md`, with its data, settings, seed and result, including the
  failures.
- **Test openings are never training data.** `openings/8moves_v3.pgn` is read
  only to build a block-list.
- **Reproducible:** every random choice comes from a seed that is written
  down. Same inputs and same seed give the same bytes.

## 2. Where things live

| Path | What | In git? |
|---|---|---|
| `crates/tal-core/src/nnue.rs` | The network: file format, loading, scoring. Pure. | yes |
| `crates/tal-core/src/net_eval.rs` | `NetEval`: the network made fast enough to play with (4.2). Pure. | yes |
| `crates/tal-core/src/eval.rs` | `AnyEval`: chooses hand-typed or network at run time | yes |
| `crates/tal/src/main.rs` | UCI option `EvalFile`, reading the file from disk | yes |
| `crates/tal-data/` | Library + program `tal-data`: training records, reading the Lichess file, block-list, shuffling, joining Tal's own games into one pool | yes |
| `crates/tal-train/` | Program `tal-train`: the trainer, export, checks | yes |
| `crates/tal-gen/` | Program `tal-gen`: Tal plays itself to make training positions, optionally scored by Stockfish | yes |
| `crates/tal-exam/` | Program `tal-exam`: compares Tal's moves with grandmasters' moves, with Stockfish as the judge. For finding weaknesses only: no training data, no measure of strength | yes |
| `crates/build-commit.rs` | Build script shared by the four tools: finds the git commit they are built from, for their manifests | yes |
| `data/` | Downloads and training records (many GB) | no |
| `training/<run>/` | One folder per training run: `config.txt`, `log.txt` kept; checkpoints not | partly |
| `nets/` | Finished networks (`.talnet`, 197,420 bytes each in the big form, see 3.5) and `nets/README.md` | yes |

(changed 24 December 2026: the rows for `net_eval.rs`, `tal-exam` and
`build-commit.rs` are new, because the files are; `tal-data` also joins Tal's own
games, 5.6)

## 3. The network

### 3.1 Shape

`(768 -> 128) x 2 -> 1`, written out:

- **768 inputs**, each 0 or 1: "is there a piece of this colour and kind on
  this square?" (2 x 6 x 64).
- **128 running totals** ("hidden layer"), computed twice: once seen from the
  side to move ("us"), once from the other side ("them"). Both use the same
  weights. This pair of 128 totals is called the **accumulator**.
- **1 output**: the score.

Constants (`tal_core::nnue`): `INPUTS = 768`, `HIDDEN = 128`.

### 3.2 Input numbering (the usual source of silent bugs)

One function, used by the engine **and** the trainer. Nobody re-implements it:

```rust
pub fn feature_index(perspective: Color, piece_color: Color, pt: PieceType, sq: Square) -> usize {
    let side = if piece_color == perspective { 0 } else { 1 };   // own pieces first
    let sq = if perspective == Color::White { sq } else { sq ^ 56 }; // Black sees the board flipped top to bottom
    side * 384 + pt.idx() * 64 + sq as usize
}
```

Squares are `a1 = 0 … h8 = 63`. Piece kinds are pawn 0 … king 5. So a position
and its mirror image (colours swapped, board flipped top to bottom, other side
to move) give the same inputs and must get the same score.

### 3.3 Arithmetic with decimals (trainer)

For one position, with `W1` (768 rows of 128), `b1` (128), `W2` (2 x 128), `b2`:

```
acc_us[i]   = b1[i] + sum of W1[f][i] over the inputs f that are on, seen from the side to move
acc_them[i] = the same, seen from the other side
a = clamp(acc, 0, 1)          h = a * a            ("SCReLU": squared clipped ramp)
out = b2 + sum_i W2[0][i] * h_us[i] + sum_i W2[1][i] * h_them[i]
score in centipawns = out * SCALE          (SCALE = 400)
```

### 3.4 Arithmetic with whole numbers (engine)

The engine uses rounded whole numbers, which are faster and give the same
answer on every computer. `QA = 255`, `QB = 64`.

| Trainer value | Stored as | Type |
|---|---|---|
| `W1`, `b1` | `round(x * QA)` | `i16` |
| `W2` | `round(x * QB)` | `i16` |
| `b2` | `round(x * QA * QB)` | `i32` |

Scoring, exactly (all in 64-bit whole numbers; `/` drops the fraction, towards
zero):

```
acc[i] = bias[i] + sum of rows            (16-bit, wrapping add; see 3.6)
v = clamp(acc[i], 0, QA)
sum = sum over both halves of v * v * output_weight[half][i]
out = sum / QA + output_bias
cp  = out * SCALE / (QA * QB)
score = clamp(cp, -EVAL_LIMIT, EVAL_LIMIT)       (EVAL_LIMIT = 20000, far below mate scores)
```

`Network::evaluate` in `nnue.rs` is the **reference**: simple, slow, obviously
right. Anything faster must give identical numbers, proven by a test.

### 3.5 File format (`.talnet`)

A network file has one of two forms. The first 8 bytes say which one, and
everything that loads a network reads both. (changed 24 December 2026: the small
form is new. The big form is as it was.) Numbers are little-endian, which means
that the lowest byte comes first.

**The big form: 197,420 bytes.** `tal-train export` writes it.

| Bytes | Content |
|---|---|
| 8 | the text `TALNET01` |
| 4 x 6 | `u32`: inputs (768), hidden (128), activation (1 = SCReLU), QA (255), QB (64), SCALE (400) |
| 768 x 128 x 2 | `W1` as `i16`, input by input (row `f` holds the 128 numbers for input `f`) |
| 128 x 2 | `b1` as `i16` |
| 2 x 128 x 2 | `W2` as `i16`: the "us" half, then the "them" half |
| 4 | `b2` as `i32` |
| 8 | `u64` checksum: FNV-1a (64-bit) of every byte before it |

**The small form: about half of that.** `tal-train shrink` makes it from the big
one. It holds the same network. Nothing is rounded.

| Bytes | Content |
|---|---|
| 8 | the text `TALNET02` |
| 4 x 6 | the same six numbers as in the big form |
| 736 x 128 | `W1`, one byte (`i8`) for each number, input by input, without the 32 inputs that can never be on |
| 128 | `b1`, one byte for each number |
| 2 x 128 | `W2`, one byte for each number: the "us" half, then the "them" half |
| 4 | `b2` as `i32` |
| 2 x n | the list: the n numbers that do not fit into one byte, as `i16` |
| 8 | the checksum, as in the big form |

- **How the list works.** One byte holds a whole number from -128 to 127. Here
  only -127 to 127 are numbers. -128 is a mark that says "this one is in the
  list". The first mark belongs to the first number in the list, the second mark
  to the second number, and so on. (A number that really is -128 goes into the
  list too.) So the list does not have to say where its numbers belong, and the
  file does not have to say how long the list is.
- **The size** is 94,636 bytes and 2 more for every number in the list. For
  `tal-r1-a1` that makes 95,420 bytes (392 in the list), for `tal-r2-a2` 97,102
  (1,233 in the list).
- **The inputs that can never be on** are pawns on the first and last rank: 8
  squares x 2 ranks x 2 sides = 32. There is no such position, and
  `Position::from_fen` refuses one.
- **"The same network"** therefore means: the 94,593 numbers that a position can
  use are the same, so every position gets the same score. The other 4,096 are
  never used. They are 0 after a small file was read.

`Network::from_bytes` rejects: a wrong text, a wrong length, any header number it
does not expect, a wrong checksum, and any network that fails 3.6. In a small
file, the list must also have exactly as many numbers as there are marks, and it
must not hold a number from -127 to 127, because those belong into one byte. So
there is only one right small file for a network, and nothing in a file is ever
ignored. Reading and writing both live in `nnue.rs`. The tests are there and in
`crates/tal-core/tests/net_file.rs`.

These checks find damage. They cannot know which network was meant. If somebody
exchanges two numbers in a file, of either form, and also works out the new
checksum, then the file is a correct file of another network, and Tal plays with
it. Only the list in `nets/README.md` shows that: neither the checksum nor the
sha256 is the one there.

**Which file was loaded?** The two files of one network have different checksums.
Tal prints the checksum at the end of the file that it loaded (4.3), so a log
shows which of the two it was. `nets/README.md` lists both.

### 3.6 Why nothing can overflow

- A running total is `bias + up to 32 rows` (at most 32 pieces on a board).
  At load time, for each of the 128 totals: `|bias| + the 32 largest |weights|`
  must be at most 32,767. Then the true value always fits in 16 bits. Updates
  use wrapping adds, so even if an intermediate step wraps, the final value is
  exact.
- One output term is at most `255 * 255 * 32768`, which fits in 32 bits. The
  sum of 256 of them is kept in 64 bits.
- The trainer keeps weights small enough (it clips `W1`, `b1` and `W2` to
  `[-1.98, 1.98]`), and `tal-train export` refuses to write a file that
  `from_bytes` would reject.

## 4. In the engine

### 4.1 Choosing the evaluation

```rust
pub enum AnyEval { Pst(PstEval), Net(Box<NetEval>) }   // implements Evaluator
```

The program uses `Searcher<AnyEval>`. Default is `Pst`, so nothing changes
unless a network is asked for. With every switch at its default, `bench` must
still visit exactly 236,965,677 positions (the v0.1.0 fingerprint).
`scripts/check.sh` and `scripts/run-net-experiment.sh` both check this
(changed 24 December 2026: the checks are built in now).

### 4.2 `NetEval`: fast scoring without touching the search

`NetEval` owns a `Network` and remembers 16 positions it scored: for each, the
8 bitboards (one for each colour, one for each kind of piece) and both
accumulators (White's view and Black's view). The place of a position in this
memory is its number of half-moves modulo 16, that is
`(2 * move number + (1 if Black is to move)) % 16`. A newly scored position
takes its place and pushes out the one that was there.

On `evaluate(pos)`:

1. Compare the 8 bitboards with those in the place before `pos`'s own. A square
   has changed if any of the 8 differs there. The piece that stood on it is an
   input that switched off, the piece that stands on it now is one that
   switched on.
2. If more than 3 inputs changed, compare with the position in `pos`'s own
   place too, and go on from there if fewer inputs changed. (One move changes 2
   inputs, 3 if it captures, 4 if it castles.)
3. If at least as many inputs changed as there are pieces on the board, start
   from an empty board instead: every piece is an input that switched on. This
   is a recount from scratch. A place not used yet counts as an empty board.
4. Subtract the rows that switched off and add the rows that switched on, in
   both views.
5. Pick "us" and "them" by the side to move and compute the output (3.4).

(changed 24 December 2026: this said 12 piece bitboards, but Tal stores a
position as 8. The inputs found are the same. "Than a full recount would cost"
is now said exactly: a recount costs one row for each piece on the board)

(changed 24 December 2026, later that day: `NetEval` used to remember only the
last position it scored. A search tries one move after another, so the last
position is usually two moves away and the one before both of them only one.
The scores are the same, with fewer rows to add and subtract)

This works for any positions, however far apart, so the search needs no
changes and the `Evaluator` trait stays as it is.

**Required test:** on long random walks through legal moves, with random
jumps to unrelated positions, `NetEval` and `Network::evaluate` return the
same number every time. `scripts/check.sh` runs it a second time with the
release build, the one that plays the matches (changed 24 December 2026: the
two builds are compiled with different settings).

### 4.3 UCI

- `option name EvalFile type string default <empty>`.
- `setoption name EvalFile value <path>`: `crates/tal` reads the file and
  hands the bytes to `Network::from_bytes`. An empty value or `<empty>`
  switches back to the hand-typed evaluation.
- **If the file cannot be read or is rejected, the program prints
  `info string ERROR: …` and exits with a failure code.** A match must never
  quietly run with the wrong evaluation; a dead engine is loud, a wrong one is
  not.
- After a successful load: `info string evaluation: network <path>, checksum <hex>`.
  This is the checksum at the end of the file, so it tells the big and the small
  file of one network apart (3.5; changed 24 December 2026: there was only one
  form before).
  A second line, `info string WARNING: this network is slow, because …`,
  follows if an output weight is above 128: the scores are right, but the quick
  way of adding them up could overflow, so the slow one is used. The trainer's
  limit (3.6) rules this out for our own networks (changed 24 December 2026:
  the warning is new, so that nobody tests a slow network without knowing it).
- Changing the evaluation also empties the hash table, so that no score of the
  old evaluation is used by the new one (changed 24 December 2026: new).
- `bench` works with a network loaded and prints which evaluation it used. The
  short form is `tal bench <depth> --net <file>`. With a network that is random
  or hardly trained, use a small depth: the search can grow so large that the
  default depth never ends (changed 24 December 2026: the short form and the
  warning are new).

### 4.4 Match scripts

`scripts/run-match.sh` must, for any engine whose options contain
`option.EvalFile=<path>`: refuse to start if the file is missing or is not
committed to git exactly as it is, or if the engine does not confirm that it
uses the network; make the match's own copy, `results/<id>/network-1.talnet`
(engine 1) or `network-2.talnet` (engine 2), and play with the copies, because
fastchess has the engines read their networks again before every game; write
path and sha256 to `versions.txt`; and on resume refuse if a hash changed. If
one of the match's own copies has changed or is gone, the match is spoiled: the
reason goes into `results/<id>/SPOILED` and the match can never have a result.
Copies and `SPOILED` are kept in git with the results. Paths are relative to
the project folder and cannot contain a space.

It also refuses engine options that the engine does not have or whose values it
does not allow. fastchess would leave those out and play on without them.

(changed 24 December 2026: a review showed that a match could still have been
played with the wrong evaluation, for example if the file in `nets/` changed
half way through)

## 5. Training data

### 5.1 One training example = 32 bytes (`tal_data::record::Record`)

| Offset | Size | Field |
|---|---|---|
| 0 | 8 | `occupied`: `u64`, bit `s` set if square `s` holds a piece |
| 8 | 16 | `pieces`: 32 half-bytes. Half-byte `k` describes the piece on the `k`-th occupied square in rising order. Byte `j` holds half-byte `2j` in its low 4 bits and `2j+1` in its high 4 bits. Value = piece kind (0–5) + 8 if Black. Unused half-bytes are 0 |
| 24 | 2 | `score`: `i16`, the teacher's score in centipawns **from the side to move's point of view** |
| 26 | 1 | `result`: game result for the side to move: 0 loss, 1 draw, 2 win, 255 unknown |
| 27 | 1 | `flags`: bit 0 = Black to move. Other bits 0 |
| 28 | 2 | `fullmove`: `u16`, move number if known, else 0 |
| 30 | 1 | `depth`: how deep the teacher searched (255 = 255 or more, 0 = unknown) |
| 31 | 1 | `source`: 0 artificial test data (made by `tal-train make-test-data`, never for a network that plays), 1 Lichess evaluations, 2 Tal self-play, 3 Stockfish-labelled |

(changed 24 December 2026: source 0 now has a meaning, and the name
`SOURCE_TEST_DATA` in `record.rs`. The trainer is tested on made-up positions,
and nobody may mistake them for real training data)

Castling rights and en passant are not network inputs, so they are not stored.

### 5.2 First source: the Lichess evaluations file (not downloaded)

`lichess_db_eval.jsonl.zst` from `database.lichess.org` (CC0: free for any
use). One line per position, with scores from Stockfish at several depths.
The file is read as a stream (`zstd -dc file | tal-data …`) and never fully
unpacked. Whoever downloads it writes its name, date, size and sha256 into
`data/MANIFEST.txt`. `filter-lichess` refuses to start without the same facts
and the expected number of lines, and copies them into the manifest of
everything made from the file (changed 24 December 2026: only the unpacked text
reaches the program, so it has to be told which file that is).

**Not downloaded so far (about 22.6 GB).** So round 1 uses the second source, Tal's own games (5.7), which was
planned as the fallback. The commands for the Lichess file are written and
tested, but have never read the real file. (changed 24 December 2026: the
heading said "Round 1 source")

### 5.3 Which positions are kept

For each line: take the evaluation with the greatest depth (ties: more
`knodes`), and its first line of play. Drop the position if:

1. the line cannot be parsed, or the position is not legal for our board code;
2. the score is a forced mate;
3. the score is beyond ±2,000 centipawns;
4. the side to move is in check;
5. the first move of the teacher's line captures something or promotes
   (those positions are the quiescence search's job). Castling is written
   king-takes-own-rook in this file: a move onto a piece of the mover's own
   colour is castling, not a capture. En passant is a capture. A first move
   that is missing or not legal in the position is dropped under this rule too,
   and counted under its own reason (changed 24 December 2026: the rule did not
   say what happens then);
6. the search depth is below the cut-off, chosen once from the survey
   (5.4) before any training, and written in the manifest;
7. the position is on the block-list (5.5).

Every drop is counted by reason and the counts go in the manifest.

### 5.4 Survey first, and which way round the scores are

`tal-data survey-lichess` reads the stream and prints: number of lines, depth
distribution, counts for each rule above, and a **point-of-view check**. Rule 6
is shown as a table by depth, because the survey has no cut-off yet. Rule 7 is
counted only if the block-list is given (changed 24 December 2026: this is how
the command does it).

The check: among positions that pass rules 1 to 5 and where one side has at
least 5 pawns' worth more material, compare the sign of the score with who is
ahead, separately for White to move and Black to move. If scores are from
White's point of view the sign follows White's material in both groups; if from
the mover's, it flips with the side to move. The tool prints the four
percentages (White or Black to move, White or Black ahead) and refuses to
continue unless one reading is clearly right (at least 90% against at most
10%). Scores of exactly 0 have no sign and are left out. Each of the four
groups needs at least 100 positions, otherwise the answer is: not clear.
`filter-lichess` repeats the check every million lines and stops if the data
clearly contradicts the setting. Records always store the mover's point of
view.

(changed 24 December 2026: only quiet positions count now. In the scores of our
own saved games, all positions together gave up to 8.4% wrong signs in a group,
quiet ones 3.9%)

### 5.5 Block-list from the test openings

`tal-data blocklist openings/8moves_v3.pgn` plays through every game in the
test opening file and writes one key for every position reached, including
the start of each opening. It needs a reader for standard move notation
("SAN", like `Nf3`), which lives in `tal-data`. Checks: every move must match
exactly one legal move, and every opening position recorded in
`results/*/games.pgn` must be on the list, whether it is given by a `FEN` tag
or, as in all games so far, by moves marked `{book}`. A game with neither is an
error (changed 24 December 2026: our saved games turned out to have no `FEN`
tags, so a check of the tags alone would have checked nothing).

**What counts as the same position:** the same pieces on the same squares
with the same side to move. Castling rights, en passant and move counters are
ignored, because the network cannot see them. The key is
`tal_core::nnue::checksum` (FNV-1a) of the first 24 bytes of the position's
`Record` (occupied squares and pieces) followed by one byte for the side to
move (0 White, 1 Black). `tal_data::blocklist` owns this function and the
file format (the text `TALBLOCK`, a count, the sorted keys, then a checksum;
all little-endian); everything that needs the block-list calls it. It is
already written.

**Mirror images are blocked too.** The key of each position's mirror image
(colours swapped, board flipped top to bottom, other side to move) goes on the
list as well, because the network gets the same inputs for both (3.2). That
makes 328,096 keys for the 164,195 different positions of `8moves_v3.pgn`. So a
position is blocked if it or its mirror image occurs in the test openings.
`tal_data::mirror` owns the function that makes a mirror image. All tools read
the list with `tal_data::openings::load_list`, which refuses empty lists and
lists without mirror images. (changed 24 December 2026: new. A review found
that the first list had no mirror images. Of the 1.86 million self-play
positions made with that list, 5 are mirror images of test positions.
`tal-data pool` drops them)

Honest limit, to be stated in `nets/README.md`: these are normal openings, so
training data will still contain positions that arise *after* them.

### 5.6 Shuffling and splitting

The trainer reads one shuffled file, the **pool**. Its last records are the
validation set, everything before them can be trained on:

- **Training set:** the first `N` records of the pool (round 1: 50,000,000,
  or the whole pool minus the validation set if it is smaller).
- **Validation set:** never trained on. For a Lichess pool it is the last
  1,000,000 records. For Tal's own games it is whole batches, see below.

The loss on the validation set shows whether the network merely memorises. It
is also what settings and candidate networks are chosen by (6.3, and the plan
in `matches/README.md`). It never shows that a network plays well. Only matches
do. (changed 24 December 2026: this said "used only to watch for memorising",
which contradicted 6.3 and the plan)

**The Lichess file.** The filter writes each kept record to one of 64 bucket
files chosen at random (seeded). `tal-data shuffle` then loads one bucket at a
time, shuffles it in memory and appends it to `data/lichess-pool.bin`. The
result is a uniformly shuffled pool using little memory (the laptop has 8 GB).

**Tal's own games.** `tal-data pool` makes the pool from batches, the files
that `tal-gen` writes (5.7):

1. Every batch must fit its own manifest. Unfinished files, damaged ones and
   the same data given twice are refused. The scores must make sense, too. A
   batch is refused if a record was not scored at the depth the manifest names,
   if a score is beyond the manifest's limit, or if the scores do not fit the
   games: of all positions with a score of 300 centipawns or more for one side,
   in games that were not drawn, this side must have won at least 70%. In each
   of the first 35 batches it won 92% to 93%. With the wrong sign in front of
   every score it would be 8%.
2. Positions on the block-list are dropped, because a batch may be older than
   the list. Of positions that repeat, all but the first are dropped. A
   position and its mirror image count as the same. Both kinds of drop are
   counted for each batch. The batches kept apart for validation (see below)
   are read first, so it is always the training part that loses a repeat. Then
   come the batches whose scores were given with the 50-move count set to 0
   (5.7), and after them the older ones. So if a position has two scores, the
   better one stays. Within each of these groups the names decide.
3. From old batches, positions close to the 50-move rule are dropped, before
   repeats are looked for. See below.
4. The rest is shuffled from a seed. The same batches, options and block-list
   give the same pool, byte for byte.

(changed 24 December 2026: the command is new. The Lichess commands could not
join batches of games. The checks of the scores came last, after an audit had
shown that a batch with every sign wrong was accepted. Evening: rule 3 is new.
Later that evening: before, the names alone decided which score stayed, and
`sf6-net-seed3001` comes before `sf6-seed2031`. So an old score could win over a
better new one. In a pool with the first four new batches, that happened to 16,262
of their 876,286 positions. A pool made of old batches only is the same as before,
byte for byte)

**Positions close to the 50-move rule** (changed 24 December 2026, evening:
new). A game is drawn when both sides have made 50 moves without a capture or a
pawn move. Stockfish moves its scores towards 0 as that comes nearer. In the
batches made before that evening it was told the real count, which the network
cannot see (5.7). The study in `docs/research/network-exam.md`, section 7,
measured how far the count alone moves the scores of the teacher, on the scale
on which the networks' own error is 5 to 8. The last column is counted over all
12,617,874 positions of the 56 old batches (1001 to 1015, 2001 to 2030 and 3001
to 3011):

| Count in half-moves | Error made by the count alone | Share of the old positions |
|---|---|---|
| 20 to 39 | 0.7 | 3.2% |
| 40 to 59 | 1.9 | 1.7% |
| 60 to 79 | 4.1 | 1.1% |
| 80 and more | 20.9 | 0.9% |

`tal-data pool` therefore drops positions with a count of 40 or more, but only
from batches whose manifest lacks the line `label_half_move_counter`.
`--counter-limit N` sets another limit, `--counter-limit none` drops nothing.
Older builds of `tal-data` do not know this rule and say nothing about it. So from
attempt 3 on, `scripts/train-round2.sh` refuses them, and pools they made.
Going by the table, 40 takes away 92% of the harm and costs 3.7% of the old
positions. 20 would cost 6.9%, to take away a rest that is small beside the
networks' own error. The study recommends 20 for the network's own games, but
as a matter of logic. Which of the two gives the better network has not been
tested.

| Old batches | Positions | Dropped at 20 | Dropped at 40 |
|---|---|---|---|
| Hand-typed evaluation, scored at depth 8 (1001 to 1015) | 3,431,697 | 182,670 (5.3%) | 89,216 (2.6%) |
| Hand-typed evaluation, scored at depth 6 (2001 to 2030) | 6,571,852 | 370,504 (5.6%) | 180,220 (2.7%) |
| Network against itself (3001 to 3011) | 2,614,325 | 319,437 (12.2%) | 193,983 (7.4%) |

A record does not hold the count, so `tal_data::counter` works it out. The
records of a batch stand in the order in which they were played, and each has
its move number and the side to move. As long as no pawn moves and nothing is
captured, the count grows by exactly the half-moves between two positions.
After a pawn move or a capture it begins again at 0 with the next saved
position, even if a few half-moves have gone by since. So the error goes in one
direction: the count is never too high, and no good position is dropped by
mistake, but a few late ones stay in. It was compared with the real count in
800 games from three old batches, played again with the code of `tal-gen`
(59,612 positions). It was never too high, 0.1 too low on average and 6 at
most. Of the 2,794 positions with a real count of 40 or more it missed 10. An
automatic test does the same with small batches.

This rule does not touch the batches that are kept apart for validation. With
other positions there, a new network could not be compared with networks 1 and
2. The price: 2.9% of the positions in batches 1014 and 1015 have a count of 40
or more. Their scores are too close to 0, and a network that judges them
rightly is marked down for it. A fairer yardstick for later networks is new
batches that are left out of the pool.

The validation set here is whole batches (whole files, each with its own seed)
that are never part of the training data. `--validation-files N` keeps apart
the last N by name. They are chosen before training and named in the pool's
manifest. The option must be given: without it the last records come from the
same games as the rest, and the pool's report and manifest say so.

Single positions must never be held back from a shuffled pool: positions of one
game are nearly copies of each other, so the loss on them also falls when the
network merely memorises. In a trial the same network had a loss of 0.0063 on
other positions from its training games and 0.0098 on games it had never seen.
(changed 24 December 2026: this was found twice, while the trainer and while
`tal-gen` were checked)

Two networks may be compared by validation loss only if their pools end with
the same validation set. The manifest gives its sha256 for that. Pools made
with the same batches kept apart, the same block-list and the same seed end
with the same bytes, whatever else is in them.

**The manifest.** Both commands write one next to the pool,
`<pool>.manifest.txt`. For a Lichess pool it holds the filter's part first and
then the shuffle's, each with a line `status: VALID`. It says how many
validation positions also occur earlier in the pool (the same board with other
castling or en passant rights, or mirrored). They are counted, not removed. In
a pool of Tal's own games there are none, since repeats are dropped. The
trainer refuses a pool that does not fit its manifest (`status`, `bytes`,
`sha256`). It also reads the line `validation set, records at the end: N`
there: N is the default for its setting `--val`, and a number that would mix
the validation set with the training examples is refused. So is a pool whose
last N records do not have the checksum on the line `validation set, sha256 of
these records`.

For every batch, the manifest of a pool of Tal's own games also names the
commit of the program that made it ("not recorded" for the first 11 batches),
the evaluation Tal played with (both, if two played against each other),
whether Stockfish was told the real 50-move count, how many positions were
dropped because of it, and the checksum of the block-list that was used. If the
scores come from more than one teacher, the report has a warning.
(changed 24 December 2026: the name and the lines were not fixed before. The
size of the validation set had to be copied by hand, and a wrong number went
unnoticed. A pool did not say which program had made its batches. Evening: the
50-move count and games between two evaluations are new)

### 5.7 Second source: Tal's own games (`tal-gen`)

Needed later for the play-train-test loop. It was also the fallback for round 1
if the Lichess file was not available, and that is what happened: round 1 is
trained on Tal's own games, scored by Stockfish 19. What has been made, and
with which settings, is listed in `data/MANIFEST.txt`. That folder is not in
git, but the trainer copies the list into the `config.txt` of every run, which
is. So the list is public in the end, and nothing private may be in it.
(changed 24 December 2026: see 5.2)

`tal-gen selfplay` plays Tal against itself and writes records:

- **Opening:** the first 8 half-moves are chosen at random (seeded) from the
  legal moves. The opening is thrown away and redrawn if the game is already
  over, or if a quick search scores it beyond ±300 centipawns. If two
  evaluations play against each other, both are asked (see below).
- **Play:** both sides search a fixed number of positions per move (the
  `--nodes` setting, default 5,000), with a fresh hash table each game. No
  clock is involved, so games are repeatable.
- **End:** checkmate, stalemate, the 50-move rule, threefold repetition,
  insufficient material, or 400 half-moves (scored as a draw).
- **Which positions are saved:** side to move not in check, the move chosen
  is not a capture or promotion, the search finished at least depth 1 (before
  that its score means nothing), the score is not a mate score and is within
  ±2,000, and neither the position nor its mirror image is on the block-list
  (5.5). Every other position is counted once, under the first of these rules
  that it breaks (changed 24 December 2026: the rule about depth 1 and the
  mirror images are new).
- **What is saved:** the score from the side to move's point of view, the
  search depth reached, and, once the game is over, the result for the side
  to move. `source` is 2.
- **With `--label-engine <program>`** (for example `stockfish`): each saved
  position is also sent to that program as a full FEN, including castling
  rights but with the 50-move counter set to 0, and searched to
  `--label-depth`. Its score replaces Tal's and
  `source` becomes 3. Positions it scores as mate or beyond 2,000 centipawns,
  or in which its best move is a capture or a promotion (5.3 rule 5), are
  dropped and counted. The program is run as a separate process and spoken to
  in UCI. It gets one thread and 16 MB of memory and is told to forget
  everything before each game, so that its scores can be repeated. Nothing of
  it is copied. (changed 24 December 2026: rule 5 was missing here. The
  batches with seeds 1001 to 1011 were made without it, so about 6% of their
  positions are such captures or promotions. Their scores are noisier, not
  wrong)
- **Known limit:** the FEN carries the real count of moves without a capture or
  pawn move (for the 50-move rule). Stockfish lowers its scores as that count
  rises, but the network cannot see it. Of 4,339 positions looked at, 7.9% had
  a count of 20 or more, and their scores were 9% to 31% smaller (medians).
  Left as it is for round 1 (changed 24 December 2026: measured during the
  review).
- **The limit is gone** (changed 24 December 2026, evening): the label engine
  is now told that the counter is 0. The study in
  `docs/research/network-exam.md`, section 7, found that the scores of
  positions with a count of 80 or more were only about half as large as they
  should be, and that 12% to 13% of the positions in the network's own games
  have a count of 20 or more. The line `label_half_move_counter` in the
  manifest of a batch says that it was made with the new rule. Batches without
  that line have the old one. Networks 1 and 2 were trained on the old kind
  only. When a pool is made, `tal-data` drops the worst of the old positions
  (5.6).
- **Evaluation:** hand-typed by default, or `--net <file.talnet>`, which uses
  the engine's own `NetEval`. The manifest next to every data file names all
  settings, the git commit and the checksum of the program that made it
  (changed 24 December 2026: many builds share one version number, so that
  number alone does not say which program it was).
- **A network against the hand-typed evaluation** (changed 24 December 2026,
  evening: new). With `--opponent hand-typed`, allowed only together with
  `--net`, the network plays one side of every game: White in games with an
  even number (the first one is number 0), Black in the others. The hand-typed
  evaluation plays the other side. Each side has a search and a hash table of
  its own, so neither can use what the other one found. **The opening must suit
  both:** each evaluation searches it with an empty hash table, and one refusal
  is enough. If only one were asked, all games would start from positions that
  are level in its eyes, and the other side would have no say. In practice it is
  the network that decides. Of 2,000 random openings, network 1 refused 424. The
  hand-typed evaluation refused 176, and all of these are among the 424. So
  these games begin like those of the network against itself. Which positions
  are saved, and how they are scored, is the same as in all other games, for
  both sides. (Without a label engine that means scores from two evaluations,
  each from the side to move.) The manifest names the opponent and counts the
  wins, draws and losses of the network's side. They measure no strength: both
  sides search the same number of positions, so the network does not pay for
  being slower, there is no clock, and the openings are random. Without the
  option, every byte of the data is the same as before. That was checked
  against the program of commit `e61564b`, with 60 games each for the
  hand-typed evaluation and for a network, with and without Stockfish's scores.
- **Three sorts of batches in turn** (changed 24 December 2026, evening: new).
  With the word `in-turn` as its fifth argument,
  `scripts/gen-selfplay-chain.sh` makes batches of the hand-typed evaluation
  against itself (`sf6-seed<N>.bin`), of a network against the hand-typed
  evaluation (`sf6-mix-seed<N>.bin`), and of the network against itself
  (`sf6-net-seed<N>.bin`). The seed alone decides which: what is left over when
  it is divided by 3 is 0, 1 or 2, in this order. So a chain that is started
  again carries on in the same way. A seed counts as used if a batch of any
  sort has it, at any label depth (changed 24 December 2026, late evening: only
  the same depth was looked at. So a chain at depth 6 would have used seed 1014
  again and played the very games that, scored at depth 8, are half of the
  validation set. In 20 games, 98% of the positions were the same). **Whether the
  second sort helps is not known.** The study in `docs/research/network-exam.md`,
  section 8, no longer recommends it. Such batches need a small trial first,
  against as many positions from as many games of the other sorts.
- Several games run at once on separate threads. Results are written in game
  order, so the output does not depend on thread timing.
- Never uses `openings/8moves_v3.pgn`, and never plays against the test
  opponents.

## 6. The trainer (`tal-train`)

Our own code, standard library only, using all processor cores.

### 6.1 Loss

For each example, `p = sigmoid(out)` and the target is
`t = sigmoid(score / SCALE)` (when a game result is known later:
`t = lambda * sigmoid(score / SCALE) + (1 - lambda) * result / 2`). The loss is
`(p - t)^2`, averaged over the batch.

### 6.2 Gradients (what the checker will compare against)

```
d_out      = 2 * (p - t) * p * (1 - p)
dW2[k][i]  = d_out * h_k[i]                  db2 = d_out
d_acc_k[i] = d_out * W2[k][i] * 2 * a_k[i]   if 0 < acc_k[i] < 1, else 0
db1[i]     = d_acc_us[i] + d_acc_them[i]
dW1[f][i] += d_acc_us[i] for each input f on in "us"; likewise for "them"
```

### 6.3 Optimiser and defaults

AdamW: `beta1 = 0.9`, `beta2 = 0.999`, `eps = 1e-8`, weight decay `0.01`
(applied as `w -= lr * decay * w`), batches of at most 16,384 examples, all as
equal as possible, learning rate from `0.001` falling along a cosine curve to
`0.00001`, 20 passes over the data. After each step `W1`, `b1`, `W2` are
clipped to `[-1.98, 1.98]`. Starting values, random from the seed: `W1` between
-0.035 and 0.035, `b1` between 0 and 0.1, `W2` between -0.5 and 0.5; `b2`
starts at 0. (changed 24 December 2026: the starting ranges were left open, and
a last batch of a few examples would have counted as much as a full one)

These defaults may be changed by looking at **validation loss only**, never at
game results, and the values used are saved with every run. Validation loss
means the loss on games the network has seen nothing of (5.6). Lambda (6.1)
cannot be chosen this way, because it changes what counts as the right answer.
For runs with lambda below 1 the log has a second column, `score_only_loss`,
which can be compared. (changed 24 December 2026: said exactly, because
settings chosen by the wrong number would make the network worse without
anybody noticing)

### 6.4 Must-haves

- **Deterministic:** same data, settings and seed give the same file, byte for
  byte, with any number of threads. A batch is cut into small pieces of fixed
  size, and their sums are added in a fixed order. (changed 24 December 2026:
  this promised it only for the same number of threads)
- **Resumable:** a checkpoint after every pass (weights, optimiser state,
  position in the schedule). Interrupt and restart must give the same final
  bytes as an uninterrupted run.
- **Logs:** `training/<run>/log.txt` gets one line per pass: training loss,
  validation loss, examples per second, time. At the end it names the pass
  with the lowest validation loss. It says how many validation positions are
  not really new to the network. `config.txt` holds every setting, the data
  manifest and the seed. It also holds the fixed numbers of the recipe, the git
  commit and the checksum of the program, and a copy of the `MANIFEST.txt` in
  the data's folder. A new run must name `--blocklist` (it does not start if a
  test position is in the data) or say `--no-blocklist`.
  A line that begins with `# WARNING` says what cannot be trusted about the run,
  for example its validation loss. The trainer goes on all the same, because small
  trials cause such warnings on purpose. So look for these lines before a network
  is exported.
  (changed 24 December 2026: the record of a run has to say everything that is
  needed to repeat it, and nobody should train on test positions by accident)
- **Baseline:** `tal-train baseline` prints the validation loss of the
  hand-typed evaluation on the same examples, and that of always answering
  "equal", so "the network predicts the teacher better than the old
  evaluation" is a number, not a hope (changed 24 December 2026: the second
  number is new, a loss that anything useful has to beat).
- **Export:** `tal-train export` writes the `.talnet` through
  `Network::to_bytes`, then reloads it with `from_bytes`. It prints the file's
  checksum (as the engine shows it) and its sha256 (for `nets/README.md`). If
  the network was trained on artificial data, the file's name must begin with
  `ARTIFICIAL-`, or it is not written. (changed 24 December 2026: the numbers
  for the record and the guard against test networks are new)
- **Shrink:** `tal-train shrink --net <file> --out <file>` writes the small form
  of a network file (3.5). It reads the new file back from the disk and compares
  every number that a position can use with the old file. If one is different, it
  fails. `scripts/build-web.sh` uses it for the play page. (changed 24 December
  2026: new)
- **Check:** `tal-train check-net` compares every number in the file with its
  trained weight. For that it reads the bytes by itself, by the tables in 3.5,
  and not with the engine's reader, which shares its order of the numbers with
  the writer. Then it scores the validation positions in three ways: (a)
  decimals with the trained weights, (b) decimals with the rounded weights, (c)
  the engine's whole numbers (3.4). (b) and (c) may differ by at most 1.1
  centipawns, because the engine drops fractions in two divisions. More is a
  bug. (a) against (c) is the price of rounding. It is reported in centipawns
  (for good small networks 4 to 9 on average, 24 to 60 at most) and judged by
  the loss. The check also fails if training removed less than 5% of the loss
  of always answering equal, if rounding gives back more than 2% of that gain,
  or if more than 1% of the scores are at the limit of 20,000.
  (changed 24 December 2026: "more than a few centipawns means a bug" mixed up
  two things. Rounding alone costs more than that in a good network, and a real
  bug can hide in less)

## 7. Tests that must exist before any network plays a game

1. `feature_index`: 768 different values per point of view; mirror rule holds.
2. File format: write then read gives the same network; a changed byte, wrong
   length or wrong header is rejected. The same for the small form, which must
   also give the same scores as the big one (changed 24 December 2026: the small
   form is new).
3. Mirror test: a position and its mirror image get the same score, with a
   random network, through both `Network::evaluate` and `NetEval`.
4. `NetEval` equals `Network::evaluate` on random walks (4.2).
5. Overflow: a network at the limits of 3.6 scores without wrapping errors; a
   network beyond them is rejected at load.
6. Hand-worked example: a tiny network whose score can be checked by hand.
7. Gradient check: the trainer's gradients match slopes measured by nudging
   each kind of weight, in 64-bit decimals, on a small network.
8. The trainer can drive the loss on a handful of examples to nearly zero.
9. Determinism and resume (6.4).
10. Record: position to 32 bytes and back gives the same board; bad bytes are
    rejected.
11. Lichess reader: sample lines (including castling in king-takes-rook form,
    en passant, mates, several depths) are kept or dropped for the right
    reason.
12. Notation reader: known games replay to known positions; ambiguous or
    illegal moves are errors.
13. With no network loaded, `bench` gives exactly the v0.1.0 position count.

(changed 24 December 2026: all thirteen exist now, and `scripts/check.sh` runs
them. Test 11 knows only the example on the Lichess page and lines written by
hand, because the real file has not been downloaded)

## 8. The experiment

Written into `matches/README.md` and committed **before** any network plays a
recorded game. In short: same program
and search on both sides, network against hand-typed evaluation, 10+0.1,
sequential test (0 against 10 Elo, 5% error rates), at most 4,000 games; then
a fixed 400-game match for the Elo figure and 200 games against Stockfish.
Keep the network only if the test passes with no crashes, illegal moves or
time losses.

## 9. Who writes what

Shared pieces are written first and committed, so separately written parts
start from the same definitions: `nnue.rs` (3.2 to 3.6, the reference
scoring), `tal_data::record` (5.1), `tal_data::rng` and
`tal_data::blocklist` (the key and the file of 5.5).

| Work package | Owns |
|---|---|
| Engine | `NetEval`, `AnyEval`, UCI `EvalFile`, `bench`, `run-match.sh` hashing, tests 3–5 and 13 |
| Trainer | `crates/tal-train/` (6), tests 7–9 |
| Data | `crates/tal-data/` except `record.rs`, `rng.rs` and `blocklist.rs` (5.2 to 5.6), tests 11–12 |
| Self-play | `crates/tal-gen/` (5.7) |

A package does not edit another package's files. Needed changes to shared
pieces are reported, not made.

(changed 24 December 2026: all four packages are written, reviewed and joined
on `main`, together with `tal-data pool` (5.6), which came later. More pieces
are shared now, because the packages had solved the same small problems for
themselves: mirror images, SHA-256 and console messages in `tal-data`, the
checksum for data that arrives in pieces in `nnue.rs`, and
`crates/build-commit.rs`)
