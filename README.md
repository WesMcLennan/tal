<h1 align="center">Tal</h1>

<p align="center">A small chess engine in Rust with its own neural network.</p>

<p align="center">
  <a href="https://github.com/WesMcLennan/tal/actions/workflows/ci.yml"><img src="https://github.com/WesMcLennan/tal/actions/workflows/ci.yml/badge.svg?branch=main" alt="Tests"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
  <a href="#running-it"><img src="https://img.shields.io/badge/rust-1.89%2B-orange.svg" alt="Rust 1.89 or newer"></a>
</p>

<p align="center">
  <a href="https://wesmclennan.github.io/tal/"><b>Play it in your browser</b></a> ·
  <a href="PLAYING.md">Other ways to play</a> ·
  <a href="RESULTS.md">Match results</a> ·
  <a href="LEARNING.md">How it works</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<p align="center">
  <a href="https://wesmclennan.github.io/tal/"><img src="docs/images/play.png" width="720" alt="Tal's browser page: the board on the left, the strength slider and the list of moves on the right"></a>
</p>

Tal is a chess engine written in Rust. It runs on one CPU core and judges
positions with a small neural network. The program is under 600 KB, the network
is 197 KB, and there are no outside libraries.

It's named after Mikhail Tal, the 1960 world champion, who was famous for
sacrificing pieces to get at the enemy king. This is a hobby project with no
connection to his family or estate.

## Strength

Tal with its network scored 90.5% in 200 games against Stockfish 19 set to
`UCI_Elo` 2000.

| Match | Games | Won, drawn, lost | Score | Elo difference |
|---|:---:|:---:|:---:|:---:|
| Tal with its network against Stockfish 19 at 2000 | 200 | 178&nbsp;/&nbsp;6&nbsp;/&nbsp;16 | 90.5% | +392<br><sub>+324&nbsp;to&nbsp;+490</sub> |
| Tal 0.1.0, which has no network, against Stockfish 19 at 2000 | 200 | 135&nbsp;/&nbsp;8&nbsp;/&nbsp;57 | 69.5% | +143<br><sub>+94&nbsp;to&nbsp;+198</sub> |
| Tal with its network against the same build without it | 400 | 342&nbsp;/&nbsp;38&nbsp;/&nbsp;20 | 90.2% | +387<br><sub>+342&nbsp;to&nbsp;+442</sub> |

The small numbers under each Elo difference are its 95% interval.

The games were played at 10 seconds plus 0.1 seconds per move on an Apple A18 Pro
laptop, with one thread and 32 MB of hash on each side. The program that played
with the network is 569,840 bytes, and its network file is 197,420. Version 0.1.0
is 495,088 bytes. The code here is newer than those builds, but it still searches
exactly the same positions.

`UCI_Elo` is Stockfish's own dial for playing weaker. It isn't a FIDE, chess.com
or Lichess rating, so please don't read these numbers as one. Stockfish also scored
the positions Tal's network was trained on, which makes it a less independent
opponent than I'd like. At full strength it is far better than Tal.

Match settings are committed before the first game, and every recorded game is in
`results/`. [RESULTS.md](RESULTS.md) covers all of the matches, including one
that our own background jobs spoiled.

## Running it

You need [Rust](https://rustup.rs) 1.89 or newer.

```bash
git clone https://github.com/WesMcLennan/tal.git
cd tal
cargo build --release
```

That gives you `target/release/tal`, a UCI engine you can add to a chess program
such as En Croissant or Cute Chess. Set its `EvalFile` option to the full path of
`nets/tal-r1-a1.talnet`. Without a network, Tal uses an older hand-written
evaluation and plays much worse.

You can also try it in a terminal:

```
$ target/release/tal
setoption name EvalFile value nets/tal-r1-a1.talnet
position startpos moves e2e4
go movetime 2000
```

The page in the picture is online at <https://wesmclennan.github.io/tal/>. Tal runs
inside the page, on your own computer or phone, so nothing you play is sent anywhere.
It is a single HTML file that also works offline: `scripts/build-web.sh` builds it,
and [PLAYING.md](PLAYING.md) has the details.

## How it works

The search is alpha-beta with iterative deepening, a hash table, a quiescence
search and move ordering. Null-move pruning and late-move reductions passed their
tests, but only without the network, so they're off by default until the
combination has been tested too.

For each side the network has 768 inputs and 128 hidden units, and both halves feed
one output. It was trained on 6.9 million positions from Tal's own games, each
scored by Stockfish 19. In other words, it copies the judgement of a much stronger
engine (supervised learning). Tal doesn't learn from its own results yet.

[LEARNING.md](LEARNING.md) explains the engine, the training and the tests for
people who have never looked inside a chess engine.

## Built with AI tools

I built Tal with AI tools. I set the goals, and Claude, Anthropic's AI model,
wrote the code, the tests and most of the documentation through Claude Code. The
commits say so. No code was deliberately copied from Stockfish or any other
engine.

## Contributing

Bug reports, speed figures from other computers and code are all welcome. Start with
[CONTRIBUTING.md](CONTRIBUTING.md), which ends with a list of things that need
doing.

## License

[MIT](LICENSE)
