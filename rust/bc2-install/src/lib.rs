//! The map export's install on the install ledger (round OR6, feature `mapedit`: `bfbc2 install mapedit`, the map
//! editor's Install dialog in process), which IN1's installer builds on, and the registration and ini rules it shares
//! ([`text`]).
//!
//! Round TEST-PRUNE2 (2026-12-11, the user's ruling) retired Project OPFOR's parts of this crate: the WW2 install in
//! place (`bfbc2 install plan / apply / revert / marks`: the plan, the run, the backup guard's marks, the rebuild
//! lock, the staged record), the mod manager (`bfbc2 mods`), the Python ledger bindings, and the never-compiled
//! features `levelbuild` (moved to xenolith's `ports/bf1943`), `rebuild` and `onslaught` (the console Onslaught
//! port: battlefield-opfor's ONS-PORT tasks). battlefield-opfor installs into its own folders (Setup, its ledger).
//!
//! | Project OPFOR (Python) | here |
//! |---|---|
//! | `wake_install.mft_parse` / `mft_text` / `mft_with_level` / `bm_with_level` | [`text`] |
//! | `wake_install.ini_value` / `ini_with_level` / `ini_with_key` / `ini_without_key` / `maps_with_levels` | [`text`] |
//! | `mapedit_install.py` (the map export's install: plan, apply, revert, status; round OR6, feature `mapedit`) | `mapedit` |
//! | `opforcore.stages.Stages`' whole-file operations (round OR6); the rest of `opforcore.stages` (round OR15) | [`stages`] |

#[cfg(feature = "mapedit")]
pub mod mapedit;
pub mod pytext;
pub use xenolith_ledger::stages;
pub mod text;
