---
title: 0006. Stock maps are never overwritten; an edit exports as a new level
type: decision
audience: developer, modder
status: accepted
owner: editor
last-reviewed: 2026-12-12
decided: 2026-11-16
---
# 0006. Stock maps are never overwritten; an edit exports as a new level

## Context
An edited map has to install into the player's game. Writing over a stock level would damage the game copy and make
an edit impossible to undo.

## Decision
- An edited map whose base is a stock map (BFBC2, Vietnam or WW2) is always installed under a new name, with its own
  registration and description. The editor refuses to install over a stock level.
- A custom map (one the editor made and installed) may be overwritten by a later build of its own project. The install
  records which levels are custom.
- A campaign level is exported as a new multiplayer level (2026-11-18). No original is ever written.
- Each export has its own in-game name and loading picture; for a campaign base the user chooses what it loses
  (2026-11-19).

## Consequences
- The export and install pipeline checks the target name against the stock list before it writes.
- The user's goal for the export: load a level, edit it, save, export it, and find it in the level list on the next
  launch.

## Alternatives considered
- Patch the stock level in place with a backup: rejected; a failed restore leaves a broken game.
