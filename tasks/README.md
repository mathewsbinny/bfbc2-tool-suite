# The task registry

The registry, `tasks/registry/`, is the one source of truth for every task of the project: the suite's rounds, battlefield-opfor's,
xenolith's, Project OPFOR BFBC2's and the retired BF1943 projects', done or not (round TK0, 2026-11-28, seeded from round
TR1's whole-history list and the user's 46 review decisions). The trackers people read are generated from it by
`bc2tools tasks` (round TOOLS-RS1's port of the retired `tasks/build.py`: the same outputs, byte for byte):

| Generated | What |
|---|---|
| `ROADMAP.md`, between its GENERATED markers | the priority order, in progress, ready to merge, the queues, on hold, Done (one line per round: date, version, evidence), dropped and merged |
| `tasks/board.json` | the task board's data (the board page's generator reads it) |
| battlefield-opfor's `docs/tasks/TASKS.md` | every task of every repository by lane, written into the battlefield-opfor checkout (`--bfo <path>`, `BFBC2_BFO_ROOT`, else the one beside the suite) |

The registry is one file per lane (round REGISTRY-SPLIT, 2026-12-11, because the single `tasks/registry.toml` passed
the 1 MB limit of a pushed file): `tasks/registry/meta.toml` holds `[meta]`, the categories and the priority groups,
and `tasks/registry/<lane>.toml` (`run`, `merge`, `next`, `bfo`, `later`, `hold`, `done`, `dropped`) that lane's tasks,
sorted by id. A lane without tasks has no file. `bc2tools tasks` reads every file; `--fmt`, `merge` and `cut` write
each task into its lane's file, so moving a task to another lane moves its block to that lane's file (after a hand
edit of a `lane`, run `--fmt`). `--check` fails while a file is out of its canonical form, a file holds no lane's
tasks, the retired `tasks/registry.toml` is back, or a file reaches 1,000,000 bytes.

The other repositories cite a task by its code (`PX1`, `XM9-XM11`) and never keep a status of their own: a status is
the registry's `lane`.

## Commands

```
bc2tools tasks                     write the generated files
bc2tools tasks --check             the registry valid, the files current (CI; the quick tier's tasks-registry entry)
bc2tools tasks --fmt               the registry in its canonical form again, after a hand edit (each task into its
                                   lane's file)
bc2tools tasks show <code>         one task with its scope, decisions and links (a code, alias or old code)
bc2tools tasks merge <code>        at a round's merge: done, its CHANGELOG fragment, its version (CONTRIBUTING.md)
bc2tools tasks cut [--version V]   CHANGELOG's Unreleased released as a version (CONTRIBUTING.md)
bc2tools tasks next [--top N]      the launchable rounds in priority order (default 5), with est_h and why
bc2tools tasks stale [--minutes M] running rounds quiet for more than M minutes (default 45), orphaned slots and acquires
bc2tools tasks budget              est_h against actual_h per round and per priority group, with totals
bc2tools tasks merge <code> --actual-h X --tokens N   the merge also records the hours and tokens
```

Every command takes `--bfo <path>` (battlefield-opfor's checkout; default `BFBC2_BFO_ROOT`, else the one beside the
suite), `--date YYYY-MM-DD` (merge, cut) and `--suite <path>` (default: the checkout holding the current folder). The
code is `rust/bc2-devtools/src/tasks/`; its unit tests run on a synthetic registry (`cargo test -p bc2-devtools`).

## The agent harness (round HARN1)

Optional task fields: `needs_slot` (bool: it builds, so it needs a build slot), `est_h` (defaults to `score.h`),
`actual_h` and `tokens` (recorded at the merge), `worktrees` (paths) and `agent_state` (`queued`, `running`, `blocked`,
`done`). `--check` validates them.

- `next` lists open rounds of lane `next` (or `run` with `agent_state = "queued"`) in the `[[priority]]` order, then the
  lanes, that are not running or blocked, whose `depends` are all done and, if `needs_slot`, while a build slot is free.
  Slot state is read from `_rounds\.slots\slot1` / `slot2` (the files `buildslot.ps1` keeps; older than 90 minutes is
  free), found from the nearest parent holding `buildslot.ps1` or `BFBC2_ROUNDS_ROOT`. Free RAM is not checked.
- `stale` lists rounds with `agent_state = "running"` whose `worktrees` have had no commit, no modified or untracked
  file and no new worktree for more than M minutes (git log, file mtimes). It also reports, and never changes, slot
  files whose round is not running or is quiet, and `buildslot.ps1 acquire` processes waiting for such a round.
- `budget` prints per-round and per-group est_h and actual_h with an actual/est ratio and the tokens.

`--check` fails when a suite file is stale. A battlefield-opfor `TASKS.md` behind the registry is a note there, not a
failure: the suite's tests do not fail on another repository's state. `--strict-bfo` makes it fail, for the merges
that commit both repositories.

## A task

One `[[task]]` table per task, sorted by `id`, with the keys in this order. Empty keys are left out. There are no
comments, because the canonical form drops them: put the words in a field.

| Key | What |
|---|---|
| `id` | stable and never changed or reused: lower case letters, digits and `.+-`. It is the code as it was first written (`kb2-kb4`, `e3b-ed`) |
| `code` | the round code people use. It can be renamed (the old code goes in `renamed_from` or `aliases`) |
| `title` | one line |
| `lane` | `run` (in progress), `merge` (ready to merge), `next`, `bfo` (queued for battlefield-opfor's phase), `later`, `hold`, `done`, `dropped` |
| `repos` | `suite`, `bfo`, `OPFOR`, `xenolith`, `bf1943`, `private`, `all`, `causeway` (the causeway repository, since 2026-12-03) |
| `category` | one of the `[[category]]` ids at the top of the file |
| `tags` | free words, used for filtering |
| `raised`, `started`, `done` | dates, `YYYY-MM-DD`. A done task has `done` |
| `owner` | the round's branch / worktree, while it runs |
| `parent` | the family or round this task belongs to (`BOTS-KITS` in `STOCKMP-NEXT`'s family) |
| `depends` | ids of the tasks it waits for. The generated pages list the open ones as "After" |
| `merged_into` | for a dropped task merged into others: their ids |
| `aliases`, `renamed_from` | other codes that find this task (`show`). `aliases` are unique; `renamed_from` may repeat another task's code (a reused code) |
| `version` | the suite version that released it: set by `merge` / `cut`, `unreleased` until the version is cut |
| `benchmarks` | the round's `rust/BENCHMARKS.md` (or `BENCHMARKS_ARCHIVE_1.md`) sections, by their heading's name: the registry is the index of which round has which section |
| `kb` | battlefield-opfor knowledge-base pages (`docs/...`) |
| `spec`, `links` | spec rule ids, other references |
| `score` | `{ d, t, h }`: difficulty 1-5, size 1-5 and calibrated agent-hours (the coordinator's scoring of open tasks, 2026-11-28; the board shows them) |
| `needs_slot`, `est_h`, `actual_h`, `tokens`, `worktrees`, `agent_state` | scheduling (HARN1, below) |
| `reason` | why a task was dropped or held |
| `body` | a short paragraph: state and result |
| `scope` | the full scope, where it is longer than a body (the old ROADMAP queue cells) |
| `source` | where TR1 / TK0 found it |
| `decisions` | `{ date, by, source, choice, note }` per ruling: who decided, when and where |

`[[priority]]` tables (`rank`, `title`, `ruled`, `by`, `source`, `tasks`, `lanes`) are the user's priority order: the
generated pages list each group's open tasks in that order, and the queues follow it. Change a group only when the user
changes the order.

The check fails on:

- a registry file not in canonical form (a task in another lane's file, a stray file), or an unknown key;
- a registry file of 1,000,000 bytes or more (the push limit);
- a duplicate id, code or alias;
- an unknown lane, repository or category;
- a `depends`, `parent`, `merged_into` or priority entry naming no task;
- a dropped task with neither a reason nor a `merged_into`;
- a done task without a date, or a version on a task that is not done;
- a BENCHMARKS section or CHANGELOG version that does not exist;
- a `kb` page missing in the battlefield-opfor checkout;
- a CHANGELOG fragment left behind by a task that is already done;
- a stale generated file.

## How a round uses it

1. **Starting:** set its task to `run`, with `owner` and `started` (a new task: add its block, then `--fmt`). Run
   `bc2tools tasks` and commit the registry with the regenerated files.
2. **User-visible changes:** write them in `tasks/changes/<id>.md`, Keep a Changelog style: an optional lead
   paragraph, then `### Added` / `### Changed` / `### Fixed` / `### Removed` lists. Do not edit `CHANGELOG.md` or
   `VERSION` on the branch: the version is assigned at the merge (`CONTRIBUTING.md`).
3. **Evidence:** append the round's section at the end of `rust/BENCHMARKS.md` and name it in the task's
   `benchmarks`.
4. **Ready:** lane `merge`. **At the merge:** `bc2tools tasks merge <code>` (`CONTRIBUTING.md`).

## Merge conflicts

The registry is one block per task, sorted by id in its lane's file, so two rounds that change their own tasks, or add tasks with
different ids, merge cleanly. A conflict inside one block is a real disagreement: settle it by hand. The generated
files (the ROADMAP's generated part, `board.json`, battlefield-opfor's `TASKS.md`) are never merged by hand. On a
conflict, take either side, run `bc2tools tasks --fmt` and `bc2tools tasks` on the merged registry and commit the result. `--check` proves
it is right. CHANGELOG fragments are one file per task and never conflict.

## Naming

Open tasks (lanes `next`, `later`, `hold`, `bfo`) use one code scheme (round TASKS-TIDY1, 2026-12-04):

- `<GAME>-<AREA>-<NN>` for work on one game's content, `<AREA>-<NN>` for work that serves several games or none.
- **GAME:** `BC2` (BFBC2), `NAM` (Vietnam), `BC1` (BFBC1), `BF43` (BF1943; Vanilla or BF1943+ is a tag, `bf1943-vanilla` /
  `bf1943-plus`, never part of the code), `ONS` (Onslaught).
- **AREA:** `SHD` shaders and rendering of ported content, `PORT` content conversion, `FIX` crashes and bugs, `MENU`
  menus, UI, front end and prompts, `BOT` bot behaviour (nemesis), `NAV` navmesh (causeway), `HOST` the DLL and engine
  patches, `SETUP` installer and fresh install, `LIVE` in-game checks, `TOOL` suite tools and the offline renderer,
  `EDIT` Sandtable, `SPEC` the specification, `RE` reverse engineering, `REPO` repo hygiene, CI, tests and docs, `USER`
  sessions with the user, `REL` release and licensing.
- `NN` is two digits, sequential per prefix and never reused, even after the task is done or dropped. A range or a
  family (`HUB0-HUB5`) is one code.
- Examples: `BC1-SHD-01` (BFBC1's Dx9 terrain), `BF43-PORT-07` (BF1943's tutorial), `NAV-02` (NavKit's retirement).
- A renamed task keeps its old code in `renamed_from`, so `show <old code>` still finds it; the `id` never changes.
  Done and dropped tasks keep the codes they had: they are history. A new task takes the next free number of its prefix.

## Renamed codes

| Old code | Date | Now | Why |
|---|---|---|---|
| every open task | 2026-12-04 | the Naming scheme above | round TASKS-TIDY1; each task's old code is in its `renamed_from` (rounds in flight that day are renamed at their merge) |
| E3b | 2026-11-19 | `E3b-ED` | reused: `E3b` is the Rust core's DbxEdit round of 2026-11-17 (BENCHMARKS "E3b"); this was the map export's profiles round |
| E3c | 2026-11-19 | `E3c-ED` | reused: `E3c` is the Rust core's NavKit hot-paths round of 2026-11-17; this was the export's announcer voice-over |
| E3d | 2026-11-20 | `E3d-ED` | reused: `E3d` is the Rust core's HLSL-compiles round of 2026-11-17; this was "any map, any era, any mode" (BENCHMARKS "E3d (map export)") |
| KB1-KB4 | 2026-11-28 | `KB1` (done) and `KB2-KB4` | KB1 merged; the family's rest keeps the old code as an alias |
| UI4-UI7 | 2026-11-28 | `UI7` | shrunk to UI7 by the user's decision: UI4 is XBM2, UI5 HUB3-HUB4, UI6 HUB1-HUB2 |

Code comments, BENCHMARKS sections and CHANGELOG entries written before 2026-11-28 keep the old codes: they are
history. `show E3b` finds the Rust core's round; the map export's is `show E3b-ED`.
