//! The suite's own development tools (round TOOLS-RS1), ported from the Python that PX2-PX7 deleted on 2026-12-01
//! with no replacement:
//!
//! - [`tasks`]: `bc2tools tasks`, the task registry's generator and checks (was `tasks/build.py`);
//! - [`spec`]: `bc2tools spec`, the specification's rule index and citation check (was `spec/trace.py`);
//! - [`testrun`]: `bc2tools test`, the tiered test runner (was `run_tests.py`), for what still exists;
//! - [`patch_sites`]: `bc2tools patch-sites --rust`, the patch-site table as battlefield-opfor's vendored Rust module
//!   (was `spec/probes/patch_sites.py --rust`; round CODE-BUGS1).
//!
//! The outputs are the Python's byte for byte on the same inputs (`rust/BENCHMARKS.md` "TOOLS-RS1"), except that
//! the commands they name are the new ones (`bc2tools tasks ...` for `python tasks\build.py ...`).

#![allow(
    clippy::similar_names,
    clippy::format_push_string,
    clippy::cast_precision_loss,
    clippy::items_after_statements,
    clippy::too_many_lines,
    clippy::doc_markdown,
    clippy::float_cmp,
    clippy::map_unwrap_or,
    clippy::single_match_else,
    clippy::nonminimal_bool,
    clippy::assigning_clones,
    clippy::case_sensitive_file_extension_comparisons,
    reason = "ports of three Python scripts: their names, string building and hour sums kept close to the original"
)]

pub mod patch_sites;
pub mod spec;
pub mod tasks;
pub mod testrun;
pub mod text;

use std::path::{Path, PathBuf};

/// A command's result: exit code, stdout, stderr.
#[derive(Debug, Default)]
pub struct Outcome {
    /// exit code
    pub code: i32,
    /// what it printed
    pub stdout: String,
    /// its errors
    pub stderr: String,
}

/// The suite checkout: `given`, else the first folder holding the task registry (`tasks/registry/meta.toml`) from the
/// current folder up, else from the running binary's folder up.
#[must_use]
pub fn suite_root(given: Option<&str>) -> Option<PathBuf> {
    if let Some(g) = given.filter(|g| !g.is_empty()) {
        return Some(std::path::absolute(g).unwrap_or_else(|_| PathBuf::from(g)));
    }
    let is_suite = |d: &Path| d.join("tasks").join("registry").join("meta.toml").is_file() && d.join("spec").is_dir();
    if let Ok(cwd) = std::env::current_dir()
        && let Some(d) = cwd.ancestors().find(|d| is_suite(d))
    {
        return Some(d.to_path_buf());
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(d) = exe.ancestors().skip(1).find(|d| is_suite(d))
    {
        return Some(d.to_path_buf());
    }
    None
}
