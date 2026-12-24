# net-a1-confirm

- **Tal-net-a1** against **Tal-handtyped**
- Time control: 10+0.1 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32 option.EvalFile=nets/tal-r1-a1.talnet`
- Engine 2 options: `option.Hash=32`
- Openings: openings/8moves_v3.pgn, 200 picked with random seed 1003, each played twice with colours swapped
- Games at once: 2
- Games played: 400 of 400

## Result for Tal-net-a1

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 342 | 38 | 20 | 361 / 400 = 90.2% |

Elo difference: **+387** (95% interval +342 to +442), from 400 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 400 |

## Crashes, illegal moves and losses on time

None.

## fastchess's own final report (copied as printed)

```
Results of Tal-net-a1 vs Tal-handtyped (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: 386.58 +/- 51.73, nElo: 534.36 +/- 34.05
LOS: 100.00 %, DrawRatio: 9.50 %, PairsRatio: 44.25
Games: 400, Wins: 342, Losses: 20, Draws: 38, Points: 361.0 (90.25 %)
Ptnml(0-2): [0, 4, 19, 28, 149], WL/DD Ratio: 5.33
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Tal-handtyped) | 192 |
| Bestmove does not match beginning of last PV (from Tal-net-a1) | 122 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
