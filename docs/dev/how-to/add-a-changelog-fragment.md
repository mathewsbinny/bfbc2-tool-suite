---
title: Add a CHANGELOG fragment
type: how-to
audience: developer
status: current
owner: tasks
last-reviewed: 2026-12-12
---
# Add a CHANGELOG fragment

Use this page when your branch changes something a user of the suite notices. You write the entries once, in a
fragment file, and the merge moves them into `CHANGELOG.md`.

## Before you start

- The task is registered in `tasks/registry/` and you know its `id` (see [register a task](register-a-task.md)).
  The fragment is named by the `id`, not the code.
- Decide whether a user notices the change. Measurements belong in `rust/BENCHMARKS.md`, and how the work was done
  belongs in the commit messages. A task with nothing a user notices has no fragment.

## Steps

1. Create `tasks/changes/<id>.md`, for example `tasks/changes/tool-99.md`.
2. Write an optional lead paragraph, then one list per kind of change, in this order: `### Added`, `### Changed`,
   `### Fixed`, `### Removed`. Leave out the kinds you don't need.

   ```markdown
   <One or two sentences on what the task changes for a user.>

   ### Added
   - `bc2tools <command> <option>`: <what it does, in the user's words>.

   ### Fixed
   - `bc2tools <command>` <the behaviour that is now right>.
   ```

3. Use `### Removed` only for a real removal: a command line, a subcommand or option, a Rust public API, or a file
   format or folder a tool reads or writes. A `### Removed` list releases a new minor version at the merge.
4. Don't edit `CHANGELOG.md` or `VERSION` on your branch.
5. Commit the fragment with your change.

At the merge, `bc2tools tasks merge <code>` appends the fragment's text under **Unreleased** in `CHANGELOG.md`,
deletes the fragment, and sets the task's version to `unreleased`. If the fragment has a `### Removed` heading, it
also releases the next minor version at once. The release rules are in
[CONTRIBUTING.md](../../../CONTRIBUTING.md#releases-and-versions).

## Check that it worked

```powershell
bc2tools tasks --check
```

It fails on a fragment whose name is no task's id, and on a fragment left behind by a task that is already done.
Run it from `<suite>`.

## If something goes wrong

| Symptom | Cause | Fix |
|---|---|---|
| `tasks/changes/<file>: no task has the id ...` | the file is named by the code, or the task is not registered | rename it to the task's `id`, or register the task |
| `task ... is done but its fragment was not merged` | the task was set to `done` by hand | run `bc2tools tasks merge <code>` instead of editing the lane |
| the merge prints `no tasks/changes/<id>.md, so no CHANGELOG entry` | there is no fragment | expected when a user notices nothing; otherwise add the fragment before the merge |

## See also

- [`tasks/README.md`](../../../tasks/README.md): the registry and its commands.
- [CONTRIBUTING.md](../../../CONTRIBUTING.md): branches, merging and versions.
