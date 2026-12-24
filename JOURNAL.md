# Journal

Dated notes on what broke, what surprised us and how it was fixed. Newest
entries at the bottom.

## 2026-12-23: first day

**Tools.** Homebrew had Stockfish 19 and Rust, but not fastchess (built from
its source instead, version 1.8.3) and not the En Croissant app. Stockfish
19's strength dial still bottoms out at 1320, so the first target is the
weakest setting it has.

**Decision: copy positions instead of undoing moves.** To try a move, Tal
copies the position and changes the copy. The usual alternative changes the
position and then reverses the change, which is faster but is a classic
source of subtle bugs. A position is about 150 bytes, so copying is cheap.

**Decision: simple slider attacks first.** Bishops, rooks and queens find
their moves by cutting rays at the first blocker. The faster standard method
("magic bitboards") is harder to explain and to verify by hand. It can
replace the simple version later, and the speed-up can then be measured.

**Decision: only record en passant when a capture is really possible.**
After a pawn moves two squares, the usual shortcut is to always record the
square behind it. But then two positions that are identical on the board can
get different fingerprints (hashes), and a draw by repetition can be missed.
Tal records the square only if an enemy pawn is placed to capture.

**Result: all six perft counts matched on the first run.** That is unusual
enough to be suspicious, so two more checks were added: the hash kept up to
date move by move is compared with a from-scratch hash at every position of
a depth-3 tree, and the start position was also counted to depth 6
(119,060,324, correct).

**Speed.** About 60 million positions per second in perft and roughly 8
million per second in search, each from one informal run on this laptop
(Apple A18 Pro) with nothing else going on; neither run was logged. In the
recorded matches, with two games at once, search ran at 5 to 6 million.

**One compile error.** A borrowed list was used in the last expression of a
function, which Rust's lifetime rules reject. Rewritten as a plain loop.

## 2026-12-23: independent review before the first recorded game

Before any recorded match, a second AI model (Claude Opus) that had not
written the code reviewed all of it. It was told the perft counts already
matched and to look for what perft cannot catch. It found one real search bug
and several gaps in handling bad input. All were reproduced and fixed before
version 0.1.0 was frozen. The fixes in the engine core have automated tests.
The three input-handling fixes in the UCI program were checked by hand with
a command, and have no automated test yet.

**The real bug: the hash table could hide the 50-move rule.** The table
recognises a position by where the pieces are. It does not know how many
moves have passed since the last capture or pawn move. So a "winning" score
stored early could be reused when a 50-move draw was one move away. In the
reviewer's example (rook and pawn against a bare king, counter at 98) Tal
shuffled its king and let the win slip to a draw. With an empty table it
correctly pushed the pawn. Fix: when the draw could be reached within the
current search depth, stored scores are neither trusted nor saved.

**Bad input that could lose a game or crash:**

- `go` with only the opponent's clock made Tal think forever. It now answers
  within 100 ms and says why.
- A `position` command Tal could not read left the previous position in
  place, so Tal would answer for the wrong board. It now refuses to move
  until it gets a valid position.
- A position with dozens of queens overflowed the move list and crashed. Such
  positions are now rejected when read (no real game can have more than 8
  pawns plus promoted pieces per side), and the list no longer crashes even
  if it did fill.
- A line of bytes that is not valid text shut the engine down silently.

**Smaller fixes:** the search no longer stops at the first checkmate it sees
if a shorter one might exist. The en passant square is now recorded only when
the capture is fully legal (before, a pinned pawn still counted).

**Left for later, on purpose:** the hash table lets a shallow result push
out a deep one, and quiescence search ignores checks. Both are real
weaknesses. Both are strength changes, so each should be added separately and
measured with a match, not slipped in.

**What the review found clean:** search signs and mate scores, repetition
detection, the search thread (the reviewer reported that a few thousand
random commands gave exactly one answer per `go`; its test script was not
kept), time use at very low clocks, and evaluation table orientation.

**Lesson.** Perft matching on the first try proved the rules of chess were
right. It said nothing about the search or about bad input. The review was
worth doing before the results counted.

## 2026-12-23: we disturbed our own measurement

**What happened.** While the 200-game match against Stockfish at 1600 was
playing, we started helper programs on the same laptop: first one AI agent
reviewing code and one searching the web, then nine more at once. None of
them compiled anything or ran an engine, which was the rule at the time. It
was not enough. Just reading files, running small commands and drawing
their output on screen took enough processor time to slow both chess
engines from 5.5 million positions a second to 3.3 million.

**How it was noticed.** Not by any check we had planned. The summary showed
17 losses on time by Stockfish, against 2 in the whole match before. That
looked wrong, so Tal's own speed was worked out from the node counts saved
with every move. It dropped at exactly the minute the first helper started.

**What it means.** From game 81 on, that match was played at a different
effective speed, and 16 of Tal's wins in that part were Stockfish forfeits.
The earlier small matches overlapped with helper chats too, to a lesser
degree. So the first 1600 result is marked as disturbed and is replayed
with identical settings on an idle laptop. Both are in `RESULTS.md`.

**What changed.**

- The rule is now: while a match is playing, nothing else runs. No agents,
  no helper chats, no compiling. The main chat only looks in when a match
  finishes.
- Agent work and matches take turns. Matches run in one unattended chain
  (`scripts/run-overnight.sh`); agents work only between chains.
- `scripts/run-match.sh` refuses to start a second match alongside another.
- Lesson for the test plan: speed should be checked, not assumed. The node
  counts in the saved games make that possible after the fact.

**The second review, and the first compile.** Ten agents checked the v0.2
code before it was ever compiled: three reviewers with different jobs, each
followed by a checker told to disprove the findings, plus an auditor for the
published numbers, a beginner-reader for the guide, and a test writer with
its own checker. The review found no search bugs. It found one compile
error, one value that claimed more than the pruning rule had tested, and
several ways the test scripts could have hidden a crash or mixed two
builds. The auditor recounted every published result from the saved games
and found no wrong number, but found six sentences that claimed more than
the evidence supports; those are reworded. When the processor was free the
code compiled first time and all 86 tests passed. With every new switch
off, it visits exactly the same 236,965,677 positions as v0.1.0 on twelve
fixed positions, so the new code does nothing until switched on.

## 2026-12-23, late evening: the replay, and what "quiet" really means

**The replay of level 1600** finished: 171 wins, 6 draws, 23 losses
(87.0%), with one Stockfish loss on time instead of seventeen. So the
conclusion of the disturbed run survives, and the disturbance mainly showed
up as time forfeits.

**But measuring speed again taught us something.** Even with no helper
agents, Tal's speed in the replay moved between 4.4 and 6.3 million positions
a second. It was lowest while the main chat was working hardest, and highest
just after the Claude app happened to be restarted. A look at the processor
at that moment showed the Claude app's own window-drawing process, and
macOS's file indexer (Spotlight) reading the files we were writing. So "no
agents" is not the same as "quiet".

**What changed.** Agents and matches take turns now, so a match runs while
nothing else does. The ladder was paused eleven games into the 1800 match (the referee saves its place and replays the
unfinished pair on resume). Every match now gets a speed check from its own
saved games before its result is written up.

