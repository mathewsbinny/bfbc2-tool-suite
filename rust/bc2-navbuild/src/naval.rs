//! Naval / water navigation mesh builder (`WW2-NAV1`): builds a 1 m Kynapse-compatible water-surface
//! walkability grid from a level's `<terrain>.water.mesh.res` and `samples_08.npz`, enforcing:
//! 1. Minimum keel draft (`water_top - seabed >= min_draft_m`),
//! 2. Overhead bridge/dock clearance (no solid obstacle in `[water_top - 0.1, water_top + mast_height_m]`),
//! 3. Horizontal hull clearance (`hull_radius_m`) from dry land, shoals, piers, rocks, and bridge pilings,
//! 4. Amphibious beach-landing zone detection (`bfbc2-traversal` v2 `kind: "landing"` links).

use std::collections::{BTreeMap, VecDeque};

use rayon::prelude::*;

use crate::NavError;
use crate::graphfile::SectorGraph;
use crate::pyjson::Value;
use crate::vehicle::{self, VehicleSpawn};
use crate::walk::{self, Normals, Samples};

/// Naval vessel navigation profile (RHIB/PBL patrol boat, Jetski/PWC, or Higgins/LCRS landing craft).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavalProfile {
    /// Profile name (`"rhib"`, `"jetski"`, `"landingcraft"`).
    pub name: &'static str,
    /// Minimum navigable water depth (`water_top - seabed`, m).
    pub min_draft_m: f64,
    /// Horizontal hull clearance from land, shoals, piers, and pilings (m).
    pub hull_radius_m: f64,
    /// Required vertical clearance above the water surface under bridges/docks (m).
    pub mast_height_m: f64,
    /// Maximum beach ground slope for amphibious landing links (degrees).
    pub max_beach_slope_deg: f64,
    /// Minimum spacing between emitted shoreline landing links (m).
    pub landing_spacing_m: f64,
}

impl Default for NavalProfile {
    fn default() -> Self {
        Self {
            name: "rhib",
            min_draft_m: 1.2,
            hull_radius_m: 3.5,
            mast_height_m: 3.5,
            max_beach_slope_deg: 22.0,
            landing_spacing_m: 20.0,
        }
    }
}

impl NavalProfile {
    /// Look up a naval profile by class/vessel name.
    #[must_use]
    pub fn by_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "rhib" | "boat" | "pbl" | "patrol" => Some(Self::default()),
            "jetski" | "pwc" => Some(Self {
                name: "jetski",
                min_draft_m: 0.7,
                hull_radius_m: 2.0,
                mast_height_m: 2.2,
                max_beach_slope_deg: 24.0,
                landing_spacing_m: 15.0,
            }),
            "landingcraft" | "lcrs" | "higgins" | "lcvp" | "daihatsu" => Some(Self {
                name: "landingcraft",
                min_draft_m: 0.9,
                hull_radius_m: 4.5,
                mast_height_m: 3.8,
                max_beach_slope_deg: 18.0,
                landing_spacing_m: 25.0,
            }),
            _ => None,
        }
    }
}

/// An amphibious shoreline landing pair connecting navigable water to a gentle walkable beach.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LandingZone {
    /// Navigable water point (`[x, water_y, z]`) where the boat approaches.
    pub water_pos: [f64; 3],
    /// Walkable beach point (`[x, ground_y, z]`) where disembarking infantry step ashore.
    pub beach_pos: [f64; 3],
    /// Horizontal distance between `water_pos` and `beach_pos` (m).
    pub distance_m: f64,
}

/// Output of [`build_naval_grid`]: synthetic 1 m water-surface `Samples`, kept mask, landing zones, and stats.
#[derive(Debug, Clone)]
pub struct NavalGrid {
    /// 1 m water-surface sample grid (1 surface per column; `keep[c]` marks navigable water).
    pub samples: Samples,
    /// Navigable water mask aligned with `samples.y`.
    pub keep: Vec<bool>,
    /// Detected amphibious beach-landing zones along the navigable coastline.
    pub landings: Vec<LandingZone>,
    /// Total columns with water mesh coverage.
    pub water_cols: usize,
    /// Columns passing draft + overhead clearance before hull-radius erosion.
    pub raw_water_cols: usize,
    /// Columns passing hull-radius clearance before flood.
    pub cand_cols: usize,
    /// Columns kept after seeding & flood (navigable water area in m²).
    pub kept_cols: usize,
    /// Number of `"sea"` vehicle spawns matched as seeds.
    pub sea_seeds_matched: usize,
}

/// Build the 1 m naval walkability grid and amphibious beach-landing zones from `s8` and the level's water mesh.
///
/// # Errors
/// Returns [`NavError`] if `water_tops` fails due to malformed water geometry.
#[expect(
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    reason = "complete 1m water draft/clearance/flood + amphibious shoreline detector"
)]
pub fn build_naval_grid(
    s8: &Samples,
    water_verts: &[[f64; 3]],
    water_tris: &[[i64; 3]],
    spawns: &[VehicleSpawn],
    profile: &NavalProfile,
) -> Result<NavalGrid, NavError> {
    let (s1, _) = vehicle::resample(s8, 1.0);
    let nx = s1.nx;
    let nz = s1.nz;
    let cols = nx.saturating_mul(nz);
    let top = walk::water_tops(nx, nz, s1.pitch, s1.min_x, s1.min_z, water_verts, water_tris)?;

    let mut raw_water = vec![false; cols];
    let mut beach_y = vec![f64::NAN; cols];
    let mut water_cols = 0usize;
    let mut raw_water_cols = 0usize;

    let slope_cos_min = profile.max_beach_slope_deg.to_radians().cos();

    for c in 0..cols {
        let wt = top.get(c).copied().unwrap_or(f64::NEG_INFINITY);
        if !wt.is_finite() {
            // Check dry-land beach candidates adjacent to water (normal gentle slope).
            if let (Some(&a), Some(&b)) = (s1.start.get(c), s1.start.get(c + 1)) {
                for k in a..b {
                    let ny = match &s1.normal {
                        Normals::F32(v) => f64::from(v.get(k).map_or(0.0, |n| n[1])),
                        Normals::F64(v) => v.get(k).map_or(0.0, |n| n[1]),
                    };
                    if ny >= slope_cos_min {
                        let y = s1.y.get(k).copied().unwrap_or(f64::NAN);
                        if y.is_finite()
                            && let Some(slot) = beach_y.get_mut(c)
                            && (!slot.is_finite() || y > *slot)
                        {
                            *slot = y;
                        }
                    }
                }
            }
            continue;
        }
        water_cols += 1;

        let mut seabed = f64::NEG_INFINITY;
        let mut has_low_overhead = false;
        let mut best_beach = f64::NAN;

        if let (Some(&a), Some(&b)) = (s1.start.get(c), s1.start.get(c + 1)) {
            for k in a..b {
                let y = s1.y.get(k).copied().unwrap_or(f64::NAN);
                if !y.is_finite() {
                    continue;
                }
                if y < wt - 0.1 {
                    seabed = seabed.max(y);
                } else if y <= wt + profile.mast_height_m {
                    has_low_overhead = true;
                }
                let ny = match &s1.normal {
                    Normals::F32(v) => f64::from(v.get(k).map_or(0.0, |n| n[1])),
                    Normals::F64(v) => v.get(k).map_or(0.0, |n| n[1]),
                };
                if ny >= slope_cos_min && y >= wt - 1.2 && y <= wt + 1.5 && (!best_beach.is_finite() || y > best_beach)
                {
                    best_beach = y;
                }
            }
        }

        let depth = if seabed.is_finite() { wt - seabed } else { 99.0 };
        if depth >= profile.min_draft_m && !has_low_overhead {
            if let Some(slot) = raw_water.get_mut(c) {
                *slot = true;
            }
            raw_water_cols += 1;
        } else if best_beach.is_finite()
            && let Some(slot) = beach_y.get_mut(c)
        {
            *slot = best_beach;
        }
    }

    // Horizontal hull clearance: a water cell is navigable iff every column within `hull_radius_m` is `raw_water`.
    let rad_cells = (profile.hull_radius_m / s1.pitch).ceil() as i64;
    let r2 = profile.hull_radius_m * profile.hull_radius_m;
    let mut disk: Vec<(i64, i64)> = Vec::new();
    for dj in -rad_cells..=rad_cells {
        for di in -rad_cells..=rad_cells {
            if di == 0 && dj == 0 {
                continue;
            }
            let d2 = (di as f64 * s1.pitch).powi(2) + (dj as f64 * s1.pitch).powi(2);
            if d2 <= r2 + 1e-6 {
                disk.push((di, dj));
            }
        }
    }

    let nxi = nx as i64;
    let nzi = nz as i64;
    let cand: Vec<bool> = (0..cols)
        .into_par_iter()
        .map(|c| {
            if !raw_water.get(c).copied().unwrap_or(false) {
                return false;
            }
            let i = (c % nx) as i64;
            let j = (c / nx) as i64;
            for &(di, dj) in &disk {
                let ii = i + di;
                let jj = j + dj;
                if ii < 0 || jj < 0 || ii >= nxi || jj >= nzi {
                    return false;
                }
                let nc = (jj * nxi + ii) as usize;
                if !raw_water.get(nc).copied().unwrap_or(false) {
                    return false;
                }
            }
            true
        })
        .collect();
    let cand_cols = cand.iter().filter(|&&b| b).count();

    // Seed from `"sea"` vehicle spawns; if none match (e.g. map with open water but no boat spawns placed),
    // fall back to seeding every connected water component of >= 200 m².
    let mut seeds: Vec<usize> = Vec::new();
    let mut sea_seeds_matched = 0usize;
    let snap_r = 12i64;
    for sp in spawns.iter().filter(|s| s.kind == "sea") {
        let ci = ((sp.pos[0] - s1.min_x) / s1.pitch).round() as i64;
        let cj = ((sp.pos[2] - s1.min_z) / s1.pitch).round() as i64;
        let mut best: Option<(usize, i64)> = None;
        for dj in -snap_r..=snap_r {
            for di in -snap_r..=snap_r {
                let d2 = di * di + dj * dj;
                if d2 > snap_r * snap_r {
                    continue;
                }
                let ii = ci + di;
                let jj = cj + dj;
                if ii < 0 || jj < 0 || ii >= nxi || jj >= nzi {
                    continue;
                }
                let nc = (jj * nxi + ii) as usize;
                if cand.get(nc).copied().unwrap_or(false) && best.is_none_or(|(_, bd)| d2 < bd) {
                    best = Some((nc, d2));
                }
            }
        }
        if let Some((nc, _)) = best {
            seeds.push(nc);
            sea_seeds_matched += 1;
        }
    }

    let mut keep = vec![false; cols];
    let flood_from = |starts: &[usize], out: &mut [bool]| {
        let mut q = VecDeque::new();
        for &sc in starts {
            if cand.get(sc).copied().unwrap_or(false) && !out.get(sc).copied().unwrap_or(true) {
                if let Some(slot) = out.get_mut(sc) {
                    *slot = true;
                }
                q.push_back(sc);
            }
        }
        while let Some(c) = q.pop_front() {
            let i = (c % nx) as i64;
            let j = (c / nx) as i64;
            let wt = top.get(c).copied().unwrap_or(0.0);
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (ii, jj) = (i + di, j + dj);
                if ii < 0 || jj < 0 || ii >= nxi || jj >= nzi {
                    continue;
                }
                let nc = (jj * nxi + ii) as usize;
                if cand.get(nc).copied().unwrap_or(false)
                    && !out.get(nc).copied().unwrap_or(true)
                    && (top.get(nc).copied().unwrap_or(f64::NEG_INFINITY) - wt).abs() <= 0.5
                {
                    if let Some(slot) = out.get_mut(nc) {
                        *slot = true;
                    }
                    q.push_back(nc);
                }
            }
        }
    };

    if seeds.is_empty() {
        // Fallback: keep all connected open-water bodies >= 200 m².
        let mut seen = vec![false; cols];
        for c in 0..cols {
            if !cand.get(c).copied().unwrap_or(false) || seen.get(c).copied().unwrap_or(true) {
                continue;
            }
            let mut comp = Vec::new();
            let mut q = VecDeque::new();
            if let Some(slot) = seen.get_mut(c) {
                *slot = true;
            }
            q.push_back(c);
            while let Some(u) = q.pop_front() {
                comp.push(u);
                let i = (u % nx) as i64;
                let j = (u / nx) as i64;
                let wt = top.get(u).copied().unwrap_or(0.0);
                for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (ii, jj) = (i + di, j + dj);
                    if ii < 0 || jj < 0 || ii >= nxi || jj >= nzi {
                        continue;
                    }
                    let nc = (jj * nxi + ii) as usize;
                    if cand.get(nc).copied().unwrap_or(false)
                        && !seen.get(nc).copied().unwrap_or(true)
                        && (top.get(nc).copied().unwrap_or(f64::NEG_INFINITY) - wt).abs() <= 0.5
                    {
                        if let Some(slot) = seen.get_mut(nc) {
                            *slot = true;
                        }
                        q.push_back(nc);
                    }
                }
            }
            if comp.len() >= 200 {
                for u in comp {
                    if let Some(slot) = keep.get_mut(u) {
                        *slot = true;
                    }
                }
            }
        }
    } else {
        flood_from(&seeds, &mut keep);
    }

    let kept_cols = keep.iter().filter(|&&b| b).count();

    // Detect amphibious beach-landing zones along the navigable boundary of `keep`.
    let reach = (profile.hull_radius_m + 4.0).ceil() as i64;
    let mut raw_landings: Vec<LandingZone> = Vec::new();
    for c in 0..cols {
        if !keep.get(c).copied().unwrap_or(false) {
            continue;
        }
        let i = (c % nx) as i64;
        let j = (c / nx) as i64;
        // Only inspect boundary cells of `keep` (adjacent to a non-keep column).
        let is_edge = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(di, dj)| {
            let (ii, jj) = (i + di, j + dj);
            ii < 0 || jj < 0 || ii >= nxi || jj >= nzi || !keep.get((jj * nxi + ii) as usize).copied().unwrap_or(false)
        });
        if !is_edge {
            continue;
        }
        let wt = top.get(c).copied().unwrap_or(0.0);
        let mut best_beach: Option<(i64, i64, f64, f64)> = None;
        for dj in -reach..=reach {
            for di in -reach..=reach {
                let d2 = (di * di + dj * dj) as f64;
                if d2 < 1.0 || d2 > (reach * reach) as f64 {
                    continue;
                }
                let (ii, jj) = (i + di, j + dj);
                if ii < 0 || jj < 0 || ii >= nxi || jj >= nzi {
                    continue;
                }
                let nc = (jj * nxi + ii) as usize;
                let by = beach_y.get(nc).copied().unwrap_or(f64::NAN);
                if by.is_finite() && (by - wt).abs() <= 1.5 && best_beach.is_none_or(|(_, _, _, bd)| d2 < bd) {
                    best_beach = Some((ii, jj, by, d2));
                }
            }
        }
        if let Some((bi, bj, by, d2)) = best_beach {
            raw_landings.push(LandingZone {
                water_pos: [s1.min_x + i as f64 * s1.pitch, wt, s1.min_z + j as f64 * s1.pitch],
                beach_pos: [s1.min_x + bi as f64 * s1.pitch, by, s1.min_z + bj as f64 * s1.pitch],
                distance_m: d2.sqrt() * s1.pitch,
            });
        }
    }

    // Greedily thin landings by shortest water-to-beach distance, spaced >= `landing_spacing_m`.
    raw_landings.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
    let mut landings: Vec<LandingZone> = Vec::new();
    let min_sp2 = profile.landing_spacing_m * profile.landing_spacing_m;
    for lz in raw_landings {
        let too_close = landings.iter().any(|prev| {
            let dx = prev.water_pos[0] - lz.water_pos[0];
            let dz = prev.water_pos[2] - lz.water_pos[2];
            dx * dx + dz * dz < min_sp2
        });
        if !too_close {
            landings.push(lz);
        }
    }

    // Build synthetic 1-surface-per-column `Samples` at `y = water_top` for Kynapse Stages 1–4.
    let y_vec: Vec<f64> = (0..cols)
        .map(|c| {
            let wt = top.get(c).copied().unwrap_or(0.0);
            if wt.is_finite() { wt } else { 0.0 }
        })
        .collect();
    let start: Vec<usize> = (0..=cols).collect();
    let water_samples = Samples {
        nx,
        nz,
        pitch: s1.pitch,
        min_x: s1.min_x,
        min_z: s1.min_z,
        start: start.into(),
        y: y_vec.into(),
        y_f32: false,
        normal: Normals::F32(vec![[0.0, 1.0, 0.0]; cols]),
        flags: vec![0; cols],
        hit: None,
        header: s1.header,
    };

    Ok(NavalGrid {
        samples: water_samples,
        keep,
        landings,
        water_cols,
        raw_water_cols,
        cand_cols,
        kept_cols,
        sea_seeds_matched,
    })
}

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// Format a `bfbc2-traversal` v2 JSON side file containing amphibious `kind: "landing"` links snapped to
/// their nearest naval route nodes in `graphs`.
#[must_use]
pub fn naval_traversal_json(
    level: &str,
    pathdata_name: &str,
    sha1: &str,
    profile: &NavalProfile,
    graphs: &[SectorGraph],
    landings: &[LandingZone],
) -> String {
    // Collect unique naval route nodes with their positions.
    let mut nodes: BTreeMap<u32, [f64; 3]> = BTreeMap::new();
    for g in graphs {
        for n in &g.nodes {
            nodes.entry(n.id).or_insert(n.pos);
        }
    }
    let mut links = Vec::new();
    for lz in landings {
        let nearest = nodes
            .iter()
            .map(|(&id, &pos)| {
                let d = (pos[0] - lz.water_pos[0]).hypot(pos[2] - lz.water_pos[2]);
                (id, pos, d)
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let Some((nid, npos, ndist)) = nearest else {
            continue;
        };
        if ndist > 35.0 {
            continue;
        }
        links.push(Value::dict([
            ("kind", Value::Str("landing".into())),
            ("two-way", Value::Bool(true)),
            ("bottom", Value::floats(&lz.water_pos.map(r3))),
            ("top", Value::floats(&lz.beach_pos.map(r3))),
            ("rise", Value::Float(r2(lz.beach_pos[1] - lz.water_pos[1]))),
            ("length", Value::Float(r2(lz.distance_m))),
            (
                "bottom_node",
                Value::dict([
                    ("id", Value::Int(i128::from(nid))),
                    ("pos", Value::floats(&npos.map(r3))),
                    ("distance", Value::Float(r2(ndist))),
                ]),
            ),
            ("profile", Value::Str(profile.name.into())),
            ("in_graph", Value::Bool(false)),
            ("by", Value::Str("k-navbuild-naval".into())),
            ("when", Value::Null),
        ]));
    }
    crate::navfeat::side_file(level, pathdata_name, sha1, links)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "unit test")]
mod tests {
    use super::*;

    fn flat_sea_with_beach_and_bridges() -> (Samples, Vec<[f64; 3]>, Vec<[i64; 3]>) {
        // 30 x 30 grid at 0.8 m -> ~24 x 24 m at 1 m:
        // x < 4: dry beach at y = 10.3; x >= 4: seabed at y = 7.0 (water at y = 10.0 -> 3.0 m deep)
        // x in [12..14], z in [0..30]: low bridge deck at y = 11.5 (clearance 1.5 m < 3.5 m mast -> blocked!)
        // x in [20..22], z in [0..30]: high bridge deck at y = 16.0 (clearance 6.0 m > 3.5 m mast -> navigable!)
        let nx = 32usize;
        let nz = 32usize;
        let mut start = Vec::with_capacity(nx * nz + 1);
        let mut y = Vec::new();
        let mut normal = Vec::new();
        for _j in 0..nz {
            for i in 0..nx {
                start.push(y.len());
                let wx = i as f64 * 0.8;
                if wx < 4.0 {
                    y.push(10.3);
                    normal.push([0.0f32, 1.0, 0.0]);
                } else {
                    y.push(7.0);
                    normal.push([0.0f32, 1.0, 0.0]);
                    if (12.0..=13.6).contains(&wx) {
                        y.push(11.5);
                        normal.push([0.0f32, 1.0, 0.0]);
                    } else if (20.0..=21.6).contains(&wx) {
                        y.push(16.0);
                        normal.push([0.0f32, 1.0, 0.0]);
                    }
                }
            }
        }
        start.push(y.len());
        let s8 = Samples {
            nx,
            nz,
            pitch: 0.8,
            min_x: 0.0,
            min_z: 0.0,
            start: start.into(),
            y: y.into(),
            y_f32: false,
            normal: Normals::F32(normal),
            flags: vec![0; nx * nz * 2],
            hit: None,
            header: [0.0; 6],
        };
        let wv = vec![
            [0.0, 10.0, 0.0],
            [30.0, 10.0, 0.0],
            [30.0, 10.0, 30.0],
            [0.0, 10.0, 30.0],
        ];
        let wt = vec![[0, 1, 2], [0, 2, 3]];
        (s8, wv, wt)
    }

    #[test]
    fn naval_grid_enforces_draft_hull_clearance_bridges_and_landings() {
        let (s8, wv, wt) = flat_sea_with_beach_and_bridges();
        let prof = NavalProfile::by_name("jetski").expect("jetski");
        let spawn = VehicleSpawn {
            name: "Boat1".into(),
            vehicle: "Objects/Vehicles/Sea/PWC/PWC".into(),
            kind: "sea",
            pos: [8.0, 10.0, 12.0],
            enabled: true,
        };
        let g = build_naval_grid(&s8, &wv, &wt, &[spawn], &prof).expect("naval grid");
        assert_eq!(g.sea_seeds_matched, 1);
        assert!(g.kept_cols > 20, "open water left of low bridge should be kept");
        // Column at x=8, z=12 should be navigable; x=13 (low bridge) should be blocked; x=20 (past low bridge)
        // is unreachable from the x=8 spawn because the low bridge blocks mast clearance.
        let at = |x: usize, z: usize| g.keep.get(z * g.samples.nx + x).copied().unwrap_or(false);
        assert!(at(8, 12), "open deep water should be navigable");
        assert!(!at(13, 12), "low bridge (1.5 m clearance) must block boat");
        assert!(!at(4, 12), "shoreline within hull_radius must be eroded");
        assert!(
            !g.landings.is_empty(),
            "gentle beach beside navigable water must emit landing zone"
        );

        // Now spawn on the high-bridge side (x=18) -> passes cleanly under high bridge at x=21!
        let spawn_hi = VehicleSpawn {
            name: "Boat2".into(),
            vehicle: "Objects/Vehicles/Sea/PWC/PWC".into(),
            kind: "sea",
            pos: [18.0, 10.0, 12.0],
            enabled: true,
        };
        let g2 = build_naval_grid(&s8, &wv, &wt, &[spawn_hi], &prof).expect("naval grid 2");
        assert!(
            g2.keep.get(12 * g2.samples.nx + 21).copied().unwrap_or(false),
            "high bridge (6 m clearance) must be passable"
        );
    }
}
