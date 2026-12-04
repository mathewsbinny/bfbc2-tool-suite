//! `bc2-causeway`: the BFBC2 level adapter's command line ([`bc2_causeway::cli`]); `bc2tools causeway` runs it.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    ExitCode::from(u8::try_from(bc2_causeway::cli::main(&args)).unwrap_or(1))
}
