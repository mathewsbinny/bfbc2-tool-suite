The rest of the suite's level tools read battlefield-opfor as it is laid out, and name their root `--root`
(round BFO-DATA4).

### Added

- `bfbc2 navkit where [--root <folder>]` prints the root's folders as one line of JSON (`root`, `game`, `work`):
  where its prepared levels and NavKit's outputs are (battlefield-opfor's and a game install's in the data root).
- NavKit (`navkit prepare / sample / build`, `navvehicle build`, ...) finds every level of a battlefield-opfor root by
  name: the game's Dist and Package levels and the modules' levels (Vietnam, BFBC1, BF1943, Onslaught's Dist layer)
  (`bc2_gamefs::game::bfo_level_dirs`, `level_bundle_dir`).

### Changed

- `--opfor` is now `--root` on navkit, prepare_level, the nav tools (navvehicle, navair, navnaval, navwater,
  navwater_mesh, navboundary, navregress, navparity, navsample_offline, detailed, sample_all, knavbuild), harness,
  stockmp, bf1943import, caches, terrain and causeway; `--opfor` is still taken. `detailed` and `sample_all` take it
  too.
- Those tools, stockmp, bf1943import and the terrain generator's `--donor` read the root's game data
  (`engine\` + `modules\`, a game install, a legacy `game\`) and its work folder (the data root's prepared levels for
  battlefield-opfor and a game install) instead of `<root>\game` / `<root>\work`; harness's level info reads the
  root's bundle registry (battlefield-opfor's `cache\package.mft`, module layers first); `harness` reads
  battlefield-opfor's host log from `user\logs\opfor.log`; dbxcatalogue's cache is `cache\dbx_catalogue.bin` on
  battlefield-opfor; `install mapedit` stages under `<bfo>\work\mapedit` for battlefield-opfor's `engine\`.
- `caches`' project caches (navstudio, harness, navwater, editor, ...) and its `--report` work section are under the
  root's work folder, and its messages name `--root` / `BFO_ROOT` (not `OPFOR_ROOT`).
- NavKit's prepare does not unpack a module level's one bundle twice (as Dist and as Package).
- `mods` no longer looks for `project-opfor-bfbc2` beside the suite and never takes battlefield-opfor's `engine\` as
  its game copy (battlefield-opfor's mods are modules).
