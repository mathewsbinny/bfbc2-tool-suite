---
title: Edit your first map
type: tutorial
audience: modder
status: draft
owner: editor
last-reviewed: 2026-12-12
---
# Edit your first map

In this tutorial you make a map project on Port Valdez (`mp_005`), move an object, save the project and open it again.
It takes about 15 minutes. At the end you have a project file that holds your edit, and the game's own map is
unchanged.

## What you need
- The suite built and your game folder set, as in [get started](getting-started.md).
- `<release>` below means `<suite>\rust\target\release`, the folder that holds the programs. `<game>` is your BFBC2
  folder.

## 1. Open the start screen
Start the map editor without a level. It opens on the start screen, with three paths: **Open project**, **Edit
existing level** and **Create level**.

```powershell
cd <release>
.\bfbc2-editor.exe --root "<game>"
```

## 2. Start a project on a map
1. Click **Edit existing level**. The editor shows a card for each set of maps.
2. Click the **BFBC2** card. Its multiplayer maps are listed, each with **Open** and **New project**.
3. Click **New project** on `MP_005`.

A form opens. It says that `MP_005` is never changed: the new level is a project of your edits on it.

## 3. Name the project
1. Type a name in **Name**, for example `Port Valdez North`.
2. Keep the folder in **Folder**. By default it is `Documents\BFBC2 Map Projects`.
3. Leave the era and the mode as they are, and click **Create project**.

The editor writes `<name>.mapedit.json` in that folder at once, prepares the level if it needs it, and opens the map
in the **Objects** workspace.

## 4. Move an object
1. Click a building or a prop in the 3D view. It is outlined in orange, and **Properties** shows its fields.
2. Press **W** for the Move tool. A gizmo with three coloured arrows appears on the object.
3. Drag one arrow a few metres. The object follows it.
4. Press **Ctrl+Z** to undo the move, then **Ctrl+Y** to redo it.

Each change is one step in the **History** panel, and each is written at once to an autosave file beside the project
(`<name>.mapedit.json.autosave`).

## 5. Save and reopen
1. Press **Ctrl+S** to save the project file.
2. Close the editor window.
3. Open the project again from the command line:

   ```powershell
   .\bfbc2-editor.exe --project "<projects-folder>\<name>.mapedit.json" --root "<game>"
   ```

   `<projects-folder>` is the folder from step 3. The editor loads the base map, then applies your edit: the object
   stands where you moved it.

You can also reopen it from the start screen: **Open project** lists your recent projects.

## What you built
You made a map project: a file that holds only your edits and the name of the map they apply to, never game files.
You moved an object, undid and redid it, saved and reopened the project. The same project can later be exported as a
new multiplayer level.

## Next steps
- [Export a map](../how-to/export-a-map.md): build the project as a new level and install it.
- [The map editor](../reference/map-editor.md): every workspace, panel and shortcut.
