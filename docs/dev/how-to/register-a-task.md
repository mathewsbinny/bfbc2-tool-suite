---
title: Register a task
type: how-to
audience: developer
status: current
owner: tasks
last-reviewed: 2026-12-12
---
# Register a task

Use this page when you add a new piece of work, or start, finish or drop one. You get the task in the task registry
in its canonical form, with the generated trackers updated and checked.

## Before you start

- A built `bc2tools` (see [build and test](../tutorials/build-and-test.md)).
- The task's code. Open tasks use `<GAME>-<AREA>-<NN>` for one game's content or `<AREA>-<NN>` otherwise; take the
  next free number of the prefix. The game and area codes are in [`tasks/README.md`](../../../tasks/README.md),
  section "Naming".
- Run every command from `<suite>`.

## Steps

1. **Find the lane file.** The registry is `tasks/registry/`: `meta.toml` holds the categories and priority groups,
   and each `<lane>.toml` holds that lane's tasks. The lanes are `run`, `merge`, `next`, `bfo`, `later`, `hold`,
   `done` and `dropped`. A lane with no tasks has no file.
2. **Add the task block** to the lane's file. The required keys are `id`, `code`, `title`, `lane`, `repos` and
   `category`:

   ```toml
   [[task]]
   id = "tool-99"
   code = "TOOL-99"
   title = "One line saying what the task delivers"
   lane = "next"
   repos = ["suite"]
   category = "tooling"
   raised = "2026-12-12"
   body = "A short paragraph: the state and the expected result."
   ```

   - `id` is lower case letters, digits and `.+-`, and never changes. `code` is what people use and can be renamed.
   - `repos` takes `suite`, `bfo`, `OPFOR`, `xenolith`, `bf1943`, `private`, `all`, `causeway` or `nemesis`.
   - `category` is one of the `[[category]]` ids in `meta.toml`.
   - Leave out empty keys. Don't write TOML comments: the canonical form drops them, so put words in a field.

   The other keys are listed in [`tasks/README.md`](../../../tasks/README.md), section "A task".
3. **Put the file in canonical form:**

   ```powershell
   bc2tools tasks --fmt
   ```

   It sorts the tasks by id, orders the keys, and moves a task whose `lane` you changed into that lane's file. It
   prints `tasks/registry: canonical form written`.
4. **Regenerate the trackers:**

   ```powershell
   bc2tools tasks
   ```

   It writes `ROADMAP.md`'s generated part and `tasks/board.json`, and bfo's `docs/tasks/TASKS.md` when the bfo
   checkout is found (`--bfo <bfo>`, else `BFBC2_BFO_ROOT`, else beside the suite).
5. **Commit** the registry file and the regenerated files together.

To start a task, set `lane = "run"`, `owner` (the branch) and `started`, then repeat steps 3 to 5. To finish one,
don't edit it by hand: `bc2tools tasks merge <code>` marks it done at the merge (see
[CONTRIBUTING.md](../../../CONTRIBUTING.md)). To drop one, set `lane = "dropped"` with a `reason` or a
`merged_into`.

## Check that it worked

```powershell
bc2tools tasks --check
bc2tools tasks show TOOL-99
```

`--check` exits 0. `show` prints the task with its scope, decisions and links.

## If something goes wrong

| Symptom | Cause | Fix |
|---|---|---|
| a file is not in canonical form | a hand edit, or a task in another lane's file | `bc2tools tasks --fmt` |
| an unknown key, lane, repository or category | a typo, or a category not in `meta.toml` | fix the value |
| a duplicate id, code or alias | the code is taken | take the next free number |
| a `depends`, `parent` or `merged_into` names no task | a typo, or the target is not registered | fix the id or register the target |
| a dropped task with neither `reason` nor `merged_into` | a missing field | add one |
| a generated file is stale | the trackers were not regenerated | `bc2tools tasks` |
| a merge conflict in `ROADMAP.md` or `tasks/board.json` | two branches regenerated them | take either side, run `bc2tools tasks --fmt` and `bc2tools tasks` on the merged registry |

## See also

- [`tasks/README.md`](../../../tasks/README.md): every key, command and check of the registry.
- [Add a CHANGELOG fragment](add-a-changelog-fragment.md): the user-visible changes of a task.
