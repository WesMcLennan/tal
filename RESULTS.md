# Results

Every recorded match Tal has played, including the bad ones. (A few
throwaway games played while building the match scripts were not kept.)

## How to read this

- **Score** is from Tal's side: wins count 1, draws ½, losses 0.
- **Elo difference** is the score turned into a strength gap. Positive means
  the first engine named was stronger in that match.
- **95% interval** is the error margin: if the same match were replayed many
  times and an interval worked out each time, about 19 in 20 of those
  intervals would contain the true gap. This is only rough when one side
  wins almost every game: near 100% the simple method used here gives a
  lower end that is too confident. Where that applies, a note says so.
- Stockfish's `UCI_Elo` setting is **not** a human rating, and it was tuned
  at a slower time control than the fast one used here. "Beat Stockfish set
  to 1320" does not mean "Tal is rated above 1320".
- Game moves are not exactly repeatable: both engines stop thinking based on
  the clock, and weakened Stockfish adds deliberate randomness. The settings,
  versions and opening order are repeatable.

Settings for every match are in `matches/`, saved to git before the match was
played. Every game is in `results/<match>/games.pgn`.

## Sizes of what played

Strength per byte has been a goal of the project since 24 December 2026, so
size is reported with strength. Bytes of each file as it played, read from
the files on 24 December 2026:

| What | File | Bytes |
|---|---|---|
| Tal v0.1.0: the ladder, hand-typed evaluation, no network | `builds/tal-v0.1.0` | 495,088 |
| Development build for the v0.2 search steps | `builds/tal-v0.2-dev` | 513,824 |
| Build for the first network (plays with or without one) | `builds/tal-p2r1` | 569,840 |
| Network of attempt 1 | `nets/tal-r1-a1.talnet` | 197,420 |
| For scale: the opponent, Stockfish 19 as installed on this laptop | `stockfish` | 99,771,448 |

- A side that plays with the network needs both files: 569,840 + 197,420 =
  767,260 bytes.
- 100,912 of the 569,840 bytes of `builds/tal-p2r1` are a table of names
  that is only used for finding faults (measured by removing it from a
  copy). Most of the rest is not chess: 70% to 75% of the program's code is
  the Rust language's own library code (counted in two ways, see
  `docs/research/small-engines.md` and `docs/size-trials.md`).
- Load: in every match so far each engine used one processor thread and
  32 MB for its hash table. The time control is given with each match.
- Size says nothing by itself. Stockfish is far bigger and far stronger.

## Matches

Played on 23 and 24 December 2026 on an Apple A18 Pro laptop, two games at a
time, with fastchess 1.8.3 as referee. Times are "seconds + seconds added per
move" for each side. W / D / L is wins, draws and losses for the first engine.
Each row's numbers are copied by script from `results/<match>/summary.json`.

### Tal v0.1.0: do the parts of the search earn their place?

Tal v0.1.0 against itself with parts switched off. Each row adds one part to
the row before. These are **code changes**, not training.

| Match | First engine | Second engine | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|---|
| `v0.1.0-features-1-quiescence` | Tal-quiescence | Tal-bare | 5+0.05 | 60 | 42 / 5 / 13 | 74.2% | +183 (95% interval +98 to +296) |
| `v0.1.0-features-2-hashtable` | Tal-quiescence-hashtable | Tal-quiescence | 5+0.05 | 60 | 28 / 6 / 26 | 51.7% | +12 (95% interval -73 to +97) |
| `v0.1.0-features-3-ordering` | Tal-full | Tal-quiescence-hashtable | 5+0.05 | 60 | 58 / 2 / 0 | 98.3% | +708 (95% interval +555 to beyond measuring) |

What this does and does not show:

- Quiescence search and move ordering each made a large, clear difference.
- The hash table's result is **not a clear difference**. Its interval runs
  from well below zero to well above, so 60 games cannot say whether it
  helps at this speed. It stays in v0.1.0 because it was part of the
  design agreed beforehand, not because this match proved anything.
- For move ordering the first engine scored so close to 100% that only a
  lower limit on the gap can be measured, and even that is shaky: a more
  cautious method (a Wilson interval) puts the lower end near +400, not
  +555. "Large and clear" is supported. The exact size is not.
- **Disturbance during the hash-table match:** at about 01:41 another
  program (a short calculation started by a helper chat) ran for under a
  minute on the same laptop. Matches are meant to have the processor to
  themselves. The match is reported as played, with this note, and was not
  rerun.
- **The first match did not run at a steady speed** (note added on 24
  December 2026). In its last 20 games (01:36 to 01:38) Tal-quiescence
  searched 3.74 million positions a second and Tal-bare 9.03 million. That is
  24% and 16% below the median (the middle value) of their three blocks of 20
  games. The cause was not recorded. For Tal-bare the laptop is the likelier
  one, because its speed hardly depends on the position: 10.29 to 10.36
  million over the whole match, whether many or few pieces were on the board.
  Tal-quiescence is much slower while many pieces are on the board (3.35
  million with 25 or more, 9.04 million with 8 or fewer), so for it the
  positions can be part of the cause. (Speeds by the number of pieces:
  `scripts/compare-matches.py`.) Tal-quiescence scored 72.5% in those 20 games
  and 75.0% in the 40 before them. The match is reported as played.
- Sixty games is a small sample. The intervals are wide on purpose.

### Tal v0.1.0 against Stockfish 19: 20-game trial

A safety check before the 200-game match, not a strength measurement.
Stockfish ran with `UCI_LimitStrength` on and `UCI_Elo` 1320, its lowest
setting.

| Match | First engine | Second engine | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|---|
| `v0.1.0-trial-vs-sf19-elo1320` | Tal-0.1.0 | Stockfish19-Elo1320 | 10+0.1 | 20 | 20 / 0 / 0 | 100.0% | cannot be measured (one side won every game) |

- Tal: no crashes, no illegal moves, no losses on time.
- Stockfish lost one game on time (game 19, 41 milliseconds over). That game
  counts as a Tal win in the table. The other 19 ended normally.
- Twenty wins out of twenty says Tal is clearly stronger than this setting
  at this speed. It cannot say by how much.

### Tal v0.1.0 against Stockfish 19: the ladder

The Phase 1 measurement. Rules fixed before the first game (see
`matches/README.md`): 200 games at each level; move up a level only if Tal
scores over 70%; stop at the first level where it does not. Stockfish runs
with `UCI_LimitStrength` on, one thread, 32 MB hash. Elo difference is Tal
relative to that Stockfish setting at this time control, nothing more.

| Match | Opponent | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|
| `v0.1.0-vs-sf19-elo1320-fast` | Stockfish 19, `UCI_Elo` 1320 | 10+0.1 | 200 | 198 / 0 / 2 | 99.0% | +798 (95% interval +645 to beyond measuring) |

Level 1320:

- Tal: no crashes, no illegal moves, no losses on time. Its two losses were
  checkmates.
- Stockfish lost two games on time (5 and 13 milliseconds over). Both count
  as Tal wins in the table.
- **This match did not run at a steady speed either** (note added on 24
  December 2026; further down it was called "undisturbed", which the speeds
  do not support). In the first 20 games Tal searched 16% and Stockfish 15%
  fewer positions a second than in the median block of 20 games. In the last
  20 games it was 8% and 13%. The laptop is the likelier cause, because Tal
  v0.1.0 is about equally fast whatever is on the board (the last table of
  this section shows it), but none was recorded. Tal won all 40 of those
  games. In the 160 games between them it scored 98.8%, and in all 200 it
  scored 99.0%.
- At 99% the gap is too large for this match to measure well: the interval
  has a lower end but no upper end, and a more cautious method (a Wilson
  interval) puts the lower end near +570, not +645. All it shows is that Tal 0.1.0 is far
  stronger than this setting at this speed. Over 70%, so the ladder moves to
  1600.

Level 1600, first run: **disturbed, does not count for the ladder.**

| Match | Opponent | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|
| `v0.1.0-vs-sf19-elo1600-fast` (disturbed) | Stockfish 19, `UCI_Elo` 1600 | 10+0.1 | 200 | 164 / 13 / 23 | 85.2% | +305 (95% interval +248 to +379) |

What went wrong, plainly: from about game 81 on, helper programs that we
started ourselves (AI agents reading code and searching the web) were running
on the same laptop. They took processor time from both engines.

| Part of the match | Tal's search speed | W / D / L | Score | Stockfish losses on time |
|---|---|---|---|---|
| Games 1 to 80 (laptop quiet) | 5.5 million positions a second | 67 / 6 / 7 | 87.5% | 1 |
| Games 81 to 200 (helpers running) | 3.3 million positions a second | 97 / 7 / 16 | 83.8% | 16 |

- 17 of Tal's 164 wins were Stockfish running out of time, 16 of
  them in the disturbed part. Tal itself had no losses on time, crashes or
  illegal moves.
- Counting only the 183 games that ended normally: 147 / 13 / 23, 83.9%.
- A match played at about 60% of normal speed, with one side forfeiting on
  time, is not the match that was agreed. So this run is kept here as a record of what
  happened, and level 1600 is replayed with identical settings
  (`matches/ladder-sf1600-fast-replay.conf`) on an otherwise idle laptop. The
  replay is the result that counts, whichever way it comes out.
- The first games of the 1800 match (4 that count, and a fifth that does not,
  because the pause cut its pair in two) were also played while helpers were
  running, before the ladder was paused at 03:10. The full account is given
  with that match's result below. (Corrected on 24 December 2026: this said
  that the fifth game itself was cut off.)
- The 20-game trial and the second and third feature checks were also played
  while helper chats were working on the laptop (see the note above about
  the hash-table match). Tal's speed in the trial was 12.7% lower than in
  the 200-game match at 1320 (4.96 against 5.68 million positions a second).
  Those results stand as recorded, with this caution attached. (Corrected on
  24 December 2026: this said "about 15%" and called the 1320 match
  undisturbed.)

Level 1600, replay: **this is the result that counts for the ladder.**

| Match | Opponent | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|
| `v0.1.0-vs-sf19-elo1600-fast-replay` | Stockfish 19, `UCI_Elo` 1600 | 10+0.1 | 200 | 171 / 6 / 23 | 87.0% | +330 (95% interval +269 to +413) |

- Same engines, options, time control, seed and openings as the disturbed
  run. Played 24 December 2026, 03:21 to 04:01.
- Tal had 0 losses on time, crashes or illegal moves. Stockfish lost 1 game
  on time (Black loses on time (21ms overrun)), against 17 in the disturbed run.
- Score above 70%, so by the rule fixed in advance the ladder goes on to 1800.
- **Not perfectly quiet either, stated plainly.** No helper agents ran. But
  the main chat kept working (reading and writing files), the Claude app was
  restarted once, and other programs were in use for a few minutes. Tal's search speed, worked out from the saved games in
  blocks of 20, ranged from 4.4 to 6.3 million positions a second
  (average 5.1; the disturbed half of the first run was at 3.3). The
  slowest blocks were while the main chat was busiest, the fastest came
  right after the app restart. What this did to the score was not measured.
  (Corrected on 24 December 2026: a figure in Elo stood here. It was a
  guess.) The remaining ladder matches are played overnight with nothing else
  going on.
- The two runs agree: 87.0% here, 87.5% in the quiet first 80 games of
  the first run, 85.2% for the first run as a whole.

Level 1800: **counts for the ladder. Its first 10 games were played the
evening before, 4 of them on a busy laptop.**

| Match | Opponent | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|
| `v0.1.0-vs-sf19-elo1800-fast` | Stockfish 19, `UCI_Elo` 1800 | 10+0.1 | 200 | 145 / 12 / 43 | 75.5% | +196 (95% interval +145 to +254) |

- Tal scored 75.5% against Stockfish 19 set to 1800 at time control 10+0.1.
  This measures v0.1.0 as it was built. No code change and no training is
  being tested here.
- No crashes, illegal moves or losses on time by either engine. Our count of
  the saved games agrees with the referee's own count.
- Score above 70%, so by the rule fixed in advance the ladder goes on to 2000.
- **Played in three sittings, stated plainly.** The ladder was paused twice:
  at 03:10 to replay level 1600, and from 04:03 to 11:31 so that helper
  programs could build Phase 2 (helpers and matches must not share the
  laptop). Each time the referee carried on from its saved state, with the
  same seed and the same openings. The first pause cut a pair in two: one of
  its games was finished (Tal won it), the other was not. The referee's rule
  is to play such a pair again as a whole, and Tal won both games. The first
  version of the finished game is still in `games.pgn` and does not count.
  (Corrected on 24 December 2026: this said that the pause had cut off that
  game. It had been played to checkmate.)

  | Games | Played | W / D / L | Score | Tal's speed | Stockfish's speed |
  |---|---|---|---|---|---|
  | 1 to 4 | 24 Dec 03:09 to 03:10 | 2 / 1 / 1 | 62.5% | 4.83 | 0.275 |
  | 5 to 10 | 24 Dec 04:01 to 04:03 | 3 / 0 / 3 | 50.0% | 6.00 | 0.401 |
  | 11 to 200 | 24 Dec 11:31 to 12:11 | 140 / 11 / 39 | 76.6% | 6.70 | 0.442 |
  | All 200 |  | 145 / 12 / 43 | 75.5% | 6.64 | 0.437 |

  Speed is millions of positions searched per second, worked out from the
  saved games by `scripts/match-parts.py`. Games 1 to 4 were played while
  helpers were still running, and the table shows it: both engines were
  clearly slower than overnight.
- Without the first 10 games the score would be 76.6%. With them it is 75.5%.
  Both are above 70%, so the pauses did not decide the step to 2000. The
  result that counts is the one for all 200 games: nobody gets to pick the
  part that looks better.
- Speed check in blocks of 20 games (`scripts/report-match.py`): none of
  Tal's ten blocks was more than 10% away from its median. Five of
  Stockfish's ten were, in both directions (from 11.7% slower to 25.4%
  faster), while Tal's speed did not move with them. The first block holds
  the ten evening games; it is Tal's slowest block and one of Stockfish's two
  slowest. For the rest, our reading, which is not a measurement: both
  engines play the same games on the same laptop at the same time, so a busy
  laptop would slow both. Weakened Stockfish searches very little, and much
  faster when few pieces are left, so its swings most likely come from the
  positions.
- `python3 -I scripts/report-match.py v0.1.0-vs-sf19-elo1800-fast` prints the
  full account: programs, fingerprints, settings and every block's speed.

Level 2000: **the ladder stops here.**

| Match | Opponent | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|
| `v0.1.0-vs-sf19-elo2000-fast` | Stockfish 19, `UCI_Elo` 2000 | 10+0.1 | 200 | 135 / 8 / 57 | 69.5% | +143 (95% interval +94 to +198) |

- Tal scored 69.5% against Stockfish 19 set to 2000 at time control 10+0.1.
  This measures v0.1.0 as it was built. No code change and no training is
  being tested here.
- **69.5% is not above 70%, so the ladder stops at 2000.** 2000 was also the
  top rung planned, so it would have ended here either way. It was a near
  miss, and the error margin of 200 games is wide enough that the same Tal
  could have landed on the other side. The rule was fixed before the first
  game so that a near miss is not argued away: the stop stands.
- No crashes, illegal moves or losses on time by either engine. Our count of
  the saved games agrees with the referee's own count.
- Played in one sitting, 24 December 2026, 12:11 to 12:57, with no helpers
  and no other match. The main chat looked in from 12:12 to 12:18 to write up
  level 1800 (short commands and one commit). Tal's speed in blocks of 20
  games (`scripts/report-match.py`): none of the ten blocks was more than 10%
  away from the median of 6.67 million positions a second, and the two
  blocks during the look-in ran at 6.77 and 6.67. Three of Stockfish's ten
  blocks were more than 10% off (12.3% and 10.7% slower, 22.6% faster) while
  Tal's were not. We read that as at level 1800: most likely the positions,
  not the laptop. That reading is not a measurement.
- Still to come by the rule: one slow confirmation match at this level (60
  games at 60+0.6, `matches/slow-sf2000.conf`).

What the ladder says, and what it does not:

- At 10+0.1 on this laptop, Tal v0.1.0 scored 99.0%, 87.0%, 75.5% and 69.5%
  against Stockfish 19 set to 1320, 1600, 1800 and 2000. Each match was
  clearly won by Tal: the lower end of every 95% interval is far above zero.
- It does **not** give Tal a rating. The dial is not a ruler at this speed:
  the gap measured from 1600 (+330) and the gap measured from 2000 (+143) do
  not point at the same place on it. Stockfish's dial was tuned at a slower
  time control, and none of this is a human rating.
- Where Tal would score 50% was not measured. The ladder's top rung was 2000.
- **The four levels were not played under the same conditions.** The saved
  games show it. Speed is millions of positions searched per second, over all
  200 games of a match (`scripts/compare-matches.py`, which works out the
  percentages from the speeds before they are rounded):

  | Level | Played | Tal's speed | Against the match at 2000 | Stockfish's speed |
  |---|---|---|---|---|
  | 1320 | 24 Dec 01:56 to 02:29 | 5.68 | 15.0% slower | 0.279 |
  | 1600, the replay | 24 Dec 03:21 to 04:01 | 5.06 | 24.3% slower | 0.287 |
  | 1800 | 10 games on 24 Dec 03:09 to 04:03, 190 on 24 Dec 11:31 to 12:11 | 6.64 | 0.7% slower | 0.437 |
  | 2000 | 24 Dec 12:11 to 12:57 | 6.68 | | 0.455 |

  Tal v0.1.0 is the same program in all four matches, and it is about equally
  fast whatever is on the board. So its column is the best sign we have of how
  free the laptop was: less in the first two matches than later. If that reading is
  right, both engines in effect had less thinking time in those two
  matches. Stockfish's column says little about the laptop, because Stockfish
  is several times as fast when few pieces are left. What the difference did
  to the scores was not measured. It is one more reason not to read the four
  gaps as points on one ruler.

  This is what "about equally fast" and "several times as fast" rest on: the
  same speeds by the number of pieces on the board, kings and pawns included
  (same script; table added on 24 December 2026).

  | Level | Engine | 25 or more | 17 to 24 | 9 to 16 | 8 or fewer | Fastest against slowest |
  |---|---|---|---|---|---|---|
  | 1320 | Tal | 5.63 | 5.65 | 6.20 | 5.77 | 1.10 times |
  | 1320 | Stockfish | 0.266 | 0.287 | 0.492 | 0.724 | 2.72 times |
  | 1600, the replay | Tal | 5.19 | 4.87 | 5.15 | 4.86 | 1.07 times |
  | 1600, the replay | Stockfish | 0.254 | 0.278 | 0.465 | 0.871 | 3.43 times |
  | 1800 | Tal | 6.83 | 6.43 | 6.57 | 6.69 | 1.06 times |
  | 1800 | Stockfish | 0.343 | 0.384 | 0.601 | 1.94 | 5.67 times |
  | 2000 | Tal | 6.86 | 6.60 | 6.40 | 6.87 | 1.07 times |
  | 2000 | Stockfish | 0.343 | 0.382 | 0.647 | 1.58 | 4.59 times |

### Tal v0.2 development: five search techniques, one at a time

Rules fixed before any game (`matches/README.md`, "The plan for Tal v0.2
search steps"). Each technique is behind a switch and stays off unless its
own test says PASS. These are **code changes**, not training. Games at
8 seconds + 0.08 per move.

Step 0, the self-check: **passed, the tests may start.**

| Match | First engine | Second engine | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|---|
| `v0.2-step0-selfcheck` | Tal-dev-all-off | Tal-0.1.0 | 8+0.08 | 400 | 137 / 131 / 132 | 50.6% | +4 (95% interval -24 to +32) |

- What it checks: the development build with every new switch off should
  play like frozen v0.1.0. If it did not, every later test would measure
  something else as well.
- The rule was: stop if the 95% interval does not include zero, or if any
  game ends in a crash or an illegal move. The interval includes zero. No
  game ended in a crash, an illegal move or a loss on time. Our count of the
  saved games agrees with the referee's own count.
- Honest limit: "equal within -24 to +32 Elo" is all that 400 games can
  show. It does not prove that the two programs play the same moves.
- Played 24 December 2026, 12:57 to 14:12, in one sitting, with no helpers
  and no other match. The main chat looked in from 12:58 to 13:01 to write up
  ladder level 2000 (short commands and one commit). Speed check in blocks of
  20 games (`scripts/report-match.py`): no block of either program was more
  than 10% away from its median. Over all 400 games the development build
  searched 6.97 million positions a second and v0.1.0 7.00 million.

Step 1, null-move pruning (`UseNullMove`): **PASS. Switched on for the later
steps.**

| Match | First engine | Second engine | Time | Games | W / D / L | Score | Sequential test |
|---|---|---|---|---|---|---|---|
| `v0.2-step1-nullmove` | Tal-dev-with-nullmove | Tal-dev-without-nullmove | 8+0.08 | 144 | 75 / 40 / 29 | 66.0% | PASS: evidence score (LLR) 2.95, a pass needs 2.94 |

- What was tested: null-move pruning. Before searching a position properly,
  the engine lets the side to move "pass" and looks a little less deep. If
  the position is still good enough after giving the opponent a free move,
  that line is dropped. It saves a great deal of time, at the risk of
  misjudging the rare positions where every move makes things worse. This is
  a **code change**, not training.
- One program played itself, switch on against switch off. Nothing else
  differed.
- The test stopped after 144 of at most 4,000 games because the evidence was
  strong enough. In plain words: these games fit "a gain of 20 Elo" much
  better than "no gain at all". A change that brings no gain would still pass
  a test like this about 5 times in 100.
- **The size of the gain is not claimed.** A test that stops as soon as it is
  convinced tends to stop on a lucky run, so by the rule fixed in advance its
  Elo figure is not quoted here. The size is measured when v0.2.0 replays
  the ladder. (That plan was changed later the same day: see the note at the
  end of step 2.)
- No crashes, illegal moves or losses on time. Our count of the saved games
  agrees with the referee's own count.
- This was the first sequential test to end with the real referee, so its
  ending was checked by hand. The referee's closing lines say LLR 2.95
  against limits of -2.94 and 2.94, and "H1 was accepted": the same verdict
  as our script's. The 144 games are 72 whole pairs, and no game was cut off
  or set aside. The settings the script then wrote for step 2 have null move
  on for both sides and late-move reductions as the only difference.
- Played 24 December 2026, 14:12 to 14:39, in one sitting, with no helpers
  and no other match. The main chat looked in from about 14:13 to 14:15 to
  write up step 0. Speed check in blocks of 20 games
  (`scripts/report-match.py`): no block of either side was more than 10% away
  from its median.

Step 2, late-move reductions with principal variation search
(`UseLateMoveReductions`): **PASS. Switched on for the later steps.**

| Match | First engine | Second engine | Time | Games | W / D / L | Score | Sequential test |
|---|---|---|---|---|---|---|---|
| `v0.2-step2-lmr` | Tal-dev-with-lmr | Tal-dev-without-lmr | 8+0.08 | 120 | 67 / 33 / 20 | 69.6% | PASS: evidence score (LLR) 2.96, a pass needs 2.94 |

- What was tested: late-move reductions. The engine looks at moves in order
  of how promising they seem. Moves far down the list are searched less deep
  at first, and properly only if that quick look says they might be good.
  Principal variation search goes with it: after the first move, the others
  are only asked "is this better than what I already have?", which is
  cheaper than working out their exact value. The two were declared one step
  in advance. This is a **code change**, not training.
- One program played itself, with null move on for both sides (it passed
  step 1) and this switch as the only difference.
- The test stopped after 120 of at most 4,000 games. As in step 1: the games
  fit "a gain of 20 Elo" much better than "no gain at all", a change that
  brings no gain would still pass about 5 times in 100, and **the size of
  the gain is not claimed** from a test that stops when convinced.
- No crashes, illegal moves or losses on time. Our count of the saved games
  agrees with the referee's own count, and the referee's closing lines give
  the same verdict (LLR 2.96, "H1 was accepted"). The 120 games are 60 whole
  pairs.
- Played 24 December 2026, 14:39 to 15:00, in one sitting, with no helpers
  and no other match. The main chat looked in from about 14:39 to 14:41 to
  write up step 1. Speed check in blocks of 20 games
  (`scripts/report-match.py`): no block of either side was more than 10% away
  from its median.
- Steps 3 to 5 are played later in the same chain of matches, after the
  first test of a neural network. (Note added on 24 December 2026: the plan
  was changed after that test and before any game of these steps. First comes
  a test of null-move pruning and late-move reductions together, with the
  network on both sides. Then Tal plays Stockfish 19 from level 2200 upwards,
  with the network and, if they passed, with these two techniques. Steps 3, 5
  and 4 follow in this order, also with the network on both sides. The reasons
  and the rules are in `matches/README.md`, "The plan for the search steps on
  top of the network".)

### Phase 2, round 1: the first neural network (training)

Rules fixed before any network was trained (`matches/README.md`, "The plan
for Phase 2, round 1"). One program plays itself: the frozen build
`builds/tal-p2r1` with the neural network `nets/tal-r1-a1.talnet` against the
same build with the hand-typed evaluation. The search is the same on both
sides, so the evaluation is the only difference. What is tested here is
**training** (supervised learning: the network copies Stockfish's scores of
positions from Tal's own games), not a code change. How the network was made
is in `nets/README.md`. Games at 10 seconds + 0.1 per move.

Attempt 1, the 20-game trial: **clean, so the real test may start. Not a
strength measurement.**

| Match | First engine | Second engine | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|---|
| `net-a1-trial` | Tal-net-a1 | Tal-handtyped | 10+0.1 | 20 | 17 / 2 / 1 | 90.0% | +382 (95% interval +228 to beyond measuring) |

- What the trial is for: to see that the network side plays whole games
  without crashes, illegal moves or losses on time, before thousands of
  games are spent on the test. There were none, on either side. Our count of
  the saved games agrees with the referee's own count.
- Before the first game the script asked each side which evaluation it
  uses, as it does for every match with a network. The match's own copy of
  the network has the sha256 that `nets/README.md` lists (4ea51de0...).
- **Twenty games decide nothing**, and the plan said so in advance. The Elo
  figure is printed because every match's figure is printed. With a score
  this lopsided its lower end is too confident: a more cautious method (a
  Wilson interval) puts it near +146. The sequential test that follows is
  what counts.
- The network side searched fewer positions: 5.69 million a second against
  6.72 million for the hand-typed side. Working out a network's score costs
  more than the hand-typed one. The match is fair all the same: both sides
  get the same clock, which is how the network has to earn its place.
- Played 24 December 2026, 15:00 to 15:05, with no helpers and no other
  match. The main chat looked in from about 15:00 to 15:02 to write up v0.2
  step 2.

Attempt 1, the sequential test: **PASS. The network is kept.**

| Match | First engine | Second engine | Time | Games | W / D / L | Score | Sequential test |
|---|---|---|---|---|---|---|---|
| `net-a1-sprt` | Tal-net-a1 | Tal-handtyped | 10+0.1 | 208 | 182 / 15 / 11 | 91.1% | PASS: evidence score (LLR) 2.95, a pass needs 2.94 |

- The question was whether the network is better than the hand-typed
  evaluation at all: the test weighs "no gain" against "a gain of 10 Elo".
  It stopped after 208 of at most 4,000 games with a PASS. A useless network
  would still pass a test like this about 5 times in 100.
- By the plan, a PASS in a clean test means the network is **kept**: it
  replaces the hand-typed evaluation as the version to beat. Kept is not
  yet shown. Only the 400-game confirmation match, which is played next,
  allows the sentence "training made Tal stronger", and the outside check
  against Stockfish comes after that.
- **The size of the gain is not claimed from this test**, by the same rule
  as for the search steps. What can be said without an Elo figure, from the
  referee's count of pairs: each of 104 openings was played once with each
  colour, and the network side lost none of these pairs. It won both games
  78 times, won one and drew one 15 times, and won one and lost one 11
  times.
- No crashes, illegal moves or losses on time by either side. Our count of
  the saved games agrees with the referee's own count, and the referee's
  closing lines give the same verdict (LLR 2.95, "H1 was accepted"). One
  game was still being played with its pair unfinished when the test
  stopped. It is in `games.pgn` and does not count: 209 saved, 208 counted.
- The network side searched 5.72 million positions a second, the hand-typed
  side 6.68 million. Speed check in blocks of 20 games
  (`scripts/report-match.py`): no block of either side was more than 10% away
  from its median.
- Played 24 December 2026, 15:05 to 15:47, in one sitting, with no helpers
  and no other match. The main chat looked in from about 15:05 to 15:07 to
  write up the trial, and once more at 15:39.
- Honest limits. Both sides are the same program, and two versions of one
  engine share blind spots, so a match against itself can make a gain look
  bigger than it is against others. The outside check is against
  Stockfish 19, which was also the network's teacher, so it is not a wholly
  independent judge. And this is one network from one training run.

Attempt 1, the confirmation match: **training made Tal stronger.**

| Match | First engine | Second engine | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|---|
| `net-a1-confirm` | Tal-net-a1 | Tal-handtyped | 10+0.1 | 400 | 342 / 38 / 20 | 90.2% | +387 (95% interval +342 to +442) |

- Tal with the network of attempt 1 scored 90.2% against the same program
  with the hand-typed evaluation, in 400 games at 10+0.1. Elo difference
  +387, 95% interval +342 to +442. The gain comes from **training**
  (supervised learning: the network copies Stockfish's scores), not from a
  code change: the program file is the same on both sides.
- The plan, fixed before any network was trained, allows the sentence
  "training made Tal stronger" if the whole 95% interval of this match is
  above zero. It is.
- This match had a fixed length: all 400 games were played whatever the
  score. So, unlike the sequential test before it, its Elo figure may be
  quoted.
- What the figure is not. It is the gap between two versions of one program,
  at one time control, on one laptop. It is **not** a rating. A gap measured
  against oneself usually shrinks against other engines, because two
  versions of one engine share blind spots. The outside check against
  Stockfish follows.
- Size of what played: the same program on both sides (569,840 bytes), and
  on the network side the network file as well (197,420 bytes).
- No crashes, illegal moves or losses on time by either side. Our count of
  the saved games agrees with the referee's own count.
- The network side searched 5.52 million positions a second, the hand-typed
  side 6.53 million. Speed check in blocks of 20 games
  (`scripts/report-match.py`): no block of either side was more than 10% away
  from its median.
- Played 24 December 2026, 15:47 to 17:14, in one sitting, with no helpers
  and no other match. Not perfectly quiet, stated plainly: the main chat
  wrote up the sequential test until about 15:50 and did some
  other work from about 16:05 to 16:30. Some of the slowest blocks fall in
  that time (network side 5.12 and 5.30 against a median of 5.57), others do
  not (5.25 and 5.36 between 17:00 and 17:10, when the main chat was idle).
  Both sides are slowed alike by anything the laptop does.

Attempt 1, the outside check: **the gain holds against Stockfish.**

| Match | Opponent | Time | Games | W / D / L | Score | Elo difference |
|---|---|---|---|---|---|---|
| `net-a1-vs-sf19-elo2000-fast` | Stockfish 19, `UCI_Elo` 2000 | 10+0.1 | 200 | 178 / 6 / 16 | 90.5% | +392 (95% interval +324 to +490) |

- Tal with the network scored 90.5% against Stockfish 19 set to 2000 at time
  control 10+0.1. Tal v0.1.0 with the hand-typed evaluation scored 69.5%
  against the same setting (+143, 95% interval +94 to +198; see the ladder
  above). The gain comes from **training**, not from a code change.
- The step from the first of these gaps to the second is +248 Elo (95%
  interval +162 to +358). `scripts/compare-matches.py` works it out from the
  two matches and combines their error margins. The step is smaller than the
  +387 measured against Tal's own old evaluation, as expected: a gap measured
  against oneself flatters. (Corrected on 24 December 2026: this said "roughly
  250" and that the error margin had not been worked out.)
- Honest limits. The 2000 is the number on Stockfish's dial: not a human
  rating and not a rating for Tal. Stockfish 19 was also the network's
  teacher, so it is not a wholly independent judge. The two Tals are
  different program files (`builds/tal-v0.1.0` and `builds/tal-p2r1`) with
  the same search: without a network both give the same `bench` total.
- Size of what played: program 569,840 bytes plus network 197,420 bytes,
  against Stockfish's 99,771,448.
- No crashes, illegal moves or losses on time by either engine. Our count of
  the saved games agrees with the referee's own count. Speed check in blocks
  of 20 games (`scripts/report-match.py`): no block of either engine was
  more than 10% away from its median. Played 24 December 2026, 17:14 to
  17:56, in one sitting, with nothing else running; the main chat looked in
  from 17:15 to 17:16.
- With this the test of attempt 1 is complete: trial clean, sequential test
  PASS, confirmation +387 (95% interval +342 to +442), outside check 90.5%.
  The network is kept.
