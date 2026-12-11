//! `bfbc2 install mapedit`: the map export's install (round OR6, `bc2_install::mapedit`).
//!
//! ```text
//! bfbc2 install mapedit plan|apply|revert|status ...
//!                                                  the map export's install (crate::mapedit_cli)
//! ```
//!
//! Round OR1's `bfbc2 install plan / apply / revert / marks` (Project OPFOR's WW2 install into the game copy) was
//! retired in round TEST-PRUNE2 (2026-12-11, the user's ruling): battlefield-opfor installs into its own folders.
//!
//! Exit codes: `bfbc2 install mapedit`'s; 2 usage.

use std::process::ExitCode;

const USAGE: &str = "usage: bfbc2 install mapedit plan|apply|revert|status ... (the map export's install)\n\
                     Project OPFOR's WW2 install (bfbc2 install plan / apply / revert / marks) is retired.\n";

/// `bfbc2 install mapedit ...` (round OR6: the map export's install, in the tool group `mods`).
fn mapedit(args: &[String]) -> ExitCode {
    #[cfg(feature = "mods")]
    return crate::mapedit_cli::main(args);
    #[cfg(not(feature = "mods"))]
    {
        let _ = args;
        eprintln!("bfbc2 install mapedit: this bfbc2 was built without the tool group mods");
        ExitCode::from(2)
    }
}

/// Runs `bfbc2 install <args>`.
pub fn main(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) == Some("mapedit") {
        return mapedit(args.get(1..).unwrap_or_default());
    }
    eprint!("{USAGE}");
    ExitCode::from(2)
}
