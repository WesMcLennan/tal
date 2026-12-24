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

(none yet)
