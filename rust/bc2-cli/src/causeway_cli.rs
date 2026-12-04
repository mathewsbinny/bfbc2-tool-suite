//! `bc2tools causeway scene|bake|batch ...` (round CW4): the BFBC2 level adapter for causeway, run as its own binary.
//!
//! The adapter (`rust/bc2-causeway`) depends on causeway, a repository the suite's workspace and CI cannot see, so it
//! is a separate cargo workspace and this binary does not link it: the command runs `bc2-causeway.exe` with the
//! same arguments and its exit code. The program is `BC2_CAUSEWAY_EXE` when set, else `bc2-causeway.exe` beside this
//! binary. Its commands are in `rust/bc2-causeway/src/cli.rs` and `rust/bc2-causeway/README.md`.

use std::path::PathBuf;
use std::process::{Command, ExitCode};

/// The adapter's program: `BC2_CAUSEWAY_EXE`, else `bc2-causeway[.exe]` beside the running binary.
fn program() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BC2_CAUSEWAY_EXE").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let exe = std::env::current_exe().ok()?;
    let p = exe.with_file_name(format!("bc2-causeway{}", std::env::consts::EXE_SUFFIX));
    p.is_file().then_some(p)
}

const NOT_BUILT: &str = "bc2tools causeway: the adapter is not built. It needs causeway beside the suite \
(..\\causeway); build it with `cargo build --release` in rust\\bc2-causeway and put bc2-causeway.exe beside \
bc2tools.exe, or set BC2_CAUSEWAY_EXE to it (rust/bc2-causeway/README.md).\n";

/// `bc2tools causeway <arguments>`.
pub fn main(args: &[String]) -> ExitCode {
    let Some(p) = program() else {
        crate::pystdio::emit("", NOT_BUILT);
        return ExitCode::from(2);
    };
    match Command::new(&p).args(args).status() {
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1) & 0xFF).unwrap_or(1)),
        Err(e) => {
            crate::pystdio::emit("", &format!("bc2tools causeway: {}: {e}\n", p.display()));
            ExitCode::from(1)
        }
    }
}
