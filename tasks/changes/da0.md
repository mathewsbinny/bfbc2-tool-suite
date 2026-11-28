### Added

- **The data architecture** (round DA0, `docs/DATA_ARCHITECTURE.md`): one data root outside every repository (`BFBC2_DATA`, else the settings' `data_root`, else `<projects>\_data`) with seven categories (sources, extracted, work, staging, installs, private, archive), a registry of 22 data sets (`core/bfbc2core/data_registry.json`, `bfbc2-data-registry/1`) and one resolver, `data_path(kind, name)`, in Rust (`bc2_gamefs::data::registry`) and Python (`bfbc2core.datareg`). The private tier is `battlefield-decomp-work` (one folder per game), outside the data root.
- `bfbc2 data where <kind> <name>`, `bfbc2 data doctor` (read-only: each set's place, size, budget, manifest check and users; duplicated game copies; stale scratch; junctions and the dangerous ones; privacy; orphaned worktrees and build folders; unregistered folders; a fix for each problem; `--json`, `--full`), `bfbc2 data plan` (the migration as steps with sizes, consumers and the rounds they wait for; writes the plan only) and `bfbc2 data apply <plan>` (nothing without `--yes`; guarded, journaled, resumable).
- Verification manifests (`bfbc2-data-manifest/1`; the BF1943 extraction's manifest reads as one).

### Changed

- `bfbc2 settings` (OR15) keeps the settings file's `data_root`: `Settings` has the field, and `game-folder` / `--clear` change only the game folder.
- caches.py: `WORK_KINDS` has `navkit_stage` (a cache); `work_by_kind` reads OPFOR's `work\` from the data root once it has moved (`opfor_work`).
