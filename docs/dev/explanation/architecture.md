---
title: Architecture of the suite
type: explanation
audience: developer
status: current
owner: core
last-reviewed: 2026-12-12
---
# Architecture of the suite

This page explains how the suite's Rust workspace is built: which crate owns what, which programs come out of it, and
how it relates to the spec, the task registry and the sibling repositories. Read it before you add a crate, a
command or a dependency.

## The problem

The suite reads, checks and writes the data of Battlefield: Bad Company 2 (BFBC2) and of the console games that
battlefield-opfor (bfo) ports. The code has to meet these constraints:

- **Exact output.** A format reader or writer must give the same bytes on every run and every machine, so changes
  can be proven against recorded answers and against DICE's own files.
- **Untrusted input.** Game files, console images and level bundles must never panic a reader.
- **Licences.** The suite is MIT. The Xbox 360 XMA2 sound decoder is a translation of FFmpeg and is
  LGPL-2.1-or-later. A user must be able to build programs without it.
- **Several consumers.** Modders use the map editor and `bc2tools`. bfo runs `bc2tools` from its own setup. The
  format code is shared with xenolith, the console-porting library.
- **One description of the truth.** Format facts live in one place (the spec), and work items live in one place
  (the task registry), so code, docs and trackers do not drift apart.

## How it works

### The workspace

Everything lives in one Cargo workspace, `rust/Cargo.toml`. It pins the toolchain (`rust/rust-toolchain.toml`,
Rust 1.100.0), the edition (2024), the lints and every dependency version. The members are listed bottom-up below; a
crate depends only on crates above it.

| Crate | Owns |
|---|---|
| `bc2-pyrt` | text formatting the tools' recorded outputs rely on (exception texts, `repr`, `ntpath`) |
| `bc2-shader` | the Xbox 360 (Xenos) shader translator; re-exports xenolith's `x360-xenos-shader` |
| `bc2-xma` | an XMA2 decoder; re-exports xenolith's `x360-xma`; LGPL-2.1-or-later |
| `bc2-formats` | the game's file formats (DBX, FBRB bundles and more), on xenolith's `frostbite-core` and `x360-*` readers |
| `bc2-gamefs` | the game layer: finding and safely writing a game copy (atomic writes, the install ledger, process liveness), the bundle cache, the caches' budget, the mesh index, and the data root (`src/data/`) |
| `bc2-tools` | the bundle and DBX command lines as a library, run in process |
| `bc2-scene` | a level as the tools see it: entities, collision, terrain, water |
| `bc2-terragen` | a new terrain from a seed: height fields, material painting, water |
| `bc2-harness` | the map and bot test harness and the crash reader |
| `bc2-stockmp` | the stock multiplayer AI layer: the level model, authoring and offline checks |
| `bc2-render` | the editor's game-accurate view, drawn with DICE's compiled Direct3D 11 shaders (and Direct3D 9Ex for the Dx9 programs) |
| `bc2-convert` | the converters: console textures, meshes, Havok, audio and pictures to PC; the BF1943 ports |
| `bc2-navbuild` | the NavKit path-data generator for DICE AI (`.hpd`) |
| `k-navbuild` | a Rust navmesh builder that writes `.hpd` path data; `bc2tools` and the editor install it as the default builder |
| `bc2-menu` | the menu tools' library: the APT model, grafting, menu art |
| `bc2-install` | the map export's install on the install ledger |
| `bc2-levelwrite` | the map project (the operation log), its edits on a level partition, and the export |
| `bc2-editor` | the map editor application (egui on wgpu, docked panels) |
| `bc2-devtools` | the suite's own development tools: `bc2tools tasks`, `bc2tools spec` and `bc2tools test` |
| `bc2-cli` | `bc2tools`: every command-line tool as a subcommand |

`rust/bc2-causeway` is **not** a workspace member (`exclude` in `rust/Cargo.toml`). It is a workspace of its own,
with its own `Cargo.lock` and its own CI job. It adapts a prepared BFBC2 level into causeway's source scene and bakes
navigation data with causeway. The one-line crate index is [`rust/README.md`](../../../rust/README.md).

```text
xenolith (git tag)                         causeway (git rev)
   |                                            |
bc2-formats  bc2-shader  bc2-xma  bc2-pyrt      |
   |                                            |
bc2-gamefs                                      |
   |                                            |
bc2-tools  bc2-scene  bc2-terragen  bc2-harness  bc2-stockmp  bc2-render
   |           |                                |
bc2-convert  bc2-navbuild  k-navbuild  bc2-menu  bc2-install
   |                                            |
bc2-levelwrite                           bc2-causeway (own workspace)
   |
bc2-editor        bc2-devtools
   |                  |
   +---- bc2-cli -----+
```

The diagram shows the layers, not every edge. Each crate's `Cargo.toml` is the full list.

### The programs

| Program | Crate | Target | What it is |
|---|---|---|---|
| `bc2tools.exe` | `bc2-cli` | `[[bin]] bc2tools`, `src/main.rs` | the command-line program; every tool is a subcommand |
| `bfbc2.exe` | `bc2-cli` | `[[bin]] bfbc2`, `src/bin/bfbc2.rs` | a forwarding shim: it runs `bc2tools.exe` beside it (or the one `BC2TOOLS_EXE` names) with the same arguments, and returns its exit code |
| `bfbc2-editor.exe` | `bc2-editor` | `[[bin]] bfbc2-editor`, `src/main.rs` | the map editor |
| `mapexport.exe` | `bc2-levelwrite` | `src/bin/mapexport.rs` | the map export without the window |
| `bc2-causeway.exe` | `bc2-causeway` | `[[bin]] bc2-causeway` | the causeway adapter; `bc2tools causeway ...` forwards to it |

`bc2tools` and the editor read the version from the root `VERSION` file at compile time (`include_str!`).
`bc2tools --version` prints `bc2tools <version>`.

### Tool groups and the `xma` feature

`bc2-cli`'s Cargo features are its **tool groups**: `menu`, `crash`, `nav`, `caches`, `stockmp`, `graft`, `audio`,
`bf1943`, `meshview`, `cull`, `navkit`, `navtools`, `harness`, `texqa`, `shader`, `readers`, `import`, `mods`,
`terrain` and `levelcheck`. All are on by default. A group pulls in only the optional crates it needs (for example
`shader` brings `bc2-render`, `terrain` brings `bc2-terragen`). Each group must build alone:

```powershell
cargo clippy --locked -p bc2-cli --no-default-features --features <group> -- -D warnings
```

The checks workflow runs that line for every default feature except `xma`, read from `cargo metadata`, so a new
group is checked without a workflow edit.

The `xma` feature is the licence switch. Its chain is:

```text
bc2-cli (xma)  ->  bc2-convert (xma)  ->  x360-frostbite (xma)  ->  x360-xma (xenolith)
```

`x360-xma` is xenolith's port of FFmpeg's XMA2 decoder and is LGPL-2.1-or-later. The workspace takes `bc2-convert`
with `default-features = false`, so only `bc2-cli` turns the decoder on. The default `bc2tools.exe` links it.
`bc2-cli` built with `--no-default-features` and a list of groups is MIT only, and an EA-XMA sound then does not
decode. The editor and `mapexport.exe` do not ask for the feature. The suite's own `rust/bc2-xma` crate re-exports
the same decoder, but no workspace crate depends on it. The decoding rule is `XMA-DEC-1` (`spec/formats/audio.md`).

### Shared rules in the workspace

- **Exact dependency versions** (`=x.y.z`) in `[workspace.dependencies]`. A reader's output must not change under a
  dependency update nobody chose. Every crate takes its dependencies from there.
- **Lints** (`[workspace.lints]`):
  - `unsafe_code` is denied;
  - clippy `pedantic` warns, minus the cast lints a binary reader needs;
  - `unwrap_used`, `expect_used`, `panic` and `indexing_slicing` warn, so input data cannot panic a reader;
  - `iter_over_hash_type` warns, so a hash map's random order never reaches an output.

  CI runs clippy with `-D warnings`, so every warning fails the check.
- **Profiles:** the dev profile builds the workspace's crates at `opt-level = 1` with line tables only, and the
  dependencies at `opt-level = 2`, so the whole-level tests run in reasonable time. Release uses thin LTO and one
  codegen unit.

### Where the truth lives

- **The spec** (`spec/`) is the normative description of the formats, the engine, the data model and the suite's
  transforms. Each rule has an id, a status and evidence that cites the code and the test that implement it.
  `bc2tools spec --check` keeps the rule index (`spec/rules/`) and the citations true. Code and docs cite rules by
  id; they do not restate the rule. The format is in [`spec/README.md`](../../../spec/README.md).
- **The task registry** (`tasks/registry/<lane>.toml`) holds every task of the suite, bfo, xenolith, causeway and
  nemesis. `ROADMAP.md`'s generated part, `tasks/board.json` and bfo's `docs/tasks/TASKS.md` are written from it by
  `bc2tools tasks`. See [`tasks/README.md`](../../../tasks/README.md).
- **The CHANGELOG** is assembled from fragments in `tasks/changes/` at each merge, and `VERSION` is set there.
  See [CONTRIBUTING.md](../../../CONTRIBUTING.md).
- **The data root** is one folder outside every repository for prepared levels, extractions, caches and game
  copies. `bc2-gamefs` resolves it. See [the data root](data-root.md).

### Sibling repositories

| Repository | Relation |
|---|---|
| xenolith | a dependency. `frostbite-core`, `xenolith-ledger` and the `x360-*` crates come from its git repository at a fixed tag (`[workspace.dependencies]`). Spec citations of the form `xenolith:<path>` point into its checkout |
| causeway | a dependency of `rust/bc2-causeway` only, pinned by git revision in that crate's `Cargo.toml` |
| battlefield-opfor | a consumer. Its `opfor-cli` runs a copy of `bc2tools` through a versioned contract and checks a minimum suite version (`crates/opfor-cli/src/suite_cli.rs` in bfo). `bc2tools tasks` writes its `docs/tasks/TASKS.md`. The `game` test tier uses its game copy. Spec citations of the form `bfo:<path>` point into its checkout |

Each sibling is found beside the suite's checkout by default. Environment variables override that:
`BFBC2_BFO_ROOT` and `BFBC2_XENOLITH_ROOT` for the spec and task tools, `BFO_ROOT` for the test runner.

## Design choices

- **One binary with subcommands** instead of one program per tool. There is one build, one version and one place for
  shared options and logging. The cost is a large binary; the tool groups keep each part buildable alone.
- **The LGPL decoder behind a feature** instead of a separate program. Audio conversion runs in process, and a
  user who needs an MIT-only build gets one with a flag. CI's `mit-only` job builds and lints that configuration.
- **Shared format code in xenolith** instead of copies in each repository. The suite and bfo read the same bytes the
  same way, and a format fix lands once. The cost is a tag bump in `rust/Cargo.toml` to pick it up.
- **causeway's adapter in its own workspace.** causeway's dependency tree and its lock stay out of the main
  workspace, so a causeway update cannot change the main build.

## Limits

- The suite builds and is tested on Windows only (`x86_64-pc-windows-msvc`). Several crates call Windows APIs
  through `windows` and `windows-sys`.
- The whole-level, editor, levelwrite and renderer tests need a game copy. They are marked
  `#[ignore = "game tier: ..."]`, so CI does not run them; `bc2tools test game` runs them on a machine with the
  game. See [build and test](../tutorials/build-and-test.md).
- Spec citations into private material (`private:`) and into bfo and xenolith are checked only where those
  checkouts exist, so CI skips them.

## See also

- [`rust/README.md`](../../../rust/README.md): the crate index.
- [Editor architecture](editor-architecture.md): the map editor's design.
- [The data root](data-root.md): how the tools find and keep data.
- [CONTRIBUTING.md](../../../CONTRIBUTING.md): checks, branches, merges and versions.
- `XMA-DEC-1` (`spec/formats/audio.md`): the XMA decoding rule.
