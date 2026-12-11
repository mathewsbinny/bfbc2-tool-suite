# Frostbite 1.0 to 1.5: engine evolution (BFBC1 -> BF1943 -> BFBC2)

A normative comparison of the Frostbite 1 engine across its three shipped titles — **Battlefield: Bad Company**
(BFBC1, 2008, Frostbite 1.0, Xbox 360 / PS3), **Battlefield 1943** (BF1943, 2009, Frostbite 1.5, Xbox 360 / PS3),
and **Battlefield: Bad Company 2** (BFBC2, 2010, Frostbite 1.5, PC / Xbox 360 / PS3, plus Vietnam and Onslaught).

Every rule below records an observed or implemented boundary across the three titles, citing the converters, format
readers, and corpus audits that prove it (`xenolith/engines/frostbite/src/bfbc1/`, `spec/formats/bf1943.md`,
`rust/bc2-convert/`, and `BFBC2Game.exe` build 795745). It contains no EA game data.

## Evolution Matrix

| Subsystem | Frostbite 1.0 (BFBC1, 2008) | Frostbite 1.5 (BF1943, 2009) | Frostbite 1.5 (BFBC2, 2010) |
|---|---|---|---|
| **Platforms** | Xbox 360, PS3 | Xbox 360, PS3 | PC (Dx9/10/11), Xbox 360, PS3 |
| **Bundle container** | `.fbrb` (BE, stored/gzip) | `.fbrb` (BE, stored/gzip) | `.fbrb` (LE PC / BE console, stored/gzip) |
| **Bundle registry** | `config.zz` (no `package.mft`) | `config.zz` (no `package.mft`) | `package.mft` + `bundleManifest` + `Md5Buffer` |
| **DBX container** | Binary DBX (same grammar) | Binary DBX (same grammar) | Binary DBX (same grammar) |
| **Terrain heightfield** | `0x29` / `0x2D` BE hdr; `512` tiles | `0x2D` BE hdr | `0x31` LE/BE hdr + depth map, tree, envelope |
| **Textures** | `XenonTexture` (Xenos tiled) | `XenonTexture` (Xenos tiled) | `ITexture` (PC linear) / `XenonTexture` |
| **Meshes** | Packed `DEC3N`/`UBYTE4N`, strips | Packed `DEC3N`/`UBYTE4N`, strips | PC `float16x4`, unrolled triangle lists |
| **Shaders** | Xenos microcode | Xenos microcode (`ShaderDb` v117) | PC Dx9 / Dx10 / Dx11 + Xenos console |
| **Physics (Havok)** | `Havok-4.6.1-r1` (no `__types__`) | `Havok-4.6.1-r1` (no `__types__`) | `Havok-5.5.0-r1` (`hkClass` reflection) |
| **Navigation (Kynapse)** | HPD v1 (`1.3f`, 20 B edges, InPlace) | None shipped (no bots) | HPD v2 (12 B edges, `KynogonRuntimeMesh`) |
| **Audio framing** | `SNR`/`SNS` (v0, EA-XMA) | `SNR`/`SNS` (v0, EA-XMA) | `SPS` (v1, EA-XAS PC / EA-XMA Xbox 360) |
| **Animation trees** | Uncompiled / older `ske01` | Uncompiled / older `ske01` | Compiled `AnimTreeInfo` (`ATREE-HDR-1`) |
| **Bink movies** | 64-byte `RES\x02` wrapper | Bare / `RES` | `BinkMemory` or zero-length `RES` wrapper |
| **Destruction** | Destruction 1.0 (partial walls) | Destruction 1.5 | Destruction 2.0 (full building collapse) |
| **3D UI scenes** | Gunrack, 3D minimap (`UI3D-*`) | Minimal XBLA front end | 2D APT front end + 3D background level |

---

## 1. Architecture and platforms

### FB-EVO-1: Single multi-platform codebase from Frostbite 1.0 through 1.5

Status: **observed** · Variants: PC, Xbox 360, BF1943

Frostbite 1.0 and 1.5 share one C++ engine architecture (`Core`, `Entity`, `Physics`, `Render`, `WorldRender`,
`Terrain`, `Audio`, `Animation`, `UI`, `Aidll`, `GameSharedResources`, `GameDll`; ENG-TI-3). Even in the PC
build of BFBC2 (`BFBC2Game.exe` build 795745), the job system retains the PS3 SPU switches (`SpuJobEnable`,
`CullSpuJobEnable`, `OccluderSpuJobEnable`) and Xbox 360 thread switches (`XenonJobThread0Enable`–`5`,
`XenonDispatchJobCount`) as inert configuration fields (ENG-JOB-1).

[exe: BFBC2Game.exe strings SpuJobEnable, CullSpuJobEnable, XenonJobThread0Enable, XenonDispatchJobCount]
[doc: spec/engine/internals.md:58-100]

### FB-EVO-2: PC port added in Frostbite 1.5 (BFBC2)

Status: **inferred** · Variants: PC, Xbox 360, BF1943

BFBC1 (Frostbite 1.0) and BF1943 (early Frostbite 1.5) shipped exclusively on Xbox 360 and PS3 with big-endian
resources, Xenos/RSX tiled textures, and console-packed vertex streams. BFBC2 (2010) introduced the Windows PC
target with little-endian resources, Direct3D 9 / 10 / 11 shader databases (SHDB-HDR-3), linear `ITexture`
layouts (TEX-HDR-2), EA-XAS audio on PC (XAS-FRM-1), and `package.mft` mount registration.

[doc: spec/formats/bf1943.md:1-18]
[doc: spec/formats/shaderdb.md:1-30]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from observed; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

---

## 2. Containers and resource format evolution

### FB-FMT-1: FBRB container invariant; registration and movie wrappers changed

Status: **implemented** · Variants: PC, Xbox 360, BF1943

The `.fbrb` archive format (`FbRB` magic, big-endian header length, gzipped or stored entry table + payload;
FBRB-HDR-1, FBRB-HDR-2) is unchanged across BFBC1, BF1943, and BFBC2. Packaging around it evolved:

- **Registration:** BFBC1 and BF1943 ship `config.zz` with no `package.mft` and no `bundleManifest` (B43-BNDL-1).
  BFBC2 introduced `package.mft`, `bundleManifest`, and `Md5Buffer` level checksums (model/registration.md).
- **Bundle naming:** BF1943 uses `reduced-level` and `ui/multiplayer` with no `ingame` or `loader` bundles
  (B43-BNDL-1); BFBC2 splits levels into `level-00`, `terrain-00`, `ingame`, and `loader` (BNDL-KIND-1).
- **Bink movies:** BFBC1 wraps pre-rendered Xbox 360 `Output/xenon/movies/*.res` streams in a 64-byte `RES\x02`
  prefix before the `BIKi` header; BFBC2 ships bare `BinkMemory` resources inside bundles (BINK-RES-1) or
  out-of-bundle `.bik` files with zero-length `RES` headers (BINK-OUT-1).

[code: xenolith:engines/frostbite/src/bfbc1/mod.rs:92-105]
[doc: spec/formats/bf1943.md:44-67]
[doc: spec/formats/bink.md:1-40]

### FB-FMT-2: Terrain heightfield header growth (`0x29` -> `0x2D` -> `0x31`) and `512` tiles

Status: **implemented** · Variants: PC, Xbox 360, BF1943

`TerrainHeightfield` evolved across three header sizes (TERR-HF-1, TERR-HF-8, TERR-HF-13):

- **Frostbite 1.0 compact (`0x29` bytes, BFBC1):** 41-byte big-endian header; also uses `512 x 512` sub-terrain
  tiles in addition to `64`, `128`, `256`, `1024`, `2048`.
- **Frostbite 1.0 extended / early 1.5 (`0x2D` bytes, BFBC1 / BF1943):** 45-byte big-endian header omitting the
  trailing 4-byte `A` tail-length field.
- **Frostbite 1.5 (`0x31` bytes, BFBC2):** 49-byte header (`0x2D` holds `A`, the byte length of the main-block
  RLE depth map + padding) followed by the min/max quadtree and lower envelope (TERR-HF-4, TERR-HF-9–11).

[code: xenolith:engines/frostbite/src/bfbc1/mod.rs:53-58]
[code: xenolith:engines/frostbite/src/bfbc1/terrain.rs:54-120]
[doc: spec/formats/terrain.md:43-120]

### FB-FMT-3: Mesh vertex streams, textures, and shaders (console -> PC)

Status: **implemented** · Variants: PC, Xbox 360, BF1943

- **Meshes:** BFBC1 and BF1943 console `MeshData` uses big-endian packed vertex element formats (`DEC3N` `0x2B`,
  `UBYTE4N` `0x0D`) and triangle strips. BFBC2 PC expands console-only element formats to `float16x4` (`0x08`),
  unrolls triangle strips to triangle lists, and byte-swaps per element width (XCONS-MESH-1).
- **Textures:** BFBC1 and BF1943 ship `XenonTexture` (Xenos GPU macro/micro-tiled, big-endian header). BFBC2 PC
  uses linear `ITexture` (TEX-HDR-2, XCONS-TEX-1).
- **Shaders:** BF1943 ships `ShaderDatabase` version 117 containing Xbox 360 Xenos microcode (SHDB-X-1); BFBC2
  PC ships separate Dx9, Dx10, and Dx11 shader databases (SHDB-HDR-3).

[code: xenolith:engines/frostbite/src/bfbc1/mod.rs:14-16]
[code: xenolith:engines/frostbite/src/bfbc1/terrain.rs:1-21]
[doc: spec/transforms/console.md:33-58]

### FB-FMT-4: Havok physics upgrade (`4.6.1-r1` -> `5.5.0-r1`)

Status: **implemented** · Variants: PC, Xbox 360, BF1943

BFBC1 and BF1943 both use **`Havok-4.6.1-r1`** packfiles with an empty `__types__` section and no executable
class reflection (B43-HK-1, HAVOK-V461-1). BFBC2 upgraded to **`Havok-5.5.0-r1`** with full `hkClass`
reflection compiled into `BFBC2Game.exe` (HAVOK-CLS-1). Porting BFBC1/BF1943 physics to BFBC2 requires
structural layout conversion (`x360_havok::port` -> `convert` -> `finish`) and SDK banner patching.

[code: xenolith:engines/frostbite/src/bfbc1/havok.rs:11-55]
[doc: spec/formats/bf1943.md:111-120]

### FB-FMT-5: Kynapse path data upgrade (HPD v1 -> HPD v2)

Status: **implemented** · Variants: PC, Xbox 360

BFBC1 ships Kynogon **HPD v1** (`0x3FA66666` = `1.3f` magic, `0x84`-byte header, 36-byte nodes, **20-byte
edges**, trailing `Kynogon InPlace Mesh` with `0x44`-byte header and `0x64`-byte area records). BFBC2 ships
Kynogon **HPD v2** (`0x9C`-byte header, 36-byte nodes, **12-byte compacted edges**, trailing
`KynogonRuntimeMesh\0\0` with `0x50`-byte header and `0x50`-byte area records; HPD-HDR-1, KYM-REC-1). BF1943
ships no path data (no bot AI).

[code: xenolith:engines/frostbite/src/bfbc1/hpd.rs:20-34]
[doc: bfo:docs/dev/explanation/engine/dice-ai.md:91]

### FB-FMT-6: Audio framing evolution (`SNR`/`SNS` v0 -> `SPS` v1)

Status: **inferred** · Variants: PC, Xbox 360, BF1943

BFBC1 and BF1943 use **version 0** Wave headers with **`SNR`/`SNS`** stream framing carrying EA-XMA blocks on
Xbox 360 (WAVE-HDR-2, WAVE-STR-3). BFBC2 upgraded to **version 1** Wave headers with **`SPS`** stream framing
(WAVE-HDR-1, WAVE-STR-2), using EA-XMA on Xbox 360 and **EA-XAS** on PC (XCONS-SND-1).

[doc: spec/formats/audio.md:1-60]
[doc: spec/transforms/console.md:70-80]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

---

## 3. DBX schema and reflection evolution

### FB-SCH-1: BFBC1 (Frostbite 1.0) -> BFBC2 (Frostbite 1.5) DBX schema migrations

Status: **implemented** · Variants: PC, Xbox 360

The binary DBX container format (`dbx.md`) is unchanged across all three titles, but the reflected class schema
evolved significantly between BFBC1 and BFBC2 (audited across 12,382 BFBC1 DBX partitions against `BFBC2Game.exe`
build 795745 `typeinfo`):

- **Dropped instance classes:** `Audio.ValueRef`, `GameSharedResources.LevelReferencedAssetsData`, and
  `GameSharedResources.RichPresenceContextPair` (changed from a `DataContainer` instance in BFBC1 to a value-type
  struct in BFBC2; loading it as an instance crashes `0x0049EA77`).
- **Renamed classes:** `RegroupOrderEntityData` / `FollowOrderEntityData` -> `AreaOrderEntityData`;
  `XenonTextureAsset` -> `TextureAsset`; `XenonTexture` -> `ITexture`.
- **Field wrapping & renaming:** single-reference `Mesh1p` / `Mesh3p` wrapped into `<array>` `Meshes1p` /
  `Meshes3p`; `EIA*` input-action enum values normalized to `Eia*` casing; `.xenonTexture` resource suffixes
  normalized to `.itexture`; `BoneFakePhysicsData.BoneId` remapped from `ske01` to BFBC2's skeleton.
- **Lighting:** shipped BFBC1 levels contain zero `StaticEnlightenEntityData` instances (using spherical-harmonic
  lightmaps and `StaticEnvmapEntityData`), and PC BFBC2 build 795745 has no `EnlightenEntityData` class (only a
  zero-field `Render.EnlightenSystem` stub).

[code: xenolith:engines/frostbite/src/bfbc1/dbx.rs:55-80]
[code: xenolith:engines/frostbite/src/bfbc1/mod.rs:5-10]

### FB-SCH-2: BF1943 -> BFBC2 DBX schema deltas

Status: **inferred** · Variants: PC, BF1943

Between BF1943 (mid-2009 Frostbite 1.5) and BFBC2 (2010 Frostbite 1.5), DICE applied the same `Mesh1p`/`Mesh3p`
-> `Meshes1p`/`Meshes3p` rename, stripped embedded persistent-weapon instances from weapon partitions, moved
`defaulthaloaimer` out of `beach/`, remapped 15 of 24 `BoneFakePhysicsData.BoneId` entries, and compiled
animation trees into `AnimTreeInfo` (B43-DBX-1). BF1943-only gameplay classes (`AirRaidEffectsData`,
`TeamVehicleProjectileEntityData`, `CarHornComponentData`, `ScorePartComponentData`, `DmzEntityData`,
`RepairStationEntityData`, `HotZoneEntityData`) are absent from `BFBC2Game.exe`.

[doc: spec/formats/bf1943.md:94-110]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from observed; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

---

## 4. Gameplay, destruction, and UI evolution

### FB-SYS-1: Destruction 1.0 -> 2.0 and game modes

Status: **inferred** · Variants: PC, Xbox 360, BF1943

- **Destruction:** Frostbite 1.0 (BFBC1) supported wall/facade damage with persistent structural frames;
  Frostbite 1.5 (BFBC2) expanded `CompositeMeshSet` health states, bangers, and full building collapse
  (`engine/destruction.md`).
- **Modes:** BFBC1 shipped Gold Rush and Conquest; BF1943 shipped Conquest and Air Superiority; BFBC2 shipped
  Rush, Conquest, Squad Rush, Squad Deathmatch, and (console DLC) Onslaught (`engine/gameplay.md`,
  `engine/onslaught.md`).

[doc: spec/engine/destruction.md:1-30]
[doc: spec/engine/gameplay.md:1-30]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from observed; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### FB-SYS-2: 3D UI scenes (BFBC1) vs 2D APT + background level (BFBC2)

Status: **inferred** · Variants: PC, Xbox 360

BFBC1 renders interactive 3D UI scenes inside its front end and HUD — notably the weapon Gunrack and 3D minimap
(`engine/ui_3d_scenes.md`, `UI3D-*`). BFBC2 relies on 2D APT Flash movies (`engine/menus.md`, `formats/apt.md`)
over a single 3D menu background level (`engine/internals.md`).

[doc: spec/engine/ui_3d_scenes.md:1-30]
[doc: spec/engine/menus.md:1-30]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from observed; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

---

## Open questions

- **PS3 (SPU / RSX) format deltas:** PS3 bundles, RSX texture swizzling, and SPU job binary layouts are not
  audited in this repository; `BFBC1` and `BF1943` rules above are verified on Xbox 360 sources.
- **BFBC1 `AnimTree` and `VisualTerrain` subtle diffs:** exact `VisualTerrain` patch-shader differences between
  BFBC1's 1.0 terrain and BFBC2's 1.5 terrain beyond heightfields (`TERR-HF-13`) remain tracked in `xenolith`.
- **BFBC2 runtime acceptance of upgraded BFBC1 HPD v2:** `upgrade_kynogon_hpd` produces valid HPD v2 bytes, but
  live in-game verification of upgraded BFBC1 campaign path data is held with `INGAME` (static only in
  `bfo:docs/dev/explanation/engine/dice-ai.md`).
