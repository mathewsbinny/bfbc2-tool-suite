# Frostbite 1 / 1.5 engine middleware

A formal inventory of the third-party and EA-shared middleware integrated into Frostbite 1.0 (BFBC1) and
Frostbite 1.5 (BF1943, BFBC2): versions, binary footprint in `BFBC2Game.exe` (PC build 795745), data formats,
runtime interfaces, and cross-game conversion boundaries.

Each rule cites the format specification, engine reverse engineering, or Rust reader/converter that proves it.
No EA game data or decompiled source is included.

## Middleware Summary

| Middleware | Vendor | BFBC1 (FB 1.0) | BF1943 (FB 1.5) | BFBC2 (FB 1.5) | Spec / Format |
|---|---|---|---|---|---|
| **Havok Physics** | Havok | `4.6.1-r1` | `4.6.1-r1` | `5.5.0-r1` | [formats/havok.md](../formats/havok.md) |
| **Kynapse** | Kynogon / Autodesk | HPD v1 (`1.3f`) | Not used | HPD v2 (`Kaim::*`) | [formats/hpd.md](../formats/hpd.md), [kynapse_runtime.md](kynapse_runtime.md) |
| **FLEXnet** | Flexera / Macrovision | — | — | `CMapBuilder` gate | [ai.md](ai.md) (`AI-KY-2`) |
| **Granny 3D** | RAD Game Tools | Granny 2 (`.gr2`) | Granny 2 (`.gr2`) | Granny 2 (`.gr2`) | [formats/granny.md](../formats/granny.md) |
| **Bink Video** | RAD Game Tools | Bink 1 (`BIKi`) | Bink 1 (`BIKi`) | Bink 1 (`BIKi`, `binkw32.dll`) | [formats/bink.md](../formats/bink.md) |
| **EA APT** | Electronic Arts | `SwfMovie` (`BIGF`) | `SwfMovie` (`BIGF`) | `SwfMovie` (`BIGF`, `Apt*`) | [formats/apt.md](../formats/apt.md) |
| **EA ANT** | Electronic Arts | Animation runtime | Animation runtime | Compiled `AnimTreeInfo` | [formats/animtree.md](../formats/animtree.md) |
| **EA Audio** | Electronic Arts | `SNR`/`SNS` EA-XMA | `SNR`/`SNS` EA-XMA | `SPS` EA-XAS / EA-XMA | [formats/audio.md](../formats/audio.md) |
| **EASTL** | Electronic Arts | C++ STL | C++ STL | C++ STL (`allocator.h`) | [internals.md](internals.md) |
| **EA Plasma / FESL** | Electronic Arts | Online backend | Online backend | Plasma / Theater / FESL | [network.md](network.md) |
| **PunkBuster** | Even Balance | — | — | PC anti-cheat | [network.md](network.md) |
| **Direct3D / Xenos** | Microsoft | Xenon Xenos | Xenon Xenos | Dx9 / Dx10 / Dx11 + Xenos | [formats/shaderdb.md](../formats/shaderdb.md), [rendering.md](rendering.md) |

---

## 1. Physics: Havok

### MW-HK-1: Havok SDK versions (`4.6.1-r1` -> `5.5.0-r1`) and packfile reflection

Status: **implemented** · Variants: PC, Xbox 360, BF1943

Frostbite embeds Havok for rigid-body dynamics, raycasts, character controllers, vehicle physics, and MOPP
triangle-mesh collision (`HavokPhysicsData`: DICE wrapper + `hkPackfile`, HAVOK-RES-2, HAVOK-PF-1).

- **BFBC1 & BF1943:** `Havok-4.6.1-r1`, big-endian on Xbox 360, with an empty `__types__` section and no
  compiled class reflection (B43-HK-1, HAVOK-V461-1).
- **BFBC2:** `Havok-5.5.0-r1`, with complete `hkClass` reflection tables compiled into `BFBC2Game.exe`
  (extracted by `bc2-convert` / `xenolith` `hkclasses::classes` for endianness and version conversion;
  HAVOK-CLS-1) plus the `hkUFloat8` lookup table.

[code: xenolith:middleware/havok/src/convert.rs:577-645]
[code: xenolith:engines/frostbite/src/bfbc1/havok.rs:11-55]
[doc: spec/formats/havok.md:1-60]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

---

## 2. Navigation and AI: Autodesk Kynapse (Kynogon)

### MW-KY-1: Kynapse runtime (`Kaim::*`) and per-type pathfinding worlds

Status: **observed** · Variants: PC, Xbox 360

Frostbite uses Kynapse (`Kaim::` namespace — 1,288 MSVC-RTTI functions in `BFBC2Game.exe`, unlike Frostbite's
own classes which are built without MSVC RTTI) for navigation mesh queries, pathfinding, and dynamic obstacles
(`engine/kynapse_runtime.md`).

- The runtime creates one Kynapse world per `PathfindingTypes` entry (infantry and vehicle on campaign and
  Onslaught levels; `0x00F2EFF0` sizes memory, `0x00F1B980` initializes each world; KYRT-CFG-1).
- BFBC1 ships HPD v1 (20-byte edges, `Kynogon InPlace Mesh`); BFBC2 ships HPD v2 (12-byte edges,
  `KynogonRuntimeMesh`; FB-FMT-5).

[exe: BFBC2Game.exe 0x00F1B980, 0x00F2EFF0; 1,288 Kaim::* MSVC-RTTI functions in DC0]
[doc: spec/engine/kynapse_runtime.md:1-50]

### MW-KY-2: Compiled-in `Kaim::CMapBuilder` and FLEXnet licence gate

Status: **observed** · Variants: PC

`BFBC2Game.exe` retains Kynapse's offline path-data generator (`Kaim::CMapBuilder` `0x011460F0`,
`Kaim::CMpdBuilder`, `Kaim::CMultiMeshBuilder`, `Kaim::CPreLinker`, `kympdbhpdlinker.cpp`), though its DICE
driver (`0x00F299A0`) has no caller and `CMapBuilder` checks a **FLEXnet** developer licence that retail builds
do not ship (`AI-KY-2`). The suite never bypasses FLEXnet and never runs the licence-locked generator; NavKit
(`rust/bc2-navbuild`) is a clean Rust implementation of the generation pipeline (`transforms/kynapse_generation.md`).

[exe: BFBC2Game.exe 0x00F299A0, 0x011460F0, 0x011483D0, 0x011852E0, 0x011C5140]
[doc: spec/engine/ai.md:1-50]
[doc: spec/transforms/kynapse_generation.md:1052-1080]

---

## 3. Animation and Video: RAD Granny 3D, RAD Bink, EA ANT

### MW-GRN-1: RAD Granny 3D (`GrannyModel`, `GrannyAnimation`)

Status: **implemented** · Variants: PC, Xbox 360, BF1943

Skeletal rigs and animation clips are stored as Granny 2 (`.gr2`) payloads inside DICE's per-bone wrapper
(`GRANNY-WRAP-1`..`GRANNY-FILE-1`). Platform endianness is carried by the `.gr2` magic and converted cleanly
between Xbox 360 and PC (`GRANNY-CONV-1`).

[doc: spec/formats/granny.md:1-60]
[code: xenolith:middleware/granny/src/convert.rs:1-40]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### MW-BINK-1: RAD Bink Video (`binkw32.dll`, `BinkMemory`)

Status: **inferred** · Variants: PC, Xbox 360, BF1943

Pre-rendered cutscenes and menu loops use Bink 1 revision `i` (`BIKi`; BINK-HDR-1). On PC, `BFBC2Game.exe` loads
RAD's `binkw32.dll` (BINK-DLL-1). Resources are either bare `BinkMemory` payloads inside bundles (BINK-RES-1) or
out-of-bundle `.bik` / `.res` streams wrapped in a `RES` header (BINK-OUT-1, FB-FMT-1).

[doc: spec/formats/bink.md:1-45]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### MW-ANT-1: EA ANT compiled animation trees (`AnimTreeInfo`)

Status: **inferred** · Variants: PC, Xbox 360

BFBC2 ships compiled animation trees (`AnimTreeInfo`: 20-byte header + three blocks A/B/C with 26 `NodeInfo`
classes and baked hand IK; ATREE-HDR-1, ATREE-NODE-1, `engine/animation.md`).

[doc: spec/formats/animtree.md:1-50]
[doc: spec/engine/animation.md:1-40]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

---

## 4. UI and Audio: EA APT and EA Audio

### MW-APT-1: EA APT Flash UI (`SwfMovie`, `BIGF`, `Apt*` exports)

Status: **inferred** · Variants: PC, Xbox 360, BF1943

Front-end menus and HUD overlays run on EA's APT ActionScript VM (`Apt*` exported symbols in `BFBC2Game.exe`).
Each `SwfMovie` resource is a `BIGF` archive containing `.apt`, `.const`, and `.geo` members in the target
platform's byte order (APT-RES-1..APT-RES-3, `engine/menus.md`).

[doc: spec/formats/apt.md:1-50]
[doc: spec/engine/menus.md:1-40]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### MW-AUD-1: EA Audio (EA-XMA, EA-XAS, `SNR`/`SNS` and `SPS`, impulse responses)

Status: **inferred** · Variants: PC, Xbox 360, BF1943

Sound assets (`Wave`) use EA's audio codec stack: EA-XMA (Xbox 360 hardware XMA2, decoded in xenolith's `x360-xma`;
XMA-DEC-1) and EA-XAS (PC ADPCM, 128 samples/channel per 76-byte frame; XAS-FRM-1), packaged in `SNR`/`SNS` v0
streams (BFBC1/BF1943) or `SPS` v1 streams (BFBC2), driven by DICE's sound graph (`engine/sound_graph.md`,
`engine/audio.md`).

[doc: spec/formats/audio.md:1-60]
[doc: spec/engine/sound_graph.md:1-30]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

---

## 5. Core runtime, Networking, and Graphics APIs

### MW-CORE-1: EASTL and MSVC CRT (`MSVCR80.DLL`)

Status: **observed** · Variants: PC

`BFBC2Game.exe` is compiled with MSVC 2005 (`MSVCR80.DLL`) and uses **EASTL** for core containers and memory
allocation (`0x00420EB0` allocator, 12-byte `String` `{begin, end, capacity}`, 16-byte `Array<T>`, 20-byte
`RefArray<T>`; `tools/exedb/README.md`, `engine/internals.md`).

[exe: BFBC2Game.exe 0x00420EB0 (EASTL allocator.h), imports MSVCR80.DLL]
[doc: spec/engine/internals.md:72-88]

### MW-NET-1: EA Plasma / Theater / FESL and PunkBuster

Status: **inferred** · Variants: PC

Online matchmaking, authentication, persistence, and server browsing use EA's **Plasma / Theater / FESL**
backend, while PC multiplayer anti-cheat integrates Even Balance's **PunkBuster** (`engine/network.md`). Offline
single-player and local hosting (`hostMultiplayerLocal`) bypass both.

[doc: spec/engine/network.md:1-50]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from observed; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### MW-GFX-1: Direct3D 9 / 10 / 11 (PC) and Xenos (Xbox 360)

Status: **inferred** · Variants: PC, Xbox 360, BF1943

The renderer (`engine/rendering.md`) targets Xbox 360 Xenos microcode (`ShaderDatabase` v117 in BF1943,
`XENOS-*`) and three Windows graphics APIs in BFBC2 PC — **Direct3D 9**, **Direct3D 10**, and **Direct3D 11** —
each with its own compiled `ShaderDatabase` and vertex-layout tables (`SHDB-HDR-3`, `transforms/shaders.md`).

[doc: spec/formats/shaderdb.md:1-50]
[doc: spec/engine/rendering.md:1-40]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

---

## Open questions

- **Enlighten / Geomerics:** `BFBC2Game.exe` contains a zero-field `Render.EnlightenSystem` typeinfo stub, and
  shipped BFBC1 levels contain zero `StaticEnlightenEntityData` instances; whether any pre-release Frostbite 1.5
  build ran Geomerics Enlighten before Frostbite 2 is not evidenced in retail binaries.
- **PS3 middleware specifics:** PS3-only codecs (e.g. ATRAC3 / SPU audio) and PlayStation Network (NP) wrappers
  are outside the PC / Xbox 360 corpus audited here.
