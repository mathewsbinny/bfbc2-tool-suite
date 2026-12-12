---
title: rust
type: readme
audience: developer
status: current
owner: core
last-reviewed: 2026-12-12
---
# rust

This folder is the suite's Cargo workspace: every crate, the programs `bc2tools.exe`, `bfbc2.exe`,
`bfbc2-editor.exe` and `mapexport.exe`, and the workspace's toolchain and style files. How the crates fit together
is explained in [architecture of the suite](../docs/dev/explanation/architecture.md).

## Usage

```powershell
cargo build --release -p bc2-cli
cargo build --release -p bc2-editor
cargo build --release -p bc2-levelwrite --bin mapexport
```

Run these in `rust/`. The programs land in `target/release/`.

## Layout

| Path | What |
|---|---|
| `Cargo.toml` | the workspace: members, exact dependency versions, lints, profiles |
| `Cargo.lock` | the lock file; CI builds with `--locked` |
| `rust-toolchain.toml` | the pinned toolchain (Rust 1.100.0 with rustfmt and clippy) |
| `rustfmt.toml`, `clippy.toml` | the house style |
| `app_icon.rs` | the build-script helper that embeds the application icon |
| `BENCHMARKS.md`, `BENCHMARKS_ARCHIVE_1.md` | records: measurements and proofs, cited by line; append only |

## The crates

| Crate | What it is |
|---|---|
| `bc2-cli` | `bc2tools`: every command-line tool as a subcommand; also the `bfbc2` forwarding shim |
| `bc2-convert` | the converters: console textures, meshes, Havok, audio and pictures to PC; the BF1943 ports |
| `bc2-devtools` | the suite's development tools: `bc2tools tasks`, `bc2tools spec`, `bc2tools test` |
| `bc2-editor` | the map editor application (`bfbc2-editor`) |
| `bc2-formats` | the game's file formats (DBX, FBRB bundles and more) |
| `bc2-gamefs` | the game layer: game copies written safely, the bundle cache, the caches' budget, the mesh index, the data root |
| `bc2-harness` | the map and bot test harness and the crash reader |
| `bc2-install` | the map export's install on the install ledger |
| `bc2-levelwrite` | the map project, its edits on a level, and the export (`mapexport`) |
| `bc2-menu` | the menu tools' library: the APT model, grafting, menu art |
| `bc2-navbuild` | the NavKit path-data generator for DICE AI (`.hpd`) |
| `bc2-pyrt` | the text formats the tools' recorded outputs use (exception texts, `repr`, `ntpath`) |
| `bc2-render` | the editor's game-accurate view with DICE's compiled shaders |
| `bc2-scene` | a level as the tools see it: entities, collision, terrain, water |
| `bc2-shader` | the Xbox 360 (Xenos) shader translator (re-exports xenolith's) |
| `bc2-stockmp` | the stock multiplayer AI layer: level model, authoring, offline checks |
| `bc2-terragen` | a new terrain from a seed |
| `bc2-tools` | the bundle and DBX command lines as a library |
| `bc2-xma` | an XMA2 decoder (re-exports xenolith's); LGPL-2.1-or-later, see [its README](bc2-xma/README.md) |
| `k-navbuild` | a navmesh builder that writes `.hpd` path data |
| `bc2-causeway` | the causeway level adapter; its own workspace, outside `members`, see [its README](bc2-causeway/README.md) |

## Tests

```powershell
cargo test --locked --workspace
```

The whole-level tests are marked `#[ignore = "game tier: ..."]` and run with `bc2tools test game` on a machine
with a game copy. `bc2-causeway` is tested on its own: `cargo test --locked` in `rust/bc2-causeway`.

## See also

- [Architecture of the suite](../docs/dev/explanation/architecture.md)
- [Build and test](../docs/dev/tutorials/build-and-test.md)
- [`spec/README.md`](../spec/README.md): the rules the crates implement
