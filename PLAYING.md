# Playing against Tal in En Croissant (Mac)

[En Croissant](https://encroissant.org) is a free, open source chess app.
Tal is a chess *engine*: it thinks but has no board to click on. The app
provides the board and talks to Tal behind the scenes.

These steps are for En Croissant 0.16.2. Button names were read from that
version's source code. If your version looks different, the idea is the
same: add a local engine, then start a game against it.

## 1. Install En Croissant (once)

Download `en-croissant_0.16.2_aarch64.dmg` (for Apple Silicon Macs) from
<https://github.com/franciscoBSalgueiro/en-croissant/releases>.

**Know this first.** Apple has not checked this app. Its developer has not
paid for Apple's verification service ("notarization"), so macOS will refuse
to open it the first time. That is a decision about your own computer's
security, so it is yours to make. The app is open source and widely used,
but nobody at Apple has scanned it.

If you decide to go ahead:

1. Double-click the `.dmg` file and drag **en-croissant** onto
   **Applications**.
2. Open it from Applications. macOS will show a warning and refuse.
3. Open **System Settings**, go to **Privacy & Security**, scroll down, and
   click **Open Anyway** next to the message about en-croissant. macOS may
   ask for your password or fingerprint here.
4. Click **Open** in the box that follows. From then on it opens normally.

(Depending on how the file was downloaded, macOS may skip the warning and
simply open the app. That is normal too.)

## 2. Build Tal (once per version)

From the project folder:

```bash
scripts/build-release.sh v0.1.0
```

That makes the file `builds/tal-v0.1.0`. This is the engine.

## 3. Add Tal to En Croissant (once)

1. In the left sidebar, click the **Engines** icon (it looks like a computer
   chip; the name appears when you hover).
2. Click the **+** button (its hover text is "Add New").
3. In the **Add Engine** window, click the **Local** tab.
4. Click the **Binary file** box. A file picker opens.
5. Find `builds/tal-v0.1.0` inside the Tal project folder. If the folder is
   hidden from the picker (anything under `Library` is), press
   **Cmd + Shift + G**, paste the full path to the file, and press Return.
6. The **Name** box fills in with "Tal 0.1.0" by itself.
7. Click **Add**.

En Croissant remembers where the file is. It does not make its own copy. If
you move or rename the Tal folder, remove the engine and add it again.

## 4. Play

1. Click **Board** in the left sidebar. If you do not see the start screen,
   open a new tab.
2. On the **Play Chess** card, click **Play**.
3. There are two columns, one for each player. The left one is White. Leave
   yours as **Human**.
4. In the other column, switch **Human** to **Engine** and pick **Tal 0.1.0**
   from the list underneath.
5. To play Black instead, click the arrows between **White** and **Black**.
6. Under **Time Settings**, choose **Time** and set the minutes and the
   increment (seconds added after each move). 3 minutes + 2 seconds is the
   default. Tal manages its own clock.
7. Click **Start game**.

## 5. Playing with a neural network (not possible yet)

Tal can judge positions with a small **neural network** (a scorer whose numbers
come from training) instead of its typed-in values. `LEARNING.md` explains it
from section 11 on. **There is nothing to load yet.** The folder `nets/` has no
network in it, and none has been tested in a recorded match. You are not missing
anything: nobody knows whether one will make Tal stronger.

Once there is one, this is how it works:

1. Build a newer Tal (step 2 above, with a new name instead of `v0.1.0`) and add
   it to the app. Version 0.1.0 does not know neural networks. It ignores the
   setting without a word.
2. In the engine's settings, look for **EvalFile** and enter the full path of
   the network file. It ends in `.talnet`. A short path such as
   `nets/<name>.talnet` only works if Tal was started in the project folder,
   and a chess app usually does not do that. (We have not tried this in En
   Croissant yet, so we cannot name the buttons.)
3. To go back to the typed-in values, leave **EvalFile** empty.

If the file is missing or damaged, Tal stops with an error message. In a chess
app that looks like a crash. It is on purpose: otherwise you might play against
the wrong evaluation and never notice.

To check a network file without an app, type this in the project folder:

```bash
./target/release/tal "setoption name EvalFile value nets/<name>.talnet" "position startpos" "eval"
```

The last line should begin with `static evaluation (network nets/<name>.talnet`.
If it says `material + piece-square tables`, Tal is using the typed-in values.

To see how fast Tal is with the network, use `bench`, which searches twelve
fixed positions:

```bash
./target/release/tal bench 6 --net nets/<name>.talnet
```

**Always give a small depth, such as the 6 here.** With a random or badly
trained network the search can grow out of control. With one random network, Tal
visited 139,522,327 positions at depth 4. Without a network it is 134,211. At
the default depth of 9 it may never end. If that happens, press **Ctrl + C**.

## Good to know

- Tal always plays at full strength. It has no "easier" setting yet. To give
  yourself better chances, give Tal less time than yourself: untick **Same
  time control** and set Tal's clock lower.
- If you choose **Unlimited** time, the engine column shows a search mode.
  Pick **Depth** or **Time**. Do not pick **Infinite**: Tal would think
  forever and never move.
- Any chess app that supports the UCI protocol works the same way: point it
  at the `builds/tal-v0.1.0` file.
- Builds newer than v0.1.0 also show an option **EvalFile**, for a neural
  network file (section 5). Leave it empty: no network has been tested yet.
