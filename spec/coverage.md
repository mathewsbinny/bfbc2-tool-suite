---
title: Specification coverage
type: reference
audience: developer
status: current
owner: spec
last-reviewed: 2026-12-16
---
# Specification coverage

This page maps every BFBC2 system to the code that reads, writes or patches it and to the spec chapters that describe
it, and says how far each chapter goes. Use it to find the chapter for a system and to see what is still thin. Keep it
current when a round adds a chapter or a system gains a tool.

The numbers are from `bc2tools spec --coverage` on 2026-12-16 (suite main f816c15a); run it for live counts. It also
lists the rules no test cites.

**Coverage.** **covered**: the system's data and the engine's use of it are specified to the depth the planned work
needs, most rules observed or better. **thin**: some rules, but the work needs more (a format without its engine side,
an engine side without its data, or prose without rules). **none**: no rule.

**Code named.** The suite's crates (`bc2-formats`, `bc2-gamefs`, `bc2-convert`, `bc2-scene`, `bc2-render`,
`bc2-editor` the map editor, `bc2-levelwrite` its export, `bc2-install`, `bc2-navbuild`, `bc2-causeway`,
`bc2-stockmp`, `bc2-shader`, `bc2-menu`, `bc2-terragen`, `bc2-tools`, `bc2-cli`); battlefield-opfor's host
(`opfor-host`: the hooks and patches in `BFBC2Game.exe`, the eras, the menus' patches) and its bots (`opfor-bots`);
xenolith's ports (`ports/bf1943`, `ports/bfbc1`, `ports/bfbc2-console`) and middleware readers (`middleware/havok`,
`middleware/granny`). Project OPFOR BFBC2, which held the first WW2 and Onslaught ports and the game module, is
retired; spec evidence from it is cited as `opfor@<commit>:` (`README.md`, "Reading a rule").

## 1. The matrix

| System | Code | Spec chapters (rules) | Coverage | Open |
|---|---|---|---|---|
| **Containers**: FBRB, resources, BIGF, STFS, XISO | bc2-formats, bc2-tools, bc2-cli | formats/fbrb (27), res (8), bigf (3), stfs (4), xiso (2) | covered | - |
| **DBX**: binary, XML, types, references | bc2-formats (`dbx`, `dbxedit`), the editor's DBX inspector | formats/dbx (28), xmlinst (4), model/types (27), references (19) | covered | - |
| **Bundles, precedence, registration, checksum** | bc2-formats, bc2-install, bc2-levelwrite | model/bundles (16), registration (18), engine/loading (13) | covered | - |
| **Level structure, modes, gameplay** | bc2-editor, bc2-levelwrite (mode layer, validation) | model/level (31), engine/levels (6), engine/gameplay (55), transforms/validation (74) | covered | - |
| **Game modes and eras** (GameModeData, the game mod, per-era resources, licence checks) | opfor-host (`eras`, `era_table`, `levelfix`, `server_browser`), bc2-install | engine/gamemodes (24), eras (21), eras_n (13) | covered statically: every reader of GameModeData and the game mod, the mode-id compares, a patch range per reader for eras 2 and 3 and for N eras | in-game checks |
| **Terrain** (height field, patches, masks, destruction layer) | bc2-formats (`terrain`, `terrain_codec`), bc2-render, bc2-editor, bc2-terragen | formats/terrain (28), transforms/terrain_edit (24), terrain_gen (44), RNDR-TERR | covered: the main block, material map, atlas and ring re-encoded byte for byte on DICE's 30 terrains | EDIT-10 |
| **Water** | bc2-formats, bc2-render | formats/water (9), RNDR-WATER | covered | - |
| **Collision, Havok** | bc2-formats (`havok`), xenolith `middleware/havok` | formats/havok (25), collision (9) | covered | - |
| **Meshes, mesh sets** (PC and Xbox 360) | bc2-convert, bc2-editor (asset preview), xenolith | formats/mesh (26) | covered | - |
| **Textures** | bc2-convert (`texwrite`), xenolith `platform/x360-xenos-texture` | formats/texture (18) | covered | - |
| **Shader databases, Xenos** | bc2-formats (`shaderdb`), bc2-shader, xenolith `platform/x360-xenos-shader` | formats/shaderdb (36) | covered | - |
| **Shader translation** (BF1943 Xenos to HLSL) | xenolith (`engines/frostbite-shaders`, `ports/bf1943`) | transforms/shaders (15), XENOS | covered | - |
| **Rendering pipeline** (draws, order, post, shadows, LOD) | bc2-render (the game-accurate view) | engine/rendering (54) | covered | the haze pass, `MinScreenArea` (chapter's open questions) |
| **Lighting and baked data** (occlusion textures, irradiance volumes, cube maps, outdoor light) | bc2-render, bc2-levelwrite (`weather`) | engine/lighting (26) | covered | - |
| **Point lights** (`ActAsPointLight` emitters, `PointLightEntityData`) | bc2-editor (Lights overlay) | LIGHT-PT in engine/lighting | covered for placement | the per-draw choice and the instance cap (RE-01) |
| **Weather system** (states, switches, effects) | bc2-render, bc2-editor, bc2-levelwrite (`weather`) | engine/weather (13) | covered | EDIT-02 |
| **Sky, moon, god rays** | bc2-render (`sky`) | RNDR-SKY, LIGHT-SKY | covered | the panoramic clouds' composite (RNDR-SKY-3) |
| **Effects, emitters, emitter atlases** | bc2-editor (Effects overlay), bc2-levelwrite (closure) | engine/effects (22) | covered: the atlas, placement, the processor chain, evaluators and particle record | the processors' semantics |
| **Weapons and projectiles** | xenolith `ports/bf1943`, opfor-host | engine/weapons (34) | covered | - |
| **Vehicles** (entity, physics, seats, health, spawners) | xenolith ports, opfor-host | engine/vehicles (22) | covered | - |
| **Materials and the material grid** (part and hit material, penetration, impact effects) | bc2-formats (`havok`), xenolith ports | engine/materials (46) | covered | the hit material of plain objects (LIVE-02) |
| **Destruction** (health states, parts, destroyed meshes) | bc2-render, bc2-editor, bc2-levelwrite (group members) | engine/destruction (22) | covered | - |
| **Grime, dirt, camouflage** | xenolith `ports/bf1943` | MAT-TEX in engine/materials | covered (data side) | - |
| **Vegetation and undergrowth** (TreeMeshSet, undergrowth, billboards) | bc2-formats, bc2-convert, bc2-render, bc2-terragen | engine/vegetation (15) | covered: the undergrowth loader, generator, render settings and wind | EDIT-01 |
| **Animation and characters** (Granny, animation trees, aim, skeletons, kits) | xenolith `middleware/granny`, bc2-formats | formats/granny (9), aimanim (3), animtree (12), engine/animation (17) | covered: the compiled tree's blocks and node types | - |
| **Decals and roads** | bc2-render (baked strips) | engine/decals (6) | covered | EDIT-09 |
| **Audio and voice-over** | bc2-formats, xenolith `platform/x360-xma`, bc2-levelwrite (announcer) | formats/audio (19), engine/audio (17) | covered | - |
| **AI and navigation** (Kynapse) | bc2-navbuild (NavKit), bc2-causeway, bc2-stockmp, bc2-editor (AI workspace), opfor-bots | formats/hpd (38), kynapse (22), navsample (11), engine/ai (19), bot_ai (57), kynapse_runtime (21), model/ai_orders (17), transforms/navkit (22), kynapse_generation (35), stockmp (7), botmeasure (17) | covered | - |
| **Cull trees** | bc2-formats, bc2-levelwrite (`culltree`) | formats/culltree (17), transforms/culltree (8) | covered | - |
| **Menus, HUD, APT** | bc2-menu, opfor-host (`apt_*`, `console_menu`, `menu_*`), bfo `opfor-apt` | formats/apt (35), engine/menus (42) | covered (data side): the action script, the interpreter's handlers, events and externs, the HUD movies, the loading and HUD roots | the runtime past what is read |
| **Networking and hosting** | opfor-host (`net_guard`, `server_browser`) | engine/network (25) | covered statically: transports, the connection layer, settings, versions, PunkBuster, the listen path, joins, the Plasma back-end's LAN mode | run-time checks |
| **Persistence** (stats, ranks, unlocks, licences, awards) | opfor-host (`persistence`, `stats_screens`) | engine/persistence (26) | covered: data, ranks, awards, scores, the award listener and grant | - |
| **The game module's patch points** | opfor-host (`patch_sites`, `hooks`, `levelfix`) | engine/module (21), the patch-site table `engine/patch_sites/` | covered | - |
| **Streaming** (`async`, `streaming_*`, `ondemand_*`) | bc2-formats | engine/streaming (8) | covered | the mount functions |
| **BF1943 as a source** (bundles, Havok 4.6.1, DBX classes, Xenos) | xenolith `ports/bf1943` | formats/bf1943 (8, an index of the rest), transforms/ww2 (22) | covered | - |
| **Xbox 360 and the Onslaught DLC** | xenolith (`platform/x360-*`, `ports/bfbc2-console`) | transforms/console (27), engine/onslaught (15) | covered | the DLC's full content list per port |
| **Install, export, project log** | bc2-install, bc2-levelwrite, bc2-editor | transforms/install (37), export (12), projectlog (23), pack (9), dbx (8) | covered | - |
| **Options and settings** (`settings.ini`, `GameSettings`, the options screens) | opfor-host (`userdata`, `stats_screens`) | engine/settings (14) | covered | - |
| **Input** (input actions, concepts, bindings, the controls screen, the pad path) | opfor-host (`pad`, `padaimer`, `input_scheme`, `prompts`, `controller`) | engine/input (13) | covered | the control schemes |
| **Scriptability** (authoring layers, the event graph's classes, consoles, server administration) | bc2-editor, bc2-levelwrite | engine/scripting (12) | covered as a survey | EDIT-03 |
| **Dependency graphs** (the asset graph, a rebuild's step graph) | bc2-levelwrite (closure) | transforms/dependencies (18) | covered | - |
| **Game folder files outside the bundles** (movies, `database.dbmanifest`, the patcher's files) | none (copied) | formats/game_folder (6), bink (4) | covered | - |
| **Remaining resource types** (occluder, soot, animation-tree info, impulse responses, ragdolls) | copied; bc2-convert (soot) | formats/occluder (3), soot (5), animtree, IR, HAVOK-RAG | covered | the occluder's part masks |
| **The soldier** (controller, stances, cameras, recoil, FOV, aim assistance, spotting) | opfor-host (`padaimer`) | engine/soldier (11) | covered (data side) | - |
| **Teams and squads** | opfor-bots | engine/squads (4) | covered (data side) | squad size |
| **HUD data** (minimap, markers, nametags, kill cam) | bc2-menu, opfor-host (`console_hud`, `eras/onslaught_hud`) | engine/hud (8), engine/ui_3d_scenes (6) | covered (data side) | the kill cam's server side |
| **Single-player campaign** (objectives, saves, cutscenes, triggers) | bc2-levelwrite (campaign checklist) | engine/campaign (10) | covered (data side) | - |
| **Text and fonts** | bc2-formats (`loc`) | engine/text (4), formats/loc (7) | covered | - |
| **Sound graphs, voice-over trees, the mix** | bc2-formats | engine/sound_graph (6) | covered (data side) | the graphs' evaluation |
| **Engine internals** (typeinfo, memory, jobs) | the census | engine/internals (7), engine/typeinfo/ (31), middleware (11), frostbite_evolution (12) | covered | - |
| **Every DBX class** | the DBX readers | engine/data_classes (10) | covered: every class is named by a rule | - |

Section 2 lists the rule count and statuses of every chapter.

## 2. Status per chapter

Every chapter's rules by status, counted from the chapters' `Status:` lines (the same numbers as
`bc2tools spec --coverage`). A chapter's own "Open questions" section is what is open in it; the playtests and the
reverse engineering it needs are tasks RE-01 and LIVE-02.

| Chapter | Rules | Verified | Implemented | Observed | Inferred |
|---|---|---|---|---|---|
| [`engine/ai.md`](engine/ai.md) | 19 | 0 | 0 | 18 | 1 |
| [`engine/animation.md`](engine/animation.md) | 17 | 1 | 4 | 9 | 3 |
| [`engine/audio.md`](engine/audio.md) | 17 | 3 | 0 | 14 | 0 |
| [`engine/bot_ai.md`](engine/bot_ai.md) | 57 | 2 | 0 | 48 | 7 |
| [`engine/campaign.md`](engine/campaign.md) | 10 | 0 | 0 | 10 | 0 |
| [`engine/data_classes.md`](engine/data_classes.md) | 10 | 0 | 0 | 10 | 0 |
| [`engine/decals.md`](engine/decals.md) | 6 | 0 | 1 | 4 | 1 |
| [`engine/destruction.md`](engine/destruction.md) | 22 | 3 | 1 | 16 | 2 |
| [`engine/effects.md`](engine/effects.md) | 22 | 1 | 2 | 16 | 3 |
| [`engine/eras.md`](engine/eras.md) | 21 | 0 | 1 | 11 | 9 |
| [`engine/eras_n.md`](engine/eras_n.md) | 13 | 0 | 0 | 8 | 5 |
| [`engine/frostbite_evolution.md`](engine/frostbite_evolution.md) | 12 | 0 | 6 | 1 | 5 |
| [`engine/gamemodes.md`](engine/gamemodes.md) | 24 | 0 | 2 | 18 | 4 |
| [`engine/gameplay.md`](engine/gameplay.md) | 55 | 15 | 1 | 39 | 0 |
| [`engine/hud.md`](engine/hud.md) | 8 | 0 | 0 | 8 | 0 |
| [`engine/input.md`](engine/input.md) | 13 | 0 | 1 | 12 | 0 |
| [`engine/internals.md`](engine/internals.md) | 7 | 0 | 0 | 7 | 0 |
| [`engine/kynapse_runtime.md`](engine/kynapse_runtime.md) | 21 | 0 | 0 | 20 | 1 |
| [`engine/levels.md`](engine/levels.md) | 6 | 0 | 0 | 6 | 0 |
| [`engine/lighting.md`](engine/lighting.md) | 26 | 1 | 2 | 19 | 4 |
| [`engine/loading.md`](engine/loading.md) | 13 | 0 | 2 | 11 | 0 |
| [`engine/materials.md`](engine/materials.md) | 46 | 7 | 8 | 25 | 6 |
| [`engine/menus.md`](engine/menus.md) | 42 | 2 | 9 | 30 | 1 |
| [`engine/middleware.md`](engine/middleware.md) | 11 | 0 | 2 | 3 | 6 |
| [`engine/module.md`](engine/module.md) | 21 | 0 | 14 | 6 | 1 |
| [`engine/network.md`](engine/network.md) | 25 | 0 | 0 | 23 | 2 |
| [`engine/onslaught.md`](engine/onslaught.md) | 15 | 0 | 5 | 10 | 0 |
| [`engine/persistence.md`](engine/persistence.md) | 26 | 3 | 3 | 20 | 0 |
| [`engine/rendering.md`](engine/rendering.md) | 54 | 33 | 5 | 15 | 1 |
| [`engine/scripting.md`](engine/scripting.md) | 12 | 0 | 0 | 8 | 4 |
| [`engine/settings.md`](engine/settings.md) | 14 | 0 | 0 | 14 | 0 |
| [`engine/soldier.md`](engine/soldier.md) | 11 | 0 | 0 | 11 | 0 |
| [`engine/sound_graph.md`](engine/sound_graph.md) | 6 | 0 | 0 | 6 | 0 |
| [`engine/squads.md`](engine/squads.md) | 4 | 0 | 0 | 4 | 0 |
| [`engine/streaming.md`](engine/streaming.md) | 8 | 0 | 1 | 7 | 0 |
| [`engine/text.md`](engine/text.md) | 4 | 0 | 0 | 4 | 0 |
| [`engine/typeinfo/core.md`](engine/typeinfo/core.md) | 5 | 0 | 0 | 5 | 0 |
| [`engine/typeinfo/game_shared.md`](engine/typeinfo/game_shared.md) | 8 | 0 | 0 | 8 | 0 |
| [`engine/typeinfo/gamedll.md`](engine/typeinfo/gamedll.md) | 3 | 0 | 0 | 3 | 0 |
| [`engine/typeinfo/modules.md`](engine/typeinfo/modules.md) | 15 | 0 | 0 | 15 | 0 |
| [`engine/ui_3d_scenes.md`](engine/ui_3d_scenes.md) | 6 | 0 | 0 | 0 | 6 |
| [`engine/vegetation.md`](engine/vegetation.md) | 15 | 3 | 0 | 11 | 1 |
| [`engine/vehicles.md`](engine/vehicles.md) | 22 | 1 | 3 | 17 | 1 |
| [`engine/weapons.md`](engine/weapons.md) | 34 | 2 | 5 | 25 | 2 |
| [`engine/weather.md`](engine/weather.md) | 13 | 3 | 1 | 8 | 1 |
| [`formats/aimanim.md`](formats/aimanim.md) | 3 | 3 | 0 | 0 | 0 |
| [`formats/animtree.md`](formats/animtree.md) | 12 | 0 | 0 | 12 | 0 |
| [`formats/apt.md`](formats/apt.md) | 35 | 18 | 9 | 6 | 2 |
| [`formats/audio.md`](formats/audio.md) | 19 | 14 | 1 | 4 | 0 |
| [`formats/bf1943.md`](formats/bf1943.md) | 8 | 0 | 1 | 6 | 1 |
| [`formats/bigf.md`](formats/bigf.md) | 3 | 3 | 0 | 0 | 0 |
| [`formats/bink.md`](formats/bink.md) | 4 | 0 | 0 | 4 | 0 |
| [`formats/collision.md`](formats/collision.md) | 9 | 4 | 1 | 2 | 2 |
| [`formats/culltree.md`](formats/culltree.md) | 17 | 5 | 5 | 7 | 0 |
| [`formats/dbx.md`](formats/dbx.md) | 28 | 27 | 0 | 0 | 1 |
| [`formats/fbrb.md`](formats/fbrb.md) | 27 | 25 | 0 | 2 | 0 |
| [`formats/game_folder.md`](formats/game_folder.md) | 6 | 0 | 0 | 6 | 0 |
| [`formats/granny.md`](formats/granny.md) | 9 | 6 | 2 | 0 | 1 |
| [`formats/havok.md`](formats/havok.md) | 25 | 10 | 10 | 5 | 0 |
| [`formats/hpd.md`](formats/hpd.md) | 38 | 21 | 0 | 16 | 1 |
| [`formats/kynapse.md`](formats/kynapse.md) | 22 | 12 | 0 | 10 | 0 |
| [`formats/loc.md`](formats/loc.md) | 7 | 6 | 0 | 1 | 0 |
| [`formats/mesh.md`](formats/mesh.md) | 26 | 20 | 3 | 3 | 0 |
| [`formats/navsample.md`](formats/navsample.md) | 11 | 5 | 2 | 3 | 1 |
| [`formats/occluder.md`](formats/occluder.md) | 3 | 0 | 0 | 3 | 0 |
| [`formats/res.md`](formats/res.md) | 8 | 5 | 1 | 2 | 0 |
| [`formats/shaderdb.md`](formats/shaderdb.md) | 36 | 23 | 8 | 4 | 1 |
| [`formats/soot.md`](formats/soot.md) | 5 | 0 | 2 | 3 | 0 |
| [`formats/stfs.md`](formats/stfs.md) | 4 | 4 | 0 | 0 | 0 |
| [`formats/terrain.md`](formats/terrain.md) | 28 | 14 | 6 | 8 | 0 |
| [`formats/texture.md`](formats/texture.md) | 18 | 16 | 1 | 1 | 0 |
| [`formats/water.md`](formats/water.md) | 9 | 6 | 3 | 0 | 0 |
| [`formats/xiso.md`](formats/xiso.md) | 2 | 2 | 0 | 0 | 0 |
| [`formats/xmlinst.md`](formats/xmlinst.md) | 4 | 3 | 1 | 0 | 0 |
| [`model/ai_orders.md`](model/ai_orders.md) | 17 | 3 | 0 | 12 | 2 |
| [`model/bundles.md`](model/bundles.md) | 16 | 5 | 9 | 2 | 0 |
| [`model/level.md`](model/level.md) | 31 | 9 | 9 | 12 | 1 |
| [`model/references.md`](model/references.md) | 19 | 9 | 8 | 2 | 0 |
| [`model/registration.md`](model/registration.md) | 18 | 5 | 4 | 8 | 1 |
| [`model/types.md`](model/types.md) | 27 | 19 | 6 | 1 | 1 |
| [`transforms/botmeasure.md`](transforms/botmeasure.md) | 17 | 15 | 1 | 1 | 0 |
| [`transforms/console.md`](transforms/console.md) | 27 | 7 | 16 | 3 | 1 |
| [`transforms/culltree.md`](transforms/culltree.md) | 8 | 3 | 4 | 0 | 1 |
| [`transforms/dbx.md`](transforms/dbx.md) | 8 | 5 | 3 | 0 | 0 |
| [`transforms/dependencies.md`](transforms/dependencies.md) | 18 | 0 | 6 | 8 | 4 |
| [`transforms/export.md`](transforms/export.md) | 12 | 11 | 0 | 0 | 1 |
| [`transforms/install.md`](transforms/install.md) | 37 | 26 | 0 | 4 | 7 |
| [`transforms/kynapse_generation.md`](transforms/kynapse_generation.md) | 35 | 11 | 0 | 22 | 2 |
| [`transforms/levelcheck.md`](transforms/levelcheck.md) | 38 | 17 | 21 | 0 | 0 |
| [`transforms/navkit.md`](transforms/navkit.md) | 22 | 6 | 7 | 2 | 7 |
| [`transforms/pack.md`](transforms/pack.md) | 9 | 7 | 2 | 0 | 0 |
| [`transforms/projectlog.md`](transforms/projectlog.md) | 23 | 20 | 3 | 0 | 0 |
| [`transforms/shaders.md`](transforms/shaders.md) | 15 | 1 | 9 | 1 | 4 |
| [`transforms/stockmp.md`](transforms/stockmp.md) | 7 | 1 | 2 | 0 | 4 |
| [`transforms/terrain_edit.md`](transforms/terrain_edit.md) | 24 | 13 | 6 | 3 | 2 |
| [`transforms/terrain_gen.md`](transforms/terrain_gen.md) | 44 | 20 | 8 | 10 | 6 |
| [`transforms/validation.md`](transforms/validation.md) | 74 | 70 | 4 | 0 | 0 |
| [`transforms/ww2.md`](transforms/ww2.md) | 22 | 13 | 6 | 1 | 2 |
| **all: 98 files** | **1,813** | **628** | **269** | **783** | **133** |

## 3. Verifying an observed rule

An **observed** rule was seen in DICE's data or code without a test. It becomes **verified** when a check counts every
number it states. The kinds of evidence that verify one:

- **A data probe** over DICE's PC files: the Rust corpus test `rust/bc2-formats/tests/spec_corpus.rs` (one pass over
  DICE's bundles) and the game-tier tests (`bc2tools test game`).
- **The AI's data**, measured by `rust/bc2-formats/examples/ai_probe.rs`, made checks in
  `rust/bc2-formats/tests/ai_corpus.rs`.
- **DICE's placement conventions**, measured by the map editor's placement study
  (`docs/dev/reference/dice-gameplay-placement/`), re-run as a check.
- **Another corpus** (the Xbox 360 or BF1943 data): a check needs that corpus in the tests.
- **The game running** (playtests, RenderDoc captures, crash reproductions): task LIVE-02.
- **`BFBC2Game.exe` only**: verified by a playtest, or kept as reverse engineering (task RE-01).

A rule is verified only when every number it states is checked. When the data contradicts a number, correct the rule
in place and say so in it.
