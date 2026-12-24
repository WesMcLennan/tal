# v0.1.0-vs-sf19-elo1600-fast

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
| 164 | 13 | 23 | 170.5 / 200 = 85.2% |

Elo difference: **+305** (95% interval +248 to +379), from 200 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 183 |
| loss on time | 17 |

## Crashes, illegal moves and losses on time

| Game | Round | What | Who | Referee's note |
|---|---|---|---|---|
| 56 | 29 | loss on time | Stockfish19-Elo1600 | Black loses on time (7ms overrun) |
| 89 | 45 | loss on time | Stockfish19-Elo1600 | White loses on time (8ms overrun) |
| 107 | 54 | loss on time | Stockfish19-Elo1600 | Black loses on time (118ms overrun) |
| 110 | 55 | loss on time | Stockfish19-Elo1600 | White loses on time (47ms overrun) |
| 113 | 56 | loss on time | Stockfish19-Elo1600 | White loses on time (105ms overrun) |
| 119 | 60 | loss on time | Stockfish19-Elo1600 | Black loses on time (87ms overrun) |
| 137 | 69 | loss on time | Stockfish19-Elo1600 | Black loses on time (50ms overrun) |
| 141 | 71 | loss on time | Stockfish19-Elo1600 | Black loses on time (109ms overrun) |
| 143 | 72 | loss on time | Stockfish19-Elo1600 | Black loses on time (71ms overrun) |
| 150 | 75 | loss on time | Stockfish19-Elo1600 | White loses on time (6ms overrun) |
| 151 | 76 | loss on time | Stockfish19-Elo1600 | Black loses on time (8ms overrun) |
| 156 | 78 | loss on time | Stockfish19-Elo1600 | White loses on time (5ms overrun) |
| 166 | 83 | loss on time | Stockfish19-Elo1600 | White loses on time (24ms overrun) |
| 168 | 84 | loss on time | Stockfish19-Elo1600 | White loses on time (9ms overrun) |
| 170 | 85 | loss on time | Stockfish19-Elo1600 | White loses on time (7ms overrun) |
| 178 | 89 | loss on time | Stockfish19-Elo1600 | Black loses on time (20ms overrun) |
| 181 | 91 | loss on time | Stockfish19-Elo1600 | Black loses on time (7ms overrun) |

Tal-0.1.0: 0 problem game(s).

Stockfish19-Elo1600: 17 problem game(s).

## fastchess's own final report (copied as printed)

```
Results of Tal-0.1.0 vs Stockfish19-Elo1600 (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: 304.76 +/- 67.78, nElo: 356.92 +/- 48.15
LOS: 100.00 %, DrawRatio: 17.00 %, PairsRatio: 26.67
Games: 200, Wins: 164, Losses: 23, Draws: 13, Points: 170.5 (85.25 %)
Ptnml(0-2): [3, 0, 17, 13, 67], WL/DD Ratio: inf
--------------------------------------------------

Player: Stockfish19-Elo1600
  Timeouts: 17
  Crashed: 0
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Stockfish19-Elo1600) | 3322 |
| Bestmove does not match beginning of last PV (from Tal-0.1.0) | 81 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
