---
title: 0005. The map editor edits existing maps first, for public modders
type: decision
audience: developer
status: accepted
owner: editor
last-reviewed: 2026-12-12
decided: 2026-11-16
---
# 0005. The map editor edits existing maps first, for public modders

## Context
The suite needed a map editor for BFBC2, Vietnam and the WW2 (BF1943) content. The Map Inspector already loaded and
drew levels on the shared core.

## Decision
- **Stage 1 edits existing maps:** move, add and remove objects and gameplay entities on stock, Vietnam and WW2 maps,
  then build, install and play them. **Stage 2 makes new maps:** new terrain, imported or generated, populated with
  existing game assets.
- **The audience includes public modders:** a guided interface with validation and plain-language errors. Every step
  can still be driven from the command line.
- **The Map Inspector grows an edit mode** on the shared Rust core; the editor is not a separate tool.
- **A WW2 content profile:** a WW2 map uses WW2 kits and bundles only; modern kits are never placed on it.
- **The 3D view aims at live rendering:** terrain, water and objects drawn as the game draws them.
- First-version choices (2026-11-18): team labels name each side's faction per level and profile; the design tokens
  gain 3D-view variants and a neutral colour for objects no team owns; selection outlines show through walls; fly is
  right button plus WASD and F focuses; a Help menu; a level not yet prepared is prepared from the editor.

## Consequences
- The editor is `bfbc2-editor.exe` on `bc2-editor`, `bc2-levelwrite` and `bc2-render`.
- How it was built is [the map editor architecture](../dev/explanation/editor-architecture.md).

## Alternatives considered
- A separate editor application beside the Map Inspector: rejected; two viewers of the same levels.
