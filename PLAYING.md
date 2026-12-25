# Playing against Tal

## In your browser

This is the quickest way: open <https://wesmclennan.github.io/tal/>. There is nothing
to install. Tal runs inside the page, on your own computer or phone, and the page
sends nothing anywhere. GitHub builds that page from this repository every time its
source changes.

To build the same page yourself you need Rust, Python 3 and Rust's browser target:

```bash
rustup target add wasm32-unknown-unknown
scripts/build-web.sh
```

Then open `web/dist/tal-play.html`. The board, the engine and the network are all
inside that one file, and it works without an internet connection.

The slider beside the board sets how strong Tal plays. It has five levels. Beginner,
Easy, Medium and Hard are weakened on purpose. On
those, Tal looks only a few moves ahead and misjudges positions by a random amount,
and on the first three it sometimes forgets to check your reply. Nobody has measured
how strong the four are yet. On Full strength nothing is held back.

## In a chess program

Any program that can use a UCI engine should be able to run Tal. Build it first:

```bash
cargo build --release
```

Add `target/release/tal` as a new engine. Then set its `EvalFile` option to the
full path of the network file, which this command prints:

```bash
echo "$PWD/nets/tal-r1-a1.talnet"
```

With the network Tal is much stronger. It scored 90.2% in 400 games against the
same program without it, at 10 seconds plus 0.1 per move (+387 Elo, 95% interval
+342 to +442).

If the file is missing or damaged, Tal prints an error and stops. In a chess program
that looks like a crash. It's deliberate, because otherwise you could play against
the wrong evaluation without noticing.

To check that the network loads, run this in the project folder:

```bash
target/release/tal "setoption name EvalFile value nets/tal-r1-a1.talnet" "position startpos" "eval"
```

The last line should start with `static evaluation (network nets/tal-r1-a1.talnet`.

## Example: En Croissant on a Mac

[En Croissant](https://encroissant.org) is a free, open source chess program. These
steps were written from the source code of version 0.16.2. Nobody has walked through
them yet, so please open an issue if something is different.

1. Download the app from its
   [releases page](https://github.com/franciscoBSalgueiro/en-croissant/releases).
   Apple hasn't checked this app, so macOS may refuse to open it at first. If you
   trust it, allow it under System Settings, Privacy & Security.
2. Click **Engines** in the left sidebar, then the **+** button, then the **Local**
   tab.
3. Click **Binary file** and choose `target/release/tal` in the project folder. If you
   can't see the folder, press Cmd + Shift + G and paste its path.
4. Click **Add**. The app remembers where the file is, so add the engine again if you
   move the folder.
5. Look for the engine's **EvalFile** setting and paste the path of the network.
6. Go to **Board**, choose **Play Chess**, switch one side from **Human** to
   **Engine** and pick Tal.
7. Set the time. 3 minutes plus 2 seconds is the default. Then click **Start game**.

If you pick **Unlimited** time, choose a depth or a time per move as well. With
**Infinite**, Tal thinks forever and never moves.

## Good to know

- As a UCI engine Tal has no easier setting. Give it less time than yourself if you
  want better chances.
- Tal uses one CPU core. The `Hash` option sets its memory in MB. Matches use 32.
- The options that start with `Use` switch search techniques on and off. They exist for
  testing. Leave them alone if you want the version from the published matches.
- `tal bench 6 --net nets/tal-r1-a1.talnet` shows how fast Tal runs with the network. Give
  a small depth such as 6, because a badly trained network can make the search take
  forever.
