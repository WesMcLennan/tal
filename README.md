# Tal

Tal is an open source chess engine written in Rust. The goal is an engine
that records its history in the open: the source of each version, every
recorded test match and, later, every training run, including the bad
results.

It is named in honour of Mikhail Tal, the eighth world chess champion, famous
for his attacking play. This is a hobby project. It is not affiliated with or
endorsed by Mikhail Tal's family or estate.

## Status

**Early. Tal does not learn yet.** Version 0.1.0 is a classic hand-written
engine: every number it uses was typed in by a person or an AI assistant, not
learned from games. Learning is the plan for a later phase and will be
reported here only once it measurably works.

Current strength: in a 200-game match at 10 seconds + 0.1 per move, Tal
0.1.0 scored 99.0% (198 wins, 0 draws, 2 losses) against Stockfish 19 set to
its lowest strength (`UCI_Elo` 1320). Two of the wins were Stockfish running
out of time. That gap is too large for the match to measure well, and the
setting is not a human rating. Matches against stronger settings are being
played to find the level where the two are close. See
[RESULTS.md](RESULTS.md): every number there says how it was measured, how
many games, and the error margin.

Tal is far weaker than the top engines. [Stockfish](https://stockfishchess.org),
the strongest chess engine, is itself open source. Tal uses Stockfish as a
separate program to test against.

## Built with AI tools

Tal's code is written by AI coding tools (Anthropic's Claude, through
Claude Code), directed by the project's author. No code was deliberately
copied from Stockfish or any other engine. The piece values (100, 320, 330,
500, 900) are the widely used ones published by Tomasz Michniewski. Commits
made with AI help say so in their message.

## What is inside

| Part | What it does |
|---|---|
| `crates/tal-core` | The engine itself: board, rules, evaluation, search. No file, network, thread or clock code, so it can also be built for web browsers. |
| `crates/tal` | The program chess apps talk to (UCI protocol). |
| `scripts/` | Building, checking and running matches. |
| `matches/` | Settings for every test match, saved before the match is played. |
| `results/` | The games (PGN), settings and summary of every recorded match. |

[LEARNING.md](LEARNING.md) explains how every part works in plain words.

## Build and run

You need Rust (`brew install rustup && rustup default stable` on a Mac).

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

## License

MIT. See [LICENSE](LICENSE).
