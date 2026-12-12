---
title: Get started with the suite
type: tutorial
audience: modder
status: draft
owner: tools
last-reviewed: 2026-12-12
---
# Get started with the suite

In this tutorial you build the suite's programs, point them at your BFBC2 install and open your first map in the map
editor. It takes about 30 minutes, most of it the first build.

## What you need
- A 64-bit Windows PC with Battlefield: Bad Company 2 (BFBC2) for PC installed.
- About 10 GB of free disk space for the build and the first prepared levels.
- Rust from rustup, the Visual Studio C++ build tools and Git.
- No Rust knowledge: you only run the commands below.

This page uses these placeholders:

| Placeholder | Means |
|---|---|
| `<suite>` | the folder you clone the suite into, named `bfbc2-tool-suite` |
| `<game>` | your BFBC2 folder, the one that holds `BFBC2Game.exe` |

## 1. Get the source
Open PowerShell in the folder that should hold the suite and clone it. Keep the folder name `bfbc2-tool-suite`: the
tools find their data root beside a folder of that name (see [the data root](../explanation/data-root.md)).

```powershell
git clone <repository-url> bfbc2-tool-suite
```

## 2. Build the programs
The repository pins its Rust version, so rustup fetches the right toolchain on the first build. Build the command-line
tools, the map editor and the export program, one at a time:

```powershell
cd <suite>\rust
cargo build --release -p bc2-cli
cargo build --release -p bc2-editor
cargo build --release -p bc2-levelwrite --bin mapexport
```

The first build downloads the dependencies and takes several minutes. At the end, `<suite>\rust\target\release` holds
`bc2tools.exe`, `bfbc2.exe`, `bfbc2-editor.exe` and `mapexport.exe`. `bfbc2.exe` only forwards to `bc2tools.exe`;
the map editor runs it to prepare levels, so keep both beside each other.

## 3. Tell the tools where the game is
Save your game folder as a setting. The install of exported levels and the setup check use it.

```powershell
cd <suite>\rust\target\release
.\bc2tools.exe settings game-folder "<game>"
```

You should see:

```text
settings file: %USERPROFILE%\AppData\Roaming\bfbc2-tool-suite\settings.json
game folder:   <game>
```

If the folder holds no `BFBC2Game.exe`, the command says so and changes nothing.

## 4. Check your setup
`doctor` reads your setup and prints a fix for each problem it finds. It writes nothing.

```powershell
.\bc2tools.exe doctor
```

The report ends with `Nothing to fix.` (exit code 0) or with a `To fix` list (exit code 1). The report hides your
user name and PC name, so you can paste it into a bug report as it is.

## 5. Open a map
Start the map editor on Port Valdez (`mp_005`) and name your game folder as its root:

```powershell
.\bfbc2-editor.exe mp_005 --root "<game>"
```

The first time, the editor prepares the level: a progress bar shows "Unpacking the level" and the other steps, then
the map opens in the 3D view. Preparing writes only to the data root, never to the game. Later openings of the same
level skip this step.

In the 3D view, drag with the left mouse button to orbit, with the middle button to pan, and turn the wheel to zoom.
Press **Ctrl+Shift+P** for the command palette, which lists every command and its shortcut.

## What you built
You built the suite's four programs, saved your game folder as a setting, checked the setup and opened a map. The map
is read only: to change it, you make a map project.

## Next steps
- [Edit your first map](edit-your-first-map.md): a map project, an edit and a save.
- [Prepare levels](../how-to/prepare-levels.md) ahead of time, all at once.
- [The map editor](../reference/map-editor.md): its options, workspaces and shortcuts.
