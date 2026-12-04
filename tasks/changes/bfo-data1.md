The suite's tools no longer need Project OPFOR: levels are prepared from battlefield-opfor's modules or a game install
into the data root (round BFO-DATA1).

### Added

- `bfbc2 prepare_level --all` / `--era <bfbc2|vietnam|bfbc1|bf1943|onslaught|stockmp>` prepares every level of a root
  (Dist levels through NavKit's prepare, Package and module levels as the editor does) and writes an index,
  `prepared-levels.json`; one level by name prepares Package / module levels too.
- Data set `prepared-levels` (`<data root>\work\prepared-levels\<source>`, `bfo` or `bfbc2`): the prepared levels of
  the registered battlefield-opfor install and of a game install (the game folder is never written).
- `bc2_scene::levelprep`: the Package-level prepare, shared by the editor and `prepare_level`.

### Changed

- The root is never discovered as `project-opfor-bfbc2` any more: battlefield-opfor (`BFO_ROOT`, beside or above the
  suite) or a folder named with `--opfor` / `OPFOR_ROOT`. A retail BFBC2 folder is accepted as a root.
- The editor, NavKit's prepare, bc2-navbuild, bc2-render and bc2-causeway read prepared levels from the data root for
  battlefield-opfor and game installs; a legacy root keeps its `work\`.
- `game:` bundle references resolve in a battlefield-opfor module's `dist\` layer before `engine\Dist\win32`
  (Onslaught's levels).

### Fixed

- BFBC1 campaign levels' terrains (`Terrains/<T>/Terrain.*`) are prepared and drawn by bc2-render (terrain, water,
  the level partition's terrain name).
