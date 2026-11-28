The bot navigation measurement gate: how well bots can walk a level on a path-data file, measured offline in Rust
and held to a stored baseline (round BOT0's method, `spec/transforms/botmeasure.md`).

### Added

- `bfbc2 botmeasure measure | run | gate | fixture`: a level's spawns (its prepared XML's `AlternateSpawnEntityData`,
  or a stock-MP configuration's spawners) routed to its objectives (the M-COMs on Rush, the capturable points
  otherwise) on one or more `.hpd` files: routes found, Rush stage to next stage, median length and detour, the
  time at 3.5 and 6.3 m/s, islands (and those of 25 nodes or more), the main network's share, walkable and main
  area, one-way traps, and a parity column against DICE's file of the same world. `run` takes a plan of levels;
  with `--baseline` it fails (exit code 1) on any loss beyond the baseline's tolerance.
- The quick tier's `botmeasure` entry (a synthetic level, no game data) and the game tier's `botmeasure:game` (round
  BOT0's 19 levels and its Valparaiso Rush and Atacama Conquest head-to-heads against DICE's path data, gated
  against `tests/botmeasure/bot0_baseline.json`).

### Changed

- The editor's AI workspace reads path-data files with `bc2_navbuild::navdata` (moved there from `bc2-editor`,
  re-exported): the gate and the workspace read a file the same way.
