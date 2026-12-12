---
title: Xbox 360 and PC resource formats
type: reference
audience: developer
status: current
owner: convert
last-reviewed: 2026-12-12
---
# Xbox 360 and PC resource formats

What the converter knows about Bad Company 2's resources on the two platforms, and how each conversion was checked
(normative rules: `spec/formats/havok.md`, `texture.md`, `mesh.md`, `spec/transforms/console.md`; this file is their evidence
record, cited by line: edit it line-neutrally). Learnt from, and tested against, resources on both platforms (the console's `mp2_common` / level bundles and the PC's `mp_common`).

## 1. HavokPhysicsData (physics)

A resource is DICE's wrapper followed by a Havok 5.5.0 binary packfile. Console and PC files of the same asset
have the same size: only the byte order differs.

### 1.1 The wrapper

Console values are big-endian, PC values little-endian; "bytes" are copied as they are.

| Field | Size |
|---|---|
| part count *n* | u32 |
| part count again | u32 |
| part words (blueprints: the part names' hashes; model groups: each part's owning instance's leaf, spec HAVOK-RUN-3) | *n* × u32 |
| vector count *a* | u16 |
| vectors | *a* × 3 floats |
| box count *c* | u16 |
| boxes (min, max) | *c* × 6 floats |
| a byte run (per-part bytes; the same on both platforms) | bytes |
| 1 | u32 |
| hash count *k* | u32 |
| hashes | *k* × u32 |

The packfile follows (its magic `57 E0 E0 57 10 C0 C0 10` reads the same on both platforms). The byte run's length
is not stored: it ends where "1, *k*, *k* hashes" ends exactly at the packfile, which is unique in every file seen.

### 1.2 The packfile

Header (64 bytes): magic, user tag, file version, layout rules (pointer size, little-endian, reuse padding,
empty-base optimisation: `04 00 00 01` on the Xbox 360, `04 01 00 01` on the PC), section count, contents section
and offset, class-name section and offset, the version string `Havok-5.5.0-r1` (16 bytes), flags, padding. Then a
48-byte header per section: a 19-byte name, a 0xFF byte and seven offsets (data start, local, global and virtual
fixups, exports, imports, end). The sections are `__classnames__`, `__types__` (empty) and `__data__`.

- `__classnames__`: entries of a u32 class signature, the byte 0x09 and the name ending in 0; 0xFF padding.
- Fixup tables: local (from, to), global (from, section, to), virtual (object, class-name section, name offset);
  u32 values; 0xFF padding at the end of each.
- `__data__`: the objects. Each virtual fixup names an object and its class. The converter reverses each member's
  bytes by the member's type, from the class layouts in the game executable: the hkClass initializers (push 12
  arguments: name, parent, size, interfaces and count, enums and count, members and count, defaults, attributes,
  flags; load the hkClass object into ecx; call the constructor) and their 24-byte member records (name, class,
  enum, type, subtype, C array size, flags, offset, attributes). Parents' members come first. Arrays, struct
  pointers and strings are followed through the local and global fixups; bytes are claimed by one value width
  only, and a byte claimed with two widths stops the conversion.

Havok 5.5 member types: 0 void, 1 bool, 2 char, 3 int8, 4 uint8, 5 int16, 6 uint16, 7 int32, 8 uint32, 9 int64,
10 uint64, 11 real, 12 vector4, 13 quaternion, 14 matrix3, 15 rotation, 16 qstransform, 17 matrix4, 18 transform,
19 zero, 20 pointer, 21 function pointer, 22 array, 23 in-place array, 24 enum, 25 struct, 26 simple array,
27 homogeneous array, 28 variant, 29 C string, 30 ulong, 31 flags, 32 half, 33 string pointer. 289 classes are
read from the PC executable (285 hk*, plus DICE's own such as `HavokMaterials`).

### 1.3 Checked

`convert.py verify-havok` on the 358 HavokPhysicsData resources the console and PC share (2026-10-30): 355
converted; 3 are different assets (their sizes differ). Every wrapper is byte-identical. In the packfiles every byte
is identical except values the game does not read or rebuilds at load, all of which also differ between the PC's
own files:

| Bytes | Value | Why it does not matter |
|---|---|---|
| 51,344 | the 4th 16-bit index of each triangle in `hkpStorageExtendedMeshShapeMeshSubpartStorage.indices16` (index striding 8, three indices used) | padding |
| 10,253 | `hkpCollidableBoundingVolumeData` after `min[0]` / `max[0]` | a cached broadphase volume marked invalid (`min[0] > max[0]`) on both platforms: rebuilt when the body enters the world |
| 297 | `hkpExtendedMeshShapeTrianglesSubpart.triangleOffset` | computed at load (the PC files hold junk there) |
| 69 | `hkpMotion.savedQualityTypeIndex` | read only with a saved motion; these have none |

With the console bundles of all four Onslaught builds, 400 shared resources are compared, all equivalent. All 594
HavokPhysicsData resources of the four console Onslaught levels convert without an error.

## 2. Textures (XenonTexture -> ITexture)

### 2.1 Header

92 bytes on both platforms (console big-endian): version (3), type (0 2D, 1 cube), format, flags, width, height,
depth, mip count, then 15 mip sizes. The PC lists each level's size (one face's, for a cube); the console one size,
the whole layout. Format, flags, size and mip count carry over unchanged.

Flags: bit 0 sRGB. **Bit 1 marks a texture DICE's build halves for the console** (2026-11-09): of BFBC2's 1,468
textures with an Xbox and a PC copy, all 539 whose Xbox copy is smaller than the PC's (538 of them half) have it on
the PC, and 11 of the other 929 (minimap textures, white.res); the Xbox copies never have it (the console build
applies the halving and clears the bit). It follows neither the format, the mip count, alpha nor the kind of
texture. Of BF1943's textures DICE shipped, DICE's PC copies have it on all 53 that are twice BF1943's console copy,
and on 27 of the 79 of the same size (soldier, decal and sky textures DICE re-exported, which DICE's own build
would halve for the console). A converted
texture is at the console's size, so it keeps the console's flags, bit 1 clear - also when a format is decoded to
another (console 3 -> PC 10: those twins' PC copies have flags 2 because they are twice the console's).

| Code | Format | Bytes per 4x4 block |
|---|---|---|
| 0 | DXT1 | 8 |
| 18 | DXT1 (normal maps) | 8 |
| 1 | DXT3 | 16 |
| 2 | DXT5 | 16 |
| 19, 20 | BC5 / DXN (two channels) | 16 |
| 10 | L8 (8 bits, one channel; a texel, not a block) | 1 |

### 2.2 Data

PC: each level's blocks in rows, level after level; a cube map face after face (+X ... in the file's order), each
face with all its levels. Console: 16-bit words byte-swapped, blocks tiled by the Xenos GPU:

- a level's storage is its block size rounded up to 32 x 32 blocks (levels after the first: the power-of-two size),
  4 KB aligned; level 0 first, then levels 1, 2, ...; block (x, y) of a storage `pitch` blocks wide is at
  XGAddress2DTiledOffset(x, y, pitch, log2(bytes per block));
- packed mip tail: from the first level whose shorter side is 16 texels or less, the remaining levels share one
  storage, each at a block offset in it (`packed()` in texture.py); when the texture's shorter side is
  16 texels or less, level 0 is in it too;
- cube maps: level 0 of the six faces, then level 1 of the six faces, ... (each face a full storage of the level),
  the packed tail six times.

Converting moves blocks; it never decodes or re-encodes one.

### 2.3 Checked

DICE compressed each platform's textures separately, so byte equality with the PC file is rare; the check is the
picture (`texture.check`, `convert.py verify-texture`, `tests/test_texture.py`, 2026-10-30):

- 420 console textures of the four Onslaught builds (DXT / BC5, 2D and cube) convert; every one is exactly as long
  as the layout says;
- of the textures a stock PC bundle (unpacked: the PC's mp_common, sp_common, mp_005, sp_005 and level bundles - no
  folder holding console-derived files) has at the same size and format, 4 are byte-identical, 188 the same picture
  re-encoded (level 0 correlation over 0.9; 5 of them cube maps, every face and level correlating at 0.97 or more),
  1 different art (DICE changed it). Every converted file's mip chain (each level against its larger neighbour
  scaled down) is no worse than the PC file's own (within +3, or +25 % for high-contrast masks), which a misplaced
  block or level would break;
- where the console texture is half the PC's size, each level matches the PC's next smaller one;
- the 2 x 2 and 1 x 1 levels of BC5 textures differ from the PC's (DICE's PC compressor encodes those blocks
  differently; the console's blocks are not in the PC files at all).

### 2.4 The other formats (not converted at first; converted since 2026-11-05 / 11-09)

Still refused: a console texture in format 9 (32-bit), which `texture.py` lists in `OTHER`. The four below convert.

**Console 5 is RGB565** (2026-11-05): 16 bits a texel (red in the top 5 bits, blue in the low 5), tiled; the PC keeps
it as 32-bit format 9 (bytes blue, green, red, alpha 255). `convert` expands it; on BFBC2's twins of the same size
the result is within the 5 / 6-bit rounding of the PC's values (red and blue 8, green 4).

**Console 13 is RGBA16F** (the same code on the PC): 8-byte texels of four half floats, untiled as they are. On
BFBC2's sky_beach_generic_rgba16f cube the console's level 0 equals the PC's level 1 (the PC copy is twice the size)
on every face, byte for byte.

**Console 10 is L8** (2026-11-09), the PC's own format 10: one byte a texel, tiled like the block formats with
1-byte elements (XGAddress2DTiledOffset with log2(bytes) 0), its bytes **not** swapped (the 16-bit swap is for the
wider formats); the PC pads each row to 4 bytes (a 2 x 2 level is 8 bytes, a 1 x 1 level 4). On BFBC2's 19 twins:
the 11 of the same size (fonts, the terrain noise, the film grain, a brush) convert byte-identical, one font is other
art; where the PC copy is twice the console's (bit 1), each console level is within 0.3 of 255 (mean) of the PC level
of its size and the smallest levels equal. Battlefield 1943's `US_Head_Spec` is one.

**Console 3 is DXT5A** (2026-11-05): the Xenos GPU's single-channel block format - DXT5's alpha half, 8 bytes per
4 x 4 block, tiled like DXT1 - which the PC keeps as 8-bit format 10 (flags 2). The console copies are half the PC's
size (128 x 128 against 256 x 256): its 32,768 bytes are four 4 KB-aligned 8,192-byte slots (three levels, then the
packed tail). `convert` decodes it level by level to format 10 at the console's size (rows padded as L8's, the console's flags); the decoded level 0 equals the
PC's level 1 within the format's error (correlation 0.995-0.9998, mean difference 1-2 of 255).

## 3. MeshData (a mesh LOD's parts, vertices and indices)

`<mesh>_lod<N>_data.res`, the same grammar on both platforms (console big-endian, PC little-endian):

```
u32 h0; u8 h1[2]; u8 part count
per part: cstr name; u32 triangles, vertices, first index, vertex offset (bytes);
          u8 stride, k, fa, fb (fb = the part's bone count); u16 bone count, u16 bones[count] (skeleton bones)
4 lists: u32 n, u8 part indices[n]
u32 vertex bytes, index bytes, wide indices (1: 32-bit)
vertex bytes, then index bytes
```

A part draws `triangles` triangles from `first index` (in indices); vertex i of an index is at `vertex offset + i x
stride`. **`k` is the primitive type: 3 a triangle list (`triangles x 3` indices), 5 a triangle strip (`triangles + 2`
indices; odd triangles reverse their winding; repeated indices join strips with degenerate triangles; no restart
index).** Battlefield 1943's trees draw their bark and some depth-only parts as strips (81 parts over all its meshes);
BFBC2's PC meshes are lists only. `mesh.convert` unrolls strips into lists (degenerate triangles left out), appended
after the console's indices so no other part's first index moves: the palm's bark top (216 strip triangles) gives
DICE's 79 triangles exactly, every one with DICE's winding (2026-11-08). Read as lists, the strips overran into the
next parts' indices (the bark's "indices up to 2,269" for 617 vertices). Parts may share a vertex window (a depth-only `_ZOnly` part drawing other parts' vertices), and a depth-only
part's index range may cover several parts' triangles; a part uses the vertices from its lowest to its highest index.

**Vertex layouts are not in the file:** the level's shader database names each part (`<mesh>_lod<N>/<part>/<technique>`)
with a layout (the suite's `bfbc2-shader-tools\FORMAT.md`: 73-byte records, 16 x (format, usage, offset, stream),
the element count at byte 64, the stride at 69). Element formats: 0x02 float2, 0x03 float3, 0x04 float4, 0x05 half, 0x06 half2,
0x07 half3, 0x08 half4, 0x0C ubyte4 (bone indices, weights), console-only 0x2B (signed normalized 11:11:10 ->
PC half4 x, y, z, 1) and 0x0D (unsigned normalized bytes w, z, y, x -> PC half4). Usage: 0 texture coordinate (the
n-th in element order; the texture's own is the first half2 / float2 one - soldiers start with a grey half4,
trees with a half4 of zeros - else the first other float one: `mesh.texcoord_element`), 1 position, 2 bone
indices, 3 bone weights, 4 normal, 5 tangent, 6 binormal, 7 position w.
PC weapons: one bone per vertex (all four indices equal, weights 255, 0, 0, 0), normal / tangent / binormal w = 1,
binormal = -(normal x tangent) or + where the texture is mirrored.

**Converting (`mesh.convert`):** per part a (console layout, PC layout) pair, matched element by element (in order,
or by kind with `reorder`; `reorder='drop'` leaves out console elements the PC layout has no place for). Parts that
share a console region and a PC layout share one converted region (indices unchanged); parts given different PC
layouts for one console region each get the window of vertices they use, at an offset that keeps their indices. The
index buffer is converted whole (byte-swapped; 32-bit console indices narrowed to 16 bits). Checked on the Mark V:
every part's indices inside the vertex data, offsets on whole vertices (2026-10-30); all 2,571 console MeshData files
of the four Onslaught builds parse.

## 4. Mesh sets (a mesh's LODs)

`<mesh>.res`, kinds RigidMeshSet, CompositeMeshSet, SkinnedMeshSet, TreeMeshSet (console big-endian):

```
u32 a; u8 z; cstr LOD settings; u32 LOD count
per LOD: u8 x, u8 shader count n, u8 set count
         per set: cstr name ("<mesh asset>/<shader set guid>"), n x cstr shader (one per part, in part order)
         6 x f32 bounds (min x, y, z, max x, y, z); u32 size; u32 extra
         Rigid / Composite / Tree: u8 flag
         Composite / Tree: u32 part count, per part (u32 hash, cstr name, 6 x f32 bounds, 12 x f32 transform);
                    n x 3 x u64 masks (per shader, the parts using it)
         Tree: cstr billboard shader (the tree drawn far away; '' when none), u32 (1 palms, 0 bush: unknown)
         Skinned: u32 bone count b, b x u32 skeleton bones, b x u32 bone name hashes (no flag byte)
```

**A LOD's size is its MeshData's vertex bytes + index bytes + 12**, not the file's length (all 2,463 console and
619 PC mp_common LODs; `meshset.lod_size`). A third-person mesh may name its first-person partner's shader set.
All 743 rigid, 251 composite and 187 skinned console mesh sets parse and write back at the same length; the Garand
and Type 5 PC mesh sets write back byte-identical (2026-10-30). TreeMeshSet (2026-11-08): all 92 of BFBC2's PC tree
mesh sets read and write back byte-identical, and all 13 of Battlefield 1943's read; the palm's is 2,199 bytes in both
games. A tree's parts are its levels (trunk, branches, fronds: `lod0|Level01` ..).
