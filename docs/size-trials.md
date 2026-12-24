# Size trials: how small can the program get, and what does it cost?

**Status: measured on 24 December 2026. Nothing here is adopted, and no match
was played.** The trial settings are in `Cargo.toml`, the file that says how Tal
is built. The normal build does not use them and still gives the same file as
before, 569,840 bytes.

## In short

- **Leave the name table out of the main version.** It is a list of function
  names inside the program, only used for finding faults. Without it the program
  is 468,864 bytes, plays the same moves and is not measurably slower. It is one
  line in the build settings and needs no match.
- **Never build Tal "for size".** The settings that sound right for a small
  edition ("s" and "z") make Tal work four to six times as hard for the same
  search as soon as it plays with its network. The mildest mix still costs 46%
  and saves 48 bytes. The usual `bench` hides this, because it runs without the
  network.
- **The best settings for a small edition are the profile `small`:** no name
  table, and speed level 2 instead of 3. 452,352 bytes. With the network it
  costs nothing I could measure. Without the network it needs 6 to 8% more work.
- **But a separate small edition is not worth it today.** It is only 16,512
  bytes smaller than the main version without its name table. That is 2.5% of
  program plus network, for a second version to explain, test and keep.
- **Three quarters of the program's code is not Tal.** It is Rust's own library,
  and more than half of that only looks up function names after a crash. Getting
  rid of it needs a download and an experimental switch: your decision (section 2).
- **The speeds were measured on an overloaded laptop.** They must be repeated on a
  quiet one before anybody relies on a difference of a few percent. The bytes and
  the `bench` totals do not depend on that.

| Choice | Program | Program and network | Together smaller by | What it costs |
|---|---|---|---|---|
| Today | 569,840 | 767,260 | | |
| 1. No name table (`size-strip`) | 468,864 | 666,284 | 13% | nothing measurable |
| 2. `small` | 452,352 | 649,772 | 15% | nothing measurable with the network, 6 to 8% more work without |
| 3. Choice 1 and two small changes in Tal's source (section 4) | 452,256 | 649,676 | 15% | nothing measurable |
| 4. `small`, the same two changes and a linker option (section 3) | 402,720 | 600,140 | 22% | as choice 2, and one protection less |

Choice 3 is as small as choice 2 and keeps full speed with and without the
network. That is one more reason not to bother with a small edition now.

## Words used here

- **Byte:** the unit of file size. The network file is 197,420 bytes.
- **Network:** the trained evaluation, `nets/tal-r1-a1.talnet`.
- **Compiler:** the tool that turns source text into a program. Ours is Rust
  1.100.1. It has **levels** for how hard it tries to make the program fast: 0 to
  3. Two more settings aim at size: "s" (small) and "z" (small at any price).
- **Profile:** a named set of build settings in `Cargo.toml`. Matches are played
  with the profile `release`.
- **Library:** ready-made code that comes with Rust, for example for printing
  text, starting threads and reading files.
- **Linker:** the tool that packs all the pieces into one program file, the last
  step of a build.
- **Work:** the clock ticks a fast processor core needs for the same search.
  "+6%" means 6% more ticks, so about 6% slower.

## How it was measured

- Laptop: Apple A18 Pro, two fast and four slow cores, macOS 27.2.1. Nothing was
  downloaded.
- All programs were built from the same source, commit `13f53b7`. My `release`
  build is the program that played (`builds/tal-p2r1`), apart from an
  identification number and its checksum (48 bytes).
- **Does it still play the same?** `tal bench` searches twelve positions and
  counts the positions it visits. If the total is 236,965,677, the program
  searched exactly as before. **Every Mac program in the tables below did the full
  `bench` and gave that total**, except the one marked as crashing.
- **Speed.** Seconds were useless today: between 8 and 165 programs wanted to run
  at once on six cores, and the same search with the same program took anything
  from 10 to 55 seconds. So I read the counters macOS keeps for every program and
  compared work. That repeats well: five full runs of the normal build took 49 to
  103 seconds, but their work differed by less than 1%.
- The short runs were less even. The normal build strayed up to 2.5% from its own
  middle value, so **differences under about 2.5% mean nothing here.**
- Five rounds each, with the normal build again before every four trial builds.
  The rounds used `bench 8`, one step less deep than the full `bench`, because
  the laptop was too busy for more. "With the network" is `bench 8` with the
  network file.
- Builds that turned out several times slower with the network ran once with it,
  not five times. So did the three side builds of section 2 that also change Tal's
  own code (the one made by hand ran only once without the network, too).
  Section 10 has the seconds.

## 1. The settings Rust offers

Every profile is a copy of `release` with only this changed. "Extra work" is the
middle of the runs.

| Profile | What is different | Program | Extra work without the network | Extra work with the network |
|---|---|---|---|---|
| `release` | nothing (today's program) | 569,840 | | |
| `size-strip` | no name table | 468,864 | none | none |
| `small` | no name table, level 2 | 452,352 | +6% | none |
| `size-s` | all code "s" | 523,760 | +7% | 4.2 times the work |
| `size-z` | all code "z" | 537,312 | +35% | 4.6 times the work |
| `size-s-strip` | no name table, all code "s" | 419,280 | +6% | 4.2 times the work |
| `size-z-strip` | no name table, all code "z" | 419,504 | +34% | 4.6 times the work |
| `size-mixed-s` | no name table, `tal-core` level 3, the rest "s" | 435,840 | +5% | 4.1 times the work |
| `size-mixed-z` | no name table, `tal-core` level 3, the rest "z" | 419,488 | +10% | 6.3 times the work |
| `size-core-s` | no name table, `tal-core` "s", the rest level 3 | 468,816 | none | +46% |
| `size-core-z` | no name table, `tal-core` "z", the rest level 3 | 452,400 | +10% | 4.5 times the work |

- **What you lose without the name table.** After a crash Tal still prints the
  reason, the file and the line. It can no longer list the functions that led
  there. The names can be made again later by building the same commit with one
  extra switch (section 9). That gives the same instructions, with names.
- **Why "s" and "z" are so slow with the network.** For every position the network
  adds and multiplies long rows of small numbers. The normal build does that with
  instructions that handle many numbers at once: 852 of the 2,396 instructions in
  the scoring function are of that kind. Level 2 uses them too (221 of 702, because
  it writes the loops out fewer times). With "s" only 6 are left.
- **Why the "mixed" profiles fail.** The idea was to build the thinking for speed
  and only the rest for size. But Rust compiles the search as part of the final
  program, not as part of `tal-core`, and the final program's setting also decides
  whether the fast network instructions may be used.
- **Sizes jump.** A Mac program is padded to steps of 16,384 bytes. Saving 100
  bytes can save a whole step, and saving 8,000 can save nothing. That is why
  several very different builds have almost the same size.

## 2. Rust's own library code

What the machine code of today's program is, counted from the name table:

| Part | Bytes | Share |
|---|---|---|
| Tal: the chess core | 55,968 | 17% |
| Tal: the part that talks to the chess app | 27,900 | 8% |
| Library: looking up function names for crash reports | 143,124 | 43% |
| Library: everything else | 93,272 | 28% |
| Library: pieces made to order for Tal | 14,376 | 4% |
| Together | 334,640 | 100% |

A Rust program that only prints one word, built the same way and without a name
table, is already 302,432 bytes. The crash-report part cannot even do its job once
the name table is gone, but it is baked into the ready-made library.

| Way to shrink the library | Possible with what is installed? | Program, without name table | Extra work |
|---|---|---|---|
| Rebuild it for size and without the crash-report part (the proper way) | **No.** Needs the library's source text (`rust-src`, a download) and an experimental switch | not measured | not measured |
| Switch crash reports off in the ready-made library | No. The compiler refuses: the library has to be rebuilt for that | | |
| Pull repeated pieces of library code together ("outlining") | Yes, with an internal switch of the compiler | 453,024 | none |
| The same for Tal's code too | Yes | 453,280 | +8% without, +6% with the network |
| Do not write loops out in full, in all code | Yes, with an internal switch | 435,840 | +6% without, +22% with the network |
| Mark only the library's functions "for size" | Only by hand, with the second linker that comes with Rust | 403,408 at level 3, 370,368 at level 2 (both with the linker option of section 3) | level 3: none. Level 2: +6% without, none with the network |
| The same for Tal's code too | Only by hand | 370,544 | +10% without, +71% with the network |
| Leave out the line numbers for crash messages | Only by unlocking experimental switches, tried once | 468,848 | none, and only 16 bytes saved |
| Remove "virtual" functions that look unused | Only by unlocking, tried once | 285,808 | **crashes at once** |
| Use the library as a separate file | Yes | the library file alone is 1,499,472 | not measured |

- **The proper way needs your yes.** `rust-src` is an official part of Rust and is
  fetched with one command. The rebuild also needs a switch that Rust still calls
  experimental. It could remove up to about 143,000 bytes of code. That is an
  upper limit, not a promise.
- **The way by hand works, and I advise against it.** No other build here is this
  small and still fast. But it depends on intermediate files and inner names of
  exactly this Rust version, it is not a build setting, and nobody who builds Tal
  from source would get the same program.
- Another compiler version is not installed either. That, too, would be a download.

## 3. Options of the linker

Tried on `size-strip` (468,864 bytes).

| Option | Program | What it does |
|---|---|---|
| `-no_data_const` | 452,336 | Packs two half-empty steps into one |
| `-no_function_starts` | 467,776 | Leaves out a table that fault-finding tools use |
| `-fixup_chains` | 468,448 | A more compact table for loading the program |
| `-no_compact_unwind` | 468,864 | Nothing, because of the 16,384-byte steps |
| Rust's second linker | 468,848 | Next to nothing |
| The same, merging identical functions | 468,816 | Next to nothing |

Only the first one is worth a word. It saves 16,528 bytes and costs no speed. The
price: some tables that the Mac normally locks after loading stay writable. For a
chess program that is a small risk, but it is one protection less, and it saves
nothing in a zipped download. I would not use it in the main version. With `small`
it gives 435,824 bytes.

## 4. Two lines in Tal's own source

Found on the way and tried in a scratch copy. **Not committed.**

- One line of `bench` prints percentages with decimals. Nothing else in the
  program does, and that line pulls in more than 12,000 bytes of code. Working out
  the same figures in whole numbers prints the same text without it.
- Option names are turned into small letters with a function that knows every
  alphabet in the world and brings its tables along. The names are plain English
  letters, so the simple version of the function is enough.

With both, `size-strip` goes from 468,864 to 452,256 bytes, `small` from 452,352 to
419,232, and `small` with `-no_data_const` from 435,824 to 402,720. The full
`bench` total stays 236,965,677 in all three. Both changes are short and readable.
They are code changes, so they belong in the main line of work, with its tests.

A third idea, another way to fill the search's start-up table, saved nothing.

## 5. The browser version

WebAssembly is the kind of program a web page can run. This is `tal-core` wrapped
as one WebAssembly file, without names:

| Build | Bytes | Work with the network, measured in the Deno runtime |
|---|---|---|
| Level 3 | 94,157 | 2.5 times |
| Level 3, "many numbers at once" allowed, as the play page does | 97,541 | 1 (the reference) |
| Level 2, the same | 87,887 | +4% |
| "s", the same | 80,698 | 2.9 times |
| "z", the same | 79,671 | 3.0 times |

- The same trap: without the network "s" and "z" look only 5 to 17% slower.
- Two runs each to depth 7, on the busy laptop. All of them visited exactly as many
  positions as the Mac program, with and without the network.
- The play page's own file (branch `a-play`, commit `c07aaf9`) is 150,017 bytes at
  level 3, already without names. Leave it at level 3.
- `scripts/check.sh` makes a file of 653,286 bytes, `libtal_core.rlib`. That is a
  box of parts for the compiler, not a program, and says nothing about size.
- `wasm-opt`, a separate tool that shrinks such files, is not installed. It would
  be a download, so it was not tried.

## 6. Zipped

This counts only as download size: the program has to be unpacked before it runs.

| File | Bytes | `gzip -9` | `zstd -19` | `xz -9e` |
|---|---|---|---|---|
| Network | 197,420 | 114,837 | 107,291 | 98,160 |
| Program, today | 569,840 | 254,956 | 222,963 | 196,968 |
| Program, `size-strip` | 468,864 | 235,343 | 206,925 | 181,844 |
| Program, `small` | 452,352 | 224,151 | 198,158 | 174,028 |
| Program, `small` with `-no_data_const` | 435,824 | 224,086 | 198,038 | 174,064 |
| Program, choice 4 of the first table | 402,720 | 209,447 | 184,638 | 162,412 |
| Play page's WebAssembly file | 150,017 | 60,710 | 55,482 | 50,832 |

Today's program and network together are 369,793 bytes with `gzip`, which every Mac
can open, and 295,128 with `xz`. Without the name table it is 350,180 and 280,004.
Padding zips to almost nothing, so an option that only removes padding gains
nothing here.

## 7. What I would do

1. **Main version: leave out the name table.** Add `strip = "symbols"` to
   `[profile.release]` before the next frozen build, not in the middle of a series
   of matches. It is a change of packaging: same `bench` total, no measurable
   change of speed. For a program that has already played, such as
   `builds/tal-p2r1`, the Mac's own `strip` tool makes a copy of 468,912 bytes in
   which every instruction is the same.
2. **Main version: the two source changes of section 4**, as ordinary small
   commits. With step 1 that is 452,256 bytes.
3. **No separate small edition for now.** If you want one anyway, use the profile
   `small` and nothing from the "s" and "z" family. By our own rule it must play a
   proper match before its strength is written next to its size.
4. **These are the steps that would make Tal clearly smaller:** a network half the
   size (about 98,000 bytes less; costs strength, needs training and a match), and
   the library rebuild of section 2 (needs your yes to a download).

## 8. What is not certain

- Every speed here comes from an overloaded laptop, for part of the time on its
  battery. Repeat them on a quiet one (section 9).
- That level 2 costs nothing with the network is true for this compiler and
  today's network code. A change to either can change that. Measure again.
- `bench` is twelve positions. Real games contain others.
- No Elo figure follows from any of this.
- The shares in section 2 come from function names. Another way of counting would
  move a few percent from one row to another.

## 9. Repeating it

On a quiet laptop, with no match running. Seconds are good enough then:

```bash
source scripts/env.sh
cargo build --release && cargo build -p tal --profile small
for round in 1 2 3 4 5; do
  for p in release small; do
    echo "$p, no network:   $(target/$p/tal bench | grep '^time')"
    echo "$p, with network: $(target/$p/tal bench 8 --net nets/tal-r1-a1.talnet | grep '^time')"
  done
done
```

Any profile of section 1 can stand in place of `small`. The other builds:

```bash
# the linker option
cargo rustc -p tal --bin tal --profile small -- -C link-arg=-Wl,-no_data_const
# the same program as size-strip, but with its names, for finding a fault
cargo rustc -p tal --bin tal --profile size-strip -- -C strip=none
# outlining in the library only
RUSTFLAGS="-Cllvm-args=-enable-machine-outliner=always -Cllvm-args=-force-attribute=nooutline" \
  cargo build -p tal --profile size-strip --target-dir target/trial
# no written-out loops
RUSTFLAGS="-Cllvm-args=-unroll-threshold=0 -Cllvm-args=-unroll-runtime=false" \
  cargo build -p tal --profile size-strip --target-dir target/trial
```

The way by hand: build with `-- -C save-temps`, take the file that ends in
`.lto.input.bc` (all code joined together, before the last step) and link it with
Rust's own `ld64.lld` and the options `--lto-O3`, `-no_data_const`,
`-mllvm -forceattrs-csv-path=<list>` and
`--lto-newpm-passes=forceattrs,lto<O3>`. The list gives each of the library's 732
functions the marks `minsize` and `optsize`.

## 10. The seconds, for the record

These show why seconds could not be used. "Processor" is the time the program
really spent on a core, fast or slow. "Clock" is the time that passed. Where there
are three numbers, they are the middle, the lowest and the highest of the runs.

| Profile | Full `bench`: processor | Full `bench`: clock | `bench 8`, clock | `bench 8` with the network, clock |
|---|---|---|---|---|
| `release` | 51 (five runs) | 49 to 103 | 14 (9 to 36) | 15 (10 to 55) |
| `size-strip` | 47 | 48 | 15 (11 to 20) | 14 (9 to 18) |
| `small` | 55 and 57 | 159 and 88 | 15 (11 to 56) | 15 (10 to 34) |
| `size-s` | 52 | 85 | 11 (10 to 14) | 40 |
| `size-z` | 65 | 288 | 12 (11 to 16) | 42 |
| `size-s-strip` | 56 | 115 | 15 (13 to 23) | 54 |
| `size-z-strip` | 66 | 101 | 20 (14 to 23) | 49 |
| `size-mixed-s` | 53 | 99 | 27 (10 to 54) | 88 |
| `size-mixed-z` | 58 | 238 | 25 (16 to 27) | 62 |
| `size-core-s` | 52 | 163 | 11 (10 to 51) | 22 (14 to 58) |
| `size-core-z` | 53 | 72 | 20 (11 to 61) | 86 |
