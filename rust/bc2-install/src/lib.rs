//! The game-copy installer on the install ledger (round OR1, "OPFOR in Rust" stage 1; audit AU3 OP-1, OP-6): Project
//! OPFOR's WW2 install - `wake_install.py --plan / --apply / --revert` and `ww2_level_install.py`'s install side -
//! as a library, run by `bfbc2 install` (bc2-cli); and the map export's install (round OR6, feature `mapedit`:
//! `bfbc2 install mapedit`, the map editor's Install dialog in process), which IN1's installer builds on.
//!
//! OPFOR's build stages every bundle and writes the install plan ([`plan::Plan`]: its decisions as data - the
//! levels, their registration blocks, the DLL's markers, what marks a backup as holding the install's content). This
//! crate does the rest:
//!
//! | Project OPFOR (Python, until OR1) | here |
//! |---|---|
//! | `wake_install.mft_parse` / `mft_text` / `mft_with_level` / `bm_with_level` | [`text`] |
//! | `wake_install.ini_value` / `ini_with_level` / `ini_with_key` / `ini_without_key` / `maps_with_levels` | [`text`] |
//! | `wake_install.ww2_marks` / `before_wake` / `guard_backup` / `ini_backup_refresh` | [`marks::Guard`] |
//! | `ww2_level_install.install_all`'s guard and write half, `set_ini`, `register`, `install_patch`, `mark_stings`, `mark_tips`, `verify` | [`run::Run::install`] |
//! | `ww2_level_install.revert_all`, `wake_install.revert` (less the menu mode's revert) | [`run::Run::revert`] |
//! | `ww2_level_install.save_staged` / `load_staged` / `fingerprint` | [`staged`] |
//! | `opforcore.stages.Stages.install` / `restate` / `check_install` | `bc2_gamefs::ledger` ([`Ledger::install_keep`](bc2_gamefs::ledger::Ledger::install_keep), `restate`), [`run`] |
//! | `rebuild_all.locked` (the install takes it too) | [`lock`] |
//! | `wake_install.build` and the parts it calls (round OR2, feature `levelbuild`) | [`levelbuild`] |
//! | `console_onslaught.build` / `install`'s preparation, the console Onslaught import (round OR5, feature `onslaught`) | [`onslaught`] |
//! | `rebuild_all.py`'s runner, `stepstamps.py`'s records and decisions: the WW2 rebuild as a step graph (round OR7, feature `rebuild`) | [`rebuild`] |
//! | `opforcore\migrate.py`; the mod manager (round MM1): enable / disable / uninstall / restore-original / verify | [`mods`] |
//! | `mapedit_install.py` (the map export's install: plan, apply, revert, status; round OR6, feature `mapedit`) | `mapedit` |
//! | `opforcore.stages.Stages`' whole-file operations as `console_common` calls them (round OR6); the rest of `opforcore.stages` (round OR15) | [`stages`] |
//! | `opforcore.ledger` and `bfbc2core.gameledger` as Python calls them (round OR15: one ledger, `bc2_native.ledger_call`) | [`ledgerapi`] |

pub mod ledgerapi;
#[cfg(feature = "levelbuild")]
pub mod levelbuild;
pub mod lock;
#[cfg(feature = "mapedit")]
pub mod mapedit;
pub mod marks;
pub mod mods;
#[cfg(feature = "onslaught")]
pub mod onslaught;
pub mod plan;
pub mod pytext;
#[cfg(feature = "rebuild")]
pub mod rebuild;
pub mod run;
pub mod staged;
pub use xenolith_ledger::stages;
pub mod text;
