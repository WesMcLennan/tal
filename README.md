# Tal

Tal is an open source chess engine written in Rust. **It is built with AI
tools:** AI writes the code, a person directs the work
([more below](#built-with-ai-tools)). The goal is an engine that records its
history in the open: the source of each version, every recorded test match and,
later, every training run, including the bad results.

It is named in honour of Mikhail Tal, the eighth world chess champion, famous
for his attacking play. This is a hobby project. It is not affiliated with or
endorsed by Mikhail Tal's family or estate.

## Status

**Early. Tal does not learn yet.** Version 0.1.0 is a classic hand-written
engine: every number it uses was typed in by a person or an AI assistant, not
learned from games.

### Current strength

Measured in matches against [Stockfish](https://stockfishchess.org) 19 with its
strength turned down. The setting for that is called `UCI_Elo`. It is **not** a
human rating.

| Tal 0.1.0 against | Games | Wins / draws / losses | Score | Elo difference |
|---|---|---|---|---|
| Stockfish 19 set to `UCI_Elo` 1320, its lowest | 200 | 198 / 0 / 2 | 99.0% | +798 (95% interval +645 to beyond measuring) |
| Stockfish 19 set to `UCI_Elo` 1600 | 200 | 171 / 6 / 23 | 87.0% | +330 (95% interval +269 to +413) |
| Stockfish 19 set to `UCI_Elo` 1800 | 200 | 145 / 12 / 43 | 75.5% | +196 (95% interval +145 to +254) |
| Stockfish 19 set to `UCI_Elo` 2000 | 200 | 135 / 8 / 57 | 69.5% | +143 (95% interval +94 to +198) |

The four matches were played on 23 and 24 December 2026 on one laptop, at 10 seconds + 0.1
per move. The Elo difference is Tal's distance from that setting at that speed,
nothing more. The 95% interval is the error margin: the range the true gap
probably lies in. Stockfish lost two games on time in the first match and one in
the second; these count as Tal wins. No game of the other two was lost on time.
The first gap is too large for the match to measure well.

These matches are a ladder: the opponent gets stronger until Tal scores 70% or
less, and 2000 was the top rung. Tal scored 69.5% there, so the ladder stops at
2000. One slow confirmation match at that level is still to be played.

**This is not a rating for Tal.** The gap measured from 1600 and the gap
measured from 2000 do not point at the same place on Stockfish's dial, so the
dial is not a ruler at this speed. Where Tal would score 50% was not measured.

An earlier match at 1600 was disturbed by our own helper programs and does not
count. Ten games of the 1800 match were played the evening before the rest, four
of them on a busy laptop. Both are in [RESULTS.md](RESULTS.md), with every other
match, how each was played and what went wrong.

Size, because strength per byte is one of this project's goals: Tal 0.1.0 is
one program file of 495,088 bytes with no neural network. In these matches it
used one processor thread and 32 MB for its hash table.

Tal is far weaker than the top engines. Stockfish at full strength is the
strongest chess engine, and it is open source too. Tal uses it only as a
separate program: as an opponent in tests, and to score training positions.

### Phase 2: a neural network, not tested yet

The tools are built for a small neural network that judges positions in place of
the typed-in numbers. The first network has not been tested in a recorded match
yet, so nobody knows whether it makes Tal stronger. The training data is Tal's
own games. Stockfish 19, run as a separate program, scores the positions, and
the network is trained to copy those scores. That is **supervised learning**. It
is not yet an engine that gets better by playing itself.

Matches will decide whether the network is used, under
[rules](matches/README.md) fixed before the first one was trained. The result
will be reported here, whatever it is.

## Built with AI tools

Tal's code is written by AI coding tools (Anthropic's Claude, through
Claude Code), directed by the project's author. So are the tests and most of
these documents. No code was deliberately copied from Stockfish or any other
engine. The piece values (100, 320, 330, 500, 900) are the widely used ones
published by Tomasz Michniewski. Commits made with AI help say so in their
message.

## What is inside

| Part | What it does |
|---|---|
| `crates/tal-core` | The engine itself: board, rules, evaluation, search. It has no code for files, the internet, threads or clocks, so it can also be built for web browsers. |
| `crates/tal` | The program chess apps talk to (UCI protocol). |
| `crates/tal-data` | Prepares training data: reads positions scored by Stockfish, keeps the test openings out, joins and shuffles. |
| `crates/tal-gen` | Tal plays itself to make training positions. Another engine, such as Stockfish, can score them. |
| `crates/tal-train` | Trains a small neural network and writes the file the engine reads. |
| `crates/tal-exam` | The "grandmaster exam": looks for positions where Tal's move is worse than the move a grandmaster played, with Stockfish as the judge. It does not measure strength, and its positions are never used for training. |
| `scripts/` | Building, checking and running matches. |
| `matches/` | Settings for every test match, saved before the match is played. |
| `results/` | The games (PGN), settings and summary of every recorded match. |
| `nets/` | The trained networks, with a list of every attempt, failures included. None yet. |

[LEARNING.md](LEARNING.md) explains how every part works in plain words.

## Build and run

You need Rust 1.89 or newer (`brew install rustup && rustup default stable` on a
Mac). So far it has only been built with Rust 1.100.1.

```bash
source scripts/env.sh
cargo build --release
./target/release/tal
```

Tal then waits for UCI commands. Try typing `uci`, then `position startpos`,
then `go movetime 2000`, then `quit`.

To play against it, add `target/release/tal` as an engine in any chess app
that supports UCI. Step-by-step instructions for the free app En Croissant
are in [PLAYING.md](PLAYING.md).

Tal can judge positions with a neural network instead of its typed-in values.
Give it the file with the UCI option `EvalFile`, for example
`setoption name EvalFile value nets/<name>.talnet`. If the file is missing or
damaged, Tal says so and stops, so that it never quietly plays with the wrong
evaluation. (There is no trained network to load yet, see
[above](#phase-2-a-neural-network-not-tested-yet).)

`tal bench` searches twelve fixed positions and counts all the positions it
visits on the way. As long as the search has not changed, the count stays the
same. With a network, always name a small depth such as 6:

```bash
./target/release/tal bench                 # about half a minute on our laptop
./target/release/tal bench 6 --net <file>  # with a network
```

With a random or badly trained network the default depth of 9 may never end.

## Testing

```bash
scripts/check.sh
```

runs all tests, including **perft**: counting every position reachable from
known test positions and comparing with the published numbers. It is a
strong check that Tal generates exactly the legal moves. It does not check
the search, the draw rules or bad input; other tests cover those.

To reproduce a match:

```bash
scripts/setup-tools.sh                    # fetch fastchess and the test openings
scripts/build-release.sh v0.1.0           # freeze a copy of the engine
scripts/run-match.sh matches/<name>.conf  # play; safe to stop and restart
```

## Project files

- [PROGRESS.md](PROGRESS.md): what is done and what is next
- [RESULTS.md](RESULTS.md): every match, with settings and error margins
- [LEARNING.md](LEARNING.md): how Tal works, in plain words
- [JOURNAL.md](JOURNAL.md): dated notes on what broke and what surprised us
- [matches/README.md](matches/README.md): the rules for test matches, fixed
  before the games
- [nets/README.md](nets/README.md): every network that plays a recorded match
- [docs/phase2-design.md](docs/phase2-design.md): the exact design of the
  network and its training (technical)

## License

MIT. See [LICENSE](LICENSE).
