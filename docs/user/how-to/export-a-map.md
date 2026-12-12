---
title: Export a map
type: how-to
audience: modder
status: draft
owner: editor
last-reviewed: 2026-12-12
---
# Export a map

Use this page when a map project is ready to play as a new multiplayer level. You get a staged, checked level, then
install it into your game, where it appears in the level list beside the stock maps.

## Before you start
- A saved map project (`<name>.mapedit.json`). See [edit your first map](../tutorials/edit-your-first-map.md).
- Your game folder saved as a setting (`bc2tools settings game-folder "<game>"`), so the install knows where to write.
- The game closed before you install or uninstall: it holds the files the install changes.

This page uses `<release>` for `<suite>\rust\target\release`, `<game>` for your BFBC2 folder and `<project>` for the
full path of your `.mapedit.json` file.

## Steps in the map editor
1. Open the project in the map editor.
2. Press **Ctrl+Shift+P** and run **Export as a multiplayer level**. The Export window opens.
3. In **Names**, fill in the **Level id**, the **Server browser** name, the on-screen name and the **Description**,
   and pick a **Picture**. The names are checked as you type: a name that clashes with a stock level or another
   export is refused, with the reason.
4. In **Level**, choose the **Era** and the **Game mode**. Only the modes that the era's stock levels have are
   offered. Choosing a target brings the donor level's flags, bases, spawns and combat areas into the project as
   editable objects, in one undo step.
5. Optional: tick **Stage the level's path data for bots** to put the level's AI path data into the export.
6. Click **Export**. While a check fails, **Export** stays disabled and its tooltip says why.

   The editor builds the level into a stage folder, `<root>\work\mapedit\<level-id>\stage`, where `<root>` is the
   folder you gave with `--root`. It then checks the stage and shows the report. Nothing in the game changes yet.
7. Optional: click **Preview export** to open the staged level read only beside the original map. **T** switches
   between them.
8. Click **Install...**. The editor shows what the install changes and writes nothing.
9. Click **Install now**. The level is copied into the game and registered in its level list.

The export settings are saved beside the project as `<name>.mapedit.json.export.json`.

## Steps from the command line
The same export and install, for scripts. It needs the `.export.json` file the Export window wrote.

1. Build the stage:

   ```powershell
   cd <release>
   .\mapexport.exe build "<project>" "<project>.export.json" --game "<game>" --out "<stage>"
   ```

   `<stage>` is an empty folder of your choice. The last line is `staged <LEVEL> in <stage> (...)`.
2. Check it:

   ```powershell
   .\mapexport.exe check "<stage>" --game "<game>"
   ```

   Each line names a rule and says `ok` or `FAILED`. The last line is `check: ok` or `check: FAILED`.
3. See what the install would change, without writing anything:

   ```powershell
   .\bc2tools.exe install mapedit plan "<stage>"
   ```

4. Install it:

   ```powershell
   .\bc2tools.exe install mapedit apply "<stage>"
   ```

Without `--game`, `install mapedit` uses your game-folder setting.

## Check that it worked
List the exported levels installed in your game:

```powershell
.\bc2tools.exe install mapedit status
```

Your level's id is in the list. In the game, the level is in the multiplayer level list under its on-screen name.

## Take a level out again
In the editor, click **Uninstall...** in the Export window, then **Uninstall now**. From the command line:

```powershell
.\bc2tools.exe install mapedit revert <LEVEL>
```

`--all` instead of a level id takes out every exported level. Every shared game file goes back to what it was.

## If something goes wrong
| Symptom | Cause | Fix |
|---|---|---|
| **Export** stays disabled | a check of the form fails | hover over **Export** to read the reason, then fix that field |
| `FAILED names: ...` | a name clashes or breaks a rule | change the name the message names |
| `no game folder: pass --game <folder>, ...` | no `--game` and no game-folder setting | run `bc2tools settings game-folder "<game>"` |
| The install refuses because a file is in use | the game is running | close the game and run the install again |
| `an install or revert was interrupted` in `bc2tools doctor` | a run stopped half way | run `bc2tools gameledger recover "<game>"` |

## See also
- [The map editor](../reference/map-editor.md)
- [`bc2tools` commands](../reference/bc2tools-commands.md)
- [Exit codes](../reference/exit-codes.md)
