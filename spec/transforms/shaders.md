# The shader translation: BF1943's Xenos shaders on BFBC2's PC renderers

How Project OPFOR BFBC2 draws BF1943's ported meshes with BF1943's own shader code: the Xbox 360 microcode of
BF1943's databases decoded, translated to HLSL, compiled for BFBC2's Dx10 / Dx11 renderers and written into the
level's PC databases beside what BFBC2 needs around the code (binding tables, input layouts, parameter blocks, program
keys). And how entries move between databases (the merge). Written by round SPG2 (2026-11-22) from the suite's
translator (`bfbc2-shader-tools/xenos.py`, `xenos_hlsl.py` over `rust/bc2-shader`, `pcbuild.py`), OPFOR's driver
(`src/tools/ww2/wake_translate.py`, `wake_shaders.py`, `wake_install.py`) and its notes; the database format is
[formats/shaderdb.md](../formats/shaderdb.md) (SHDB-*, XENOS-*), the drawing [engine/rendering.md](../engine/rendering.md)
(RNDR-DB, RNDR-DRAW). The oracle is the Wake Island carrier, verified correct in game on 2026-11-07; the rest of the
translated objects were checked in OPFOR's offline preview and in playtests of 2026-11-08 to 2026-11-13.

## 1. What is translated, and what is not

### XSH-SCOPE-1: Dx9, Dx10 and Dx11 entries of ported objects, terrain patches and strips

Status: **implemented** · Variants: PC, BF1943

For every entry of a ported level's PC databases that BF1943's database also has (default filter: every ported object
under `Objects/` but the hand-held weapons), the programs are rebuilt one per (mesh-part layout, permutation the entry
had), each with BF1943's vertex and pixel shader of the same pass (main or depth only) and point-light flag,
translated. The terrain's patch shaders (BF1943's 34 `PatchMaskShaders` entries) and its baked strips (8 entries) are
translated on every run. Dx9 is translated too, in xenolith's pipeline (XSH-DX-1). Kept on DICE's programs: Debug
entries and meshes proven byte-identical to DICE's PC copy (the "twins"); entries the translator refuses (a
screen-position input ...), which keep their programs and are reported. The first version of this rule (OPFOR's driver,
2026-11-22) also left Dx9, the rotors, propellers and glass (`KEEP_DONOR`, retired by xenolith `de56612`, 2026-12-01) and
the emitters, ocean and weather programs on donors; all are translated now (the shaders-100% ruling, 2026-11-28: every
shaded element translated on Dx9, Dx10 and Dx11 across BFBC1, BF1943 and Onslaught, fixed in the translator).

Soldiers and both first-person arm sets are translated on Dx10 / Dx11 since 2026-11-15 (35 entries on every WW2 level;
OPFOR `8deebdb`). BF1943's hand-held weapons, rifle grenades and scope / glass parts keep their DICE donor programs as
the default (the working donor weapons aim down sights in first person); their translation on Dx9, Dx10 and Dx11 is
switchable output (the `--weapons` flag, `ww2_weapon_shaders = translated`; the user, 2026-11-28, registry task SC1).
The Xbox-less weapons (Type 38, M1897, Type 100 and the scope / iron glass) use the BFBC2 weapon shader as native and
count outside the 100% (registry task rx-bf43-5, xenolith `4dcf8c1`). The 16 engine-contract programs (12 emitters, WaterOcean, three
weather Environment programs) are translated from BF1943's own Xbox code on all three APIs (registry task rx-bf43-2, xenolith
`0743630`: 130 / 130 / 126 donors on Dx9 / Dx10 / Dx11 to 0); only `Shaders/Debug/*` stay on DICE.

[code: opfor@5d0feba23202:src/tools/ww2/wake_translate.py:1-45]
[code: opfor@5d0feba23202:src/tools/ww2/wake_translate.py:72-77]
[code: opfor@5d0feba23202:src/tools/ww2/ww2_char_shaders.py:1-40]
[code: xenolith:engines/frostbite-shaders/src/translate.rs:243]
[code: xenolith:apps/xenolith/src/cli.rs:857-859]

### XSH-SCOPE-2: The translation runs in the suite's Rust core

Status: **inferred** · Variants: BF1943

`xenos_hlsl.translate(shader, interface)` turns a decoded Xenos shader into HLSL with an entry point `main`, in
`rust/bc2-shader` (round E3f); the Python twin was retired on 2026-11-18 and its recorded results are the oracle
(`xenos_golden.json`, `xenos_golden_game.json`). The interface says what the PC side provides: vertex inputs,
interpolators, material constant values, per-sampler fix-ups, the block constants the engine writes by name.

[code: retired: bfbc2-shader-tools/xenos_hlsl.py:1-22]
[test: retired: bfbc2-shader-tools/tests/test_xenos_native.py::main]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

## 2. The code

### XSH-ALU-1: Multiplication follows Direct3D 9: 0 times anything is 0

Status: **inferred** · Variants: BF1943

Xenos multiplies as Direct3D 9 does: 0 x anything is 0, also 0 x infinity and 0 x NaN; IEEE gives NaN. Every
translated `mul` and `mad` goes through `xmul`, which returns 0 when either factor is 0. Without it BF1943's shaders
produced NaN where they multiply an unused infinite or undefined value by a zero weight: black surfaces and white
bloom in game.

[code: retired: rust/bc2-shader/src/hlsl.rs:61-64]
[code: retired: rust/bc2-shader/src/hlsl.rs:556-563]
[test: retired: bfbc2-shader-tools/tests/test_xenos_native.py::main]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### XSH-ALU-2: Alpha test moves from render state into the pixel shader

Status: **implemented** · Variants: PC, BF1943

The Xbox applied alpha test in render state; BFBC2's Dx10 / 11 renderer applies none (SHDB-RS-2). A translated pixel
shader for an entry whose BFBC2 donor program discards gets `clip`: kept where alpha > 0.5 (BF1943's alpha is biased:
its kept pixels are above 0.5). Without it palm fronds and their shadow cards drew as solid squares. A strip or patch
keeps BF1943's render state and takes the template's alpha test only where the template has that same state; an entry
whose BF1943 state OPFOR takes (wake_material_states) keeps BF1943's own reference.

[code: opfor@5d0feba23202:src/tools/ww2/wake_translate.py:763-776]
[test: opfor@5d0feba23202:src/tools/tests/test_ww2_kitbags.py::test_cutout_and_textures_by_role]

### XSH-CF-1: Overlapping forward jumps: a guard on every block

Status: **verified** · Variants: BF1943, Xbox 360

Xenos control flow is a list of CF instructions (XENOS-UC-1); a `cond_jmp` goes to a CF index. The translator nests a
jump `k -> t` as an `if` around CFs k+1 .. t-1, which works while every jump's target lies inside the block that holds
it. Where two forward jumps overlap - DICE's compiler's if / else: `(!p0) jmp else; (p0) exec then; (p0) jmp end;
(!p0) exec else ...; end:` - nesting fails ("jump to cf N is not a nested forward jump"). Such a program, when every
jump in it is forward and none is on a bool constant, is translated instead with `int _cf = 0;`: every CF k's block
inside `if (_cf <= k)`, every jump `k -> t` as `if (_cf <= k && (cond)) { _cf = t; }` (cond `true` unconditional,
`p0 == <condition>` predicated). `_cf` only grows, so a jump skips exactly the blocks k+1 .. t-1 and every block from
t on runs as if reached in order: any pattern of forward jumps is exact without loops. The jumps are per lane (pixel
or vertex), as the interpreter (xenos_exec.py) and Xenia run them. What else the forward emitter meets is the nested
emitter's: a bool-constant `cond_exec` is refused ("control flow cond_exec is not supported"), as are a bool-constant
jump and a backward jump; any program whose jumps nest keeps the nested emitter. (The forward emitter as first written
ran a bool-constant `cond_exec` unconditionally; no program of the corpus has one, so no translation changed.)

On the Xbox databases (test_xenos_native.py --game: 8,320 distinct programs) the forward emitter takes 20 programs,
all vertex shaders of one shape, a skinned shader's if / else on a bone's values (Guadalcanal's vs285: `p0 = 0.5 >
c[19 + a0].y`, a0 from a bone index): CF 3 `(!p0) jmp 6`, CF 4 `(p0) exec`, CF 5 `(p0) jmp 11` or `12`, then 5 or 6
`(!p0) exec` blocks. 4 are in BF1943's Guadalcanal and Iwo Jima databases (vs285, vs469; vs255, vs520), 16 only in
BFBC2's Xbox levels (mp_001 8, mp_002 to mp_004 and mp_008 2 each). Every jump in them skips only blocks predicated
off for the lanes that take it, so lane and wave granularity give the same result on the hardware. Their
translations, against the interpreter on 512 vertices with bone indices up to 19 (xdiff --vs): exact on oPos and every
interpolator, each if / else's first jump taken by 17 to 356 vertices and not taken by the rest, every CF reached. A
hand-built if / else of plain (unpredicated) execs, where the jumps alone decide what runs, is exact as a pixel and a
vertex shader, and a translation with a jump's target moved by one block differs.

[code: retired: rust/bc2-shader/src/hlsl.rs:1013-1115]
[code: retired: rust/bc2-shader/src/hlsl.rs:1135-1139]
[data: 20 of 8,320 distinct Xbox programs take the forward emitter (all vertex shaders, one if / else shape); their 20 translations exact against xenos_exec on 512 vertices, both sides of each if / else run]
[test: retired: bfbc2-shader-tools/tests/test_xdiff.py::forward_jumps]
[test: retired: bfbc2-shader-tools/tests/test_xdiff.py::forward_programs]
[test: xenolith:platform/x360-xenos-shader/tests/forward_jumps.rs::overlapping_forward_jumps_take_the_forward_emitter]
[test: xenolith:platform/x360-xenos-shader/tests/forward_jumps.rs::what_the_forward_emitter_does_not_take_fails_as_before]

## 3. Around the code

### XSH-BIND-1: Binding tables are generated from the compiled code

Status: **inferred** · Variants: PC

The binding table (SHDB-BIND-1) of a translated shader is built from the compiled shader's own constants: each engine
constant the HLSL keeps by name gets its id (`viewProjMatrix` 2, `worldViewProjMatrix` 6, `worldMatrix` 8,
`boneMatrices` 23, `cameraPos` 24, point light 27 - 29, outdoor light 30 - 37, `outdoorLightShadowTransform` 36 with the
cascade as index, `transparentStartAndEndAndClamp` 45 ...: taken from every BFBC2 Dx9 database's binding tables against
their constant tables), its register and count (bone arrays divided by the mesh kind's divisor, 3 for kinds 1 and 4),
and `first` is the first register after them. Resource tables come from the compiled resource bindings, never a
donor's (SHDB-REG-1).

[code: retired: bfbc2-shader-tools/pcbuild.py:26-34]
[code: retired: bfbc2-shader-tools/pcbuild.py:472-482]
[test: retired: bfbc2-shader-tools/tests/test_pcbuild_batch.py::quick]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from implemented; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### XSH-BIND-2: The terrain's named constants stay named

Status: **inferred** · Variants: PC

Block constants the engine writes by name at draw time (the terrain's `heightmapScaleAndOffsetXZ`,
`heightmapDecalOffsetY`, `heightmapWorldScaleY`, `posScale`, `posOffset`, the dynamic mask's parameters: 13 names)
become `$Globals` variables, recorded in the PC parameter blocks at the registers the compiler gives them; the engine
textures (`heightmap`, `dynamicMaskTileMap`, `dynamicMaskIndirectionMap`, `maskTileMap`) are recorded by parameter.
Baked as the Xbox block's placeholders (0) every strip vertex lay at the decal offset 0 and every patch vertex at the
origin.

[code: retired: bfbc2-shader-tools/pcbuild.py:36-55]
[test: opfor@5d0feba23202:src/tools/tests/test_ww2_terrain_patches.py::test_strip_and_patch_position_contracts]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from implemented; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### XSH-KEY-1: A program's key: the part's own layout and BF1943's mesh kind

Status: **implemented** · Variants: PC

Each rebuilt program's key (SHDB-KEY-1) names the layout GUID the mesh part really uses (the engine finds a part's
program by its layout; an entry with no program for it falls back silently: the carrier's "blotchy deck") and the
permutation's mesh-kind byte BF1943's: 0 rigid, 1 vehicle (engine bone matrices), 4 character, 9 destructible
composite. BFBC2's kind 9 uses `boneMatrices` only as a per-part visibility flag where BF1943's uses real part
matrices; BFBC2's composite vertices hold the composite part number (not a palette slot).

[code: opfor@5d0feba23202:src/tools/ww2/wake_translate.py:1-12]
[code: opfor@5d0feba23202:src/tools/ww2/wake_translate.py:240-245]
[code: xenolith:engines/frostbite-shaders/src/plan.rs:1569-1580]
[data: OPFOR's Wake Island carrier, 2026-11-07: the deck drew blotchy until the key's layout GUID was the part's; verified in game after]

### XSH-FETCH-1: A BF1943 program is picked by fetch format, not by offset alone

Status: **implemented** · Variants: BF1943

BF1943 compiles each pass once per vertex format, so an entry holds several vertex programs. The one used for a part
must fetch each element of the part's BF1943 vertex at its offset and in its format (`XENOS_FETCH`: PC layout format
3, 43, 6, 12, 7 against Xenos fetch format 57, 16, 31, 6, 32): two of the Zero's 8-element programs share offsets, one
fetching the part index where the other fetches a texture coordinate, and the wrong one drew the propeller inside the
plane (49 records over 20 objects re-picked). With no program matching by offset (a vertex with more texture
coordinate sets than any of the material's programs) one is wired by role: its k-th fetch of a format takes the
layout's k-th element of that format.

[code: opfor@5d0feba23202:src/tools/ww2/wake_translate.py:14-23]
[code: xenolith:engines/frostbite-shaders/src/plan.rs:1333-1350]
[code: xenolith:engines/frostbite-shaders/src/plan.rs:635-652]

### XSH-FETCH-2: Overlapping PC layout elements are skipped

Status: **implemented** · Variants: PC

A PC layout can carry an element lying inside the one before it (an R16, usage 7, over the position's w at offset 6);
pairing BF1943's elements with the PC layout's by index then shifts every later element (the landing craft's UVs read
from its tangent: black hull). The pairing takes the stream-0 elements in offset order and leaves out any that starts
inside the previous one (85 entries changed on 2026-11-08). BFBC2's same-named models can hold more texture
coordinate sets than BF1943's vertex: the k-th element of a kind pairs with the k-th, extras unread.

[code: xenolith:engines/frostbite-shaders/src/plan.rs:326-338]

### XSH-PATCH-1: Terrain patches translate onto BFBC2's two patch layouts

Status: **implemented** · Variants: PC

BF1943's patch entries are compiled for its one patch layout; the translation makes BF1943's programs for both of
BFBC2's (grid with the mask-atlas stream, and grid alone where the donor, a rule-only patch, has it: TEDIT-SH-3), with
the template's vertex inputs, BF1943's own textures and sampler states on BF1943's samplers, and BF1943's render state.

[code: opfor@5d0feba23202:src/tools/ww2/wake_translate.py:32-40]
[test: opfor@5d0feba23202:src/tools/tests/test_ww2_terrain_patches.py::test_patch_template_inputs]

## 4. Moving entries between databases

### XSH-MERGE-1: The merge copies entries by content and renumbers only what it adds

Status: **implemented** · Variants: PC

`shaderdb::merge` (round SD1's `shaderdb.py merge`, in `bc2-formats` since round XF1) adds to a base database every
donor entry of the same kind whose name a needed mesh covers and the base lacks, with its programs, shaders, parameter
blocks, fragments and vertex layouts (by content, shared where the base already has the same bytes) and the mesh-part
names of those meshes. The base's records are kept as its bytes; only the new program records are made (their four
indices renumbered into the merged file), the programs re-sorted by id and the entry groups renumbered. The map
export uses it to add the entries a level reaches (SHDB-LVL-2); OPFOR's installs use the Python `Merger`'s
`clone_entry` (an entry under a new name, textures retargeted) and `add_part` (a part layout from a donor).

[code: rust/bc2-formats/src/shaderdb/merge.rs:1-6]
[code: rust/bc2-formats/src/shaderdb/merge.rs:359-370]
[code: retired: bfbc2-shader-tools/shaderdb.py:1003-1010]
[code: retired: bfbc2-shader-tools/shaderdb.py:1128-1130]
[test: retired: rust/bc2-levelwrite/tests/export_xf1.rs::a_cross_set_object_gets_its_entries_and_shape]
[test: retired: bfbc2-shader-tools/tests/test_shaderdb_native.py::run_merges]

Status note (2026-12-11, TEST-PRUNE2): lowered from verified; the test it cited was retired in round TEST-PRUNE2 (the mod manager, the WW2 in-place install, the Onslaught install or a cut whole-export test) and nothing replaces it yet.

### XSH-MERGE-2: A cloned entry must cover its parts' layouts, or the install re-clones it

Status: **implemented** · Variants: PC

An entry cloned from a donor compiled for other vertex layouts has no program for some of its parts' layouts; the
WW2 install's `fix_layouts` clones such entries again from a stock entry of the same shader template whose programs
cover every layout their parts use (textures replaced sampler for sampler), choosing on Dx9 and using the same donors
for Dx10 / 11, and skips entries whose translated programs already cover their standard layouts. A depth-only slot
needs a material whose donor has a program for the depth layout, else the fix re-clones from any covering entry (a
kind 4 soldier entry once made the Type 38 invisible).

[code: opfor@5d0feba23202:src/tools/ww2/wake_install.py:1640-1644]

## 5. Dx9, Dx10 and Dx11

### XSH-DX-1: Dx10 and Dx11 take the same translation; Dx9 takes an SM3 translation

Status: **implemented** · Variants: PC

Dx10 and Dx11 share the patch layouts and the translated code (profiles 4_0 / 5_0). Dx9 takes the same Xbox code
through the translator's shader-model-3 emission mode (xenolith `0b8e1e5`, round SC1) and DICE's Dx9 terrain-patch
position contract, with the interpolator packing and the sampler reduction SM3's limits force (16 pixel samplers; the
SCR9 ladder, xenolith `ccf8ec4`); `bc2tools`' own bc2-shader has the same SM3 mode (SC1-SM3). Until then only OPFOR's
pipeline existed, and it kept Dx9 on DICE donor programs with BF1943's textures by role; the Dx9 translations that
battlefield-opfor's first installed BF1943 levels (2026-11-26) carried were made outside every repository by rewriting
the SM4 output as SM3, and are replaced by xenolith's reproducible build. Dx9 differs from Dx10 / Dx11 in the following: the terrain's named
constants sit inside the `constants` array (as on the Xbox), patches use fragment `MainBuffer` with the height as a
vertex stream (not a vertex-texture fetch), only `outdoorLightShadowTransform0` is ever declared, at most 16 pixel
samplers (33 BF1943 patch entries need 17 - 22), and the shadow map is a hardware comparison texture.

[data: OPFOR's Dx9 survey of Wake Island's Dx9_Single.res, 2026-11-15: 1,723 VS, 4,668 PS, 27,397 programs; the differences as listed]
[doc: retired: bfo:docs/plans/opfor/WW2_DX9_SHADER_PORT_PLAN_2026-11-15.md:30-64]
[code: xenolith:engines/frostbite-shaders/src/dx9.rs:1-37]
[code: xenolith:engines/frostbite-shaders/src/translate.rs:1701]

### XSH-DX-2: Each Dx database needs its own textures collected

Status: **observed** · Variants: PC

Dx10 / Dx11 programs sample textures the Dx9 ones of the same entry do not (the terrain patches' normal maps), so an
install collects the textures every Dx database names, not Dx9's alone.

[data: OPFOR's Wake Island conversion, 2026-11-07: Dx10 / 11 patch programs sample normal maps the Dx9 programs lack]
[code: opfor@5d0feba23202:src/tools/ww2/wake_shaders.py:258-260]

## Open questions

- Preview parity gaps (shadows, fog, bloom, blend states, destruction-state parts, scene exposure) and the
  unexplained colour of the LCVP and the distant island (OPFOR's notes).
- The distant island's tree cards drawn as solid squares: the kept billboard donors or BFBC2's far-tree path.
- Dx9's shadow-map format and cascade binding (the Dx9 plan's phase 0).
- Five entries without their own parts; the hand-held weapons' default on donor shaders (translated only behind the switch).
