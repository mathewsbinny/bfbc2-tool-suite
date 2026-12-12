---
title: Prepare levels
type: how-to
audience: modder
status: current
owner: tools
last-reviewed: 2026-12-12
---
# Prepare levels

Use this page to prepare one level, or every level of your game, before you open them in the map editor or bake
anything from them. A prepared level is unpacked once into the data root, so the editor and the other tools open it
in seconds.

## Before you start
- The suite built, as in [get started](../tutorials/getting-started.md). The commands below run from
  `<suite>\rust\target\release`.
- `<game>` is your BFBC2 folder, the one that holds `BFBC2Game.exe`.
- Free disk space: a few hundred megabytes for one level, more for all of them.

The map editor prepares a level by itself when you open it. Prepare ahead of time when you want to open many levels
quickly later, or when a script needs them.

## Steps
1. Prepare one level by its name:

   ```powershell
   .\bc2tools.exe prepare_level mp_005 --root "<game>"
   ```

   Each step prints a line that starts with `@step`, and the run ends with `@done`. The game's own (Dist) levels go
   through four steps: the shared bundles, the level's bundles, its objects, collision and spawn points, and the
   terrain.
2. Or prepare every level of the game:

   ```powershell
   .\bc2tools.exe prepare_level --all --root "<game>"
   ```

   A level that fails is reported, and the rest go on. The last line says how many were prepared and how many failed.
3. Or prepare the levels of one era only, with `--era` (repeat it for more than one era):

   ```powershell
   .\bc2tools.exe prepare_level --all --era vietnam --root "<game>"
   ```

   The eras are `bfbc2` for the game's own levels and `vietnam` for the `nam_*` levels.
4. To unpack only a level's terrain again, add `--terrain-only`:

   ```powershell
   .\bc2tools.exe prepare_level mp_005 --terrain-only --root "<game>"
   ```

## Check that it worked
Ask where the prepared levels are:

```powershell
.\bc2tools.exe data where work prepared-levels
```

For your game install they are in the folder `bfbc2` below the path it prints. A game level is in `levels\<level>`,
and a Vietnam or other Package level in `editor\levels\<level>`. A run with `--all` also writes
`prepared-levels.json` there: each level's era, its result and how long it took.

## If something goes wrong
| Symptom | Cause | Fix |
|---|---|---|
| `... not found - pass --root <folder>` | no `--root` was given | add `--root "<game>"` |
| `no game copy in ...` | the folder given holds no `BFBC2Game.exe` | give the folder that holds `BFBC2Game.exe` |
| `@error Which level?` | no level name, and no `--all` | name a level, or use `--all` |
| A line `<level>: FAILED - ...` in an `--all` run | that level could not be prepared; the reason follows the dash | fix the reason, then prepare that level alone |
| Prepared levels land in your temporary folder | the tools found no data root | see [the data root](../explanation/data-root.md) |

## See also
- [The data root](../explanation/data-root.md)
- [Settings and caches](../reference/settings-and-caches.md)
- [`bc2tools` commands](../reference/bc2tools-commands.md)
