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
million per second in search on this laptop (Apple A18 Pro).

**One compile error.** A borrowed list was used in the last expression of a
function, which Rust's lifetime rules reject. Rewritten as a plain loop.

## 2026-12-23: independent review before the first recorded game

Before any recorded match, a second AI model (Claude Opus) that had not
written the code reviewed all of it. It was told the perft counts already
matched and to look for what perft cannot catch. It found one real search bug
and several gaps in handling bad input. All were reproduced, fixed and given
a test before version 0.1.0 was frozen.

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
detection, the search thread (3,000 random commands gave exactly one answer
per `go`), time use at very low clocks, and evaluation table orientation.

**Lesson.** Perft matching on the first try proved the rules of chess were
right. It said nothing about the search or about bad input. The review was
worth doing before the results counted.
