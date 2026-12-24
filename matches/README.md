# Match settings

One file per match. Each is saved to git **before** the match is played, and
`scripts/run-match.sh` refuses to run a settings file that is not committed.
That is what stops settings being adjusted after seeing how a match went.

## Rules that apply to every match

- Both engines get the same time control, one thread and 32 MB of hash
  memory.
- Openings come from `openings/8moves_v3.pgn`, picked at random with the
  seed in the settings file. Every opening is played twice with colours
  swapped.
- Two games run at once (this laptop has two fast processor cores).
- No adjudication: every game is played until checkmate or a draw under the
  rules. The referee does not stop games early.
- A crashed engine is restarted and loses that game. Crashes, illegal moves
  and losses on time are always reported.

## The plan for Tal v0.1.0 (fixed on 23 December 2026, before any game)

1. **Feature checks** (`features-*.conf`): the same Tal program with search
   techniques switched off, to measure what each technique is worth. 60 quick
   games each (5 seconds + 0.05 per move). These are small matches with wide
   error margins. They show direction, not precise size.
2. **Trial** (`trial-sf1320.conf`): 20 games against Stockfish 19 set to 1320,
   only to confirm a match runs cleanly.
3. **The ladder** (`ladder-sf*-fast.conf`): 200 games (100 openings) at
   10 seconds + 0.1 per move against Stockfish 19 set to 1320. If Tal scores
   more than 70%, the same 200 games against 1600, then 1800, then 2000,
   stopping at the first level where Tal scores 70% or less. All levels use
   the same seed, so the same 100 openings.

   Why: a lopsided match cannot measure a strength gap precisely. Stepping up
   finds the level where the two are close, which is where the measurement
   means something.
4. **Slow confirmation** (`slow-sf*.conf`): 60 games at 60 seconds + 0.6 per
   move against the last ladder level played. Stockfish's strength dial was
   tuned at slow time controls, so this checks whether the fast result holds.

`scripts/run-ladder.sh` carries out steps 3 and 4 by exactly these rules.

## The plan for Tal v0.2 search steps (fixed on 23 December 2026, before any game)

Five search techniques were written after v0.1.0. Each is behind a switch
and is **off** unless a match shows that it helps. `scripts/run-v02-steps.sh`
carries out this plan exactly.

0. **Self-check** (`v0.2-step0-selfcheck.conf`): the development build with
   every new switch off against frozen v0.1.0, 400 games. They should be
   equal. If the 95% interval does not include zero, or any game ends in a
   crash or illegal move, stop and fix the setup first.
1. Null-move pruning (`UseNullMove`)
2. Late-move reductions with principal variation search
   (`UseLateMoveReductions`). These two are one step, declared in advance,
   because the second does little without the first.
3. Reverse futility pruning (`UseReverseFutility`)
4. Aspiration windows (`UseAspiration`)
5. Static exchange evaluation (`UseSee`)

Rules for steps 1 to 5:

- **Same program on both sides.** One build plays itself: the new technique
  on against the new technique off. Techniques that passed earlier steps are
  on for both. So the technique under test is the only difference.
- **Sequential test (SPRT)**, settings
  `elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic`. After every pair of
  games (one opening, both colours) the referee asks whether the results
  look more like "no gain" or "a gain of 20 Elo", and stops when the
  evidence is strong either way. At most 4,000 games. `model=logistic` means
  the 20 is ordinary Elo, the same scale as everywhere else in this project.
- **Pass means pass.** Only a PASS, with no crash or illegal move by either
  side, switches a technique on. FAIL or running out of games leaves it off,
  and the result is recorded all the same. A loss on time counts as an
  ordinary loss for whoever ran out of time and is listed in the summary.
- The verdict is read from the referee's evidence score (LLR) against its
  limits by `scripts/summarize-match.py`, not from the referee's closing
  sentence, which can be wrong when the games run out.
- 8 seconds + 0.08 per move, a new opening seed for each step (301 to 305).
- If step 2 does not pass, stop: step 3 builds on it, and a failure there
  more likely means a bug than a bad idea.
- The numbers inside each technique (depths, margins) were chosen once from
  common practice and are in `search.rs`. They are not adjusted to make a
  test pass. At most one corrected retry per technique, and only for a real
  bug, with the first result kept on record.
- An SPRT says yes or no. Its Elo figure is not quoted as the size of the
  gain, because a test that stops when convinced tends to stop on a lucky
  run.

Afterwards, the passed techniques become the defaults of Tal v0.2.0, which
then replays the Stockfish ladder (same seed and openings as v0.1.0) to
confirm the gain against a different opponent. Two versions of one engine
share blind spots, so self-play alone can exaggerate.

The settings file for each step is written by the script just before its
match, because it depends on which earlier steps passed. It is committed
before the first game like every other.

## What each setting means

| Setting | Meaning |
|---|---|
| `MATCH_ID` | Name of the folder under `results/` |
| `ENGINE1_*`, `ENGINE2_*` | Name, program and UCI options for each engine. Results are reported from engine 1's side. |
| `TC` | Time control: seconds at the start + seconds added after each move |
| `ROUNDS` | Number of openings. Each is played twice, so games = 2 x rounds |
| `CONCURRENCY` | Games running at the same time |
| `SEED` | Fixes which openings are picked, so the choice can be repeated |
| `BOOK` | The opening file |
| `SPRT` | Optional. Turns the match into a sequential test; `ROUNDS` is then the most it may play |
