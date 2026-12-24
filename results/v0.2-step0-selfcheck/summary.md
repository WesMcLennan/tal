# v0.2-step0-selfcheck

- **Tal-dev-all-off** against **Tal-0.1.0**
- Time control: 8+0.08 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32 option.UseNullMove=false option.UseLateMoveReductions=false option.UseReverseFutility=false option.UseAspiration=false option.UseSee=false`
- Engine 2 options: `option.Hash=32`
- Openings: openings/8moves_v3.pgn, 200 picked with random seed 300, each played twice with colours swapped
- Games at once: 2
- Games played: 400 of 400

## Result for Tal-dev-all-off

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 137 | 131 | 132 | 202.5 / 400 = 50.6% |

Elo difference: **+4** (95% interval -24 to +32), from 400 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 400 |

## Crashes, illegal moves and losses on time

None.

## fastchess's own final report (copied as printed)

```
Results of Tal-dev-all-off vs Tal-0.1.0 (8+0.08, 1t, 32MB, 8moves_v3.pgn):
Elo: 4.34 +/- 16.77, nElo: 8.82 +/- 34.05
LOS: 69.43 %, DrawRatio: 71.00 %, PairsRatio: 1.07
Games: 400, Wins: 137, Losses: 132, Draws: 131, Points: 202.5 (50.62 %)
Ptnml(0-2): [5, 23, 142, 22, 8], WL/DD Ratio: 2.30
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Tal-dev-all-off) | 214 |
| Bestmove does not match beginning of last PV (from Tal-0.1.0) | 209 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
