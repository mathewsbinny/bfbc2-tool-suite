# Contributing to the BFBC2 Tool Suite

This page is for developers who change the suite (bfbc2-tool-suite). It says how to build and test, which checks a
change must pass before it merges, how branches and merges work, how to write documentation, and how versions are
released.

In the commands below, `<suite>` is your clone of this repository. Commands are for PowerShell and run in
`<suite>/rust` unless a step says otherwise.

## Build and test

`rust/rust-toolchain.toml` pins the toolchain (Rust 1.100.0 with rustfmt and clippy). rustup installs it on the
first `cargo` command.

```powershell
cargo build --locked --workspace
cargo test --locked --workspace
```

The step-by-step version, with the expected output, is the tutorial
[build and test](docs/dev/tutorials/build-and-test.md). The crates are listed in [`rust/README.md`](rust/README.md),
and [architecture of the suite](docs/dev/explanation/architecture.md) explains how they fit together.

`bc2tools test` runs the checks in tiers:

| Tier | Runs | Needs |
|---|---|---|
| `bc2tools test quick` (the default) | cargo fmt, clippy `-D warnings`, the workspace's tests, `bc2tools tasks --check`, `bc2tools spec --check` | the checkout |
| `bc2tools test game` | the quick tier, plus the tests marked `#[ignore = "game tier: ..."]`, the DBX and FBRB corpus tests (release), bfo's own game tier (its `tools/game_tier.ps1`) and xenolith's `frostbite-core` bundle round trip (release) | a game copy: bfo's checkout (`BFO_ROOT`, else beside the suite); for the round trip a xenolith checkout (`XENOLITH_ROOT`, else beside the suite) and the retail BFBC2 install (`BFBC2_RETAIL`, else the data registry's `bfbc2-retail`) |
| `bc2tools test full` | the same as `game` | the same |

`bc2tools test quick --no-game` runs the quick tier's entries that need nothing but the checkout. A bfo or xenolith
test whose data is missing prints `game tier: SKIPPED: <why>` and passes; `bc2tools test game --strict` makes it fail
instead, to prove nothing was skipped. A test ignored for
another reason runs in no tier: `#[ignore = "blocked: <TASK>: ..."]` waits for that task, and
`#[ignore = "tool: ..."]` is a recorder or measurement run by hand.

A change to the editor, `bc2-levelwrite` or `bc2-render` is proven by the game tier: CI's `cargo test` leaves the
ignored whole-level tests out.

## Checks before a merge

`.github/workflows/checks.yml` runs on every push to any branch and on every pull request, on Windows. Every cargo
command except fmt runs with `--locked`, so a stale `Cargo.lock` fails. Run the same commands before you ask for a
merge.

| Check | Command | Job |
|---|---|---|
| Formatting | `cargo fmt --all --check` | `checks` |
| Clippy | `cargo clippy --locked --all-targets -- -D warnings` | `checks` |
| Each tool group alone | `cargo clippy --locked -p bc2-cli --no-default-features --features <group> -- -D warnings`, for every default feature of `bc2-cli` except `xma` | `checks` |
| Tests | `cargo test --locked --workspace` | `checks` |
| Version | `bfbc2.exe --version` from the test build | `checks` |
| Task registry | `bc2tools tasks --check` | `checks` |
| Spec | `bc2tools spec --check` | `checks` |
| MIT-only build | `bc2-cli` built, linted and `bc2-convert` tested with `--no-default-features` (no `xma`) | `mit-only` |
| causeway adapter | `cargo metadata --locked`, fmt, clippy `-D warnings` and `cargo test --locked` in `rust/bc2-causeway` | `bc2-causeway` |
| Documentation | `docs-check --hygiene docs README.md CONTRIBUTING.md rust/README.md tasks/README.md tools/exedb/README.md design/project/README.md design/icons/README.md rust/bc2-causeway/README.md spec/README.md spec/glossary.md spec/coverage.md` (from `<suite>`) | CI (`checks.yml`, job `docs`, docs-check pinned by `DOCS_CHECK_REV`) |

The workflow file is the source of truth: if this table and `checks.yml` disagree, `checks.yml` wins, and this table
needs a fix.

`bc2tools spec --check` skips citations into checkouts CI does not have (`private:`, `bfo:`, `xenolith:`) and warns
about the archived ones. Run it locally with bfo and xenolith beside the suite before you merge a spec change.

## Branches and merging

- **Work on a branch, never on `main`.** Each task (a round) gets its own branch and worktree, named after its task
  code in lower case.
- **The merge train merges.** A branch whose checks pass is set to the registry lane `merge`; the coordinator merges
  ready branches into `main` in batches. A red check is fixed on the branch, not on `main`.
- **Merge `main` into your branch** before you ask for a merge, and run the checks again.
- **A branch never edits `VERSION` or `CHANGELOG.md`.** Its user-visible changes go in a fragment,
  `tasks/changes/<task id>.md` (see [add a CHANGELOG fragment](docs/dev/how-to/add-a-changelog-fragment.md)). Its
  measurements go in a new section at the end of `rust/BENCHMARKS.md`, named in its task's `benchmarks` field.
- **The registry tracks the work.** Set the task's lane, owner and dates in `tasks/registry/<lane>.toml` and run
  `bc2tools tasks` (see [register a task](docs/dev/how-to/register-a-task.md)). The generated files (`ROADMAP.md`'s
  generated part, `tasks/board.json`) are never merged by hand: on a conflict, run `bc2tools tasks --fmt` and
  `bc2tools tasks` on the merged registry.
- **At the merge**, before committing it:
  1. `bc2tools tasks merge <code>`: marks the task done, moves its fragment into `CHANGELOG.md` under
     **Unreleased**, and sets the task's version.
  2. `bc2tools tasks --check`.
  3. Commit the registry, `CHANGELOG.md`, `VERSION` and the regenerated files with the merge.
  4. `bc2tools tasks --bfo <bfo>` writes bfo's `docs/tasks/TASKS.md`, committed there with its next change.
- **A spec change** follows [add a spec rule](docs/dev/how-to/add-a-spec-rule.md): `bc2tools spec --emit`, then
  `--check`.
- **A retired tool or folder** follows the checklist in [retired tools](docs/dev/reference/retired-tools.md) and adds
  its row there.
- **Commit messages:** a short summary line, a blank line, then what changed and why. The repository owner is the
  sole author of every commit: add no co-author or tool attribution lines.

Branch protection is not switched on; requiring the checks before a merge is the repository owner's choice.

## Documentation

Docs live under `docs/` and follow one standard: the Diátaxis types (tutorial, how-to, reference, explanation).
Pages for modders go in `docs/user/`, pages for contributors in `docs/dev/`, each split by type. The docs home is
[`docs/README.md`](docs/README.md).

- Every page under `docs/`, and every README of a code folder, starts with YAML front matter: `title`, `type`,
  `audience`, `status`, `owner` and `last-reviewed`. The root `README.md`, `CHANGELOG.md` and this file have none.
- File names are lower case with hyphens. A how-to starts with a verb; a reference page is a noun.
- A page states what is true now. History belongs in commit messages, not in pages.
- Cite a spec rule by its id and chapter path, for example `XMA-DEC-1` (`spec/formats/audio.md`). The spec is the
  source of truth; a page summarises it.
- Use forward slashes for repository paths, and placeholders (`<suite>`, `<data>`, `<bfo>`) instead of absolute
  paths. Write docs with an editor, never with shell heredocs or `echo`, which mangle backslashes.
- Private decompilation material is cited only as `private:<path>` in a code span, and never linked.
- Never document `--help`. The reference page is the usage text.

Run the docs checker from `<suite>` before every docs change:

```powershell
docs-check --hygiene docs README.md CONTRIBUTING.md rust/README.md tasks/README.md tools/exedb/README.md design/project/README.md design/icons/README.md rust/bc2-causeway/README.md spec/README.md spec/glossary.md spec/coverage.md
```

It checks relative links and anchors, front matter, file names and hygiene (no decompiler auto-names, profile paths
or e-mail addresses). It must report no errors.

The spec (`spec/`) keeps its own format, described in [`spec/README.md`](spec/README.md). Its chapters have no front
matter, because other chapters cite them by line. `rust/BENCHMARKS.md` and `rust/BENCHMARKS_ARCHIVE_1.md` are
records, cited by line: append to them, never rewrite them.

## Releases and versions

### The version scheme

The suite uses [Semantic Versioning](https://semver.org/) and is before 1.0, so a version is `0.MINOR.PATCH`.

- **MINOR** goes up for a batch of features a user can see: a new tool, command, editor workspace or format.
- **PATCH** goes up for fixes only.
- **A merge that removes something bumps MINOR at once.** "Removed" means a command line, a subcommand or option, a
  Rust public API, or a file format or folder a tool reads or writes. bfo checks a minimum suite version
  (`MIN_SUITE_VERSION` in its `crates/opfor-cli/src/suite_cli.rs`), so every breaking change must carry a new minor
  version that bfo can require.
- 1.0 is the full suite release.

The version lives in one file, `VERSION` at the root. `bc2tools` and `bfbc2-editor` read it at compile time
and print it with `--version`.

### At the merge: the version is assigned

`bc2tools tasks merge <code>` appends the task's fragment to **Unreleased** and sets the task's `version` to
`unreleased`. If the fragment has a `### Removed` list, it releases the next minor version at once: it writes
`VERSION`, turns **Unreleased** into `## [X.Y.0] - <date>` with one Added / Changed / Fixed / Removed list each, and
sets that version on every task released in it. If bfo uses what was removed, bfo's next change raises its minimum
suite version.

A task with nothing a user notices has no fragment, and its merge leaves `VERSION` alone. A merge that only adds or
fixes also leaves `VERSION` alone: its entries wait in **Unreleased** for the next release.

### Releasing a version

1. Decide the number: a batch of user-visible features is a minor bump (`0.41.0` to `0.42.0`), fixes only a patch
   (`0.41.0` to `0.41.1`).
2. Release it:

   ```powershell
   bc2tools tasks cut --version X.Y.Z
   ```

   It writes `VERSION`, renames **Unreleased** to `## [X.Y.Z] - YYYY-MM-DD` with one list per kind, and sets the
   version of every task released in it. Without `--version` it takes the next minor version.
3. Check that the lists say what a user notices. Measurements belong in `rust/BENCHMARKS.md`, the story of the work
   in the commit messages.
4. Build `bc2-cli` again (`VERSION` is compiled in), then check `bc2tools --version` and run `bc2tools test quick`.
5. Commit (`Version X.Y.Z`) on a branch, wait for the checks, and merge into `main`.
6. Tag the merge on `main`:

   ```powershell
   git tag -a vX.Y.Z -m "Version X.Y.Z"
   ```

   Pushing the tag, like every push, is the repository owner's call.

Versions before 0.9.0 were assigned afterwards from the history and are not tagged.

### Prebuilt binary

`.github/workflows/native.yml` runs after the checks workflow succeeds on a push to `main` (or by hand, for a commit
whose checks passed). It builds `bfbc2.exe` in release and publishes it with its SHA-256 as a GitHub release tagged
`native-<fingerprint>`, where the fingerprint covers the Rust sources and `VERSION`. A fingerprint is published once,
and only the newest `native-*` release is kept. The binary is built with the default `xma` feature, so it statically
links xenolith's `x360-xma`, the LGPL-2.1-or-later XMA2 decoder. The release ships `LGPL-2.1.txt` and
`THIRD-PARTY-NOTICES.txt` (the decoder's source URL, tag and commit from `rust/Cargo.lock`, the suite's commit, how
to relink; round LGPL-NOTICES) beside `bfbc2.exe`, and its notes say the same. The checks workflow's `mit-only` job
proves the build without the feature (no `x360-xma` and no GPL-family licence in `cargo tree`) on every push.
