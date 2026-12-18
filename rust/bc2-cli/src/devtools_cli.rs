//! `bc2tools tasks | spec | test` (round TOOLS-RS1): the suite's own development tools, in `bc2-devtools`.
//!
//! ```text
//! bc2tools tasks [--check | --fmt | show | merge | cut | next | stale | budget] ...   the task registry
//! bc2tools spec --check | --emit | --lint [FILE ...] | --coverage | --json            the specification's index
//! bc2tools test [quick | game | full] [-j N] [--only <name>] [--list] [--plan] [--no-game] [--strict]   the tiered tests
//! bc2tools patch-sites --rust <out.rs> | --check [--bfo <checkout>] [--strict]       the patch-site table
//! ```
//! Each takes `--suite <folder>` (default: the checkout holding the current folder, else the binary's).

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use bc2_devtools::{patch_sites, spec, tasks, testrun};

/// `tasks`, `spec` or `test`: its entry point.
pub fn tool(name: &str) -> Option<fn(&[String]) -> ExitCode> {
    match name {
        "tasks" => Some(tasks_main),
        "spec" => Some(spec_main),
        "test" => Some(test_main),
        "patch-sites" => Some(patch_sites_main),
        _ => None,
    }
}

fn code(c: i32) -> ExitCode {
    ExitCode::from(u8::try_from(c & 0xFF).unwrap_or(1))
}

/// The value after `--suite`, and the arguments without it.
fn split_suite(args: &[String]) -> (Option<String>, Vec<String>) {
    let mut out = Vec::new();
    let mut suite = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--suite" {
            suite = it.next().cloned();
        } else {
            out.push(a.clone());
        }
    }
    (suite, out)
}

fn suite(given: Option<&str>, tool: &str) -> Result<PathBuf, ExitCode> {
    bc2_devtools::suite_root(given).ok_or_else(|| {
        eprintln!("{tool}: no suite checkout found (run inside one, or pass --suite <folder>)");
        ExitCode::from(2)
    })
}

fn emit(stdout: &str, stderr: &str) {
    let _ = std::io::stdout().write_all(stdout.as_bytes());
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().write_all(stderr.as_bytes());
}

/// `bc2tools tasks ...`
pub fn tasks_main(args: &[String]) -> ExitCode {
    let (given, rest) = split_suite(args);
    let root = match suite(given.as_deref(), "tasks") {
        Ok(r) => r,
        Err(c) => return c,
    };
    let o = tasks::cli::run(&rest, &root, &crate::clock::now().date());
    emit(&o.stdout, &o.stderr);
    code(o.code)
}

/// `bc2tools spec ...`
pub fn spec_main(args: &[String]) -> ExitCode {
    let (given, rest) = split_suite(args);
    let root = match suite(given.as_deref(), "spec") {
        Ok(r) => r,
        Err(c) => return c,
    };
    let o = spec::run(&rest, &root);
    emit(&o.stdout, &o.stderr);
    code(o.code)
}

/// `bc2tools patch-sites --rust <out.rs> | --check [--bfo <checkout>] [--strict]` (rounds CODE-BUGS1, PATCH-TABLE-SYNC)
pub fn patch_sites_main(args: &[String]) -> ExitCode {
    let (given, rest) = split_suite(args);
    let root = match suite(given.as_deref(), "patch-sites") {
        Ok(r) => r,
        Err(c) => return c,
    };
    let o = patch_sites::run(&rest, &root);
    emit(&o.stdout, &o.stderr);
    code(o.code)
}

/// `bc2tools test ...`: the game tier's game copy is battlefield-opfor (`bc2_gamefs::game::find_opfor`); the retail
/// install (`bc2_gamefs::game::retail_install`) and a xenolith checkout feed xenolith's bundle round trip (round
/// SUITE-NIGHT, TEST-DATA2).
pub fn test_main(args: &[String]) -> ExitCode {
    let (given, rest) = split_suite(args);
    let root = match suite(given.as_deref(), "test") {
        Ok(r) => r,
        Err(c) => return c,
    };
    let starts = [root.as_path()];
    let places = testrun::Places {
        game: bc2_gamefs::game::find_opfor(None, true, bc2_gamefs::game::Beside::Above(&starts)).ok(),
        retail: bc2_gamefs::game::retail_install(),
        xenolith: testrun::find_xenolith(&root),
    };
    code(testrun::run(&rest, &root, &places))
}
