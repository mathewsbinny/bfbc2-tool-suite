//! Round AV-P18 on real data (game tier): the Level & bundle inspector on a stock level (DICE's Panama Canal), an
//! OPFOR-built level (a map export's plan of Operation Aurora laid over the game copy, else OPFOR's console Onslaught
//! port) and a ported BFBC1 level (battlefield-opfor's `MP_BEACHHEAD_DAY1` through its module; BFBC2's own Oasis remake too). Each reads as its kind (origin, era), lists its bundles and
//! registration, and the stock level is wired as DICE shipped it: no crash, nothing broken. The compare view of
//! the stock level against itself is empty and against the port lists the wiring that differs.
//!
//! Reads bfo's game copy (`BFO_ROOT`, or above the suite); writes nothing; skipped without a game copy.
#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::indexing_slicing, missing_docs)]

use std::path::PathBuf;
use std::time::Instant;

use bc2_levelwrite::levelcheck::{self, Install, Options, Report, Severity};

/// The game copy (round BFO-DATA7: battlefield-opfor's game with its modules as one flat copy -
/// `bc2_gamefs::game::flat_view` - found as the tools find it: `BFO_ROOT`, or above the suite).
fn game_dir() -> Option<PathBuf> {
    bc2_gamefs::game::test_game_view(std::path::Path::new(env!("CARGO_MANIFEST_DIR")))
}

fn show(r: &Report, secs: f64) {
    println!(
        "{} ({}, {}; {}): crash {} broken {} warning {} info {} in {secs:.1} s",
        r.level, r.era, r.origin, r.source, r.counts[0], r.counts[1], r.counts[2], r.counts[3]
    );
    for f in r.findings.iter().filter(|f| f.severity > Severity::Info) {
        println!("  {} {} {}", f.severity.word(), f.code, f.what);
    }
}

fn timed(inst: &Install, lv: &str) -> Report {
    let t = Instant::now();
    let r = levelcheck::inspect(inst, lv, &Options::default());
    show(&r, t.elapsed().as_secs_f64());
    r
}

// spec: LVCHK-REG-3, LVCHK-REF-4, LVCHK-AI-1, LVCHK-ERA-1
#[test]
#[ignore = "game tier: reads the game copy (battlefield-opfor); prints skipped without it"]
fn av_p18_stock_opfor_and_bfbc1_levels() {
    let _gate = crate::gate();
    let Some(game) = game_dir() else {
        println!("skipped: no game copy (battlefield-opfor: BFO_ROOT, or above the suite)");
        return;
    };
    let inst = Install::open(&game, "the game copy");
    // DICE's: wired as shipped
    let stock = timed(&inst, "mp_001");
    assert_eq!(stock.era, "bfbc2");
    assert_ne!(stock.origin, "added");
    assert_eq!(
        stock.registration.len(),
        4 + stock.facts["voice-over blocks"].parse::<usize>().unwrap()
    );
    assert!(stock.bundles.iter().filter(|b| b.own && b.present).count() >= 4);
    assert!(stock.ok(), "DICE's level reads as not playable: {:#?}", stock.findings);
    assert_eq!(levelcheck::compare(&stock, &stock).differences, Vec::new());
    // BFBC2's own remake of BFBC1's Oasis (a DLC level: BFBC2's era)
    if inst.levels().iter().any(|l| l == "bc1_oasis_cq") {
        let oasis = timed(&inst, "bc1_oasis_cq");
        assert_eq!(oasis.era, "bfbc2");
        let c = levelcheck::compare(&stock, &oasis);
        assert_ne!(c.differences, Vec::new());
        println!("compare MP_001 / BC1_OASIS_CQ: {} differences", c.differences.len());
    }
    // a ported BFBC1 level: battlefield-opfor's BFBC1 module routed over its engine
    let bfo = game.parent().unwrap().parent().unwrap().join("battlefield-opfor");
    if bfo
        .join("modules")
        .join("bfbc1")
        .join("levels")
        .join("mp_beachhead_day1")
        .is_dir()
        && bfo.join("engine").join("Dist").join("win32").is_dir()
    {
        let routed = Install::routed(&bfo, "bfbc1");
        let bc1 = timed(&routed, "mp_beachhead_day1");
        assert_eq!(bc1.era, "bfbc1");
        assert_ne!(bc1.registration, Vec::<Vec<String>>::new());
        assert!(
            bc1.bundles
                .iter()
                .any(|b| b.own && b.kind == "level" && b.partitions > 0)
        );
    }
    // OPFOR-built: a map export's plan laid over the copy, else the Onslaught port
    let plan = game
        .parent()
        .unwrap()
        .join("work")
        .join("mapedit")
        .join("mapedit_aurora_cq");
    if plan.join("stage").is_dir() {
        let lv = levelcheck::stage_level(&plan).unwrap();
        let staged = Install::open(&game, "the game copy").with_stage(&plan, &lv).unwrap();
        let r = timed(&staged, &lv);
        assert_eq!(r.origin, "added");
        assert!(r.source.ends_with("with the stage"));
        assert!(r.registration.len() >= 4, "{:#?}", r.registration);
    }
    if inst.levels().iter().any(|l| l == "ons_mp_004") {
        let ons = timed(&inst, "ons_mp_004");
        assert_eq!(ons.era, "onslaught");
        assert!(ons.facts.contains_key("path data infantry") || ons.facts.contains_key("path data files"));
    }
}
