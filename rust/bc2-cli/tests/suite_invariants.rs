//! Suite-wide Rust invariants and synthetic CLI tests (PX5 + PX6).
//! Replaces `tests/test_repo.py` and verifies zero `.py` files remain in `bfbc2-tool-suite`.
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "integration test"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn suite_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rust/")
        .parent()
        .expect("suite root")
        .to_path_buf()
}

fn bfbc2_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_bfbc2"))
}

#[test]
fn zero_python_files_in_suite() {
    let root = suite_root();
    let out = Command::new("git")
        .args([
            "-C",
            &root.to_string_lossy(),
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            "*.py",
            "*.pyw",
        ])
        .output()
        .expect("git ls-files");
    assert!(out.status.success(), "git ls-files failed");
    let files: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && root.join(l).exists())
        .map(ToOwned::to_owned)
        .collect();
    assert!(
        files.is_empty(),
        "PX6 zero-Python invariant violated: found {} Python file(s): {:?}",
        files.len(),
        &files[..files.len().min(10)]
    );
}

#[test]
fn repo_root_has_license_and_tool_readmes() {
    let root = suite_root();
    assert!(root.join("LICENSE").is_file(), "LICENSE missing at suite root");
    for tool in [
        "bfbc2-anim-tools",
        "bfbc2-auto-navkit",
        "bfbc2-bf1943-import",
        "bfbc2-console-convert",
        "bfbc2-dbx-tools",
        "bfbc2-fbrb-tool",
        "bfbc2-map-editor",
        "bfbc2-shader-tools",
    ] {
        let dir = root.join(tool);
        if dir.is_dir() {
            assert!(dir.join("README.md").is_file(), "{tool}/README.md missing");
        }
    }
}

#[test]
fn cli_version_and_baseline_pass_without_python() {
    let ver = Command::new(bfbc2_bin())
        .arg("--version")
        .output()
        .expect("bfbc2 --version");
    assert!(ver.status.success(), "bfbc2 --version failed");
    let ver_str = String::from_utf8_lossy(&ver.stdout);
    assert!(
        ver_str.starts_with("bc2tools ") || ver_str.starts_with("bfbc2 "),
        "unexpected --version output: {ver_str}"
    );

    let base = Command::new(bfbc2_bin())
        .args(["baseline", "--json"])
        .output()
        .expect("bfbc2 baseline --json");
    assert!(
        base.status.success(),
        "bfbc2 baseline failed: {}",
        String::from_utf8_lossy(&base.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&base.stdout).expect("valid baseline JSON");
    assert_eq!(parsed["failed"].as_u64(), Some(0));
    assert!(parsed["passed"].as_u64().unwrap_or(0) >= 5);
}

#[test]
fn all_core_subcommands_answer_help_in_rust() {
    for sub in [
        "navwalk",
        "navvehicle",
        "navsample_offline",
        "bf1943import",
        "xdiff",
        "renderqa",
        "texqa",
        "shaderdb",
        "harness",
        "baseline",
    ] {
        let out = Command::new(bfbc2_bin())
            .args([sub, "--help"])
            .output()
            .unwrap_or_else(|e| panic!("failed to run bfbc2 {sub} --help: {e}"));
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !combined.contains("needs Python"),
            "subcommand {sub} tried to hand off to Python: {combined}"
        );
    }
}
