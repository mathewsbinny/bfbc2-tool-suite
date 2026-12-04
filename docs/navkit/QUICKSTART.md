# NavKit Quickstart

NavKit makes the navigation data (`pathdata.hpd`) that Bad Company 2's AI soldiers need to find their
way around a level. You choose a level, NavKit measures the level in the running game, and it builds the
file. This page shows how to do that from start to finish.

To learn how it works inside, read [README.md](README.md) and the
[specification](research/KYNAPSE_SPEC.md).

## What works today

| Level | Can NavKit build it? |
|---|---|
| The 13 campaign levels (`sp_*`) | Yes. NavKit's files are checked against DICE's. |
| Onslaught maps (`ons_mp_*`) | Yes. They have AI, so they can be measured. These are Napisal's co-op Rush levels. Napisal's files lack the asset that tells the game how the path data is numbered; OPFOR's `import_onslaught.bat` adds it (since 2026-10-21), and Prepare reads it. On a level imported before then, set `[dev] sector_offsets` in battlefield-opfor's `config\opfor.ini` (ONS_MP_002: `-3,-7`) or many AI route requests fail. |
| Stock multiplayer maps (`mp_*`) | **Not from the window yet.** The window and `navkit.py` measure a level while its AI is running, and stock multiplayer maps start without AI. They can be measured without the game: `..\bin\bfbc2.exe navkit sample <level> --offline` (the Rust core's sampler), or `tools\navsample_offline.py stockmp` for the whole batch (README, "Standalone sampling"); bots on them also need an AI layer (the suite's `bfbc2-stockmp-ai`). Not play-tested. |

The GUI and `navkit.py levels` mark the levels you can use today as *samplable*.

## Before you start

You need:

1. **battlefield-opfor, set up.** NavKit reads the game from battlefield-opfor's `engine\` folder. In the
   battlefield-opfor folder, run `Setup.exe` (or `opfor-cli setup-engine`) once. It copies your Bad Company 2
   install into `engine\` and never changes the original. `OPFOREngine.exe` must be able to start the game. (A
   plain Bad Company 2 install also works for reading levels, and NavKit never writes to it.)
2. **The suite's Rust core** (NavKit's generator, FbrbTool's and DbxEdit's commands run in it): in the suite folder
   run `python rust\build_native.py --download` (or build it: the suite's README, "The Rust core"). It also fetches
   `bin\bfbc2.exe`, which the window uses for its steps when it is there (the same steps, faster to start).
3. **Where battlefield-opfor is.** NavKit looks for a `battlefield-opfor` folder next to one of the folders it sits in
   (for example `C:\Mods\battlefield-opfor` next to `C:\Mods\bfbc2-tool-suite`). If yours is elsewhere, set the
   environment variable `BFO_ROOT` to it, or add `--root <folder>` to every command (`--opfor`, its old name, still
   works). NavKit reads battlefield-opfor as it is laid out: the game's levels in `engine\` and every module's levels
   (Vietnam, BFBC1, BF1943, Onslaught) by name. The old `project-opfor-bfbc2` folder is never searched for: it is used
   only when you name it with `--root` or `OPFOR_ROOT`.
4. **Python 3.12 or newer** from [python.org](https://www.python.org/). When you install it, tick
   "Add python.exe to PATH". The window and the in-game sampling run in Python.
5. **The suite's libraries.** Open a command prompt in the suite folder and run:

   ```
   python -m pip install -r requirements.txt
   ```

   (numpy and matplotlib among them; `matplotlib` is only needed for NavKit's picture tools, not for building.)

Close the game before you use NavKit. Two steps start and close the game on their own.

## The easy way: the NavKit window

Double-click **`navkitGUI.pyw`** in the `bfbc2-auto-navkit` folder. The window has a level list at the top, the sampling area below
it, then the steps, and a log of what NavKit is doing at the bottom.

1. **Pick a level** in the *Level* list, for example `sp_01`. Leave *Only levels with AI* ticked to list
   only the levels NavKit can measure.
2. Click **1. Prepare.** NavKit unpacks the level, reads its objects (buildings, fences, stairs, spawn
   points, and the places the level's AI is sent to) and chooses the area to measure. It reads levels made with
   DICE's tools and with modders' tools such as Napisal's, which write the level files in a different order. A level prepared before
   2026-10-20 does not have those places yet: click Prepare once more. The first time, it also unpacks data shared by all levels,
   which takes about a minute. After that it takes seconds. The *Sampling area* boxes then show the
   chosen area.
3. Click **2. Sample in game** and confirm. NavKit starts the game, loads the level and measures it. Then
   it closes the game and does it again with a second soldier size. If the level has *detailed zones* -
   buildings and other places with floors above floors, which NavKit finds by itself - it then measures
   those places again, four times more finely, with the same two soldier sizes. That makes up to four game
   starts. The first two take about 1 to 5 minutes each, the fine ones up to about 15 minutes on a large
   level. The game window may stay black the whole time. This is normal.
   **Do not click in the game or close it.** NavKit closes it when it has finished. (If a level ends by
   itself while NavKit is measuring, NavKit notices, says so and stops; run Sample again.)
4. Click **3. Build.** NavKit creates `pathdata.hpd` from the measurements. This takes a few minutes
   for a large level.
5. Click **4. Check.** NavKit scores the result (see [Reading the check](#reading-the-check)).
6. To try it in game, click **Install in game**. NavKit keeps the level's original file. When you
   are done, click **Restore original** to put it back. See [Trying it in game](#trying-it-in-game).

**Run all (1-4)** does steps 1 to 4 in a row. A tick next to a step means it has been done for that
level. **Open output folder** shows that level's files.

## The same steps from a command prompt

Run these from the `bfbc2-auto-navkit` folder:

```
python navkit.py levels            list levels; "yes (samplable)" = NavKit can build it
python navkit.py prepare sp_01
python navkit.py sample  sp_01     asks before it starts the game; add --yes to skip the question
                                   (--pitch 0.8 or --pitch 0.2: only the normal or only the fine measurement)
python navkit.py build   sp_01
python navkit.py check   sp_01
python navkit.py install sp_01     restore sp_01 puts the original back
python navkit.py status  sp_01     what has been done for a level
python navkit.py all     sp_01     prepare, sample, build and check in one go
python navkit.py compare sp_01     the original against NavKit's file; --reference / --candidate for any two files
```

`..\bin\bfbc2.exe navkit <the same arguments>` runs the same commands without Python when the suite's `bin\bfbc2.exe`
is there: the same output and files. Every command runs in Rust except `sample` in game, which starts the game and
is handed to `navkit.py` (`all` runs it that way too); `sample <level> --offline` measures without the game.

## Reading the check

For a level that has an original file (campaign and Onslaught), **check** compares NavKit's file with it,
using the positions where the level's AI is told to go (patrol routes, positions to hold). For sp_01 it
prints:

```
1078 order / waypoint positions: ...
sp_01: pathdata.hpd  on an area: 633/1078  ...      <- the original file
navkit: pathdata.hpd  on an area: 651/1078  ...     <- NavKit's file
pairwise route check: 71277/79663 ... (89.5%)
```

- **"on an area"**: how many of those positions lie on walkable ground in each file. NavKit's number
  should be close to the original's or higher. Some positions are off the ground in both, such as
  windows and vehicle seats.
- **"pairwise route check"**: of all pairs of positions the original connects with routes, the share
  NavKit also connects. 85 to 95 % is typical. The original has gaps of its own, so this is a guide,
  not a pass mark.

After that comes a summary, which **compare** also prints on its own:

```
1078 order positions; the reference covers 633, the candidate 618 of those (97.6 %) + 33 more
main route network: reference 607, candidate 648; pairwise 71277/79663 (89.5 %)
sectors 126 / 154; nodes 30305 / 31789; edges 82602 / 165744
```

- **Coverage**: of the positions the original has on walkable ground, how many NavKit's file has too
  (about 96-98 % on the campaign levels). "+ 33 more" are positions only NavKit covers.
- **Main route network**: positions connected to a large part of the level's routes, in each file.

`compare` takes any two files with `--reference <file>` and `--candidate <file>`, for example two NavKit
builds, to see whether a change helped. The same comparison runs without the driver:
`..\bin\bfbc2.exe navcompare <level.xml> <reference.hpd> <candidate.hpd> [--json]` (or `python tools\navcompare.py`
with the same arguments).

For a level without an original file, check does a **self-check**: how many pairs of positions on
walkable ground NavKit's routes connect.

The full report is in `work\navkit\<level>\check.txt`.

For a closer comparison with the original - walkable ground, areas, area boundaries, routes, connected
regions - see the parity tools in [README.md](README.md) (`tools\navparity.py`, `tools\navboundary.py`,
`tools\navregress.py`).

## Trying it in game

1. Click **Install in game** (or `python navkit.py install <level>`).
2. Start battlefield-opfor as usual (`OPFOR.exe`, then the Bad Company 2 blade) and, for a campaign level, start
   the mission from the campaign menu. (The developer trigger, `[dev] level=` in `config\opfor.ini`, often leaves a
   campaign level on a black screen.)
3. Play, watching the AI soldiers.
4. Quit, then click **Restore original** (or `python navkit.py restore <level>`).

State of NavKit's files today (2026-10-26): on SP_004_B the friendly squad follows the player and moves
through the mission on NavKit's file (play test 2026-10-20), and leaving a level no longer crashes the game.
Measured against DICE's files on 15 levels, NavKit's files have 98 % of DICE's walkable ground and allow 98 %
of the routes DICE's allow. The changes since 2026-10-22 (closed area boundaries, floors at the M-COMs, D lines
and F cells, fewer small route islands) are measured offline but not yet play-tested. Some places still differ
(see README.md), so the AI may still stop somewhere. README.md's "Plan and status" has the details.

Tip: to start a mission your campaign save is not on, set `level=Levels/<LEVEL>` under `[dev]` in
`config\opfor.ini` (for example `level=Levels/SP_004_B`), start battlefield-opfor and press **F9** in the main menu. Put
the line back afterwards. This can hang on a black loading screen
for some campaign levels; if it does, close the game and use the campaign menu instead.

## Where the files go

The work files are in the **prepared-levels folder** of the suite's data root: `<data root>\work\prepared-levels\bfo`
for battlefield-opfor (`...\bfbc2` when you read a plain Bad Company 2 install). The data root is `_data` beside the
suite, or the folder in the `BFBC2_DATA` environment variable. NavKit never writes the work files into
battlefield-opfor or into the game install. Below, `work\` means that prepared-levels folder; `bfbc2 navkit where`
prints it. (If you name a legacy `project-opfor-bfbc2` folder with `--root`, `work\` is that folder's own `work\`, as
before.)

| File | What it is |
|---|---|
| `work\navkit\<level>\navkit.json` | the sampling area and sector numbering chosen by Prepare (the level's own `SectorOffsets`, or DICE's rule when it has none) |
| `work\navsample\<level>_navkit.bin`, `..._navkit_hi.bin` | the two in-game measurements |
| `work\navsample\<level>_navkit_p02.bin`, `..._navkit_hi_p02.bin` | the two fine (0.2 m) measurements of the level's detailed zones |
| `work\navkit\<level>\detailed.json` | which 100 m squares are detailed zones, and why |
| `work\navkit\<level>\pathdata.hpd` | **the result** |
| `work\navkit\<level>\check.txt` | the full check report |
| `work\levels\<level>\` | the unpacked level and the objects NavKit read from it |
| `engine\Output\win32\ai\levels\<level>\infantry\pathdata.hpd` (in battlefield-opfor) | the file the game uses; Install puts NavKit's here and keeps the original in the install ledger |

NavKit never changes your original Bad Company 2 install. The only game files it writes are the ones Install puts
in battlefield-opfor's `engine\` copy.

## Changing the sampling area

Prepare sizes the area automatically:

- **Levels with path data:** the area that data covers, plus 20 m.
- **Other levels:** the area around the level's objects and spawn points, plus 50 m.

On a level that has an original file, NavKit keeps its ground inside the area the original covers (so
the two can be compared); a larger area then adds nothing at the edges. On other levels, if parts of the
level are missing at the edges, make the area larger. In the window, type new values in
*Sampling area* before you click Prepare or Sample in game. From a command prompt, add the area like this:

```
python navkit.py prepare sp_01 --box -900,-620,440,520 --y -30,600
```

`--box` is the west, south, east and north edge in metres (min X, min Z, max X, max Z). `--y` is the
bottom and top height. Make the top higher than the tallest roof. A larger area takes longer to sample.

## Troubleshooting

| Problem | What to do |
|---|---|
| "the game is running - close it first" | Quit Bad Company 2 (battlefield-opfor) and try again. |
| "sampling did not finish: the game exited" | The level crashed or was closed during sampling. Look at the end of `user\logs\opfor_host.log` in the battlefield-opfor folder, then try again. |
| "sampling did not finish: timed out" | The run took over an hour. Use a smaller area or check that the level loads at all. |
| "...has no AI path data, so its AI (and the sampler) may not start" | The level is a stock multiplayer map, which the window and `navkit.py` do not support yet. See [What works today](#what-works-today). |
| A run was cancelled or the PC crashed during sampling | NavKit edits `config\opfor.ini` while sampling and puts it back afterwards. If that was interrupted, the next Sample puts it back, and **Cancel** in the window does too. The saved copy is `work\navkit\opfor.ini.backup`. |
| The AI acts oddly with NavKit's file installed | Click **Restore original** (or `navkit.py restore <level>`). The level is back to its original data. |
| "... needs the suite's Rust core (bc2_native)" | Get the Rust core: `python rust\build_native.py --download` in the suite (see [Before you start](#before-you-start)). |
| "battlefield-opfor not found" / "no game copy" | Tell NavKit where battlefield-opfor is (`BFO_ROOT` or `--root`), and run `opfor-cli setup-engine` (or `Setup.exe`) if it has no `engine\` folder yet. |

## How NavKit stays clean

NavKit is written from a published specification of the file format. It contains no code from the
original licensed generator and never runs it. Levels are measured through the game's own physics
queries, and all game data comes from your own installation. See [README.md](README.md#rules-clean-room-approach).
