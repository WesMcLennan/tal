# net-a1-vs-sf19-elo2000-fast

- **Tal-net-a1** against **Stockfish19-Elo2000**
- Time control: 10+0.1 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32 option.EvalFile=nets/tal-r1-a1.talnet`
- Engine 2 options: `option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=2000`
- Openings: openings/8moves_v3.pgn, 100 picked with random seed 20261224, each played twice with colours swapped
- Games at once: 2
- Games played: 200 of 200

## Result for Tal-net-a1

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 178 | 6 | 16 | 181 / 200 = 90.5% |

Elo difference: **+392** (95% interval +324 to +490), from 200 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 200 |

## Crashes, illegal moves and losses on time

None.

## fastchess's own final report (copied as printed)

```
Results of Tal-net-a1 vs Stockfish19-Elo2000 (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: 391.57 +/- 83.43, nElo: 499.21 +/- 48.15
LOS: 100.00 %, DrawRatio: 14.00 %, PairsRatio: 85.00
Games: 200, Wins: 178, Losses: 16, Draws: 6, Points: 181.0 (90.50 %)
Ptnml(0-2): [1, 0, 14, 6, 79], WL/DD Ratio: inf
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Stockfish19-Elo2000) | 3624 |
| Bestmove does not match beginning of last PV (from Tal-net-a1) | 35 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
