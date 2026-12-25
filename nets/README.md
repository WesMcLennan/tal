# Networks

Every neural network that has played a recorded game, or is about to, is listed
here: what it was trained on, with which settings and seed, and what happened
when it was tested. **Failures stay on the list.** A list of only the successes
would be a lie about how many tries it took.

So far one network has played: attempt 1 in the table at the end. It was listed
there before its first game, passed its test on 24 December 2026, and is kept.
Attempt 2 is listed there too. It has not played yet (as of the afternoon of 24
December 2026).

## What a network is

A file ending in `.talnet`: the numbers of a small neural network that judges
chess positions in place of Tal's hand-typed evaluation. The exact format is in
`docs/phase2-design.md` (section 3.5). The file ends with a checksum, and the
engine refuses a file whose checksum does not match. To use one:

```
setoption name EvalFile value nets/<name>.talnet
```

**Big and small files** (new on 24 December 2026). A network can be stored in two
ways. The big file has two bytes for every number. The small one has one byte for
every number, and in full only the few that do not fit into one byte. That is
about half the size. Nothing is rounded, so Tal plays exactly the same moves with
either file. Only a program built after this change can read a small file. The one
that played with attempt 1, `builds/tal-p2r1`, refuses it with a message.

The files in this folder are the big ones. This makes the small one, always the
same, byte for byte:

```
cargo run --release -p tal-train -- shrink --net nets/<name>.talnet --out <new file>.talnet
```

The two files have different checksums. Tal prints the checksum of the file it has
loaded, so this list says which file that was. The last column is the count of
positions from `tal bench 9 --net <file>`. If two files give the same count, the
search went the same way with both.

**Both files are one network, and one network is one attempt.** The small file of a
network that has played is not a new try, and neither is the big one after the small
one. So both files are in this list before either of them plays a recorded game. The
scripts that play the tests look here. They refuse a network that has already played as
its other file, and one that does not have both of its files in this list. (If a new
kind of network can be stored in one way only, its row has to say "the only form".)

| Network | File | Bytes | Checksum that Tal prints | sha256 | `bench 9` |
|---|---|---|---|---|---|
| `tal-r1-a1` | big, in this folder | 197,420 | `1fdb548806dfd607` | 4ea51de0d1c4f9ef76fc315e28a54b46328e01e2ca952d8e111ba7f455b940e0 | 186,210,678 |
| `tal-r1-a1` | small, in the play page | 95,420 | `7dd01ed1039c640e` | b4ca82eb861352ebd68bd6e09c3cc9903da2a4f43faa18b8446900795813e4c4 | 186,210,678 |
| `tal-r2-a2` | big, in this folder | 197,420 | `e20926180d85b3d6` | a2d0299b8c714fbd7566f97cef8ee466b5e70614a817d6df6badb5d89304a615 | 193,121,326 |
| `tal-r2-a2` | small | 97,102 | `df6b9ab17558e290` | 8023c76562953ce093c06b7969df76363c187d1a98c93f5d8ffe28aa7600a650 | 193,121,326 |

## How a network gets onto this list

1. It is trained with `tal-train` on data made with `tal-data` or `tal-gen`.
   The run's settings and log are kept under `training/<run>/`.
2. Its file is saved here and committed, a row is added below with its sha256,
   and both of its files go into the list above, **before** it plays a single
   recorded game. (`tal-train shrink` makes the small file and prints the bytes,
   the checksum and the sha256 of both.)
3. It is tested under rules that were fixed before it was trained. They are in
   `matches/README.md`. Attempt 1 played against the hand-typed evaluation ("The
   plan for Phase 2, round 1", `scripts/run-net-experiment.sh`). From attempt 2
   on, a new network plays against the kept one ("The plan for Phase 2, round
   2", `scripts/run-net-round2.sh`).
4. The verdict is added to its row, whatever it is.

## Where the training positions come from

- Rounds 1 and 2: positions from Tal's own games, scored by Stockfish 19, which
  runs as a separate program. The network copies a strong teacher's judgement.
  This is **supervised learning**. Who won the games is not used.
- The test openings (`openings/8moves_v3.pgn`) are never training data. Every
  position that occurs in them is on a block-list, together with its mirror
  image (colours swapped, board flipped, the other side to move), because the
  network cannot tell the two apart. The data tools skip those positions, and
  the trainer refuses data that contains one. Honest limit: they are ordinary openings, so the training
  data still contains positions that arise after them.
- Test opponents are never training opponents.

## Attempts

**How to read the validation loss** (the loss on positions from games the
network never trained on; lower is better). The validation positions come from
games that begin with 8 random half-moves, like the training positions. Matches
begin with normal openings. In an audit on 24 December 2026 a throw-away
network had 0.45 of the hand-typed evaluation's loss on the validation set, but
0.62 of it on positions from saved matches. The validation loss does not
predict a match result.

**How attempt 1 was chosen.** From three training runs, by validation loss
only, before any game: `r1-all-b4096` 0.00583 (all 34 batches, batch 4,096),
`r1-all` 0.00633 (all batches, batch 16,384), `r1-reviewed` 0.00659 (only the
batches made by the reviewed generator, batch 16,384). The three runs and the
rule were fixed before training. The other two networks have not played and
will not. The network was trained with `tal-train` at commit 7ab2479; the
tools at commit 0fd8a81 rebuild the same pool and the same network byte for
byte. The figure in the table is the loss with the rounded weights that
actually play.

**How attempt 2 was chosen.** By the rules of round 2, which were fixed before
it was trained (`matches/README.md`, "The plan for Phase 2, round 2").
`scripts/train-round2.sh 2` made one pool from all 49 batches on the laptop on
24 December 2026 at 20:41 and trained three networks on it, which differ only
in the number of passes and the batch size. Their validation loss after the
last pass: `r2-a2-b4096-p20` 0.00550 (20 passes, batch 4,096, attempt 1's
settings), `r2-a2-b4096-p30` 0.00542 (30 passes, batch 4,096),
`r2-a2-b8192-p20` 0.00574 (20 passes, batch 8,192). The lowest plays. The
other two networks have not played and will not.

- The pool: 10,544,138 positions (`data/pool-r2-a2.bin`, sha256 1110f96c...,
  made by `tal-data` at commit 0fd8a81). 407,868 repeats and 5 positions from
  the test openings were dropped on the way. The last 430,293 are the
  validation set: the same two batches as for attempt 1, and exactly the same
  records (sha256 be984eae...), so the two losses can be put side by side.
- Who played the games: in 45 of the 49 batches Tal played with the hand-typed
  evaluation, as for attempt 1. In the four newest (seeds 3001 to 3004, about
  0.95 million positions) Tal played with attempt 1's network. Stockfish 19
  gave the scores in all of them, at depth 6 or 8. This is still **supervised
  learning**.
- The rule that decides whether it plays at all: its loss with the weights
  that play must be lower than attempt 1's on the same positions. It is:
  0.00542567 against 0.00584102, about 7% lower. So it gets its test.
- What that does and does not say: the network copies Stockfish's scores a
  little better on positions it has not seen. Whether it wins more games is
  what the test is for (see "How to read the validation loss" above).

| Attempt | File | sha256 | Trained on | Settings and seed | Validation loss (network / hand-typed) | Test | Verdict |
|---|---|---|---|---|---|---|---|
| 1 | nets/tal-r1-a1.talnet | 4ea51de0d1c4f9ef76fc315e28a54b46328e01e2ca952d8e111ba7f455b940e0 | 6,921,668 positions from Tal's own games (34 batches), scored by Stockfish 19 at depth 6 or 8. Batches sf8-seed1014 and sf8-seed1015 were kept out of training to measure the loss | 20 passes, batch 4,096, learning rate 0.001 falling to 0.00001, seed 1. State after pass 20 of `training/r1-all-b4096/` | 0.00584 / 0.01516 | Played 24 December 2026 with `builds/tal-p2r1`, every game at 10+0.1. Trial, 20 games: clean (no crashes, illegal moves or losses on time). Sequential test against the hand-typed evaluation: PASS after 208 games. Confirmation, 400 games against the hand-typed evaluation: 90.2%, +387 Elo (95% interval +342 to +442). Outside check, 200 games against Stockfish 19 set to 2000: 90.5%, where v0.1.0 scored 69.5%. Bytes: program 569,840, network 197,420. Full account in `RESULTS.md` | **KEPT.** Training made Tal stronger. The only attempt of round 1 |
| 2 | nets/tal-r2-a2.talnet | a2d0299b8c714fbd7566f97cef8ee466b5e70614a817d6df6badb5d89304a615 | 10,113,845 positions from Tal's own games (49 batches, 4 of them played with attempt 1's network), scored by Stockfish 19 at depth 6 or 8. Batches sf8-seed1014 and sf8-seed1015 were kept out of training to measure the loss, as for attempt 1 | 30 passes, batch 4,096, learning rate 0.001 falling to 0.00001, seed 1. State after pass 30 of `training/r2-a2-b4096-p30/` | 0.00543 / 0.01516 (attempt 1 on the same positions: 0.00584) | not played yet. Its matches are against attempt 1's network, not against the hand-typed evaluation (`scripts/run-net-round2.sh`) | |
