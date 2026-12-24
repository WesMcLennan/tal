# net-a1-trial

- **Tal-net-a1** against **Tal-handtyped**
- Time control: 10+0.1 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32 option.EvalFile=nets/tal-r1-a1.talnet`
- Engine 2 options: `option.Hash=32`
- Openings: openings/8moves_v3.pgn, 10 picked with random seed 1001, each played twice with colours swapped
- Games at once: 2
- Games played: 20 of 20

## Result for Tal-net-a1

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 17 | 2 | 1 | 18 / 20 = 90.0% |

Elo difference: **+382** (95% interval +228 to beyond measuring), from 20 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 20 |

## Crashes, illegal moves and losses on time

None.

## fastchess's own final report (copied as printed)

```
Results of Tal-net-a1 vs Tal-handtyped (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: 381.70 +/- nan, nElo: 592.59 +/- 152.27
LOS: 100.00 %, DrawRatio: 10.00 %, PairsRatio: inf
Games: 20, Wins: 17, Losses: 1, Draws: 2, Points: 18.0 (90.00 %)
Ptnml(0-2): [0, 0, 1, 2, 7], WL/DD Ratio: inf
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Tal-net-a1) | 15 |
| Bestmove does not match beginning of last PV (from Tal-handtyped) | 9 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
