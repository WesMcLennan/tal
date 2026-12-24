# v0.1.0-vs-sf19-elo1320-fast

- **Tal-0.1.0** against **Stockfish19-Elo1320**
- Time control: 10+0.1 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32`
- Engine 2 options: `option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=1320`
- Openings: openings/8moves_v3.pgn, 100 picked with random seed 20261224, each played twice with colours swapped
- Games at once: 2
- Games played: 200 of 200

## Result for Tal-0.1.0

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 198 | 0 | 2 | 198 / 200 = 99.0% |

Elo difference: **+798** (95% interval +645 to beyond measuring), from 200 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 198 |
| loss on time | 2 |

## Crashes, illegal moves and losses on time

| Game | Round | What | Who | Referee's note |
|---|---|---|---|---|
| 43 | 22 | loss on time | Stockfish19-Elo1320 | Black loses on time (5ms overrun) |
| 171 | 86 | loss on time | Stockfish19-Elo1320 | Black loses on time (13ms overrun) |

Tal-0.1.0: 0 problem game(s).

Stockfish19-Elo1320: 2 problem game(s).

## fastchess's own final report (copied as printed)

```
Results of Tal-0.1.0 vs Stockfish19-Elo1320 (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: 798.25 +/- nan, nElo: 1719.72 +/- 48.15
LOS: 100.00 %, DrawRatio: 2.00 %, PairsRatio: inf
Games: 200, Wins: 198, Losses: 2, Draws: 0, Points: 198.0 (99.00 %)
Ptnml(0-2): [0, 0, 2, 0, 98], WL/DD Ratio: inf
--------------------------------------------------

Player: Stockfish19-Elo1320
  Timeouts: 2
  Crashed: 0
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Stockfish19-Elo1320) | 2460 |
| Bestmove does not match beginning of last PV (from Tal-0.1.0) | 21 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
