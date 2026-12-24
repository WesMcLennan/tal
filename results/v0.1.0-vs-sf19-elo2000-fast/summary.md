# v0.1.0-vs-sf19-elo2000-fast

- **Tal-0.1.0** against **Stockfish19-Elo2000**
- Time control: 10+0.1 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32`
- Engine 2 options: `option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=2000`
- Openings: openings/8moves_v3.pgn, 100 picked with random seed 20261224, each played twice with colours swapped
- Games at once: 2
- Games played: 200 of 200

## Result for Tal-0.1.0

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 135 | 8 | 57 | 139 / 200 = 69.5% |

Elo difference: **+143** (95% interval +94 to +198), from 200 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 200 |

## Crashes, illegal moves and losses on time

None.

## fastchess's own final report (copied as printed)

```
Results of Tal-0.1.0 vs Stockfish19-Elo2000 (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: 143.07 +/- 53.76, nElo: 144.79 +/- 48.15
LOS: 100.00 %, DrawRatio: 35.00 %, PairsRatio: 4.42
Games: 200, Wins: 135, Losses: 57, Draws: 8, Points: 139.0 (69.50 %)
Ptnml(0-2): [10, 2, 35, 6, 47], WL/DD Ratio: inf
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Stockfish19-Elo2000) | 4855 |
| Bestmove does not match beginning of last PV (from Tal-0.1.0) | 82 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
