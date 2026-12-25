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

[LEARNING.md](LEARNING.md) goes through the engine and the trainer file by file, in
plain words. The network's file format and arithmetic are specified in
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

This searches twelve fixed positions and counts the positions it visits. The total
has to be `236965677 nodes`. For a speedup, include your timings from before and
after.

## Changes that affect play

Anything that makes Tal choose different moves needs a match. That includes a new
technique that is off by default, even though the bench total stays the same.

1. Put the new behaviour behind a UCI option that is off by default, as
   `UseNullMove` does. Then one program can play both sides, and your change is
   the only difference between them.
2. Run `scripts/setup-tools.sh` once. It fetches the match runner and the openings.
3. Commit your change and run `scripts/build-release.sh my-idea`. This makes
   `builds/tal-my-idea`, a frozen copy of the program for the match.
4. Copy `matches/v0.2-step1-nullmove.conf` to a new file. Change `MATCH_ID`, the two
   engine names, the options you are testing, and both `ENGINE_CMD` lines so they
   point at your build. Add `option.EvalFile=nets/tal-r1-a1.talnet` to the options of
   both sides, so that they play with the network.
5. Commit the settings file, then run `scripts/run-match.sh matches/my-idea.conf`.
   The script won't start with settings that aren't committed. You can stop it at
   any time, and the same command carries on where it left off.

New search techniques play a sequential test (SPRT) with bounds of 0 and 20 Elo at
8 seconds plus 0.08 seconds per move, for at most 4,000 games. Passing makes a
technique a candidate for being switched on. If it fails, the result still goes into
[RESULTS.md](RESULTS.md). [matches/README.md](matches/README.md) has the full rules,
including the ones for new networks.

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

Keep each pull request to one change. On a Mac, run `scripts/check.sh` first. It
takes about ten minutes. On Linux or Windows, run `cargo test --release -p tal-core`
and `tal bench`, and GitHub will run the rest on a Mac.

The code isn't formatted with rustfmt yet, so please don't let your editor
reformat whole files. It hides the actual change.

Whatever you contribute is released under the [MIT license](LICENSE).

## Reporting a bug

Illegal moves, crashes and losses on time matter most. Please include the position
as FEN, the UCI commands you sent, what Tal did, your operating system and the
output of `target/release/tal bench`.

## Things that need doing

- Try Tal in the chess program you use. It has played about 2,700 recorded games
  under fastchess, but the steps for En Croissant in [PLAYING.md](PLAYING.md) were
  written from its source code and need somebody to walk through them.
- Report how fast it runs on Intel, AMD and Linux machines. So far it has only
  been measured on Apple chips.
- Fix simple won endings. With the network and very little time, Tal often fails
  to mate a lone king with king and rook before the 50-move rule ends the game.
- Make the search use more than one CPU core.
- Format the code with rustfmt, once the current work on the network is merged.
