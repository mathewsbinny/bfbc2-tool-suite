### Added

- The Level & bundle inspector, a mode of the Asset Viewer (round AV-P18): whether a built or installed level -
  ours or DICE's, of any era, or a map export's plan laid over the game copy as its install would leave it - is wired
  in as the game needs it. It checks the registration (`package.mft`, `bundleManifest`, the server copy, the menus'
  level list, the description and its game mode, the loading pictures, `maps.ini`, the install ledger), every bundle
  the level has and loads and every reference across them, the classes the PC game lacks, the shader databases, the
  path data (and whether it is this map's), the AI flags, the mode layer, the minimap and sound. Each finding says how
  bad it is (crash, broken, warning, info), what, where and how to fix it, and names the crash sites OPFOR's host
  guards. Compare mode sets two levels' wiring side by side. `bfbc2 levelcheck <level> [--json]` prints the same
  report for Setup's validate step and CI (`spec/transforms/levelcheck.md`).
