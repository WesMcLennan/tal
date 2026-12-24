# Phase 2, round 1: technical design

**Status: approved to build on 23 December 2026 ("Start Phase 2"). Nothing
described here has played a recorded game yet.**

Deliberate limits of round 1, so nobody mistakes them for oversights: the
network is small (128 totals) and looks only at where the pieces are; it
trains on the teacher's score alone (the game result is recorded but its
weight is 0 for the Lichess source, which has no results); and the search is
the unchanged v0.1.0 search. Bigger networks, result mixing and the
play-train-test loop come after round 1 has an answer.

This is the working contract for everyone (people and AI agents) writing
Phase 2 code. It fixes things
exactly enough that separately written parts fit together. The beginner
explanation will go in `LEARNING.md` once the code exists.

If code and this file disagree, that is a bug in one of them. Fix it and say
which in the commit message.

## 1. What round 1 is

One question: **does one round of training make Tal measurably stronger?**

- A small neural network replaces the hand-typed evaluation. The search does
  not change.
- The network is trained on positions that already carry a score from
  Stockfish. This is **supervised learning** (copying a teacher's answers).
  It is not reinforcement learning, and nobody may call it that.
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
| `crates/tal-core/src/eval.rs` | `AnyEval`: chooses hand-typed or network at run time | yes |
| `crates/tal/src/main.rs` | UCI option `EvalFile`, reading the file from disk | yes |
| `crates/tal-data/` | Library + program `tal-data`: training records, reading the Lichess file, block-list, shuffling | yes |
| `crates/tal-train/` | Program `tal-train`: the trainer, export, checks | yes |
| `crates/tal-gen/` | Program `tal-gen`: Tal plays itself to make training positions, optionally scored by Stockfish | yes |
| `data/` | Downloads and training records (many GB) | no |
| `training/<run>/` | One folder per training run: `config.txt`, `log.txt` kept; checkpoints not | partly |
| `nets/` | Finished networks (`.talnet`, about 197 KB each) and `nets/README.md` | yes |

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

Little-endian. Total 197,420 bytes.

| Bytes | Content |
|---|---|
| 8 | the text `TALNET01` |
| 4 x 6 | `u32`: inputs (768), hidden (128), activation (1 = SCReLU), QA (255), QB (64), SCALE (400) |
| 768 x 128 x 2 | `W1` as `i16`, input by input (row `f` holds the 128 numbers for input `f`) |
| 128 x 2 | `b1` as `i16` |
| 2 x 128 x 2 | `W2` as `i16`: the "us" half, then the "them" half |
| 4 | `b2` as `i32` |
| 8 | `u64` checksum: FNV-1a (64-bit) of every byte before it |

`Network::from_bytes` rejects: wrong length, wrong text, any header number it
does not expect, a wrong checksum, and any network that fails 3.6. Reading and
writing both live in `nnue.rs`, with a round-trip test.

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

### 4.2 `NetEval`: fast scoring without touching the search

`NetEval` owns a `Network` and remembers the last position it scored: its
piece bitboards and both accumulators (White's view and Black's view).

On `evaluate(pos)`:

1. Compare the 12 piece bitboards with the remembered ones. Each differing
   bit is one input that switched on or off.
2. If nothing is remembered, or more inputs changed than a full recount would
   cost, recount from scratch. Otherwise subtract the rows that switched off
   and add the rows that switched on, in both views.
3. Pick "us" and "them" by the side to move and compute the output (3.4).

This works for any two positions, however far apart, so the search needs no
changes and the `Evaluator` trait stays as it is.

**Required test:** on long random walks through legal moves, with random
jumps to unrelated positions, `NetEval` and `Network::evaluate` return the
same number every time.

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
- `bench` works with a network loaded and prints which evaluation it used.

### 4.4 Match scripts

`scripts/run-match.sh` must, for any engine whose options contain
`option.EvalFile=<path>`: refuse to start if the file is missing, write the
path and its sha256 to `versions.txt`, and on resume refuse if the hash
changed. Paths are relative to the project folder.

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
| 31 | 1 | `source`: 1 Lichess evaluations, 2 Tal self-play, 3 Stockfish-labelled |

Castling rights and en passant are not network inputs, so they are not stored.

### 5.2 Round 1 source: the Lichess evaluations file

`lichess_db_eval.jsonl.zst` from `database.lichess.org` (CC0: free for any
use). One line per position, with scores from Stockfish at several depths.
The file is read as a stream (`zstd -dc file | tal-data …`) and never fully
unpacked. Its date, size and sha256 are recorded in `data/MANIFEST.txt`.

**Needs the owner's yes before downloading (about 22.6 GB).**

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
   colour is castling, not a capture. En passant is a capture;
6. the search depth is below the cut-off, chosen once from the survey
   (5.4) before any training, and written in the manifest;
7. the position is on the block-list (5.5).

Every drop is counted by reason and the counts go in the manifest.

### 5.4 Survey first, and which way round the scores are

`tal-data survey-lichess` reads the stream and prints: number of lines, depth
distribution, counts for each rule above, and a **point-of-view check**.

The check: among positions where one side has at least 5 pawns' worth more
material, compare the sign of the score with who is ahead, separately for
White to move and Black to move. If scores are from White's point of view the
sign follows White's material in both groups; if from the mover's, it flips
with the side to move. The tool prints the four percentages and refuses to
continue unless one reading is clearly right (at least 90% against at most
10%). Records always store the mover's point of view.

### 5.5 Block-list from the test openings

`tal-data blocklist openings/8moves_v3.pgn` plays through every game in the
test opening file and writes one key for every position reached, including
the start of each opening. It needs a reader for standard move notation
("SAN", like `Nf3`), which lives in `tal-data`. Checks: every move must match
exactly one legal move, and every opening position recorded in
`results/*/games.pgn` (the `FEN` tags) must be on the list.

**What counts as the same position:** the same pieces on the same squares
with the same side to move. Castling rights, en passant and move counters are
ignored, because the network cannot see them. The key is
`tal_core::nnue::checksum` (FNV-1a) of the first 24 bytes of the position's
`Record` (occupied squares and pieces) followed by one byte for the side to
move (0 White, 1 Black). `tal_data::blocklist` owns this function and the
file format (the text `TALBLOCK`, a count, the sorted keys, then a checksum;
all little-endian); everything that needs the block-list calls it. It is
already written.

Honest limit, to be stated in `nets/README.md`: these are normal openings, so
training data will still contain positions that arise *after* them.

### 5.6 Shuffling and splitting

The filter writes each kept record to one of 64 bucket files chosen at random
(seeded). `tal-data shuffle` then loads one bucket at a time, shuffles it in
memory and appends it to `data/lichess-pool.bin`. The result is a uniformly
shuffled pool using little memory (the laptop has 8 GB).

- **Training set:** the first `N` records of the pool (round 1: 50,000,000,
  or the whole pool minus the validation set if it is smaller).
- **Validation set:** the last 1,000,000 records. Never trained on. Used only
  to watch for memorising.

Self-play batches (5.7) are joined by `tal-data pool` instead. There the
validation set is whole batches (`--validation-files N`), never single
positions: positions of one game are nearly copies of each other, so the loss
on single ones also falls when the network only memorises. The batches that
were kept apart are the last records of the pool.

Both commands write a manifest next to the pool, `<pool>.manifest.txt`. The
trainer refuses a pool that does not fit it (`status`, `bytes`, `sha256`). It
also reads the line `validation set, records at the end: N` there: N is the
default for its setting `--val`, and a number that would mix the validation set
with the training examples is refused.

### 5.7 Second source: Tal's own games (`tal-gen`)

Needed later for the play-train-test loop, and as the fallback for round 1 if
the Lichess file is not available.

`tal-gen selfplay` plays Tal against itself and writes records:

- **Opening:** the first 8 half-moves are chosen at random (seeded) from the
  legal moves. The opening is thrown away and redrawn if the game is already
  over, or if a quick search scores it beyond ±300 centipawns.
- **Play:** both sides search a fixed number of positions per move (the
  `--nodes` setting, default 5,000), with a fresh hash table each game. No
  clock is involved, so games are repeatable.
- **End:** checkmate, stalemate, the 50-move rule, threefold repetition,
  insufficient material, or 400 half-moves (scored as a draw).
- **Which positions are saved:** side to move not in check, the move chosen
  is not a capture or promotion, the search score is not a mate score and is
  within ±2,000, and the position is not on the block-list (5.5).
- **What is saved:** the score from the side to move's point of view, the
  search depth reached, and, once the game is over, the result for the side
  to move. `source` is 2.
- **With `--label-engine <program>`** (for example `stockfish`): each saved
  position is also sent to that program as a full FEN, including castling
  rights, and searched to `--label-depth`. Its score replaces Tal's and
  `source` becomes 3. The program is run as a separate process and spoken to
  in UCI. Nothing of it is copied.
- **Evaluation:** hand-typed by default, or `--net <file.talnet>`.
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
(applied as `w -= lr * decay * w`), batch 16,384, learning rate from `0.001`
falling along a cosine curve to `0.00001`, 20 passes over the data. After each
step `W1`, `b1`, `W2` are clipped to `[-1.98, 1.98]`. Starting values: small
random numbers from the seed. These defaults may be changed by looking at
**validation loss only**, never at game results, and the values used are
saved with every run.

### 6.4 Must-haves

- **Deterministic:** same data, settings, seed and thread count give the same
  file, byte for byte. Threads each sum their share of a batch; the shares
  are added in a fixed order.
- **Resumable:** a checkpoint after every pass (weights, optimiser state,
  position in the schedule). Interrupt and restart must give the same final
  bytes as an uninterrupted run.
- **Logs:** `training/<run>/log.txt` gets one line per pass: training loss,
  validation loss, examples per second, time. At the end it names the pass
  with the lowest validation loss. `config.txt` holds every setting, the data
  manifest and the seed.
- **Baseline:** `tal-train` can print the validation loss of the hand-typed
  evaluation on the same examples, so "the network predicts the teacher
  better than the old evaluation" is a number, not a hope.
- **Export:** `tal-train export` writes the `.talnet` through
  `Network::to_bytes`, then reloads it with `from_bytes`.
- **Check:** `tal-train check-net` scores validation positions with the
  decimal arithmetic (3.3) and the engine's whole-number arithmetic (3.4) and
  prints the largest and average difference. More than a few centipawns means
  a bug.

## 7. Tests that must exist before any network plays a game

1. `feature_index`: 768 different values per point of view; mirror rule holds.
2. File format: write then read gives the same network; a changed byte, wrong
   length or wrong header is rejected.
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
