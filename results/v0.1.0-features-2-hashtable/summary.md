# v0.1.0-features-2-hashtable

- **Tal-quiescence-hashtable** against **Tal-quiescence**
- Time control: 5+0.05 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32 option.UseQuiescence=true option.UseHashTable=true option.UseMoveOrdering=false`
- Engine 2 options: `option.Hash=32 option.UseQuiescence=true option.UseHashTable=false option.UseMoveOrdering=false`
- Openings: openings/8moves_v3.pgn, 30 picked with random seed 102, each played twice with colours swapped
- Games at once: 2
- Games played: 60 of 60

## Result for Tal-quiescence-hashtable

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 28 | 6 | 26 | 31 / 60 = 51.7% |

Elo difference: **+12** (95% interval -73 to +97), from 60 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 60 |

## Crashes, illegal moves and losses on time

None.

## fastchess's own final report (copied as printed)

```
Results of Tal-quiescence-hashtable vs Tal-quiescence (5+0.05, 1t, 32MB, 8moves_v3.pgn):
Elo: 11.59 +/- 74.65, nElo: 13.86 +/- 87.91
LOS: 62.14 %, DrawRatio: 50.00 %, PairsRatio: 1.14
Games: 60, Wins: 28, Losses: 26, Draws: 6, Points: 31.0 (51.67 %)
Ptnml(0-2): [4, 3, 15, 3, 5], WL/DD Ratio: inf
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Tal-quiescence) | 176 |
| Bestmove does not match beginning of last PV (from Tal-quiescence-hashtable) | 160 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
