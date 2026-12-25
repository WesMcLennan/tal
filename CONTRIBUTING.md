# Contributing to Tal

Bug reports, test results from other computers and code are all welcome. For
anything bigger than a small fix, please open an issue first. It's no fun to
write a week of code and then hear that somebody else is halfway through the same
thing.

## Setup

To build Tal and test the engine you only need [Rust](https://rustup.rs) 1.89 or
newer.

```bash
git clone https://github.com/WesserStudios/tal.git
cd tal
cargo build --release
cargo test --release -p tal-core
```

Some parts need more:

| If you work on | You also need |
|---|---|
| the scripts in `scripts/` and their tests | bash, git and Python 3 |
| the browser page | `rustup target add wasm32-unknown-unknown`, Python 3, and Node.js for the tests (macOS can run them without Node) |
| test matches | Stockfish, a C++ compiler, and `scripts/setup-tools.sh`, which downloads the match runner fastchess and the openings |

Tal is developed on a Mac. The match scripts use a few macOS commands and won't
all run on Linux or Windows yet.

## Where things are

| Folder | What's in it |
|---|---|
| `crates/tal-core` | the engine: board, rules, search, evaluation |
| `crates/tal` | the UCI program |
| `crates/tal-web`, `web` | the browser page |
| `crates/tal-gen`, `crates/tal-data`, `crates/tal-train` | self-play games, training data, the network trainer |
| `crates/tal-exam` | compares Tal's moves with grandmaster moves, using Stockfish as the judge |
| `matches`, `results` | settings of every test match, and the games |
| `nets`, `training` | the networks and the logs of the runs that made them |

[LEARNING.md](LEARNING.md) goes through the code file by file in plain words. The
network's file format and arithmetic are specified in
[docs/phase2-design.md](docs/phase2-design.md).

`tal-core` has no file, network, thread or clock code, no dependencies and no
`unsafe`. That keeps it small and lets it run in a browser. Please keep it that
way.

## Changes that don't affect play

Speedups, refactoring and tooling must not change what the search does. There's a
quick way to check:

```bash
target/release/tal bench
```

This searches twelve fixed positions and counts the positions it visits. The last
line has to say `total 236965677 nodes`. For a speedup, include your timings from
before and after.

## Changes that affect play

If the bench number changes, the change needs a match.

1. Put the new behaviour behind a UCI option that is off by default, as
   `UseNullMove` does. Then one program can play both sides, and your change is
   the only difference between them.
2. Copy a settings file such as `matches/v0.2-step1-nullmove.conf`, adjust it, and
   commit it before the first game. The script refuses to start otherwise.
3. Run `scripts/run-match.sh matches/<name>.conf`. You can stop it and start it
   again; it picks up where it left off.

New search techniques play a sequential test (SPRT) with bounds of 0 and 20 Elo at
8 seconds plus 0.08 per move, for at most 4,000 games. A technique is switched on
if it passes. If it fails, the result is still written up in
[RESULTS.md](RESULTS.md). [matches/README.md](matches/README.md) has the full
rules, including the ones for new networks.

If you can't spare a computer for a few thousand games, send the pull request
anyway and say so.

## Ground rules

- Don't copy code from other engines. Most are under the GPL and Tal is MIT.
  Ideas are fine. Name your source, whether it's a paper, a forum post or the
  Chess Programming Wiki.
- Never train on `openings/8moves_v3.pgn`. It's only for testing.
- Settle the match settings before the match. Changing them after seeing a result
  makes the result worthless.
- AI-written code is fine here, since most of Tal is. Mention it in the pull
  request, and make sure you've run the code and can explain it.

## Pull requests

Keep each pull request to one change. Run `scripts/check.sh` first if you're on a
Mac; it takes about ten minutes. GitHub runs the same checks, plus a build on
Linux and Windows.

The code isn't formatted with rustfmt yet, so please don't let your editor
reformat whole files. It hides the actual change.

Whatever you contribute is released under the [MIT license](LICENSE).

## Reporting a bug

Illegal moves, crashes and losses on time matter most. Please include the position
as FEN, the UCI commands you sent, what Tal did, your operating system and the
output of `target/release/tal bench`.

## Things that need doing

- Try Tal in the chess program you use. It has played hundreds of games under
  fastchess, but the steps for En Croissant in [PLAYING.md](PLAYING.md) were
  written from its source code and need somebody to walk through them.
- Report how fast it runs on Intel, AMD and Linux machines. So far it has only
  been measured on Apple chips.
- Fix simple won endings. With the network and very little time, Tal often fails
  to mate a lone king with king and rook before the 50-move rule ends the game.
- Make the search use more than one CPU core.
- Format the code with rustfmt, once the current work on the network is merged.
