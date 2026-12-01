//! Round NAV-FEAT's rules on made-up ground: the settings, a platform over the ground found as a floor with its
//! cause, a ladder link joining it, a riser too high, the side file's format.

#![allow(clippy::unwrap_used, reason = "made-up data")]

use super::*;
use crate::{Floats, LevelData};

fn level_of(nx: usize, nz: usize, start: Vec<usize>, y: Vec<f64>, keep: Vec<bool>, terrain: Vec<bool>) -> Level {
    let n = y.len();
    Level::new(LevelData {
        nx,
        nz,
        start,
        keep,
        y,
        gx: Floats::F64(vec![0.0; n]),
        gz: Floats::F64(vec![0.0; n]),
        stair: vec![false; n],
        terrain,
        pitch: 0.8,
        step: 0.28,
        link_step: 0.6,
    })
    .unwrap()
}

fn grid(nx: usize, nz: usize) -> GridInfo {
    GridInfo {
        nx,
        nz,
        min_x: 0.0,
        min_z: 0.0,
        pitch: 0.8,
    }
}

/// 12 x 12 columns of ground at 0 m, a 4 x 4 platform at 3 m over columns 4..8 (kept when `platform_kept`).
fn ground(platform_kept: bool) -> (Level, GridInfo, Vec<bool>) {
    let (nx, nz) = (12usize, 12usize);
    let mut start = vec![0usize];
    let (mut y, mut keep, mut terrain) = (Vec::new(), Vec::new(), Vec::new());
    for j in 0..nz {
        for i in 0..nx {
            y.push(0.0);
            keep.push(true);
            terrain.push(true);
            if (4..8).contains(&i) && (4..8).contains(&j) {
                y.push(3.0);
                keep.push(platform_kept);
                terrain.push(false);
            }
            start.push(y.len());
        }
    }
    let level = level_of(nx, nz, start, y, keep.clone(), terrain);
    (level, grid(nx, nz), keep)
}

fn ladder() -> Ladder {
    // against the platform's east side (x 5.6 - 6.4), from the ground to its deck
    Ladder {
        lo: [6.5, 0.0, 3.6],
        hi: [6.6, 3.2, 4.1],
    }
}

fn survey_of(level: &Level, grid: GridInfo, keep: &[bool], ladders: &[Ladder]) -> StageSurvey {
    let n = level.len();
    let ok = vec![true; n];
    let reasons = vec![0u8; n];
    survey(&SurveyIn {
        level,
        ok: &ok,
        reasons: &reasons,
        before_roof: keep,
        grid,
        ladders,
        ladder_ends: &[],
        objects: &[],
        only: None,
        skip: None,
        off: (0, 0),
        detailed: false,
    })
}

/// Route islands 0 .. n, island 0 the main one; `comps` maps the stage's ground components onto them.
fn islands_of(comps: &[(u32, usize)], n: usize) -> Islands {
    let mut map: BTreeMap<u32, BTreeSet<usize>> = BTreeMap::new();
    for &(c, s) in comps {
        map.entry(c).or_default().insert(s);
    }
    Islands {
        ids: (0..n as u32).collect(),
        pos: vec![[0.0; 3]; n],
        island: (0..n).collect(),
        main: 0,
        by_comp: [map, BTreeMap::new()],
        node_at: [HashMap::new(), HashMap::new()],
        sizes: vec![10; n],
    }
}

#[test]
fn features_are_off_unless_asked_for() {
    // the default is the build as before this round: NavKit's ladder edges, no side file, no report
    let f = Features::default();
    assert_eq!(f.ladder_links, LadderLinks::Legacy);
    assert!(f.ladder_edges() && !f.ladder_side());
    assert!(!f.surveys() && !f.side_file());
    assert_eq!(Features::from_name("off"), Some(Features::default()));
    let d = Features::from_name("dice").unwrap();
    assert!(!d.ladder_edges() && !d.surveys());
    let o = Features::from_name("opfor").unwrap();
    assert_eq!(o.ladder_links, LadderLinks::Graph);
    assert!(o.ladder_all_ground && o.doorways && o.breaches && o.report);
    let l = Features::from_name("ladders=side,report").unwrap();
    assert_eq!(l.ladder_links, LadderLinks::Side);
    assert!(l.report && !l.doorways);
    assert_eq!(Features::from_name("ladders=up"), None);
    assert!(Features::report_only().surveys() && !Features::report_only().side_file());
}

#[test]
fn a_platform_reached_only_by_ladder_is_a_floor_with_its_cause() {
    let (level, grid, keep) = ground(false);
    let sv = survey_of(&level, grid, &keep, &[ladder()]);
    // two floors: the platform (over ground) and the ground under it (under a roof)
    assert_eq!(sv.floors.len(), 2);
    let deck = sv.floors.iter().find(|f| f.y > 2.0).unwrap();
    assert_eq!(deck.cells, 16);
    assert!(deck.elevated > 0.99 && deck.roofed < 0.01);
    assert_eq!((deck.kept, deck.ok), (0, 16));
    assert_eq!(deck.ladders, vec![0]);
    let under = sv.floors.iter().find(|f| f.y < 1.0).unwrap();
    assert!(under.roofed > 0.99 && under.kept == 16);
    assert_eq!(sv.interior_cells, 16);
    // the ground is one component, the main island's
    let isl = islands_of(&[(0, 0)], 1);
    let mut u = Union::new(1);
    assert_eq!(verdict(under, &isl, &mut u), (true, true, String::new()));
    let (walk, lad, cause) = verdict(deck, &isl, &mut u);
    assert!(!walk && !lad);
    assert_eq!(cause, "ladder only (no ladder link)");
    // without the ladder nothing joins it
    let sv2 = survey_of(&level, grid, &keep, &[]);
    let deck2 = sv2.floors.iter().find(|f| f.y > 2.0).unwrap();
    assert_eq!(
        verdict(deck2, &isl, &mut u).2,
        "no access (no step, stair or ladder joins it)"
    );
}

#[test]
fn a_ladder_link_joins_the_platform_island() {
    let (level, grid, keep) = ground(true);
    let sv = survey_of(&level, grid, &keep, &[ladder()]);
    let deck = sv.floors.iter().find(|f| f.y > 2.0).unwrap();
    assert_eq!(deck.kept, 16);
    let c = *deck.comps.keys().next().unwrap();
    // the deck's own component is route island 1; the ladder joins it to the main island 0
    let ground_comp = *sv
        .floors
        .iter()
        .find(|f| f.y < 1.0)
        .unwrap()
        .comps
        .keys()
        .next()
        .unwrap();
    assert_ne!(c, ground_comp);
    let isl = islands_of(&[(ground_comp, 0), (c, 1)], 2);
    let mut u = Union::new(2);
    assert_eq!(verdict(deck, &isl, &mut u).2, "ladder only (no ladder link)");
    u.join(0, 1);
    assert_eq!(verdict(deck, &isl, &mut u), (false, true, "ladder only".into()));
}

#[test]
fn a_step_too_high_is_named() {
    // a floor raised 0.9 m (under a roof at 4.5 m) beside kept ground of the main component
    let (nx, nz) = (6usize, 4usize);
    let mut start = vec![0usize];
    let (mut y, mut keep) = (Vec::new(), Vec::new());
    for _j in 0..nz {
        for i in 0..nx {
            if i >= 3 {
                y.extend([0.9, 4.5]);
                keep.extend([false, false]);
            } else {
                y.push(0.0);
                keep.push(true);
            }
            start.push(y.len());
        }
    }
    let n = y.len();
    let level = level_of(nx, nz, start, y, keep.clone(), vec![false; n]);
    let sv = survey_of(&level, grid(nx, nz), &keep, &[]);
    let raised = sv.floors.iter().find(|f| (f.y - 0.9).abs() < 0.01).unwrap();
    let isl = islands_of(&[(0, 0)], 1);
    let mut u = Union::new(1);
    assert_eq!(verdict(raised, &isl, &mut u).2, "step height (0.90 m)");
}

#[test]
fn the_side_file_is_version_2_of_the_traversal_format() {
    let text = side_file(
        "mp_002",
        "pathdata.hpd",
        "abc",
        vec![Value::dict([("kind", Value::Str("ladder".into()))])],
    );
    let v = crate::pyjson::loads(&text).unwrap();
    assert_eq!(v.get("format").and_then(Value::as_str), Some("bfbc2-traversal"));
    assert_eq!(v.get("version").and_then(Value::as_int), Some(2));
    assert_eq!(v.get("pathdata_sha1").and_then(Value::as_str), Some("abc"));
    assert_eq!(v.get("links").and_then(Value::as_list).map(<[Value]>::len), Some(1));
}

/// A room (columns 0..3, a roof at 3 m) beside main ground (columns 6..10), with columns 3..6 between: floor the
/// capsule test refused (`opening`) or a wall (its steep foot and its top).
fn room(opening: bool) -> StageSurvey {
    let (nx, nz) = (10usize, 4usize);
    let mut start = vec![0usize];
    let (mut y, mut keep, mut why) = (Vec::new(), Vec::new(), Vec::new());
    for _j in 0..nz {
        for i in 0..nx {
            match i {
                0..=2 => {
                    y.extend([0.0, 3.0]);
                    keep.extend([false, false]);
                    why.extend([0u8, 0u8]);
                }
                3..=5 if opening => {
                    y.extend([0.0, 3.0]);
                    keep.extend([false, false]);
                    why.extend([WHY_CAPSULE, 0u8]);
                }
                3..=5 => {
                    // a wall: its foot's steep face 0.6 m up and its top
                    y.extend([0.6, 2.5]);
                    keep.extend([false, false]);
                    why.extend([WHY_SLOPE, WHY_SLOPE]);
                }
                _ => {
                    y.push(0.0);
                    keep.push(true);
                    why.push(0u8);
                }
            }
            start.push(y.len());
        }
    }
    let n = y.len();
    let level = level_of(nx, nz, start, y, keep.clone(), vec![false; n]);
    let ok: Vec<bool> = why.iter().map(|&w| w == 0).collect();
    survey(&SurveyIn {
        level: &level,
        ok: &ok,
        reasons: &why,
        before_roof: &keep,
        grid: grid(nx, nz),
        ladders: &[],
        ladder_ends: &[],
        objects: &[],
        only: None,
        skip: None,
        off: (0, 0),
        detailed: false,
    })
}

#[test]
fn a_refused_opening_is_told_from_a_wall() {
    let isl = islands_of(&[(0, 0)], 1);
    let mut u = Union::new(1);
    for (opening, cause) in [
        (true, "closed (a refused opening: capsule, slope or sill)"),
        (false, "closed (a wall between it and the network)"),
    ] {
        let sv = room(opening);
        let f = sv
            .floors
            .iter()
            .find(|f| f.y < 1.0 && f.roofed > 0.99 && f.bbox[0] < 1.0)
            .unwrap();
        assert_eq!(f.kept, 0);
        let w = f.walls.values().next().unwrap();
        assert_eq!(w.3, opening);
        assert_eq!(verdict(f, &isl, &mut u).2, cause);
    }
}
