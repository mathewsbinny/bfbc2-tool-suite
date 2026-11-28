//! Round O4's `harness` group: the map and bot test harness's command line
//! (`bfbc2-automated-map-and-bot-test-harness\harness.py`): show, compare, list, import-log, ingame and (round
//! PX1) run in Rust (`hrun`, `levelinfo`, `checks`, `nprand`); a run the Rust refuses is handed to the Python. The
//! harness never starts the game.

use crate::pyproc::Tool;

mod checks;
mod cli;
mod hrun;
mod levelinfo;
mod nprand;
#[allow(
    dead_code,
    clippy::duplicate_mod,
    reason = "the navtools group's helpers, compiled here too so this group builds alone"
)]
#[path = "../navtools/pycommon.rs"]
mod pycommon;
mod runs;

/// The group's tools.
pub const TOOLS: &[Tool] = &[Tool {
    name: "harness",
    script: "bfbc2-automated-map-and-bot-test-harness\\harness.py",
    log: Some("harness"),
    run: cli::run,
}];
