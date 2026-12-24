# v0.2-step2-lmr

- **Tal-dev-with-lmr** against **Tal-dev-without-lmr**
- Time control: 8+0.08 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32 option.UseNullMove=true option.UseLateMoveReductions=true option.UseReverseFutility=false option.UseAspiration=false option.UseSee=false`
- Engine 2 options: `option.Hash=32 option.UseNullMove=true option.UseLateMoveReductions=false option.UseReverseFutility=false option.UseAspiration=false option.UseSee=false`
- Openings: openings/8moves_v3.pgn, 2000 picked with random seed 302, each played twice with colours swapped
- Games at once: 2
- Games played: 120 of 4000

## Result for Tal-dev-with-lmr

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 67 | 33 | 20 | 83.5 / 120 = 69.6% |

Elo difference: **+144** (95% interval +91 to +204), from 120 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 120 |

## Crashes, illegal moves and losses on time

None.

## Sequential test (SPRT)

Settings: `elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic`, at most 4000 games.

**PASS**. Evidence score (LLR) 2.96; the test passes at 2.94 or more and fails at -2.94 or less.

The evidence score is updated after each pair of games (one opening, both colours). A pass means the games are much better explained by a real gain than by no gain. The Elo figure above is not the size of the gain: a test that stops as soon as it is convinced tends to stop on a lucky run, which makes the gap look too big.

## fastchess's own final report (copied as printed)

```
Results of Tal-dev-with-lmr vs Tal-dev-without-lmr (8+0.08, 1t, 32MB, 8moves_v3.pgn):
Elo: 143.76 +/- 56.05, nElo: 180.53 +/- 62.16
LOS: 100.00 %, DrawRatio: 25.00 %, PairsRatio: 4.62
Games: 120, Wins: 67, Losses: 20, Draws: 33, Points: 83.5 (69.58 %)
Ptnml(0-2): [1, 7, 15, 18, 19], WL/DD Ratio: 2.75
LLR: 2.96 (100.7%) (-2.94, 2.94) [0.00, 20.00]
--------------------------------------------------
SPRT ([0.00, 20.00]) completed - H1 was accepted
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Tal-dev-without-lmr) | 65 |
| Bestmove does not match beginning of last PV (from Tal-dev-with-lmr) | 18 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
