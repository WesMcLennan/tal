# net-a1-sprt

- **Tal-net-a1** against **Tal-handtyped**
- Time control: 10+0.1 for each side (base seconds + seconds added per move)
- Engine 1 options: `option.Hash=32 option.EvalFile=nets/tal-r1-a1.talnet`
- Engine 2 options: `option.Hash=32`
- Openings: openings/8moves_v3.pgn, 2000 picked with random seed 1002, each played twice with colours swapped
- Games at once: 2
- Games played: 208 of 4000
- The test stopped while 1 game(s) belonged to an opening pair whose other game was not finished. The referee counts whole pairs only, so those games are in games.pgn but are not counted here either.

## Result for Tal-net-a1

| Wins | Draws | Losses | Score |
|---|---|---|---|
| 182 | 15 | 11 | 189.5 / 208 = 91.1% |

Elo difference: **+404** (95% interval +341 to +495), from 208 games.

## How the games ended

| Ending | Games |
|---|---|
| normal | 208 |

## Crashes, illegal moves and losses on time

None.

## Sequential test (SPRT)

Settings: `elo0=0 elo1=10 alpha=0.05 beta=0.05 model=logistic`, at most 4000 games.

**PASS**. Evidence score (LLR) 2.95; the test passes at 2.94 or more and fails at -2.94 or less.

The evidence score is updated after each pair of games (one opening, both colours). A pass means the games are much better explained by a real gain than by no gain. The Elo figure above is not the size of the gain: a test that stops as soon as it is convinced tends to stop on a lucky run, which makes the gap look too big.

## fastchess's own final report (copied as printed)

```
Results of Tal-net-a1 vs Tal-handtyped (10+0.1, 1t, 32MB, 8moves_v3.pgn):
Elo: 404.17 +/- 71.28, nElo: 608.46 +/- 47.22
LOS: 100.00 %, DrawRatio: 10.58 %, PairsRatio: inf
Games: 208, Wins: 182, Losses: 11, Draws: 15, Points: 189.5 (91.11 %)
Ptnml(0-2): [0, 0, 11, 15, 78], WL/DD Ratio: inf
LLR: 2.95 (100.2%) (-2.94, 2.94) [0.00, 10.00]
--------------------------------------------------
SPRT ([0.00, 10.00]) completed - H1 was accepted
```

Cross-check: the count from the saved games matches the referee's count.

## Referee warnings

| Warning | Times |
|---|---|
| Bestmove does not match beginning of last PV (from Tal-handtyped) | 85 |
| Bestmove does not match beginning of last PV (from Tal-net-a1) | 51 |

"Bestmove does not match beginning of last PV" is harmless: the engine played a different move from the last line it printed. Weakened Stockfish does this on purpose. Tal does it when its time runs out part-way through a deeper search that had already found a better move.
