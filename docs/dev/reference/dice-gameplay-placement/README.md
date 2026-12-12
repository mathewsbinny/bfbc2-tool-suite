---
title: DICE's gameplay placement
type: readme
audience: developer, modder
status: current
owner: editor
last-reviewed: 2026-12-12
---
# DICE's gameplay placement

How DICE laid out gameplay on the stock multiplayer levels, measured so the map editor can warn about unusual layouts
and propose a mode's layout. These pages are frozen evidence: the scripts that measured them are retired.

| Page | What it holds |
|---|---|
| [report.md](report.md) | the study: its method, DICE's tendencies with their numbers, the proposed warning rules, the open questions |
| [distributions.md](distributions.md) | the full tables per mode and era (BFBC2, BFBC1, Vietnam; the WW2 ports separately); generated, never edited |
| [rules-check.md](rules-check.md) | the 50 proposed rules run against the stock levels (no stock level raises a warning); generated, never edited |

Measured: 70 levels (Conquest, Rush, Squad Rush and Squad Deathmatch for BFBC2, BFBC1 and Vietnam; the three WW2
Conquest ports; the five Onslaught ports described only).

## Where the results live in the code

- `rust/bc2-levelwrite/data/l1_rules.json`: the rules (IDs `L1-CQ-*`, `L1-RU-*`, `L1-SD-*`, `L1-AL-*`, `L1-HT-*`),
  built into `bc2_levelwrite::rules`. The spec names them as an external index (`spec/transforms/validation.md`).
- `rust/bc2-levelwrite/data/l1_a1_params.json`: a typical layout per mode, built into `bc2_levelwrite::autolayout`.
- `rust/bc2-levelwrite/src/placement.rs`: the measurements the rules need, run on the edited level; the map editor's
  Problems panel shows each warning with the stock range.

The raw measurements (every level, mode and metric with the source objects' GUIDs and positions) are game-derived data
and are not in this repository. The report's file names (`l1_*.py`, `l1_measurements.json`) name the retired
measuring scripts; `git log` on this folder finds them.
