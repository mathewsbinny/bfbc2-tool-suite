---
title: 0007. A map project holds data only, never game content
type: decision
audience: developer, modder
status: accepted
owner: editor
last-reviewed: 2026-12-12
decided: 2026-11-16
---
# 0007. A map project holds data only, never game content

## Context
Modders share projects. Game content belongs to EA and may not be redistributed.

## Decision
Until a map is built and installed or exported, a project holds only data: the base level's name, the content
profile, the era and mode, the operation log, generator settings and seeds, and references to game assets by name. It
holds no copied partitions, meshes or textures. Anything the editor needs from the game is derived again at build
time, in a cache outside the project. The built or exported map is the only output that holds game content.

## Consequences
- A project stays small (kilobytes) and rebuilds on another machine from that person's own game copy.
- The level installer lives in the suite and is shared by every tool that installs a level (the editor, the stock-MP
  AI layer, the WW2 install), so no tool keeps its own copy.

## Alternatives considered
- Projects that carry the edited partitions: rejected; they would redistribute EA content and grow to megabytes.
