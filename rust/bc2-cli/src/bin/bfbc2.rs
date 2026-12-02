//! Forwarding compatibility shim (`CLI-RENAME`, user ruling 2026-11-28):
//! `bfbc2.exe` was renamed to `bc2tools.exe`. This shim forwards all arguments,
//! stdio, and exit status to the sibling `bc2tools` binary for one release.

#![deny(unsafe_code)]

use std::path::PathBuf;
use std::process::{Command, ExitCode};

fn resolve_target() -> PathBuf {
    if let Ok(env_p) = std::env::var("BC2TOOLS_EXE")
        && !env_p.is_empty()
    {
        return PathBuf::from(env_p);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(if cfg!(windows) {
            "bc2tools.exe"
        } else {
            "bc2tools"
        });
        if sibling.is_file() {
            return sibling;
        }
    }
    PathBuf::from(if cfg!(windows) {
        "bc2tools.exe"
    } else {
        "bc2tools"
    })
}

fn main() -> ExitCode {
    let target = resolve_target();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match Command::new(&target).args(&args).status() {
        Ok(status) => ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(err) => {
            eprintln!(
                "bfbc2 (shim): failed to launch {}: {err}",
                target.display()
            );
            ExitCode::from(127)
        }
    }
}
