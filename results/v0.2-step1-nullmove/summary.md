# v0.2-step1-nullmove

- **Tal-dev-with-nullmove** against **Tal-dev-without-nullmove**
- Time control: 8+0.08 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32 option.UseNullMove=true option.UseLateMoveReductions=false option.UseReverseFutility=false option.UseAspiration=false option.UseSee=false`
- Engine 2 options: `option.Hash=32 option.UseNullMove=false option.UseLateMoveReductions=false option.UseReverseFutility=false option.UseAspiration=false option.UseSee=false`
- Openings: openings/8moves_v3.pgn, 2000 picked with random seed 301, each played twice with colours swapped
- Games at once: 2
- Games played: 144 of 4000

## Result for Tal-dev-with-nullmove

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 75 | 40 | 29 | 95 / 144 = 66.0% |

Elo difference: **+115** (95% interval +67 to +168), from 144 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 144 |

## Crashes, illegal moves and losses on time

None.

## Sequential test (SPRT)

Settings: `elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic`, at most 4000 games.

**PASS**. Evidence score (LLR) 2.95; the test passes at 2.94 or more and fails at -2.94 or less.

The evidence score is updated after each pair of games (one opening, both colours). A pass means the games are much better explained by a real gain than by no gain. The Elo figure above is not the size of the gain: a test that stops as soon as it is convinced tends to stop on a lucky run, which makes the gap look too big.

## fastchess's own final report (copied as printed)

```
Results of Tal-dev-with-nullmove vs Tal-dev-without-nullmove (8+0.08, 1t, 32MB, 8moves_v3.pgn):
Elo: 115.01 +/- 50.02, nElo: 141.48 +/- 56.75
LOS: 100.00 %, DrawRatio: 31.94 %, PairsRatio: 3.90
Games: 144, Wins: 75, Losses: 29, Draws: 40, Points: 95.0 (65.97 %)
Ptnml(0-2): [3, 7, 23, 19, 20], WL/DD Ratio: 2.29
LLR: 2.95 (100.2%) (-2.94, 2.94) [0.00, 20.00]
--------------------------------------------------
SPRT ([0.00, 20.00]) completed - H1 was accepted
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Tal-dev-without-nullmove) | 60 |
| Bestmove does not match beginning of last PV (from Tal-dev-with-nullmove) | 43 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
