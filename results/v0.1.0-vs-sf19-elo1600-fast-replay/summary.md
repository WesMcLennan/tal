# v0.1.0-vs-sf19-elo1600-fast-replay

- **Tal-0.1.0** against **Stockfish19-Elo1600**
- Time control: 10+0.1 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32`
- Engine 2 options: `option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=1600`
- Openings: openings/8moves_v3.pgn, 100 picked with random seed 20261224, each played twice with colours swapped
- Games at once: 2
- Games played: 200 of 200

## Result for Tal-0.1.0

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 171 | 6 | 23 | 174 / 200 = 87.0% |

Elo difference: **+330** (95% interval +269 to +413), from 200 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 199 |
| loss on time | 1 |

## Crashes, illegal moves and losses on time

| Game | Round | What | Who | Referee's note |
|---|---|---|---|---|
| 170 | 86 | loss on time | Stockfish19-Elo1600 | Black loses on time (21ms overrun) |

Tal-0.1.0: 0 problem game(s).

Stockfish19-Elo1600: 1 problem game(s).

## fastchess's own final report (copied as printed)

```
Results of Tal-0.1.0 vs Stockfish19-Elo1600 (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: 330.23 +/- 71.08, nElo: 399.20 +/- 48.15
LOS: 100.00 %, DrawRatio: 20.00 %, PairsRatio: 39.00
Games: 200, Wins: 171, Losses: 23, Draws: 6, Points: 174.0 (87.00 %)
Ptnml(0-2): [1, 1, 20, 5, 73], WL/DD Ratio: inf
--------------------------------------------------

Player: Stockfish19-Elo1600
  Timeouts: 1
  Crashed: 0
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Stockfish19-Elo1600) | 3474 |
| Bestmove does not match beginning of last PV (from Tal-0.1.0) | 56 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
