---
title: The data root and its registry
type: explanation
audience: developer
status: current
owner: data
last-reviewed: 2026-12-12
---
# The data root and its registry

This page explains how the suite keeps large data outside its repositories: the data root's categories, the registry
of data sets, the resolver every tool uses, and the `bc2tools data` tools that check and reorganise it. For the
modder's view (where prepared levels go and how to move the folder), read [the data root](../../user/explanation/data-root.md).

## The problem

The suite, bfo and xenolith work on tens of gigabytes: the user's game installs and disc images, extractions from
them, prepared levels, per-step scratch and cargo build folders. Kept inside each repository, that data causes
three problems:

- **Mixed value.** Irreplaceable inputs (a disc image, recorded play sessions) sit in the same folders as caches
  that can be made again in minutes. One recursive delete of a `work` folder, or of a retired repository, destroys
  both.
- **Duplicates.** Each project keeps its own copy of the game and of the levels it prepared.
- **Hard-coded neighbours.** Each consumer needs the path of another repository's folder.

A folder of junctions into a game copy is a further risk: a delete that follows the links empties the game.

## How it works

### The data root

The data root, `<data>` below, is one folder outside every repository. `bc2_gamefs::data::registry::data_root`
finds it in this order:

1. the `BFBC2_DATA` environment variable;
2. `data_root` in the settings file (`%APPDATA%\bfbc2-tool-suite\settings.json`, or the file `BFBC2_SETTINGS` names);
3. `<projects>\_data`.

`<projects>` is the projects folder (`registry::projects_root`). It is the first folder at or above the start that
holds `_data`. Failing that, it is the first that holds a git checkout of `bfbc2-tool-suite`, `battlefield-opfor` or
`xenolith`. `_rounds` and a round's folder inside it never count, so a round's worktree finds the same data root as
the main checkout. The search starts at the binary's folder, then at the working folder. A cargo build folder has no
`.git`, so a binary built there still finds the real projects folder.

```text
<data>\
  registry.json              this machine's sets: added to the built-in registry, replacing entries by name
  manifests\<set>.json       each set's verification manifest (bfbc2-data-manifest/1)
  sources\                   the user's originals
  extracted\                 deterministic extractions
  work\<project>\            regenerable caches and per-step scratch
  staging\<pipeline>\<era>\  install outputs
  installs\                  game copies and their shared base
  private\                   unused: the private tier lives outside the data root
  archive\                   retired repositories
```

### The categories

| Category | Rule |
|---|---|
| `sources` | The user's originals. Read-only, hash-recorded before anything moves, never duplicated, never regenerated. |
| `extracted` | Deterministic extractions from sources. Each has a manifest, so it can be rebuilt and checked byte for byte. |
| `work` | Regenerable caches and per-step scratch, one folder per project, under a budget and cleaned by rule. |
| `staging` | Install outputs per pipeline and era. Installers read staging; nothing copies a game folder to get content. |
| `installs` | Game copies, whose unchanged files are hard links to one shared base (`installs\bfbc2-base`). |
| `private` | EA-derived research: decompilations and decompiler notes. Never public, never in a repository with a remote. |
| `archive` | Retired repositories and finished work, read-only. No pipeline reads them. |

**The private tier lives outside the data root**, in `<projects>\battlefield-decomp-work\`, one folder per game. The
registry names that folder in `private_roots`, so every folder under it counts as private, including future games.
Each game's folder is also a registered set that never moves. Keeping the tier apart means a backup or share of the
data root never carries EA-derived material, and the tier's local git repository never mixes with data that is
copied around.

### The registry

The built-in registry is `rust/bc2-gamefs/data/data_registry.json`, compiled into the binaries. Its format is
`bfbc2-data-registry/1`: JSON with `format`, `categories`, `private_roots`, `scope` (the folder names of the
projects folder the doctor walks) and `sets`. The machine's `<data>\registry.json` has the same format; it adds
sets and replaces built-in ones by name.

Each set has these fields (`registry::Set`):

| Field | Meaning |
|---|---|
| `name`, `kind` | a unique name; one of the seven categories |
| `path` | its home below `<data>\<kind>`, `/`-separated; empty for a set registered in place |
| `legacy` | where it was before the move (`{projects}`, `{drive}`, `{data}` expanded); the resolver's fallback |
| `move` | `false`: registered where it is and never moved by a plan (retail installs, build folders, the private tier) |
| `file` | the set is a single file, not a folder |
| `producer`, `consumers` | what makes it and what reads it |
| `regenerable`, `regen_cost` | `no`, `yes` or `from-sources`, and what regenerating costs |
| `budget_gb` | its size budget in GB (powers of 1,000) |
| `private` | it must never leave the machine |
| `legacy_manifest` | a manifest outside the data root, used until the set has `<data>\manifests\<name>.json` |
| `compat` | what the old path becomes after a move: `junction` (a folder) or `hardlink` (a file) |
| `wait_for` | the tasks a move must wait for |
| `scratch`, `scratch_wait_for` | the set's per-step scratch folders, and the tasks their deletion waits for |

The built-in registry has 21 sets: 8 sources, 4 extracted, 3 work, 1 staging, 2 installs, 2 private and 1 archive.

### The resolver

`Registry::locate` returns a set's home, `<data>\<kind>\<path>`, when it exists. Otherwise it returns the first
legacy path that exists, and failing both, the home (reported as missing). A set registered in place resolves to its
first legacy path that exists, else its first. No caller hard-codes a sibling repository.

| Caller | Resolver |
|---|---|
| the suite | `bc2_gamefs::data::registry::{data_root, data_path, open}`; on the command line, `bc2tools data where <kind> <name>` |
| the suite, root only | `bc2_gamefs::dataroot`: the same order, with `<the folder holding the suite>\_data` as the last step, for tools that need only the root |
| bfo | `crates/opfor-cli/src/datapath.rs` in bfo: `BFBC2_DATA`, else `<projects>\_data`. It does not read the suite's settings file |

After a move, a compat junction or hard link at the old path keeps callers that still use that path working until
they ask the resolver.

### Junctions, hard links and copies

| | Junction | Hard link | Copy |
|---|---|---|---|
| Works on | folders, same machine | files, same volume | anything |
| Needs privilege | no | no | no |
| Extra disk | 0 | 0 | 100 % |
| A writer through it | changes the original | an atomic replace breaks the link, so the copy gets its own file; an in-place write changes both | its own |
| A recursive delete | dangerous if the delete follows the link | safe: deleting a name never deletes the other | safe |

The rules that follow from the table:

- **Read-only data** (sources, extractions, staging) reaches round worktrees through junctions, and those sets are
  never written in place.
- **Game copies share a base through hard links.** Every suite writer replaces files atomically
  (`bc2_gamefs::atomic`, the install ledger), so an install into one copy breaks the link for that file only. A
  recursive delete of a copy cannot reach the base. Junctions to game folders are never made; the doctor flags any it
  finds outside a set's registered compat path.
- **Symbolic links are never used**, because they need Developer Mode or administrator rights.

Nothing in `bc2_gamefs::data::fsx` follows a link. Walks list a junction or symbolic link with its target and never
enter it. `fsx::remove_tree` refuses a tree that holds a link; `fsx::remove_link` removes only the link itself.

### The tools

```text
bc2tools data where <kind> <name>
bc2tools data doctor [--full] [--json] [--no-scan] [--sample <n>] [--large-gb <G>]
bc2tools data plan [--out <plan.json>] [--json] [--no-scan]
bc2tools data apply <plan.json> [--yes] [--done <TASK>]... [--live <path>]... [--steps <n>] [--full]
common options: --data-root <folder>  --projects <folder>
```

Exit codes: 0 fine; 1 problems found (doctor), a step refused or failed (apply), or an error; 2 a usage error.
The command line is `rust/bc2-cli/src/data_cli.rs`; the logic is `rust/bc2-gamefs/src/data/`.

- **`doctor`** is read-only. It reports:
  - each set: where it is (home, legacy, in place or missing), its size against its budget, its manifest check
    (sizes always; a hashed sample, or every hash with `--full`) and what uses it;
  - duplicated content: game copies compared with the project's copy and with the retail install (hard links
    counted once);
  - stale scratch: registered scratch folders and round folders' `scratch\`, untouched for more than a day;
  - every junction and symbolic link, and the dangerous ones;
  - privacy (below);
  - orphaned worktrees, round folders and build folders;
  - unregistered folders over the size limit (`--large-gb`).

  Every problem comes with a plain fix.
- **`plan`** writes a `bfbc2-data-plan/1` file and executes nothing. Its steps, in order:
  1. make the root and its categories;
  2. write manifests for sources and extractions that have none;
  3. delete stale scratch and orphaned build folders, and remove dangerous links (the link, never its target), so
     nothing is moved only to be deleted;
  4. move each set home, innermost first, check it against its manifest, and leave a compat link at the old path;
  5. make the shared base, then hard-link each game copy's unchanged files to it.

  A move is a rename on one volume; a plan never copies a set.
- **`apply`** shows the steps left and does nothing without `--yes`. With `--yes`:
  - It keeps a journal beside the plan, `<plan>.journal.jsonl`: `begin` before a step acts, `done` after.
  - It guards each step. The tasks the step waits for must be named with `--done`. No running process may have its
    executable inside the step's paths. No `*.lock` file younger than six hours may be there. Nothing in a round
    folder written in the last hour, and nothing under a `--live` path, is touched. A move or link never overwrites
    and never crosses volumes.
  - A delete removes the links inside its tree first and journals their targets.
  - A move counts files and bytes before and after; a verify step hashes against the manifest.
  - It resumes. An interrupted move whose source is gone is done; one whose destination is missing runs again; one
    with both present is refused for a person to look at.

### Privacy

The doctor's privacy check (`doctor::check_privacy`) covers:

- every private path (the private roots and the private sets): its repository must have no remote;
- every public repository (a project with a remote): no links from it into private data;
- every text file a public repository tracks: no decompiler output, found by the markers in
  `doctor::DECOMP_MARKERS` (stored split, so the suite's own source does not match them).

Paths in every report are anonymised (`bc2_gamefs::data::anonymise`): the profile folder reads `%USERPROFILE%`, and
the machine's and the user's names are replaced.

### Budgets

- Each set's `budget_gb` is in the registry. The doctor reports a set over its budget, with "prune" as the fix for a
  regenerable set and "raise the budget" for an irreplaceable one.
- The caches have one overall budget, `BFBC2_CACHE_TOTAL_GB` (default 20 GiB), pruned least recently used first
  (`bc2_gamefs::budget`).

## Design choices

- **One root instead of per-project data folders.** One place for budgets, backups, manifests and privacy, and no
  repository delete is ever a data delete. The cost is one more folder to know about, which the resolver hides.
- **Hard links for game copies instead of junctions.** A copy costs only its own changes, and a delete cannot reach
  the base. The cost is that an in-place writer would change the base: every suite writer replaces, and the doctor
  hashes the base against its manifest, so a write-through is found and the base can be rebuilt from retail.
- **Plan, then apply.** A person reviews every move and delete before it runs, and an interrupted run resumes from
  its journal.

## Limits

- Hard links need the copies and the base on one volume, and a move never crosses volumes.
- A move under a process that holds files open fails on Windows. The journal records it, and the step runs again.
- bfo's resolver ignores the suite's settings file. Set `BFBC2_DATA` when the data root is not `<projects>\_data`.

## See also

- [The data root](../../user/explanation/data-root.md): the modder's view.
- [Architecture of the suite](architecture.md): where `bc2-gamefs` sits.
- `rust/bc2-gamefs/src/data/mod.rs`: the module map; `rust/bc2-gamefs/src/data/apply_tests.rs`: the apply tests on
  temporary trees with real junctions.
