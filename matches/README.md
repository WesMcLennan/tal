# Match settings

One file per match. Each is saved to git **before** the match is played, and
`scripts/run-match.sh` refuses to run a settings file that is not committed.
That is what stops settings being adjusted after seeing how a match went.
The same goes for every neural network that plays: its file must be committed
first, byte for byte.

## Rules that apply to every match

- Both engines get the same time control, one thread and 32 MB of hash
  memory.
- Openings come from `openings/8moves_v3.pgn`, picked at random with the
  seed in the settings file. Every opening is played twice with colours
  swapped.
- Two games run at once (this laptop has two fast processor cores).
- No adjudication: every game is played until checkmate or a draw under the
  rules. The referee does not stop games early.
- A crashed engine is restarted and loses that game. Crashes, illegal moves
  and losses on time are always reported.

## The plan for Tal v0.1.0 (fixed on 23 December 2026, before any game)

1. **Feature checks** (`features-*.conf`): the same Tal program with search
   techniques switched off, to measure what each technique is worth. 60 quick
   games each (5 seconds + 0.05 per move). These are small matches with wide
   error margins. They show direction, not precise size.
2. **Trial** (`trial-sf1320.conf`): 20 games against Stockfish 19 set to 1320,
   only to confirm a match runs cleanly.
3. **The ladder** (`ladder-sf*-fast.conf`): 200 games (100 openings) at
   10 seconds + 0.1 per move against Stockfish 19 set to 1320. If Tal scores
   more than 70%, the same 200 games against 1600, then 1800, then 2000,
   stopping at the first level where Tal scores 70% or less. All levels use
   the same seed, so the same 100 openings.

   Why: a lopsided match cannot measure a strength gap precisely. Stepping up
   finds the level where the two are close, which is where the measurement
   means something.
4. **Slow confirmation** (`slow-sf*.conf`): 60 games at 60 seconds + 0.6 per
   move against the last ladder level played. Stockfish's strength dial was
   tuned at slow time controls, so this checks whether the fast result holds.

`scripts/run-ladder.sh` carries out steps 3 and 4 by exactly these rules.

## The plan for Tal v0.2 search steps (fixed on 23 December 2026, before any game)

Five search techniques were written after v0.1.0. Each is behind a switch
and is **off** unless a match shows that it helps. `scripts/run-v02-steps.sh`
carries out this plan exactly.

0. **Self-check** (`v0.2-step0-selfcheck.conf`): the development build with
   every new switch off against frozen v0.1.0, 400 games. They should be
   equal. If the 95% interval does not include zero, or any game ends in a
   crash or illegal move, stop and fix the setup first.
1. Null-move pruning (`UseNullMove`)
2. Late-move reductions with principal variation search
   (`UseLateMoveReductions`). These two are one step, declared in advance,
   because the second does little without the first.
3. Reverse futility pruning (`UseReverseFutility`)
4. Aspiration windows (`UseAspiration`)
5. Static exchange evaluation (`UseSee`)

Rules for steps 1 to 5:

- **Same program on both sides.** One build plays itself: the new technique
  on against the new technique off. Techniques that passed earlier steps are
  on for both. So the technique under test is the only difference.
- **Sequential test (SPRT)**, settings
  `elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic`. After every pair of
  games (one opening, both colours) the referee asks whether the results
  look more like "no gain" or "a gain of 20 Elo", and stops when the
  evidence is strong either way. At most 4,000 games. `model=logistic` means
  the 20 is ordinary Elo, the same scale as everywhere else in this project.
- **Pass means pass.** Only a PASS, with no crash or illegal move by either
  side, switches a technique on. FAIL or running out of games leaves it off,
  and the result is recorded all the same. A loss on time counts as an
  ordinary loss for whoever ran out of time and is listed in the summary.
- The verdict is read from the referee's evidence score (LLR) against its
  limits by `scripts/summarize-match.py`, not from the referee's closing
  sentence, which can be wrong when the games run out.
- 8 seconds + 0.08 per move, a new opening seed for each step (301 to 305).
- If step 2 does not pass, stop: step 3 builds on it, and a failure there
  more likely means a bug than a bad idea.
- The numbers inside each technique (depths, margins) were chosen once from
  common practice and are in `search.rs`. They are not adjusted to make a
  test pass. At most one corrected retry per technique, and only for a real
  bug, with the first result kept on record.
- An SPRT says yes or no. Its Elo figure is not quoted as the size of the
  gain, because a test that stops when convinced tends to stop on a lucky
  run.

Afterwards, the passed techniques become the defaults of Tal v0.2.0, which
then replays the Stockfish ladder (same seed and openings as v0.1.0) to
confirm the gain against a different opponent. Two versions of one engine
share blind spots, so self-play alone can exaggerate.

The settings file for each step is written by the script just before its
match, because it depends on which earlier steps passed. It is committed
before the first game like every other.

**Amended on 24 December 2026, after steps 0 to 2 and before any game of
steps 3 to 5.** Steps 3 to 5 are not played in the form described here. They
are played with the network on both sides, in the order 3, 5, 4, under "The
plan for the search steps on top of the network" below, which also says why.
`scripts/run-v02-steps.sh` now ends after step 2.

## The plan for Phase 2, round 1: does training make Tal stronger?

Fixed on 23 December 2026, before any network had been trained, and before
the training data had even been downloaded. `scripts/run-net-experiment.sh`
carries out this plan exactly. The design of the network and its training is
in `docs/phase2-design.md`.

**What is compared.** One program playing itself: with a trained network as
its evaluation, against the same program with the hand-typed evaluation. Same
search (the v0.1.0 search, every later switch off), same time, same memory.
The network is the only difference, so any gain is labelled **training**.

The program is a frozen build of the Phase 2 code. Before it plays, its
`bench` total with no network loaded must equal v0.1.0's (236,965,677
positions), which shows the search itself is unchanged.

**An attempt** is one network file that plays a recorded game. Attempts are
numbered from 1 and every one is listed in `nets/README.md` with its data,
settings, seed and result, including the failures. The script refuses a
network whose checksum is not in that list, and refuses to test the same
network twice.

For attempt number N:

1. **Trial** (`net-aN-trial`): 20 games, only to confirm that a match with a
   network runs cleanly. Its score decides nothing. If there is a crash, an
   illegal move, or a loss on time by the side using the network, stop and
   find the cause before going on.
2. **Test** (`net-aN-sprt`): a sequential test (SPRT, explained in the v0.2
   plan above) with settings
   `elo0=0 elo1=10 alpha=0.05 beta=0.05 model=logistic`, at most 4,000 games.
3. **Only after a PASS**, two fixed-length matches:
   - **Confirmation** (`net-aN-confirm`): 400 games against the hand-typed
     evaluation. This gives the Elo figure. We say "training made Tal
     stronger" only if the whole 95% interval is above zero.
   - **Outside check** (`net-aN-vs-sf19-eloL-fast`): 200 games against
     Stockfish 19 at the last level L that the v0.1.0 ladder reached, with
     that match's exact settings, seed and openings, so the two results can
     be put side by side.

All four are played at 10 seconds + 0.1 per move, and follow the rules at the
top of this file. Seeds: trial `1000*N + 1`, test `1000*N + 2`, confirmation
`1000*N + 3`; the outside check uses the ladder's seed.

**Keep or discard, decided in advance:**

- **Kept:** the test says PASS, with no crash or illegal move by either side
  and no loss on time by the side using the network.
- **Not kept:** the test says FAIL, or the games run out (that is "not shown
  to be better", and the hand-typed evaluation stays).
- A PASS with a crash, illegal move, or a loss on time by the network side
  is **held**: nothing is switched on until the cause is found and written
  up.
- Never rerun the same network hoping for a better draw of luck. A changed
  network is a new attempt with a new number. At a 5% error rate, twenty
  useless attempts would produce about one false PASS, so the number of
  attempts is always reported next to any PASS.
- The test's own Elo figure is not quoted as the size of the gain, because a
  test that stops when convinced tends to stop on a lucky run. The
  confirmation match gives the figure.

**What may be chosen by looking, and what may not.** Training settings and
the choice between candidate networks may be decided by **validation loss**
(how well a network predicts the teacher's scores on positions it never
trained on), before any game. Nothing may be chosen by looking at game
results, except through a numbered attempt under the rules above.

**If the network is not kept:** a diagnostic match with an equal number of
*positions searched* per move, instead of equal time, shows why. Winning that
means the network judges positions better but runs too slowly. Losing it
points at the data, the training or a bug. This is a diagnosis, not a second
chance: it changes no verdict.

**Honest limits, known in advance:**

- Both sides are the same engine, so they share blind spots. That is why the
  outside check against Stockfish exists.
- The test openings are kept out of the training data (see the block-list in
  `docs/phase2-design.md`), but they are ordinary openings, so the training
  data certainly contains positions that arise *after* them.
- The network's teacher is Stockfish. A gain here means "Tal copied a strong
  teacher's judgement well enough to play better", which is **supervised
  learning**. It is not yet Tal improving from its own games.

### Notes added on 24 December 2026

Added before any network had been trained for a match. They explain the plan
above and change none of its rules.

- **Where the training data comes from.** The plan speaks of data that had not
  been downloaded yet, a large file of scored positions from the chess site
  Lichess. It was not downloaded. Round 1 uses the source that
  `docs/phase2-design.md` had named as the fallback: positions from Tal's own
  games, scored by Stockfish 19. It is still supervised learning. The network
  copies Stockfish's scores, and who won the games is not used.
- **"Positions it never trained on"** means whole batches of games that are not
  part of the training data. Two positions of one game are nearly copies of each
  other, so holding back single positions would make the validation loss look
  better than it is.
- **The `bench` total** is checked by `scripts/run-net-experiment.sh` itself. If
  it is not v0.1.0's, no match starts.

- **Added by the main chat on 24 December 2026, before the first game of any
  network.** An audit of the scripts that night found points the plan leaves
  open. These notes make the plan's reading stricter or clearer. None makes a
  pass easier.
  - *The teacher is also the outside opponent.* The last match of an attempt is
    played against Stockfish 19, which also gave the training scores. So it is
    not a wholly independent judge of the network.
  - *Which interval counts.* Where two 95% intervals are printed for a match
    (the referee's and our script's), the more cautious one, with the lower
    lower end, decides whether "training made Tal stronger" may be said.
  - *Words for a test that runs out.* If the 4,000 games are used up without a
    decision, the result is "not shown to be better": never "no better" and
    never "worse". With so few games a network that is really 10 Elo better
    passes only about 4 times in 10 (simulations in the audit), so a miss is
    weak evidence.
  - *Kept is not shown.* "Kept" means the sequential test said PASS and was
    clean. Only the confirmation match's interval allows the sentence "training
    made Tal stronger".
  - *An attempt that ends without a verdict* (an unclean trial, a held PASS, a
    spoiled match) stays without one. Whether the same network may then be
    tested again under a new number is NOT decided here. The auditors' proposal
    is saved as `docs/proposals/plan-open-points-2026-12-24.patch` for the
    owner. Until that is decided, such a network does not play again.
  - *How attempt 1's network was chosen* is written in `nets/README.md`: three
    training runs, lowest validation loss, fixed before any game.
- **Order of play on the night of 24 December 2026.** The remaining fast ladder
  levels of v0.1.0 first, then v0.2 steps 0 to 2, then the network's attempt 1,
  then the slow ladder match, then v0.2 steps 3 to 5
  (`scripts/run-night-chain.sh`). The order is not a match setting: every
  match uses its own frozen builds, its own seed and the same test openings.
  That night ended in the morning of the 24th. What had not been played by
  then, the slow ladder match and v0.2 steps 3 to 5, has its place in the plan
  below.

## The plan for the search steps on top of the network (fixed on 24 December 2026, before any of these games)

Written after v0.2 steps 0 to 2 and network attempt 1 had been played and
their results were known, and before any game listed here.
`scripts/run-v02-net.sh` carries out this plan exactly.

**Where things stand.** Null-move pruning and late-move reductions each
passed their test with the hand-typed evaluation. The first network passed
its test with the old search. The two have never played together. Steps 3 to
5 of the v0.2 plan above have not been played.

**What changes from the v0.2 plan, and why.** That plan tested every
technique with the hand-typed evaluation, the only one there was. The
network is Tal's evaluation now, and its scores are on a different scale
from the hand-typed ones. Some of the techniques compare scores with fixed
limits, so a pass with the hand-typed evaluation would have to be tested
again with the network. To spend the laptop's hours once and not twice:

- Steps 3 to 5 are played **with the network on both sides**. Their
  hand-typed versions in the plan above are not played.
- Their order becomes 3, 5, 4. Aspiration windows (step 4) are the least
  likely to pass, and a test of a small gain can use all 4,000 games, about
  12 hours. It goes last so that it cannot hold up the others.
- A test the old plan did not have comes first: the join.

Nothing here tests the network again. In the join and the three steps both
sides have the same kept network (attempt 1, `nets/tal-r1-a1.talnet`) in the
same frozen program (`builds/tal-p2r1`), so a gain found there is a **code
change**. In the candidate's ladder only Tal has them. If the join passed, a
difference between that ladder and the one of v0.1.0 comes from **training**
and **code change** together, and these matches do not tell the two apart.

**J. The join** (`v0.2-net-join`): null-move pruning and late-move
reductions both on, against both off. One test for the two together: a pass
says that together they help, not that each of them does.

**Step 3, reverse futility pruning** (`v0.2-net-step3-rfp`), then **step 5,
static exchange evaluation** (`v0.2-net-step5-see`), then **step 4,
aspiration windows** (`v0.2-net-step4-aspiration`): the technique on against
the technique off, with everything that passed before it on for both sides.

Rules for the join and the three steps: those of the v0.2 plan above,
unchanged. The same program on both sides; a sequential test with
`elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic`, at most 4,000 games;
8 seconds + 0.08 per move; pass means pass; the numbers inside a technique
are not adjusted to make a test pass; the test's own Elo figure is not
quoted as the size of a gain. Seeds: 306 for the join, and 303, 305 and 304
for the steps (their numbers in the v0.2 plan).

- If the join does not pass, the three steps are not played. A failure there
  more likely means a bug, or a search that does not fit the network, than a
  bad idea, and that has to be understood first.
- The limits inside the techniques were chosen for the hand-typed scores. If
  a step fails here, that is its recorded result. A limit rescaled for the
  network's scores would be a new, numbered attempt with its own test, and
  its reason is written down before it plays.

**The ladder for the candidate** (`v0.2c-vs-sf19-elo*-fast`). The candidate
is the frozen program with the network and, if the join passed, the two
joined techniques on. Nothing else is on, whatever passes later. It plays
the v0.1.0 ladder's match (200 games at 10 seconds + 0.1 per move, the same
seed and openings) against Stockfish 19 set to 2200, then 2400, 2600, 2800
and 3000, going up only after a score above 70%, as before.

- Why it starts at 2200: the network alone already scored 90.5% at 2000, and
  a lopsided match measures little.
- The ladder is played right after the join and before the three steps, so
  that a long test cannot hold up the measurement. A later version with more
  techniques gets its own ladder.
- Honest limits, as before: the number on Stockfish's dial is not a rating,
  and Stockfish was the network's teacher.

**Order of play** (`scripts/run-evening-queue.sh`): the join, the candidate's
ladder, the pair at 2200 (see below), step 3, step 5, the slow match that the
v0.1.0 plan still owes, then step 4. The order is not a match setting: every
match uses its own frozen builds, its own seed and the same test openings.

**Decided on 24 December 2026 after an independent review of this plan,
before its first game.** The reviewer found points on which the plan was
silent. Each is settled here, so that nothing has to be decided after a
result is known.

- **The pair at 2200** (`net-a1-vs-sf19-elo2200-fast`). The v0.2 plan
  promised to confirm the search gain against a different opponent. The
  candidate's ladder starts at 2200, where nothing else has played, so by
  itself it only places the candidate. So, if the join passed, one more
  match is played right after the ladder: the same program and network with
  **no** technique on, against Stockfish 19 at 2200, with the ladder's
  settings, seed and openings. The two results at 2200 then differ only in
  the two joined techniques. With 200 games each the margins are wide: both
  results are reported with their intervals, and nothing is claimed beyond
  them. If the join did not pass, the candidate is the network alone, the
  ladder's own match at 2200 is that match, and this one is not played.
- **A pass with a crash or an illegal move** switches nothing on (the v0.2
  rule). The later steps are played with that technique off. Its cause is
  found before the technique is tested again.
- **A pass whose count of games does not agree with the referee's** is
  held, and nothing that depends on it is played until somebody has looked
  at the match. It is accepted as a pass only if all of this is true: the
  match was interrupted and carried on at least once; the two counts differ
  by no more than four games for each interruption (the referee can skip an
  opening and play another twice when it carries on); and there was no crash
  and no illegal move. Otherwise the match has no result.
- **A match with no result** (it ended before a decision and before its last
  game and cannot be carried on, or its record says that another program or
  network played than the plan names, or its files are damaged) is played
  again from the start under its name with `-replay` added and its seed plus
  1000. Both are listed. Until then, whatever depends on it waits.
- **A disturbed ladder match.** During a match nothing else may run on the
  laptop. What can be measured afterwards is Stockfish losing on time: in
  the quiet ladder matches so far it lost 0 to 2 of 200 games on time, in
  the disturbed one of 23 December 17. So a match against Stockfish in which
  Stockfish loses more than 4 games on time, or crashes, is **disturbed**.
  It is listed with its score but does not decide whether the ladder goes
  up. The ladder stops there, and the match is played once more under its
  name with `-replay` added, with the same settings and seed. The replay
  counts, whatever its score. If the replay is disturbed too, the ladder
  stops and waits until the cause is found. This holds for the pair at 2200
  too.
- **A crash or an illegal move by Tal in a match against Stockfish** is a
  loss, as the referee scores it. The match counts and the crash is
  reported with its result.
- **How often a technique may be tested.** Twice at most: the test planned
  here, and one more if its reason is written down before it plays (a real
  bug fixed, or a limit rescaled for the network's scores, as said above).
  Every PASS is reported with the number of tests that technique had.
- **Four tests, one honest limit.** The join and the three steps are four
  sequential tests. Each has a 5% chance of passing a technique that does
  nothing. If none of the four helped at all, the chance that at least one
  of them passes anyway is about 19%. Every PASS is reported next to the
  number of tests in this plan.

## The plan for Phase 2, round 2: is a new network better than the kept one?

Fixed on 24 December 2026 at 19:24 (the time of its commit), before any network of round 2 was
trained. Round 1's results were known (attempt 1 is kept). None of the games
of the plan above had been played.

**What is compared.** One frozen program playing itself: with the new network
as its evaluation, against the same program with the **kept network** (today
that is attempt 1, `nets/tal-r1-a1.talnet`). The search is the same on both
sides: that of the candidate in the plan above, which is the program
`builds/tal-p2r1` with the two joined techniques on if the join passed, and
nothing else. So the join is played first. The network is the only
difference, and a gain is labelled **training**.

**Where a new network comes from**, decided now:

- The same shape and the same trainer as attempt 1: `(768 -> 128) x 2 -> 1`,
  trained on Stockfish's scores alone (supervised learning).
- More positions: every finished batch of Tal's own games that is on the
  laptop when training starts, scored by Stockfish 19 at depth 6 or 8. Up to
  24 December 19:21 the games in those batches were played with the
  hand-typed evaluation; from then on Tal plays them with the kept network
  (files `sf6-net-seed*.bin`). Stockfish gives the scores in both. The test
  openings stay out by the block-list, as before.
- The same two batches as in round 1 (`sf8-seed1014`, `sf8-seed1015`) are
  kept out of training to measure the validation loss, so the figure can be
  put beside attempt 1's.
- Three training runs, which differ only in this: (1) attempt 1's settings,
  20 passes with batch 4,096; (2) 30 passes with batch 4,096; (3) 20 passes
  with batch 8,192. The run with the lowest validation loss after its last
  pass plays as the next attempt. The other two do not play. This is chosen
  before any game and written into `nets/README.md` with all three figures.
  `scripts/train-round2.sh` does exactly this.

**The matches of attempt N** (N from 2 up) are those of round 1, with the
kept network where round 1 had the hand-typed evaluation:

1. **Trial** (`net-aN-trial`): 20 games. Its score decides nothing. With a
   crash, an illegal move, or a loss on time by the side with the new
   network: stop and find the cause.
2. **Test** (`net-aN-sprt`): sequential test,
   `elo0=0 elo1=10 alpha=0.05 beta=0.05 model=logistic`, at most 4,000 games.
3. **Only after a PASS:**
   - **Confirmation** (`net-aN-confirm`): 400 games against the kept
     network. This gives the Elo figure. We say "the new network made Tal
     stronger" only if the whole 95% interval is above zero (the more
     cautious interval where two are printed).
   - **Outside check** (`net-aN-vs-sf19-eloL-fast`): 200 games against
     Stockfish 19 at the level L where the candidate's ladder stopped, with
     that match's settings, seed and openings. The candidate's result at L
     and this one then differ only in the network.

All at 10 seconds + 0.1 per move, under the rules at the top of this file.
Seeds as in round 1: `1000*N + 1`, `+ 2`, `+ 3`; the outside check uses the
ladder's seed.

`scripts/run-net-round2.sh N` plays the matches of attempt N by these rules.

**Keep or discard:** the rules of round 1, word for word, with "the kept
network stays" where they say that the hand-typed evaluation stays. A new
network that is kept becomes the kept network: later attempts play against
it. Every attempt is listed in `nets/README.md`, and a PASS is never
reported without the number of attempts.

**What this does not change.** The search steps of the plan above name
attempt 1's network and are played with it on both sides, whether or not a
newer network has been kept by then. They test search techniques, not
networks.

**Honest limits**, besides those of round 1: the new positions come from
games Tal played with its own network, but the scores are still
Stockfish's. That is still supervised learning. It is not yet Tal improving
from the results of its own games. And if a second network passes, we will
not know how much of the gain comes from more positions and how much from
who played the games: both changed together.

**Added on 24 December 2026 at 20:35 (commit `2a1692b`), still before any
network of round 2 was trained.** (The training script had been tried at 19:25 on five
batches, about a tenth of the data, to see that it runs. Those trial networks
were deleted and their loss, 0.00805, says nothing about the real one.)

- **A network that does not fit the teacher better does not play.** A test
  can take the laptop 14 hours. If the chosen run's validation loss with the
  weights that would play is not lower than attempt 1's on the same
  positions (0.00584), the attempt is listed in `nets/README.md` as "not
  played", and no game is spent on it.
- **The outside check needs the ladder's last level.** That is the last
  level the candidate's ladder played: the first one where it did not score
  above 70%, or 3000. If the ladder is waiting (for a look, or for a
  replay), the outside check waits too.
- **The same holds for round 2 as for the search steps**: a pass with a
  crash or an illegal move is not a pass, a pass with a count that does not
  agree is held, a match with no result is replayed, and a disturbed match
  against Stockfish is replayed, all as decided in the plan above.
- If the join is waiting for a look, nobody knows the candidate's search,
  and round 2 waits.

**Added in the evening of 24 December 2026, before the first game of any
network of round 2.** Since today a network can be stored in two files, a big
and a small one, with different fingerprints (`docs/phase2-design.md`, section
3.5). Tal plays the same moves with either. So **both files are one network and
one attempt**, in this round and in every other: a network that has played as
one of them is never tested again as the other. Both are listed in
`nets/README.md` before either of them plays. The scripts look for both, and
refuse a network whose two files are not listed. This makes no pass easier.

**Order of play from the evening of 24 December 2026:** the join, the
candidate's ladder, the pair at 2200, the matches of attempt 2 if its
network is ready, step 3, step 5, the slow match that the v0.1.0 plan still
owes, step 4. This replaces the order given at the end of the plan above.
The order is not a match setting. `scripts/run-evening-queue.sh` plays in this
order.

## The plan for the v0.3 search steps (fixed on <date and time of the commit>, before any of these games)

Three more search techniques were written on 24 December 2026. Each is
behind a switch and is **off** unless a match shows that it helps. What they
do, and the reason for every number in them, is in
`docs/v0.3-search-steps.md`. `scripts/run-v03-steps.sh` carries out this
plan. What it leaves to a person is listed after the rules.

They are played after the join, step 3 and step 5 of "The plan for the
search steps on top of the network". Step 4 of that plan (aspiration
windows) may come before or after them. If the join did not pass, none of
them is played: two of the three need late-move reductions, and all three
were measured with them on.

0. **A check without games.** The program is a new frozen build,
   `builds/tal-v0.3-dev`, because the older ones do not have these switches.
   Its fingerprint (sha256) stands in one place, `V03_BUILD_SHA` in
   `scripts/net-common.sh`, and no other program plays. Before the first game
   its `bench` must give exactly the same totals as `builds/tal-p2r1`: without
   a network and with every newer switch off (236,965,677), and with the kept
   network and the techniques on that have passed. (`bench` searches twelve
   fixed positions and counts how many positions it looked at.) Equal totals
   mean that both programs search in the same way. If one differs, nothing is
   played. The script does not begin either while the heading of this plan has
   no date, or while this file or one of the scripts that carry it out is not
   in git as it is.
1. Skipping hopeless moves (`v0.3-step1-hopeless`, switch
   `UseHopelessMoves`). Three rules are one step, declared in advance,
   because they cover for each other. A pass says that together they help,
   not that each of them does.
2. The better history table (`v0.3-step2-history`, switch
   `UseBetterHistory`). Failed moves lose points, and the table is kept
   between moves. These two are one step, declared in advance.
3. Better use of the clock (`v0.3-step3-clock`, switch `UseBetterClock`).

Rules for steps 1 to 3:

- **Same program and same network on both sides.** One build plays itself:
  the new technique on against the new technique off. Every technique that
  has passed when the settings of a step are written is on for both. So the
  technique under test is the only difference, and a gain is a **code
  change**. The settings name all eight switches, on or off.
- **Which network.** The one that is kept when the settings of step 1 are
  written, and it stays the same for all three steps and for the ladder. The
  verdict of round 2 (`results/net-a2-verdict.txt`) says which one that is:
  attempt 2's network if its test kept it, and otherwise attempt 1's. That
  holds as well if attempt 2 ended without a verdict, for whatever reason: its
  trial was not clean, its PASS is held, or its test had no result. Nothing
  has been shown for its network then, and the log says so. Only while attempt
  2 has begun and nothing is written down about its end, nobody knows, and
  step 1 waits. A later attempt is treated in the same way.
- **Sequential test (SPRT)** as in the v0.2 plan, with the same settings:
  `elo0=0 elo1=20 alpha=0.05 beta=0.05 model=logistic`, at most 4,000 games.
- **Pass means pass.** Only a PASS, with no crash or illegal move by either
  side, switches a technique on. FAIL or running out of games leaves it off,
  and the result is recorded all the same.
- **A disturbed match.** The side without the new technique is the same
  program as before. So what goes wrong there shows whether the laptop was
  quiet. The match was disturbed if one of these is true of that side:
  - it lost more than 4 games in all, on time or by a crash;
  - it was slow. `scripts/report-match.py` works out from the saved games how
    many positions per second it looked at, in every block of 20 games. It was
    slow if in more than one in ten of these blocks it was more than 20%
    slower than in its fastest block.

  The second sign is there because Tal hardly ever loses on time. On the
  disturbed evening of 23 December 2026 it did not once, although in one block
  it was 55% slower than in its fastest. In the ten quiet matches played
  before this plan, no block was more than 11% slower than the fastest. (If
  the laptop is equally slow from the first game to the last, this sign does
  not show it.)

  Such a match decides nothing, whatever it says. It is played once more under
  its name with `-replay` added, with the same settings and seed, like a match
  against Stockfish. The replay counts, whatever its result.
- **A match with no result.** It ended without a decision and before its last
  game, or it is spoiled (see "Matches with a neural network"), or it says
  PASS but the count of its games is wrong in a way that no interruption
  explains (that rule is in the plan for the search steps on top of the
  network). It decides nothing either, and is played once more too, under its
  name with `-replay` added, but with 1000 added to its seed. A match that was
  disturbed and has no result counts as disturbed.
- **One replay, not more.** If the replay decides nothing either, everything
  after it waits until the cause is found.
- **What a match has shown is not forgotten because it is played once more.**
  A busy laptop can explain a loss on time. It cannot explain an illegal move,
  and a crash needs a cause of its own. So if there was an illegal move by
  either side in the first match, or a crash of the side with the new
  technique, a PASS of the replay is **held**: the technique stays off until
  the cause is found. The same holds in step 3 if the clock had run down (less
  than 0.22 seconds, see the next rule) in a first match that has no result.
  In a disturbed match that proves nothing, because every move can take longer
  than planned there. Then the log only names it.
- **Losses on time.** A loss on time counts as an ordinary loss for whoever
  ran out of time. The summary lists those of both sides. Step 3 changes
  the clock rule itself, so there one more rule holds for the side with the
  new one. What decides is how much time that side had left when it began
  the move that came too late: the time used for that move less the overrun.
  Both numbers are in the last comment of the game in `games.pgn`. (If no
  answer came at all, the referee ends the game 0.1 seconds after the time
  was up, and the late move is not in the game. Then it is the time left
  after that side's move before.) `scripts/summarize-match.py` works this out
  for every loss on time.
  - **Less than 0.22 seconds, even once:** the new rule had let the clock
    run down into the time that it is meant to keep back. A PASS is **held**
    and never counts later: the rule counts as faulty, and its switch stays
    off. The cause is found and written up. A repaired rule is a new test,
    the second and last of this technique, with a line of its own in this
    plan before it plays.
  - **0.22 seconds or more, every time:** the rule had kept its reserve, and
    the answer came at least 0.2 seconds after the limit that Tal had set
    itself. A PASS is held until Tal has been given each of those positions
    again, 100 times, with the same time on the clock. The script does not do
    that: it says what is owed, and the ladder below waits. If an answer
    comes too late again, Tal has a bug and nothing is switched on. If none
    does, the loss is put down to the laptop and the PASS counts. If the count
    of the games is wrong as well, both have to be settled.

  Giving the position again cannot decide the first case. With 0.06 seconds
  left the new rule stops after 0.003, so nearly every answer comes in time,
  even if the rule itself is what used up the clock.
- The verdict is read from the referee's evidence score (LLR) against its
  limits by `scripts/summarize-match.py`, not from the referee's closing
  sentence.
- 8 seconds + 0.08 per move, and a new opening seed for each step: 311, 312
  and 313.
- All three are played, whatever the others gave. None needs another one. But
  while a result is waiting for somebody to look at it, the steps after it
  wait too: nobody knows whether that technique is on for both sides.
- **If step 1 fails** (the test says FAIL, or the games run out), one of its
  rules is tested alone, as step 1b with seed 314: futility pruning, the rule
  that was almost never wrong when we counted. It is named here so that
  nobody can pick it by looking at results. This is the second and last test
  of that technique. It is played after step 3, because the program first
  needs a switch of its own for it, and so a new frozen build and the check
  of step 0 again. That switch does not exist yet. So the script does not
  play step 1b, it only says that it is owed.
- The numbers inside each technique were chosen once from common practice.
  They are not adjusted to make a test pass.
- What was decided for the search steps on top of the network on 24 December
  2026 holds here too: when a PASS is held because the games do not add up, and
  that one technique is tested twice at most, the second time only for a reason
  that is written down before it plays. (The replay of a match that decided
  nothing is not a second test.)
- An SPRT says yes or no. Its Elo figure is not quoted as the size of the
  gain, because a test that stops when convinced tends to stop on a lucky
  run.
- A technique that is really worth 10 Elo passes this test a little under half
  of the time (about 46% of 2,000 simulated tests). So a FAIL, or a test that
  runs out of games, means "not shown to help". It does not mean "useless", and
  it is not a reason to play the test again.
- **Three tests, one honest limit.** Each has a 5% chance of passing a
  technique that does nothing. If none of the three helped at all, the
  chance that at least one of them passes anyway is about 14%, and with step
  1b about 19%. Every PASS is reported next to the number of tests in this
  plan.

**What the script leaves to a person.** Wherever the rules above are enough,
it goes on by itself. In these cases it says what is open and waits:

- a PASS whose count of games is wrong, but only as far as interruptions
  explain it: somebody has to look at the match;
- the 100 repeats in step 3, and a loss on time there for which the saved game
  does not say how much time was left;
- a step whose replay decides nothing either;
- a match that, by its own record, another program or another network played;
- a match of the ladder below that has no result, or whose replay was
  disturbed too;
- step 1b.

"When somebody has looked at a held result", below, says how he tells the
script what he found.

Why this order: step 1 should bring the most. Step 3 comes last because its
gain is probably the smallest, and a test of a small gain can use all 4,000
games, about 12 hours. So it cannot hold up the others.

**The next candidate's ladder** (`v0.3c-vs-sf19-elo<level>-fast`). It is
played after the three steps, and only if at least one of them passed. The
next candidate is the same frozen program with the network of the three steps
and every technique that has passed, all switched on together: the two joined
ones, those of steps 3, 5 and 4 of the older plan, and those of this one. It
plays the match of the last candidate's ladder: 200 games at 10 seconds + 0.1
per move against Stockfish 19, with the same seed (20261224) and openings. It
begins at the level where the last candidate's ladder stopped, so that the two
can be compared there. It goes up only after a score above 70%, as before, and
3000 is the last level. The rule for disturbed matches against Stockfish is
the one of the older plan.

- Why a ladder: self-play alone can exaggerate, because two versions of one
  engine share blind spots.
- What a difference from the last candidate means: everything that changed
  since then works together, and these matches do not tell it apart. That is
  all the techniques that passed after the join, and a newer program that
  finds the same moves with less work. It is a **code change** only if both
  candidates have the same network. If they do not, it is **training** and
  **code change** together. With 200 games each the margins are wide: both
  results are reported with their intervals, and nothing is claimed beyond
  them.

The settings file for each match is written by the script just before it,
because it depends on what passed earlier. It is committed before the first
game like every other.

**Order of play:** `scripts/run-evening-queue.sh` plays steps 1, 2 and 3 and
then the ladder at the end of its list. If the new frozen build is not there,
or its fingerprint is not filled in yet, the queue leaves these four parts out
and says so in its log. Nothing else that it plays depends on them. Once
somebody has asked the queue to stop, the replay of a step is not begun any
more either.

## When somebody has looked at a held result

Some results wait until somebody has looked at the match. What he decides goes
into a small file, `results/<match id>/decision.txt`, which is committed to git
like the result itself. Then the same script goes on. Nobody ever changes a
result or a script to get past such a match. A made-up example:

```
match: v0.3-step3-clock
decision: accepted
date: 27 December 2026
reason: The laptop made a backup during that move. The answer was never late again.
repeated: round 2, 0.300 seconds left, 100 times, 0 too late
```

Only two decisions are possible, and the scripts check them against the plans:

- **`accepted`**: the PASS counts. That needs all of this:
  - the evidence says PASS, and there was no crash and no illegal move;
  - if the count of the games does not agree with the referee's, the match was
    interrupted and carried on, and the two counts are at most 4 games apart
    for each interruption;
  - in step 3 of the v0.3 plan there is a line `repeated:` for every move of
    the side with the new clock rule that came too late: at least 0.22 seconds
    left, at least 100 repeats, and none of them too late.
- **`off`**: the technique (or the network) stays off, and what comes after it
  goes on without it. This is always possible, because it never makes Tal look
  stronger than the games have shown.

Such a file changes nothing about a result that does not wait: a FAIL, a clean
PASS, a test that ran out of games, or a pass with a crash or an illegal move.
It is only for sequential tests. A match against Stockfish has a score and no
verdict, so there is nothing to accept.

`python3 -I scripts/read-decision.py results/<match id>` says beforehand what
the scripts will read in the file. (For step 3 of the v0.3 plan, add 220.) The
log quotes every decision with its reason, or says why the file does not count.

## Matches with a neural network

An engine plays with a neural network if its options contain
`option.EvalFile=<path>`:

```
ENGINE1_OPTIONS="option.Hash=32 option.EvalFile=nets/<name>.talnet"
```

The network must be committed to git first, exactly as it is. Before the first
game the script starts the engine and asks which evaluation it uses. If the
answer is not this network, there is no match.

fastchess, the referee, has the engines read their networks again before every
game. So each match plays with its own copies, `results/<id>/network-1.talnet`
(engine 1) and `network-2.talnet` (engine 2). Their sha256 (a fingerprint of the
file: any change to the file changes it) goes into `versions.txt`.

If one of these copies has changed or is gone, nobody can tell any more which
games were played with what. The match is then **spoiled**: the reason is
written to `results/<id>/SPOILED`, and it can never have a result. To play it
again, commit settings with another `MATCH_ID`. The copies and `SPOILED` are
kept in git with the games.

If only the file in `nets/` has changed, nothing is spoiled. The script will not
carry on with the match until that file is put back.

## When a match is refused

`scripts/run-match.sh` refuses settings it does not know or that are there
twice, engine options the engine does not have, and values it does not allow.
fastchess would leave such an option out and play on. A typing mistake must not
quietly change a match.

It also refuses

- a match whose settings file was changed after the match had started. A result
  counts only for the settings it was played with;
- a match that has a result here but was finished on another copy of the project.
  It is not played a second time;
- any match while `scripts/gen-selfplay-chain.sh` makes training data, because
  that slows both engines down. The message says how to stop it.

It says why on the screen. The scripts that play several matches in a row
(`run-ladder.sh`, `run-overnight.sh`, `run-v02-steps.sh`,
`run-net-experiment.sh`, `run-v02-net.sh`, `run-net-round2.sh`,
`run-v03-steps.sh`) write into their log why a match could not be played, and
stop with exit code 4.
`run-evening-queue.sh` then runs the same script again, twice at most, and the
match carries on where it was.

## What each setting means

| Setting | Meaning |
|---|---|
| `MATCH_ID` | Name of the folder under `results/` |
| `ENGINE1_*`, `ENGINE2_*` | Name, program and UCI options for each engine. `option.EvalFile=<path>` makes it play with a neural network; the path is relative to the project folder and cannot contain a space. Results are reported from engine 1's side. |
| `TC` | Time control: seconds at the start + seconds added after each move |
| `ROUNDS` | Number of openings. Each is played twice, so games = 2 x rounds |
| `CONCURRENCY` | Games running at the same time |
| `SEED` | Fixes which openings are picked, so the choice can be repeated |
| `BOOK` | The opening file |
| `SPRT` | Optional. Turns the match into a sequential test; `ROUNDS` is then the most it may play |

## The plan for the levels of the play page: how strong are they?

Fixed on 24 December 2026, before any of these games (the exact time is that of
its commit). What Elo do the levels of the play page have? Nobody knows. The four
weakened levels were set by how much they give away per move
(`crates/tal-web/src/levels.rs`), and none of them has ever played a match.
`scripts/run-levels.sh` carries out this plan. The rules that depend on a score,
and the sums, are in `scripts/levels-report.py`.

**Who plays.** Beginner, Easy, Medium and Hard: the levels at which the page
weakens Tal on purpose. A web page cannot play in a match, so a small program
does it, `tal-level`, frozen as `builds/tal-level-1`. It runs the page's own code
with the page's network (`nets/tal-r1-a1.talnet`), and a test compares its moves
with the page's. (The page holds the same network in its small form: a shorter
file with another fingerprint, which gives the same moves. Both files are listed
in `nets/README.md`.) These levels use no hash table and pay no attention to the
clock: they answer at once. The page's "Full strength" is not measured here.

**The measuring stick** is Stockfish 19 with its strength dial (`UCI_Elo`). Its
lowest setting is 1320, and some of the levels may be far weaker. A score near 0%
or 100% says little: in 200 games, 1 win instead of 2 changes the Elo difference
by more than 100. So the levels are measured in a chain.

1. **Each level against the next one down** (`levels-1-hard-vs-medium`,
   `levels-1-medium-vs-easy`, `levels-1-easy-vs-beginner`): 400 games each,
   opening seeds 401, 402 and 403. They come first because they are short and
   would show at once if something is wrong with the new program.
2. **The upper end against Stockfish 19**
   (`levels-1-<level>-vs-sf19-elo<setting>-fast`): 200 games each, with the
   seed (20261224) and openings of the v0.1.0 ladder. Hard begins at 1320. How
   it goes on depends on the scores:
   - **Up.** A level that scores more than 70% plays the next setting as well:
     1600, then 1800, 2000 and 2200.
   - **Down.** If a level scores more than 30% at 1320, the next weaker level
     plays there too, by the same two rules. If it scores 30% or less, no weaker
     level plays Stockfish: it would probably come out near 15% or below, where
     a match says too little.

All of this at 10 seconds + 0.1 per move, under the rules at the top of this
file. Only Stockfish needs the time.

**Random numbers.** The levels make their deliberate mistakes with random
numbers. The program works them out from an option called `Seed` and from the
game so far, so a match between two levels can be repeated move by move. In
every match the Seed is 1 for Beginner, 2 for Easy, 3 for Medium and 4 for Hard.

**From scores to one number for each level:**

- **By its own match.** The number of a level is Stockfish's setting plus the
  Elo difference in the match against it. This counts only if the level scored
  more than 15% there. (For Hard any score above 0% will do: the other levels
  hang on it, and the dial has no lower setting to try.) If a level has several
  such matches, the one with the score nearest to 50% counts: there the two are
  closest, and least depends on whether the steps of the dial are right.
- **By the chain.** A level without such a match gets the number of the level
  above it less the gap between those two, from their own match.
- If both ways are open, the first one counts, and the second is reported next
  to it. They never agree exactly: luck alone can put them 50 or even 90 points
  apart. So the report also says how far apart luck can put them in that case,
  from the margins of both (added up like two links, see below). Only a larger
  difference speaks against the chain.
- **The error margin** covers every link that was used. For one match it is the
  95% interval by the more cautious method (Wilson's), because some of these
  scores will be lopsided. Two links together: the root of the sum of the two
  squares, as for all errors that have nothing to do with each other. Margins of
  30 and 40 make 50. The upper and the lower end are worked out separately. So
  the further down the chain, the wider the margin.
- If one side wins every game of a link, the gap has no size. Then the level
  below gets no number, and neither do those that hang on it.
- Numbers are rounded to the nearest 10, and never given without their margin,
  the number of games, and the words "on Stockfish's strength dial".

**If something goes wrong:**

- **A crash, an illegal move or a loss on time by a level** is a fault of the
  program or of the laptop, because a level needs only a moment for a move. That
  match has no result. Everything stops until the cause is found. If the program
  has to be changed, it gets a new frozen build, and every match is played again
  with it under new names (`levels-2-...`). Both sets are listed.
- **A disturbed match** (Stockfish loses more than 4 games on time, crashes, or
  makes an illegal move) decides nothing. It is played once more, with `-replay`
  added to its name and with the same settings and seed, and the replay counts.
  If that is disturbed too, everything stops.
- **Any other match without a result** waits until somebody has looked at it. It
  is played again as in the plans above: `-replay` added to its name, 1000 added
  to its seed.

**What these numbers will not say:**

- **Below 1320 the scale is only our own.** Stockfish has no setting there. 900
  would mean: as far below 1320 as our matches between the levels say.
- **It is not a human rating**, and not one of chess.com, of Lichess or of a list
  of engines. The dial does not even agree with itself at this speed: measured
  from its setting 1600, Tal 0.1.0 came out 330 above it, at 1930; measured from
  2000 it came out 143 above, at 2143.
- **The steps between the levels can look bigger than they are.** All four are
  the same program, and the stronger one sees whatever the weaker one sees.
  Against other opponents such gaps are usually smaller. That is general
  experience with chess programs and is not measured here. If it holds for these
  levels, a number that comes from the chain is more likely too low than too high.
- **The openings are ready-made.** Every test game starts after eight moves for
  each side that the level did not have to find. On the page it plays them itself,
  and can go wrong there already. So on the page it may be a little weaker.
- **The margin covers luck and nothing else**, so none of these four points.
- **People are not Stockfish.** The weakened Stockfish makes mistakes in its own
  way, and so do these levels. How hard a level is for a person cannot be found
  out like this.

**What the page may say**: a few words for each level, written by
`scripts/levels-report.py` once every match is played. With made-up numbers:

> About 1540 on the strength dial of the chess program Stockfish 19 at 10
> seconds + 0.1 per move (200 test games; luck alone could make it 1490 to 1590).
> Not a human rating.

Below 1320 it adds "worked out below the dial's lowest setting, 1320" after the
time. It names the version of Stockfish and the time, because with others the
number would be another one, and it says "luck alone", because the margin covers
nothing else.

These words belong to the player that was measured: these levels, this network
and this search. As long as the page has them, a test lets the page's levels play
the first four games of every one of these matches again, each from its own side
of the board. If they choose another move anywhere in them, or if the page has
another network, the test fails. Then the words have to go, until the levels are
measured again.

**Order and time.** `scripts/run-levels.sh` is started by hand, before the
evening queue, and never beside it. A match against Stockfish takes roughly 20 to
25 minutes: in four earlier matches of 200 games, at settings from 1320 to 2000,
that is how long Stockfish alone was thinking, with two games at a time. How many
of these matches there will be depends on the scores.
