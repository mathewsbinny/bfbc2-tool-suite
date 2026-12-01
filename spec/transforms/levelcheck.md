# The Level & bundle inspector: is a built level wired into the game copy

Round AV-P18 (the user's request of 2026-11-28: "see if everything is wired up right when building a new level in
the map editor"). The map editor checks a project while it is edited (`transforms/validation.md`, the edit phase)
and `mapexport check` proves a stage against its own record; the inspector reads what is **in the game copy** -
a stock level, one of OPFOR's ports, a map-editor export after its install, or a stage laid over the copy as an
install would leave it (a plan folder's `stage\` and `shared\`) - with no record, and says whether the game can
load and play it: its registration on client and server, every bundle it loads and every reference across them,
its menus and pictures, its shader databases, path data and AI flags, its mode layer, minimap and sound, and the
classes the PC executable lacks.

It is a mode of the editor's Asset Viewer (`bc2-editor`'s `levelcheck_view`) and a command line,
`bfbc2 levelcheck <level> --game <folder> [--stage <plan>] [--server <folder>] [--compare <level>] [--deep]
[--json]`, whose JSON is the same report (Setup's validate step and CI). The rules are `bc2_levelwrite::levelcheck::rules`;
a test keeps this file and that table the same (`rust/bc2-levelwrite/src/levelcheck/tests.rs::rules_table_is_the_spec_file`).

## 1. Severities and findings

A **crash** stops the game (at start-up, at the load, or on leaving the level) at the address the finding names; a
**broken** part does not work (no menu entry, bots that do not move, a dangling reference); a **warning** works but
is missing something or unlike DICE's (a black loading screen, no launcher entry); **info** is a fact. Each finding
says what, where and how to fix it, and the specification rules it rests on; a crash that OPFOR's host guards for
the level's era names the patch sites (`engine/patch_sites/*.toml`) - an unpatched game still crashes there. A
level's origin is DICE's when its level block is in DICE's own registry (`package.mft.opfor-orig`), added when it
is not; what DICE ships and loads (no `bundleManifest` line for a Package-only level, a few editor-only partitions
named and in no bundle, meshes reached without entries) is info on a DICE level and a warning or worse on an added one.

## 2. Registration

### LVCHK-REG-1: Each of the level's bundles has a package.mft block

Status: **verified** · Variants: PC

Default severity: crash. To fix: Install the level again with the suite's installer (it writes the four blocks), or
add a `BundleSource game:levels/<lv>/<kind>-00.fbrb` block per missing kind whose first target is the level's own
bundle. Rests on REG-NEW-1, CSUM-CHK-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:47] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:356]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::a_clean_level_is_wired]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::each_break_raises_its_rule]

### LVCHK-REG-2: Every target of the level's blocks exists

Status: **verified** · Variants: PC

Default severity: crash. To fix: Copy the missing bundle into the game copy, or take its target line out of the block
(a common bundle of another set: install that set first). Rests on REG-NEW-1, CSUM-CHK-2.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:56] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:409]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::a_stage_laid_over_the_copy_is_read_as_installed]

### LVCHK-REG-3: A new level has a bundleManifest line per bundle

Status: **verified** · Variants: PC

Default severity: crash. To fix: Add `levels/<lv>/<kind>\t00000000-0000-0000-0000-000000000000\t1` for each kind to
Dist\win32\bundleManifest (the suite's installer does). Rests on REG-BM-3, CSUM-CHK-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:65] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:460]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::each_break_raises_its_rule]

### LVCHK-REG-4: The server copy registers the level as the client does

Status: **verified** · Variants: PC

Default severity: crash. To fix: Install the level on the server copy too (the same package.mft blocks and
bundleManifest lines, the same bundles). Rests on CSUM-CHK-4, CSUM-CHK-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:74] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:487]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::the_server_copy_must_match]

### LVCHK-REG-5: No source is registered twice

Status: **implemented** · Variants: PC

Default severity: broken. To fix: Remove the second block of the source from package.mft (an install that ran twice
leaves one). Rests on REG-MFT-3.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:83] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:372]

## 3. The bundles

### LVCHK-BND-1: Each registered kind has its own bundle

Status: **implemented** · Variants: PC

Default severity: crash. To fix: Copy the level's missing bundle to Package\levels\<lv>\ (or take the level's
registration out until it is there). Rests on CSUM-CHK-2, REG-NEW-4.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:91] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:703]

### LVCHK-BND-2: Every bundle opens and every partition parses

Status: **implemented** · Variants: PC

Default severity: crash at 0x0049EDF4. To fix: Rebuild the bundle with the suite (a damaged or hand-edited bundle);
the entries named do not parse as DBX partitions. Rests on LOAD-PART-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:100] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:634]

### LVCHK-BND-3: No streamed wave data in the level's bundles

Status: **verified** · Variants: PC

Default severity: crash at 0x0049EDF4. To fix: Leave the streaming sound entries (`_waveDataSns_`) out of the level's
bundles; they belong to the streaming bundles. Rests on SND-STRM-1, LOAD-PART-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:109] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:714]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::each_break_raises_its_rule]

### LVCHK-BND-4: The level's sub-files are its own

Status: **implemented** · Variants: PC

Default severity: crash at 0x006F2310. To fix: Copy the other level's material grid and physics files under this
level's name with new partition GUIDs (the suite's export does), instead of shipping them under the other level's
name. Rests on LOAD-PART-5.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:118] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:753]

### LVCHK-BND-5: The bundles, their entries and sizes

Status: **verified** · Variants: PC

Default severity: info. To fix: Nothing to fix: what each bundle holds, by resource type. A payload past 4 GiB cannot
be stored (the format's 32-bit offsets). Rests on REG-MFT-4.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:127] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:687]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::a_clean_level_is_wired]

## 4. References

### LVCHK-REF-1: The level partition is there and named for the level

Status: **verified** · Variants: PC

Default severity: broken. To fix: The level bundle must hold `Levels/<LV>.dbx` with one LevelData whose Name is
`Levels/<LV>`; rebuild it with the suite's export. Rests on LEVEL-DATA-2.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:136] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:809]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::a_clean_level_is_wired]

### LVCHK-REF-2: Every LevelData.Objects item names an instance

Status: **verified** · Variants: PC

Default severity: crash at 0x006EFF8A. To fix: Remove the null or dangling items from LevelData.Objects (the DBX
inspector's Level > Fix does), or restore the instance they name. Rests on LEVEL-OBJ-2, LOAD-CSUM-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:145] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:851]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::each_break_raises_its_rule]

### LVCHK-REF-3: Every local reference names an instance of its partition

Status: **implemented** · Variants: PC

Default severity: broken. To fix: Point the references at an instance the partition has (or restore the deleted
instance); the DBX inspector's Level > Check lists them. Rests on REF-RES-5.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:154] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:888]

### LVCHK-REF-4: Every partition the level names is in a bundle it loads

Status: **implemented** · Variants: PC

Default severity: broken. To fix: Add the bundle that holds the partition to the level's package.mft block, or copy
the partition into the level's bundle (the export's closure does). A partition in no bundle at all is listed as a
warning: DICE's own levels name a few editor-only partitions. Rests on REF-RES-5, REG-MFT-4.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:163] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:961]

### LVCHK-REF-5: Every cross-partition reference names an instance of its partition

Status: **implemented** · Variants: PC

Default severity: broken. To fix: The partition is there but lacks the instance: the level was built against another
version of it. Rebuild the level against the game copy it is installed in. Rests on REF-RES-5.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:173] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:991]

### LVCHK-REF-6: Every placement's blueprint resolves

Status: **verified** · Variants: PC

Default severity: crash at 0x006EFCA4. To fix: The level checksum reads each placed object's blueprint: bring the
blueprint's partition into a bundle the level loads, or delete the placement. Rests on CSUM-CHK-3, LOAD-CSUM-1,
REF-RES-5.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:182] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1002]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::each_break_raises_its_rule]

## 5. Menus, pictures, the launcher and the ledger

### LVCHK-MENU-1: The level has its description partition in the startup bundle

Status: **verified** · Variants: PC

Default severity: crash at 0x00BD2D30. To fix: Install the level with the suite (it adds `Levels/<LV>_description.dbx`
to async\startup-00.fbrb). Rests on LEVEL-DESC-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:191] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1058]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::each_break_raises_its_rule]

### LVCHK-MENU-2: The menus' level list has the level

Status: **verified** · Variants: PC

Default severity: broken. To fix: Add the two LevelListQuery items `<lv>.dbx` and `<lv>_description.dbx` (the suite's
installer does); without them the level is in no menu. Rests on LEVEL-DESC-1, REG-NEW-5.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:199] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1125]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::each_break_raises_its_rule]

### LVCHK-MENU-3: The description's GameMode resolves

Status: **verified** · Variants: PC

Default severity: crash at 0x0074EAB3. To fix: Point the description's GameMode at a game mode the startup bundle has
(`gamemodes/<mode>`). Rests on LEVEL-DESC-2.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:208] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1083]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::each_break_raises_its_rule]

### LVCHK-MENU-4: The loading screen and map-list pictures are there

Status: **implemented** · Variants: PC

Default severity: warning. To fix: Add the pictures to async\ondemand_awards-00.fbrb under the description's name key
(the export does), or keep the base level's name key; a key that names no picture gives a black loading screen. Rests
on LVL-DESC-2.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:216] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1151]

### LVCHK-MENU-5: The launcher lists the level

Status: **implemented** · Variants: PC

Default severity: warning. To fix: Add a section for the level to maps.ini (a mode key whose value is `Levels/<LV>`);
the suite's installer does. Rests on REG-NEW-5.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:225] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1168]

### LVCHK-MENU-6: The install ledger records who installed the level

Status: **implemented** · Variants: PC

Default severity: info. To fix: A level the ledger does not record is not removed by an uninstall or repaired by
Setup: install it through the suite or Setup. Rests on REG-NEW-4.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:234] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1192]

## 6. Shader databases

### LVCHK-SHD-1: The level has its own shader databases

Status: **implemented** · Variants: PC

Default severity: crash at 0x0098BD6E. To fix: Ship the level's `levels/<lv>/shaders/dx9 / dx10 / dx11` databases (the
export builds them from its base). Rests on SHDB-LVL-1, RNDR-DRAW-6.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:243] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1214]

### LVCHK-SHD-2: Every mesh entry of the databases has its mesh-part names

Status: **implemented** · Variants: PC

Default severity: crash at 0x0098BD6E. To fix: Merge the databases again with the suite (round CV1's merger takes each
entry's part names). Rests on SHDB-MRG-2, RNDR-DRAW-6.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:251] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1226]

### LVCHK-SHD-3: Every mesh the level reaches has shader entries

Status: **implemented** · Variants: PC

Default severity: warning. To fix: Add the meshes' entries to the level's databases (the export's shader step finds
them in the levels that draw them). DICE's own levels lack entries for variants they never draw. Rests on SHDB-LVL-1,
RNDR-DRAW-6.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:259] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1249]

## 7. AI and path data

### LVCHK-AI-1: The AI flags agree with the path data the level names

Status: **implemented** · Variants: PC

Default severity: warning. To fix: Set PathfindingTypes for a level with HasAI (the game starts no path data
otherwise), or HasAI for a level whose bots are the game's. Rests on LEVEL-DATA-3, AI-KY-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:268] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1289]

### LVCHK-AI-2: Each path-data type has its pathdata.hpd

Status: **implemented** · Variants: PC

Default severity: broken. To fix: Build the path data with NavKit and install it to
Output\win32\ai\levels\<lv>\<type>\pathdata.hpd. Rests on HPD-USE-1, AI-KY-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:277] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1344]

### LVCHK-AI-3: The path data reads and its nodes are sorted

Status: **implemented** · Variants: PC

Default severity: crash at 0x00401090. To fix: Rebuild the path data with the suite's NavKit (it writes each sector's
nodes sorted by id). Rests on HPD-NODE-2, AI-CRASH-4.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:285] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1585]

### LVCHK-AI-4: The SectorOffsets asset matches the path data

Status: **implemented** · Variants: PC

Default severity: broken. To fix: Ship `Levels/<LV>/Precomputed/<type>/SectorOffsets` with the offsets the path data
was built on (the suite writes it from the file's own sector ids). Rests on HPD-USE-2, AI-KY-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:293] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1634]

### LVCHK-AI-5: The path data is this map's

Status: **implemented** · Variants: PC

Default severity: broken. To fix: Install the path data built for this level: most of its spawn points are outside the
file's sectors. Rests on HPD-USE-2.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:302] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1670]

### LVCHK-AI-6: A level with flying AI has its aerial height map

Status: **implemented** · Variants: PC

Default severity: broken. To fix: Ship Output\win32\levels\<lv>\AerialHeightmap.res, or clear HasFlyingAI. Rests on
GFILE-AHM-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:310] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1357]

## 8. The mode layer, the minimap and sound

### LVCHK-MODE-1: A multiplayer level has its mode's layer

Status: **verified** · Variants: PC

Default severity: broken. To fix: Graft the mode's layer from a stock level of the mode (the map editor's mode choice
does); without it a match never starts (session state 14). Rests on LEVEL-MP-1, GAME-LAYER-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:318] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1716]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::a_clean_level_is_wired]

### LVCHK-MODE-2: The mode has spawns, objectives and a combat area

Status: **implemented** · Variants: PC

Default severity: warning. To fix: Place what the mode lacks (soldier spawns, flags or M-COMs, a combat area) in the
map editor. Rests on LEVEL-MP-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:327] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1742]

### LVCHK-MAP-1: The level has its minimap settings

Status: **implemented** · Variants: PC

Default severity: warning. To fix: Keep LevelData.MinimapSettings with its texture (the base level's, or one made for
the map). Rests on LEVEL-DATA-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:335] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1366]

### LVCHK-SND-1: The level's sound: voice-over blocks, ambient sounds and sound states

Status: **verified** · Variants: PC

Default severity: info. To fix: Nothing to fix unless a reference above fails: what the level's sound is wired to.
Rests on REG-NEW-3.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:343] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1398]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::a_clean_level_is_wired]

## 9. Era specifics

### LVCHK-ERA-1: Every instance is of a class the PC game knows

Status: **verified** · Variants: PC

Default severity: broken. To fix: Convert the console class to its PC counterpart (the console converters' class
maps), or leave the instance out; a value type made an instance crashes the loader. Rests on ENG-TI-1, ENG-TI-2.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:351] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1030]
[test: rust/bc2-levelwrite/src/levelcheck/era.rs::the_pc_registry_knows_its_classes]

### LVCHK-ERA-2: A crash site OPFOR's host guards is named

Status: **verified** · Variants: PC

Default severity: info. To fix: Fix the data anyway: the game without OPFOR's host still crashes there, and the guard
hides the defect. Rests on MOD-FIX-1.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:360] [code: rust/bc2-levelwrite/src/levelcheck/mod.rs:1419]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::rules_table_is_the_spec_file]
[test: rust/bc2-levelwrite/src/levelcheck/era.rs::guarded_sites_follow_the_era]

## 10. Compare

### LVCHK-CMP-1: Compare: the wiring that differs from the other level

Status: **verified** · Variants: PC

Default severity: info. To fix: Read each difference: a target, a bundle's entries, a field or a finding one level has
and the other does not. Rests on REG-MFT-4.

[code: rust/bc2-levelwrite/src/levelcheck/rules.rs:368]
[test: rust/bc2-levelwrite/src/levelcheck/tests.rs::compare_lists_the_wiring_that_differs]

## Open questions

- Engine limits on a level's instances, partitions and bundle sizes are not known yet (only the format's 32-bit
  offsets are checked); the stock levels set the measured range.
- The value-type crash (LVCHK-ERA-1) follows XBM34-0's census (a createInstance fault); not yet confirmed for every
  value type.
- Which of `package.mft` and `bundleManifest` the server checksum follows (CSUM-CHK-1 open question); both are checked.
