//! Real levels (gated): `MP_005`, `MP_002` and `MP_006` as NavKit's prepare left them in Project OPFOR's `work\levels`,
//! against round CW0's measurements (causeway docs/04-bfbc2-feasibility.md 4.1 - 4.3). Set `BFO_ROOT` (or the legacy
//! `OPFOR_ROOT`) to the root the levels were prepared from (`bfbc2 prepare_level`); without it, or without a
//! prepared level, each test says so and passes.
//!
//! CW0 counted a blueprint's parts by every `PartComponentData` in its partition; the adapter counts the object's
//! own (its `Components`). The difference is exactly the dynamic physics props (oil drums, crates, chairs: a
//! `DynamicModelEntityData` with no components beside an unused part instance): 438 / 140 / 316 instances.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::print_stderr,
    clippy::many_single_char_names
)]

use std::path::PathBuf;

use bc2_causeway::cli::level_stats;
use bc2_causeway::level::{Source, read_level};
use bc2_causeway::scene::{Extent, Options, bounds, build_scene};
use causeway_format::SceneView;
use causeway_format::scene::{PieceKind, SeedKind};

fn source(level: &str) -> Option<Source> {
    // round BFO-DATA1: BFO_ROOT (battlefield-opfor, its levels prepared into the data root) or the legacy OPFOR_ROOT
    let root = ["BFO_ROOT", "OPFOR_ROOT"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
        .map(PathBuf::from)?;
    match Source::open(&root, level) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

struct Expect {
    level: &'static str,
    placed: usize,
    members: usize,
    tris_all: usize,
    ai_intact: usize,
    later: usize,
    dest_instances: usize,
    dynamic: usize,
    cw0_dest_instances: usize,
    parts: usize,
    ruins: usize,
    ladders: usize,
    terrain: u32,
    water_bodies: usize,
    sea_dm: i64,
    core_box: (i64, i64),
    core_hf: (u32, u32),
}

const LEVELS: [Expect; 3] = [
    Expect {
        level: "mp_005",
        placed: 2540,
        members: 2292,
        tris_all: 1_857_033,
        ai_intact: 286_788,
        later: 85_021,
        dest_instances: 2873,
        dynamic: 438,
        cw0_dest_instances: 3311,
        parts: 9200,
        ruins: 75,
        ladders: 36,
        terrain: 2048,
        water_bodies: 2,
        sea_dm: 580,
        core_box: (1309, 1505),
        core_hf: (1312, 1507),
    },
    Expect {
        level: "mp_002",
        placed: 1285,
        members: 4890,
        tris_all: 4_329_112,
        ai_intact: 441_410,
        later: 57_674,
        dest_instances: 3863,
        dynamic: 140,
        cw0_dest_instances: 4003,
        parts: 11464,
        ruins: 129,
        ladders: 6,
        terrain: 1024,
        water_bodies: 1,
        sea_dm: 642,
        core_box: (966, 1485),
        core_hf: (782, 1024),
    },
    Expect {
        level: "mp_006",
        placed: 2548,
        members: 2730,
        tris_all: 2_492_932,
        ai_intact: 349_482,
        later: 123_146,
        dest_instances: 3096,
        dynamic: 316,
        cw0_dest_instances: 3412,
        parts: 12829,
        ruins: 226,
        ladders: 71,
        terrain: 2048,
        water_bodies: 2,
        sea_dm: 606,
        core_box: (2084, 1550),
        core_hf: (1865, 1554),
    },
];

fn check(e: &Expect) {
    let Some(src) = source(e.level) else { return };
    let lv = read_level(&src).unwrap();
    let st = level_stats(&lv);
    let n = |k: &str| st[k].as_u64().unwrap() as usize;
    assert_eq!(n("placed_objects"), e.placed, "{} placed", e.level);
    assert_eq!(n("group_members"), e.members, "{} members", e.level);
    assert_eq!(n("collision_tris_all"), e.tris_all, "{} all triangles", e.level);
    assert_eq!(n("ai_bodies_intact_tris"), e.ai_intact, "{} h / c intact", e.level);
    assert_eq!(n("later_state_tris"), e.later, "{} later states", e.level);
    assert_eq!(
        n("destructible_instances"),
        e.dest_instances,
        "{} destructibles",
        e.level
    );
    assert_eq!(n("parts"), e.parts, "{} parts", e.level);
    assert_eq!(n("ruin_instances"), e.ruins, "{} ruins", e.level);
    assert_eq!(n("ladders"), e.ladders, "{} ladders", e.level);
    assert_eq!(
        st["terrain_size"].as_u64(),
        Some(u64::from(e.terrain)),
        "{} terrain",
        e.level
    );
    assert!(
        st["object_refs_from_partition"].as_bool().unwrap(),
        "{} object references",
        e.level
    );
    assert_eq!(st["blueprints_refused"].as_u64(), Some(0));
    assert_eq!(
        n("vehicle_blueprints_found"),
        n("vehicle_blueprints"),
        "{} vehicles",
        e.level
    );

    // the full scene: CW0's numbers again, through the format
    let (s, c) = build_scene(
        &lv,
        &Options {
            extent: Extent::Full,
            margin: 250.0,
        },
    );
    let dynamic = lv
        .objects
        .iter()
        .filter(|o| o.flags.as_ref().is_some_and(|f| f.dynamic))
        .count();
    assert_eq!(dynamic, e.dynamic, "{} dynamic props", e.level);
    assert_eq!(
        e.dest_instances + e.dynamic,
        e.cw0_dest_instances,
        "{} CW0's destructible instances",
        e.level
    );
    assert_eq!(c.dest_objects, e.dest_instances, "{} PART objects", e.level);
    assert_eq!(c.ruin_objects, e.ruins);
    assert_eq!(c.ladders, e.ladders);
    assert_eq!(c.water_bodies, e.water_bodies, "{} water bodies {:?}", e.level, c.water);
    assert_eq!(c.water[0].0, e.sea_dm, "{} sea height", e.level);
    assert!(
        c.spawners > 0 && c.seats >= c.spawners,
        "{} spawners {} seats {}",
        e.level,
        c.spawners,
        c.seats
    );
    assert_eq!(c.spawners_unresolved, 0);
    assert!(c.seeds[0] > 0 && c.seeds[2] > 0);
    let bytes = s.to_bytes();
    let v = SceneView::open(&bytes).unwrap();
    // every destructible piece points at a part of a PART object; the DICE outward winding kept (most pieces enclose
    // a positive volume in Frostbite's frame)
    assert!(
        v.pieces
            .iter()
            .filter(|p| p.kind == PieceKind::Destructible as u8)
            .all(|p| (p.part as usize) < v.parts.parts.len())
    );
    assert!(c.winding.0 > 20 * c.winding.1, "{} winding {:?}", e.level, c.winding);
    assert!(v.seeds.iter().any(|x| x.kind == SeedKind::VehicleSpawn as u8));

    // the core scene: CW0's core box (spawns and objective areas + 250 m, in NavKit's box), its terrain cropped
    let (bx, _) = bounds(&lv, &Options::default());
    // (CW0's table subtracts corners it printed rounded: within a metre)
    let (w, h) = (bx[2] - bx[0], bx[3] - bx[1]);
    assert!(
        (w - e.core_box.0 as f64).abs() <= 1.0 && (h - e.core_box.1 as f64).abs() <= 1.0,
        "{} core box {w} x {h}",
        e.level
    );
    let (s2, c2) = build_scene(&lv, &Options::default());
    assert_eq!(c2.hf_size, e.core_hf, "{} core terrain", e.level);
    SceneView::open(&s2.to_bytes()).unwrap();
}

#[test]
fn mp_005_atacama() {
    check(&LEVELS[0]);
}

#[test]
fn mp_002_valparaiso() {
    check(&LEVELS[1]);
}

#[test]
fn mp_006_arica_harbor() {
    check(&LEVELS[2]);
}
