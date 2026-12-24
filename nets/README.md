# Networks

Every neural network that has played a recorded game is listed here: what it
was trained on, with which settings and seed, and what happened when it was
tested. **Failures stay on the list.** A list of only the successes would be
a lie about how many tries it took.

Nothing here yet. No network has been trained.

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

- Positions scored by Stockfish. Tal copies a strong teacher's judgement.
  This is **supervised learning**.
- The test openings (`openings/8moves_v3.pgn`) are never training data. Every
  position that occurs in them is on a block-list, and the data tools skip
  those positions. Honest limit: they are ordinary openings, so the training
  data still contains positions that arise after them.
- Test opponents are never training opponents.

## Attempts

| Attempt | File | sha256 | Trained on | Settings and seed | Validation loss (network / hand-typed) | Test | Verdict |
|---|---|---|---|---|---|---|---|
