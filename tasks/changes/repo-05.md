Round REPO-05 (Project OPFOR BFBC2 retired: the suite no longer reads its folder; the user's ruling D5, 2026-12-11).

### Changed
- `bc2tools spec`: the `opfor@<commit>:` citations are read with `git cat-file` from the archived bare mirror, `<data root>\archive\projects\opfor-legacy\mirror.git` (round OPFOR-RETIRE1), or `BFBC2_OPFOR_MIRROR`; a bare repository is accepted. With the mirror, `--check` prints how many it read; without it, a `warn` line says how many were NOT checked and where it looked (a GitHub Actions `::warning` in CI) instead of a quiet note.
- The tools that defaulted to OPFOR's `game\BFBC2Game.exe` (`bfbc2 crashreader` / `exeref`, `bfbc2 nav convert`, `bc2tools exedb run import` / `plan` / `extract-names`) use `bc2_gamefs::game::find_game_exe`: battlefield-opfor's `engine\` or the retail install (exedb: the retail install first). `exedb --opfor <dir>` still scans an extracted copy of OPFOR's hook tables when given.
- The 7 bc2-formats AI / Kynapse examples read DICE's game copy (`test_dice_copy`); `kynapse_df` and `kynapse_geom` take `--root` and read the root's work folder and the data root's samples.
- The data registry: `opfor-game` and `opfor-work` dropped; the OPFOR and operation-rising-sun legacy paths and the gone folders in `scope` removed; the machine overlay's `ww2` set is built in as `bf1943-python-reference` (in place at `<data>\work\opfor-bfbc2\ww2`); the doctor's reference copy is `bfo-engine`.

### Removed
- `OPFOR_ROOT` (`bc2_gamefs::game::OPFOR_ENV`) and `OPFOR_DIR`: `BFO_ROOT` and `--root` remain. `bc2tools test` sets only `BFO_ROOT`. `BFBC2_OPFOR_ROOT` (spec) is replaced by `BFBC2_OPFOR_MIRROR`.
