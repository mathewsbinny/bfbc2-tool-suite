# The data architecture (round DA0)

One data root outside every repository, fixed categories with a rule each, a registry of every data set, one resolver
mirrored in each project, and tools that check the layout (`bfbc2 data doctor`), plan the move to it (`bfbc2 data
plan`) and carry out a reviewed plan (`bfbc2 data apply`). The code is `rust/bc2-gamefs/src/data/` (with
`rust/bc2-cli/src/data_cli.rs`) and `core/bfbc2core/datareg.py`. Both read one built-in registry,
`core/bfbc2core/data_registry.json`.

This document is the design. The numbers come from round JS0's scan of 2026-11-27 (`_rounds\js0\*.tsv`) and from
the first `bfbc2 data doctor` run on the same machine. The machine has one C: drive with about 117 GB free, 15 GB of
RAM, several agents building at once, and WW2 rebuilds that peak at 9-10 GB.

## 1. The workload

| Where | Size | What it is | Can it be made again? |
|---|---|---|---|
| OPFOR `work\navsample` | 12.7 GB | the DLL's recordings of play sessions | no |
| OPFOR `work\onslaught` | 17.5 GB | the Onslaught builds the console stages start from | no (not from game\ alone) |
| OPFOR `work\backups\napisal_ons_2026-10-29` | 2.6 GB | a backup of Napisal's install | no |
| BFBC1 ISO in `project-opfor-bfbc` (no git) | 7.8 GB | the user's disc image | no |
| `operation-rising-sun\work\extracted` | about 1.5 GB | BF1943's Xbox data, extracted; restored byte-identical after a repo delete broke the WW2 rebuild | yes, from the user's package (manifest exists) |
| bfo `work\bfbc1\extracted` | 3.7 GB | BFBC1 extracted from the ISO | yes, minutes |
| OPFOR `work\levels` | 15.9 GB | unpacked levels (a cache) | yes, hours |
| OPFOR stage scratch (`console_*`, `combat_*`, `sectoroff`, `menus`) | 26.9 GB | per-step working folders, kept from before round D1 | yes |
| OPFOR `work\navsample_offline`, `navkit\boundary` | 11.4 + 4.0 GB | old NavKit outputs | yes |
| OPFOR `game\` | 10.3 GB | the project's game copy | yes, retail plus every install |
| bfo `engine\` | 10.7 GB | a full copy of the game, matching OPFOR's game\ and retail by hash | yes, setup-engine |
| `_rounds\airraid\...\game` and `work` | 11.6 + 8.1 GB | a parked round's full copies | yes |
| `rust-targets\*`, the repos' `target\` | about 32 GB | cargo builds | yes, minutes each |

Two figures settle the design. About **64 GB is duplicated content**: three game copies, stage scratch that repeats
the levels cache, and NavKit outputs. And **the irreplaceable inputs (about 41 GB) sit in the same folders as 80+ GB
of regenerable caches.** Today one `rmdir /s` on OPFOR's `work\`, or deleting a retired repository, destroys data
that cannot be made again. That has already happened once (the BF1943 extraction, 2026-11-27). The `s$lv` folder
nearly did the same: it held 91 junctions into the main `game\`, and a delete that followed them would have emptied
the game.

## 2. The data root and its categories

```text
<data root>\                 BFBC2_DATA, else settings.json "data_root", else <projects>\_data
  registry.json              this machine's sets (added to the built-in registry, replacing entries by name)
  manifests\<set>.json       each set's verification manifest (bfbc2-data-manifest/1)
  sources\                   the user's originals
  extracted\                 deterministic extractions
  work\<project>\            regenerable caches and per-step scratch
  staging\<pipeline>\<era>\  install outputs
  installs\                  game copies and their shared base
  archive\                   retired repositories
<projects>\battlefield-decomp-work\<game>-decomp\   the private tier (outside the data root, see below)
```

| Category | Rule |
|---|---|
| `sources` | The user's originals. Read-only, hash-recorded (a manifest before anything moves), never duplicated, never regenerated. Backed up. |
| `extracted` | Deterministic extractions from sources. Each has a manifest, so it can be rebuilt and checked byte for byte. |
| `work` | Regenerable caches and per-step scratch, one folder per project. Under one budget and cleaned by rule: scratch is deleted at its step's end (round D1), and stale scratch is listed and deleted by plan. |
| `staging` | Install outputs per pipeline and era (the WW2 install, the Onslaught ports, the map-editor exports, bfo's modules). Installers consume staging; nothing copies a game folder to get content. |
| `installs` | Game copies per project. Their unchanged files are hard links to one shared base (`installs\bfbc2-base`), so a copy costs only its own changes. |
| `private` | EA-derived research: decompilations, decompiler notes, Ghidra projects. Never public and never in a repository with a remote. |
| `archive` | Retired repositories and finished work, kept read-only. No pipeline reads them. Anything private in the archive is treated as private. |

**The private tier lives outside the data root**, in `C:\Programming\Projects\battlefield-decomp-work\` with one
folder per game. This was the user's decision (2026-11-27). `bfbc2-decomp\` is the former bfbc2-decomp-private: the
DC0 database plus a local-only git repository that must never get a remote. `bf1943-decomp\` holds the archived BF1943
Xenon decompilation, and more games follow. Keeping the tier apart has three advantages:
- it can have its own backup and access policy;
- a data-root backup or share never carries EA-derived material;
- its git repository never mixes with data that is copied around.

The registry names the folder in `private_roots`, so every folder under it counts as private, including future games.
Each game's folder is also registered as a set (`private/bfbc2-decomp`, `private/bf1943-decomp`, `"move": false`).
The `private` category inside the data root stays empty.

**The projects folder** is found the same way by every tool: the first folder at or above the start that holds
`_data`; otherwise the first that holds a checkout (a `.git`) of one of the projects. `_rounds` and a round's folder
never count. So a round's worktree (`_rounds\<round>\bfbc2-tool-suite`) finds the same data root as the main checkout.
The Rust tools start from their binary's folder, then the working folder. The Python tools start from the suite. A
build folder such as `rust-targets\bfbc2-tool-suite` is not a checkout (it has no `.git`), so a binary there still
finds the real projects folder. The first doctor run caught exactly this bug.

**Round DP1** adds `paths.data_root()` with the same order (`BFBC2_DATA`, the settings' `data_root`,
`<projects>\_data`). It moves BF1943's default to `<data root>\extracted\bf1943\dist\xenon`, which is this registry's
`extracted/bf1943` set. When DP1 merges, `datareg.data_root` and `paths.data_root` must give the same answer, and one
should call the other.

## 3. The registry

`bfbc2-data-registry/1`, JSON with sorted keys. Each set has:

| Field | Meaning |
|---|---|
| `name`, `kind` | unique name; one of the seven categories |
| `path` | its home below `<data root>\<kind>` (`/`-separated) |
| `legacy` | where it is today (`{projects}`, `{drive}`, `{data}` expanded); the resolver's fallback until the move |
| `move` | `false`: registered where it is (the retail installs in `C:\Games`, `rust-targets`, OPFOR's `game\`, the private tier) |
| `file` | a single file (the ISO) |
| `producer`, `consumers` | what makes it and what reads it |
| `regenerable`, `regen_cost` | `no` / `yes` / `from-sources`, and what that costs |
| `budget_gb` | its size budget (GB, powers of 1,000) |
| `private` | never to leave the machine |
| `manifest`, `legacy_manifest` | `<data root>\manifests\<name>.json`, else an existing manifest elsewhere (BF1943's `extraction-manifest.json`) |
| `compat` | what the old path becomes after the move: `junction` (a folder) or `hardlink` (a file) |
| `wait_for` | the rounds the move must wait for |
| `scratch`, `scratch_wait_for` | the set's per-step scratch folders (equal to caches.py `WORK_KINDS` 'scratch'; a quick-tier test checks this) |

The built-in registry has 22 sets: 8 sources, 4 extracted, 3 work, 1 staging, 3 installs, 2 private and 1 archive.
The machine's `<data root>\registry.json` can add sets or replace them by name.

## 4. How every tool finds data

`data_path(kind, name)` returns the set's home when it exists. Otherwise it returns the first legacy path that exists,
and failing both, the home (missing). It never hard-codes a sibling repository.

| Where | The resolver |
|---|---|
| suite Rust | `bc2_gamefs::data::registry::{data_root, data_path, open}`; `bfbc2 data where <kind> <name>` |
| suite Python | `bfbc2core.datareg.{data_root, data_path, locate, registry}` (`os`, `sys` and `json` only) |
| OPFOR | `opforcore.paths.work(owner)` asks the suite's registry: it returns the registered set's home once that set is at home. A set's old path that is this checkout's `work\<name>` gives that set's home. If `work\` itself has moved, the result is inside it. Otherwise `work\<name>` as before. A worktree's `work\` stays its own. |
| bfo | `opfor-cli` `datapath.rs`: `BFBC2_DATA`, else `<projects>\_data`. The BFBC1 ISO's home there, else today's `project-opfor-bfbc` folder, when `--iso` is not given. |
| xenolith | after the three-repo migration, the bfo crate's resolver moves into xenolith's shared crates |

Before the move, every caller still gets today's path. After the move, a compat junction or hard link at the old path
keeps unconverted callers working until they ask the resolver. So nothing breaks at either point. Python and Rust are
checked against each other: `core/tests/test_datareg.py` runs `bfbc2 data where` for every built-in set on a stand-in
tree and compares the paths.

## 5. Junctions, hard links or copies

| | Junction | Hard link | Copy |
|---|---|---|---|
| Works on | folders, same machine | files, same volume | anything |
| Needs privilege | no | no | no |
| Extra disk | 0 | 0 | 100 % |
| A writer through it | changes the original | in place: changes both; atomic replace (`bc2_gamefs::atomic`, the ledger) breaks the link, so the copy gets its own file | its own |
| A recursive delete | dangerous if it follows the link (`s$lv`) | safe: deleting a name never deletes the other | safe |
| Visible as a link | yes (`dir /AL`, doctor) | only by file identity (the doctor compares them) | no |

The choices:
- **Read-only data** (sources, extracted, staging read by installers) reaches round worktrees through **junctions**,
  and those data sets are never written in place.
- **Game copies** share a base through **hard links**. Every suite writer replaces files atomically, so an install
  into one copy breaks the link for that file only, which gives copy-on-write semantics for free. A recursive delete
  of a copy can never reach the base. With one C: drive, the same-volume limit costs nothing. Junctions to game
  folders are the one thing never made. The doctor flags any it finds outside a set's registered compat path.
- **Copies** only for the few retail files a candidate copy has changed (the base must equal retail).
- **Symbolic links** need Developer Mode or admin, so they are never used.

Hard links have one risk: a writer that writes in place, not by replace. Through a hard-linked file, such a writer
changes the base. The base's read-only attribute cannot guard against it, because a replace over a read-only file
fails and would break the installers. Three measures cover it instead:
- every suite writer already replaces;
- bfo's `setup-engine` and any `fs::copy` onto an existing file must switch to replace before bfo's engine is linked
  (the plan's Base step waits for bfo-fix3);
- the doctor hashes the base against its manifest, so a write-through is found, and the base can be made again from
  retail in minutes.

**One root against per-project data folders.** Keeping data in each project means:
- every cross-project consumer needs a sibling path: the suite's tools read bfo's engine\, three projects read the BF1943
  extraction, bfo and xenolith read the ISO;
- every project keeps its own copies (the 64 GB);
- every repository delete is a data delete.

One root gives one place for budgets, backups, manifests and privacy. Its cost is one more folder to know about, which
the resolver hides. Per-project folders survive only as `work\<project>` inside the root.

## 6. Round worktrees

A round gets data safely in three ways:
- **read-only junctions** into `sources`, `extracted` and `staging` (or none at all: the resolver finds the data root
  from the worktree);
- **a game copy made of hard links** to the base, so its installs are its own and cost only what changed, never a
  junction into a writable `game\`;
- **its own `work\`** (OPFOR's `paths.work` keeps a worktree's `work\` its own).

The guarded clean-up is `fsx::remove_tree`. It refuses a tree that holds any link. `bfbc2 data apply` removes the
links inside a tree first, journaling each target, and `remove_link` removes only the link itself. The `s$lv` case is
a test: `a_delete_removes_links_first_and_never_reaches_the_game`.

## 7. Budgets and pruning

- Per-set budgets are in the registry. The doctor reports a set over its budget. The fix it gives is "prune" for a
  regenerable set and "raise the budget" for an irreplaceable one.
- The suite's existing cache budget (caches.py, `BFBC2_CACHE_TOTAL_GB`, default 20 GiB, one overall cap, least
  recently used first) stays the one budget for caches. `work\<project>` is budgeted as a whole: 70 GB for OPFOR, 4 GB
  for bfo, and 40 GB for `rust-targets`.
- Stale scratch is any registered scratch folder, or a round's `scratch\`, untouched for a day. The doctor lists it
  and the plan deletes it after the rounds that may compare against it.
- Build folders with no checkout or round of their name are orphans. This extends caches.py's `--prune-targets`,
  which looks only beside the suite and so treats every `_rounds` build folder as an orphan.
- **What the oracles keep:** the WW2 oracle (7,945 files) and the install oracle (21,149) are digests in OPFOR's
  `src\tools\tests\data`, not data in the root. Their inputs (`extracted/bf1943` with its manifest, `staging/ww2`) are
  registered, so a move is verified against the manifest before any rebuild reads it. `work\ww2` stays in place
  (`"move": false`) until OPFOR resolves staging through the registry. Its rebuild clears its staging folders, and a
  folder that is itself a junction cannot be cleared that way.

## 8. Privacy

The doctor's privacy section (`check_privacy`) checks four things:
- every private path (the private roots and the private sets) and whether its repository has a remote (the
  bfbc2-decomp repository must never get one);
- every public repository (a project with a remote): links from it into private data;
- every file a public repository tracks: decompiler output, by the markers in `doctor::DECOMP_MARKERS` (kept split in
  two so the suite's own source does not match);
- reports are anonymised: the profile folder shows as `%USERPROFILE%`, and no host or user name is printed.

Nothing in the private tier is ever registered with a `compat` link into a public checkout.

## 9. The tools

```text
bfbc2 data where <kind> <name>     the resolver
bfbc2 data doctor [--full] [--json] [--no-scan] [--sample N] [--large-gb G]
bfbc2 data plan [--out plan.json] [--json]
bfbc2 data apply <plan.json> [--yes] [--done ROUND]... [--live PATH]... [--steps N] [--full]
```

- **doctor** (read-only) reports:
  - each set: where it is, its size against its budget, its manifest check (sizes always, a hashed sample, or every
    hash with `--full`) and what uses it;
  - game copies compared with the project's copy and with retail (same path and size, head and tail, or every byte
    with `--full`; hard links counted once);
  - stale scratch;
  - every junction, and the dangerous ones;
  - privacy;
  - orphaned worktrees, round folders and build folders;
  - unregistered folders over 1 GB.

  Every problem comes with a plain fix. Exit 1 when there are problems.
- **plan** writes `bfbc2-data-plan/1` and executes nothing. Its steps, in order:
  1. make the root and its categories;
  2. write manifests for sources and extractions (BF1943's copied in);
  3. delete stale scratch and orphan build folders, and remove dangerous links (the link, not the target), so nothing
     is moved only to be deleted;
  4. move each set home, innermost first, then verify it and leave a compat link;
  5. make the base, then hard-link each copy's unchanged files to it.

  Each step carries its size, why it is there, the consumers to update and the rounds it waits for.
- **apply** does nothing without `--yes`; it only shows the steps left. With `--yes`:
  - The journal is `<plan>.journal.jsonl`: `begin` is written before a step acts and `done` after, as the install
    ledger records intent.
  - Each step is guarded. Its rounds must be confirmed finished with `--done`. No running process may have its
    executable inside the step's paths, and no lock file younger than six hours may be there. Nothing inside a round
    folder written in the last hour, and nothing under `--live`, is touched. Nothing is overwritten, and a move never
    crosses volumes.
  - A delete removes the links inside its tree first.
  - A move counts files and bytes before and after, and a verify step checks the manifest.
  - It is resumable. An interrupted move whose source is gone is done; one whose destination is missing runs again;
    one with both is refused for a person to look at.

Tests (on temp trees with real junctions, `rust/bc2-gamefs/src/data/apply_tests.rs` and the modules' own):
- a whole plan that stops at an unconfirmed round and resumes;
- interrupted moves on either side of the rename;
- both sides present;
- live paths and fresh locks refused;
- a delete through a junction into a game copy;
- the doctor finding a dangerous link and a duplicate copy.

## 10. The migration, in order

Each step waits for the rounds named in brackets. The sizes come from the doctor run of 2026-11-27 (the DA0 report has
the outputs).

1. Make the root, the categories and the manifests (no waits). Hash-record navsample, onslaught, the Napisal backup,
   the ISO, BFBC1's and the console extractions; copy BF1943's manifest in. This reads about 45 GB; nothing moves.
2. Move `extracted/bf1943` home, leaving a junction at `operation-rising-sun\work\extracted` [DP1]. Then
   `operation-rising-sun` can be retired for good.
3. Move the ISO to `sources\bfbc1`, leaving a hard link at the old name (no waits; bfo's new default finds either).
4. Move OPFOR's sources (navsample, onslaught, the Napisal backup) and the console extractions (`xbox`, `xbox_dlc`)
   home, each leaving a junction in `work\` [OR13 for onslaught, the backup and the console extractions].
5. Delete OPFOR's stale stage scratch, 26.9 GB [OR13, OR15].
6. Delete the orphaned build folders and stale round scratch [SC1, taken here as the clean-up round; KB0 first keeps
   their REPORT.md files].
7. Remove the dangerous links (`_rounds\or13\s$lv`'s 91 junctions) [OR13, whose script made them].
8. Move OPFOR's `work\` to `work\opfor-bfbc2`, leaving a junction [OR13, OR15]. (OPFOR retired 2026-12-11: the
   junction is gone, `opfor-work` is no longer a set, and its `ww2` outputs are the set `bf1943-python-reference`;
   round REPO-05.)
9. Move bfo's `work\` and `extracted/bfbc1` [bfo-fix3].
10. Make `installs\bfbc2-base` from the copy most like retail, which is bfo's 2012 engine: hard links, no extra bytes
    [bfo-fix3, OR15].
11. Hard-link the unchanged files of the air-raid round's copy (about 11 GB) and of OPFOR's `game\` [OR15, the
    air-raid round's own decision while it is parked].
12. Later: `staging/ww2` moves once OPFOR resolves staging through the registry [OR15]. bfo consumes staging instead of
    copying 1.1 GB from OPFOR's `game\` [bfo-fix3]. The archive moves in [DP1].

## 11. Risks

- **Write-through on hard links.** A tool that writes a linked file in place changes the base. This is mitigated by
  replace-only writers, the base manifest check and the base's cheap rebuild. bfo's writers are to be checked before
  step 10.
- **Junction-unaware deletes.** Python before 3.8, and some tools, follow junctions. The compat junctions live only at
  registered old paths in main checkouts, where the doctor knows them. Every other junction to a game copy is flagged.
- **A cleared staging folder through a junction.** The WW2 rebuild clears `work\ww2\install*`. So `staging/ww2` does
  not move until OPFOR resolves it, and `opfor-work` moves as a whole: the junction is at `work\` itself, which nothing
  clears.
- **Live rounds.** A move under a round that writes during the move fails on Windows (open files). The journal
  records that, and the step runs again.
- **Settings files.** OR15's `Settings::save` writes only the keys it knows, so it would drop a `data_root` key. DP1 or
  OR15 must keep unknown keys, or add `data_root` to `Settings`.
- **DP1 overlap.** `datareg.data_root` duplicates DP1's coming `paths.data_root` until one calls the other.
