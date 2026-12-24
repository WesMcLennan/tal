# Networks

Every neural network that has played a recorded game is listed here: what it
was trained on, with which settings and seed, and what happened when it was
tested. **Failures stay on the list.** A list of only the successes would be
a lie about how many tries it took.

So far one network has played: attempt 1 in the table at the end. It was listed
there before its first game, passed its test on 24 December 2026, and is kept.

## What a network is

A file of about 197,000 bytes ending in `.talnet`: the numbers of a small
neural network that judges chess positions in place of Tal's hand-typed
evaluation. The exact format is in `docs/phase2-design.md` (section 3.5). The
file ends with a checksum, and the engine refuses a file whose checksum does
not match. To use one:

```
setoption name EvalFile value nets/<name>.talnet
```

## How a network gets onto this list

1. It is trained with `tal-train` on data made with `tal-data` or `tal-gen`.
   The run's settings and log are kept under `training/<run>/`.
2. Its file is saved here and committed, and a row is added below with its
   sha256, **before** it plays a single recorded game.
3. It is tested by `scripts/run-net-experiment.sh` under the rules in
   `matches/README.md` ("The plan for Phase 2, round 1").
4. The verdict is added to its row, whatever it is.

## Where the training positions come from

- Round 1: positions from Tal's own games, scored by Stockfish 19, which runs
  as a separate program. Tal copies a strong teacher's judgement. This is
  **supervised learning**. Who won the games is not used.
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

| Attempt | File | sha256 | Trained on | Settings and seed | Validation loss (network / hand-typed) | Test | Verdict |
|---|---|---|---|---|---|---|---|
| 1 | nets/tal-r1-a1.talnet | 4ea51de0d1c4f9ef76fc315e28a54b46328e01e2ca952d8e111ba7f455b940e0 | 6,921,668 positions from Tal's own games (34 batches), scored by Stockfish 19 at depth 6 or 8. Batches sf8-seed1014 and sf8-seed1015 were kept out of training to measure the loss | 20 passes, batch 4,096, learning rate 0.001 falling to 0.00001, seed 1. State after pass 20 of `training/r1-all-b4096/` | 0.00584 / 0.01516 | Played 24 December 2026 with `builds/tal-p2r1`, every game at 10+0.1. Trial, 20 games: clean (no crashes, illegal moves or losses on time). Sequential test against the hand-typed evaluation: PASS after 208 games. Confirmation, 400 games against the hand-typed evaluation: 90.2%, +387 Elo (95% interval +342 to +442). Outside check, 200 games against Stockfish 19 set to 2000: 90.5%, where v0.1.0 scored 69.5%. Bytes: program 569,840, network 197,420. Full account in `RESULTS.md` | **KEPT.** Training made Tal stronger. The first attempt of round 1, and so far the only one |
