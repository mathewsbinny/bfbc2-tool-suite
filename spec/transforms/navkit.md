# NavKit: path data built, edited, installed and restored

NavKit (`bfbc2-auto-navkit/navkit.py`, the generator in `rust/bc2-navbuild`) makes a level's Kynapse path data
(`pathdata.hpd`, `formats/hpd.md`) without Kynapse's generator. Its transformations:

- **build**: the level's collision samples (in-game `[dev] navsample` or offline from the level's Havok collision
  and height field, `formats/navsample.md`) and level objects in; `pathdata.hpd` out in NavKit's output folder;
- **apply**: a navigation side file's edits (walkability regions, seeds, unseeds, links, route edges, traversal
  annotations) on a NavKit build, or (graph edits only) on a copy of DICE's file;
- **install** / **restore**: the built file into the game copy's `Output\win32\ai\levels\<lv>\` and back.

The reference for what NavKit builds is DICE's own path data (`navregress`, `navparity`); the reference for its
code is the retired Python generator, recorded before deletion (`tests/navbuild_golden.json`).

## 1. Build

### XNAV-BLD-1: Deterministic, and the retired generator's bytes

Status: **inferred**

A build with the build clock fixed is a function of its inputs: the grid walks, walkability rules, areas, tracing,
route graphs and whole sector stages give the answers the retired Python generator gave (recorded as SHA-1 per
answer on seeded random levels), and whole builds of recorded levels give the recorded path data's SHA-1; a changed
input is reported as such, not as a regression.

[test: retired: bfbc2-auto-navkit/tests/test_navbuild_native.py::quick] [test: retired: bfbc2-auto-navkit/tests/test_navbuild_native.py::game]
[test: retired: bfbc2-auto-navkit/tests/test_navbuild_native.py::e3h]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### XNAV-BLD-2: The output reads back exactly and is structurally DICE's

Status: **inferred**

Every file NavKit writes parses and writes back to the same bytes (the path-data writer and the runtime-mesh writer
are byte-exact, KYM-REC-1), in DICE's layout order (KYM-ORD-1); the Rust and the reference reader and writer agree
on every path data file of the game copy, its kept originals and 1,500 damaged copies.

[code: retired: bfbc2-auto-navkit/navkit.py:886-888] [test: retired: bfbc2-auto-navkit/tests/test_pathdata_native.py::main] [test: retired: bfbc2-auto-navkit/tests/test_apply.py::main]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### XNAV-BLD-3: Builds may only get closer to DICE's

Status: **inferred**

`navregress` rebuilds a fixed set of levels with the current code and compares each with a saved reference run on
the parity measures against DICE's own path data (coverage of the AI's order positions, the main network, pairwise
routes, structure); it exits 1 when a measure got worse beyond its tolerance or a level failed to build.

[code: retired: bfbc2-auto-navkit/tools/navregress.py:191-206] [code: retired: bfbc2-auto-navkit/tools/navregress.py:268-270]
[doc: retired: bfbc2-auto-navkit/README.md:81]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from implemented; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### XNAV-BLD-4: Walkability decides in the sample run's own precision, with no iteration order

Status: **verified**

Walkability (`bc2_navbuild::walk`: the run, the hand edits, the water and extent rules, the slope, clearance and
structure rules, the seeds, floods, ladders, unseeds and roof islands) computes heights and distances in `float64`
and compares a value the run stores as `float32` - a normal, a height in a ladder end's band, a `float32` object
triangle's bounds - against its limit rounded to `float32` (NumPy 2's rule for a Python number meeting a `float32`
array). For a sample file's normals (k / 127) the `float32` limits decide as `float64` ones would at every slope limit
the build uses (40, 55 and 15 degrees: 0 of 255 normal values differ), so only NavKit's own ladder bands can see the
rounding. Column indices round half to even; a surface lies on a sector's seed line when its x or z modulo 100 m,
rounded to 0.1 m, is 1.6 or 98.4. No answer depends on an iteration order: the anchors, seed lines and ladders done
are only tested for membership. A polygon region contains a point on its outline exactly when matplotlib's
`Path.contains_points` does (the crossing test with half-open edges, closed back to its first vertex; fewer than three
vertices contain nothing).

[code: rust/bc2-navbuild/src/walk.rs:105] [code: rust/bc2-navbuild/src/walk.rs:674]
[test: rust/bc2-navbuild/src/walk_tests.rs::polygon_crossings_as_matplotlib]
[test: rust/bc2-navbuild/src/walk_tests.rs::python_modulo_and_rounding]
[test: retired: bfbc2-auto-navkit/tests/test_navedits.py::matplotlib_agreement]
[data: the 15 regression levels' 30 walkability stages give the retired Python's run, kept flags, gradients and stair flags bit for bit, and the same path data (rust/parity_nk4_walk.py, round NK4)]

### XNAV-BLD-5: The terrain under a sampling hole (a switch, off)

Status: **implemented**

The samplers (in game and offline) cast down a column and, after a hit, start the next cast just under it; a cast
that starts inside geometry steps down 0.5 m at a time, at most 10 m (`formats/navsample.md`). Under a thick object
the column then ends on the object's top and the ground below is never sampled, while DICE's generator, querying the
collision world itself, keeps that ground: on sp_003_b a forbidden rock's slab 34 m tall leaves a diagonal strip of
1-4 columns at 0.2 m without terrain, which cuts DICE's one area (sector 0x811) in two and the route network with it
(`ai_pairwise` 74.4 %). With `Switches::terrain_fill` (`navwalk.TERRAIN_FILL`) the walkability stage gives a column the
level height field's surface when the column has surfaces but none within 0.5 m of the field, its lowest lies more
than 1 m above the field, and along an axis or a diagonal the first column on each side that is not such a hole lies
within 1.2 m and holds a terrain surface within 0.3 m of its field height (a narrow strip between sampled ground, never
the floor under a building). The surface takes the field's normal and the terrain's hit words; its capsule flag is
blocked when the column's lowest surface lies closer above it than the capsule's top plus its radius.

Off by the rule of XNAV-BLD-3 until the user rules: on the 15 regression levels `ai_pairwise` 95.57 -> 96.77 %,
`connectivity` 99.06 -> 99.24 %, `over_connection` 15.74 -> 15.70 % (sp_003_b 74.4 -> 93.4 %, 95.28 -> 98.44 %,
37.02 -> 36.38 %), but `extra_ground` 8.31 -> 8.40 % (the filled terrain under objects DICE also leaves out: sp_008_b
+0.64, sp_008 +0.40) and per-level dips on 9 levels (largest: sp_03 `ai_pairwise` 98.1 -> 97.4, ons_mp_004
`connectivity` 98.04 -> 97.88; `rust/BENCHMARKS.md` "NKS-deep D").

[code: rust/bc2-navbuild/src/terrain_fill.rs:38] [code: rust/bc2-navbuild/src/walk.rs:1925]
[test: rust/bc2-navbuild/src/terrain_fill.rs::tests::a_narrow_hole_under_a_slab_gets_the_terrain]
[test: rust/bc2-navbuild/src/terrain_fill.rs::tests::wide_holes_and_empty_columns_are_left]
[data: round NKS-deep D, `holes` (scratch): columns with no surface near the terrain under a surface more than 1 m above it, on the 0.8 m grid with DICE ground there: sp_003_b 72, sp_007 251, sp_01 895 (of 1,858 / 1,631 / 20,859 such columns)]

### XNAV-MEAS-1: The graph measured over every DICE node and edge by nearest-node pairing

Status: **implemented**

`navdiff` pairs, per sector, every DICE route node with at most one NavKit node and every NavKit node with at most
one DICE node: all pairs within the tolerance in plan (half of KYG-NODE-7's DistPropagation by the DICE sector's
pitch: 0.425 m detailed, 1.675 m coarse, 7.675 m vehicle) and 1 m in height, taken nearest first (ties by DICE then
NavKit index). Over all DICE nodes and edges of the file (sectors only DICE has count as unpaired): `nodes_paired`,
the paired share of DICE's nodes; `nodes_paired_candidate`, of NavKit's; `edges_paired`, DICE's edges whose
partners hold the edge in the same direction; `costs_paired`, those whose cost word is within a tenth of DICE's
(both in sixteenths of a metre, KYG-EDGE-2); and `node_distance`, each DICE node's nearest NavKit node in plan
(within 1 m in height) as shares up to 0.05 / 0.1 / 0.25 / 0.5 / 1 / 2 / 4 m and beyond. The Rust core
(`bc2_navbuild::measures`) and the Python (`navdiff.paired_graph`) give the same counts. `navparity` reports them
beside the old exact-match measures (0.05 m: `nodes_same`, `edges_same`, `costs` over the matched edges only) and
`navregress` fails a level when one drops. Since round NKS-deep D the old measures are navregress's `INFO`: listed
when they change, never failing (the test harness's parity directions, `testharness/runs.py` and `harness/runs.rs`,
take the same lists).

[code: retired: bfbc2-auto-navkit/tools/navdiff.py:288-353] [code: rust/bc2-navbuild/src/measures.rs:454-555]
[test: retired: bfbc2-auto-navkit/tests/test_navtools_native.py::quick]

## 2. Apply

### XNAV-APP-1: Region edits need a NavKit base; DICE's base takes graph edits only

Status: **inferred**

`navkit apply` refuses without a side file, with a side file that does not load, with walkability (region) edits on
a DICE base, and with a DICE base on a level without DICE path data. On a NavKit base the walkability edits go into
the build; links and route edges go into the result's route graph afterwards (each reported applied or not, with
its reason); on a DICE base a copy of DICE's file takes the graph edits, for this PC only. Traversal annotations go
to `<level>.traversal.json` beside it, never into the route graph.

[code: retired: bfbc2-auto-navkit/navkit.py:836-897] [test: retired: bfbc2-auto-navkit/tests/test_navkit_offline.py::main] [test: retired: bfbc2-auto-navkit/tests/test_navedits.py::main]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### XNAV-APP-2: What the edits guarantee

Status: **inferred**

With no edits, apply gives the regression build's sector meshes and route graphs (only build times differ); an
unwalkable region leaves no walkable ground inside it; an unseed removes its island; a walkable region loses no
walkable ground inside it; the result reads back exactly or apply fails ("not usable").

[code: retired: bfbc2-auto-navkit/navkit.py:884-888] [test: retired: bfbc2-auto-navkit/tests/test_apply.py::main]

Evidence: [inferred: the retired Python proof and implementation are gone; the rule stands as written until a Rust test is cited]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

## 3. Install and restore

### XNAV-INS-1: Install keeps the file it replaces once, in the install ledger, and writes whole

Status: **implemented**

Install refuses while the game runs (or while `tasklist` does not answer in 30 s) or before a build. It is one
journalled commit of the owner `navkit:<lv>` in the game copy's install ledger (XINST-GL-1): the file there before
NavKit is kept once by its sha256 (or recorded as none, so restore knows to remove the file); a later install keeps
that first prior. Another tool's install of the same file stays below NavKit's. The file is written beside its target,
flushed and moved over it. Traversal annotations are installed in the same commit only when made for that exact file
(its SHA-1); stale ones nobody installed are removed. NavKit's markers from before the ledger (`.opfor-orig`,
`.opfor-new`) are adopted into it first; another tool's are refused in words.

[code: retired: bfbc2-auto-navkit/navkit.py:836-883] [code: rust/bc2-cli/src/navkit/driver.rs:153-226]
[test: retired: bfbc2-auto-navkit/tests/test_navkit_offline.py::main] [test: retired: core/tests/test_gameledger.py::cross]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### XNAV-INS-2: Restore gives the level the path data from before NavKit back

Status: **implemented**

Restore takes `navkit:<lv>` out of the ledger: the file from before NavKit is written back, or, for a level that had
none, the installed file removed; when another tool installed over NavKit since, NavKit's layer is taken out from
under it (that tool's file stays, and its revert now gives back what was there before NavKit - audit AU4 DS-1). The
traversal annotations go with it. With nothing installed it says so and changes nothing; it refuses while the game
runs.

[code: retired: bfbc2-auto-navkit/navkit.py:886-922] [code: rust/bc2-cli/src/navkit/driver.rs:228-281]
[test: retired: bfbc2-auto-navkit/tests/test_navkit_offline.py::main] [test: retired: core/tests/test_gameledger.py::cross]

Status note (2026-12-03, SPEC-CITES1): lowered from verified; the proof it cited was retired with the Python and no Rust test or code replaces it yet.

### XNAV-INS-3: DICE's original is the bottom of the ledger's stack

Status: **verified**

DICE's original of a game file is what was there before any owner of the install ledger (the bottom layer's prior,
by its sha256); a file an install put where there was none is reported as installed, never taken for DICE's. A file
no ledger owner holds is answered by the markers of before the ledger (the earliest backup). The three readers (the
NavKit driver, its Rust twin, the map editor) answer alike.

[code: retired: bfbc2-auto-navkit/navkit.py:77-108] [code: rust/bc2-navbuild/src/inputs.rs:168-234]
[code: rust/bc2-editor/src/navdata.rs:871-886]
[test: retired: core/tests/test_gameledger.py::python_twin] [test: xenolith:platform/xenolith-ledger/src/ledger_tests.rs::ds1_sequence_keeps_dices_file]

## 4. OPFOR's optional features (round NAV-FEAT)

The user asked on 2026-11-28 for ladder links, every floor of buildings and towers walkable and joined, and interiors
filled through their doors; the ruling of 2026-10-15 makes ladder links an OPFOR addition beyond DICE's data, optional,
with the campaign files DICE-like. `rust/bc2-navbuild/src/navfeat.rs` holds them; `bfbc2 navkit build <lv> --features
<f>` (`off`, `dice`, `report`, `opfor`, or a list of `ladders=off|legacy|side|graph`, `all-ground`, `doors`,
`breaches`, `report`).

### XNAV-FEAT-1: The features are off unless asked for, and the report never changes the file

Status: **verified**

`Features::default()` (`off`) is the build as it was before this round, the regression's: NavKit's ladder edges
(`LadderLinks::Legacy`, XNAV-LAD-1), no side file, no report. The report (`report`) only reads what walkability records
beside its rules (the refusing rule per surface, the ground before the roof rule): with it on the path data is the
same as without it, but for its sectors' build date and clock words, which the runtime never reads (DQ5). `dice`
leaves the ladder edges out (DICE-like files); `opfor` is OPFOR's multiplayer profile: every feature on, ladder links
on every piece of ground in the route graph and the side file.

[code: rust/bc2-navbuild/src/navfeat.rs:61-195] [code: rust/bc2-navbuild/src/walk.rs:1573-1600]
[test: rust/bc2-navbuild/src/navfeat_tests.rs::features_are_off_unless_asked_for]

### XNAV-LAD-1: DICE's campaign files have no ladder links; NavKit's old ladder edges stay the default

Status: **observed**

DICE's path data has no route edge steeper than walkable ground (`navdata.LADDER_DY` / `LADDER_SLOPE`: none in the 15
regression files), so floors reached only by ladder are islands. NavKit has linked every ladder whose two ends it
finds (the foot and top surface nearest the ladder's collision box within 1.5 m and the ends' height bands,
`walk::ladder_ends`) with an edge in that sector's route graph since 2026-10-21, campaign files included
(`LadderLinks::Legacy`). Leaving them out (`dice`) makes the files DICE-like but measures worse on the regression:
the old edges stand in for routes DICE walks that NavKit's ground does not join (sp_008 `ai_pairwise` 95.5 -> 91.9,
sp_004_b 88.3 -> 87.0) while `over_connection` improves (17.28 -> 17.04 % mean); by XNAV-BLD-3 the old edges stay the
default until the user rules. The user ruled (2026-11-28): the ladder edges stay in the generated .hpd by default for
now; revisit DICE-like (`--features dice`) once our planner uses the side-file ladder links and a live climb passes.
The ladder seeding (a ladder whose one end is kept seeds the ground at its other end)
is in every build.

[data: navparity on the 15 regression levels: ladder_ground 0.02 - 3.27 % on 8 levels with NavKit's old ladder edges, 0 in DICE's files]
[data: round NAV-FEAT, `dice` against the regression reference (`_rounds/nav-feat/out/parity_dice_vs_regression.json`): 13 campaign levels, mean ground 98.21 = 98.21 %, extra_ground 8.61 -> 8.73 % (the ground the ladders reached counted as extra), connectivity 99.08 -> 99.08 %, ai_pairwise 95.26 -> 94.87 %, over_connection 17.28 -> 17.04 %]
[code: rust/bc2-navbuild/src/build.rs:259-290]

### XNAV-LAD-2: A ladder link is a route edge in the `.hpd` and a record in the side file

Status: **inferred**

The `.hpd` has no edge kind (an edge is its two nodes and a cost word the runtime never reads, DQ5), so a ladder link
in the file is an ordinary foot-top edge, which DICE's go-to and OPFOR's planner on the same file both plan through;
it can only join two nodes of one sector (a ladder whose ends lie in two sectors is a side-file link only). Each link
is also a record of the side file (XNAV-SIDE-1, kind `ladder`): its ends, the route node and island at each, the
direction to face (from the foot towards the ladder's box), the box, and `in_graph`. `LadderLinks::Side` keeps the
edges out of the `.hpd` (DICE's go-to never plans through a ladder; OPFOR's planner adds the records) for the case the
live check below finds DICE's mover stalling at a ladder.

[inferred: the edge record has no kind field (formats/hpd.md HPD-EDGE-*) and DQ5 found the cost word unread; a ladder edge is indistinguishable from a walk edge to the runtime, so whether a bot climbs depends on the soldier's controller (XNAV-LAD-4), not on the file]
[code: rust/bc2-navbuild/src/navfeat.rs:913-972] [code: rust/bc2-navbuild/src/sector.rs:187-214]

### XNAV-LAD-3: A ladder's ends on every piece of ground beside it (OPFOR only)

Status: **implemented**

With `all-ground` (BF1943's `LADDER_ALL_GROUND`, `navwalk.ladder_end_options`) each end takes the kept surface nearest
the ladder of every piece of ground within its reach and height band that the step rule does not join within 3 m
(`LADDER_LOCAL`), and every foot-top pair is a link: a tower's ladder stands both on the ground outside its frame and
on the floor the frame encloses (Wake Island's towers, where linking only the nearer left the ladder out of the
network).

[code: rust/bc2-navbuild/src/walk.rs:1290-1371] [code: rust/bc2-navbuild/src/walk.rs:1989-1998]

### XNAV-LAD-4: Climbing is the soldier controller's ladder state; OPFOR's decision layer walks the bot into it

Status: **inferred**

The soldier controller enters its climbing state (3) from OnGround when its state input reports a ladder in reach
(+0x30) and the forward input (+0x04) is not below 0, and from InAir on a ladder (round DQ7); DICE's goals and
behaviours never climb (BOT-RT-7, BOT-MOV-4). An AI soldier is moved by its move target and velocity, its input
levels unused (PHX0 ph-1), so the forward input stays 0, which the test accepts. OPFOR's layer therefore follows a
ladder record by sending the bot to the foot node, turning it to the record's `face`, and setting the move target on
the ladder's top end; leaving the ladder at the top is the controller's. Open (a live check, LIVE-BOT1): who sets
+0x30 for an AI soldier, and whether the climbing state moves an AI soldier up under a move target above it.

[inferred: round DQ7's OnGround / InAir state tests (OnGround 0xAB4750, InAir 0xAB44E0) and PHX0's ph-1 (AI soldiers move by the move target and velocity)]

### XNAV-FLOOR-1: Floors, structures and whether each is reached

Status: **verified**

The report (`<lv>.navfeat.json`) finds on each stage, in the sectors that stage writes, every piece of standable
surfaces (the capsule fits, flat by the slope rule, not forced out) that has ground 1.8 m or more below it or a roof
1.9 - 15 m above it, grown by the step rule, 2 m2 or more and level (its heights' 10 - 90 % spread within 0.35 m, or
5 % of its extent: rock and cliff tops, pitched roofs and ramps are not floors): a floor. Floors sharing a sample
column are one structure (stacked over one footprint); a structure with accessible floors 1.8 m or more apart is
multi-floor, and fully connected when all of them are reached. A floor is reached when a route node of the main
(largest) route island of the graphs written stands on one of its surfaces, or, with no route node on it, when one of
its kept surfaces lies in a ground component whose nodes are the main island's (the ground's island: the main one when
it holds any, else its largest); "with ladders" counts the side file's ladder links too, "with links" every side-file
link but the conditional breaches. A floor is accessible when it is reached, a
ladder ends at it, or it lies under a roof and not mostly on forbidden objects; kept ground alone is no evidence (the
sector-edge seeds keep roofs as islands), nor a stair surface beside it (object edges read as stairs). The unreached
accessible floors are listed with their cause (XNAV-FLOOR-2).

[code: rust/bc2-navbuild/src/navfeat.rs:344-590] [code: rust/bc2-navbuild/src/navfeat.rs:973-1045]
[test: rust/bc2-navbuild/src/navfeat_tests.rs::a_platform_reached_only_by_ladder_is_a_floor_with_its_cause]
[test: rust/bc2-navbuild/src/navfeat_tests.rs::a_ladder_link_joins_the_platform_island]

### XNAV-FLOOR-2: The cause of an unreached floor

Status: **verified**

In this order, the first that holds: `ladder only` (reached with the ladder links, not on foot); `no route join`
(kept, its ground joined to the main island's, the route graph not: a generator join to fix, not a feature);
`rules: <rule>`
(no surface of it kept or walkable: the rule that turned most of them down - headroom, no room for the capsule, a
forbidden, dynamic or excluded object, the slope, or water / extent / hand edit); `roof rule` (kept, then dropped by
the roof rule: no anchor on it); `step height` (main-network ground beside it that the step rule does not join, the
smallest height difference given); `sampling gap` (main-network ground at its height beyond columns with no surface
near that height); `ladder only (no ladder link)` (a ladder ends at it, the links off); `missing stair link` (a stair
surface beside it); `closed (a refused opening)` (main-network ground at its height beyond columns of refused
floor, XNAV-DOOR-2) and `closed (a wall)` (beyond a wall: no standable surface between); `rules` again where most of
it is refused; else `no access`.

[code: rust/bc2-navbuild/src/navfeat.rs:836-900]
[test: rust/bc2-navbuild/src/navfeat_tests.rs::a_step_too_high_is_named]

### XNAV-DOOR-1: DICE's doorways are plain ground: doors are absent from path data

Status: **observed**

DICE's campaign path data holds walkable ground at its `PdtWhenAlive` doors and gates and never two islands there:
DICE leaves the doors out (HPD-RT-2) and routes through the opening; it has no door links. NavKit does the same
(`DYNAMIC_FLOOR`, `DYNAMIC_ABSENT_HEADROOM`), so an interior with a door is filled and joined through it.

[data: DICE's 15 regression files (`_rounds/nav-feat/out/dice_doors.json`): 626 PdtWhenAlive doors and gates; DICE's 0.8 m cells within 1.2 m of 486 of them (sp_02 40 of 40, sp_004_b 98 of 98, sp_005 94 of 114, ons_mp_004 22 of 22), two islands at none; no cells at sp_009's 4 aircraft doors or ONS_MP_002's 34 doors]

### XNAV-DOOR-2: Doorway links where a door's two sides are two route islands

Status: **implemented**

For each `PdtWhenAlive` object named door or gate, the report gathers the kept surfaces within 2 m of its placement
and 1 m below to 1.2 m above it, by route island: one island is an open door (on or off the main network), none a door
without ground. Where two or more islands meet at a door, `doors` writes a side-file link (kind `door`, not in the
route graph) from the main network's side, or the largest island's, to each other island's nearest surface. Most of
BFBC2's closed rooms have no door object, though: their entries are openings in the building's own mesh that the
rules refuse (a frame narrower than the capsule, a sill above the step, a slope). An unreached accessible floor with
ground in the mesh and main-network ground at its height within 2.5 m across such an opening (floor within 0.3 m of its height in every
column between, so not a wall's body) gets with `doors` a side-file link of kind `entry` through it, `refused_by`
naming the cause. Windows are counted, never linked: BFBC2's soldier has no vault. The user accepted these entry
links as OPFOR-only side-file links (2026-11-28); they are verified live in the next bots live block, and any opening
that fails there is dropped.

[code: rust/bc2-navbuild/src/navfeat.rs:590-637] [code: rust/bc2-navbuild/src/navfeat.rs:1058-1147]

### XNAV-DOOR-3: Breach links from closed interiors of destructible buildings

Status: **implemented**

A floor under a roof that is not reached, with a `PdtWhenDestroyed` or `PdtWhenPartDestroyed` object within 20 m, gets
with `breaches` a conditional side-file link (kind `breach`) across its nearest wall (main-network ground at its
height within 2.5 m, no standable surface between) with `condition` {object, index, `event: destroyed`}: OPFOR's
layer enables it when that object (or a part of it) is destroyed (BOTS-BREACH). DICE's runtime switches a destroyed
object's path data off (`PdtWhenDestroyed`, HPD-RT-2); the opening a destruction makes is not in either file.

[code: rust/bc2-navbuild/src/navfeat.rs:1148-1200]

### XNAV-SIDE-1: The side file is `bfbc2-traversal` version 2

Status: **verified**

`<lv>.traversal.json` beside the path data: `format`, `version` 2, `level`, `pathdata`, `pathdata_sha1` (the installer
carries it only with that exact file, XNAV-INS-1), `links`. A link keeps version 1's fields (`kind`, `two-way`,
`bottom`, `top`, `rise`, `length`, `bottom_node` and `top_node` {id, pos, island, distance}, `joins_islands`, `by`,
`when`) and adds `in_graph`, a ladder's `face` and `ladder` {index, lo, hi}, a door's `object` and a breach's
`condition`. `by` is `navkit` for the generated links; `navkit apply`'s hand traversals stay version 1 records.

[code: rust/bc2-navbuild/src/navfeat.rs:1305-1322] [code: rust/bc2-navbuild/src/inputs.rs:1275-1300]
[test: rust/bc2-navbuild/src/navfeat_tests.rs::the_side_file_is_version_2_of_the_traversal_format]

## Parity target

Set by the user, 2026-11-22. "100 % parity" with DICE's path data means a full content match, not byte identity
(XNAV-BLD-3 says builds only get closer; this says how close is done). Every NavKit round reports against it, on all
35 DICE files (`rust/bc2-formats/examples/kynapse_probe.rs`) and the regression levels (`navparity`, `navregress`):

1. **What bots experience,** on every level: `ground`, `connectivity`, `ai_coverage` and `ai_pairwise` at 99.5 % or
   more; `extra_ground` and `over_connection` under 1 %; `sectors_extra` 0.
2. **DICE's structure, rule by rule:** each generator rule of `kynapse_generation.md` that is decoded is reproduced
   exactly on DICE's files (the rule's own probe count), so `areas_same`, `portals`, the graph's measures and the
   D / F recall rise round by round (NKG1-NKG3) towards 100 %. The graph is judged over every DICE node and edge
   (round NKS-deep E, XNAV-MEAS-1): `nodes_paired` (DICE's nodes with a NavKit partner within half a propagation
   step), `nodes_paired_candidate` (the same pairs as a share of NavKit's nodes, so extra nodes earn nothing),
   `edges_paired` and `costs_paired` (DICE's edges held by the partners, and those with the cost within a tenth),
   with the nearest-node distance histogram; `nodes_near` (within 2 m) stays. The old exact-match measures
   (`nodes_same`, `edges_same` within 5 cm, `costs` of those few edges) are kept beside them for one round
   (NKS-deep E) so the change is visible, then dropped from the target (round NKS-deep D: navregress lists them,
never failing).
3. **Listed exceptions only:** DICE data that describes a level as it no longer is (SP_03's 93 nodes under the PC
   ground, `navparity.stale_nodes`), where the current level wins; and any rule shown to be unrecoverable from
   DICE's output, named with its evidence. Nothing else may stay short of the target unexplained. Named by the user's
   ruling (2026-11-22, round NKG3): sp_02's `df_d_recall` 21.86 -> 21.53 % under DICE's terrain rule for D sides
   (KYG-DF-1): 43 of DICE's 12,932 sides, lost where the terrain's slope across the side is 0.60-0.77 and the centres'
   step 0.60-0.65 m, the band where DICE breaks only 17-34 % of sides and the height field's 1 m quantisation hides
   DICE's own slope measure; every other level's D precision and recall rose with it.
   Named by the user's ruling (2026-11-23, round NKS-deep B) with DICE's node placement on (KYG-NODE-7, KYG-NODE-8,
   KYG-EDGE-5; `nodes_near` 47.63 -> 56.21 %, `ai_pairwise` 92.67 -> 95.57 %, `connectivity` 98.79 -> 99.06 % on the
   15 levels): `costs` 95.29 -> 84.92 %, `nodes_same` 0.66 -> 0.63 % and `edges_same` 0.02 -> 0.01 %, measures of
   tiny exact-match samples (edges matched within 5 cm, a handful a level; nodes on DICE's exact positions, which the
   old cell-centre nodes met only on DICE's 4 % of cell-centre nodes); `over_connection` 15.31 -> 15.74 %, mostly the
   matched sample growing (sp_003_b's wrongly joined DICE group pairs 8,622 -> 7,629 and sp_03's 5,442 -> 4,753 while
   their matched DICE nodes grow 19,318 -> 29,999 and 21,654 -> 31,379), with one real rise, sp_007 10.87 -> 17.47 %
   (a 142-node DICE island joined to the main group by short detailed edges beside DICE's own island boundary; handed
   to round NKS-deep D); and the per-level dips `connectivity` sp_007 -0.21, ons_mp_002 -0.15, sp_004_b -0.10,
   `nodes_near` sp_009 41.08 -> 32.43 % (the old build held 2.6 x DICE's nodes there; NavKit's nodes near a DICE node
   23.0 -> 32.4 %) and sp_008_b 61.82 -> 59.16 %, `ai_pairwise` sp_008 96.2 -> 95.5 % (`rust/BENCHMARKS.md` "NKS-deep
   B").
   Named by the user's ruling (2026-11-27, round NKS-deep D) with object lips held to flat floor on both sides
   (`navwalk.LIP_OBJECT_FLAT_ALL`, `WalkSettings::lip_object_flat_all`; on the 15 levels `ai_pairwise` 95.57 -> 95.89 %,
   `nodes_paired` 23.30 -> 23.40 %, `over_connection` 15.74 -> 15.69 %, `extra_ground` 8.31 -> 8.29 %, every other mean
   as good or better): `ground` 98.217 -> 98.213 % (the mean); sp_005_b `ai_pairwise` 98.5 -> 98.2 %; sp_006 `outline`
   98.79 -> 98.68 %; sp_01 `nodes_paired_candidate` 23.55 -> 23.48 %, sp_005 26.67 -> 26.62 % and sp_02
   `nodes_paired` 19.03 -> 18.98 % (`rust/BENCHMARKS.md` "NKS-deep D").

Measured 2026-11-20 (15 regression levels, means): `ground` 98.22 %, `connectivity` 98.79 %, `ai_coverage`
99.16 %, `ai_pairwise` 92.67 %, `extra_ground` 8.31 %, `over_connection` 15.31 %, `sectors_extra` 1.33;
`areas_same` 5.18 %, `portals` 6.47 %, `nodes_same` 0.64 %, `nodes_near` 47.63 %, `edges_same` 0.02 %, D / F recall
18.8 / 33.5 %.

Measured 2026-11-22 after round NKG1 (the same levels, means): every measure above unchanged; the directed measures
navparity reports since NKG1, the graph as the runtime walks it (KYRT-PATH-3: a node's edges are all its copies';
edges into a border node with no owner copy dropped), `runtime_connectivity` 98.41 % (sp_003_b 90.01 % lowest) and
`strong_share` 99.69 % (DICE's own files 97.30 %). Structure (probe): table bounds the node box in 2,489 of 2,494
sectors (0 before), duplicate edges 0 (6,916), diagonal-neighbour links 5,922 of 14,904 entries (0 of 8,994; DICE
5,682 of 14,562).

Measured 2026-11-22 after round NKG2 (the same levels, means): `runtime_connectivity` 98.41 -> 98.80 % (sp_003_b
92.67 % lowest), `strong_share` 99.69 -> 100 % on every level, `nodes_same` 0.64 -> 0.66 %; `costs` 95.91 -> 95.29 %
(more edges matched, the new ones a sixteenth off: rust/BENCHMARKS.md "NKG2"); every other measure unchanged. Structure
(probe): border ids 125,145 (DICE 103,085), shared by 3 / 4 sectors 3,967 / 2,272 (DICE 4,799 / 3,553), edges out of
non-owner copies 0 (DICE 7,355). Named exceptions added by NKG2 (kynapse_generation.md): the lookup lists' tie order
(KYG-NODE-3) and the exact node placement (KYG-NODE-1) are not recoverable from DICE's output so far; DICE's detailed
sectors wait for a pitch-0.2 sampling run over DICE's list (KYG-DET-1).

Measured 2026-11-22 after round NKG3 (the same levels, means): DICE's terrain rule for D sides (KYG-DF-1, on by the
user's ruling): `df_d_precision` 50.53 -> 56.71 %, `df_d_recall` 18.84 -> 23.89 % (normal pitch 32.80 -> 40.60 %),
every other measure unchanged; sp_02's `df_d_recall` 21.86 -> 21.53 % is the named exception above
(rust/BENCHMARKS.md "NKG3"). Named exception added by NKG3: DICE's slope measure within 0.01 of
its threshold (the height field's quantisation hides it, KYG-DF-1).

Measured 2026-11-23 after round NKS-deep E (the same levels, means; B's placement on, the build unchanged): the
graph over every DICE node and edge (XNAV-MEAS-1) `nodes_paired` 23.30 %, `nodes_paired_candidate` 18.82 %,
`edges_paired` 4.78 %, `costs_paired` 1.70 %; each DICE node's nearest NavKit node within 0.5 m 12.6 %, within 2 m
51.8 %, none within 4 m 26.3 %. Beside them for this round the old `nodes_same` 0.63 %, `edges_same` 0.01 %, `costs`
84.92 % (of the few edges matched within 5 cm). DICE's seed list (KYG-SEED-2), the midline cut (KYG-AREA-4 / 5) and
DICE's detailed sectors from the offline 0.2 m samples were measured and left off (rust/BENCHMARKS.md "NKS-deep E").

## Open questions

- The levels where NavKit's coverage still falls short of DICE's (docs/dev/reference/kynapse-navigation-data.md and the parity runs); the goal is
  a full content match, not byte identity, as the parity target above sets it.
- ~~Offline sampling is not yet a `navkit.py` step~~: it is `navkit.py sample <level> --offline` on the Rust core's
  offline sampler (`bc2_navbuild::sampler`, round NKS-deep C).
- ~~The game's own check that a level's path data matches its level~~: there is none (KYRT-LOAD-5, round DQ5); the
  runtime loads data built for another state of the level without an error (HPD-RT-2), so the suite's checks are the
  only ones.
