---
title: bc2-causeway
type: readme
audience: developer
status: current
owner: nav
last-reviewed: 2026-12-12
---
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

`--root` (old name `--opfor`) is the root the level was prepared from (default `BFO_ROOT`, else `battlefield-opfor` beside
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

Ground cover (`GCOV`, round BOT-18a; `src/ground.rs`): the terrain's undergrowth as the game draws it, per 1 m cell the
tallest-hiding undergrowth type and its weight. The `<level>.visual.res` patch shaders name each layer's undergrowth
group (`UgMesh`: density, mask window, scales, view distance); the mask atlas (`<level>.masktileatlas.res`) holds the
painted masks; the layer weights follow the shader's `UgMaskShaders` blend (top layer down, `rest * mask`, an overlay at
the bottom), the keep share VEG-UG-7's mask window. A type's height is its mesh's LOD0 bound times the mean Y scale,
its coverage `1 - exp(-density^2 * footprint)`. Rule layers above the bottom (slope / altitude masks computed in the
shader) and the destruction layer (empty on a fresh level) give no cover; the scene's `ground_cover` META line lists
them. Scenes without undergrowth carry no `GCOV` and keep their bytes.

## Building, and why this crate is outside the workspace

causeway is public (github.com/mathewsbinny/causeway). This crate depends on it by git revision (`rev` in
`Cargo.toml`; causeway pins nemesis by git too), so a clean clone and CI resolve it. It is still its own workspace:

- `rust/Cargo.toml` excludes this folder; it has its own `Cargo.lock`. The suite's workspace job does not read it;
  the `bc2-causeway` job of `.github/workflows/checks.yml` checks it (`cargo metadata --locked`, `cargo fmt --all
  --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`).
- `bc2tools causeway ...` runs `bc2-causeway.exe` (beside `bc2tools.exe`, or `BC2_CAUSEWAY_EXE`) and says how to build
  it when it is missing.

Build and test: `cargo build --release`, `cargo test --release` (with `BFO_ROOT` set, battlefield-opfor's folder, the real-level tests compare
MP_005, MP_002 and MP_006 against CW0's measurements; without it they pass with a note), `cargo clippy --all-targets
-- -D warnings`, `cargo fmt --check`, all in this folder.

### Building against a local causeway checkout

Put a `.cargo/config.toml` in this folder (gitignored; never commit it):

```toml
[patch."https://github.com/mathewsbinny/causeway"]
causeway-format = { path = "C:/Programming/Projects/causeway/crates/causeway-format" }
causeway-build = { path = "C:/Programming/Projects/causeway/crates/causeway-build" }
causeway-runtime = { path = "C:/Programming/Projects/causeway/crates/causeway-runtime" }
```

Trap: a `Cargo.lock` written while a patch is active loses the git sources, and `cargo metadata --locked` then fails
on CI. Change the pinned `rev` and regenerate `Cargo.lock` only in a clean checkout with no `.cargo/config.toml`,
and verify `cargo metadata --locked` there before committing.
