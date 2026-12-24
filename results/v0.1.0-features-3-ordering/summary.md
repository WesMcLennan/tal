# v0.1.0-features-3-ordering

- **Tal-full** against **Tal-quiescence-hashtable**
- Time control: 5+0.05 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32`
- Engine 2 options: `option.Hash=32 option.UseQuiescence=true option.UseHashTable=true option.UseMoveOrdering=false`
- Openings: openings/8moves_v3.pgn, 30 picked with random seed 103, each played twice with colours swapped
- Games at once: 2
- Games played: 60 of 60

## Result for Tal-full

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 58 | 2 | 0 | 59 / 60 = 98.3% |

Elo difference: **+708** (95% interval +555 to beyond measuring), from 60 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 60 |

## Crashes, illegal moves and losses on time

None.

## fastchess's own final report (copied as printed)

```
Results of Tal-full vs Tal-quiescence-hashtable (5+0.05, 1t, 32MB, 8moves_v3.pgn):
Elo: 708.34 +/- nan, nElo: 1904.12 +/- 87.91
LOS: 100.00 %, DrawRatio: 0.00 %, PairsRatio: inf
Games: 60, Wins: 58, Losses: 0, Draws: 2, Points: 59.0 (98.33 %)
Ptnml(0-2): [0, 0, 0, 2, 28], WL/DD Ratio: nan
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Tal-quiescence-hashtable) | 147 |
| Bestmove does not match beginning of last PV (from Tal-full) | 13 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
