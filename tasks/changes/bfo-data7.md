The game tier's tests read battlefield-opfor (or a retail install, or the data root) instead of Project OPFOR's
folders, so they run again in a round's worktree and once OPFOR is gone (round BFO-DATA7).

### Added
- `bc2_gamefs::game::test_root` / `test_game_copy` (the root and game copy a game-tier test reads, found as the tools
  find battlefield-opfor: `BFO_ROOT`, or above the suite), `test_dice_copy` (DICE's data for the corpus tests: the
  retail install, else the game copy), `test_game_view` / `flat_view` (battlefield-opfor's game with its modules as
  one flat game copy of hard links in `%TEMP%`, as the host's router serves it, without the stock-MP bots overlay),
  `retail_install` (`BFBC2_RETAIL`, else the data registry's `sources/bfbc2-retail`) and `cli_exe` (`BFBC2_EXE`,
  else `<suite>\bin\bfbc2.exe`, else the `bfbc2.exe` cargo built beside the running program: a worktree has no
  prebuilt `bin\`).
- `tests/data/canary_projects` in bc2-levelwrite: the canary projects of `aurora_export` and `e3d_matrix`, made on
  battlefield-opfor's game (operations, GUIDs and numbers only; no game content), for `project_versions`.

### Changed
- About 35 game-tier tests (bc2-formats' corpus tests, bc2-levelwrite's export / gameplay / terrain tests, culltool,
  real_levels, bc2-scene's kynapse_rect, bc2-terragen's ring / visual, bc2-cli's leveldiff, bc2-navbuild's
  real_levels_mcom_stages) find their data through those helpers, never OPFOR's `game\` / `work\`. The DBX corpus test
  reads the level bundles in memory instead of OPFOR's 14 GB of unpacked levels; the Kynapse corpus reads the game
  copy's and the Onslaught module's path data (DICE's).
- The editor's game-tier tests open `game_dir` (battlefield-opfor's `engine\`) instead of `<root>\game`; stand-in roots
  link battlefield-opfor's `engine`, `modules` and `cache`.
- The opt-in tests are ordinary game-tier tests that find their data: asset_preview_screenshots, g3's
  card_art_on_the_real_game_copy and real_package_levels, g4's real_counts, g2's prepare on a stand-in root (MP_005),
  game_view_package, project_versions (the committed canaries), aptview's real_bfbc1_xbox_movie (the data root's
  extracted BFBC1; skipped with a message when absent). aptview's real_pc_movie reads DICE's main menu bundle.
- dbxedit_parity compares against DICE's files read from the retail install's bundles; ignored for now: 194 graft
  answers on MP_005SR differ from DbxEditGUI's (a task to open).
- nav_parity checks DICE's data only (NavKit parity retired) and is re-recorded on battlefield-opfor: ONS_MP_002 has
  95 soldier spawns, DICE's Xbox count (the old 271 were Napisal's PC level). gr2's `ai_workspace_on_ons_mp_004`
  (NavKit's build against DICE's) is retired.
- export_e3c / e3d, gameplay_tools' flag units and rush_stages' wiring are ignored under ONS-PORT-01: DICE's Xbox
  Onslaught descriptions declare `gamemodes/onslaught`, battlefield-opfor's Onslaught module Conquest / Rush.
- spec_corpus counts DICE's whole PC set (the retail install: 1,023 bundles); the 1,021 before were OPFOR's game
  copy's DICE-dated bundles (four rewritten by OPFOR left out, two of Napisal's in).
- The editor's prepare and NavKit commands and levelwrite's stage sampler run `bc2_gamefs::game::cli_exe`; the
  editor reads a level's installed path data through battlefield-opfor's modules (`modules\<m>\ai`) first.

### Fixed
- The start screen's card art on battlefield-opfor: the catalog took the first two bundles as the pictures' (a
  module's pair came first), so BFBC2's card was missing; picked by name now (cache format 4).
