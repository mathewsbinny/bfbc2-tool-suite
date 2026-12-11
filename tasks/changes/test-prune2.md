Round TEST-PRUNE2: dead and duplicated tests pruned (the CI test audit, the user's rulings of 2026-12-11); the game tier runs green.

### Changed
- `bc2tools test game` skips tests ignored as `blocked: <TASK>: ...` (a task's proof, waiting for that task) or `tool: ...` (a recorder or a measurement run by hand): the TOOL-11 and ONS-PORT-01 proofs, the 10,000-stroke benchmark and the inspector recorder.
- The stock Rush wiring sweep, the Conquest flag-unit sweep and the per-era announcer and mode checks run again in the game tier, leaving the Onslaught levels to one ONS-PORT-01 proof; the Rush sweep no longer expects Napisal's `ons_mp_005gr`.
- The quick-tier tests that read the game copy are game tier: CI reports them as ignored instead of passing them unrun.
- bc2-convert, bc2-formats' shader-database reader and bc2-gamefs' mesh index re-export xenolith's copies (xenolith pinned at a commit of its main); their tests are xenolith's. The shader-database merge, the level and terrain shader tools and the texture converter stay the suite's for now (XM-DEDUPE2).
- The whole-export game tests keep one export per era; DICE's model groups round-trip on one level per era.

### Removed
- `tests/goldens` (26 MB of the retired Python tests' answers that nothing read) and the runner's goldens entries and retired-Python list.
- Project OPFOR's WW2 install into the game copy (`bfbc2 install plan / apply / revert / marks`) and the mod manager (`bfbc2 mods`); `bfbc2 install mapedit` stays.
- bc2-install's never-compiled features `levelbuild`, `rebuild` and `onslaught`.
- Tests that pinned Python, NumPy or argparse behaviour without DICE evidence (PY1), outside the NavKit crates.
