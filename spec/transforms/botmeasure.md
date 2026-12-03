# botmeasure: the bot navigation measurement gate

`bfbc2.exe botmeasure` (its core in `rust/bc2-navbuild/src/botmeasure.rs`, the file reader `navdata.rs` beside it,
the command line `rust/bc2-cli/src/botmeasure_cli.rs`) measures, offline, how well bots can walk a level on a
path-data file: every spawn routed to the objectives of its stage, on Rush every stage's objectives to the next
stage's, with the route graph's islands, area and one-way traps. A run's figures are kept as a baseline and a later
run fails when it loses against it beyond a tolerance: the BF1943 lesson, acceptance numbers backed by measurement.
The method is round BOT0's (2026-11-28, its scratch scripts `gridnav.py`'s `mesh_measure` and `points_from_xml.py`),
ported, not called; BOT0's numbers come out again (BOTM-PAR-2). The ray-grid planner BOT0 approximated beside the
meshes (its `grid` figures) is not part of the gate: the gate measures path data.

Nothing here writes a game file. The routes are the path test's (the graph only; the game also smooths a route
through the areas, which this does not do), so a time is a lower bound on a bot's.

## 1. The points

### BOTM-PTS-1: A level's points from its prepared level XML

Status: **verified**

The level partition's XML (`DbxEdit xml`'s text; in a level's work folder `work\levels\<lv>\`, the first `<lv>.xml`
of any case under `pkg\levels\`, else under `dist\levels\`, a folder's own files before its subfolders') is read
instance by instance; an instance counts when its first `Transform` has a position (values 13-15 of its 16) more
than 1 mm from the origin on some axis. An `AlternateSpawnEntityData` is a spawn (on Rush with its team and
stages, BOTM-PTS-4). A `CapturePointEntityData` is an objective by its `Name` (its guid's first 8 characters
when the name is empty) unless `UnableToChangeTeam` is true (a team's base). An M-COM (BOTM-PTS-4) is an objective
`MCOM_<guid>` with its Rush stage. When a level has M-COMs (Rush), they are its objectives and its capture points
are not (on Rush they are the spawn bases).

[code: rust/bc2-navbuild/src/botmeasure.rs:342-470] [code: rust/bc2-navbuild/src/botmeasure.rs:530-561]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::level_xml_points]

### BOTM-PTS-2: A level's points from a stock-MP configuration

Status: **verified**

A stock-MP configuration (`work\stockmp\<lv>\config.json`, XSMP-CFG-1) gives its `spawners` (team, position,
stage) as the spawns and its `orders` (objective, position, stage) as the objectives. A spawner or order without a
position of three numbers, or a configuration without both lists, is refused. A configuration also gives the
spawners' stages (the level XML's spawn and M-COM stages are BOTM-PTS-4's).

[code: rust/bc2-navbuild/src/botmeasure.rs:485-528] [test: rust/bc2-navbuild/src/botmeasure_tests.rs::config_points_and_pairs]

### BOTM-PTS-3: The routes asked for

Status: **verified**

Objectives are kept one per (objective, stage), the first in order (a Rush M-COM's attacker and defender orders
are one objective). The spawn routes are every spawn to every objective of its stage, spawn after spawn, objective
after objective; a spawn or an objective without a stage goes with every stage. The Rush advances are every staged
objective to every objective of the next stage (stage + 1).

[code: rust/bc2-navbuild/src/botmeasure.rs:82-120] [test: rust/bc2-navbuild/src/botmeasure_tests.rs::config_points_and_pairs]

### BOTM-PTS-4: M-COMs and gold crates, with their stages, from the level's own logic

Status: **verified**

An M-COM is a placed `ReferenceObjectData` (BOTM-PTS-1's position rule) whose events reach an arm / defuse
`GameInteractionEntityData`, or whose text names an M-COM blueprint in any case: `mpobjective/mpobjective`
(BFBC2, lower case; BFBC1's Gold Rush crates `Objects/Objects/MPobjective/MPobjective`, DICE's own reference
carried through the console port) or Vietnam's `mp_objective_vietnam/` (`mp_objective_vietnam_01`; its Squad Rush
M-COMs are named `GoldCrate`, as BFBC2's are). This is the game's own marking (GAME-RUSH-1). BOTM-PTS-1's first
reading matched only the lower-case BFBC2 reference, so Vietnam's and BFBC1's objectives were missed.

Its stage comes from the level's stage logic (GAME-RUSH-1, GAME-RUSH-2), read from the partition's event
connections: an M-COM's `onDestroyed` triggers (`Trigger`) its stage counters (`MultipleTriggerEntityData`); a
counter's `OnTrigger` enables (`Enable`) the next stage's. The longest such enable chain of fed counters is the
stage order (DICE's per-team relay counters, `Team1_trigger` and `teamN_basedestructionrelaytrigger`, stand alone),
the first of that length in the events' order; the stage (0 first) is the first chain counter the M-COM feeds. An
M-COM that feeds none has no stage (BOTM-PTS-3: it goes with every stage). Read from the bundles: Vietnam Rush 3
stages of 2 (`Base 1 / 2 / 3 crates destroyed`), Vietnam Squad Rush 2 of 1, BFBC1 `*_day1` 5 of 2 and `*_day2` 3 of
2, BFBC1's campaign levels none; on the stock BFBC2 levels the same M-COMs as before, and Valparaiso's 5 stages of 2
are the stock-MP configuration's (BOTM-PTS-2) guid for guid.

The spawns' stages come from the same stage counters, as the game switches its spawn bases: the bases
(`CapturePointEntityData`) and soldier spawns (`SoldierSpawnEntityData`) start as their `Enabled` field says; stage k
begins with stage k - 1's counter's `OnTrigger` events and then stage k's counter's `OnEnabled` events, each `Enable`
/ `Disable` aimed at a base or a soldier spawn applied in the events' order (on every level read the events go to
them directly; following the event glue one or two steps further changes nothing). In a stage a soldier spawn that
a base lists (`Spawners`) is in use while one of its bases is enabled and no event has disabled the spawn itself
since; a soldier spawn no base lists, while it is enabled. An `AlternateSpawnEntityData` is a spawn of that stage
when a soldier spawn in use lists it (`AlternativeSpawnPoints`), with the soldier spawn's `Team`; once per (stage,
team), and a spawn no stage uses is left out. So each stage's spawns route only to that stage's M-COMs
(BOTM-PTS-3). Without a stage chain the spawns keep no stage. Read from the bundles: both teams' bases in every stage
of all 18 Vietnam and BFBC1 Rush levels; `nam_mp_002r` Team1 / Team2 spawns 12 / 13 (NVA Fish Market, US drop zone),
15 / 10 (NVA Shrine, US Fish Market), 12 / 11 (NVA Temple, US Shrine); `mp_harbour_day2` 8 / 5, 8 / 9, 5 / 7.

[code: rust/bc2-navbuild/src/botmeasure.rs:127-340] [code: rust/bc2-navbuild/src/botmeasure.rs:342-470]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::level_xml_mcom_stages]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::level_xml_spawn_stages]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::real_levels_mcom_stages]
[data: BOTM-PTS2 survey: 10 Vietnam Rush and Squad Rush, 15 BFBC1 and 37 prepared BFBC2 level partitions, the old and new M-COM counts and stages]

## 2. The route graph

### BOTM-GRF-1: The file's figures

Status: **verified**

A file is read as the editor's AI workspace reads it (`bc2_navbuild::navdata`: border nodes once by id, islands the
graph's connected parts largest first, each area the island of its sector's node nearest its cells, cells the areas'
0.8 m samples; no terrain heights). Its figures: route nodes and edges; islands, and islands of 25 nodes or more;
the largest island's share of the nodes in per cent (two decimals); walkable cells and their area (cells x 0.64 m²,
whole metres down); the main area (the cells whose area is on the largest island, the same way). The report names a
file by its folder and its own name only, with the first 16 hex digits of its SHA-1.

[code: rust/bc2-navbuild/src/botmeasure.rs:929-994] [code: rust/bc2-navbuild/src/navdata.rs:251-499]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::synthetic_measures]

### BOTM-GRF-2: One-way traps

Status: **verified**

From the first objective's joined node (BOTM-RTE-1), the nodes reached along the edges' directions are counted
(`reach_from_main_nodes`), and those of them from which that node cannot be reached again are one-way traps (a bot
that walks there cannot come back). Neither figure is given when the first objective joins no node.

[code: rust/bc2-navbuild/src/botmeasure.rs:879-906] [test: rust/bc2-navbuild/src/botmeasure_tests.rs::synthetic_measures]

## 3. The routes

### BOTM-RTE-1: One route

Status: **verified**

Both points are joined to the route graph as the path test joins them: the node nearest horizontally among those
within 4 m in height of the point (nodes stand 0.95 m above the ground), when it is within 15 m. On different
islands there is no route (the islands are the graph's connected parts); else the path test's A* over the file's
directed edges and stored costs (`navpath.route`, `bc2_navbuild::astar`) finds it, and its length is the node
chain's 3-D length.

[code: rust/bc2-navbuild/src/botmeasure.rs:826-844] [code: rust/bc2-navbuild/src/navdata.rs:499-585]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::synthetic_measures]

### BOTM-RTE-2: A set of routes, summarised

Status: **verified**

Of a set of routes: how many were asked, how many found, found in per cent (two decimals); of the found, the median
length (m, one decimal), the median detour (length over the straight distance between the two points, the distance
at least 1 m; three decimals), the median length's time at 3.5 m/s (running) and 6.3 m/s (sprinting) and the longest
route's time at 3.5 m/s (s, one decimal). A median of an even count is the mean of the two middle values. The
roundings are Python's `round` (the correctly rounded decimal), as BOT0's report has them.

[code: rust/bc2-navbuild/src/botmeasure.rs:806-877] [test: rust/bc2-navbuild/src/botmeasure_tests.rs::synthetic_measures]

### BOTM-RTE-3: Why a route was not found

Status: **verified**

Each route not found is counted under one reason, in this order: `no route node within 15 m of the start point`,
`... of the end point`, `the points are on different islands`, `same island, but no route along the edges'
directions` (one-way edges) - the path test's reasons without their numbers.

[code: rust/bc2-navbuild/src/botmeasure.rs:826-844] [test: rust/bc2-navbuild/src/botmeasure_tests.rs::synthetic_measures]

## 4. Parity with DICE's file

### BOTM-PAR-1: The parity column

Status: **verified**

When a level names a reference file (DICE's path data for the same world), every other file gets a column against
it, from the reported figures: routes found and Rush advances found as differences; the median route and advance
lengths, walkable area and main area in per cent against the reference's (one decimal, + more); large islands as a
difference.

[code: rust/bc2-navbuild/src/botmeasure.rs:994-1049] [test: rust/bc2-navbuild/src/botmeasure_tests.rs::parity_column]

### BOTM-PAR-2: Round BOT0's numbers come out again

Status: **observed**

On Project OPFOR BFBC2's work folder (`tests/botmeasure/bot0_plan.json`), the gate gives round BOT0's mesh figures
for its 19 levels (`measurements/all/<lv>.json`: the offline NavKit builds against the level XML's points) and its
two head-to-heads: Valparaiso Rush (the stock-MP configuration's 40 spawns and 10 M-COM stages) with NavKit's
regression file 80 of 80 routes at +1.1 % median length against DICE's and 16 of 16 stage advances, and Atacama
Conquest 48 of 48 at +6.0 % length and +31.5 % walkable area. Every figure equal, the medians and times to their
last decimal (rust/BENCHMARKS.md, "BOT-MEAS1").

[test: retired: tests/test_botmeasure.py::game] [data: 27 (level, file) measures of BOT0's 2026-11-28 report, all equal]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

## 5. The gate

### BOTM-GATE-1: A baseline, a tolerance and the losses

Status: **verified**

A run's results (format `bfbc2-botmeasure`, version 1: the constants, per level its point counts and each file's
figures, the plan's tolerance) are a baseline as they are. Against a baseline, each of its (level, file) figures
is a loss when: routes found (or advances found) fall by more than the tolerance's percentage points; unless more
routes are found than in the baseline (the median is then of a larger set), the median length grows by more than its
per cent, or no route is left, or the median detour grows by more than its amount;
large islands or one-way traps grow by more than their counts; the main island's share falls by more than its
points; the walkable area shrinks by more than its per cent. The default tolerance: 0 points, 2 %, 0.02, 0 islands,
1 point, 2 %, 0 traps. Any loss fails the run (exit code 1). A level whose files are not on the PC is skipped and
not compared, unless every level is required (`--require-all`), when the skip fails the run.

[code: rust/bc2-navbuild/src/botmeasure.rs:1079-1184] [code: rust/bc2-cli/src/botmeasure_cli.rs:307-408]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::gate_losses] [test: rust/bc2-navbuild/src/botmeasure_tests.rs::gate_losses]

### BOTM-GATE-2: The quick tier's synthetic level

Status: **implemented**

`bfbc2 botmeasure fixture <folder>` writes a synthetic level: one sector of three square areas (two 40 m squares
joined, a 10 m one apart), five route nodes with a one-way leg, a stock-MP style configuration with two Rush stages;
and the same file with the two squares' legs cut. The quick tier measures it (3 of 7 routes, median 20 m, one trap)
against `tests/botmeasure/synthetic_baseline.json`, which passes, and the cut file, which fails on routes found and
the main share; no game data.

[code: rust/bc2-navbuild/src/botmeasure.rs:1243-1364] [test: retired: tests/test_botmeasure.py::quick]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### BOTM-GATE-3: The stored baseline's format, with build records

Status: **verified**

A baseline is a results file, JSON:

```
{"format": "bfbc2-botmeasure", "version": 1,
 "about": "<free words: the round, the date>", "generator": "<the generator and version that built every file>",
 "rules": {"join_xz": 15, "join_y": 4, "run_speed": 3.5, "sprint_speed": 6.3, "cell_area_m2": 0.64,
           "large_island_nodes": 25},
 "tolerance": {"found_pct": 0, "len_median_pct": 2, "detour_median": 0.02, "islands_ge25": 0,
               "main_nodes_pct": 1, "walkable_area_pct": 2, "one_way_trap_nodes": 0},
 "levels": {"<level>": {
   "points": {"source", "spawns", "objectives", "pairs", "advance_pairs"},
   "mesh": {"<label>": {"nodes", "edges", "islands", "islands_ge25", "main_nodes_pct", "cells_0p8",
                        "walkable_area_m2", "main_area_m2",
                        "spawn_to_objective": {"pairs", "found", "found_pct", "len_median_m", "detour_median",
                                               "run_s_median", "sprint_s_median", "run_s_max", "fail_reasons"},
                        "objective_to_next_stage": {...the same, Rush only},
                        "one_way_trap_nodes", "reach_from_main_nodes", "file", "sha1",
                        "build": {"generator", "build_seconds", "peak_ram_mb", "output_bytes",
                                  "counts": {"<name>": n}}}},
   "parity": {"<label>": {"reference", "found_delta", "len_median_pct", "advance_found_delta",
                          "advance_len_median_pct", "walkable_area_pct", "main_area_pct", "islands_ge25_delta"}}}}}
```

`about`, `generator`, `tolerance`, `parity`, `objective_to_next_stage`, the trap figures and `build` (each of its
keys too) may be left out. A builder writes the file directly, or gives `bfbc2 botmeasure run` a plan with
top-level `about` / `generator` and per level `"builds": {label: {...}}`, which the results carry. The build
record (generator, wall-clock seconds, peak memory in MB, the file's bytes, the builder's own counts) is kept and
read back as written, and not gated. A baseline is a per-level summary (about 1 KB per file measured): one of every
MP level and its files stays far below the repository's 1,000,000-byte limit for a committed file.

[code: rust/bc2-navbuild/src/botmeasure.rs:626-654] [code: rust/bc2-cli/src/botmeasure_cli.rs:219-287]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::baseline_with_build_records]

### BOTM-AIR-1: Air-drop spawns are left out

Status: **verified**

An `AlternateSpawnEntityData` is an air-drop spawn when a `SoldierSpawnEntityData` lists it in its
`AlternativeSpawnPoints` and that spawner's `OnSpawn` event reaches a target event named `EnableParachute` through
the level's `EventConnections`, at any depth (a breadth-first walk from the spawner, event names compared without
regard to case). The measurement drops these spawns: a bot that parachutes in does not walk from where it lands to a
ground route's start, so counting them as ground spawns would count failed routes.

[code: rust/bc2-navbuild/src/botmeasure.rs:428-436] [code: rust/bc2-navbuild/src/botmeasure.rs:461-523]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::botm_air_excludes_parachute_orphans_and_sdm_markers]

### BOTM-AIR-2: Orphan alternate spawns are left out

Status: **verified**

When a level has `SoldierSpawnEntityData` spawners that list alternate spawns, an `AlternateSpawnEntityData` that no
spawner lists is an orphan (no player spawns there in the mode) and is dropped from the measurement.

[code: rust/bc2-navbuild/src/botmeasure.rs:428-436] [code: rust/bc2-navbuild/src/botmeasure.rs:461-523]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::botm_air_excludes_parachute_orphans_and_sdm_markers]

### BOTM-AIR-3: SDM capture points are markers, not objectives

Status: **verified**

A level whose source name (the file stem) ends in `sdm`, in any case, and that has no M-COMs has no objectives: its
`CapturePointEntityData` (capture radius 0) are invisible team and vehicle markers, not points to capture, so its
objective list is cleared and its spawns are measured without one.

[code: rust/bc2-navbuild/src/botmeasure.rs:451-455] [code: rust/bc2-navbuild/src/botmeasure.rs:525-531]
[test: rust/bc2-navbuild/src/botmeasure_tests.rs::botm_air_excludes_parachute_orphans_and_sdm_markers]

## Open questions

- The routes are the graph's; the game's smoothing through the areas (and DICE's own follow behaviour) would shorten
  them. A live run (BOT0's pass lines: 90 % of bots at their first objective within 1.5x the offline time) is the
  check of these times against play.
- The vehicle path data (`Precomputed/Vehicle`) is not measured yet.
