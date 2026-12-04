//! `bfbc2 navvehicle <info|build|compare|parity> ...`: NavKit's `tools\navvehicle.py` command line
//! over `bc2_navbuild::vehicle`.

#![allow(
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::too_many_lines,
    reason = "port of navvehicle.py CLI"
)]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use bc2_formats::{hpd, kymesh};
use bc2_navbuild::build::{self, read_tris_npy};
use bc2_navbuild::graphfile::SectorGraph;
use bc2_navbuild::inputs;
use bc2_navbuild::measures::{self, DiffCfg, Graph, Sector};
use bc2_navbuild::navfeat;
use bc2_navbuild::pyjson::Value;
use bc2_navbuild::stage::Log;
use bc2_navbuild::vehicle::{
    self, CLEARANCE, FloodMode, MAX_WATER_DEPTH, ROAD_STEP, SEED_DY, SEED_REACH, SLOPE_MAX, STEP_MAX, VehicleMeasures,
};
use bc2_navbuild::walk::Samples;

use super::pycommon::find_opfor;
use crate::navshared::hpdcheck;
use crate::navshared::parityrow::level_xml;
use crate::pyfmt::docstring;
use crate::pyproc::{Fail, Py, PyResult, read_file};

const SOURCE: &str = r#""""NavKit: vehicle path data - the land-vehicle `pathdata.hpd` (pathfinding type \"Vehicle\", spec 2.1 / 2.2).

BC2 ships two Kynapse data sets per level: `ai\\levels\\<level>\\infantry\\pathdata.hpd` and `...\\vehicle\\pathdata.hpd`.
The vehicle file has the infantry file's format exactly (header, sector table, route graph, runtime mesh - spec 4);
only the build settings differ (DICE's `AI/Pathfinding/Vehicles`): pitch 1 m, resolution 0.02, entity radius 2.5 m,
entity height 4 m, DistEdgeMax 50 m. This module builds it as its own file, reusing NavKit's infantry pipeline
(the Rust stage, bc2_navbuild::stage: sectors, tiles, areas, portals, border portals, neighbour links, route
graph, D / F detail) on a
vehicle walkability grid:

  1. the in-game samples (0.8 m, navkit.py sample) are measured for vehicles: the slope of each surface, the
     horizontal distance to the nearest obstacle a 4 m cylinder would touch (collision rising more than StepMax 0.4
     m and at most EntityHeight 4 m above the surface's local ground plane; objects with ExcludeFromPathfinding -
     fences, palm trees, sandbags - are crushed and do not count, DICE's `UseExclusions`), ForbidPathfinding
     surfaces (rocks, cliffs) are not ground;
  2. resampled onto the 1 m grid at whole metres (outlines at k + 0.5 m, as in DICE's vehicle files);
  3. walkable = slope <= SLOPE_MAX, no obstacle within CLEARANCE, not more than MAX_WATER_DEPTH under water;
  4. seeded from the level's land-vehicle spawn points (VehicleSpawnEntityData whose vehicle is not an aircraft,
     boat or fixed weapon) and flooded with the vehicle step rule (StepMax 0.4 m relative to the ground plane);
     only ground reached from a seed is kept (DICE's `VehicleSeeds`);
  5. optionally limited to a sector set (DICE builds vehicle data only in chosen sectors - spec 2.1; for parity the
     reference file's own sectors, `--sectors reference`);
  6. the stage with the vehicle settings (pitch 1, 50-sample tiles, radius 2.5, nodes 2 m over the ground,
     area height range ground .. ground + 3.2 m, route edges up to 50 m), written as the infantry build writes it.

Usage:
  navvehicle.py info <pathdata.hpd> ...                 vehicle-file summary (sectors, areas, nodes, settings)
  navvehicle.py build <level> [--out <file>] [--sectors reference|all|<hex,...>] [--root <folder>]
                                                       [--seeds land|land+static|all] [--no-detail]
  navvehicle.py compare <reference.hpd> <candidate.hpd>  parity: ground, extra ground, areas, bounds, graph, islands
  navvehicle.py parity [--levels a,b] [--root <folder>] [--save <name>]
                                                       build + compare on every level with DICE vehicle data and samples

Output goes to the root's work\\navvehicle\\<level>\\pathdata.hpd (never into the game folder).
Integration into navkit.py (planned, see README \"Vehicle path data\"). The Rust stage takes the ready walkability
grid (surfaces, keep, gradients) and the vehicle settings (vehicle_settings: overrides of the build's Rust defaults) -
stage_on_grid.""""#;

struct PyLog<'a>(Option<&'a mut Py>);

impl Log for PyLog<'_> {
    fn line(&mut self, msg: &str) {
        if let Some(py) = self.0.as_deref_mut() {
            let _ = py.print(&format!("  {msg}"));
        }
    }
    fn seconds(&self) -> f64 {
        0.0
    }
}

fn opt_arg<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].as_str())
}

fn file_offsets(data: &[u8]) -> Option<(i64, i64)> {
    let f = hpd::parse(data).ok()?;
    let mut counts: HashMap<(i64, i64), usize> = HashMap::new();
    for s in &f.sectors {
        let x = i64::from(s.id >> 8);
        let y = i64::from(s.id & 0xFF);
        let b = s.bounds;
        let ox = ((f64::from(b[0]) + f64::from(b[1])) / 200.0).floor() as i64 - x;
        let oz = ((f64::from(b[4]) + f64::from(b[5])) / 200.0).floor() as i64 - y;
        *counts.entry((ox, oz)).or_insert(0) += 1;
    }
    counts.into_iter().max_by_key(|&(_, n)| n).map(|(k, _)| k)
}

fn reference_sectors(data: &[u8], xoff: i64, zoff: i64) -> Option<HashSet<(i64, i64)>> {
    let f = hpd::parse(data).ok()?;
    let (own_x, own_z) = file_offsets(data)?;
    let mut out = HashSet::new();
    for s in &f.sectors {
        let x = i64::from(s.id >> 8) + own_x - xoff;
        let y = i64::from(s.id & 0xFF) + own_z - zoff;
        out.insert((x, y));
    }
    Some(out)
}

fn samples_of(root: &Path, lv: &str) -> Option<PathBuf> {
    for suffix in ["_navkit.bin", "_full.bin"] {
        let p = bc2_gamefs::game::work_dir(root)
            .join("navsample")
            .join(format!("{lv}{suffix}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn reference_of(root: &Path, lv: &str) -> Option<PathBuf> {
    let p = bc2_gamefs::game::game_dir(root)
        .join("Output")
        .join("win32")
        .join("ai")
        .join("levels")
        .join(lv)
        .join("vehicle")
        .join("pathdata.hpd");
    p.is_file().then_some(p)
}

fn info_json(path: &str) -> PyResult<String> {
    let data = read_file(path)?;
    let f = hpd::parse(&data).map_err(|_| Fail::Python)?;
    let mut pitch: BTreeMap<String, usize> = BTreeMap::new();
    let mut res: BTreeMap<String, usize> = BTreeMap::new();
    let mut rad: BTreeMap<String, usize> = BTreeMap::new();
    let mut tiles: BTreeMap<String, usize> = BTreeMap::new();
    let (mut areas, mut portals, mut border_portals, mut d_lines, mut f_cells) = (0usize, 0, 0, 0, 0);
    let (mut nodes, mut edges, mut border_copies) = (0usize, 0, 0);
    let mut first_vals: BTreeSet<i64> = BTreeSet::new();
    for s in &f.sectors {
        let m = kymesh::parse(s.mesh).map_err(|_| Fail::Python)?;
        *pitch.entry(format!("{}", m.pitch)).or_insert(0) += 1;
        *res.entry(format!("{}", (f64::from(m.resolution) * 10000.0).round() / 10000.0))
            .or_insert(0) += 1;
        *rad.entry(format!("{}", m.radius)).or_insert(0) += 1;
        *tiles.entry(format!("{}x{}", m.tiles_x, m.tiles_z)).or_insert(0) += 1;
        areas += m.areas.len();
        for a in &m.areas {
            portals += a.portals.len();
            border_portals += a.border_portals.len();
            d_lines += a.d_lines.len();
            f_cells += a.cells.len();
        }
        nodes += s.nodes.len();
        edges += s.edges.len();
        border_copies += s.nodes.iter().filter(|n| (n.id & 0x8000_0000) != 0).count();
        if let Some(n0) = s.nodes.first() {
            first_vals.insert((f64::from(n0.value) * 100.0).round() as i64);
        }
    }
    let offs = file_offsets(&data).map_or_else(|| "null".into(), |(x, z)| format!("[{x}, {z}]"));
    let dist_edge: Vec<String> = first_vals
        .into_iter()
        .map(|v| format!("{}", v as f64 / 100.0))
        .collect();
    let map_str = |m: &BTreeMap<String, usize>| -> String {
        let items: Vec<String> = m.iter().map(|(k, v)| format!("\"{k}\": {v}")).collect();
        format!("{{{}}}", items.join(", "))
    };
    Ok(format!(
        "{{\n \"path\": {:?},\n \"sectors\": {},\n \"offsets\": {offs},\n \"pitch\": {},\n \"resolution\": {},\n \"radius\": {},\n \"tiles\": {},\n \"dist_edge_max\": [{}],\n \"areas\": {areas},\n \"portals\": {portals},\n \"border_portals\": {border_portals},\n \"d_lines\": {d_lines},\n \"f_cells\": {f_cells},\n \"nodes\": {nodes},\n \"edges\": {edges},\n \"border_node_copies\": {border_copies}\n}}",
        path,
        f.sectors.len(),
        map_str(&pitch),
        map_str(&res),
        map_str(&rad),
        map_str(&tiles),
        dist_edge.join(", "),
    ))
}

fn build_cmd(mut py: Option<&mut Py>, args: &[String]) -> PyResult<i32> {
    if args.len() < 2 {
        if let Some(p) = py {
            p.print(&docstring(SOURCE))?;
        }
        return Ok(1);
    }
    let lv = args[1].to_ascii_lowercase();
    let root_str = find_opfor(opt_arg(args, "--root"), "RuntimeError")?;
    let root = Path::new(&root_str);
    let sp = samples_of(root, &lv).ok_or(Fail::Python)?;
    let ref_path = reference_of(root, &lv);
    let (xoff, zoff) = if let Some(ref p) = ref_path {
        let data = std::fs::read(p).map_err(|_| Fail::Python)?;
        file_offsets(&data).ok_or(Fail::Python)?
    } else {
        let nav_json = bc2_gamefs::game::work_dir(root)
            .join("navkit")
            .join(&lv)
            .join("navkit.json");
        let txt = std::fs::read_to_string(&nav_json).map_err(|_| Fail::Python)?;
        let get_i64 = |key: &str| -> Option<i64> {
            let pat = format!("\"{key}\"");
            let i = txt.find(&pat)? + pat.len();
            let rest = txt[i..].trim_start().strip_prefix(':')?.trim_start();
            let end = rest
                .find(|c: char| !c.is_ascii_digit() && c != '-')
                .unwrap_or(rest.len());
            rest[..end].parse().ok()
        };
        (
            get_i64("xoff").ok_or(Fail::Python)?,
            get_i64("zoff").ok_or(Fail::Python)?,
        )
    };

    let lv_dir = bc2_gamefs::game::work_dir(root).join("levels").join(&lv);
    let load_tris = |name: &str| {
        let p = lv_dir.join(name);
        if p.is_file() {
            read_tris_npy(&p).ok().flatten()
        } else {
            None
        }
    };
    let (s8, _) = Samples::load(&sp).map_err(|_| Fail::Python)?;
    let water = inputs::level_water(&root_str, &lv, &|_| 1).ok().flatten();
    let water_ref = water.as_ref().map(|(v, t)| (v.as_slice(), t.as_slice()));
    let (s1, m) = vehicle::vehicle_grid(
        &s8,
        load_tris("forbid_tris.npy").as_ref(),
        load_tris("exclude_tris.npy").as_ref(),
        load_tris("dynamic_tris.npy").as_ref(),
        water_ref,
    )
    .map_err(|_| Fail::Python)?;
    let xml_path = level_xml(&root_str, &lv)
        .map_err(|_| Fail::Python)?
        .ok_or(Fail::Python)?;
    let xml = std::fs::read_to_string(&xml_path).map_err(|_| Fail::Python)?;
    let seeds_kind: Vec<&str> = opt_arg(args, "--seeds").unwrap_or("land").split('+').collect();
    let spawns = vehicle::vehicle_spawns(&xml);
    let mut pts: Vec<[f64; 3]> = spawns
        .iter()
        .filter(|sp_| seeds_kind.contains(&sp_.kind) || seeds_kind.contains(&"all"))
        .map(|sp_| sp_.pos)
        .collect();
    let roads = vehicle::road_points(&xml, ROAD_STEP);
    let n_spawn_pts = pts.len();
    pts.extend_from_slice(&roads);

    let legacy = args.iter().any(|a| a == "--legacy") || std::env::var_os("BFBC2_LEGACY_NAVBUILD").is_some();
    let vclass = opt_arg(args, "--class").and_then(vehicle::Ww2VehicleClass::by_name);
    let slope_max = vclass.map_or(SLOPE_MAX as f32, |c| c.slope_max_deg as f32);
    let water_max = vclass.map_or(MAX_WATER_DEPTH as f32, |c| c.max_water_depth_m as f32);
    let step_max = vclass.map_or(STEP_MAX, |c| c.step_max_m);
    let base_clearance = opt_arg(args, "--clearance")
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or_else(|| vclass.map_or(CLEARANCE as f32, |c| c.radius_m as f32));
    let mut cand = vehicle::candidates(&m, slope_max, base_clearance, water_max);

    // Road-aware clearance for k-navbuild: keep strict `base_clearance` (2.5 m) off-road so vehicles
    // never squeeze through tight building alleys, while relaxing clearance to 2.25 m and slope to
    // 28° along marked `TerrainSplineData` roads to compensate for 0.8 m -> 1.0 m grid quantization.
    if !legacy && opt_arg(args, "--clearance").is_none() && vclass.is_none() && !roads.is_empty() {
        let mut road_cols: HashMap<(i64, i64), Vec<f64>> = HashMap::new();
        for p in &roads {
            let ci = ((p[0] - s1.min_x) / s1.pitch).round() as i64;
            let cj = ((p[2] - s1.min_z) / s1.pitch).round() as i64;
            for di in -3..=3 {
                for dj in -3..=3 {
                    if di * di + dj * dj <= 9 {
                        road_cols.entry((ci + di, cj + dj)).or_default().push(p[1]);
                    }
                }
            }
        }
        let road_clear = base_clearance.min(2.25);
        let road_slope = slope_max.max(28.0);
        for c in 0..s1.nx * s1.nz {
            let ci = (c % s1.nx) as i64;
            let cj = (c / s1.nx) as i64;
            let Some(rys) = road_cols.get(&(ci, cj)) else {
                continue;
            };
            let (Some(&a), Some(&b)) = (s1.start.get(c), s1.start.get(c + 1)) else {
                continue;
            };
            for k in a..b {
                if cand.get(k).copied().unwrap_or(true) {
                    continue;
                }
                let y = s1.y.get(k).copied().unwrap_or(f64::NAN);
                if !rys.iter().any(|&ry| (y - ry).abs() <= 2.5) {
                    continue;
                }
                let ok = !m.forbid.get(k).copied().unwrap_or(true)
                    && m.slope.get(k).copied().unwrap_or(99.0) <= road_slope
                    && m.clear.get(k).copied().unwrap_or(0.0) >= road_clear
                    && m.depth.get(k).copied().unwrap_or(99.0) <= water_max;
                if ok && let Some(slot) = cand.get_mut(k) {
                    *slot = true;
                }
            }
        }
    }

    let sec_opt = opt_arg(args, "--sectors").unwrap_or("reference");
    if sec_opt == "reference" {
        if let Some(ref p) = ref_path {
            let data = std::fs::read(p).map_err(|_| Fail::Python)?;
            if let Some(secs) = reference_sectors(&data, xoff, zoff) {
                let mask = vehicle::in_sectors(&s1, &secs, xoff, zoff);
                for (c, in_s) in cand.iter_mut().zip(mask) {
                    *c &= in_s;
                }
            }
        }
    } else if sec_opt != "all" {
        let mut secs = HashSet::new();
        for h in sec_opt.split(',').filter(|s| !s.is_empty()) {
            let v = u32::from_str_radix(h.trim_start_matches("0x").trim_start_matches("0X"), 16)
                .map_err(|_| Fail::Python)?;
            secs.insert((i64::from((v >> 8) & 0xFF), i64::from(v & 0xFF)));
        }
        let mask = vehicle::in_sectors(&s1, &secs, xoff, zoff);
        for (c, in_s) in cand.iter_mut().zip(mask) {
            *c &= in_s;
        }
    }

    let seed_opts = vehicle::seed_surfaces(&s1, &cand, &pts, SEED_REACH, SEED_DY);
    let seeds: Vec<usize> = seed_opts.iter().flatten().copied().collect();
    let (gx, gz) = vehicle::gradients_f32(&s1);
    let default_flood = if sec_opt == "all" { "level" } else { "sector" };
    let flood_mode = match opt_arg(args, "--flood").unwrap_or(default_flood) {
        "level" => FloodMode::Level,
        "seeded" => FloodMode::Seeded,
        _ => FloodMode::Sector,
    };
    let keep = vehicle::flood_per_sector(&s1, &cand, &seeds, step_max, &gx, &gz, flood_mode);
    let kept = keep.iter().filter(|&&b| b).count();
    if kept == 0 {
        return Err(Fail::Python);
    }

    let out_path = opt_arg(args, "--out").map_or_else(
        || {
            bc2_gamefs::game::work_dir(root)
                .join("navvehicle")
                .join(&lv)
                .join("pathdata.hpd")
        },
        PathBuf::from,
    );
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let detail = args.iter().any(|a| a == "--no-detail").then_some(false);
    let clock = build::clock_words(2026, 12, 1, 0, 0, 0);
    let (data, report, k_graphs) = {
        let mut log = PyLog(py.as_deref_mut());
        if legacy {
            let (d, r) =
                vehicle::build_vehicle_hpd(&s1, keep, xoff, zoff, detail, clock, &mut log).map_err(|_| Fail::Python)?;
            (d, r, None)
        } else {
            let mut vcfg = k_navbuild::KynapseConfig::vehicle();
            vcfg.edge_radius = f64::from(base_clearance);
            vcfg.step_max = step_max;
            vcfg.ground_slope_max = f64::from(slope_max);
            let (d, r, g) = k_navbuild::build_1m_domain_hpd(&s1, keep, xoff, zoff, &vcfg, clock, "vehicle", &mut log)
                .map_err(|_| Fail::Python)?;
            (d, r, Some(g))
        }
    };
    std::fs::write(&out_path, &data).map_err(|_| Fail::Python)?;
    if let Some(ref graphs) = k_graphs
        && !args.iter().any(|a| a == "--no-traversal")
    {
        write_vehicle_traversal(&lv, &out_path, &data, graphs, &roads, &s1, &m, water_max);
    }
    if let Some(p) = py {
        p.print(&format!(
            "{{\"surfaces_08\": {}, \"surfaces_1m\": {}, \"spawns\": {}, \"seed_points\": {}, \"road_points\": {}, \"seeded\": {}, \"candidates\": {}, \"kept\": {}, \"sectors\": {}, \"nodes\": {}, \"edges\": {}, \"bytes\": {}}}",
            s8.y.len(),
            s1.y.len(),
            spawns.len(),
            n_spawn_pts,
            roads.len(),
            seeds.len(),
            cand.iter().filter(|&&b| b).count(),
            kept,
            report.sectors,
            report.nodes,
            report.edges,
            report.bytes,
        ))?;
    }
    Ok(0)
}

#[derive(Debug, Clone, Default)]
struct VehMetrics {
    sectors_ref: usize,
    sectors_cand: usize,
    ground: f64,
    extra: f64,
    areas_same: f64,
    nodes_paired: f64,
    edges_paired: f64,
    connect: f64,
    over: f64,
    runtime: f64,
    d_cand: usize,
    f_cand: usize,
    problems: usize,
}

fn uf_find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

type GraphComps = (Vec<(u32, [f64; 3])>, HashMap<u32, usize>);

fn graph_components(f: &hpd::HpdFile<'_>, runtime_only: bool) -> GraphComps {
    let owned: HashSet<u32> = if runtime_only {
        f.sectors
            .iter()
            .flat_map(|s| &s.nodes)
            .filter(|n| (n.id & 0x8000_0000) == 0 || (n.c & 0x10000) == 0)
            .map(|n| n.id)
            .collect()
    } else {
        HashSet::new()
    };
    let mut index: HashMap<u32, usize> = HashMap::new();
    let mut parent: Vec<usize> = Vec::new();
    let mut nodes: Vec<(u32, [f64; 3])> = Vec::new();
    let mut intern = |id: u32, pos: [f64; 3], parent: &mut Vec<usize>, nodes: &mut Vec<(u32, [f64; 3])>| -> usize {
        let m = id & 0x7FFF_FFFF;
        *index.entry(m).or_insert_with(|| {
            let idx = parent.len();
            parent.push(idx);
            nodes.push((m, pos));
            idx
        })
    };
    for s in &f.sectors {
        for n in &s.nodes {
            intern(n.id, n.pos.map(f64::from), &mut parent, &mut nodes);
        }
        for e in &s.edges {
            let (Some(a), Some(b)) = (s.nodes.get(e.src as usize), s.nodes.get(e.dst as usize)) else {
                continue;
            };
            if runtime_only && !owned.contains(&b.id) {
                continue;
            }
            let ia = intern(a.id, a.pos.map(f64::from), &mut parent, &mut nodes);
            let ib = intern(b.id, b.pos.map(f64::from), &mut parent, &mut nodes);
            let (ra, rb) = (uf_find(&mut parent, ia), uf_find(&mut parent, ib));
            if ra != rb {
                parent[ra] = rb;
            }
        }
    }
    let mut group: HashMap<u32, usize> = HashMap::new();
    for &(id, _) in &nodes {
        let r = uf_find(&mut parent, index[&id]);
        group.insert(id, r);
    }
    (nodes, group)
}

fn island_metrics(rf: &hpd::HpdFile<'_>, cf: &hpd::HpdFile<'_>, runtime_only: bool) -> (f64, f64) {
    const NEAR_XZ: f64 = 5.0;
    const NEAR_DY: f64 = 2.0;
    let (rn, rg) = graph_components(rf, runtime_only);
    let (cn, cg) = graph_components(cf, runtime_only);
    let cell = |v: f64| (v / NEAR_XZ).floor() as i64;
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (k, &(_, p)) in cn.iter().enumerate() {
        grid.entry((cell(p[0]), cell(p[2]))).or_default().push(k);
    }
    let mut table: BTreeMap<(usize, usize), i128> = BTreeMap::new();
    for &(rid, p) in &rn {
        let (cx, cz) = (cell(p[0]), cell(p[2]));
        let mut best: Option<(usize, f64)> = None;
        for dx in -1..=1 {
            for dz in -1..=1 {
                for &k in grid.get(&(cx + dx, cz + dz)).map_or(&[][..], Vec::as_slice) {
                    let q = cn[k].1;
                    if (q[1] - p[1]).abs() > NEAR_DY {
                        continue;
                    }
                    let d2 = (q[0] - p[0]).powi(2) + (q[2] - p[2]).powi(2);
                    if d2 <= NEAR_XZ * NEAR_XZ && best.is_none_or(|b| d2 < b.1) {
                        best = Some((k, d2));
                    }
                }
            }
        }
        if let Some((k, _)) = best {
            *table.entry((rg[&rid], cg[&cn[k].0])).or_default() += 1;
        }
    }
    let (mut by_ref, mut by_cand): (HashMap<usize, i128>, HashMap<usize, i128>) = (HashMap::new(), HashMap::new());
    for (&(gr, gc), &n) in &table {
        *by_ref.entry(gr).or_default() += n;
        *by_cand.entry(gc).or_default() += n;
    }
    let pairs = |n: i128| n * (n - 1) / 2;
    let both: i128 = table.values().map(|&n| pairs(n)).sum();
    let ref_pairs: i128 = by_ref.values().map(|&n| pairs(n)).sum();
    let cand_pairs: i128 = by_cand.values().map(|&n| pairs(n)).sum();
    let conn = if ref_pairs > 0 {
        100.0 * both as f64 / ref_pairs as f64
    } else {
        100.0
    };
    let over = if cand_pairs > 0 {
        100.0 * (cand_pairs - both) as f64 / cand_pairs as f64
    } else {
        0.0
    };
    (conn, over)
}

fn compare_files(ref_path: &str, cand_path: &str) -> PyResult<VehMetrics> {
    let ref_data = read_file(ref_path)?;
    let cand_data = read_file(cand_path)?;
    let rf = hpd::parse(&ref_data).map_err(|_| Fail::Python)?;
    let cf = hpd::parse(&cand_data).map_err(|_| Fail::Python)?;
    let cfg = DiffCfg {
        grid: vehicle::PITCH,
        y_offset: vehicle::Y_OFFSET,
        stack_tol: 4.0,
        node_xz: 0.05,
        node_y: 0.3,
    };
    let to_sec = |s: &hpd::Sector<'_>| -> Option<Sector> {
        let graph = Graph {
            nodes: s
                .nodes
                .iter()
                .map(|n| (f64::from(n.pos[0]), f64::from(n.pos[1]), f64::from(n.pos[2])))
                .collect(),
            edges: s
                .edges
                .iter()
                .map(|e| (e.src as usize, e.dst as usize, e.tag))
                .collect(),
        };
        Sector::new(s.mesh, graph, &cfg, None)
    };
    let r_by_id: HashMap<u32, Sector> = rf.sectors.iter().filter_map(|s| Some((s.id, to_sec(s)?))).collect();
    let c_by_id: BTreeMap<u32, Sector> = cf.sectors.iter().filter_map(|s| Some((s.id, to_sec(s)?))).collect();
    let (mut d_cand, mut f_cand) = (0usize, 0usize);
    for s in &cf.sectors {
        if let Ok(m) = kymesh::parse(s.mesh) {
            for a in &m.areas {
                d_cand += a.d_lines.len();
                f_cand += a.cells.len();
            }
        }
    }
    let mut ref_cells = 0i64;
    let mut matched_cells = 0i64;
    let mut extra_cells = 0i64;
    let mut ref_areas = 0i64;
    let mut areas_same = 0i64;
    let mut ref_nodes = 0i64;
    let mut nodes_paired = 0i64;
    let mut ref_edges = 0i64;
    let mut edges_paired = 0i64;

    let mut pairs_vec = Vec::new();
    for s in &rf.sectors {
        ref_nodes += s.nodes.len() as i64;
        ref_edges += s.edges.len() as i64;
        if let (Some(rs), Some(cs)) = (r_by_id.get(&s.id), c_by_id.get(&s.id)) {
            pairs_vec.push((rs, cs));
        } else if let Some(rs) = r_by_id.get(&s.id) {
            ref_cells += rs.cell_count() as i64;
            ref_areas += rs.area_count() as i64;
        }
    }
    for (id, cs) in &c_by_id {
        if !r_by_id.contains_key(id) {
            extra_cells += cs.cell_count() as i64;
        }
    }
    let diffs = measures::compare_many(&pairs_vec, &cfg).ok_or(Fail::Python)?;
    for d in &diffs {
        let get = |k: &str| d.counts.iter().find(|&&(n, _)| n == k).map_or(0, |&(_, v)| v);
        let r_c = get("cells_ref");
        let m_c = get("cells_same");
        let c_c = get("cells_cand");
        ref_cells += r_c;
        matched_cells += m_c;
        extra_cells += (c_c - m_c).max(0);
        ref_areas += get("areas_ref");
        areas_same += get("areas_same");
        nodes_paired += get("nodes_paired");
        edges_paired += get("edges_paired");
    }
    let (connect, over) = island_metrics(&rf, &cf, false);
    let (runtime, _) = island_metrics(&rf, &cf, true);
    let problems: usize = hpdcheck::check(cand_path).map_or(1, |v| v.iter().map(Vec::len).sum());

    Ok(VehMetrics {
        sectors_ref: rf.sectors.len(),
        sectors_cand: cf.sectors.len(),
        ground: if ref_cells > 0 {
            100.0 * matched_cells as f64 / ref_cells as f64
        } else {
            100.0
        },
        extra: if ref_cells > 0 {
            100.0 * extra_cells as f64 / ref_cells as f64
        } else {
            0.0
        },
        areas_same: if ref_areas > 0 {
            100.0 * areas_same as f64 / ref_areas as f64
        } else {
            0.0
        },
        nodes_paired: if ref_nodes > 0 {
            100.0 * nodes_paired as f64 / ref_nodes as f64
        } else {
            0.0
        },
        edges_paired: if ref_edges > 0 {
            100.0 * edges_paired as f64 / ref_edges as f64
        } else {
            0.0
        },
        connect,
        over,
        runtime,
        d_cand,
        f_cand,
        problems,
    })
}

fn compare_cmd(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.len() < 3 {
        py.print(&docstring(SOURCE))?;
        return Ok(1);
    }
    let m = compare_files(&args[1], &args[2])?;
    py.print(&format!(
        "sectors {}/{}  ground {:5.2}%  extra {:5.2}%  areas {:5.2}%  n.pair {:5.2}%  e.pair {:5.2}%  connect {:6.2}%  over {:5.2}%  runtime {:6.2}%  D {}  F {}  hpdcheck {}",
        m.sectors_cand,
        m.sectors_ref,
        m.ground,
        m.extra,
        m.areas_same,
        m.nodes_paired,
        m.edges_paired,
        m.connect,
        m.over,
        m.runtime,
        m.d_cand,
        m.f_cand,
        m.problems,
    ))?;
    Ok(0)
}

fn parity_cmd(py: &mut Py, args: &[String]) -> PyResult<i32> {
    let root_str = find_opfor(opt_arg(args, "--root"), "RuntimeError")?;
    let root = Path::new(&root_str);
    let legacy = args.iter().any(|a| a == "--legacy");
    let levels: Vec<String> = if let Some(list) = opt_arg(args, "--levels") {
        list.split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        let mut out = Vec::new();
        let ai_dir = bc2_gamefs::game::game_dir(root)
            .join("Output")
            .join("win32")
            .join("ai")
            .join("levels");
        if let Ok(rd) = std::fs::read_dir(&ai_dir) {
            for ent in rd.flatten() {
                let lv = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if reference_of(root, &lv).is_some()
                    && samples_of(root, &lv).is_some()
                    && level_xml(&root_str, &lv).ok().flatten().is_some()
                {
                    out.push(lv);
                }
            }
        }
        out.sort();
        out
    };
    if levels.is_empty() {
        py.print("navvehicle parity: no prepared levels with DICE vehicle data found")?;
        return Ok(1);
    }
    py.print(&format!(
        "{:<10} {:>7} {:>7} {:>7} {:>7} {:>7} {:>7} {:>8} {:>7} {:>8} {:>5} {:>4} {:>3}",
        "level", "sec", "ground%", "extra%", "areas%", "n.pair%", "e.pair%", "conn%", "over%", "rt%", "D", "F", "err"
    ))?;
    let mut rows: Vec<VehMetrics> = Vec::new();
    for lv in &levels {
        let out_path = bc2_gamefs::game::work_dir(root)
            .join("navvehicle")
            .join(lv)
            .join("pathdata.hpd");
        let mut bargs = vec![
            "build".to_owned(),
            lv.clone(),
            "--sectors".to_owned(),
            "reference".to_owned(),
            "--root".to_owned(),
            root_str.clone(),
            "--out".to_owned(),
            out_path.to_string_lossy().into_owned(),
        ];
        if legacy {
            bargs.push("--legacy".to_owned());
        }
        if let Some(fm) = opt_arg(args, "--flood") {
            bargs.push("--flood".to_owned());
            bargs.push(fm.to_owned());
        }
        if let Some(cl) = opt_arg(args, "--clearance") {
            bargs.push("--clearance".to_owned());
            bargs.push(cl.to_owned());
        }
        if build_cmd(None, &bargs).is_err() {
            py.print(&format!("{lv:<10} BUILD FAILED"))?;
            continue;
        }
        let Some(ref_p) = reference_of(root, lv) else {
            continue;
        };
        let m = compare_files(&ref_p.to_string_lossy(), &out_path.to_string_lossy())?;
        py.print(&format!(
            "{:<10} {:>3}/{:<3} {:>7.2} {:>7.2} {:>7.2} {:>7.2} {:>7.2} {:>8.2} {:>7.2} {:>8.2} {:>5} {:>4} {:>3}",
            lv,
            m.sectors_cand,
            m.sectors_ref,
            m.ground,
            m.extra,
            m.areas_same,
            m.nodes_paired,
            m.edges_paired,
            m.connect,
            m.over,
            m.runtime,
            m.d_cand,
            m.f_cand,
            m.problems,
        ))?;
        rows.push(m);
    }
    if !rows.is_empty() {
        let n = rows.len() as f64;
        let avg = |f: fn(&VehMetrics) -> f64| rows.iter().map(f).sum::<f64>() / n;
        let errs: usize = rows.iter().map(|r| r.problems).sum();
        py.print(&format!(
            "{:<10} {:>7} {:>7.2} {:>7.2} {:>7.2} {:>7.2} {:>7.2} {:>8.2} {:>7.2} {:>8.2} {:>5} {:>4} {:>3}",
            "mean",
            format!("{} lv", rows.len()),
            avg(|r| r.ground),
            avg(|r| r.extra),
            avg(|r| r.areas_same),
            avg(|r| r.nodes_paired),
            avg(|r| r.edges_paired),
            avg(|r| r.connect),
            avg(|r| r.over),
            avg(|r| r.runtime),
            rows.iter().map(|r| r.d_cand).sum::<usize>() / rows.len(),
            rows.iter().map(|r| r.f_cand).sum::<usize>() / rows.len(),
            errs,
        ))?;
    }
    Ok(0)
}

#[expect(
    clippy::too_many_arguments,
    reason = "writes convoy road-preference and combat off-road side file"
)]
fn write_vehicle_traversal(
    lv: &str,
    out_path: &Path,
    data: &[u8],
    graphs: &[SectorGraph],
    roads: &[[f64; 3]],
    s1: &Samples,
    m: &VehicleMeasures,
    water_max: f32,
) {
    let r2 = |x: f64| (x * 100.0).round() / 100.0;
    let r3 = |x: f64| (x * 1000.0).round() / 1000.0;

    // Collect unique route nodes and compute connected islands.
    let mut node_pos: BTreeMap<u32, [f64; 3]> = BTreeMap::new();
    let mut adj: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for g in graphs {
        for n in &g.nodes {
            let uid = n.id & 0x7FFF_FFFF;
            node_pos.entry(uid).or_insert(n.pos);
            adj.entry(uid).or_default();
        }
        for &(a, b) in &g.pairs {
            if let (Some(na), Some(nb)) = (g.nodes.get(a), g.nodes.get(b)) {
                let ua = na.id & 0x7FFF_FFFF;
                let ub = nb.id & 0x7FFF_FFFF;
                adj.entry(ua).or_default().push(ub);
                adj.entry(ub).or_default().push(ua);
            }
        }
    }
    let mut island_of: BTreeMap<u32, usize> = BTreeMap::new();
    let mut next_isl = 0usize;
    for &uid in node_pos.keys() {
        if island_of.contains_key(&uid) {
            continue;
        }
        let mut q = std::collections::VecDeque::new();
        island_of.insert(uid, next_isl);
        q.push_back(uid);
        while let Some(u) = q.pop_front() {
            if let Some(nbs) = adj.get(&u) {
                for &v in nbs {
                    if let std::collections::btree_map::Entry::Vacant(e) = island_of.entry(v) {
                        e.insert(next_isl);
                        q.push_back(v);
                    }
                }
            }
        }
        next_isl += 1;
    }

    let mut links: Vec<Value> = Vec::new();

    // 1. Pre-combat convoy road preference: tag route nodes within 4.5 m of a road spline.
    if !roads.is_empty() {
        let mut road_grid: HashMap<(i64, i64), Vec<[f64; 3]>> = HashMap::new();
        for &rp in roads {
            let key = ((rp[0] / 5.0).floor() as i64, (rp[2] / 5.0).floor() as i64);
            road_grid.entry(key).or_default().push(rp);
        }
        for (&uid, &pos) in &node_pos {
            let (cx, cz) = ((pos[0] / 5.0).floor() as i64, (pos[2] / 5.0).floor() as i64);
            let mut on_road = false;
            'check: for dx in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bucket) = road_grid.get(&(cx + dx, cz + dz)) {
                        for rp in bucket {
                            if (rp[0] - pos[0]).hypot(rp[2] - pos[2]) <= 4.5 && (rp[1] - (pos[1] - 2.0)).abs() <= 3.0 {
                                on_road = true;
                                break 'check;
                            }
                        }
                    }
                }
            }
            if on_road {
                links.push(Value::dict([
                    ("kind", Value::Str("road_node".into())),
                    ("mode", Value::Str("convoy".into())),
                    ("cost_multiplier", Value::Float(0.65)),
                    ("node_id", Value::Int(i128::from(uid))),
                    ("pos", Value::floats(&pos.map(r3))),
                    ("in_graph", Value::Bool(true)),
                    ("by", Value::Str("k-navbuild-vehicle".into())),
                    ("when", Value::Null),
                ]));
            }
        }
    }

    // 2. Aggressive combat off-road links: connect distinct vehicle islands within 14 m where every 1 m sample
    //    passes combat off-road thresholds (clearance >= 1.8 m, slope <= 32°, !forbid, depth <= water_max).
    let nodes_vec: Vec<(u32, [f64; 3], usize)> = node_pos
        .iter()
        .map(|(&uid, &pos)| (uid, pos, island_of.get(&uid).copied().unwrap_or(0)))
        .collect();
    let mut cell_nodes: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (idx, &(_, pos, _)) in nodes_vec.iter().enumerate() {
        cell_nodes
            .entry(((pos[0] / 15.0).floor() as i64, (pos[2] / 15.0).floor() as i64))
            .or_default()
            .push(idx);
    }
    let combat_ok_at = |wx: f64, wy: f64, wz: f64| -> bool {
        let ci = ((wx - s1.min_x) / s1.pitch).round() as i64;
        let cj = ((wz - s1.min_z) / s1.pitch).round() as i64;
        if ci < 0 || cj < 0 || ci >= s1.nx as i64 || cj >= s1.nz as i64 {
            return false;
        }
        let col = (cj * s1.nx as i64 + ci) as usize;
        let (Some(&a), Some(&b)) = (s1.start.get(col), s1.start.get(col + 1)) else {
            return false;
        };
        (a..b).any(|k| {
            let y = s1.y.get(k).copied().unwrap_or(f64::NAN);
            (y - wy).abs() <= 2.0
                && !m.forbid.get(k).copied().unwrap_or(true)
                && m.slope.get(k).copied().unwrap_or(99.0) <= 32.0
                && m.clear.get(k).copied().unwrap_or(0.0) >= 1.8
                && m.depth.get(k).copied().unwrap_or(99.0) <= water_max
        })
    };
    let mut cands: Vec<(f64, usize, usize)> = Vec::new();
    for (i, &(_, pa, ia)) in nodes_vec.iter().enumerate() {
        let (cx, cz) = ((pa[0] / 15.0).floor() as i64, (pa[2] / 15.0).floor() as i64);
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some(bucket) = cell_nodes.get(&(cx + dx, cz + dz)) {
                    for &j in bucket {
                        if j <= i {
                            continue;
                        }
                        let (_, pb, ib) = nodes_vec[j];
                        if ia == ib || (pa[1] - pb[1]).abs() > 3.5 {
                            continue;
                        }
                        let d = (pa[0] - pb[0]).hypot(pa[2] - pb[2]);
                        if d > 1.0 && d <= 14.0 {
                            cands.push((d, i, j));
                        }
                    }
                }
            }
        }
    }
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut bridged_pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    for (d, i, j) in cands {
        let (ua, pa, ia) = nodes_vec[i];
        let (ub, pb, ib) = nodes_vec[j];
        let key = if ia < ib { (ia, ib) } else { (ib, ia) };
        if bridged_pairs.contains(&key) {
            continue;
        }
        let steps = (d.ceil() as usize).max(2);
        let clear_line = (1..steps).all(|st| {
            let t = st as f64 / steps as f64;
            let wx = pa[0] + (pb[0] - pa[0]) * t;
            let wy = (pa[1] - 2.0) + (pb[1] - pa[1]) * t;
            let wz = pa[2] + (pb[2] - pa[2]) * t;
            combat_ok_at(wx, wy, wz)
        });
        if !clear_line {
            continue;
        }
        bridged_pairs.insert(key);
        let ga = [pa[0], pa[1] - 2.0, pa[2]];
        let gb = [pb[0], pb[1] - 2.0, pb[2]];
        links.push(Value::dict([
            ("kind", Value::Str("combat_offroad".into())),
            ("mode", Value::Str("combat".into())),
            ("two-way", Value::Bool(true)),
            ("bottom", Value::floats(&ga.map(r3))),
            ("top", Value::floats(&gb.map(r3))),
            ("rise", Value::Float(r2(gb[1] - ga[1]))),
            ("length", Value::Float(r2(d))),
            (
                "bottom_node",
                Value::dict([
                    ("id", Value::Int(i128::from(ua))),
                    ("pos", Value::floats(&pa.map(r3))),
                    ("island", Value::Int(ia as i128)),
                ]),
            ),
            (
                "top_node",
                Value::dict([
                    ("id", Value::Int(i128::from(ub))),
                    ("pos", Value::floats(&pb.map(r3))),
                    ("island", Value::Int(ib as i128)),
                ]),
            ),
            ("joins_islands", Value::Bool(true)),
            ("in_graph", Value::Bool(false)),
            ("by", Value::Str("k-navbuild-vehicle".into())),
            ("when", Value::Null),
        ]));
    }

    let sha1 = sha1_smol::Sha1::from(data).digest().to_string();
    let pathdata_name = out_path.file_name().and_then(|n| n.to_str()).unwrap_or("pathdata.hpd");
    let text = navfeat::side_file(lv, pathdata_name, &sha1, links);
    let trav_path = out_path.with_file_name(format!("{lv}.vehicle.traversal.json"));
    let _ = std::fs::write(trav_path, text);
}

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        py.print(&docstring(SOURCE))?;
        return Ok(i32::from(args.is_empty()));
    }
    match args[0].as_str() {
        "info" => {
            for p in &args[1..] {
                py.print(&info_json(p)?)?;
            }
            Ok(0)
        }
        "build" => build_cmd(Some(py), args),
        "compare" => compare_cmd(py, args),
        "parity" => parity_cmd(py, args),
        _ => {
            py.print(&docstring(SOURCE))?;
            Ok(1)
        }
    }
}
