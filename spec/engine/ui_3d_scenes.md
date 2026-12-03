# UI 3D Scenes: Gunrack and BFBC1 3D Minimap

**Sources.** Rounds XB3D0, GRK1–GRK4, MMAP1–MMAP2, and SPG4 (`engine/hud.md`, `HUD-MENU-1`). This chapter specifies
the Frostbite 1.5 `UI3DSystemAsset` pipeline as used for the BFBC1 Weapons & Gadgets Gunrack and the BFBC1 3D
topographical minimap, together with the conversion and host-runtime invariants enforced by `battlefield-opfor`.

## 1. The UI 3D System

### UI3D-SYS-1: `UI3DSystemAsset` scene container

Status: **inferred** · Variants: PC, Xbox 360 (BFBC1)

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

`UI3DSystemAsset` defines an isolated 3D scene rendered inside a Flash/APT UI viewport (separate from the main world
renderer). Each scene pairs a camera rig, geometry/mesh references (`RigidMeshSet` / `SkinnedMeshSet`), per-scene
lighting state, and optional camera/mesh animation tracks driven by UI ActionScript externs.

- **Data classes:** `UI.UI3DSystemAsset`, `Render.RigidMeshSet`, `Render.SkinnedMeshSet`, `Render.ShaderDatabase`.
- **Host / CLI validation:** `battlefield-opfor/crates/opfor-cli/src/era_kit_minimap.rs` and `opfor-host/src/ui_3d_scene.rs`.

## 2. BFBC1 Gunrack (Weapons & Gadgets)

### UI3D-GRK-1: Gunrack scene lighting (`GunrackLighting`)

Status: **inferred** · Variants: PC (BFBC1 era)

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

The BFBC1 Gunrack renders unlocked weapons inside the Weapons & Gadgets menu using a dedicated lighting rig
(`GunrackLighting`). Without explicit Gunrack key/fill/ambient light state, ported Xbox 360 weapon meshes render dark
or unlit under the PC menu renderer because the front-end UI viewport has no world `VisualEnvironment`.

- **Invariant:** `opfor-host` applies `GunrackLighting` defaults whenever the BFBC1 Gunrack viewport is active.
- **Code:** `battlefield-opfor/crates/opfor-host/src/ui_3d_scene.rs` (`GunrackLighting`).

### UI3D-GRK-2: Redeem-code visibility default (`REDEEM_VISIBLE_DEFAULT`)

Status: **inferred** · Variants: PC (BFBC1 era)

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

BFBC1's Weapons & Gadgets menu includes a "Find All Five" / Redeem Code slot that queries EA online services on
console. In offline PC operation, the slot is governed by `REDEEM_VISIBLE_DEFAULT` so menu navigation remains
consistent without triggering dead online prompts.

- **Code:** `battlefield-opfor/crates/opfor-host/src/ui_3d_scene.rs` (`REDEEM_VISIBLE_DEFAULT`).

## 3. BFBC1 3D Minimap

### UI3D-MMAP-1: Suppressing 2D minimap texture fallback on 3D minimap levels

Status: **inferred** · Variants: PC (BFBC1 SP & MP)

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

BFBC1 levels use a 3D mesh-based minimap rather than BFBC2's flat 2D `MinimapTexture` asset. If a BFBC1
`LevelDescriptionAsset` retains a stale or placeholder 2D `MinimapTexture` reference, the PC HUD binds the 2D texture
layer over the 3D minimap viewport.

- **Rule:** Every converted BFBC1 level's `LevelDescriptionAsset` MUST clear its 2D `MinimapTexture` reference when the
  level ships a 3D minimap scene bundle.
- **Enforcement:** `clear_description_minimap_texture` in `battlefield-opfor/crates/opfor-cli/src/era_kit_minimap.rs`
  (audited across all 15/15 BFBC1 levels in round `MMAP1`).

### UI3D-MMAP-2: 3D minimap bundle integrity

Status: **inferred** · Variants: PC (BFBC1 SP & MP)

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

Each BFBC1 level's 3D minimap bundle must contain valid PC-converted mesh set, LOD `MeshData`, and shader database
entries so the UI 3D renderer can draw the terrain silhouette without missing-mesh or donor-shader faults.

- **Enforcement:** `validate_bfbc1_3d_minimap_bundle` in `battlefield-opfor/crates/opfor-cli/src/era_kit_minimap.rs`
  (unit-tested in `era_kit_minimap::tests::mmap1_and_mmap2_clear_2d_minimap_and_validate_3d_scene_bundle`).

### UI3D-HUD-1: Console `minimapSize` scalar setter guard

Status: **inferred** · Variants: PC (BFBC1 / BF1943 HUD movies)

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

Console HUD Flash movies may pass a single scalar value to HUD setter case `0x61` (`minimapSize`) where PC
`BFBC2Game.exe` (`0x0142B7C8` / `0x00758590`) expects a structured value.

- **Rule:** `opfor-host` guards case `0x61` so scalar `minimapSize` calls are normalized safely instead of faulting.
- **Code:** `battlefield-opfor/crates/opfor-host/src/console_hud.rs`.
