# v0.1.0-features-1-quiescence

- **Tal-quiescence** against **Tal-bare**
- Time control: 5+0.05 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32 option.UseQuiescence=true option.UseHashTable=false option.UseMoveOrdering=false`
- Engine 2 options: `option.Hash=32 option.UseQuiescence=false option.UseHashTable=false option.UseMoveOrdering=false`
- Openings: openings/8moves_v3.pgn, 30 picked with random seed 101, each played twice with colours swapped
- Games at once: 2
- Games played: 60 of 60

## Result for Tal-quiescence

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 42 | 5 | 13 | 44.5 / 60 = 74.2% |

Elo difference: **+183** (95% interval +98 to +296), from 60 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 60 |

## Crashes, illegal moves and losses on time

None.

## fastchess's own final report (copied as printed)

```
Results of Tal-quiescence vs Tal-bare (5+0.05, 1t, 32MB, 8moves_v3.pgn):
Elo: 183.21 +/- 109.54, nElo: 185.89 +/- 87.91
LOS: 100.00 %, DrawRatio: 23.33 %, PairsRatio: 4.75
Games: 60, Wins: 42, Losses: 13, Draws: 5, Points: 44.5 (74.17 %)
Ptnml(0-2): [2, 2, 7, 3, 16], WL/DD Ratio: inf
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Tal-bare) | 269 |
| Bestmove does not match beginning of last PV (from Tal-quiescence) | 154 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
