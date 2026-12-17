# BFBC2 Tool Suite

The suite (bfbc2-tool-suite) is a set of modding tools for Battlefield: Bad Company 2 (BFBC2) on the PC. It is for
modders who want to view and edit the game's maps, export a changed map as a new multiplayer level, and read or
repack the game's files. It reads your own BFBC2 install and never changes the game's stock files.

## Features
- **The map editor** (`bfbc2-editor.exe`): opens any map of your game in a 3D view, read only. A map project holds
  your edits: objects, gameplay (flags, spawns, M-COMs, Rush stages), terrain sculpt and paint, and layers, with
  undo.
- **Game-accurate view:** the editor can draw a map with the game's own Direct3D 11 shaders, textures and light.
- **Export:** a map project becomes a new multiplayer level for any game mode its era offers. The export is
  staged and checked first; installing it into the game, and taking it out again, are separate steps.
- **`bc2tools`:** one command-line program for the rest: level preparation, the install of an exported level, a
  setup check (`doctor`), bundle and DBX file tools, a terrain generator, caches and logs.
- **`mapexport.exe`:** the export without the window, for scripts.

## Requirements
- Windows, 64-bit.
- Battlefield: Bad Company 2 for PC, installed. The tools read it; the folder must hold `BFBC2Game.exe`.
- A graphics card with Vulkan or Direct3D 12 for the map editor, and Direct3D 11 for its game-accurate view.
- To build the tools: Rust from rustup (the repository pins version 1.100.0 in `rust\rust-toolchain.toml`, and
  rustup fetches it), the Visual Studio C++ build tools, Git and an internet connection for the first build.

## Quick start
In PowerShell, clone the repository into a folder named `bfbc2-tool-suite` and build the three programs:

```powershell
git clone <repository-url> bfbc2-tool-suite
cd bfbc2-tool-suite\rust
cargo build --release -p bc2-cli
cargo build --release -p bc2-editor
cargo build --release -p bc2-levelwrite --bin mapexport
```

The programs are in `rust\target\release`. Check your setup, then open a map (`<game>` is your BFBC2 folder):

```powershell
.\target\release\bc2tools.exe doctor --game "<game>"
.\target\release\bfbc2-editor.exe mp_005 --root "<game>"
```

[Get started](docs/user/tutorials/getting-started.md) explains each step.

## Documentation
- [The docs home](docs/README.md): every page, for modders and for contributors.
- [Get started](docs/user/tutorials/getting-started.md) and [edit your first map](docs/user/tutorials/edit-your-first-map.md).
- [Export a map](docs/user/how-to/export-a-map.md): from a map project to a level in the game's list.
- [`bc2tools` commands](docs/user/reference/bc2tools-commands.md) and [the map editor](docs/user/reference/map-editor.md).
- [The data root](docs/user/explanation/data-root.md): where prepared levels and caches go.
- [Read the logs](docs/user/how-to/read-logs.md) when something goes wrong.

## Contributing
See [CONTRIBUTING.md](CONTRIBUTING.md).

## Licence
The suite is under the MIT licence ([LICENSE](LICENSE)), with these exceptions:

- `bc2tools.exe` built with its default features statically links an XMA2 decoder under the GNU Lesser General
  Public License 2.1 or later ([LICENSES/LGPL-2.1.txt](LICENSES/LGPL-2.1.txt)): the `x360-xma` crate of the xenolith
  library (a translation of FFmpeg's decoder), through the `xma` Cargo feature of `bc2-cli`. It decodes the Xbox
  360's EA-XMA sounds. Its source is xenolith at tag `v0.3.2`, commit `99d36add1a5d4aa58fd788dc69e8c86620f903a2`
  (`platform/x360-xma`; the URL is in `rust/Cargo.toml`, the commit pinned by `rust/Cargo.lock`), so the decoder can
  be changed and the program relinked with `cargo build`. Each published binary comes with the LGPL's text and a
  `THIRD-PARTY-NOTICES.txt` naming both commits (`native.yml`).
- Building `bc2-cli` with `--no-default-features` gives MIT-only binaries without the decoder. That also turns off
  the tool groups, so name the ones you need with `--features` (every default group of `rust/bc2-cli/Cargo.toml`
  except `xma`). An EA-XMA sound then does not convert. The checks workflow proves that build on every push (`cargo
  tree` lists no `x360-xma` and no crate under a GPL-family licence: `rust/bc2-cli/tests/licence_mit_only.rs`).

The map editor (`bfbc2-editor.exe`) and `mapexport.exe` do not link the decoder.
