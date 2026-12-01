//! NavKit's vehicle path data (`bfbc2-auto-navkit/tools/navvehicle.py`, round E4e): the obstacle distance of every
//! candidate surface, the step that took 85 of `ONS_MP_002`'s 90 s.
//!
//! `navvehicle.obstacle_distance` works on bands of rows as fixed layers (every surface of a column a layer), shifts
//! the obstacle layers by each offset of the cylinder's reach in turn (nearest first) and keeps, per candidate
//! surface, the first offset at which a shifted obstacle rises more than `lo` and at most `hi` above the surface's
//! local ground plane. Here each candidate surface walks the offsets itself and stops at its first hit: the same
//! answer, as each surface's answer depends only on its own column's neighbours.
//!
//! **Bit for bit.** The reference computes in `float32` (NumPy 2, NEP 50: a Python float meeting a `float32` array
//! is cast to `float32`): the plane's height `(y + gx * f32(a * pitch)) + gz * f32(b * pitch)`, each product and sum
//! rounded to `float32`; the rise `obstacle - base` in `float32`; `lo` / `hi` compared as `float32`; the distance
//! stored as `f32(d)` of the Python float `d` it was given.
#![allow(
    clippy::indexing_slicing,
    clippy::many_single_char_names,
    reason = "grid-indexed vehicle pathfinding arrays matching navvehicle.py"
)]

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use bc2_formats::xmlinst;
use rayon::prelude::*;

use crate::build::{self, Report};
use crate::stage::{self, BuildSettings, BuildStats, GridInfo, Log, StageArgs, Switches};
use crate::walk::{Normals, Samples, Tris};
use crate::{Floats, NavError};

/// Vehicle pathfinding constants (`navvehicle.py` / DICE `AI/Pathfinding/Vehicles`).
pub const PITCH: f64 = 1.0;
/// Kynapse mesh header resolution for vehicle sectors.
pub const RESOLUTION: f64 = 0.02;
/// Entity radius (m).
pub const RADIUS: f64 = 2.5;
/// Entity cylinder height (m).
pub const ENTITY_HEIGHT: f64 = 4.0;
/// Maximum step climb (m).
pub const STEP_MAX: f64 = 0.4;
/// Maximum traversable slope (degrees).
pub const SLOPE_MAX: f64 = 26.0;
/// Minimum horizontal obstacle clearance (m).
pub const CLEARANCE: f64 = 2.5;
/// Lower bound of obstacle rise above the ground plane (m).
pub const CLEAR_LOW: f32 = 0.4;
/// Upper bound of obstacle rise above the ground plane (m).
pub const CLEAR_HIGH: f32 = 4.0;
/// Terrain rise threshold treated as an obstacle (m).
pub const TERRAIN_RISE: f32 = 0.8;
/// Maximum fordable water depth (m).
pub const MAX_WATER_DEPTH: f64 = 1.6;
/// Vertical tolerance for `ForbidPathfinding` triangles (m).
pub const FORBID_TOL: f64 = 0.08;
/// Route node / outline height offset above ground (m).
pub const Y_OFFSET: f64 = 2.0;
/// Area height range below lowest ground (m).
pub const AREA_Y_MIN: f64 = 0.0;
/// Area height range above highest ground (m).
pub const AREA_Y_MAX: f64 = 3.2;
/// Maximum route edge length (`DistEdgeMax`, m).
pub const DIST_EDGE_MAX: f64 = 50.0;
/// Samples per tile side.
pub const TILE: i64 = 50;
/// Tiles per sector axis.
pub const TILES: i64 = 3;
/// Area link step between terrain cells (m).
pub const LINK_STEP: f64 = 0.6;
/// Border node spacing along sector edges (m).
pub const BORDER_NODE_SPACING: f64 = 10.0;
/// Road spline seed spacing (m).
pub const ROAD_STEP: f64 = 2.0;
/// Horizontal reach when matching a seed point to a candidate surface (m).
pub const SEED_REACH: f64 = 3.0;
/// Vertical range `(below, above)` when matching a seed point (m).
pub const SEED_DY: (f64, f64) = (-3.0, 3.0);
const TERRAIN_SHAPE_VTABLE: u32 = 0x0145_4D14;
const CHARACTER_SHAPE_VTABLE: u32 = 0x0148_3378;
const BLOCKED: u8 = 1;

const SEA_WORDS: &[&str] = &["pbl", "boat", "lcrs", "pwc", "rhib", "jetski", "ship", "landingcraft"];
const STATIC_WORDS: &[&str] = &[
    "hmg",
    "gmg",
    "kord",
    "kornet",
    "tow",
    "bofors",
    "zu23",
    "zu-23",
    "30cal",
    "uav_station",
    "mortar",
    "stinger",
    "igla",
    "emplacement",
    "m2_",
    "mg42",
    "m60_",
    "pkm",
    "aa_",
    "flak",
    "searchlight",
];
const AIR_WORDS: &[&str] = &[
    "mi24",
    "mi-24",
    "mi28",
    "mi-28",
    "ah60",
    "ah-60",
    "ah64",
    "ah-64",
    "uh60",
    "uh-60",
    "a10",
    "a-10",
    "f18",
    "f-18",
    "su39",
    "su-39",
    "su25",
    "zero_fighter",
    "corsair",
    "uav",
    "heli",
    "ka52",
    "ka-52",
    "huey",
    "uh1",
    "uh-1",
    "mi8",
    "mi-8",
    "mi17",
    "havoc",
    "apache",
    "blackhawk",
    "littlebird",
    "mh6",
    "ah6",
    "b17",
    "c130",
    "plane",
    "jet",
];

/// `'land'`, `'air'`, `'sea'`, or `'static'` from a vehicle blueprint path (`navvehicle.vehicle_kind`).
#[must_use]
pub fn vehicle_kind(ref_path: &str) -> &'static str {
    let norm = ref_path.to_ascii_lowercase().replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').collect();
    let tail = if parts.len() > 2 && parts[0] == "objects" && parts[1] == "vehicles" {
        parts[2..].join("/")
    } else {
        norm
    };
    if SEA_WORDS.iter().any(|w| tail.contains(w)) {
        return "sea";
    }
    if STATIC_WORDS.iter().any(|w| tail.contains(w)) {
        return "static";
    }
    if AIR_WORDS.iter().any(|w| tail.contains(w)) {
        return "air";
    }
    "land"
}

/// One `VehicleSpawnEntityData` parsed from a level XML (`navvehicle.vehicle_spawns`).
#[derive(Debug, Clone, PartialEq)]
pub struct VehicleSpawn {
    /// World-space spawn position `[x, y, z]`.
    pub pos: [f64; 3],
    /// Referenced vehicle blueprint path.
    pub vehicle: String,
    /// Classified vehicle kind (`"land"`, `"air"`, `"sea"`, or `"static"`).
    pub kind: &'static str,
    /// Instance `Name` field.
    pub name: String,
    /// Whether the spawn is enabled.
    pub enabled: bool,
}

fn tag_text<'a>(body: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = body.find(open)? + open.len();
    let rest = &body[start..];
    let end = rest.find(close)?;
    Some(&rest[..end])
}

/// Extract all non-origin `VehicleSpawnEntityData` spawns from a level XML (`navvehicle.vehicle_spawns`).
#[must_use]
pub fn vehicle_spawns(level_xml: &str) -> Vec<VehicleSpawn> {
    let mut out = Vec::new();
    for (_typ, _guid, body) in xmlinst::instances(level_xml, Some(".VehicleSpawnEntityData")).unwrap_or_default() {
        let Some(t) = tag_text(body, "<complex name=\"Transform\">", "</complex>") else {
            continue;
        };
        let vals: Vec<f64> = t.split('/').filter_map(|a| a.trim().parse::<f64>().ok()).collect();
        if vals.len() < 15 || !vals[12..15].iter().any(|c| c.abs() > 1e-3) {
            continue;
        }
        let vehicle = xmlinst::field_ref(body, "Vehicle").flatten().unwrap_or("").to_owned();
        let kind = vehicle_kind(&vehicle);
        let name = tag_text(body, "<field name=\"Name\">", "<").unwrap_or("").to_owned();
        let enabled = tag_text(body, "<field name=\"Enabled\">", "<").is_none_or(|s| !s.eq_ignore_ascii_case("false"));
        out.push(VehicleSpawn {
            pos: [vals[12], vals[13], vals[14]],
            vehicle,
            kind,
            name,
            enabled,
        });
    }
    out
}

/// Extract road spline seed points (`Terrain.TerrainSplineData` + `TerrainSplinePointData`, `navvehicle.road_points`).
#[must_use]
pub fn road_points(level_xml: &str, step: f64) -> Vec<[f64; 3]> {
    let mut pos: HashMap<String, [f64; 3]> = HashMap::new();
    for (_t, g, body) in xmlinst::instances(level_xml, Some("Terrain.TerrainSplinePointData")).unwrap_or_default() {
        if let Some(p) = tag_text(body, "<complex name=\"Position\">", "</complex>") {
            let v: Vec<f64> = p.split('/').filter_map(|a| a.trim().parse::<f64>().ok()).collect();
            if v.len() >= 3 {
                pos.insert(g.to_ascii_lowercase(), [v[0], v[1], v[2]]);
            }
        }
    }
    let mut out = Vec::new();
    for (_t, _g, body) in xmlinst::instances(level_xml, Some("Terrain.TerrainSplineData")).unwrap_or_default() {
        let Some(arr) = tag_text(body, "<array name=\"Points\">", "</array>") else {
            continue;
        };
        let mut pts: Vec<[f64; 3]> = Vec::new();
        let mut rest = arr;
        while let Some(i) = rest.find("<item ref=\"") {
            let after = &rest[i + 11..];
            let Some(end) = after.find('"') else { break };
            let r = after[..end].to_ascii_lowercase();
            if let Some(&pt) = pos.get(&r) {
                pts.push(pt);
            }
            rest = &after[end + 1..];
        }
        if pts.len() == 1 {
            out.push(pts[0]);
            continue;
        }
        for w in 0..pts.len().saturating_sub(1) {
            let (a, b) = (pts[w], pts[w + 1]);
            let is_last = w + 2 == pts.len();
            let n = ((b[0] - a[0]).hypot(b[2] - a[2]) / step).floor().max(1.0) as usize;
            let end_t = if is_last { n + 1 } else { n };
            for t in 0..end_t {
                let f = t as f64 / n as f64;
                out.push([
                    a[0] + (b[0] - a[0]) * f,
                    a[1] + (b[1] - a[1]) * f,
                    a[2] + (b[2] - a[2]) * f,
                ]);
            }
        }
    }
    out
}

/// Offsets `(distance, di, dj)` within `radius`, nearest first, starting with `(0.0, 0, 0)` (`navvehicle._offsets`).
#[must_use]
pub fn offsets_within(pitch: f64, radius: f64) -> Vec<(f64, i64, i64)> {
    let r = (radius / pitch).ceil() as i64;
    let mut offs: Vec<(f64, i64, i64)> = Vec::new();
    for a in -r..=r {
        for b in -r..=r {
            let d = (a as f64).hypot(b as f64) * pitch;
            if d > 0.0 && d <= radius {
                offs.push((d, a, b));
            }
        }
    }
    offs.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
    let mut out = Vec::with_capacity(offs.len() + 1);
    out.push((0.0, 0, 0));
    out.extend(offs);
    out
}

/// `navvehicle.gradients(s)`: `(-nx/max(ny, 0.05), -nz/max(ny, 0.05))` in `f32`.
#[must_use]
pub fn gradients_f32(s: &Samples) -> (Vec<f32>, Vec<f32>) {
    let n = s.y.len();
    let mut gx = Vec::with_capacity(n);
    let mut gz = Vec::with_capacity(n);
    match &s.normal {
        Normals::F32(v) => {
            for &[nx, ny, nz] in v {
                let d = ny.max(0.05);
                gx.push(-nx / d);
                gz.push(-nz / d);
            }
        }
        Normals::F64(v) => {
            for &[nx, ny, nz] in v {
                let d = ny.max(0.05) as f32;
                gx.push(-(nx as f32) / d);
                gz.push(-(nz as f32) / d);
            }
        }
    }
    (gx, gz)
}

/// `navvehicle.resample(s, pitch)`: resample onto a regular grid at whole multiples of `pitch`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn resample(s: &Samples, pitch: f64) -> (Samples, Vec<usize>) {
    let x0 = (s.min_x / pitch - 1e-6).ceil() * pitch;
    let z0 = (s.min_z / pitch - 1e-6).ceil() * pitch;
    let nx = (((s.min_x + (s.nx - 1) as f64 * s.pitch - x0) / pitch + 1e-6).floor() as usize) + 1;
    let nz = (((s.min_z + (s.nz - 1) as f64 * s.pitch - z0) / pitch + 1e-6).floor() as usize) + 1;
    let (gx, gz) = gradients_f32(s);
    let mut start = Vec::with_capacity(nx * nz + 1);
    start.push(0usize);
    let mut src: Vec<usize> = Vec::new();
    let mut y: Vec<f64> = Vec::new();
    let mut flags: Vec<u8> = Vec::new();
    let mut normals_f32: Vec<[f32; 3]> = Vec::new();
    let mut hit: Option<Vec<[u32; 3]>> = s.hit.as_ref().map(|_| Vec::new());

    for j in 0..nz {
        let pz = z0 + j as f64 * pitch;
        let sj = ((pz - s.min_z) / s.pitch).round().clamp(0.0, (s.nz - 1) as f64) as usize;
        let dz = pz - (s.min_z + sj as f64 * s.pitch);
        for i in 0..nx {
            let px = x0 + i as f64 * pitch;
            let si = ((px - s.min_x) / s.pitch).round().clamp(0.0, (s.nx - 1) as f64) as usize;
            let dx = px - (s.min_x + si as f64 * s.pitch);
            let sc = sj * s.nx + si;
            for k in s.start[sc]..s.start[sc + 1] {
                src.push(k);
                let yk = (s.y[k] + f64::from(gx[k]) * dx + f64::from(gz[k]) * dz) as f32;
                y.push(f64::from(yk));
                flags.push(s.flags[k]);
                let nrm = match &s.normal {
                    Normals::F32(v) => v[k],
                    Normals::F64(v) => [v[k][0] as f32, v[k][1] as f32, v[k][2] as f32],
                };
                normals_f32.push(nrm);
                if let (Some(dst_h), Some(src_h)) = (hit.as_mut(), s.hit.as_ref()) {
                    dst_h.push(src_h[k]);
                }
            }
            start.push(src.len());
        }
    }
    let out = Samples {
        nx,
        nz,
        pitch,
        min_x: x0,
        min_z: z0,
        start: start.into(),
        y: y.into(),
        y_f32: true,
        normal: Normals::F32(normals_f32),
        flags,
        hit,
        header: s.header,
    };
    (out, src)
}

/// Per-surface vehicle measures on the resampled 1 m grid (`navvehicle.vehicle_grid`).
#[derive(Debug, Clone)]
pub struct VehicleMeasures {
    /// Surface slope (degrees).
    pub slope: Vec<f32>,
    /// Horizontal distance to nearest obstacle (m; `99.0` when clear).
    pub clear: Vec<f32>,
    /// True if forbidden, absent, or crushed.
    pub forbid: Vec<bool>,
    /// True if the surface hit terrain.
    pub terrain: Vec<bool>,
    /// Water depth (m; `0.0` when dry).
    pub depth: Vec<f32>,
}

/// `navvehicle.candidates(m, slope_max, clearance, max_depth)`.
#[must_use]
pub fn candidates(m: &VehicleMeasures, slope_max: f32, clearance: f32, max_depth: f32) -> Vec<bool> {
    (0..m.slope.len())
        .map(|k| m.slope[k] <= slope_max && m.clear[k] > clearance && !m.forbid[k] && m.depth[k] <= max_depth)
        .collect()
}

/// `navvehicle.seed_surfaces(s, cand, points, reach, dy)`.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn seed_surfaces(
    s: &Samples,
    cand: &[bool],
    points: &[[f64; 3]],
    reach: f64,
    dy: (f64, f64),
) -> Vec<Option<usize>> {
    let r = (reach / s.pitch).ceil() as isize;
    let mut out = Vec::with_capacity(points.len());
    for p in points {
        let gi = ((p[0] - s.min_x) / s.pitch).round() as isize;
        let gj = ((p[2] - s.min_z) / s.pitch).round() as isize;
        let mut best: Option<(usize, f64, f64)> = None;
        for dj in -r..=r {
            for di in -r..=r {
                let (i, j) = (gi + di, gj + dj);
                if i < 0 || j < 0 || (i as usize) >= s.nx || (j as usize) >= s.nz {
                    continue;
                }
                let d = (di as f64).hypot(dj as f64) * s.pitch;
                if d > reach {
                    continue;
                }
                let c = (j as usize) * s.nx + (i as usize);
                for k in s.start[c]..s.start[c + 1] {
                    let diff = s.y[k] - p[1];
                    if cand[k] && dy.0 <= diff && diff <= dy.1 {
                        let ay = diff.abs();
                        if best.is_none_or(|(_, bd, bay)| d < bd || (d.to_bits() == bd.to_bits() && ay < bay)) {
                            best = Some((k, d, ay));
                        }
                    }
                }
            }
        }
        out.push(best.map(|(k, _, _)| k));
    }
    out
}

/// `navvehicle.flood(s, cand, seeds, step, gx, gz)`: 8-connected step-rule BFS over candidate surfaces.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn flood(s: &Samples, cand: &[bool], seeds: &[usize], step: f64, gx: &[f32], gz: &[f32]) -> Vec<bool> {
    const NBR: [(isize, isize); 8] = [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)];
    let n = s.y.len();
    let mut keep = vec![false; n];
    let mut col_of = vec![0usize; n];
    for c in 0..s.nx * s.nz {
        for slot in &mut col_of[s.start[c]..s.start[c + 1]] {
            *slot = c;
        }
    }
    let mut q: VecDeque<usize> = VecDeque::new();
    for &k in seeds {
        if k < n && cand[k] && !keep[k] {
            keep[k] = true;
            q.push_back(k);
        }
    }
    while let Some(k) = q.pop_front() {
        let c = col_of[k];
        let (i, j) = ((c % s.nx) as isize, (c / s.nx) as isize);
        let (gkx, gkz) = (f64::from(gx[k]), f64::from(gz[k]));
        for &(di, dj) in &NBR {
            let (a, b) = (i + di, j + dj);
            if a < 0 || b < 0 || (a as usize) >= s.nx || (b as usize) >= s.nz {
                continue;
            }
            let cc = (b as usize) * s.nx + (a as usize);
            for m in s.start[cc]..s.start[cc + 1] {
                if keep[m] || !cand[m] {
                    continue;
                }
                let dy = s.y[m] - s.y[k];
                let expected = s.pitch
                    * (f64::midpoint(gkx, f64::from(gx[m])) * di as f64
                        + f64::midpoint(gkz, f64::from(gz[m])) * dj as f64);
                if (dy - expected).abs() <= step {
                    keep[m] = true;
                    q.push_back(m);
                }
            }
        }
    }
    keep
}

/// Flood mode for `flood_per_sector`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloodMode {
    /// Each seeded sector flooded inside its own `[-1 .. n+1]` window (`'sector'`).
    Sector,
    /// One flood over the union of all seeded sectors' windows (`'seeded'`).
    Seeded,
    /// One flood over the entire level (`'level'`).
    Level,
}

/// `navvehicle.flood_per_sector`: sector-windowed vehicle flood.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn flood_per_sector(
    s: &Samples,
    cand: &[bool],
    seeds: &[usize],
    step: f64,
    gx: &[f32],
    gz: &[f32],
    mode: FloodMode,
) -> Vec<bool> {
    if mode == FloodMode::Level {
        return flood(s, cand, seeds, step, gx, gz);
    }
    let total = s.y.len();
    let mut keep = vec![false; total];
    if seeds.is_empty() {
        return keep;
    }
    let n = (100.0 / s.pitch).round() as i64;
    let mut x = vec![0.0f64; total];
    let mut z = vec![0.0f64; total];
    let mut gi = vec![0i64; total];
    let mut gj = vec![0i64; total];
    for c in 0..s.nx * s.nz {
        let px = s.min_x + (c % s.nx) as f64 * s.pitch;
        let pz = s.min_z + (c / s.nx) as f64 * s.pitch;
        let wi = (px / s.pitch).round() as i64;
        let wj = (pz / s.pitch).round() as i64;
        for k in s.start[c]..s.start[c + 1] {
            x[k] = px;
            z[k] = pz;
            gi[k] = wi;
            gj[k] = wj;
        }
    }
    let mut secs: BTreeSet<(i64, i64)> = BTreeSet::new();
    for &k in seeds {
        if k >= total {
            continue;
        }
        let sx = (x[k] / 100.0).floor() as i64;
        let sy = (z[k] / 100.0).floor() as i64;
        secs.insert((sx, sy));
        for dx in -1..=1 {
            for dy in -1..=1 {
                let (cx, cy) = (sx + dx, sy + dy);
                if gi[k] >= cx * n - 1 && gi[k] <= cx * n + n + 1 && gj[k] >= cy * n - 1 && gj[k] <= cy * n + n + 1 {
                    secs.insert((cx, cy));
                }
            }
        }
    }
    if mode == FloodMode::Seeded {
        let mut allowed = vec![false; total];
        for &(cx, cy) in &secs {
            for k in 0..total {
                if cand[k]
                    && gi[k] >= cx * n - 1
                    && gi[k] <= cx * n + n + 1
                    && gj[k] >= cy * n - 1
                    && gj[k] <= cy * n + n + 1
                {
                    allowed[k] = true;
                }
            }
        }
        return flood(s, &allowed, seeds, step, gx, gz);
    }
    for (cx, cy) in secs {
        let mut w_cand = vec![false; total];
        let mut sd = Vec::new();
        for k in 0..total {
            if gi[k] >= cx * n - 1 && gi[k] <= cx * n + n + 1 && gj[k] >= cy * n - 1 && gj[k] <= cy * n + n + 1 {
                w_cand[k] = cand[k];
            }
        }
        for &k in seeds {
            if k < total && w_cand[k] {
                sd.push(k);
            }
        }
        if !sd.is_empty() {
            let sub = flood(s, &w_cand, &sd, step, gx, gz);
            for (dst, src) in keep.iter_mut().zip(sub) {
                *dst |= src;
            }
        }
    }
    keep
}

/// `navvehicle.in_sectors(s, sectors, xoff, zoff)`.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn in_sectors<S: std::hash::BuildHasher>(
    s: &Samples,
    sectors: &HashSet<(i64, i64), S>,
    xoff: i64,
    zoff: i64,
) -> Vec<bool> {
    let mut out = vec![false; s.y.len()];
    for c in 0..s.nx * s.nz {
        let px = s.min_x + (c % s.nx) as f64 * s.pitch;
        let pz = s.min_z + (c / s.nx) as f64 * s.pitch;
        let sx = (px / 100.0).floor() as i64 - xoff;
        let sy = (pz / 100.0).floor() as i64 - zoff;
        if sectors.contains(&(sx, sy)) {
            for slot in &mut out[s.start[c]..s.start[c + 1]] {
                *slot = true;
            }
        }
    }
    out
}

/// `navvehicle.vehicle_settings(detail)`: `BuildSettings` configured for DICE's Vehicle pathfinding profile.
#[must_use]
pub fn vehicle_settings(detail: Option<bool>) -> BuildSettings {
    let mut cfg = BuildSettings::default().at_pitch(PITCH);
    cfg.tile = TILE;
    cfg.tiles = TILES;
    cfg.resolution = RESOLUTION;
    cfg.link_step = LINK_STEP;
    cfg.radius = RADIUS;
    cfg.dist_edge_max = DIST_EDGE_MAX;
    cfg.y_offset = Y_OFFSET;
    cfg.area_y_min = AREA_Y_MIN;
    cfg.area_y_max = AREA_Y_MAX;
    cfg.border_node_spacing = BORDER_NODE_SPACING;
    cfg.node_cover_normal = None;
    cfg.node_cover_detailed = None;
    cfg.order_nodes = false;
    cfg.clip_to_reference = false;
    cfg.tile_20m_sectors = None;
    cfg.detail_features = detail.unwrap_or(false);
    cfg.detail_step_normal = LINK_STEP;
    cfg.detail_blocks_edges = false;
    cfg
}

/// Water mesh `(vertices, triangles)` passed to [`vehicle_grid`].
pub type WaterMesh<'a> = (&'a [[f64; 3]], &'a [[i64; 3]]);

/// `navvehicle.vehicle_grid`: compute slope, obstacle clearance, forbid/absent/crushed masks, resample to 1 m, and
/// compute water depth.
///
/// # Errors
/// Returns [`NavError`] if `Samples` or triangle checks fail.
#[allow(clippy::too_many_arguments, clippy::too_many_lines, reason = "vehicle grid pipeline")]
pub fn vehicle_grid(
    s8: &Samples,
    forbid_tris: Option<&Tris>,
    exclude_tris: Option<&Tris>,
    dynamic_tris: Option<&Tris>,
    water: Option<WaterMesh<'_>>,
) -> Result<(Samples, VehicleMeasures), NavError> {
    let n = s8.y.len();
    let grid = s8.grid()?;
    let (gx, gz) = gradients_f32(s8);
    let slope: Vec<f32> = (0..n)
        .map(|k| {
            let ny = match &s8.normal {
                Normals::F32(v) => v[k][1],
                Normals::F64(v) => v[k][1] as f32,
            };
            ny.clamp(-1.0, 1.0).acos().to_degrees()
        })
        .collect();
    let terrain: Vec<bool> = match &s8.hit {
        Some(h) if !h.is_empty() => h.iter().map(|w| w[0] == TERRAIN_SHAPE_VTABLE).collect(),
        _ => vec![true; n],
    };
    let character: Vec<bool> = match &s8.hit {
        Some(h) if !h.is_empty() => h.iter().map(|w| w[0] == CHARACTER_SHAPE_VTABLE).collect(),
        _ => vec![false; n],
    };
    let forbid = match forbid_tris {
        Some(t) if !t.tris.is_empty() => crate::walk::on_objects(s8, &grid, Some(t), FORBID_TOL)?,
        _ => vec![false; n],
    };
    let mut absent = character.clone();
    if let Some(t) = dynamic_tris.filter(|t| !t.tris.is_empty()) {
        for (a, b) in absent.iter_mut().zip(crate::walk::on_objects(s8, &grid, Some(t), 0.2)?) {
            *a |= b;
        }
    }
    let crushed = match exclude_tris {
        Some(t) if !t.tris.is_empty() => crate::walk::on_objects(s8, &grid, Some(t), 0.2)?,
        _ => vec![false; n],
    };
    let cand: Vec<bool> = (0..n)
        .map(|k| slope[k] <= (SLOPE_MAX as f32) + 2.0 && !forbid[k] && !absent[k] && !crushed[k])
        .collect();
    let solid: Vec<bool> = (0..n).map(|k| !absent[k] && !crushed[k]).collect();
    let mut free = vec![false; n];
    if let Some(t) = dynamic_tris.filter(|t| !t.tris.is_empty()) {
        for (a, b) in free
            .iter_mut()
            .zip(crate::walk::near_objects(&grid, n, Some(t), 0.5, 2.2, 0.3)?)
        {
            *a |= b;
        }
    }
    if let Some(t) = exclude_tris.filter(|t| !t.tris.is_empty()) {
        for (a, b) in free
            .iter_mut()
            .zip(crate::walk::near_objects(&grid, n, Some(t), 0.5, 2.2, 0.3)?)
        {
            *a |= b;
        }
    }
    if character.iter().any(|&c| c) {
        for (a, b) in free.iter_mut().zip(grid.near_characters(&character, 0.9, 2.2, 0.3)?) {
            *a |= b;
        }
    }
    let y_f32: Vec<f32> = s8.y.iter().map(|&v| v as f32).collect();
    let extra: Vec<f32> = (0..n)
        .map(|k| {
            if (s8.flags[k] & BLOCKED) != 0 && !free[k] {
                y_f32[k] + 1.0
            } else {
                f32::NAN
            }
        })
        .collect();
    let surf = Surfaces {
        nx: s8.nx,
        nz: s8.nz,
        start: &s8.start,
        y: &y_f32,
        gx: &gx,
        gz: &gz,
    };
    let offs = offsets_within(s8.pitch, CLEARANCE + 1.0);
    let solid_obj: Vec<bool> = (0..n).map(|k| solid[k] && !terrain[k]).collect();
    let solid_ter: Vec<bool> = (0..n).map(|k| solid[k] && terrain[k]).collect();
    let mut clear = obstacle_distance(
        &surf,
        &cand,
        &Obstacles {
            solid: &solid_obj,
            extra: Some(&extra),
        },
        &offs,
        s8.pitch,
        CLEAR_LOW,
        CLEAR_HIGH,
    )
    .ok_or_else(|| NavError::Shape("vehicle obstacle_distance (objects) shape mismatch".into()))?;
    let clear_t = obstacle_distance(
        &surf,
        &cand,
        &Obstacles {
            solid: &solid_ter,
            extra: None,
        },
        &offs,
        s8.pitch,
        TERRAIN_RISE,
        CLEAR_HIGH,
    )
    .ok_or_else(|| NavError::Shape("vehicle obstacle_distance (terrain) shape mismatch".into()))?;
    for (c, ct) in clear.iter_mut().zip(clear_t) {
        *c = c.min(ct);
    }
    let (s1, src) = resample(s8, PITCH);
    let m_len = src.len();
    let depth = match water {
        Some((verts, tris)) if !tris.is_empty() => {
            let tops = crate::walk::water_tops(s1.nx, s1.nz, s1.pitch, s1.min_x, s1.min_z, verts, tris)?;
            let mut d = vec![0.0f32; m_len];
            for c in 0..s1.nx * s1.nz {
                let top = tops[c];
                for k in s1.start[c]..s1.start[c + 1] {
                    let diff = top - s1.y[k];
                    if diff.is_finite() && diff > 0.0 {
                        d[k] = diff as f32;
                    }
                }
            }
            d
        }
        _ => vec![0.0f32; m_len],
    };
    let measures = VehicleMeasures {
        slope: src.iter().map(|&k| slope[k]).collect(),
        clear: src.iter().map(|&k| clear[k]).collect(),
        forbid: src.iter().map(|&k| forbid[k] || absent[k] || crushed[k]).collect(),
        terrain: src.iter().map(|&k| terrain[k]).collect(),
        depth,
    };
    Ok((s1, measures))
}

/// Stage a ready 1 m vehicle grid and build its `pathdata.hpd` bytes (`stage_on_grid` + `write`).
///
/// # Errors
/// Returns [`NavError`] if staging or graph-file serialization fails.
pub fn build_vehicle_hpd(
    s1: &Samples,
    keep: Vec<bool>,
    xoff: i64,
    zoff: i64,
    detail: Option<bool>,
    clock: (u32, u32),
    log: &mut dyn Log,
) -> Result<(Vec<u8>, Report), NavError> {
    let cfg = vehicle_settings(detail);
    let sw = Switches::default();
    let (gx, gz) = gradients_f32(s1);
    let terrain: Vec<bool> = match &s1.hit {
        Some(h) if !h.is_empty() => h.iter().map(|w| w[0] == TERRAIN_SHAPE_VTABLE).collect(),
        _ => vec![true; s1.y.len()],
    };
    let info = GridInfo {
        nx: s1.nx,
        nz: s1.nz,
        min_x: s1.min_x,
        min_z: s1.min_z,
        pitch: s1.pitch,
    };
    let ground = build::grid_ground(
        info,
        s1.start.to_vec(),
        s1.y.to_vec(),
        keep,
        Floats::F32(gx),
        Floats::F32(gz),
        vec![false; s1.y.len()],
        terrain,
        STEP_MAX,
        &cfg,
    )?;
    let args = StageArgs {
        xoff,
        zoff,
        ..StageArgs::default()
    };
    let mut stats = BuildStats::default();
    let st = stage::stage(ground, &args, &cfg, &sw, &mut stats, log)?;
    let mut report = Report {
        stats,
        ..Report::default()
    };
    let data = build::file_bytes(&st.graphs, None, &cfg, &sw, clock, &mut report, log)?;
    Ok((data, report))
}

/// What an obstacle-distance run reads: the sample run's column starts and per-surface arrays.
#[derive(Debug, Clone, Copy)]
pub struct Surfaces<'a> {
    /// Columns along x.
    pub nx: usize,
    /// Columns along z.
    pub nz: usize,
    /// Per column (`nx * nz + 1`): the index of its first surface.
    pub start: &'a [usize],
    /// Per surface: its height (`float32`, as the samples hold it).
    pub y: &'a [f32],
    /// Per surface: the ground plane's rise along x per metre (`float32`).
    pub gx: &'a [f32],
    /// Per surface: the ground plane's rise along z per metre (`float32`).
    pub gz: &'a [f32],
}

/// The obstacles: which surfaces are solid (their height an obstacle) and, optionally, an extra obstacle height per
/// surface (NaN: none).
#[derive(Debug, Clone, Copy)]
pub struct Obstacles<'a> {
    /// Per surface: its height is an obstacle.
    pub solid: &'a [bool],
    /// Per surface: a further obstacle height (NaN for none).
    pub extra: Option<&'a [f32]>,
}

/// `navvehicle.obstacle_distance`: per surface, `f32(d)` of the first offset `(d, a, b)` (in the order given: the
/// reference sorts them by distance) at which an obstacle of column `(i + a, j + b)` rises above the surface's plane by
/// more than `lo` and at most `hi`; 99 where none does and for surfaces that are not candidates. `None` when the
/// arrays do not fit together (the caller then runs the reference, which raises).
#[must_use]
#[allow(clippy::many_single_char_names, reason = "the reference's names: s, n, i, j, k")]
pub fn obstacle_distance(
    s: &Surfaces<'_>,
    cand: &[bool],
    obstacles: &Obstacles<'_>,
    offsets: &[(f64, i64, i64)],
    pitch: f64,
    lo: f32,
    hi: f32,
) -> Option<Vec<f32>> {
    let n = s.y.len();
    let cols = s.nx.checked_mul(s.nz)?;
    if s.start.len() != cols + 1
        || s.gx.len() != n
        || s.gz.len() != n
        || cand.len() != n
        || obstacles.solid.len() != n
        || obstacles.extra.is_some_and(|e| e.len() != n)
        || s.start.windows(2).any(|w| w.first() > w.get(1))
        || s.start.last().copied() != Some(n)
    {
        return None;
    }
    // the plane's offsets as the reference's float32 scalars
    let steps: Vec<(f32, i64, i64, f32, f32)> = offsets
        .iter()
        .map(|&(d, a, b)| (d as f32, a, b, (a as f64 * pitch) as f32, (b as f64 * pitch) as f32))
        .collect();
    let (nx, nz) = (s.nx as i64, s.nz as i64);
    let mut out = vec![99.0f32; n];
    // column by column, in parallel: each column's surfaces are a contiguous run of `out`
    let mut runs: Vec<(usize, &mut [f32])> = Vec::with_capacity(cols);
    let mut rest: &mut [f32] = &mut out;
    for c in 0..cols {
        let len = s.start.get(c + 1)? - s.start.get(c)?;
        let (head, tail) = rest.split_at_mut(len);
        runs.push((c, head));
        rest = tail;
    }
    runs.into_par_iter().for_each(|(c, run)| {
        let (i, j) = ((c % s.nx) as i64, (c / s.nx) as i64);
        let first = s.start.get(c).copied().unwrap_or(0);
        for (r, slot) in run.iter_mut().enumerate() {
            let k = first + r;
            if !cand.get(k).copied().unwrap_or(false) {
                continue;
            }
            let (yk, gxk, gzk) = (
                s.y.get(k).copied().unwrap_or(f32::NAN),
                s.gx.get(k).copied().unwrap_or(0.0),
                s.gz.get(k).copied().unwrap_or(0.0),
            );
            for &(d, a, b, sa, sb) in &steps {
                let (ii, jj) = (i + a, j + b);
                if ii < 0 || jj < 0 || ii >= nx || jj >= nz {
                    continue;
                }
                let cc = (jj * nx + ii) as usize;
                let (m0, m1) = (
                    s.start.get(cc).copied().unwrap_or(0),
                    s.start.get(cc + 1).copied().unwrap_or(0),
                );
                let base = (yk + gxk * sa) + gzk * sb;
                let rises = |o: f32| {
                    let diff = o - base;
                    diff > lo && diff <= hi
                };
                let hit = (m0..m1).any(|m| {
                    (obstacles.solid.get(m).copied().unwrap_or(false) && rises(s.y.get(m).copied().unwrap_or(f32::NAN)))
                        || obstacles.extra.and_then(|e| e.get(m)).is_some_and(|&o| rises(o))
                });
                if hit {
                    *slot = d;
                    break;
                }
            }
        }
    });
    Some(out)
}

/// `WW2-GND1`: BF1943 ground-vehicle navigation profile (from `vehicleclasses1943` blueprints)
/// for Kynapse `VehicleData` worlds driven by DICE's `NTGround` Car/Tank driver.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ww2VehicleClass {
    /// Class name (`"jeep"` for Willys / Kurogane, `"tank"` for Sherman / Chi-Ha).
    pub name: &'static str,
    /// Clearance radius (m).
    pub radius_m: f64,
    /// Maximum traversable slope (degrees).
    pub slope_max_deg: f64,
    /// Maximum fordable water depth (m; `Vehicles` `WaterLevelAdjustment` is 1.6 m).
    pub max_water_depth_m: f64,
    /// Step climb limit (m; `Vehicles` `StepMax` is 0.4 m).
    pub step_max_m: f64,
}

impl Ww2VehicleClass {
    /// Returns the BF1943 ground-vehicle profile (`"jeep"` / `"willys"` / `"kurogane"`, `"tank"` / `"sherman"` / `"chiha"`).
    #[must_use]
    pub fn by_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "jeep" | "willys" | "kurogane" => Some(Self {
                name: "jeep",
                radius_m: 1.5,
                slope_max_deg: 28.0,
                max_water_depth_m: 1.2,
                step_max_m: 0.4,
            }),
            "tank" | "sherman" | "chiha" | "chi-ha" => Some(Self {
                name: "tank",
                radius_m: 1.8,
                slope_max_deg: 32.0,
                max_water_depth_m: 1.6,
                step_max_m: 0.4,
            }),
            _ => None,
        }
    }
}

/// Formats a Frostbite 1.5 `GameSharedResources.PathdataSectorOffsets` XML partition for
/// `Levels/<level>/Precomputed/<layer>/SectorOffsets` (`layer` = `"Infantry"` or `"Vehicle"`).
#[must_use]
pub fn sector_offsets_xml(level: &str, layer: &str, xoff: i64, zoff: i64, part_guid: &str, inst_guid: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n\
         <partition guid=\"{part_guid}\" primaryInstance=\"{inst_guid}\" exportMode=\"All\">\n\
         \t<instance guid=\"{inst_guid}\" type=\"GameSharedResources.PathdataSectorOffsets\" id=\"SectorOffsets\">\n\
         \t\t<field name=\"Name\">Levels/{level}/Precomputed/{layer}/SectorOffsets</field>\n\
         \t\t<field name=\"MemoryReportGroup\">MemoryReportGroup_default</field>\n\
         \t\t<field name=\"XOffset\">{xoff}</field>\n\
         \t\t<field name=\"ZOffset\">{zoff}</field>\n\
         \t</instance>\n\
         </partition>\n"
    )
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "unit test")]
mod tests {
    use super::*;

    #[test]
    fn ww2_vehicle_classes_and_sector_offsets_xml() {
        let jeep = Ww2VehicleClass::by_name("willys").expect("willys");
        assert_eq!((jeep.name, jeep.radius_m, jeep.max_water_depth_m), ("jeep", 1.5, 1.2));
        let tank = Ww2VehicleClass::by_name("sherman").expect("sherman");
        assert_eq!((tank.name, tank.radius_m, tank.max_water_depth_m), ("tank", 1.8, 1.6));
        assert!(Ww2VehicleClass::by_name("zero").is_none());

        let xml = sector_offsets_xml("wake_island_s", "Vehicle", -12, -12, "P-GUID", "I-GUID");
        assert!(xml.contains("Levels/wake_island_s/Precomputed/Vehicle/SectorOffsets"));
        assert!(xml.contains("<field name=\"XOffset\">-12</field>"));
        assert!(xml.contains("<field name=\"ZOffset\">-12</field>"));
    }

    #[test]
    fn vehicle_kind_spawns_roads_and_flood() {
        assert_eq!(vehicle_kind("Objects/Vehicles/Land/M1A2/M1A2"), "land");
        assert_eq!(vehicle_kind("Objects/Vehicles/Sea/PBL/PBL"), "sea");
        assert_eq!(vehicle_kind("Objects/Vehicles/Air/UH60/UH60"), "air");
        assert_eq!(vehicle_kind("Objects/Vehicles/Static/KORD/KORD"), "static");

        let xml = r#"
<instance guid="p1" type="Terrain.TerrainSplinePointData">
  <complex name="Position">0/1/0</complex>
</instance>
<instance guid="p2" type="Terrain.TerrainSplinePointData">
  <complex name="Position">4/1/0</complex>
</instance>
<instance guid="s1" type="Terrain.TerrainSplineData">
  <array name="Points"><item ref="p1"/><item ref="p2"/></array>
</instance>
<instance guid="v1" type="GameSharedResources.VehicleSpawnEntityData">
  <complex name="Transform">1/0/0/0/0/1/0/0/0/0/1/0/2/1/2</complex>
  <field name="Vehicle" ref="Objects/Vehicles/Land/Humvee/Humvee"/>
  <field name="Name">Tank1</field>
  <field name="Enabled">true</field>
</instance>
"#;
        let spawns = vehicle_spawns(xml);
        assert_eq!(spawns.len(), 1);
        assert_eq!(spawns[0].kind, "land");
        assert_eq!(spawns[0].pos, [2.0, 1.0, 2.0]);
        let roads = road_points(xml, 2.0);
        assert_eq!(roads.len(), 3);
        assert_eq!(roads[1], [2.0, 1.0, 0.0]);

        // 4 x 4 flat 1 m grid
        let start: Vec<usize> = (0..=16).collect();
        let s = Samples {
            nx: 4,
            nz: 4,
            pitch: 1.0,
            min_x: 0.0,
            min_z: 0.0,
            start: start.into(),
            y: vec![1.0; 16].into(),
            y_f32: true,
            normal: Normals::F32(vec![[0.0, 1.0, 0.0]; 16]),
            flags: vec![0; 16],
            hit: None,
            header: [0.0; 6],
        };
        let mut cand = vec![true; 16];
        cand[15] = false;
        let seeds = seed_surfaces(&s, &cand, &[[2.0, 1.0, 2.0]], SEED_REACH, SEED_DY);
        assert_eq!(seeds, vec![Some(10)]);
        let (gx, gz) = gradients_f32(&s);
        let kept = flood_per_sector(&s, &cand, &[10], STEP_MAX, &gx, &gz, FloodMode::Sector);
        assert_eq!(kept.iter().filter(|&&b| b).count(), 15);
    }

    #[test]
    fn nearest_obstacle_in_reach() {
        // 3 x 1 columns, one surface each; the right column has a wall 1 m above the ground
        let start = [0usize, 1, 2, 3];
        let y = [0.0f32, 0.0, 1.0];
        let zero = [0.0f32; 3];
        let s = Surfaces {
            nx: 3,
            nz: 1,
            start: &start,
            y: &y,
            gx: &zero,
            gz: &zero,
        };
        let solid = [false, false, true];
        let offs = [(0.0, 0, 0), (1.0, 1, 0), (1.0, -1, 0), (2.0, 2, 0)];
        let got = obstacle_distance(
            &s,
            &[true, true, false],
            &Obstacles {
                solid: &solid,
                extra: None,
            },
            &offs,
            1.0,
            0.4,
            4.0,
        );
        assert_eq!(got, Some(vec![2.0, 1.0, 99.0]));
        // the extra height counts as an obstacle; a NaN extra does not
        let extra = [f32::NAN, 0.5, f32::NAN];
        let got = obstacle_distance(
            &s,
            &[true, false, false],
            &Obstacles {
                solid: &[false; 3],
                extra: Some(&extra),
            },
            &offs,
            1.0,
            0.4,
            4.0,
        );
        assert_eq!(got, Some(vec![1.0, 99.0, 99.0]));
        // arrays that do not fit: None
        assert!(
            obstacle_distance(
                &s,
                &[true],
                &Obstacles {
                    solid: &solid,
                    extra: None
                },
                &offs,
                1.0,
                0.4,
                4.0
            )
            .is_none()
        );
    }
}
