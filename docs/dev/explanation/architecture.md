# BFBC2 Tool Suite: design

Eight tools for building and debugging AI on Battlefield: Bad Company 2 maps, plus Project OPFOR BFBC2's asset
builder. They share one core: level loading, a 3D view, picking and the game's data formats.

- **Modes of the 3D view:** the inspector, the navigation studio, the tactical authoring tool and the bot
  debugger. (Since 2026-11-18 the 3D tools converge on the map editor, `rust/bc2-editor`: the inspector is retired
  into it, round GR1, and the navigation studio, round GR2 (its AI workspace); the tactical authoring tool, the bot debugger and the
  behaviour simulator are to be its workspaces: `ROADMAP.md`.)
- **Command-line tools on the same core:** the asset pipeline, the diff workbench, the behaviour
  simulator and the test harness.

This document fixes what each tool does, what they share, the file formats they write, and the order
they are built in. It is a draft for review, and it changes as the tools are built (last revised
2026-11-20: the map editor and `bfbc2.exe` in section 1, the stack in 3.4, the editor's status in 4.1 and 6; before
that 2026-11-10: one path finder and one sys.path bootstrap, section 3.5; the BF1943 import's DBX port, section 4.10;
before that 2026-10-26: the test harness, sections 4.5 and 5.5; the two tools added outside the original eight,
section 1; statuses in sections 3.1, 4.2 and 7).

## 1. The tools

| Tool | For | In short |
|---|---|---|
| **Map Inspector** (retired 2026-11-20, round GR1: in the map editor; its folder deleted in FM1, `docs/dev/reference/retired-tools.md`) | any BC2 modder | Browse a level in 3D: geometry, collision, spawns, objectives, destructibles, every placed entity. Click anything to see where it comes from and its properties. |
| **bfbc2-navigation-studio** (the map editor's AI workspace since GR2) | any BC2 modder, Project OPFOR BFBC2 | View and edit the AI's navigation data (Kynapse `pathdata.hpd`, made by NavKit). Force ground walkable or unwalkable, link areas and routes, inspect disconnected regions, annotate traversal links, test paths. Export a finished file or a side file. |
| **tactical map authoring** (planned: a map editor workspace, `docs/dev/explanation/editor-architecture.md` 10.1) | Project OPFOR BFBC2 bots | A layer above the navigation data: objectives, cover candidates, firing positions, rally points, vehicle approaches, squad routes, strategic regions. Generated as candidates, corrected by hand. |
| **bot AI debugger** (planned: a map editor workspace, `docs/dev/explanation/editor-architecture.md` 10.2) | Project OPFOR BFBC2 bots | Live view of the AI while the game runs: positions, orders, targets, path requests, tactical states, line of sight, threats, squads. |
| **bfbc2-automated-map-and-bot-test-harness** | Project OPFOR BFBC2 | Repeatable scenarios across maps, with results saved per build so changes can be compared: reachability, path tests, bot traversal, stuck detection, squad coordination, vehicle use. |
| **bfbc2-asset-pipeline** (in the core) | any BC2 modder | Batch extraction into common formats: geometry and collision to OBJ/glTF, entities and transforms, spawns and objectives to JSON, textures and materials later, dependency reports. It is the same readers the viewer uses. |
| **bfbc2-diff-workbench** | research | Binary and asset diffing: ImHex pattern files for BC2 formats, plus a report of which structures are understood and what changed, with reproducible extraction logs and hashes. |
| **AI behaviour simulator** (planned: a map editor workspace, `docs/dev/explanation/editor-architecture.md` 10.3) | Project OPFOR BFBC2 bots | Runs OPFOR's bot decision code (behaviour trees or state machines, threat scoring, squad orders, objective priorities) on simplified maps, without the game. It finds logic flaws cheaply, though not problems with controls, physics or animation. |
| **bfbc2-asset-builder** (asset builder & validator, in the OPFOR repo) | Project OPFOR BFBC2 | Turns editor outputs into versioned runtime packages for the standalone client, with schema and dependency checks and a report of missing or incompatible data. |

Added beside these eight (2026-10-26, both built; their READMEs):

| Tool | For | In short |
|---|---|---|
| **bfbc2-stockmp-ai** | any BC2 modder, Project OPFOR BFBC2 bots | Gives a stock MP level an AI layer (AI spawners, AI orders, event wiring, HasAI, PathfindingTypes, SectorOffsets, AI template) as level data, built into its bundles and checked offline. Not the tactical authoring tool: it writes game data, not annotation side files. |
| **bfbc2-menu-tools** | any BC2 modder, Project OPFOR BFBC2 | `aptcheck` (menu patches against the rules that crash the menu loader), `aptrefs` (externs, FSCommands and engine events of every movie, with the exe's name / id table), `bc2loc` (localized texts; `set` writes them), `aptgraft` (writes APT movies; grafts characters and mode cases between movies). |

Added since (2026-10-27 to 10-31, for the console Onslaught ports and the WW2 side project; their READMEs):

| Tool | For | In short |
|---|---|---|
| **bfbc2-console-convert** | any BC2 modder | Xbox 360 resources to PC: Havok physics, textures, MeshData and mesh sets (`FORMAT.md`). |
| **bfbc2-shader-tools** | any BC2 modder | The levels' shader databases: read, check, merge other levels' entries in, clone an entry for a new mesh. |
| **bfbc2-culltree** | any BC2 modder | A level's static cull tree: verify it, give objects without a place one. |
| **bfbc2-mesh-viewer** | any BC2 modder | Any model of the game with its textures as a picture; looking around a model is the map editor's asset preview (round GR3). Takes the "render meshes" part of 4.6 below. |
| **bfbc2-model-tools** | any BC2 modder | Edit skinned meshes (replace or add a part's geometry) and build simple solids on texture atlases. |
| **bfbc2-anim-tools** | any BC2 modder | Granny skeletons and animations: decode tracks and curves, move a bone's position track; convert Xbox 360 resources to the PC's format, renumbering DICE's bone table onto another skeleton. |
| **bfbc2-bf1943-import** | any BC2 modder with BF1943 | The user's Battlefield 1943 (Xbox 360) resources into BFBC2's PC formats - animations, skeletons, textures, models, physics, DBX partitions, effects and emitter atlases - each checked against DICE's own conversions where BFBC2 ships one; reads the BF1943 suite's bundles, writes only to OPFOR's work folder (section 4.10). |

Added with the Rust core (2026-11-16 on; README.md, "The Rust core"):

| Tool | For | In short |
|---|---|---|
| **the map editor** (`rust/bc2-editor`, `bfbc2-editor.exe`) | any BC2 modder | The Map Inspector's successor (section 4.1): view any map; edit a copy as a map project (objects, gameplay, layers, undo); the game-accurate view; export as a new multiplayer level for any era and mode, installed through Project OPFOR. Plan: `docs/dev/explanation/editor-architecture.md`. |
| **`bfbc2.exe`** (`rust/bc2-cli`) | every user of the command lines | The tools' command lines in one Rust binary, each the same arguments and output as its Python (README.md, "bfbc2.exe"). |

## 2. Rules

- **Game data comes from the user's own install** and is read where it is. Nothing EA-owned is shipped:
  no geometry, no level data, and no DICE path data.
- **NavKit stays clean-room.** We learn only from DICE's output files and the generator's boundary with
  DICE code. NavKit never uses the licensed Kynapse generator, and nothing in the suite bypasses its
  licence check. (The toolkit's `kynapse-map-builder` only prepares runs for someone holding a valid
  licence; it is not part of the suite.)
  When a NavKit file loads but the game's AI misbehaves on it, the runtime may be observed to find out why:
  OPFOR's probes, and short, targeted disassembly of the instructions around the failing check (no bulk
  decompiling). That says which property of the file the runtime rejects; how to produce that property
  is still taken from DICE's output files, and no Kynapse code is copied or translated into NavKit.
- **Edits never count toward DICE parity.** NavKit's parity score measures the generator alone. The
  studio's edits are for maps without DICE data, and for places shown to be beyond any rule (hand edits,
  geometry missing from the shipped game).
- **Everything the game reads stays in the game's formats.** Path data is Kynapse `pathdata.hpd`, written
  by NavKit's writer. Anything the format cannot carry goes into side files that OPFOR reads: ladder and
  jump links, tactical annotations.
- **No network traffic.** The live debugger connects to OPFOR on the same PC (127.0.0.1), which OPFOR's
  network guard allows.

## 3. The shared core (`core/`)

### 3.0 What already exists (merged into the suite with its history, 2026-10-16)

| Tool | Where | Used for |
|---|---|---|
| FbrbTool | `bfbc2-fbrb-tool` | unpacking bundles |
| DbxEdit (`dbxedit.py`, the Rust core; its window the map editor's DBX inspector since round GR4), `FORMAT.md`, fingerprints | `bfbc2-dbx-tools` | DBX reading and editing, level checks, cull-slot repair; the spec the Python reader is written from |
| `bfbc2.exe leveldiff` (LevelDiff, round EX1) | `rust/bc2-formats` (`dbxedit::leveldiff`), the map editor's Diff panel | field-level diffs of `.dbx` files |
| crash reader | `bfbc2-automated-map-and-bot-test-harness/crash-reader` | in-game test failures |
| console readers | `bfbc2-console-readers` | Xbox 360 sources |
| NavKit: `navkit.py`, `navkitGUI.pyw`, generator, `navdiff`, `navparity`, `navcompare`, `ordercheck` | `bfbc2-auto-navkit` | navigation data, and the parity numbers (baseline A) the studio's difference view shows |
| `testrun.bat` | Project OPFOR BFBC2 | starting a level in the game and reporting the outcome |

### 3.1 Data layer

| Source | How it is read | Status |
|---|---|---|
| `.fbrb` bundles | FbrbTool unpack; read-only access without unpacking in `core/bfbc2core/fbrb.py` (2026-10-26: entry list and single entries; used by the test harness); since 2026-11-16 the same reader in Rust (`rust/bc2-formats` `fbrb`, through `bc2_native`) behind the same functions; since 2026-11-18 (round F1a) only the Rust one, with packing and unpacking | works; the Rust reader identical to the Python one on every bundle of the game copy (`core/tests/test_fbrb_native.py --game`, against the recording since F1a); the bundle cache since round E3e (README.md, "The Rust core") |
| binary `.dbx` (entities, transforms, properties) | a Python reader written from `bfbc2-dbx-tools/FORMAT.md` (no exe calls, fast), `core/bfbc2core/dbx.py`; since 2026-11-16 the same reader in Rust (`rust/bc2-formats`, through `bc2_native`) runs behind the same functions; since 2026-11-18 (round F1a) only the Rust one: the Python reader was retired, its answers kept as recordings (`core/tests/dbx_golden*.json`) | works (2026-10-16): XML identical to DbxEdit's on all 31,404 fingerprinted files (`core/tests/test_dbx.py`, full tier); the Rust reader identical to the Python one on all 48,120 distinct corpus files (`core/tests/test_dbx_native.py --game`, against the recording since round F1a) |
| object collision (`*_Havok.res`) | NavKit's `hkpack.py`; since round F1a `core/bfbc2core/collision.py` in Rust (`bc2_scene::collision`) | works for the shapes NavKit uses; other shape types to add |
| static model groups (instance transforms) | `*_HavokAsset` partitions | works in NavKit |
| terrain heights | `Terrains/<level>/<level>.Heightfield-000.res` (in `terrain-00.fbrb`) | decoded (`core/bfbc2core/terrain.py`, section 7 question 1): a 1024² or 2048² grid of 16-bit heights, matching the in-game terrain to within 4.5 cm |
| water | `<terrain>.Water.Mesh.res` (geometry), `<terrain>.Water.res` (drawing copy), in `terrain-00.fbrb` | decoded (`core/bfbc2core/water.py`, section 7 question 2): every level's water mesh, and each triangle's shader (water, coast, wakes, river) |
| surfaces measured in game | NavKit's samples (`work\navsample\*.bin`, `navsample.py`) | works; the terrain fallback when a level's heightfield cannot be read |
| navigation data | NavKit's `hpdtool.py` and `kymesh.py` (byte-exact reader and writer) | works |
| spawn points, AI orders and patrol routes | level partition entities (as NavKit's `levelobjects` and `ordercheck` read them) | works |
| objectives (M-COMs, flags), destructibles, vehicles and vehicle spawns | level partition entities, and each placed object's blueprint | read (`core/bfbc2core/level.py`): M-COMs are `mpobjective` blueprints, flags `CapturePointEntityData`; a placed object's group comes from its blueprint's object type (`StaticModelEntityData` with health states or part links = destructible; `DynamicModelEntityData`, `LadderEntityData` ...); teams from `Team` / `InitialOwnerTeam` (alternate spawns: their spawner's); areas and routes are `AreaGeometryEntityData` chains |
| terrain name and placement | `TerrainEntityData` in the level partition | its `TerrainAsset` names the terrain (mode variants share their base map's: MP_009GR uses `mp_009`). Its transform is **not** applied to the heights: on 11 of 13 campaign levels it moves the terrain 1-59 m, but the stored heights unmoved match the game |

### 3.2 Scene model

A `Level` holds:

- **entities:** GUID, type, name, partition, transform, blueprint, and the properties from the DBX tree;
- **meshes:** collision triangles per entity and per static-group member, terrain and water;
- **navigation layers:** areas, outlines, portals, border portals, route graph, islands, detailed zones;
- **annotation layers:** from the tactical tool.

Every drawable item keeps a link to its source (file, partition, instance GUID, field path), so picking
can always say where something comes from.

### 3.3 View and interaction

- **Camera:** orbit, pan and zoom around a point, plus a free-fly mode (WASD and mouse), with a 360° view
  and bookmarked views per level.
- **Picking:** ray against a bounding-volume hierarchy of triangles, then entity bounds and navigation
  geometry. Clicking selects; hovering shows a tooltip.
- **Layers:** each can be shown or hidden, with its own colour scheme (areas by island, by sector, or by
  difference against a reference file) and transparency.
- **Selection and editing:** box, polygon prism (a drawn outline with a height range) and single item;
  undo and redo; a command log (every edit as a reproducible command, like DbxEdit's edit scripts).
- **Panels:** properties of the selection, search (GUID, type, name, value), layers, edit history,
  messages.

### 3.4 Stack

- Python 3.12+ (see below).
- The suite's Rust core (`rust/`, since 2026-11-16): the formats, the level loader and the heavy logic run there,
  through the `bc2_native` module; the map editor is Rust (egui on wgpu, Direct3D 11 for its game-accurate view),
  and `bfbc2.exe` runs the command lines (README.md, "The Rust core", "bfbc2.exe").
- `moderngl` with `glfw` and Dear ImGui (`imgui-bundle`) were the Python 3D tools' view and panels (`core/viewer.py`);
  since the Navigation Studio's retirement (round GR2) no tool used them, and round RT3 retired `viewer.py` and
  dropped them from `requirements.txt`.
- `numpy`.

NavKit's Python code (reader, writer, sector build, checks) is used directly. That is the main reason for
Python: "force walkable, then rebuild the affected sectors" runs in-process, with no port of the
generator. Every library is under a permissive licence (MIT, zlib, BSD).

The suite as a whole needs Python 3.12+: `pyproject.toml` targets it, and its ruff and mypy settings are checked by
the quick tier.

### 3.5 Paths and imports (2026-11-09)

- **One sys.path bootstrap: `suite_paths.py`** (quality round 3). Every tool, module and test finds the suite
  root from its own file and names the folders it imports from (`suite_paths.use('core', 'navkit-tools')`). Each
  folder is added once, so `sys.path` no longer grows per call. Each folder stays importable on its own, as Project
  OPFOR BFBC2's scripts use them.
- **One path finder: `core/bfbc2core/paths.py`** (architecture step M1, `ARCHITECTURE_AUDIT.md` 4.4 and 8.3). It
  finds the root the tools read (`find_opfor`: the given folder, `BFO_ROOT`, then `battlefield-opfor`
  inside, beside or above the suite; since round BFO-DATA1 the legacy `project-opfor-bfbc2` is never discovered (retired
  2026-12-11; round REPO-05 removed `OPFOR_ROOT`), and
  prepared levels of battlefield-opfor and a game install live in the data root: `bc2_gamefs::game::work_dir`), its game copy and exe, the suite's built tools (`find_tool`) and the sibling projects
  (`sibling`: bf1943-tool-suite), the data root (`data_root`: `BFBC2_DATA`, the settings file's `data_root`,
  `_data` beside the suite) and BF1943's data in it (`bf1943_xenon`). It raises `GameCopyNotFound` / `ToolNotFound`.
  - The nine older locators (`navkit.find_opfor`, `menucommon.find_opfor`, `shaderdb.find_opfor`,
    `convert.default_exe`, `crashreader.find_exe`, `detailed.opfor_root`, the bf1943import ones, `pipeline.Paths` /
    `level.load`) are thin wrappers over it. Each keeps its own search order, signature, exception type and message.
    The differences found in M1 were kept on purpose; the module docstring lists them.
  - No path is hard-coded any more (detailed.py's went).
  - `paths.py` imports only `os` and `sys`, so OPFOR's scripts can use it with nothing but `core` on `sys.path`.
    OPFOR's own `opforcore.paths` delegates to it.
- **Still to do** (`ARCHITECTURE_AUDIT.md` 8.3): `meshview.Index` to the shader tools (M3), NavKit's library split
  out of `navkit.py` (M4), core's NavKit model (M5), the shared helpers (M7) and the later steps.

## 4. Tool scopes

### 4.1 Map Inspector (first), then the map editor

- **Load:** a level from the game copy, by name.
- **Draw:**
  - terrain, collision meshes (static groups and placed objects) and water;
  - spawn points (per team, human or AI);
  - objectives (Rush and Onslaught M-COMs, Conquest flags);
  - destructible objects, vehicles and vehicle spawns;
  - AI orders and patrol routes (the level's own AreaOrder and PatrolOrder data).
- **Click anything** to see its type, GUID, partition, blueprint, transform and full property tree, with
  references you can follow to other entities.
- **Search, filter by type, measure** distances and heights.

**Retired (round GR1, 2026-11-20):** everything above is in the map editor (`rust/bc2-editor`), which replaced the
Map Inspector; `docs/dev/explanation/editor-architecture.md` 9.1 says where each feature went (its folder was deleted
in round FM1: `docs/dev/reference/retired-tools.md`).

**Map editor (planned 2026-11-16; built since 2026-11-18).** The Map Inspector gets an edit mode: first editing existing maps (BFBC2,
Vietnam, WW2), then new maps from imported or randomized terrain populated with existing assets, for public
modders too. The architecture plan is `docs/dev/explanation/editor-architecture.md` (milestones E1-E6, S2, S3).
Status 2026-11-20: built in Rust as `rust/bc2-editor` (rounds G1 - G4, E2, E2b, R5 - R5c, E3 - E3d, GR1; README.md,
"The map editor"): viewing every level, map projects with an operation log, the game-accurate view, and export of
an edited map as a new multiplayer level for any era and mode with install / uninstall through Project OPFOR (built
and checked offline, not yet tested in the game). Next: gameplay tools (E4), terrain (E5), vegetation (E6), Create
Level from a height map (E7); `ROADMAP.md`.

### 4.2 bfbc2-navigation-studio

(Round GR2, 2026-11-20: the Studio's window was retired; what follows is the map editor's AI workspace now -
`docs/dev/explanation/editor-architecture.md` 3.4a and 9.2. The folder keeps `overlay.py`'s headless exports.)

- **Generate:** run NavKit on a level, with its sampling settings, from the studio. Sampling starts the
  game (NavKit measures levels through OPFOR's in-game sampler), so the studio asks first. Building from
  existing samples does not need the game. (2026-10-26: NavKit's `navsample_offline.py` computes the same
  samples from the level's collision without the game; not yet wired into `navkit.py` or the studio.)
- **View:**
  - areas coloured by island, sector or pitch; outlines, portals, border portals and the route graph;
  - detailed zones;
  - a difference view against a reference file (DICE's, or an earlier build), from NavKit's `navdiff`.
- **Edit:** each edit is recorded as an operation (§5.1).
  - force a region walkable or unwalkable, then rebuild the affected sectors;
  - add or remove seeds, to keep or drop an island;
  - link two areas, add or remove route edges;
  - annotate traversal links (ladders, jumps, vaults, drops);
  - mark regions as AI-only or vehicle-only (vehicle-only needs vehicle path data: NavKit builds it since
    2026-10-26 with `tools\navvehicle.py`, not yet part of `navkit.py`; region marking not built).
- **Inspect:** disconnected regions (islands sorted by size, with the nearest connection to the main
  network), unreachable spawns and objectives.
- **Path test:** pick two points and see the route over the route graph and areas, its cost, or why
  there is none (which island each point is on, and where they are closest).
- **Output:**
  - a finished `pathdata.hpd` (written by NavKit's writer and checked by reading it back), for your own
    installs and for maps without DICE data;
  - or a side file (§5.1), applied by `navkit apply` (§5.2) when a level is built or installed. This is
    the shareable form, and the only form for edits to DICE's files.

### 4.3 Tactical map authoring (when OPFOR's bot layer takes shape): a map editor workspace

Planned as a map editor workspace (the user, 2026-11-19); its plan - the layers, the candidate generators and the
annotation file (section 5.3) - is `docs/dev/explanation/editor-architecture.md` 10.1. Its placeholder folder
`bfbc2-tactical-map-authoring-tool` was deleted in round FM1 (`docs/dev/reference/retired-tools.md`).

### 4.4 Bot AI debugger (as soon as AI runs in OPFOR; first for the game's own AI): a map editor workspace

Planned as a map editor workspace (the user, 2026-11-19); its plan - OPFOR's telemetry module (section 5.4) and
the live view over the level - is `docs/dev/explanation/editor-architecture.md` 10.2. Its placeholder folder
`bfbc2-bot-ai-debugger` was deleted in round FM1 (`docs/dev/reference/retired-tools.md`).

### 4.5 bfbc2-automated-map-and-bot-test-harness (grows from now on)

- **Offline tests** (no game):
  - spawn-to-objective reachability for every team and spawn;
  - unreachable-region detection;
  - path-test batteries;
  - NavKit parity (`navparity`).
- **In-game tests** (through OPFOR's `testrun.bat` and the debugger's telemetry):
  - a level loads and reaches the match;
  - bot traversal (bots reach given points within a time);
  - stuck detection (no progress for N seconds);
  - squad coordination and vehicle use.
- **Results:** saved per named run, as NavKit's parity runs are, and compared between runs to show
  whether a change improved things.

**Design (M5, 2026-10-26; `harness.py`, details in the folder's README).**

- **A test run** is one `harness.py run <name>`: per level, the level's points (soldier spawns; AI targets -
  AreaOrders, M-COM stations, capture points, mission objectives; AI orders and patrol waypoints), and per
  path-data file - `dice` (DICE's original), `navkit` (NavKit's build), `installed` (what the game loads, when not
  DICE's) - the results of the file tests; then the level's AI-readiness checks and its in-game checks. It records
  the date, the PC, the suite commit (and uncommitted changes), the options, and each file's sha1.
- **A result** has a status - pass, fail, warn, info (a measurement without an expectation), skip, hold (needs the
  game), error (could not run; traceback in the log) - a summary line, flat numeric metrics, detail lines and, where
  points are involved, per-pair or per-point bits for point-by-point comparison.
- **Infantry points only.** The infantry tests take infantry points; spawner markers, vehicle spawns (land, sea, air,
  stationary weapon), another map's spawns off this map's ground, objective markers, bases (capture points on
  M-COM levels), points on water and airborne points are classed and counted, not tested (`testharness/classify.py`).
- **DICE's file is the reference.** NavKit's builds are measured on the same points and pairs as DICE's file;
  failures are relative to it (a target DICE reaches and NavKit does not; DICE's routes NavKit does not find). An
  absolute expectation DICE's own file misses is a warning there, since DICE's data works in the game.
- **Test kinds, offline:** `structure` (hpdcheck), `reachability` (spawns -> targets over the directed route graph,
  points joined through the area they stand on; islands), `battery` (seeded random ground-point pairs from DICE's
  cells and spawn -> target pairs through the path test, `navpath`; success, refusals by cause, route length
  against DICE's), `orders` (a route node near every AI order, on an area), `offsets` (the file's sector ids
  against the level's SectorOffsets asset), `parity` (navparity's measures, taken from saved navparity / navregress
  runs or measured and cached, judged by `navregress.compare`), `level` (AI readiness from the game copy's
  bundles: HasAI, AI spawners, real templates, templates and their partitions in the load set, kits, AreaOrders,
  the SectorOffsets asset, installed path data - Project OPFOR BFBC2's validation criteria, battlefield-opfor's `docs/plans/opfor/STOCK_MP_AI_PLAN.md` 6.3).
- **Comparison:** `harness.py compare <base> <new>` per level, file key, test and metric, each metric with a
  direction (higher / lower / closer to 1.0 better, or a count) and a tolerance; worse beyond it, or a test that
  starts failing, is a regression (exit code 1). The format is section 5.5.
- **Tiers:** quick (every kind on data built in the test, seconds), game (a run on sp_009 and sp_004_b, a
  repeat without regression, a damaged file flagged; about a minute cached), by hand (every level with DICE data,
  before and after a NavKit change).
- **In-game tests plug in through the run's `ingame` part.** Now: `harness.py import-log` turns a session of the
  user's own `opfor.log` into three checks - the level loads and AI init runs, the SectorOffsets loads read the
  asset, pathfinders appear after spawning. **On hold (needs playtest):** the harness calling `testrun.bat` per
  level; the telemetry tests of M6 (bot traversal, stuck detection, squads, vehicles), which will read recordings
  of the stream in 5.4; and the player's judgement (bots fire, advance, defend).

### 4.6 bfbc2-asset-pipeline (in the core; geometry and entities in M1)

- **Command line:** `bfbc2-extract <level> --geometry obj|gltf --entities json --deps report.json`, and
  the same for any bundle.
- **One code path:** it uses the core's data layer, so whatever the viewer can show, the pipeline can
  export.
- **Dependency report:** the partitions and resources a level or bundle needs, and where each is found
  (which bundle), with missing ones flagged. This doubles as the game-wide search index ("where is X
  defined, who uses it").
- **Textures, materials and render meshes:** later, when the inspector needs them. Existing community
  converters are called as external tools where their licence does not allow reusing their code.
- **Every run writes a log:** inputs with SHA-1, tool versions, outputs with SHA-1.

### 4.7 bfbc2-diff-workbench (alongside research, from M2)

- **ImHex pattern files** (`patterns/*.hexpat`) for BC2's formats, so a file can be viewed as structure
  and two files diffed by field in ImHex: `pathdata.hpd`, `.fbrb`, the binary DBX header and tree,
  terrain heightfields, Havok packfiles, then others as they are researched.
- **`bfbc2-coverage <file>`:** which byte ranges of a file our readers understand, and which are still
  unknown. It tracks research progress per format.
- **`bfbc2-bindiff <a> <b>`:** for known formats, changed fields by structure, using `bfbc2.exe leveldiff`, `navdiff`
  and DbxEdit's parser; for unknown ones, changed byte ranges with their offsets.
- **Extraction logs and hashes**, so any finding can be reproduced from the same inputs.

### 4.8 AI behaviour simulator (with OPFOR's bot layer): a map editor workspace

Planned as a map editor workspace (the user, 2026-11-19); its plan - the engine-independent bot decision library,
the simplified map, scenarios, what is out of scope - is `docs/dev/explanation/editor-architecture.md` 10.3. Its
placeholder folder `bfbc2-ai-behavior-simulator` was deleted in round FM1 (`docs/dev/reference/retired-tools.md`).

### 4.9 bfbc2-asset-builder: asset builder & validator (in the Project OPFOR BFBC2 repo)

- **Inputs:** NavKit output and side files, tactical annotations, level ports and recipes (such as the
  console Onslaught builds), menu patches.
- **Output:** versioned runtime packages for OPFOR's standalone client: bundles registered in
  `package.mft`, `bundleManifest` and the startup bundle; side files in place; backups kept for clean
  uninstall.
- **Checks before packaging:**
  - schemas of the side files;
  - `DbxEdit check` on every level, and `DbxEdit fixslots` where a level uses another level's cull
    trees;
  - references resolved across bundles;
  - path data present for every level that needs it, and read back after writing.

  (NavKit's parity is a development measure, not a packaging check: campaign levels ship with DICE's
  own path data.)
- **Report:** missing, incompatible or outdated data.
- **It absorbs** the import scripts (`import_onslaught.bat` and its manifest, startup and campaign-fill
  helpers), the Nelson Bay Onslaught import step that is still to be written, and the bundle manager
  (OPFOR backlog item 8). The installer builds on it.

### 4.10 bfbc2-bf1943-import: the DBX port (rewritten 2026-11-09)

A BF1943 partition is ported onto BFBC2's schema by `dbxport.py`, with BFBC2's own data as the ground truth. The
rewrite (battlefield-opfor's `docs/research/opfor/DBXPORT_DEEP_AUDIT.md`) replaced first-of-type templates and silent fallbacks with
the pieces below. Each piece is a rule written down in the module docstring and tested in
`tests/test_dbxport_rules.py`.

- **The catalogue (`dbxcatalogue.py`).** One pass over every stock partition (84,733) gives:
  - the classes BFBC2 has, with the executable's names;
  - each type's fields in DICE's order and the shapes DICE writes per field path;
  - enum values, and whole-number or float evidence per 4-byte field;
  - array item prototypes and a class default per type;
  - guid -> partition for all 606,896 instances.

  It is cached beside meshview's index and rebuilt when a bundle or the exe changes.
- **Ranked templates.** `Templates` (`from_index` by partition name; folders are read sorted, and a missing partition
  is `MissingTemplate`) keeps every candidate. `choose` ranks them, and each choice is a `template` record:
  1. DICE's counterpart by guid;
  2. the caller's paired donors;
  3. the pool's instance by role (input actions, slot, position among its type);
  4. the catalogue's class default.
- **One reference resolver** over (partition, guid), in order:
  1. local;
  2. a partition that will exist (`ours=` with its guids, the catalogue, the caller's `resolve`);
  3. relocated, only when the guid is in exactly one BFBC2 partition;
  4. the caller's stand-in for the target (`'partition/guid'`, a partition, `'partition/*'`, None, `TEMPLATE`), then
     the counterpart's own reference, then a field-wide stand-in;
  5. otherwise null, recorded.

  A template's value is never substituted for another role's, and `ROLE_GUARDS` refuse what a template adds into the
  wrong role.
- **The schema gate.** Every field's shape is checked against the template and the catalogue. A shape no converter
  handles (`ENUM_NUMBERS`, bool -> the target's number type, `ONE_TO_ARRAY`, `RENAMED`, `NESTED`, `INLINE`, an empty
  curve) is a `SchemaError`, or a `schema` record with `schema='report'`. Partitions BFBC2 cannot hold, such as the
  3p soldier anim trees' aim tables and the achievements, fail instead of porting wrong.
- **Value passes** after the alignment:
  - EIA spellings;
  - seat-hint texts;
  - bone indices on BFBC2's skeleton (`BoneTables`);
  - DICE's conventions for the soldiers' weapons (`objects/weapons/` only), scored by `dbxparity --predict` (`bfbc2 dbxparity`).
- **Structured reports.** `port` returns `(bytes, Report)`. The Report is the old text lines (callers that read lines
  keep working) built from `records` (`Record(path, action, old, new, source, step, note, partition)`); callers read
  those instead of parsing text. effectport's report is a `Report` too, holding every partition's records. This is
  architecture step M6 for dbxport and effectport, and M8 (sorted folders) came with it.
- **Proof against DICE.** `tests/test_dbxport_fair.py` ports every partition both games ship on a fair pool (never
  the partition's own instances) and checks it against DICE's version. It runs in the game tier; `--quick` runs 7
  partitions in the quick tier.

## 5. File formats

### 5.1 Navigation side file: `<level>.navtune.json`

```json
{
  "format": "bfbc2-navtune", "version": 1,
  "level": "Levels/MP_005", "base": {"kind": "navkit", "sha1": "..."},
  "operations": [
    {"op": "walkable",   "region": {"polygon": [[x, z], ...], "y": [low, high]}, "value": true,
     "by": "name", "when": "2026-10-16T12:00:00"},
    {"op": "unwalkable", "region": {"box": [x0, y0, z0, x1, y1, z1]}},
    {"op": "seed",       "at": [x, y, z]},
    {"op": "unseed",     "at": [x, y, z]},
    {"op": "link-areas", "a": [x, y, z], "b": [x, y, z]},
    {"op": "route-edge", "a": [x, y, z], "b": [x, y, z], "action": "add"},
    {"op": "traversal",  "kind": "ladder", "bottom": [x, y, z], "top": [x, y, z], "two-way": true},
    {"op": "note",       "at": [x, y, z], "text": "..."}
  ]
}
```

Operations are recorded by position, not by area index or node id, so they still apply after the level
is regenerated. The order matters, and every operation records who made it and when (`by`, `when`;
shown on the first one above). `by` is the name of the PC the edit was made on (Windows' computer name)
unless the user sets another name.

**Bases (decided 2026-10-16):** the normal base is NavKit's output - NavKit builds the level, the edits go
on top, and `navkit apply` re-applies them after every rebuild. Region edits (walkable, unwalkable, seeds)
are allowed only on a NavKit base. On a DICE base (kept where DICE's data is still better than NavKit's)
only additive edits are allowed: links, route edges, traversal annotations and notes. `base` names the file the edits were made on:
- `navkit`: NavKit's output for the level;
- `dice`: the level's own path data. Only the side file can be shared then, never the edited file,
  which would contain DICE's data.

Its `sha1` lets `navkit apply` warn when the base has changed since.

### 5.2 `navkit apply <level> <navtune>`

Status (2026-10-16): walkability operations work (`navkit.py apply <level> [--navtune file] [--out file]`, a full
rebuild), and link and edge operations are written into the route graph (both nodes in one sector; on a DICE
base into a copy of DICE's file, never shared), and traversal operations go to `<level>.traversal.json`
(format in `rust/bc2-navbuild/src/graphedit.rs` since round NK1; `navtraversal.py` before): each annotation with its ends, the route node and island
at each end, and whether it joins two islands. Every run writes `<output>.report.txt`; `--install` installs
the result with its traversal file (`<game>\Output\win32\ai\levels\<level>\infantry\<level>.traversal.json`,
where OPFOR's bot layer will read it).

Applies a side file:

- **Walkability operations** feed into NavKit's build, which then rebuilds the affected sectors.
- **Link and edge operations** are applied to the written data.
- **Traversal links** the format cannot carry go into `<level>.traversal.json` for OPFOR.

The result is checked by reading it back, and reported. The same command is used by OPFOR's import
steps and by the installer.

### 5.3 Tactical annotations: `<level>.tactical.json`

Typed annotations, each with a position, orientation, extent, team relevance, game-mode relevance and
source (generated or hand-made). The schema is fixed when the bot layer's needs are known.

### 5.4 Telemetry stream

JSON lines over 127.0.0.1 TCP, from OPFOR to the debugger, one frame per update:
`{"t": ..., "soldiers": [...], "squads": [...], "events": [...]}`. The schema is fixed with the first
OPFOR telemetry module, and is versioned.

### 5.5 Test harness runs: `<OPFOR>\work\harness\runs\<name>.json`

```json
{
  "format": "bfbc2-harness-run", "version": 1, "name": "nightly", "date": "2026-10-26 23:40", "host": "PC name",
  "suite": {"commit": "9d085a9", "changed": false}, "options": {"levels": ["sp_004_b"], "pairs": 200, "seed": 1},
  "seconds": 312,
  "levels": {"sp_004_b": {
    "name": "SP_004_B", "notes": ["..."], "points": {"sources": 107, "targets": 69, "orders": 310},
    "files": {
      "dice":   {"path": "...", "sha1": "...", "size": 0, "tests": {"structure": RESULT, "reachability": RESULT,
                 "battery": RESULT, "orders": RESULT, "offsets": RESULT}},
      "navkit": {"path": "...", "sha1": "...", "size": 0, "tests": {"...": RESULT, "parity": RESULT}}},
    "level":  {"has-ai": RESULT, "ai-spawners": RESULT, "ai-templates": RESULT, "templates-loaded": RESULT,
               "kits-loaded": RESULT, "orders": RESULT, "offsets-asset": RESULT, "path-data": RESULT},
    "ingame": {"loads-ai-init": RESULT, "offsets-read": RESULT, "pathfinders": RESULT,
               "bot-traversal": RESULT, "stuck": RESULT, "squads": RESULT, "vehicles": RESULT}}}
}
```

`RESULT` is `{"status": "pass|fail|warn|info|skip|hold|error", "summary": "...", "metrics": {"name": number},
"details": ["..."], "seconds": 1.2, "data": {...}}`; `data` holds the pair or point bits (`"1"` reached / routed /
near a node, `"0"` not, `"-"` a point without a route node) and, for batteries, a key of the point set, so two runs
on the same points compare pair by pair. A newer version is refused by older readers. Caches beside it
(`work\harness\cache`: navigation data, bundle listings and entries, parity rows) can be deleted at any time.

## 6. Order of work

| Milestone | Delivers | Also gives |
|---|---|---|
| M1 | the core: data layer (Python DBX reader, collision, terrain heightfield), scene, view, camera, picking, panels (done 2026-10-16) | |
| M2 | Map Inspector: entities, spawns, objectives, destructibles, properties, search (done 2026-10-16; water added the same day; retired in GR1: `docs/dev/reference/retired-tools.md`) | |
| M3 | Navigation Studio, viewing: navigation layers, islands, detailed zones, difference view against DICE (done 2026-10-16: `bfbc2-navigation-studio/README.md`, `core/bfbc2core/navdata.py`) | the 3D view for NavKit's parity work |
| M4 | Navigation Studio, editing: regions, seeds, links, traversal annotations, path test, finished file and side file, `navkit apply` (steps 1-6 done 2026-10-16: `bfbc2-navigation-studio/README.md`; step 7, an in-game check that the game's AI uses a hand-made link, open) | |
| M5 | Test harness, offline: reachability, path batteries, parity, saved runs (the suite's own tests came first, 2026-10-16: `run_tests.py`; NavKit's parity runs and regression - `navparity`, `navregress`, `navboundary` - exist in NavKit, 2026-10-16 to 10-19; the harness, 2026-10-26: `bfbc2-automated-map-and-bot-test-harness/harness.py` - structure, reachability, batteries, orders, sector offsets, parity, AI readiness from the game copy's bundles, saved runs and their comparison, `import-log` for in-game sessions; running `testrun.bat` per level on hold until play-tested) | the harness's level checks for stock-MP bot maps (battlefield-opfor's `docs/plans/opfor/STOCK_MP_AI_PLAN.md` 6.3) |
| M6 | OPFOR telemetry module and Bot AI Debugger, on the game's own AI first | the harness's in-game tests |
| M7 | Tactical authoring tool, once the bot layer's needs are known | |
| E1-E6, S2, S3 | Map editor in the Map Inspector (planning: `docs/dev/explanation/editor-architecture.md`): edit existing maps, then new maps from imported or randomized terrain, then custom models (2026-11-20: the editor is `rust/bc2-editor`; viewing, map projects and export to any era and mode done, E4-E7 next: `ROADMAP.md`) | |
| alongside | asset pipeline (geometry and entities with M1; dependency report with M2; textures later), diff workbench patterns (with each format researched) | |
| with Goal 3 | the bot decision library (engine-independent) and the AI behaviour simulator; bfbc2-asset-builder with the installer | |

## 7. Open questions

1. **Terrain heightfield: resolved (2026-10-16).** Decoder in `core/bfbc2core/terrain.py`; the layout:
   - **Header (little-endian):** six floats (the world bounds: min x, y, z, max x, y, z), the grid size
     (1024 or 2048 samples per side), five more u32 (log2(size) - 3, log2(size) - 2, about 256 × size, 0, a
     count; not needed for heights), then **one byte, 0 in every level**.
   - **Heights from offset 0x31:** size × size **little-endian** u16, rows along z, columns along x,
     height = min y + value / 65535 × (max y - min y), sample (i, j) at min + (i, j) × extent / size
     (1 m on a 2048 m level). Grid squares split along the (i, j)-(i+1, j+1) diagonal.
   - **Then:** a table of u32 offsets (0, 2, 4, ...) and further data, probably level of detail; not decoded.
   - **Checked** against the in-game terrain samples of all 13 campaign levels (40 million samples): median
     error 0.1-10 mm, 99.9 % within 4.5 cm (the sampler's sphere cast has a 5 cm radius), at most 0.03 % of
     a level's samples more than 0.1 m off.
   - **Why it took a second look:** the odd byte at 0x30 makes the heights start at an odd offset. Read from
     0x30 as big-endian, the values look nearly right (a value's high byte comes from its neighbour), so
     about 20 % of samples were 1-4 m off along contour lines; the earlier test at even offsets found nothing.
2. **Water: resolved (2026-10-16).** Decoder in `core/bfbc2core/water.py`.
   - **WaterMesh** (`.Water.Mesh.res`, little-endian): u32 bodies (1 everywhere), then per body u32 vertex
     count, (f32 x, y, z) vertices, u32 index count, u32 indices. Read on all 36 levels with a terrain
     bundle, each file consumed exactly; SP_006 and SP_009 have 0 vertices (no water). Heights are per
     vertex: rivers slope (SP_02 17.9-156.8 m), seas are flat (SP_01 4.4 m).
   - **VisualWater** (`.Water.Res`): u32 10, u32 stride (36), vertex bytes, vertices (half-float position,
     normal, texture coordinates), u32 index bytes, indices (the mesh's, on 33 of 34 levels with water; SP_04
     differs), u32 slot count, the slots' shader paths, u32 range count, ranges (slot, triangles, first
     index, index count), u32 0, byte 0x46. The ranges give each triangle's shader.
   - **World frame:** the mesh is used as stored (no entity transform). Much of it lies under the terrain,
     which hides it (SP_01's sea runs under the island; on SP_02 only valley lakes show); on MP_005, 70 % of
     the water inside the terrain is 0-20 m above the ground. Not yet compared with the game in play.
   - **Next for NavKit:** test whether DICE's path data leaves out ground under water (the extra-ground gap).
3. **Traversal links in Kynapse data:** whether the format can carry a ladder or jump link the game's AI
   would use, to be tested in game. Until then, those links go to OPFOR's side file.
4. **The path test's fidelity:** routing over the graph matches what the game plans, but not its path
   smoothing. OPFOR's DLL could answer path queries from the real engine (`navquery`) for a
   check.
5. **Performance:** a whole level's collision (millions of triangles) in one view, with level-of-detail
   or culling if needed.
6. **Entity types (mostly answered):**
   - **Spawns:** `SoldierSpawnEntityData` and `AlternateSpawnEntityData` (soldiers),
     `VehicleSpawnEntityData` (vehicles).
   - **Objectives:**
     - Conquest flags are `CapturePointEntityData`.
     - Rush and Onslaught use `MissionObjectiveEntityData`, `ArmDisarmAwardEntityData`,
       `CapturePointEntityData` and the placed M-COM objects (`objects/objects/mpobjective`).
   - **Play area:** `CombatAreaTriggerEntityData`, one per team and Rush stage, each with a boundary
     polygon (`Geometry`, `SurroundingGeometry`) and the field `IsAiAllowedOutside`. This bears on
     NavKit's extra ground: DICE may have generated only inside the combat areas.
   - **Out of bounds:** `DamageAreaTriggerEntityData`.
   - **Still to identify:** destructibles (the `PredestructionEntityData` sets and destructible object
     types).
7. **Vehicle navigation data:** NavKit made infantry data only until 2026-10-26. Vehicle data (pitch 1 m, larger
   radius) is needed for vehicle-only regions and for the bots' vehicle use (Goal 4). **Since 2026-10-26:**
   `bfbc2-auto-navkit/tools/navvehicle.py` builds land-vehicle files offline (77 % of DICE's vehicle ground on 14
   levels; NavKit README "Vehicle path data", spec §2.2); boat meshes (`navwater_mesh.py`) and a cross-domain route
   planner (`navdomains.py`, `research/CROSS_DOMAIN_ROUTES.md`) are prototypes for OPFOR's bot layer. Not yet in
   `navkit.py`, the studio or a play test.
