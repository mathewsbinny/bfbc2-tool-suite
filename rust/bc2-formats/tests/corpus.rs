//! The Rust reader on the game's own files (run by `bc2tools test game`; ignored by a plain `cargo test`):
//!
//!   cargo test --release -p bc2-formats --test corpus -- --ignored --nocapture
//!
//! Every `.dbx` of the game copy's level bundles (`Dist\win32\levels` and `Package\levels`, the shared `*_common`
//! ones among them: what NavKit's prepare unpacks into `work\levels` and `work\navkit\common`, read here from the
//! bundles in memory - round BFO-DATA7: battlefield-opfor's prepared levels hold a few levels, not all) is read without
//! a panic, and its XML is identical to `DbxEdit xml`'s for every file DbxEdit's fingerprints
//! (`bfbc2-dbx-tools/tests/fingerprints_795745.txt`) cover. The game copy is battlefield-opfor's `engine` (`BFO_ROOT`,
//! or found above the suite); the test passes with a note without it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout, missing_docs)]

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use std::sync::atomic::{AtomicUsize, Ordering};

use bc2_formats::{dbx, fbrb};
use rayon::prelude::*;

fn suite() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// DICE's data (round BFO-DATA7, `bc2_gamefs::game::test_dice_copy`: the retail install - BFBC2 with Vietnam, as
/// the counts were recorded - else battlefield-opfor's `engine\`).
fn game() -> Option<PathBuf> {
    bc2_gamefs::game::test_dice_copy(Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// Every `.fbrb` under `dir`.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("fbrb")) {
            out.push(p);
        }
    }
}

fn sha1(data: &[u8]) -> String {
    sha1_smol::Sha1::from(data).digest().to_string()
}

#[test]
#[ignore = "reads the game copy's level bundles (about 5 GB); bc2tools test game runs it"]
fn corpus_xml_matches_dbxedit() {
    let Some(game) = game() else {
        println!("skipped: no game copy (battlefield-opfor: BFO_ROOT, or above the suite)");
        return;
    };
    let golden: HashMap<String, String> =
        std::fs::read_to_string(suite().join("rust/bc2-formats/tests/data/fingerprints_795745.txt"))
            .expect("the fingerprints file")
            .lines()
            .filter_map(|l| {
                let p: Vec<&str> = l.split_whitespace().collect();
                match p.as_slice() {
                    ["xml", input, output, ..] => Some(((*input).to_owned(), (*output).to_owned())),
                    _ => None,
                }
            })
            .collect();
    let mut bundles = Vec::new();
    walk(&game.join("Dist").join("win32").join("levels"), &mut bundles);
    walk(&game.join("Package").join("levels"), &mut bundles);
    let t = std::time::Instant::now();
    let files = AtomicUsize::new(0);
    // (input sha1, parsed, xml sha1 or None); four bundles at a time keeps the memory in hand
    let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
    let rows: Vec<(String, bool, Option<String>)> = pool.install(|| {
        bundles
            .par_iter()
            .flat_map_iter(|b| {
                let (h, data) = fbrb::extract_path_uncached(b).expect("a level bundle");
                h.entries
                    .iter()
                    .zip(data)
                    .filter(|(e, _)| !e.is_deleted() && e.name.to_ascii_lowercase().ends_with(".dbx"))
                    .map(|(_, d)| {
                        files.fetch_add(1, Ordering::Relaxed);
                        let parsed = dbx::parse(&d).is_ok();
                        let xml = dbx::to_xml(&d).ok().map(|x| sha1(x.as_bytes()));
                        (sha1(&d), parsed, xml)
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    });
    let files = files.load(Ordering::Relaxed);
    let mut seen = HashSet::new();
    let (mut checked, mut wrong, mut parsed) = (0, 0, 0);
    for (h, ok, xml) in &rows {
        if !seen.insert(h.clone()) {
            continue;
        }
        parsed += usize::from(*ok);
        if let (Some(want), Some(got)) = (golden.get(h), xml) {
            checked += 1;
            wrong += usize::from(want != got);
        }
    }
    println!(
        "{files} dbx in {} bundles ({} distinct), {parsed} parsed; {checked} checked (DbxEdit), {wrong} differ, {:.1}s",
        bundles.len(),
        seen.len(),
        t.elapsed().as_secs_f64()
    );
    assert_eq!(wrong, 0);
    assert!(checked >= 31_000, "only {checked} fingerprinted files found");
}
