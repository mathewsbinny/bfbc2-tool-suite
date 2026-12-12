//! The MIT-only build links no copyleft crate (round CI-MIT-XMA).
//!
//! The suite is MIT with one exception, the XMA2 decoder: FFmpeg's, translated, LGPL-2.1-or-later (README.md,
//! "Licence"). Since round TEST-PRUNE2 the decoder bfbc2.exe links is xenolith's `x360-xma` (through bc2-convert's
//! `xma` feature and x360-frostbite's), not the suite's `bc2-xma`. These tests read `cargo tree` for bfbc2.exe with
//! and without the `xma` feature and check every linked package's declared licence, so a decoder under another name,
//! or any other LGPL / GPL crate, fails them; checks.yml's mit-only job runs the same rule.
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "integration test"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// The crate that holds the XMA2 decoder today.
const XMA_DECODER: &str = "x360-xma";

fn workspace_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("rust/")
        .to_path_buf()
}

fn cargo(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO"))
        .current_dir(workspace_dir())
        .args(args)
        .output()
        .expect("run cargo");
    assert!(
        out.status.success(),
        "cargo {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("cargo's output is UTF-8")
}

/// bfbc2.exe's tool groups: bc2-cli's default features but `xma` (as checks.yml reads them).
fn tool_groups() -> String {
    let meta: serde_json::Value = serde_json::from_str(&cargo(&[
        "metadata",
        "--locked",
        "--offline",
        "--no-deps",
        "--format-version",
        "1",
    ]))
    .expect("cargo metadata JSON");
    let packages = meta["packages"].as_array().expect("packages");
    let cli = packages
        .iter()
        .find(|p| p["name"] == "bc2-cli")
        .expect("bc2-cli in the workspace");
    let groups: Vec<&str> = cli["features"]["default"]
        .as_array()
        .expect("bc2-cli default features")
        .iter()
        .filter_map(serde_json::Value::as_str)
        .filter(|f| *f != "xma")
        .collect();
    assert!(!groups.is_empty(), "no tool groups in bc2-cli's default features");
    groups.join(",")
}

/// (name, declared licence) of every package bc2-cli links with `extra` arguments (normal edges only).
fn linked(extra: &[&str]) -> Vec<(String, String)> {
    let mut args = vec![
        "tree",
        "--locked",
        "--offline",
        "-p",
        "bc2-cli",
        "-e",
        "normal",
        "--prefix",
        "none",
    ];
    args.extend_from_slice(extra);
    args.extend_from_slice(&["-f", "{p}|{l}"]);
    let mut out: Vec<(String, String)> = cargo(&args)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let l = l.trim_end().trim_end_matches(" (*)");
            let (p, lic) = l.rsplit_once('|').expect("{p}|{l}");
            let name = p.split_whitespace().next().expect("package name");
            (name.to_owned(), lic.trim().to_owned())
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// True when a licence expression obliges copyleft: it names a GPL-family licence (GPL, LGPL, AGPL) and offers no
/// alternative without one. Only a plain `A OR B` list can offer that alternative; anything with AND or brackets
/// that names a GPL counts as copyleft, so an unusual expression fails loudly rather than passing.
fn copyleft(expr: &str) -> bool {
    if !expr.contains("GPL") {
        return false;
    }
    if expr.contains(" AND ") || expr.contains('(') || expr.contains(" WITH ") {
        return true;
    }
    expr.split(" OR ").all(|alt| alt.contains("GPL"))
}

#[test]
fn copyleft_classifier() {
    assert!(copyleft("LGPL-2.1-or-later"));
    assert!(copyleft("GPL-3.0-only"));
    assert!(copyleft("AGPL-3.0"));
    assert!(copyleft("LGPL-2.1 OR GPL-2.0"));
    assert!(copyleft("(MIT OR Apache-2.0) AND LGPL-2.1-or-later"));
    assert!(!copyleft("Apache-2.0 OR GPL-2.0-only"));
    assert!(!copyleft("MIT"));
    assert!(!copyleft("(MIT OR Apache-2.0) AND Unicode-3.0"));
}

#[test]
fn mit_only_bfbc2_links_no_copyleft_crate() {
    let groups = tool_groups();
    let pkgs = linked(&["--no-default-features", "--features", &groups]);
    assert!(pkgs.len() > 20, "cargo tree listed only {} packages", pkgs.len());
    let bad: Vec<&(String, String)> = pkgs
        .iter()
        .filter(|(n, l)| copyleft(l) || n == XMA_DECODER || n == "bc2-xma")
        .collect();
    assert!(
        bad.is_empty(),
        "the MIT-only bfbc2.exe (no xma feature) links copyleft crates: {bad:?}"
    );
}

#[test]
fn default_bfbc2_links_the_xma_decoder_and_no_other_copyleft_crate() {
    // keeps the MIT-only test aimed: if the decoder moves or is renamed, this fails until XMA_DECODER follows it
    let pkgs = linked(&[]);
    let copyleft_pkgs: Vec<&(String, String)> = pkgs.iter().filter(|(_, l)| copyleft(l)).collect();
    assert!(
        copyleft_pkgs
            .iter()
            .any(|(n, l)| n == XMA_DECODER && l == "LGPL-2.1-or-later"),
        "the default bfbc2.exe does not link {XMA_DECODER} (LGPL-2.1-or-later); copyleft crates: {copyleft_pkgs:?}"
    );
    assert!(
        copyleft_pkgs.iter().all(|(n, _)| n == XMA_DECODER),
        "copyleft crates other than {XMA_DECODER} in the default bfbc2.exe: {copyleft_pkgs:?}"
    );
}
