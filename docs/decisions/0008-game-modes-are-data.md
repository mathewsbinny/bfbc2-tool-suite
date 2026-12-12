---
title: 0008. Game modes are data, and era and mode are project settings
type: decision
audience: developer, modder
status: accepted
owner: editor
last-reviewed: 2026-12-12
decided: 2026-11-19
---
# 0008. Game modes are data, and era and mode are project settings

## Context
The editor authors maps for Conquest, Rush, Squad Rush, Squad Deathmatch, Onslaught and BF1943's Air Superiority, and
modders want their own modes. DICE ships some levels per mode (for example MP_005GR and MP_005SR).

## Decision
- **A mode is data.** A mode definition says which gameplay entities it needs and their rules (flags, stages, M-COMs,
  capture areas in the air, tickets, spawns), its GameModeData (ModeID, HUD layers, matchmaking id and bundles) and
  the validation that applies. Built-in and custom modes use the same format, and one project can carry several mode
  layouts (2026-11-16).
- **Era and mode are project settings** (2026-11-19). Any map can be exported for any multiplayer mode of the era it
  is declared for (BFBC1, BFBC2, Vietnam, WW2). The mode layer is editable project data, not a graft at export time.
  An era change gives the level the target era's kits, factions and teams.
- **The announcer follows the profile** (2026-11-19): WW2 uses BF1943's voices, Vietnam the DLC's, BFBC2 and BFBC1
  their own.
- Every combination that cannot work fails in the check and the editor with a plain message. Named canary conversions
  prove the combinations that work.

## Consequences
- A custom mode that shares a matchmaking key with another mode must not break the menus, and its description's
  GameMode must resolve at load, or the level crashes (0x74EAB3). Both were found with Air Superiority.

## Alternatives considered
- One hard-coded editor per mode: rejected; every new mode would need editor code.
