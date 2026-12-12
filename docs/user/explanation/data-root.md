---
title: The data root
type: explanation
audience: modder
status: current
owner: data
last-reviewed: 2026-12-12
---
# The data root

After this page you will know where the suite puts the levels it prepares, how it finds that folder, and how to move
it. The data root is one folder outside the suite's source folder and outside your game.

## The problem
The map editor and the level tools cannot work on the game's bundles directly: each level is unpacked first, and a
prepared level takes from tens to hundreds of megabytes. That data must not go into your game folder, which the suite
never changes, nor into the source folder, which git manages. It needs a place of its own that is easy to find, move
and delete.

## How it works
The tools look for the data root in this order and take the first answer:

```text
1. BFBC2_DATA            an environment variable naming the folder
2. "data_root"           in the settings file, %APPDATA%\bfbc2-tool-suite\settings.json
3. <projects>\_data      a folder named _data in the projects folder
```

The **projects folder** is the first folder, from the running program upwards, that holds a `_data` folder or a git
checkout named `bfbc2-tool-suite`. If you cloned the suite as `<projects>\bfbc2-tool-suite`, the data root is
`<projects>\_data`.

Below, `<data>` stands for the data root. Inside it, data is sorted into fixed categories, each a folder: `sources`, `extracted`, `work`, `staging`,
`installs`, `private` and `archive`. Prepared levels are in `work`:

```text
<data>\work\prepared-levels\bfbc2\         your game install's prepared levels
    levels\<level>\                       a game level, unpacked
    navkit\                               the shared bundles' unpack and each level's navigation inputs
    editor\levels\<level>\                a Package level (Vietnam and others), as the map editor reads it
    prepared-levels.json                  the index a prepare_level --all run writes
```

The folder `bfbc2` is named after the source: a game install is always `bfbc2`. `bc2tools data where work
prepared-levels` prints the prepared-levels folder.

Not everything goes into the data root:

| What | Where |
|---|---|
| settings | `%APPDATA%\bfbc2-tool-suite\settings.json` |
| shared caches | `%LOCALAPPDATA%\bfbc2-tool-suite\cache\` |
| logs | `%LOCALAPPDATA%\bfbc2-tool-suite\logs\` |
| map projects | the folder you choose; by default `Documents\BFBC2 Map Projects` |
| exported stages and the start screen's pictures | `work\` in the folder you gave the map editor with `--root` |
| the install ledger | `<game>\opfor\ledger`, written only when you install an exported level |

## Move the data root
Everything in the prepared-levels folder can be made again: `bc2tools prepare_level` rebuilds it. So a move needs no
copy. Choose the new folder, then either:

- set it for every program you start from now on, in PowerShell:

  ```powershell
  [Environment]::SetEnvironmentVariable("BFBC2_DATA", "<new-folder>", "User")
  ```

- or add `"data_root": "<new-folder>"` to the settings file. `bc2tools settings` keeps the key when it saves.

Open a new PowerShell window, then check with `bc2tools data where work prepared-levels`. Prepare the levels you need
again, or copy the old `work\prepared-levels` folder across to keep them. Delete the old folder when you no longer
need it.

## Design choices
- **Outside the game:** the game folder is only read, so a broken prepare can never damage the game.
- **Outside the source folder:** git never sees the data, and deleting a checkout keeps it.
- **Regenerable by default:** prepared levels and caches can always be made again, so deleting them is safe.

## Limits
- If no data root is found (no variable, no setting, and the program is not inside a projects folder), prepared
  levels of a game install go to `%TEMP%\bfbc2-prepared-levels\bfbc2` instead. Set `BFBC2_DATA` to avoid this.
- The map editor's export stages and start-screen pictures do not follow the data root; they stay in the `--root`
  folder's `work\`.

## See also
- [Settings and caches](../reference/settings-and-caches.md)
- [Prepare levels](../how-to/prepare-levels.md)
