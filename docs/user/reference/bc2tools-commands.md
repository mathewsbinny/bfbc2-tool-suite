---
title: bc2tools commands
type: reference
audience: modder
status: current
owner: tools
last-reviewed: 2026-12-12
---
# bc2tools commands

This page lists the `bc2tools` commands a modder uses, grouped by job, with their arguments. It follows the usage
text that `bc2tools` prints when it runs without a tool, and each command's own usage line in the source.

## The program
`bc2tools.exe` runs one tool per call:

```text
bc2tools <tool> <arguments>
```

| Call | What it does |
|---|---|
| `bc2tools` (no tool) | prints the list of tools on standard error, exit code 2 |
| `bc2tools <unknown>` | `bc2tools: unknown tool "<unknown>"`, then the list, exit code 2 |
| `bc2tools --version` | prints `bc2tools <version>` |
| `bc2tools --source-hash` | prints the fingerprint of the sources it was built from (empty for a plain cargo build) |

`bfbc2.exe` is a forwarding shim: it passes every argument to `bc2tools.exe` beside it and returns its exit code. The
environment variable `BC2TOOLS_EXE` names another `bc2tools.exe`. The map editor runs `bfbc2.exe` to prepare levels,
so keep both programs in one folder. Some usage lines still say `bfbc2`: they mean the same program.

**The root.** The tools that read a game's levels take `--root <folder>`: your BFBC2 folder (the one holding
`BFBC2Game.exe`). Without it they look in the folder named by `BFO_ROOT`, then for an install folder beside or above
the suite. The tools that take `--root` are `prepare_level`, `navkit` and the other navigation tools, `caches`,
`terrain`, `stockmp`, `harness`, `bf1943import`, `knavbuild` and `causeway`.

## Setup and checks
| Command | What it does |
|---|---|
| `doctor [--game <folder>]` | checks the setup: version, the settings, the game folder and its files, whether the game runs, the install ledger. Prints a fix for each problem. Writes nothing. The report hides your user name and PC name. |
| `settings` | prints the settings file's path and the game folder |
| `settings game-folder <folder>` | saves the game folder the installs write into; refused when the folder holds no `BFBC2Game.exe` |
| `settings game-folder --clear` | removes the game-folder setting |
| `data where <kind> <name>` | prints where a data set is, for example `data where work prepared-levels` |
| `data doctor [--full] [--json] [--no-scan] [--sample <n>]` | reads the data root: every data set, its size and manifest, duplicates, stale scratch, links. Writes nothing. |

`data` also takes `--data-root <folder>` to name the data root for one call. See [the data root](../explanation/data-root.md).

## Levels
| Command | What it does |
|---|---|
| `prepare_level <level> [--root <folder>] [--terrain-only]` | unpacks one level into the data root for the map editor and the navigation tools |
| `prepare_level --all [--era <era>]... [--root <folder>]` | prepares every level, or every level of the eras named; writes `prepared-levels.json` |
| `levelcheck <level> [--game <folder>] [--stage <folder>] [--server <folder>] [--compare <level>] [--deep] [--json] [--out <report.json>]` | checks that a built or installed level is wired into the game as the game needs it. Only reads. |
| `levelcheck --all [--game <folder>] [--json] [--out <report.json>]` | the same for every level, one line each |
| `leveldiff <a.dbx> <b.dbx> [--match-objects] [--type <text>] [--ignore <field>] [--summary] [--all] [--json <file>]` | compares two `.dbx` level files instance by instance |

## Map projects and installs
| Command | What it does |
|---|---|
| `install mapedit plan <stage> [--game <folder>] [--check-game <folder>] [--work <folder>]` | checks an exported stage and prints every change an install makes. Writes nothing. |
| `install mapedit apply <stage> [--game <folder>] [--check-game <folder>] [--work <folder>]` | installs the stage: every check first, the level's registration last |
| `install mapedit revert <LEVEL>... \| --all [--game <folder>] [--work <folder>]` | takes exported levels out; every shared file goes back byte for byte |
| `install mapedit status [--game <folder>]` | lists the exported levels installed |
| `project share <project.mapedit.json> <empty folder>` | copies a map project to give to others: no PC name, no user name, paths cut to file names |
| `gameledger status <game>` | one line per installed file: its owner, the file and its state |
| `gameledger holders <game> <file>` | the owners that hold a file |
| `gameledger original <game> <file>` | the path holding the game's own version of a file (exit code 1: none) |
| `gameledger recover <game> [--force]` | rolls back an interrupted install or uninstall |
| `gameledger check <game>` | the install ledger's health (exit code 1: needs attention) |
| `gameledger forget <game> <owner> [--only-missing] [--dry-run]` | drops an owner from the ledger; no game file is touched |

`--game` defaults to the game-folder setting. `--check-game` is the game copy the stage is checked against (default:
`--game`). `--work` is where the shared patches are built (default `%LOCALAPPDATA%\bfbc2-tool-suite\work\mapedit`);
it is removed when the run ends.

## Terrain
```text
bc2tools terrain generate --biome arid|jungle|snow|temperate|vietnam --size 1024|2048 --seed <n> --out <folder>
                          [--name <T>] [--border <m>] [--water <share>] [--pad <x>,<z>[,<r>]]... [--erosion <k>]
                          [--rough <0-1>] [--no-ring] [--water-level <m>] [--donor <level> [--root <folder>]]
```

It writes a new terrain into `--out`: the height field, its ring, the material map, the water mesh, and
`terrain.json` with the seed and settings. `--donor <level>` also writes the visual side from that level of the game.
Nothing is written into a game folder.

| Option | Meaning | Default |
|---|---|---|
| `--name <T>` | the terrain's name; the files are named after it | `TG_<BIOME>_<seed>` |
| `--border <m>` | the border ring's height minus the centre's, in metres; negative for a sea edge | |
| `--water <share>` | the share of the ground under water, 0 to 1 | |
| `--pad <x>,<z>[,<r>]` | a site levelled for an objective, in world metres | radius 24 |
| `--erosion <k>` | erosion droplets per 1,000 samples | 125 |
| `--rough <0-1>` | the escarpment's strength | 1 for temperate, 0 for the others |
| `--no-ring` | no ring of terrain around the main height field | a ring is written |
| `--water-level <m>` | the water's height in metres | the donor's, with `--donor` |

## Game files
| Command | What it does |
|---|---|
| `fbrbtool unpack <file.fbrb> <outdir>` | unpacks a bundle |
| `fbrbtool pack <dir> <file.fbrb>` | packs an unpacked folder into a bundle |
| `fbrbtool list <file.fbrb>` | lists a bundle's entries |
| `fbrbtool big <file> <outdir>` | unpacks a BIGF or BIG4 archive |
| `dbxedit xml <file\|folder> ...` | converts binary `.dbx` files to XML |
| `dbxedit roundtrip <file\|folder>` | reads and writes files back, and reports any difference |
| `dbxedit edit <in.dbx> <out.dbx> <command\|@file> ...` | edits a file: `replace=<old>\|<new>`, `drop=<guid>`, `dropfield=<name>`, `graft=<source.dbx>\|<guid>` |
| `dbxedit import <in.xml> <out.dbx> [--like <original.dbx>] [--types <file.dbx\|folder>] ...` | writes a binary `.dbx` from XML (exit code 3: some field types were guessed) |
| `dbxedit check <level.dbx> [--slots-from <level.dbx>] [--bundle <folder>] ...` | checks a level file |
| `dbxedit fixslots <in.dbx> <out.dbx> --from <level.dbx>` | repairs a file's slots from another level file |

## Navigation
| Command | What it does |
|---|---|
| `causeway scene <level> [--out <file.cwscene>] [--extent core\|full] [--margin <m>] [--root <folder>]` | writes a prepared level as a navigation source scene |
| `causeway bake <level> [--out <file.cwnav>] [--threads <n>] [--extent ...] [--margin ...] [--root ...]` | writes the scene, then bakes navigation data (`.cwnav`) beside it |
| `causeway batch [--levels a,b] [--out-dir <folder>] [--bake] [--threads <n>] [--report <file.json>] ...` | the same for every prepared level, or the ones named |

`causeway` runs a separate program, `bc2-causeway.exe`, that is not part of the standard build. Without it, the
command says how to get it and exits with code 2. `--extent core` (the default) covers the spawns and objective areas
plus `--margin` metres (default 250). The level must be prepared first.

## Caches
```text
bc2tools caches [--list | --prune | --clear | --report | --prune-targets] [--yes] [--no-work] [--root DIR] [name ...]
```

| Option | What it does |
|---|---|
| `--list` | each cache: its folder, size, files and cap (the default) |
| `--prune` | deletes the least recently used files beyond each cap (every cache and the logs when no name is given) |
| `--clear` | deletes the cached files (every shared cache when no name is given; project caches and the logs only by name) |
| `--report` | every cache with its size and cap, the overall budget, the logs, and the root's work folder by kind |
| `--no-work` | with `--report`: leaves the work folder out (its scan takes a while) |
| `--prune-targets [--yes]` | lists Rust build folders whose checkout is gone; `--yes` deletes them |
| `--root DIR` | the root whose project caches to act on |

The cache names are in [settings and caches](settings-and-caches.md).

## Other tools
These tools are in the same program. Each takes its own arguments.

| Tools | What they are |
|---|---|
| `aptcheck`, `aptrefs`, `bc2loc` | the menu tools: menu movie checks, their cross-references, the localised texts |
| `aptview <movie> [--compare <movie>] [--json <out>]` | a menu movie's panel as text or JSON |
| `aptgraft` | grafts parts of one menu movie into another |
| `assetview <asset> [--panel <p>] [--against <asset>] [--json]` | the map editor's asset viewer panels and checks, as text |
| `exeref`, `crashreader` | the crash reader: the game's crash report turned into names and hints |
| `hpdtool`, `hkpack` | AI path data (`.hpd`) and Havok packfiles |
| `convert`, `audio`, `aimanim` | the Xbox 360 resource converter, sounds, aim poses |
| `stockmp` | gives a stock multiplayer level an AI layer |
| `meshview`, `culltree` | meshes and their index; a level's static cull tree |
| `navkit`, `levelobjects`, `ladders`, `ordercheck`, `navcompare` | the legacy navigation builder and its tools |
| `graphstats`, `hpdcheck`, `detailed`, `navparity`, `navregress`, `sample_all` | more legacy navigation tools |
| `harness`, `texqa` | the map test harness; the texture check |
| `shaderdb`, `renderqa`, `xdiff` | the shader database tools |
| `dbxcatalogue`, `dbxparity`, `portparity` | the BF1943 importer's catalogue and checks |
| `apt`, `stfs`, `xiso`, `bf1943import`, `fbrb1943` | the console file readers, the BF1943 importer and bundle tool |
| `botmeasure` | the bot navigation gate: spawns routed to objectives, against a baseline |

`tasks`, `spec`, `test`, `baseline` and `crashes` (the live runs' crash index: `scan`, `list`, `show`; see
[Use the crash index](../../dev/how-to/use-the-crash-index.md)) are for contributors to the suite.

## See also
- [Exit codes](exit-codes.md)
- [Settings and caches](settings-and-caches.md)
- [Prepare levels](../how-to/prepare-levels.md)
- [Export a map](../how-to/export-a-map.md)
