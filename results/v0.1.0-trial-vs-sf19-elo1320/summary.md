# v0.1.0-trial-vs-sf19-elo1320

- **Tal-0.1.0** against **Stockfish19-Elo1320**
- Time control: 10+0.1 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32`
- Engine 2 options: `option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=1320`
- Openings: openings/8moves_v3.pgn, 10 picked with random seed 20261223, each played twice with colours swapped
- Games at once: 2
- Games played: 20 of 20

## Result for Tal-0.1.0

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 20 | 0 | 0 | 20 / 20 = 100.0% |

Elo difference: cannot be measured from this match, because one side won every game.

## How the games ended

| Ending | Games |
|---|---|
| normal | 19 |
| loss on time | 1 |

## Crashes, illegal moves and losses on time

| Game | Round | What | Who | Referee's note |
|---|---|---|---|---|
| 19 | 10 | loss on time | Stockfish19-Elo1320 | Black loses on time (41ms overrun) |

Tal-0.1.0: 0 problem game(s).

Stockfish19-Elo1320: 1 problem game(s).

## fastchess's own final report (copied as printed)

```
Results of Tal-0.1.0 vs Stockfish19-Elo1320 (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: inf +/- nan, nElo: inf +/- nan
LOS: 100.00 %, DrawRatio: 0.00 %, PairsRatio: inf
Games: 20, Wins: 20, Losses: 0, Draws: 0, Points: 20.0 (100.00 %)
Ptnml(0-2): [0, 0, 0, 0, 10], WL/DD Ratio: nan
--------------------------------------------------

Player: Stockfish19-Elo1320
  Timeouts: 1
  Crashed: 0
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Stockfish19-Elo1320) | 259 |
| Bestmove does not match beginning of last PV (from Tal-0.1.0) | 2 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
