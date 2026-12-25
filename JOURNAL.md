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
nothing else does. The ladder was paused ten games into the 1800 match (the referee saves its place and replays the
unfinished pair on resume). Every match now gets a speed check from its own
saved games before its result is written up. (Corrected on 24 December: this
said eleven games. The saved file held eleven, but one of them belonged to a
pair that the pause before had cut in two. The referee played the whole pair
again, and only the replay counts.)

## 2026-12-23 to 24, the night: the tools for the first network

**Four programs at once.** Separate groups of AI agents wrote the
engine's network code, the data tools, the trainer, and the program in which Tal
plays itself. They worked side by side from one written contract
(`docs/phase2-design.md`), and the pieces they share were written first. Other
agents then looked for faults in each part, and the faults were fixed. Then everything was joined without a conflict. The rules of the
network experiment had been saved before any network existed. With no
network loaded, Tal still visits exactly 236,965,677 positions in `bench`, the
number of version 0.1.0.

**The most important find: a hole in the list of forbidden positions.** Tal is
tested on a fixed set of openings, so it must never be trained on them. The
**block-list** held all 164,195 positions that occur in them. That was not
enough. The network sees every position from the seat of the player to move. So
a position and its **mirror image** (colours swapped, board flipped, the other
side to move) are the same to it, and training on the mirror image gives the
exam question away just as well. Now the list holds both, 328,096 entries. A
separate Python program that shares no code with ours arrived at the same list.
By then Tal had made about 1.86 million training positions, and five of them
were such mirror images. They are thrown out when the data is joined.

**A match could have changed its network half-way.** If the network's file was
replaced while a match was playing, the rest of the games were played by the
other network. At best there was one complaint at the end, and after an
interruption at the wrong moment there was none. Now every match plays with its
own copy, and the copy is checked before there is a result. Misspelt settings
were just as quiet: the referee left them out and said so only in its log. The
match script refuses them now.

**A number that flatters.** The **loss** says how far a network's scores are
from the teacher's. To see whether a network only memorises, the loss is
measured on positions it was not trained on. Single positions are the wrong
choice for that, because two positions of one game are nearly the same. One
network had a loss of 0.0063 on new positions from its training games, and
0.0098 on games it had never seen. So whole batches of games are kept back now.
Even that number flatters. An audit found that a test network had 0.45 of the
typed-in evaluation's loss there, but 0.62 of it on positions from real matches.

**Less thinking for the teacher, twice the positions.** At first Stockfish
looked 8 half-moves deep to score a position. With 6, the laptop makes about
twice as many positions an hour, and a small test saw no harm. By the morning
there were 7.83 million positions, in 15 batches at depth 8 and 20 at depth 6.

**Small faults that would have cost us later.** The trainer crashed in the
middle of a run when the window that showed its messages was closed. The plan
was to keep back the last two batches, but the tool that joins them kept back
the first ones. Two networks would have been judged on different positions. And
three groups had each written the same small function for mirror images. There
is one now.

**The rehearsal.** The network experiment was tried out in a throwaway copy of
the project, with a network trained for a few seconds. It lost all 20 games of
its trial. That measures nothing. The question was whether the scripts work, and
the match carried on correctly after it had been stopped in the middle of a pair
of games.

**What the audits found after that.** One AI agent went through the match
scripts, another through the data. The scripts had holes:

- Started again with another network, another build or other settings, an
  attempt used the old result, even a PASS, for the new network.
- A finished match could be played again in a fresh copy of the project.
- The script for the night set two switches that no other script read.
- The program that makes training data had run next to the trial of the
  rehearsal, and then for five minutes next to its test, although a match needs
  the laptop to itself.
- An old program could be frozen under a new name.

All of this was fixed before the first network played. No rule of the
experiment was loosened. In the data there was no serious fault. But the tool
that joins the batches would have accepted scores with the wrong sign. It now
refuses a batch unless the side that is clearly ahead won at least 70% of the
decided games. In the real batches it won 92% to 93%.

**The grandmaster exam, three surprises.** `tal-exam` looks for moves where Tal
does worse than a grandmaster did. So far it was only tried on 40 positions.
First, our strict reader gave up at game 5,760 of 36,537, because somebody had
typed `--+` as a result. Now only the damaged game is lost. Second, in the files
from the chess site Lichess the label `Event` holds the names of the two
players. The tournament is in `BroadcastName`. Third, Tal had given away a won
endgame, and the report did not show it, because the position counted as
"decided". Such cases have a list of their own now.

**Downloaded without asking.** The games for that exam are a file of 23 MB from
Lichess. The main chat fetched it and did not ask the owner first. It
should have. The file is used for the exam only, and the owner decides whether
it stays.

## 2026-12-24, the morning: the first network plays

**A near miss, and the rule held.** The matches ran by themselves,
one after the other. Tal 0.1.0 (495,088 bytes, no network) scored 75.5% against
Stockfish 19 set to 1800, then 69.5% against 2000. Those were 200 games each at
10+0.1, which means 10 seconds + 0.1 per move for each side. To pass a level it
needs more than 70%. It was one and a half points out of 200 short. The rule was
fixed before the first game so that a near miss is not argued away, and 2000 is
where the ladder stopped.

**Two search techniques passed quickly.** Null-move pruning needed 144 games and
late-move reductions 120, of at most 4,000 each. Both are code changes. Such a
test stops by itself when the evidence is strong enough. It was the first time
one ended with the real referee, so that ending was checked by hand: the referee
and our script agreed.

**The surprise: how much the network brought.** Our own research had guessed +50
to +170 Elo for a first network, and 3 chances in 4 that it passes its test at
all. The test could have taken 4,000 games. It was over after 208, in 42
minutes. A match of 400 games, also at 10+0.1, then gave +387 Elo (95% interval
+342 to +442) against the same program with the typed-in evaluation. Against
Stockfish 19 set to 2000, at the same time control, Tal scored 90.5% in 200
games, where version 0.1.0 had scored 69.5%. The program had 569,840 bytes and
the network 197,420. So the first trained network made Tal stronger, and that
gain comes from **training**, not from a code change.

Why it is so much more than the guess, nobody has measured. Two things are
known. A match against oneself flatters. Against Stockfish 19 set to 2000 (200
games each, at 10+0.1) the Elo difference went from +143 (95% interval +94 to
+198) to +392 (+324 to +490). That is a step of +248 (+162 to +358). And the
typed-in evaluation was a simple one to beat. It looks at every piece by itself.

**Not explained yet** (explained in the next entry but one). About once a game
the referee complains that Tal's move is not the first move of the last line
it printed: 423 times in 400 games of Tal against Tal. Our guess is that Tal
finds a better move in a last pass that the clock cuts short, and plays it
without printing it. The games are not affected, but the cause has not been
confirmed.

**Corrections.** Two scripts now work out the speed of a match from its saved
games. They showed that some sentences in `RESULTS.md` were wrong, or were
guesses that looked like measurements. The match at 1320 was called
"undisturbed", but both engines were slower in its first and last games.
"Roughly 10 Elo" for a difference in speed was a guess. The 20-game trial was
12.7% slower than the match after it, not "about 15%". Each is corrected in its
place. So is a wrong number in this journal, in the entry for the late evening
of 23 December. No result changed.

The same scripts show that the four levels of the ladder were not played under
the same conditions. Tal searched 5.68, 5.06, 6.64 and 6.68 million positions a
second at 1320, 1600, 1800 and 2000. The first two were played in the evening,
the others at night, apart from ten games.

**Lesson.** "Nothing else was running" is what we believed. The speed in the
saved games is what we measured. From now on the notes on a match quote the
measurement.

**A new goal.** Since this morning size counts as well. Every strength figure is
to stand next to the bytes of the program and of the network that played.

## 2026-12-24, the afternoon: a second look at the documents

An AI agent that had not written these documents checked them against the saved
games, the code and the programs. It had 13 findings. None was a wrong result.
But some sentences were wrong, and some figures came from no script of ours. The
ones to remember:

- **The game that was not cut off.** `RESULTS.md` and this journal said that the
  first pause of 23 December had cut off a game against Stockfish at 1800. The
  saved games show that it had ended in checkmate, and that Tal had won it. What
  the pause cut in two was the pair. The referee played both games of the pair
  again, and Tal won both.
- **A figure without an error margin.** Against Stockfish 19 set to 2000 the step
  from Tal 0.1.0 to Tal with the network was given as "roughly 250" Elo. It is
  +248 (95% interval +162 to +358). That compares 200 games of the one (495,088
  bytes) with 200 games of the other (569,840 bytes and a network of 197,420),
  all at 10+0.1. The new script `scripts/compare-matches.py` puts matches side
  by side and works this out.
- **Two programs with one name.** `builds/` holds three frozen programs, and
  `PLAYING.md` named only two. The third, `tal-v0.2-dev`, calls itself "Tal
  0.2.0-dev", just like the one that plays with the network. But it knows no
  networks, and it says nothing when it is given one.
- **A test that our checks never ran.** `scripts/report-match.py` can test
  itself, but `scripts/check.sh` did not ask it to. Now it does, and it checks
  the +248 and its margin against the saved games as well.

## 2026-12-24, the rest of the afternoon: faults found before they did harm

No match was played between noon and the evening. AI agents built the next
pieces, and for most of them another agent tried to break what the first had
made. What they found:

- **The odd warning is explained.** The referee complained about once a game that
  Tal played another move than the one on its last printed line. Tal looks one
  move deep, then two, then three, and printed a line only after a finished step.
  When the clock cut a step short, it could already have found a better move
  there, and played it without a word. An agent replayed 60 of those positions,
  and it happened in 5 of them. The moves were right. But the last line also left
  out all positions of the unfinished step (almost half of them in that test), so
  **every speed we wrote down so far is too low as well.** Tal now prints one last
  line. Builds up to `tal-p2r1` still have the old habit,
  so their speeds must not be compared with those of later builds.
- **The script for tonight's matches had two faults that would have spoiled the
  night.** One would have thrown finished matches away because of a new line in
  their record. The other would have stopped everything after a single crash. Both
  were mine (the main chat's), and both were found by an agent whose job was to
  break the script with a made-up referee.
- **A paused web page made Tal about 70 times weaker for good.** The new play page
  measures how fast the device is. If the page slept during that measurement, Tal
  took the device for a very slow one, looked at about 67,000 positions a move
  instead of 4 to 5 million, and never measured again. The page still said "Nothing held back".
  Found by the second agent, repaired, and tested with a pause of 210 seconds.
- **The teacher's scores had a flaw.** A chess position carries a counter for the
  50-move rule, and Stockfish lowers its scores as that counter rises. Tal's
  network cannot see the counter. Late in the count (80 single turns or more) the
  scores in the newest practice games were only about half as large as they should
  be. It matters more since the network plays the practice games itself (since today): 12% to 13% of those positions have a count of 20 or more, against 5% to
  6% before. Now Stockfish is told that the counter is 0. I then asked
  Stockfish again about 600 late positions of the first new batch. Half of the saved
  scores were within 0.6 points of 100 of the new answer, nine in ten within 2.7. In
  the last old batch it was 4.1 and 12.3. Networks 1 and 2 were trained on scores
  with this flaw.
- **A wrong conclusion, caught the same day.** A study said that the network's own
  practice games do a little harm in training. Its second reader found that this
  trial had been given only half as many different games as the others. With equally
  many games the harm was gone. What helps is more positions from more games.
- **Messages lost.** One run of the data program this morning wrote its messages
  nowhere, because the main chat started it without a log file. The data itself is
  complete, and each batch has its own record.

**Faster, with exactly the same play.** One agent made the listing of moves, the
sliding pieces and the arithmetic of the network quicker. On a busy laptop Tal
looked at about 22% more positions per processor tick without the network and at
about 25% more with it. That is about a fifth less work for the same positions.
(The message of the merge in git says "a quarter less". That is wrong.) It has to
be measured again on a quiet laptop. That the play is the same was checked in two
ways: the two `bench` totals, and 1,228 searches in which the new program and
`tal-p2r1` printed the same scores, the same counts and the same moves.

**A second network** was trained on 10.1 million positions
(the first had 6.9 million). On positions that neither has seen, its loss is about 7% lower (the
loss measures how far the scores are from Stockfish's). That says nothing about
strength yet. Its match decides.

**Lesson.** The one who builds a thing tests what he thought of. Every one of these
faults was found by somebody else, or by looking at old records with a new
question.

## 2026-12-24, the evening: Tal goes public

Tal is on GitHub now, where everybody can read it: https://github.com/WesMcLennan/tal.

**What was published is a translation.** The working copy of the project holds more than
the engine: plans, research notes, instructions for the AI agents, and a status file that
is rewritten many times a day. Some of it mentions private things, and none of it helps a
reader. So a small program made the public history from the working one, commit by commit:
the same changes in the same order, without those files, with every time in UTC, and with
GitHub's private address in place of an email address. A commit that had touched nothing
but the left-out files disappears. All of this gives every commit a new ID. Match records
from before quote the old ones, so `docs/commit-ids.txt` lists old and new side by side.

**Readers who had not written it.** Before anything went up, a program searched every
version of every file for private details, and two AI agents read the copy. One read it
like a stranger who is looking for such details. The other checked every claim of the
new README against the records. The first found that clock times in the text were local,
next to saved games in UTC, and the difference says roughly where the laptop stands. The
second found that the steps for testing a change did not work in a fresh copy: they left
out the frozen build that a match plays with. It also asked for a sentence the README did
not have. Stockfish, the opponent in our matches, scored the positions the network
learned from as well, so it is not a fully independent judge.

**The first run on other computers.** Until today Tal had only ever run on one laptop.
GitHub built it on Linux and on Windows, and on both of them `bench` visited 236,965,677
positions, the number from the Mac down to the last digit. That is what the number is
for. If it ever differs somewhere, the search does something else there.

**A new name the same evening.** The account that holds the project was renamed right
after the publication. Old links are forwarded. The commits that were already public keep
the first name inside them, because changing that would have meant publishing the whole
history a second time.

**Lesson.** Notes for yourself and records for others are easy to keep apart on the first
day and hard to separate afterwards. A record that will be published one day is best
written as if it already were.

## 2026-12-24, late: the play page gets a face

The page worked, and it looked like what it was: a row of five buttons for the level,
four more with words on them, and boxes around everything. The request was plain: fewer
buttons, a slider, pictures where words were, a typeface with some character, and the
maker's name at the bottom.

**What changed.** The five level buttons are one slider with five stops. Its name stands
beside it in large letters, and the text under it still says exactly what Tal leaves out on
that level. Undo and flip are round buttons with a picture. A new game is started with a
king: the white one on a dark square, the black one on a light square. In the middle of
a game it still takes two presses, and the words beside the kings ask "Give up?" after
the first. The moves and the slider stand beside the board with no boxes around them.

**The typeface.** The page must not fetch anything, and a typeface inside the file would
have cost bytes. So it names typefaces that are already on most computers: a serif with
thick and thin strokes for the name and the big words, a plain one for the rest. On a
computer that has neither, the page falls back to what is there.

**One rule of the build had to learn something.** The build refuses a page that loads
anything from the internet, and it took the new link to the source code for that. A link
only goes somewhere when a reader presses it. The rule now knows the difference.

**Tests.** Two new ones: the slider sets the level, shows its name and is remembered with
the game, and a new game in the middle of a game needs its second press.

**Online.** The page now has an address: <https://wesmclennan.github.io/tal/>. GitHub
builds it from the source whenever something the page is made of changes, and serves
the one file. The first build there took 25 seconds. The file came out 136 bytes
smaller than the one built on the Mac, because the compiler for Linux and the one for
the Mac do not produce the same WebAssembly down to the byte. A move played on the
online page got its answer, and the slider, undo, flip and the two presses for a new
game did what they do at home.

## 2026-12-24, the end of the day: what Elo is "Easy"?

The play page has five levels. Four of them are weakened on purpose, each by a recipe:
how far it looks, how often it forgets to check the reply, how much it misjudges a
move. The question that came up was the obvious one: what Elo is "Easy"? Nobody knew.
The levels had been set by what they give away, and none of them had ever played a
match.

**A plan before the first game.** Now there is a small program that plays exactly like
a level of the page, with the page's own code, so that a referee can let it play. The
plan for measuring the levels is at the end of `matches/README.md` and was saved before
any game. Stockfish's strength dial goes no lower than 1320, and some of the levels may
be far weaker. So each level plays the next one down, and only the upper end plays
Stockfish. It is like measuring a deep well with several sticks tied together: every
knot adds some error. The plan says so, and so will the words on the page. No level has
played yet.

**Every piece got a second reader.** The work of the afternoon was handed, piece by
piece, to a reader whose only job was to break it. What they found:

- **A rule that nobody used.** The data program had learned to leave out old positions
  whose scores the 50-move rule had spoiled. But the script that prepares a training
  called an older, frozen copy of that program. The old copy does not know the rule,
  and says nothing. The next network would have been trained on the spoiled scores
  without anybody noticing. Now the script refuses programs and data that are too old.
  A change is only finished when the script that is really run uses it.
- **The same network in half the bytes.** Nearly every number of the network fits into
  one byte instead of two. The few others get a mark and stand in full in a list at the
  end of the file. Nothing is rounded. Together with a leaner build of the program,
  program and network went from 784,572 to 547,708 bytes, and Tal looks at exactly the
  same positions. The reader changed every single bit of the small file in turn,
  763,360 tries, and Tal refused every one. The same reader found a hole in one of
  our own rules: "the same network is never tested twice" could be got around by handing in the
  small file of a network under a new number. The scripts now know which files are the
  same network. The files in `nets/` are still the big ones; only the play page uses a
  small one so far.
- **The plan for the next search steps.** Before any game of the three v0.3 steps, a
  reader took their scripts apart and found 13 weak points. The worst: an illegal move
  in a disturbed match was forgotten as soon as the replay was clean, so a technique
  with a proven bug could have been switched on. Six deliberate breakages had passed
  all 19 tests. All 13 points are repaired, and 18 of 18 breakages are now noticed.
  Another thing learned there: Tal hardly ever loses on time, so counting such losses
  cannot show a slow computer. On the disturbed evening of 23 December its slowest block
  of 20 games was 55% slower than its fastest, and it lost no game on time. Now the
  speed counts too.
- **The levels.** Eleven faults before any game. The two worst: the words for the page
  did not say that the number depends on the version of Stockfish and on the thinking
  time, and nobody would have noticed if a level had changed after it was measured.
  Once the page shows a number, a test plays the first four games of every match
  again and fails if a level would choose another move.
- **The new play page.** Twenty faults in a page that had looked finished. A finger
  that scrolled the page and happened to start on the slider changed the strength. In a
  low window two buttons fell off the screen. A browser that cannot run Tal was shown a
  board and buttons that did nothing. Nineteen are repaired, and the page's tests went
  from 22 to 29.

**Two pieces wait on their branches.** A technique called correction history is written
and switched off. Its reader put 54 faults into it, one at a time, and seven got past
every test. Four of those were in one rule: a search that was cut short must teach
nothing. The test used a position whose score is 0, and a search cut short also answers
0, so there was nothing to notice. The code was right, the test was not. The gain it
had shown on saved games also shrank when somebody counted again, from 6% to about 4%,
and to about 2% with Stockfish as the judge. So little is expected of it. The other
piece is a better shape for the network, with eight sets of last weights picked by the
number of pieces, and the board mirrored so that a side's own king always stands on
the same half. It copies Stockfish's scores about 6% better on positions it never saw.
No game has been played with either.

**Lessons.** A test is only worth something if it can fail. To find out, put a mistake
into the code on purpose and see whether a test complains. And a check must not use
the code that it checks. If you copy a phone number wrongly and then compare it with
your own copy, it looks right. You have to look at the original again.
