# bc2-causeway

The Battlefield: Bad Company 2 level adapter for causeway (round CW4; causeway's `docs/02-integration.md` 2.5 and
2.7): a level NavKit's prepare unpacked becomes causeway's source scene (`.cwscene`), and `bake` hands it to
`causeway-build`.

```text
bc2tools causeway scene <level> [--out <file.cwscene>] [--extent core|full] [--margin <m>] [--root <folder>]
bc2tools causeway bake <level> [--out <file.cwnav>] [--threads <n>] ...
bc2tools causeway batch [--levels a,b] [--out-dir <folder>] [--bake] [--report <file.json>] [--expect <baseline.json>] ...
bc2tools causeway measure <plan.json> [--root <folder>] [--bakes <folder>] [--out <results.json>] [--detail <routes.json>]
                           [--baseline <results.json>] [--tactical-out <file>] [--tactical-baseline <file>] [--about <text>]
```

`--root` (old name `--opfor`) is the root the level was prepared from (default `BFO_ROOT`, `OPFOR_ROOT`, else `battlefield-opfor` beside
the current folder); the level must be prepared (`bfbc2 prepare_level <lv>`: battlefield-opfor's levels go to
`<data root>\work\prepared-levels\bfo\levels\<lv>`, a legacy root's to its `work\levels\<lv>`; round BFO-DATA1). Nothing
is written to it. `--extent core` (the default) is round CW0's
core box: the soldier spawns and objective areas plus `--margin` (250 m), inside NavKit's box; `full` is NavKit's box.
`bake` writes the scene beside the `.cwnav`; today causeway-build writes the rasterised tile cache (CW1), the navmesh
once causeway's CW2 stages exist, with no change here.

## The bot gate: `measure` (round CW14)

causeway's doc 05, 5.2: botmeasure's figures (routes spawn -> objective, median detour, islands, main-island share,
walkable area) on causeway's infantry layer, written in BOTM-GATE-3's one-way format (`bfbc2-botmeasure` v1) so
`bc2-navbuild`'s gate compares them. `<plan.json>` lists the levels:

```json
{"about": "...", "levels": [{"name": "mp_002", "points": {"level_dir": "<OPFOR>/work/levels/mp_002"},
  "cwnav": "bakes/mp_002.cwnav", "meshes": {"navkit_work": "<OPFOR>/work/navkit/mp_002/pathdata.hpd"},
  "reference": "navkit_work"}]}
```

`points` is a prepared level's folder (BOTM-PTS / AIR rules) or a stock-MP config (`{"config": "<config.json>"}`);
relative paths are relative to `--root` (default: the plan's folder), `.cwnav` files to `--bakes` (default:
`--root`). Each level is measured on its `.cwnav` (label `causeway`) and on every listed
`.hpd` with the same points, so the rows compare like for like. `--out` writes the results, `--detail` the failed
routes and the tactical summary per level (lanes per objective from each spawn group, sniper perches within 150 m),
`--baseline` gates against stored results (exit 1 when a figure got worse), `--tactical-baseline` against stored
tactical counts (objectives with two lanes and with a sniper perch may not fall; `--tactical-out` writes them). The
stored gate (round CW14; bake the plan's levels first, `batch --bake --out-dir <folder>`):

```text
bc2tools causeway measure tests/botmeasure/causeway_plan.json --root <Project OPFOR BFBC2> --bakes <folder>
    --baseline tests/botmeasure/causeway_baseline.json --tactical-baseline tests/botmeasure/causeway_tactical.json
```

Semantics that differ from NavKit's on purpose (`src/measure.rs`): a point joins the mesh as the runtime snaps it
(within 15 m across and 4 m up or down, preferring a pair on one island), route lengths are the string-pulled path's
(shorter than NavKit's node chains, so the detour is lower for the same route), and islands are the runtime's
(portals and links), weighed by polygon area.

## What the scene holds

The module texts of `src/level.rs` (the inputs and their readers) and `src/scene.rs` (the mapping) are the reference.
In short: the 'h' / 'c' collision bodies of every placed object and static-group member, each piece tagged static,
`destructible(part, state)`, `no_nav` (`ForbidPathfinding` / `ExcludeFromPathfinding`) or `ladder`; the destruction
graph keyed as BFBC2's run-time events key it (object `Enumeration`, `PartComponentData` ordinal; causeway's
`docs/07-bfbc2-runtime-events.md`); the terrain as a grid; the water surfaces by height; ladders; vehicle spawners with
their seats' entry and exit points; helipads, docks, airstrips; soldier spawns, vehicle spawns, objectives; agent
classes. Frostbite's Y-up frame is turned Z-up (`(x, y, z)` -> `(x, z, y)`) and DICE's outward triangle winding kept.

## Building, and why this crate is outside the workspace

causeway is a local repository without a remote. A path dependency, even an optional one behind a feature, must exist
for cargo to resolve a workspace, so a suite crate depending on it would break every suite build (and CI) on a machine
without causeway. So:

- `rust/Cargo.toml` excludes this folder; it is its own workspace (its own `Cargo.lock`, started from the suite's so
  the shared dependencies have the suite's versions). The suite's workspace, its tests and CI never read it.
- causeway is found by path at `..\..\..\causeway` (the suite's checkout's sibling `causeway`; a round's worktree
  reaches it through a junction at the same relative place).
- `bc2tools causeway ...` runs `bc2-causeway.exe` (beside `bc2tools.exe`, or `BC2_CAUSEWAY_EXE`) and says how to build
  it when it is missing.

Build and test: `cargo build --release`, `cargo test --release` (with `BFO_ROOT` set, battlefield-opfor's folder, the real-level tests compare
MP_005, MP_002 and MP_006 against CW0's measurements; without it they pass with a note), `cargo clippy --all-targets
-- -D warnings`, `cargo fmt --check`, all in this folder.

### How CI should get causeway later

When causeway gets a remote, pin it like xenolith (`git = "...", tag = "vX.Y.Z"` in `[workspace.dependencies]`), move
this crate into the workspace and replace the forwarding command by an in-process call (`bc2-cli` depending on
`bc2-causeway`). Until then the alternative is vendoring a pinned copy of `causeway-format` (zero dependencies, about
3,300 lines) and `causeway-build` under `rust/vendor/causeway` with a recorded upstream commit; the path dependency
above is the smaller change for a local-only repository.
