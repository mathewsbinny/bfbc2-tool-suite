//! The bot navigation gate on causeway's infantry layer (round CW14; causeway `docs/05-plan.md` 5.2, the suite's
//! `spec/transforms/botmeasure.md`): a level's spawns routed to its objectives on a baked `.cwnav`, with the figures
//! of BOTM-GATE-3's format, so causeway's results sit beside NavKit's and DICE's files in one report and are gated by
//! the same one-way rule ([`bc2_navbuild::botmeasure::gate`]).
//!
//! What the figures mean on a navmesh (where NavKit's are a route-node graph):
//!
//! - **points**: the same as NavKit's (BOTM-PTS-1..4, BOTM-AIR-1..3: [`bc2_navbuild::botmeasure`]); Frostbite's Y-up
//!   positions turned Z-up as the scene turns them ([`crate::scene::zup`]).
//! - **join** (BOTM-RTE-1's reach): the start and goal snap to infantry polygons within 15 m in plan and 4 m in
//!   height of the points, as the run time snaps a request (`PlanOptions::snap_extent`): of the candidates, the
//!   nearest start / goal pair on one island. NavKit's join takes the nearest route node, but a closed room has no
//!   NavKit node while causeway meshes it as an island of its own (an M-COM in a shut storeroom), so the nearest
//!   polygon alone would count rooms, not routes. A point with no polygon in reach fails as NavKit's does.
//! - **route**: causeway's own query, as a bot gets it (`World::find_path`: HPA* over the abstract graph when the
//!   ends are tiles apart), its length the string-pulled 3-D path's. NavKit's length is its route-node chain's, so
//!   causeway's lengths and detours are shorter by construction (the funnel); the routes found are comparable as they
//!   are.
//! - **nodes / islands**: polygons and their connected groups as the run time connects them (shared edges, tile
//!   portals, usable off-mesh links: `World::island`); `islands_ge25` counts groups of 25 polygons or more. Polygons are not
//!   NavKit's route nodes (they are large on open ground), so these two are causeway's own scale.
//! - **main island**: the group with the largest area; `main_nodes_pct` its share of the polygons, `main_area_m2` its
//!   area; `walkable_area_m2` the polygons' plan area (whole m^2), `cells_0p8` that area in 0.8 m cells.
//! - **edges** and the one-way trap figures are left at 0 / out: the infantry mesh's connections are two-way.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bc2_navbuild::botmeasure::{self, MeshMeasures, Points, Routes};
use bc2_navbuild::pymath;
use causeway_runtime::{AgentClassId, AreaCosts, PlanOptions, QueryError, World};
use rayon::prelude::*;
use serde_json::{Value, json};

use crate::scene::{class, zup};

/// The join's reach in plan (m), BOTM-RTE-1.
pub const JOIN_XZ: f32 = 15.0;
/// The join's reach in height (m), BOTM-RTE-1.
pub const JOIN_Z: f32 = 4.0;
/// Snap candidates per end: every polygon within the join's reach, in practice (the planner pairs a start and a
/// goal candidate on one island, nearest first).
pub const JOIN_CANDIDATES: usize = 512;
/// Islands of this many polygons or more are large.
pub const LARGE_ISLAND_POLYS: usize = 25;
/// The mesh label causeway's figures carry in a report.
pub const LABEL: &str = "causeway";

const NO_START: &str = "no route node within 15 m of the start point";
const NO_END: &str = "no route node within 15 m of the end point";
const ISLANDS: &str = "the points are on different islands";
const NO_ROUTE: &str = "same island, but no route along the edges' directions";

fn median(v: &[f64]) -> Option<f64> {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => s.get(n / 2).copied(),
        _ => Some((s.get(n / 2 - 1)? + s.get(n / 2)?) / 2.0),
    }
}

/// BOTM-RTE-2 over (length or failure reason, straight distance) pairs.
fn summarise(outcomes: &[(Result<f64, &'static str>, f64)]) -> Routes {
    let mut fail_reasons = BTreeMap::new();
    let mut lens = Vec::new();
    let mut detours = Vec::new();
    for (o, s) in outcomes {
        match o {
            Ok(l) => {
                lens.push(*l);
                detours.push(*l / s.max(1.0));
            }
            Err(r) => *fail_reasons.entry((*r).to_owned()).or_insert(0) += 1,
        }
    }
    let n = outcomes.len();
    let med = median(&lens);
    let max = lens.iter().copied().reduce(f64::max);
    Routes {
        pairs: n,
        found: lens.len(),
        found_pct: (n > 0).then(|| pymath::round_to(100.0 * (lens.len() as f64 / n as f64), 2)),
        len_median_m: med.map(|m| pymath::round_to(m, 1)),
        detour_median: median(&detours).map(|d| pymath::round_to(d, 3)),
        run_s_median: med.map(|m| pymath::round_to(m / botmeasure::RUN_SPEED, 1)),
        sprint_s_median: med.map(|m| pymath::round_to(m / botmeasure::SPRINT_SPEED, 1)),
        run_s_max: max.map(|m| pymath::round_to(m / botmeasure::RUN_SPEED, 1)),
        fail_reasons,
    }
}

/// Per-route detail for the root-cause work: (from, to, outcome, length or 0).
pub type RouteDetail = (usize, usize, &'static str, f64);

/// One `.cwnav`'s measures for a level's points, with each route's outcome (spawn routes first, then advances).
///
/// # Errors
/// The file does not open or has no infantry class.
pub fn measure_nav(bytes: &[u8], points: &Points) -> Result<(MeshMeasures, Vec<RouteDetail>), String> {
    let w = World::load(bytes).map_err(|e| e.to_string())?;
    let cid = AgentClassId(class::INFANTRY);
    let class_info = w.class(cid).ok_or("no infantry class")?;
    // islands as the run time connects them (shared edges, tile portals, usable links), weighed by plan area
    let polys = w.polys(cid);
    let mut groups: BTreeMap<u32, (usize, u64)> = BTreeMap::new();
    let mut total_mm2 = 0u64;
    for &p in &polys {
        let area = (w.poly_area(p).unwrap_or(0.0) * 1e6).round() as u64;
        total_mm2 += area;
        if let Some(island) = w.island(p) {
            let entry = groups.entry(island).or_default();
            entry.0 += 1;
            entry.1 += area;
        }
    }
    let main = groups
        .values()
        .copied()
        .reduce(|a, b| if b.1 > a.1 { b } else { a })
        .unwrap_or_default();
    let n_polys = polys.len();
    drop(polys);
    let costs = AreaCosts::for_class(&class_info);
    let join = |p: [f64; 3]| w.nearest_in(cid, zup(p), [JOIN_XZ, JOIN_XZ, JOIN_Z]).ok();
    let sp: Vec<_> = points.spawns.iter().map(|s| (s.pos, join(s.pos))).collect();
    let ob: Vec<_> = points.objectives.iter().map(|o| (o.pos, join(o.pos))).collect();
    let opts = PlanOptions {
        snap_extent: [JOIN_XZ, JOIN_XZ, JOIN_Z],
        candidates: JOIN_CANDIDATES,
        ..PlanOptions::default()
    };
    let route = |a: &([f64; 3], Option<causeway_runtime::NavPoint>),
                 b: &([f64; 3], Option<causeway_runtime::NavPoint>)| {
        let straight = pymath::dist3((a.0[0], a.0[1], a.0[2]), (b.0[0], b.0[1], b.0[2]));
        let r = match (a.1, b.1) {
            (None, _) => Err(NO_START),
            (_, None) => Err(NO_END),
            _ => w
                .find_path_with(cid, zup(a.0), zup(b.0), &opts, costs)
                .map(|p| p.length())
                .map_err(|e| if e == QueryError::NoPath { ISLANDS } else { NO_ROUTE }),
        };
        (r, straight)
    };
    let run = |pairs: &[(usize, usize)], from: &[([f64; 3], Option<causeway_runtime::NavPoint>)], to: &[_]| {
        let out: Vec<_> = pairs
            .par_iter()
            .map(|&(a, b)| match (from.get(a), to.get(b)) {
                (Some(x), Some(y)) => route(x, y),
                _ => (Err(NO_START), 0.0),
            })
            .collect();
        let detail: Vec<RouteDetail> = pairs
            .iter()
            .zip(&out)
            .map(|(&(a, b), (r, _))| match r {
                Ok(l) => (a, b, "found", *l),
                Err(e) => (a, b, *e, 0.0),
            })
            .collect();
        (summarise(&out), detail)
    };
    let (s2o, mut detail) = run(&points.pairs(), &sp, &ob);
    let adv = points.advances();
    let advances = if adv.is_empty() {
        None
    } else {
        let (r, d) = run(&adv, &ob, &ob);
        detail.extend(d);
        Some(r)
    };
    let walk_m2 = total_mm2 / 1_000_000;
    let measures = MeshMeasures {
        nodes: n_polys,
        edges: 0,
        islands: groups.len(),
        islands_ge25: groups.values().filter(|g| g.0 >= LARGE_ISLAND_POLYS).count(),
        main_nodes_pct: if n_polys == 0 {
            0.0
        } else {
            pymath::round_to(100.0 * main.0 as f64 / n_polys as f64, 2)
        },
        cells_0p8: (total_mm2 as f64 / 1e6 / botmeasure::CELL_AREA) as usize,
        walkable_area_m2: walk_m2 as i64,
        main_area_m2: (main.1 / 1_000_000) as i64,
        spawn_to_objective: s2o,
        objective_to_next_stage: advances,
        one_way_trap_nodes: None,
        reach_from_main_nodes: None,
        file: String::new(),
        sha1: botmeasure::sha1_16(bytes),
        build: None,
    };
    Ok((measures, detail))
}

/// Sniper perches counted around an objective: within this many metres in plan.
pub const PERCH_RANGE_M: f32 = 150.0;

/// The tactical gate on a real level (round CW14; causeway `docs/05-plan.md` 5.2): per objective, the baked
/// infantry lanes from each spawn group (distinct lanes per (spawn group, objective); the gate wants at least 2) and
/// the valid sniper perches within [`PERCH_RANGE_M`] of the objective (the gate wants at least 1).
///
/// # Errors
/// The file does not open.
pub fn tactical_summary(bytes: &[u8]) -> Result<Value, String> {
    use causeway_format::tact::ROLE_SNIPER;
    use causeway_runtime::tact::{Tactical, VantageQuery};
    let w = World::load(bytes).map_err(|e| e.to_string())?;
    let Some(t) = Tactical::load(&w) else {
        return Ok(json!({"tact": false}));
    };
    let cid = AgentClassId(class::INFANTRY);
    // (spawn group, objective) -> lanes; objective -> its position (a lane's last point)
    let mut pairs: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    let mut obj_pos: BTreeMap<u32, [f32; 3]> = BTreeMap::new();
    for i in 0..t.lane_count() as u32 {
        let Some(l) = t.lane(i) else { continue };
        if l.lane.class != cid.0 {
            continue;
        }
        *pairs.entry((l.lane.spawn, l.lane.objective)).or_default() += 1;
        if let Some(p) = l.points.last() {
            obj_pos.entry(l.lane.objective).or_insert(p.0);
        }
    }
    let mut objectives = Vec::new();
    let (mut ok_lanes, mut ok_perch) = (0usize, 0usize);
    let mut out = Vec::new();
    for (&o, &pos) in &obj_pos {
        let per: Vec<usize> = pairs.iter().filter(|((_, ob), _)| *ob == o).map(|(_, &n)| n).collect();
        let q = VantageQuery {
            center: Some(pos),
            radius: PERCH_RANGE_M,
            role: ROLE_SNIPER,
            team: 0,
            objectives: Vec::new(),
        };
        t.vantage_points(&w, &q, &mut out);
        let lanes_ok = per.iter().any(|&n| n >= 2);
        ok_lanes += usize::from(lanes_ok);
        ok_perch += usize::from(!out.is_empty());
        objectives.push(json!({
            "objective_seed": o,
            "pos": pos,
            "spawn_groups": per.len(),
            "lanes_per_group": per,
            "sniper_perches_150m": out.len(),
            "best_perch_score": out.first().map(|v| v.score),
        }));
    }
    let two = pairs.values().filter(|&&n| n >= 2).count();
    Ok(json!({
        "tact": true,
        "lanes": t.lane_count(),
        "perches": t.perches().len(),
        "chokes": t.chokes().len(),
        "pairs": pairs.len(),
        "pairs_with_2_lanes": two,
        "objectives": obj_pos.len(),
        "objectives_with_2_lanes": ok_lanes,
        "objectives_with_sniper_perch": ok_perch,
        "per_objective": objectives,
    }))
}

/// The tactical figures the gate ratchets, per level: `{level: {"tactical": {objectives, objectives_with_2_lanes,
/// objectives_with_sniper_perch, pairs_with_2_lanes}}}` (the shape of `--detail`'s file without the routes).
pub const TACTICAL_COUNTS: [&str; 4] = [
    "objectives",
    "objectives_with_2_lanes",
    "objectives_with_sniper_perch",
    "pairs_with_2_lanes",
];

/// The tactical counts of `details` (`--detail`'s map), for `--tactical-out`.
#[must_use]
pub fn tactical_counts(details: &serde_json::Map<String, Value>) -> Value {
    let mut out = serde_json::Map::new();
    for (lv, d) in details {
        let Some(t) = d.get("tactical").filter(|t| t.is_object()) else {
            continue;
        };
        let c: serde_json::Map<String, Value> = TACTICAL_COUNTS
            .iter()
            .filter_map(|k| Some(((*k).to_owned(), t.get(*k)?.clone())))
            .collect();
        out.insert(lv.clone(), json!({ "tactical": c }));
    }
    Value::Object(out)
}

/// The tactical ratchet: every level of `baseline` (tactical counts, or a `--detail` file) measured now must keep its
/// objectives with two lanes and with a sniper perch; a level not measured now is reported as missing.
#[must_use]
pub fn tactical_gate(baseline: &Value, current: &serde_json::Map<String, Value>) -> (Vec<String>, Vec<String>) {
    let (mut losses, mut missing) = (Vec::new(), Vec::new());
    let Some(levels) = baseline.as_object() else {
        return (losses, missing);
    };
    for (lv, b) in levels {
        let Some(bt) = b.get("tactical").filter(|t| t.is_object()) else {
            continue;
        };
        let Some(ct) = current
            .get(lv)
            .and_then(|c| c.get("tactical"))
            .filter(|t| t.is_object())
        else {
            missing.push(lv.clone());
            continue;
        };
        for k in ["objectives_with_2_lanes", "objectives_with_sniper_perch"] {
            let (was, now) = (bt.get(k).and_then(Value::as_u64), ct.get(k).and_then(Value::as_u64));
            if let (Some(was), Some(now)) = (was, now)
                && now < was
            {
                losses.push(format!("{lv} {k}: {was} -> {now}"));
            }
        }
    }
    (losses, missing)
}

/// A measurement plan: `{"about", "generator", "levels": [{"name", "points": {"config" | "level_dir": path},
/// "cwnav": path, "meshes": {label: hpd path}, "reference": label, "build": {...BuildStats}}]}`; points and meshes
/// relative to `base`, `cwnav` relative to `bakes`, unless absolute.
#[derive(Debug, Clone)]
pub struct PlanLevel {
    /// Report name.
    pub name: String,
    /// Points: a stock-MP configuration (`true`) or a level folder.
    pub points: (bool, PathBuf),
    /// causeway's file.
    pub cwnav: Option<PathBuf>,
    /// Other path-data files (NavKit's, DICE's) by label.
    pub meshes: Vec<(String, PathBuf)>,
    /// The parity reference's label.
    pub reference: Option<String>,
    /// causeway's build record.
    pub build: Option<Value>,
}

fn rel(base: &Path, p: &str) -> PathBuf {
    let q = PathBuf::from(p);
    if q.is_absolute() { q } else { base.join(q) }
}

/// Read a plan.
///
/// # Errors
/// A level without a name or points.
pub fn read_plan(plan: &Value, base: &Path, bakes: &Path) -> Result<Vec<PlanLevel>, String> {
    let mut out = Vec::new();
    for l in plan.get("levels").and_then(Value::as_array).ok_or("plan: no levels")? {
        let name = l
            .get("name")
            .and_then(Value::as_str)
            .ok_or("plan: a level without a name")?
            .to_owned();
        let pts = l.get("points").ok_or_else(|| format!("{name}: no points"))?;
        let points = if let Some(c) = pts.get("config").and_then(Value::as_str) {
            (true, rel(base, c))
        } else {
            (
                false,
                rel(
                    base,
                    pts.get("level_dir")
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("{name}: points"))?,
                ),
            )
        };
        let meshes = l.get("meshes").and_then(Value::as_object).map_or_else(Vec::new, |m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), rel(base, v.as_str()?))))
                .collect()
        });
        out.push(PlanLevel {
            name,
            points,
            cwnav: l.get("cwnav").and_then(Value::as_str).map(|p| rel(bakes, p)),
            meshes,
            reference: l.get("reference").and_then(Value::as_str).map(str::to_owned),
            build: l.get("build").cloned(),
        });
    }
    Ok(out)
}

/// A plan level's points.
///
/// # Errors
/// The points file missing or unreadable.
pub fn plan_points(l: &PlanLevel) -> Result<Points, String> {
    let (config, p) = &l.points;
    let file = if *config {
        Some(p.clone())
    } else {
        botmeasure::level_xml(p)
    }
    .filter(|f| f.is_file())
    .ok_or_else(|| format!("{}: no points file at {}", l.name, p.display()))?;
    let data = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let source = file
        .file_name()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    if *config {
        let v: Value = serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", file.display()))?;
        botmeasure::points_from_config(&v, &source)
    } else {
        Ok(botmeasure::points_from_level_xml(
            &String::from_utf8_lossy(&data),
            &source,
        ))
    }
}

/// One plan level measured: its report (causeway and every other file) and causeway's per-route detail.
///
/// # Errors
/// A file that does not read.
pub fn measure_level(l: &PlanLevel) -> Result<(botmeasure::LevelReport, Vec<RouteDetail>), String> {
    let points = plan_points(l)?;
    let mut meshes = Vec::new();
    let mut detail = Vec::new();
    if let Some(p) = &l.cwnav {
        let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let (mut m, d) = measure_nav(&bytes, &points)?;
        m.file = botmeasure::file_label(p);
        if let Some(b) = &l.build {
            m.build = serde_json::from_value(b.clone()).ok();
        }
        meshes.push((LABEL.to_owned(), m));
        detail = d;
    }
    for (label, p) in &l.meshes {
        let data = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let nav = bc2_navbuild::navdata::load(p, None).map_err(|e| format!("{}: {e}", p.display()))?;
        let mut m = botmeasure::measure(&nav, &points);
        m.file = botmeasure::file_label(p);
        m.sha1 = botmeasure::sha1_16(&data);
        meshes.push((label.clone(), m));
    }
    let rep = botmeasure::level_report(&points, meshes, l.reference.as_deref());
    Ok((rep, detail))
}

/// The per-route detail as JSON rows, with the points' positions (for the root-cause work).
#[must_use]
pub fn detail_json(points: &Points, detail: &[RouteDetail]) -> Value {
    let n_pairs = points.pairs().len();
    let rows: Vec<Value> = detail
        .iter()
        .enumerate()
        .filter(|(_, d)| d.2 != "found")
        .map(|(k, &(a, b, why, _))| {
            let (from, to) = if k < n_pairs {
                (
                    points.spawns.get(a).map(|s| s.pos),
                    points.objectives.get(b).map(|o| o.pos),
                )
            } else {
                (
                    points.objectives.get(a).map(|o| o.pos),
                    points.objectives.get(b).map(|o| o.pos),
                )
            };
            json!({"kind": if k < n_pairs { "spawn" } else { "advance" }, "from": a, "to": b, "why": why,
                   "from_pos": from, "to_pos": to,
                   "from_id": if k < n_pairs { points.spawns.get(a).map(|s| s.id.clone()) } else { None },
                   "to_key": points.objectives.get(b).map(|o| o.key.clone())})
        })
        .collect();
    Value::Array(rows)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn summary_rounds_like_botmeasure() {
        let r = summarise(&[(Ok(10.0), 5.0), (Ok(30.0), 30.0), (Err(ISLANDS), 3.0), (Ok(20.0), 0.5)]);
        assert_eq!(r.pairs, 4);
        assert_eq!(r.found, 3);
        assert_eq!(r.found_pct, Some(75.0));
        assert_eq!(r.len_median_m, Some(20.0));
        // detours 2.0, 1.0, 20.0 (straight at least 1 m) -> median 2.0
        assert_eq!(r.detour_median, Some(2.0));
        assert_eq!(r.run_s_max, Some(8.6));
        assert_eq!(r.fail_reasons.get(ISLANDS), Some(&1));
    }

    #[test]
    fn tactical_gate_finds_a_lost_lane() {
        let mut cur = serde_json::Map::new();
        cur.insert(
            "a".into(),
            json!({"tactical": {"objectives": 2, "objectives_with_2_lanes": 1,
            "objectives_with_sniper_perch": 2, "pairs_with_2_lanes": 5, "per_objective": []}}),
        );
        let base = tactical_counts(&cur);
        assert_eq!(base["a"]["tactical"].as_object().unwrap().len(), 4);
        assert_eq!(tactical_gate(&base, &cur).0, Vec::<String>::new());
        let mut worse = cur.clone();
        worse["a"]["tactical"]["objectives_with_2_lanes"] = json!(0);
        let (l, m) = tactical_gate(&base, &worse);
        assert_eq!(l, vec!["a objectives_with_2_lanes: 1 -> 0".to_owned()]);
        assert_eq!(m, Vec::<String>::new());
        assert_eq!(
            tactical_gate(&json!({"b": {"tactical": {}}}), &cur).1,
            vec!["b".to_owned()]
        );
    }

    #[test]
    fn plan_paths_are_relative_to_root_and_bakes() {
        let v = json!({"levels": [{"name": "a", "points": {"config": "c.json"}, "cwnav": "x/a.cwnav",
                                    "meshes": {"navkit": "/abs/p.hpd"}, "reference": "navkit"}]});
        let p = read_plan(&v, Path::new("base"), Path::new("bakes")).unwrap();
        assert_eq!(p[0].points, (true, Path::new("base").join("c.json")));
        assert_eq!(
            p[0].cwnav.as_deref(),
            Some(Path::new("bakes").join("x/a.cwnav").as_path())
        );
        assert_eq!(p[0].reference.as_deref(), Some("navkit"));
    }
}
