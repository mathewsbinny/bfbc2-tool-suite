//! Round SG1: static group members edited and exported.
//!
//! - `every_stock_group_keeps_the_rules`: the ground truth. Every model group of the levels read (BFBC2's Dist and
//!   Package levels, Vietnam, BFBC1, the four WW2 levels) keeps [`members::check_group`]'s rules (its file's members
//!   as its member types count them, leaves unique and in the client tree, cumulative parts and network ids, the
//!   physics' part words and materials); its physics resource reads and writes back byte for byte, and laid out again
//!   for its own layout it is the same bytes.
//! - `an_export_deletes_moves_and_adds_members`: Wake Island (WW2) and Atacama Desert (`MP_005`) exported with one
//!   member deleted, one moved and two added to the static group: the group file and the partition in DICE's layout
//!   (`mapexport check`'s group lines and every other line pass), the deleted member's leaf reused by the first
//!   added one and a new client leaf for the second (the exclusive tree's slots moved up by one), the other groups'
//!   files the same bytes as an export of the same project without the member edits.
//!
//! Reads bfo's game copy (`BFO_ROOT`, or above the suite); writes only into a temporary folder (or
//! `BC2_MEMBER_EDIT_STAGE\<level>`, kept for the install round trip); skipped without a game copy.
#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    missing_docs
)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bc2_levelwrite::LevelWriter;
use bc2_levelwrite::export::{self, Game};
use bc2_levelwrite::members::{self, GroupPhysics};

/// The game copy (round BFO-DATA7: battlefield-opfor's game with its modules as one flat copy -
/// `bc2_gamefs::game::flat_view` - found as the tools find it: `BFO_ROOT`, or above the suite).
fn game_dir() -> Option<PathBuf> {
    bc2_gamefs::game::test_game_view(Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// A level's own files (`levels/<lv>/...`, lower case) from its level bundles.
fn files(game: &Game, lv: &str) -> HashMap<String, Vec<u8>> {
    let live = game.live(&game.level_bundles(lv, "level")).unwrap();
    let want: Vec<(&String, &export::Found)> = live
        .iter()
        .filter(|(n, _)| {
            n.starts_with(&format!("levels/{lv}/"))
                && (n.ends_with("_havokasset.dbx")
                    || n.ends_with("_havokasset.res")
                    || n.ends_with("staticculltree_client.dbx"))
                || **n == format!("levels/{lv}.dbx")
        })
        .collect();
    let found: Vec<&export::Found> = want.iter().map(|x| x.1).collect();
    let data = export::read_found(&found).unwrap();
    want.iter().map(|x| x.0.clone()).zip(data).collect()
}

const LEVELS: [&str; 16] = [
    "mp_001",
    "mp_002",
    "mp_005",
    "mp_008",
    "mp_012gr",
    "sp_01",
    "sp_005",
    "sp_009",
    "wake_island_s",
    "guadal_canal",
    "iwo_jima_s",
    "coral_sea",
    "nam_mp_002cq",
    "nam_mp_005cq",
    "bc1_oasis_cq",
    "bc1_harvest_day_cq",
];

#[test]
#[ignore = "game tier: every model group of 16 levels; bc2tools test game runs it"]
fn every_stock_group_keeps_the_rules() {
    let _gate = crate::gate();
    let Some(dir) = game_dir() else {
        println!("skipped: no game copy");
        return;
    };
    let game = Game::open(&dir).unwrap();
    let (mut groups, mut members_n, mut rules) = (0usize, 0usize, 0usize);
    for lv in LEVELS {
        if game.level_bundles(lv, "level").is_empty() {
            println!("{lv}: not installed");
            continue;
        }
        let f = files(&game, lv);
        let w = LevelWriter::parse(&f[&format!("levels/{lv}.dbx")]).unwrap();
        let tree =
            bc2_formats::dbx::edit::EditDbx::parse(&f[&format!("levels/{lv}/staticculltree_client.dbx")]).unwrap();
        let leaves = bc2_levelwrite::culltree::CullTree::read(&tree).unwrap().leaf_count();
        let mut here = 0;
        for g in members::group_entities(&w) {
            let file = members::file_of(&g.name);
            let Some(gf) = f.get(&format!("levels/{lv}/{file}")) else {
                continue;
            };
            let gw = LevelWriter::parse(gf).unwrap();
            let res = f.get(&format!("levels/{lv}/{}.res", file.trim_end_matches(".dbx")));
            for (ok, what) in members::check_group(&w, &g, &gw, res.map(Vec::as_slice), Some(leaves)) {
                assert!(ok, "{lv}: {what}");
                rules += 1;
            }
            let rs = members::runs(&w, &g).unwrap();
            let counts: Vec<usize> = rs.iter().map(|r| r.count).collect();
            here += counts.iter().sum::<usize>();
            if let Some(res) = res {
                let p = GroupPhysics::read(res).unwrap();
                assert_eq!(&p.write(), res, "{lv} {file}: read and written again");
                let lay = members::layout(&w, &g).unwrap();
                assert_eq!(
                    &p.relaid(&counts, &lay).unwrap().write(),
                    res,
                    "{lv} {file}: laid out again"
                );
            }
            groups += 1;
        }
        println!("{lv}: {here} members, client tree {leaves} leaves");
        members_n += here;
    }
    println!("{groups} groups, {members_n} members, {rules} rules checked");
    assert!(groups > 40, "{groups}");
}
