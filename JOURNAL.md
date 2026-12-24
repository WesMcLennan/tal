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
