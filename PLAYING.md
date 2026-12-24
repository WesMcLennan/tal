# Playing against Tal in En Croissant (Mac)

[En Croissant](https://encroissant.org) is a free, open source chess app.
Tal is a chess *engine*: it thinks but has no board to click on. The app
provides the board and talks to Tal behind the scenes.

These steps are for En Croissant 0.16.2. Button names were read from that
version's source code. If your version looks different, the idea is the
same: add a local engine, then start a game against it.

(A page for playing against Tal in a web browser is being built. It is not ready
yet.)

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
scripts/build-release.sh play-1
```

That makes the file `builds/tal-play-1`. This is the engine. The name `play-1`
is up to you, but each name works only once. For a newer Tal, take a new name.

On the laptop where Tal is developed you can skip this step. Three engines are
there already. **Take the first one:**

- `builds/tal-p2r1`: the development version that played our matches with the
  neural network (section 5).
- `builds/tal-v0.1.0`: the last finished version. It knows no neural networks.
- `builds/tal-v0.2-dev`: a development version from before the networks. It
  calls itself "Tal 0.2.0-dev", just as `tal-p2r1` does, but it knows no neural
  networks.

## 3. Add Tal to En Croissant (once)

1. In the left sidebar, click the **Engines** icon (it looks like a computer
   chip; the name appears when you hover).
2. Click the **+** button (its hover text is "Add New").
3. In the **Add Engine** window, click the **Local** tab.
4. Click the **Binary file** box. A file picker opens.
5. Find the file from step 2 inside the Tal project folder, for example
   `builds/tal-play-1`. If the folder is hidden from the picker (anything under
   `Library` is), press **Cmd + Shift + G**, paste the full path to the file,
   and press Return.
6. The **Name** box fills in by itself with the name Tal gives, for example "Tal
   0.2.0-dev". ("dev" means: in development, not a finished version.) Different
   builds can give the same name. What tells them apart is the file you picked.
7. Click **Add**.

En Croissant remembers where the file is. It does not make its own copy. If
you move or rename the Tal folder, remove the engine and add it again.

## 4. Play

1. Click **Board** in the left sidebar. If you do not see the start screen,
   open a new tab.
2. On the **Play Chess** card, click **Play**.
3. There are two columns, one for each player. The left one is White. Leave
   yours as **Human**.
4. In the other column, switch **Human** to **Engine** and pick Tal from the
   list underneath.
5. To play Black instead, click the arrows between **White** and **Black**.
6. Under **Time Settings**, choose **Time** and set the minutes and the
   increment (seconds added after each move). 3 minutes + 2 seconds is the
   default. Tal manages its own clock.
7. Click **Start game**.

## 5. Playing with the neural network

So far your Tal judges positions with values that were typed in by hand. It can
also use a small **neural network**: a scorer whose numbers come from training.
`LEARNING.md` explains it from section 11 on.

**With the network Tal is clearly stronger.** In 400 games against the same
program without it, at 10 seconds + 0.1 per move, it scored 90.2% (+387 Elo, 95%
interval +342 to +442). This gain comes from training, not from a change to the
program. The program that played has 569,840 bytes and the network 197,420.
`RESULTS.md` says what the match does and does not show.

The network is the file `nets/tal-r1-a1.talnet` in the project folder. To use
it:

1. Take a Tal that knows neural networks: the one you built in section 2, or
   `builds/tal-p2r1` on the laptop where Tal is developed. The two others there,
   `builds/tal-v0.1.0` and `builds/tal-v0.2-dev`, do not know them. They ignore
   the setting without a word and go on with the typed-in values.
2. Find out the full path of the network file. In the Terminal, in the project
   folder, this line prints it:

   ```bash
   echo "$PWD/nets/tal-r1-a1.talnet"
   ```

3. In the app, look for the engine's setting **EvalFile** and paste the path
   there, without quotation marks. (An engine that knows no networks does not
   offer this setting.) Spaces in the path do no harm. A short path
   such as `nets/tal-r1-a1.talnet` works only if Tal was started in the project
   folder, and a chess app usually does not do that. (We have not tried this in
   En Croissant yet, so we cannot name the buttons.)
4. To go back to the typed-in values, leave **EvalFile** empty.

If the file is missing or damaged, a Tal that knows networks stops with an error
message. In a chess app that looks like a crash. It is on purpose: otherwise you
might play against the wrong evaluation and never notice.

**Check it once without the app.** Type this in the project folder. It has to be
the same engine file that you added to the app, so if yours is not
`builds/tal-play-1`, change the name:

```bash
builds/tal-play-1 "setoption name EvalFile value nets/tal-r1-a1.talnet" "position startpos" "eval"
```

The last line should begin like this:

```
static evaluation (network nets/tal-r1-a1.talnet
```

If it says `material + piece-square tables` there, this engine plays with the
typed-in values. Then it is most likely one that knows no networks (step 1).

To see how fast Tal is with the network, use `bench`, which searches twelve
fixed positions (again with the name of your own engine file):

```bash
builds/tal-play-1 bench 6 --net nets/tal-r1-a1.talnet
```

**Always give a small depth, such as the 6 here.** With Tal's first network it
takes about a second. With a random or badly trained network the search can grow
out of control. With one random network, Tal visited 139,522,327 positions at
depth 4. Without a network it is 134,211. At the default depth of 9 it may never
end. If that happens, press **Ctrl + C**. (Tal's first network did finish depth
9, after a minute and a half on our busy laptop.)

## Good to know

- Tal always plays at full strength. It has no "easier" setting yet. To give
  yourself better chances, give Tal less time than yourself: untick **Same
  time control** and set Tal's clock lower.
- If you choose **Unlimited** time, the engine column shows a search mode.
  Pick **Depth** or **Time**. Do not pick **Infinite**: Tal would think
  forever and never move.
- Any chess app that supports the UCI protocol works the same way: point it at
  the file from step 2.
- Builds newer than v0.1.0 also have switches for new search techniques. Two of
  them, **UseNullMove** and **UseLateMoveReductions**, have passed their tests,
  but without the network. Nobody has measured yet how the two and the network
  work together. If you want the Tal from our matches with the network, leave
  all switches as they are.
