---
title: Map editor
type: reference
audience: modder
status: current
owner: editor
last-reviewed: 2026-12-12
---
# Map editor

This page lists the map editor's (`bfbc2-editor.exe`) command-line options, its files, workspaces, panels and
shortcuts. It follows the editor's option parser and its action registry; the editor's Help (the top bar's **Help**
menu) is generated from the same registry.

## Command line
```text
bfbc2-editor [level | --project <file.mapedit.json>] [--root <folder>] [--theme dark|light] [--navmesh] [--dbx <file>]
bfbc2-editor --version
```

| Option | What it does |
|---|---|
| (none) | opens the start screen: **Open project**, **Edit existing level**, **Create level** |
| `<level>` | opens that level read only, for example `mp_005`; prepares it first when it needs it |
| `--project <file>` | opens a map project on its base level |
| `--root <folder>` | the game to read: your BFBC2 folder. Without it, the folder named by `BFO_ROOT`, then an install folder beside or above the editor. `--opfor` and `--bfo` mean the same. |
| `--theme dark\|light` | the theme for this run |
| `--navmesh` | opens the level in the navmesh view mode, with the Navigation panel |
| `--dbx <file.dbx>` | opens the DBX inspector on a binary `.dbx` file |
| `--mode bfbc1\|bfbc2\|vietnam\|ww2` | the start screen opens on that set's multiplayer maps |
| `--version` | prints `bfbc2-editor <version>` |
| `--source-hash` | prints the fingerprint of the sources it was built from |

An unknown option, or an option without its value, ends the editor with exit code 2.

### Pictures without a window
`--screenshot <out.png>` draws the window offscreen, saves it and exits. It needs no display.

| Option | What it does |
|---|---|
| `--screenshot <out.png>` | draws and saves the window |
| `--size <W>x<H>` | the picture's size (default `1600x950`) |
| `--select <guid>` | selects that object and focuses the view on it |
| `--demo` | a small made-up scene instead of a level |
| `--export` | with `--project`: shows the project's Export window |
| `--install-plan` | with `--export`: also shows the install's plan (nothing is installed) |
| `--no-strip` | leaves out the campaign checklist |
| `--new-project <level>` | shows the New project form on a level |
| `--era bfbc1\|bfbc2\|vietnam\|ww2`, `--target-mode <mode>` | with `--new-project`: the form's era and mode |

## Files
| File or folder | What it is |
|---|---|
| `<name>.mapedit.json` | a map project: the base level, the level file's SHA-1, the content profile and the operation log. It never holds game files. |
| `<name>.mapedit.json.autosave` | every change, written at once; offered for recovery when it differs from the project |
| `<name>.mapedit.json.lock` | held while an editor has the project open; a second editor refuses it |
| `<name>.mapedit.json.export.json` | the Export window's settings |
| `Documents\BFBC2 Map Projects` | the default folder for new projects |
| `<root>\work\mapedit\<level-id>\stage` | an exported level, staged and checked |
| `<root>\work\editor\art` | the start screen's pictures, decoded from the game once |
| the prepared-levels folder in the data root | prepared levels; see [the data root](../explanation/data-root.md) |
| `%APPDATA%` (the window framework's storage) | the theme, the panel layout, camera bookmarks, recent projects |

`<root>` is the folder given with `--root`.

## Start screen
| Path | What it offers |
|---|---|
| **Open project** | a project file's path and the recent projects |
| **Edit existing level** | a card per set (BFBC1, BFBC2, Vietnam, WW2), then that set's multiplayer maps, each with **Open** (read only) and **New project** |
| **Create level** | a new level from an existing one, from a height map, or **Generate** (the terrain generator) |

A set's maps are listed only when they are installed in the game.

## Workspaces
| Workspace | What it is for |
|---|---|
| View | looks around the map, read only |
| Objects | selects, moves, places, copies and deletes buildings, props, vehicles and more |
| Terrain | sculpts the terrain and paints its physics material |
| Vegetation | scatters and erases vegetation (its brushes are not finished) |
| Gameplay | edits the mode's flags, spawns, objectives and areas |
| AI | edits the bots' orders and shows their navigation |

Without a project only View is available.

## View modes
| Mode | What it shows |
|---|---|
| Lit | the editor view shaded by its light |
| Unlit | flat colours, without light |
| Wireframe | the triangles' edges |
| Collision | only what the game collides with: terrain and the objects' Havok shapes |
| Navmesh | the bots' walkable ground from the level's path data |
| Cull tree | the static cull tree: each object's slot and the leaves |

**Game-accurate view** (command palette) draws the 3D view with the game's own Direct3D 11 shaders, textures and
light. Edits show in it, and clicking picks objects in it.

## Panels
Run **Show <panel>** from the command palette to open a panel.

| Panel | What it shows |
|---|---|
| Outliner | the map by kind and group, searchable |
| Properties | the selection's fields; several objects show Mixed where they differ |
| Links | what the selection references, what references it, its event connections |
| Asset browser | every placeable object of the content set, to drag into the view |
| Asset preview | a blueprint or mesh: levels of detail, parts, destruction states, textures |
| History | the project's operations; undo or redo to any point |
| Layers | hide, isolate, lock and colour layers |
| Problems | what did not load or apply, and the export's rule findings, each with **Go to** |
| Auto layout | a proposed layout of the target mode's flags, bases, M-COMs, spawns and combat areas; nothing changes until you accept it |
| Gameplay | the Gameplay tool's choices, capture points and teams, Rush stages, the round's rules |
| Navigation | the level's path data files, colouring, layers and figures |

## Shortcuts
| Keys | Action |
|---|---|
| Ctrl+Shift+P | command palette: every action by name |
| F | focus the selection |
| Esc | clear the selection |
| Alt+1 to Alt+4 | open the perspective, top, front or side view |
| L | show or hide labels |
| K | show or hide links |
| M | measure |
| Ctrl+Z, Ctrl+Y (or Ctrl+Shift+Z) | undo, redo |
| Ctrl+S | save the project |
| Delete | delete the selection |
| Ctrl+D, Ctrl+Shift+D | duplicate, deep duplicate (with the sub-objects it owns) |
| Ctrl+C, Ctrl+V | copy, paste at the pointer |
| Shift+A | place an object at the pointer |
| H, Alt+H | hide the selection, show hidden objects |
| Q, W, E, R, P | Select tool, Move tool, Rotate tool, Ruler, Polygon select |
| X | world or local axes |
| G, V, B | snap to grid, to vertices and edges, to surface |
| End | snap the selection to the ground |
| Ctrl+G, Ctrl+Shift+G | group, ungroup |
| Shift+P | path test between two clicked points |

## Mouse and camera
| Control | Views | What it does |
|---|---|---|
| Left drag | perspective | orbit |
| Middle drag | perspective | pan |
| Left or middle drag | top, front, side | pan |
| Wheel | all | zoom |
| Hold right, then W A S D, Q E | perspective | fly; Shift goes faster |
| Alt+W, then W A S D | perspective | walk at a soldier's eye height; Esc returns |
| Click, double click | all | select; select and focus |
| Right click | all | context menu |
| Alt+wheel | all | sink the selection into the surface |
| Ctrl+1 to Ctrl+9, then 1 to 9 | all | keep a camera bookmark, go back to it |

## Export commands
`mapexport.exe` runs the export without the window. It never writes the game.

```text
mapexport build    <project.mapedit.json> <export.json> --game <game folder> --out <stage folder>
mapexport check    <stage folder> --game <game folder>
mapexport validate <project.mapedit.json> --game <game folder>
mapexport rules
mapexport names    <export.json> --game <game folder> [--project <project.mapedit.json>]
```

| Command | What it does |
|---|---|
| `build` | builds the project as a new level into the stage folder |
| `check` | checks a stage; each line names a rule and says `ok` or `FAILED` |
| `validate` | prints the Problems panel's findings for a project; exit code 1 when one is an error |
| `rules` | lists every export rule with its code and severity |
| `names` | checks an export file's names against the game |

Exit code 0, or 1 with the reason on standard error. The install of a stage is `bc2tools install mapedit`; see
[`bc2tools` commands](bc2tools-commands.md).

## Graphics
The editor draws with wgpu and its game-accurate view with Direct3D 11. Its status line shows the graphics card it
uses. On a laptop with two graphics cards, Windows may give it the slower one: set `bfbc2-editor.exe` to **High
performance** in Settings > System > Display > Graphics.

## See also
- [Edit your first map](../tutorials/edit-your-first-map.md)
- [Export a map](../how-to/export-a-map.md)
- [Settings and caches](settings-and-caches.md)
