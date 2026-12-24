# Results

Every match Tal has played in testing, including the bad ones.

## How to read this

- **Score** is from Tal's side: wins count 1, draws ½, losses 0.
- **Elo difference** is the score turned into a strength gap. Positive means
  the first engine named was stronger in that match.
- **95% interval** is the error margin: if the same match were replayed many
  times, the true gap would fall inside it about 19 times out of 20.
- Stockfish's `UCI_Elo` setting is **not** a human rating, and it was tuned
  at a slower time control than the fast one used here. "Beat Stockfish set
  to 1320" does not mean "Tal is rated above 1320".
- Game moves are not exactly repeatable: both engines stop thinking based on
  the clock, and weakened Stockfish adds deliberate randomness. The settings,
  versions and opening order are repeatable.

Settings for every match are in `matches/`, saved to git before the match was
played. Every game is in `results/<match>/games.pgn`.

## Matches

All played on 23 December 2026 on an Apple A18 Pro laptop, two games at a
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
| `v0.1.0-features-3-ordering` | Tal-full | Tal-quiescence-hashtable | 5+0.05 | 60 | 58 / 2 / 0 | 98.3% | +708 (95% interval +555 to no upper limit measurable) |

What this does and does not show:

- Quiescence search and move ordering each made a large, clear difference.
- The hash table's result is **not a clear difference**. Its interval runs
  from well below zero to well above, so 60 games cannot say whether it
  helps at this speed. It stays in v0.1.0 because it was part of the
  design agreed beforehand, not because this match proved anything.
- For move ordering the first engine scored so close to 100% that only a
  lower limit on the gap can be measured.
- **Disturbance during the hash-table match:** at about 01:41 another
  program (a short calculation started by a helper chat) ran for under a
  minute on the same laptop. Matches are meant to have the processor to
  themselves. The match is reported as played, with this note, and was not
  rerun.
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
