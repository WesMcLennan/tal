# Tal

Tal is an open source chess engine written in Rust. **It is built with AI
tools:** AI writes the code, a person directs the work ([more
below](#built-with-ai-tools)). **Its neural network is trained on the scores of
Stockfish**, a far stronger chess engine. The goal is an engine that records its
history in the open: the source of each version, every recorded test match and
every training run, including the bad results.

It is named in honour of Mikhail Tal, the eighth world chess champion, famous
for his attacking play. This is a hobby project. It is not affiliated with or
endorsed by Mikhail Tal's family or estate.

## Status

**Early.** There are two Tals to keep apart:

- **Tal 0.1.0**, the last finished version, is a classic hand-written engine.
  Every number it judges a position with was typed in by a person or an AI
  assistant.
- **The development version** can judge positions with a small neural network
  instead. On 24 December 2026 **the first trained network made Tal stronger**,
  in a test whose rules were fixed before the network was trained.

### Current strength

Measured in matches against [Stockfish](https://stockfishchess.org) 19 with its
strength turned down. The setting for that is called `UCI_Elo`. It is **not** a
human rating.

| Tal | Bytes: program + network | Stockfish 19 set to `UCI_Elo` | Games | Wins / draws / losses | Score | Elo difference |
|---|---|---|---|---|---|---|
| **with the first trained network** | 569,840 + 197,420 | 2000 | 200 | 178 / 6 / 16 | 90.5% | +392 (95% interval +324 to +490) |
| 0.1.0 | 495,088, no network | 2000 | 200 | 135 / 8 / 57 | 69.5% | +143 (95% interval +94 to +198) |
| 0.1.0 | 495,088, no network | 1800 | 200 | 145 / 12 / 43 | 75.5% | +196 (95% interval +145 to +254) |
| 0.1.0 | 495,088, no network | 1600 | 200 | 171 / 6 / 23 | 87.0% | +330 (95% interval +269 to +413) |
| 0.1.0 | 495,088, no network | 1320, its lowest | 200 | 198 / 0 / 2 | 99.0% | +798 (95% interval +645 to beyond measuring) |

All five matches were played on 23 and 24 December 2026 on one laptop. The
**time control** (how much thinking time each side gets) was 10 seconds for the
game + 0.1 per move. Each engine had one processor thread and 32 MB of memory
for its hash table (what it remembers of positions already seen). Elo is the
usual scale for strength in chess. The Elo difference is Tal's distance from
that setting at that time control, nothing more. The 95% interval is the error
margin: the range the true gap probably lies in. The gap at 1320 is too large
for the match to measure well. Stockfish lost two games on time at 1320 and one
at 1600; these count as Tal wins. No other game was lost on time.

**This is not a rating for Tal.** The gap measured from 1600 and the gap
measured from 2000 do not point at the same place on Stockfish's dial, so the
dial is not a ruler at this time control. Where Tal would score 50% was not
measured.

**What the network changed (training).** Tal with the network also played 400
games against the same program without it, at the same time control: 569,840
bytes on each side, plus the network's 197,420 on one. The network side scored
90.2% (342 wins, 38 draws, 20 losses), an Elo difference of +387 (95% interval
+342 to +442). Nothing else differed, so this gain comes from **training**. Two
cautions. A gap measured against oneself usually shrinks against other engines.
And Stockfish 19 was also the network's teacher, so it is not a wholly
independent judge.

**Two search techniques passed their tests (code changes).** They are called
null-move pruning and late-move reductions, and both save time on lines of play
that look unimportant ([LEARNING.md](LEARNING.md), section 10). Each was tested
without a network. Such a test stops as soon as the evidence is strong enough,
so it says pass or fail and nothing about the size of the gain: we claim none.
The two have not played together with the network yet. That is the next match.
For now both are off unless you switch them on.

**The ladder of Tal 0.1.0.** The opponent gets stronger until Tal scores 70% or
less, and 2000 was the top rung. Tal scored 69.5% there, so the ladder stopped.
One slow confirmation match at that level is still to be played. An earlier
match at 1600 was disturbed by our own helper programs and does not count. The
four that count were not played under the same conditions either: Tal searched
about 5.1 million positions a second in the one at 1600, and 6.7 million in the
one at 2000. And ten games of the 1800 match were played the evening before the
rest, four of them on a busy laptop. [RESULTS.md](RESULTS.md) has every match,
how each was played and what went wrong.

**Size.** The bytes are in the table because strength per byte is one of this
project's goals. To play with the network Tal needs both files, 767,260 bytes
together. For scale: Stockfish 19, as installed on our laptop, has 99,771,448
bytes, and it is far stronger.

Tal is far weaker than the top engines. Stockfish at full strength is the
strongest chess engine, and it is open source too. Tal uses it only as a
separate program: as an opponent in tests, and to score training positions.

### Phase 2: the first neural network

The network judges positions in place of the typed-in numbers. It is small:
98,689 numbers in one file, `nets/tal-r1-a1.talnet`. Nobody typed them in. A
program found them, step by step, on 6,921,668 positions from Tal's own games.
**Stockfish 19, run as a separate program, had scored those positions, and the
network was trained to copy the scores.** That is **supervised learning**:
copying a teacher's answers. An engine that gets better by playing itself would
be something else. Tal does not do that yet.

Matches decided whether the network is used, under [rules](matches/README.md)
fixed before it was trained. It was the first attempt, and it passed. A second
network has been trained since, on more positions. It has not played yet (as of
the afternoon of 24 December 2026), so nobody knows whether it is better. Every
attempt is listed in [nets/README.md](nets/README.md), failures included.

## Built with AI tools

Tal's code is written by AI coding tools (Anthropic's Claude, through Claude
Code), directed by the project's author. So are the tests and most of these
documents. Commits made with AI help say so in their message.

No code was deliberately copied from Stockfish or any other engine. What does
come from Stockfish is judgement: the neural network is trained on Stockfish
19's scores. The typed-in piece values (100, 320, 330, 500, 900) are the widely
used ones published by Tomasz Michniewski.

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
| `nets/` | The trained networks, with a list of every attempt, failures included. |
| `training/` | The settings and the log of every training run a network was chosen from. |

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

A fresh build plays with the typed-in numbers. To play with the neural network,
give Tal the file with the UCI option `EvalFile`:

```
setoption name EvalFile value nets/tal-r1-a1.talnet
```

[PLAYING.md](PLAYING.md), section 5, says how to do that in a chess app. If the
file is missing or damaged, Tal says so and stops, so that it never quietly plays
with the wrong evaluation.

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
