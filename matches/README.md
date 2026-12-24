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
