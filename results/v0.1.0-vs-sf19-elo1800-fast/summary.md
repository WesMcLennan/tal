# v0.1.0-vs-sf19-elo1800-fast

- **Tal-0.1.0** against **Stockfish19-Elo1800**
- Time control: 10+0.1 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32`
- Engine 2 options: `option.Hash=32 option.Threads=1 option.UCI_LimitStrength=true option.UCI_Elo=1800`
- Openings: openings/8moves_v3.pgn, 100 picked with random seed 20261224, each played twice with colours swapped
- Games at once: 2
- Games played: 200 of 200
- The match was interrupted and restarted. 1 game(s) had been played from an opening pair that was not finished; the referee replayed those pairs and counted only the replay. The earlier attempts are still in games.pgn but are not counted here.

## Result for Tal-0.1.0

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 145 | 12 | 43 | 151 / 200 = 75.5% |

Elo difference: **+196** (95% interval +145 to +254), from 200 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 200 |

## Crashes, illegal moves and losses on time

None.

## fastchess's own final report (copied as printed)

```
Results of Tal-0.1.0 vs Stockfish19-Elo1800 (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: 195.51 +/- 56.87, nElo: 206.01 +/- 48.15
LOS: 100.00 %, DrawRatio: 28.00 %, PairsRatio: 7.00
Games: 200, Wins: 145, Losses: 43, Draws: 12, Points: 151.0 (75.50 %)
Ptnml(0-2): [6, 3, 28, 9, 54], WL/DD Ratio: inf
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Stockfish19-Elo1800) | 4092 |
| Bestmove does not match beginning of last PV (from Tal-0.1.0) | 64 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
