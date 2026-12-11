//! Round XF1 (audit AU1 G-N1, G-N2): an object placed from another level gets its shader entries and its own cull
//! shape in the export, as DICE's levels register the meshes they draw.
//!
//! - `stock_levels_carry_their_meshes_entries`: the ground truth. A level's own shader databases hold the entries of
//!   the meshes it reaches, the commons' included (no `_common` bundle has a database).
//! - `a_cross_set_object_gets_its_entries_and_shape`: Operation Aurora (`SP_01`) as a WW2 Conquest level with
//!   Guadalcanal's radar bunker placed from a template of another blueprint: the bunker's entries and mesh-part names
//!   in each of the level's databases are Guadalcanal's, its programs the same by content (the merge's own
//!   verification and the database checks); its cull leaves are the bunker's shape in Guadalcanal (two leaves), not
//!   the template's (one); `mapexport check` passes every line, the new shader and cull lines among them.
//!
//! Reads bfo's game copy (`BFO_ROOT`, or above the suite); writes only into a temporary folder (or
//! `BC2_XF1_STAGE`, kept for the install round trip); skipped without a game copy.
#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::similar_names,
    missing_docs
)]

use std::path::PathBuf;

use bc2_levelwrite::export::Game;
use bc2_levelwrite::shaders;

/// The game copy (round BFO-DATA7: battlefield-opfor's game with its modules as one flat copy -
/// `bc2_gamefs::game::flat_view` - found as the tools find it: `BFO_ROOT`, or above the suite).
fn game_dir() -> Option<PathBuf> {
    bc2_gamefs::game::test_game_view(std::path::Path::new(env!("CARGO_MANIFEST_DIR")))
}

#[test]
#[ignore = "game tier: whole exports of stock levels; bc2tools test game runs it"]
fn stock_levels_carry_their_meshes_entries() {
    let _gate = crate::gate();
    let Some(dir) = game_dir() else {
        println!("skipped: no game copy");
        return;
    };
    let game = Game::open(&dir).unwrap();
    for lv in ["mp_005", "sp_01"] {
        let reached = shaders::stock_reach(&game, lv).unwrap();
        let lacking = shaders::stock_uncovered(&game, lv, "dx11_single.res", &reached).unwrap();
        println!(
            "{lv}: {} meshes reached, {} without an entry in its own database",
            reached.len(),
            lacking.len()
        );
        assert!(reached.len() > 300);
        // most meshes the level reaches, the commons' with them, have their entries in the level's own file (the
        // rest: variants and pieces it reaches but never draws, and OPFOR's own additions to its Package copy; by
        // bundle, round XF1's probe: MP_005 384 of mp_common's 431, SP_01 157 of sp_common's 163)
        assert!(
            lacking.len() * 6 < reached.len(),
            "{lv}: {} of {}",
            lacking.len(),
            reached.len()
        );
    }
    // no shared bundle holds a shader database
    for b in [
        "game:levels/mp_common/level-00.fbrb",
        "game:levels/sp_common/level-00.fbrb",
    ] {
        let live = game.live(&[game.bundle(b)]).unwrap();
        assert!(
            !live
                .values()
                .any(|f| f.1.type_name.to_ascii_lowercase().ends_with("shaderdatabase")),
            "{b}"
        );
    }
}
