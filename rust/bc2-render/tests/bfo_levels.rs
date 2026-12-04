//! Round RX-TOOLS-1 (AUD-BC1's C-TOOLS, AUD-BF43's CL8): the game-accurate view loads battlefield-opfor's levels as
//! the root's registry stacks them - nothing unpacked by hand, no Project OPFOR work folder: a BFBC2 multiplayer
//! level of `engine\` (`MP_005`), a Bad Company 1 campaign level of `modules\bfbc1` (`SP_01_GREENACRES`, its terrain
//! `Terrains/<T>/Terrain`) and a Pacific War level of `modules\bf1943` (`WAKE_ISLAND_S`). Each is placed from the
//! editor's copy (made when missing: `common::ensure_prepared`), drawn from its bundles in place
//! (`World::load_package`), with its terrain, and one frame from above draws most of the picture; the draws Direct3D
//! 11 refuses (a patch program's input layout) are left out and recorded, not the end of the frame.
//!
//! Game tier: needs the root's bundles (`OPFOR` / `BFO_ROOT`, else battlefield-opfor beside the suite); skipped, with a
//! note, for a level the root's registry does not name.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::many_single_char_names,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::doc_markdown,
    missing_docs
)]

use crate::common;

use bc2_render::d3d::Device;
use bc2_render::files;
use bc2_render::frame::Camera;
use bc2_render::world::World;

/// A level of the root, placed and loaded from its bundles in place; `None` (with a note) when the registry does not
/// name it.
fn load(lv: &str) -> Option<World> {
    let opfor = common::opfor();
    if files::package_stack_for_opfor(&opfor, lv).is_none() {
        println!("{lv}: skipped, not in {}'s registry", opfor.display());
        return None;
    }
    let (name, placed, weather) = common::placed(&opfor, lv).unwrap_or_else(|e| panic!("{lv}: placed: {e}"));
    let prepared = bc2_gamefs::game::work_dir(&opfor)
        .join("levels")
        .join(lv)
        .join("dist")
        .is_dir();
    let w = if prepared {
        World::load(&opfor, lv, &name, &placed, weather.as_deref())
    } else {
        World::load_package(&opfor, lv, &name, &placed, weather.as_deref())
    };
    Some(w.unwrap_or_else(|e| panic!("{lv}: {e}")))
}

#[test]
#[ignore = "game tier: battlefield-opfor's bundles; bc2tools test game runs it"]
fn bfo_levels_load_with_their_terrain_and_draw() {
    let _gate = crate::gate();
    let mut dev = Device::new(false).ok();
    for lv in ["mp_005", "sp_01_greenacres", "wake_island_s"] {
        let Some(mut world) = load(lv) else { continue };
        let c = world.counts;
        let terrain_notes: Vec<&String> = world.notes.iter().filter(|n| n.starts_with("terrain:")).collect();
        println!("{lv}: {c:?}, terrain {}", world.terrain.is_some());
        assert!(terrain_notes.is_empty(), "{lv}: {terrain_notes:?}");
        let Some(t) = &world.terrain else {
            panic!("{lv}: no terrain ({:?})", world.notes);
        };
        assert!(c.objects > 100, "{lv}: {c:?}");
        let (x, z) = (
            f64::midpoint(f64::from(t.hf.min[0]), f64::from(t.hf.max[0])),
            f64::midpoint(f64::from(t.hf.min[2]), f64::from(t.hf.max[2])),
        );
        let target = [x, t.hf.height(x, z), z];
        let Some(dev) = dev.as_mut() else {
            println!("  frame skipped: no Direct3D 11 device");
            continue;
        };
        let (yaw, pitch, dist) = (225f64.to_radians(), 35f64.to_radians(), 350.0);
        let eye = [
            target[0] + dist * pitch.cos() * yaw.sin(),
            target[1] + dist * pitch.sin(),
            target[2] + dist * pitch.cos() * yaw.cos(),
        ];
        let (w, h) = (480u32, 270u32);
        let cam = Camera::look(
            eye,
            target,
            60f64.to_radians(),
            0.5,
            4000.0,
            f64::from(w) / f64::from(h),
        );
        let frame = world.frame(&cam, target, [w, h], true).unwrap();
        let raw = world.raw().clone();
        let r = dev.render(&frame, &world.textures, &raw).unwrap();
        let covered = r.classes.iter().filter(|&&k| k > 0).count();
        println!(
            "  frame: {} draws, {} refused, {covered} of {} pixels drawn",
            r.draws,
            r.refused.len(),
            w * h
        );
        for why in r.refused.iter().take(3) {
            println!("    refused: {why}");
        }
        assert!(covered > (w * h / 2) as usize, "{lv}: {covered}");
    }
}
