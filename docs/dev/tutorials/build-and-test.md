---
title: Build and test the suite
type: tutorial
audience: developer
status: current
owner: core
last-reviewed: 2026-12-12
---
# Build and test the suite

In this tutorial you go from a fresh clone to a full build and the same checks CI runs. It takes about 30 to 60
minutes the first time, most of it compiling. At the end you have `bc2tools.exe`, the map editor and
`mapexport.exe`, a passing test run, a clean task registry and spec check, and a clean docs check.

## What you need

- Windows 10 or 11, 64-bit, with several GB of free disk space for the `rust/target/` build folder.
- Git.
- rustup (from rustup.rs). You don't need to install a Rust version yourself: rustup reads
  `rust/rust-toolchain.toml`.
- The Visual Studio Build Tools with the "Desktop development with C++" workload. Rust's `msvc` target uses its
  linker, and the build scripts use the Windows SDK's resource compiler for the application icon.
- The `docs-check` program on your `PATH`, for step 8.
- No game files for the quick checks. Only the game tier (step 7) needs a game copy.

`<suite>` below is the folder you clone into. Run every command in PowerShell.

## 1. Clone the repository

```powershell
git clone https://github.com/<owner>/bfbc2-tool-suite.git <suite>
cd <suite>/rust
```

`<owner>` is the GitHub account that hosts the repository. Every cargo command below runs in `<suite>/rust`, where
the workspace's `Cargo.toml` is.

## 2. Install the pinned toolchain

`rust/rust-toolchain.toml` pins Rust 1.100.0 with the `rustfmt` and `clippy` components. The first `cargo` command
installs it:

```powershell
cargo --version
```

You should see:

```text
info: syncing channel updates for '1.100.0-x86_64-pc-windows-msvc'
...
cargo 1.100.0 (...)
```

## 3. Build the programs

```powershell
cargo build --locked --release -p bc2-cli
cargo build --locked --release -p bc2-editor
cargo build --locked --release -p bc2-levelwrite --bin mapexport
```

`--locked` makes cargo use the committed `Cargo.lock` as it is. The first build also fetches the pinned xenolith
crates from git. The programs are in `target/release/`: `bc2tools.exe` and its forwarding shim `bfbc2.exe`,
`bfbc2-editor.exe` and `mapexport.exe`.

Check the build:

```powershell
.\target\release\bc2tools.exe --version
```

You should see the version from the root `VERSION` file:

```text
bc2tools 0.41.0
```

## 4. Run the tests

```powershell
cargo test --locked --workspace
```

This runs every crate's unit, integration and doc tests. It ends with a summary per test binary:

```text
test result: ok. 214 passed; 0 failed; 12 ignored; 0 measured; 0 filtered out; finished in 4.02s
```

The counts differ from build to build. The ignored tests are the game tier's (`#[ignore = "game tier: ..."]`) and
a few hand-run tools. That is expected without a game copy.

## 5. Run fmt and clippy

```powershell
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
```

Both must print no warnings or diffs. CI fails on any clippy warning.

## 6. Check the task registry and the spec

```powershell
.\target\release\bc2tools.exe tasks --check
.\target\release\bc2tools.exe spec --check
```

The first checks that `tasks/registry/` is valid and that `ROADMAP.md`'s generated part and `tasks/board.json` are
current. The second checks the spec's rule index and every citation. Without the bfo and xenolith checkouts beside
the suite, it skips their citations and says how many.

## 7. Run the tiers with `bc2tools test`

`bc2tools test` runs the steps above as one command, several at a time:

```powershell
.\target\release\bc2tools.exe test quick
```

It prints one line per entry as it finishes, and the last 25 lines of each failure at the end. The exit code is 1
if any entry failed. The quick tier is cargo fmt, clippy, the tests built and run, `tasks --check` and
`spec --check`.

With a game copy (bfo's checkout, found from `BFO_ROOT` or beside the suite), run the game tier as well:

```powershell
.\target\release\bc2tools.exe test game
```

It adds the whole-level, editor, levelwrite and renderer tests, and the DBX and FBRB corpus tests in release. It
also runs bfo's own game tier (`tools/game_tier.ps1` in the game copy) and xenolith's bundle round trip on the retail
BFBC2's `menu` and `mp_005` bundles, in a xenolith checkout beside the suite (`XENOLITH_ROOT` names another). An
entry with no game copy prints a line starting with "skipped" and counts as skipped, not failed. A bfo or xenolith
test with no data prints `game tier: SKIPPED: <why>`; add `--strict` to make that a failure.

## 8. Check the docs

From `<suite>`:

```powershell
cd ..
docs-check --hygiene docs README.md CONTRIBUTING.md rust/README.md tasks/README.md tools/exedb/README.md design/project/README.md design/icons/README.md rust/bc2-causeway/README.md spec/README.md spec/glossary.md spec/coverage.md
```

It must report no errors.

## What you built

You built every program the suite ships, from the same lock file CI uses. You ran the tests, the linters, the task
registry check, the spec check and the docs check. These are the checks a change must pass before it merges.

## Next steps

- [Contributing](../../../CONTRIBUTING.md): the full list of checks, branches, merging and releases.
- [Architecture of the suite](../explanation/architecture.md): what each crate is.
- [Add a spec rule](../how-to/add-a-spec-rule.md) and [register a task](../how-to/register-a-task.md).
