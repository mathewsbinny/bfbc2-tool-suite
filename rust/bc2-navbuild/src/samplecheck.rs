//! `navsample.py`'s checks (round PX1): a sample run against an existing path-data file - `reference_cells` (the
//! file's areas rasterised onto the sample grid), `walkable`, `flood` and `compare`'s counts - and `info`'s figures.
//! The Python's arithmetic step for step: the even-odd test's float expressions in NumPy's order, the float32 heights
//! meeting the Python floats as float32 (NumPy 2, NEP 50), the layers merged in the file's area order.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "a port of Python: grid indices as NumPy holds them, indexes after their ranges are clipped, == as Python compares floats"
)]

use std::collections::{HashMap, VecDeque};

use bc2_formats::{hpd, kymesh};

use crate::walk::{Normals, Samples, weak};

/// `BLOCKED, FAULT = 1, 2`.
pub const BLOCKED: u8 = 1;
/// The fault flag.
pub const FAULT: u8 = 2;

/// One reference layer of a column: (min y, max y, coverage).
pub type Layer = (f64, f64, f64);

/// `navsample.walkable(s, slope_max_deg)`: per surface, the soldier fits and the ground is not too steep.
#[must_use]
pub fn walkable(s: &Samples, slope_max_deg: f64) -> Vec<bool> {
    let min_ny = slope_max_deg.to_radians().cos() - 0.01;
    (0..s.flags.len())
        .map(|k| {
            let ny = match &s.normal {
                Normals::F32(v) => f64::from(v[k][1]) >= weak(min_ny, true),
                Normals::F64(v) => v[k][1] >= min_ny,
            };
            (s.flags[k] & (BLOCKED | FAULT)) == 0 && ny
        })
        .collect()
}

/// A Python float against the run's heights: `s.y[k] <= c` with c as NumPy casts it.
fn h(s: &Samples, c: f64) -> f64 {
    weak(c, s.y_f32)
}

/// `navsample.reference_cells(s, hpd)`: {column: [(min y, max y, coverage)]}; `None` for a mesh the core does not
/// read or a boundary value that is not finite (the Python's own answer then).
#[must_use]
pub fn reference_cells(s: &Samples, f: &hpd::HpdFile<'_>) -> Option<HashMap<usize, Vec<Layer>>> {
    let mut cells: HashMap<usize, Vec<Layer>> = HashMap::new();
    let (nx, nz) = (s.nx as i64, s.nz as i64);
    for sec in &f.sectors {
        let m = kymesh::parse(sec.mesh).ok()?;
        for a in &m.areas {
            let p = |v: [f32; 3]| [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])];
            let mut segs: Vec<([f64; 3], [f64; 3])> = Vec::new();
            for line in &a.outline {
                for k in 0..line.len().saturating_sub(1) {
                    segs.push((p(line[k]), p(line[k + 1])));
                }
            }
            segs.extend(a.portals.iter().map(|b| (p(b.p0), p(b.p1))));
            segs.extend(a.border_portals.iter().map(|c| (p(c.p0), p(c.p1))));
            if segs.is_empty() {
                continue;
            }
            if segs
                .iter()
                .any(|(q, r)| q.iter().chain(r.iter()).any(|v| !v.is_finite()))
            {
                return None;
            }
            let pts = || segs.iter().flat_map(|(q, r)| [q, r]);
            // Python's min / max over floats (all finite here)
            let fold = |i: usize, lo: bool| {
                let mut it = pts().map(|q| q[i]);
                let first = it.next().unwrap_or(0.0);
                it.fold(
                    first,
                    |acc, v| if (lo && v < acc) || (!lo && v > acc) { v } else { acc },
                )
            };
            let (minx, maxx, minz, maxz) = (fold(0, true), fold(0, false), fold(2, true), fold(2, false));
            let i0 = 0i64.max(((minx - s.min_x) / s.pitch).ceil() as i64);
            let i1 = (nx - 1).min(((maxx - s.min_x) / s.pitch).floor() as i64);
            let j0 = 0i64.max(((minz - s.min_z) / s.pitch).ceil() as i64);
            let j1 = (nz - 1).min(((maxz - s.min_z) / s.pitch).floor() as i64);
            if i0 > i1 || j0 > j1 {
                continue;
            }
            let (lo, hi) = (fold(1, true), fold(1, false));
            let offs = [(0.25, 0.1), (-0.25, -0.1), (0.1, -0.25), (-0.1, 0.25)];
            let doffs: Vec<(f64, f64)> = offs.iter().map(|&(ox, oz)| (ox * s.pitch, oz * s.pitch)).collect();
            for j in j0..=j1 {
                let pz = s.min_z + j as f64 * s.pitch;
                for i in i0..=i1 {
                    let px = s.min_x + i as f64 * s.pitch;
                    let mut count = 0u8;
                    for &(dx, dz) in &doffs {
                        let (qx, qz) = (px + dx, pz + dz);
                        let mut inside = false;
                        for &([x1, _, z1], [x2, _, z2]) in &segs {
                            if z1 == z2 {
                                continue;
                            }
                            let cross = qz >= z1.min(z2) && qz < z1.max(z2);
                            let xi = x1 + (qz - z1) * (x2 - x1) / (z2 - z1);
                            inside ^= cross && qx < xi;
                        }
                        count += u8::from(inside);
                    }
                    if count == 0 {
                        continue;
                    }
                    let layers = cells.entry((j * nx + i) as usize).or_default();
                    let cov = f64::from(count) / 4.0;
                    if let Some(l) = layers.iter_mut().find(|(l2, h2, _)| lo <= h2 + 0.6 && *l2 <= hi + 0.6) {
                        *l = (lo.min(l.0), hi.max(l.1), cov.max(l.2));
                    } else {
                        layers.push((lo, hi, cov));
                    }
                }
            }
        }
    }
    Some(cells)
}

/// `navsample.flood(s, ok, seeds, max_dy)`: the surfaces reachable from the seeds over walkable neighbours
/// (4-connected, |dy| <= `max_dy`).
#[must_use]
pub fn flood(s: &Samples, ok: &[bool], seeds: &[usize], max_dy: f64) -> Vec<bool> {
    let mut reach = vec![false; s.y.len()];
    let mut q: VecDeque<usize> = VecDeque::new();
    for &k in seeds {
        if ok[k] && !reach[k] {
            reach[k] = true;
            q.push_back(k);
        }
    }
    let col_of = column_of(s);
    while let Some(k) = q.pop_front() {
        let c = col_of[k];
        let (i, j) = ((c % s.nx) as i64, (c / s.nx) as i64);
        for (di, dj) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
            let (ni, nj) = (i + di, j + dj);
            if !(0 <= ni && ni < s.nx as i64 && 0 <= nj && nj < s.nz as i64) {
                continue;
            }
            let cc = nj as usize * s.nx + ni as usize;
            for n in s.start[cc]..s.start[cc + 1] {
                if ok[n] && !reach[n] && (s.y[n] - s.y[k]).abs() <= max_dy {
                    reach[n] = true;
                    q.push_back(n);
                }
            }
        }
    }
    reach
}

/// Each surface's column (`np.repeat(np.arange(nx * nz), np.diff(start))`).
#[must_use]
pub fn column_of(s: &Samples) -> Vec<usize> {
    let mut out = vec![0usize; s.y.len()];
    for c in 0..s.nx * s.nz {
        for slot in &mut out[s.start[c]..s.start[c + 1]] {
            *slot = c;
        }
    }
    out
}

/// `compare`'s figures and its picture's status grid (0 none, 1 both, 2 only reference, 3 only ours, 4 cut cell;
/// row-major j then i).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    /// Reference layers fully inside a cell, found walkable.
    pub tp: usize,
    /// Reference layers fully inside a cell, missed.
    pub missed: usize,
    /// Cut cells marked walkable.
    pub part_yes: usize,
    /// Cut cells not marked.
    pub part_no: usize,
    /// Extra walkable surfaces connected to the matched ones.
    pub fp: usize,
    /// Walkable surfaces not matched.
    pub fp_raw: usize,
    /// The status grid.
    pub status: Vec<u8>,
}

/// `navsample.compare(s, hpd, slope=40, step=0.28, tol=0.6)`'s counts; `None` where [`reference_cells`] refuses.
#[must_use]
pub fn compare(s: &Samples, f: &hpd::HpdFile<'_>, slope: f64, step: f64, tol: f64) -> Option<Compared> {
    let reference = reference_cells(s, f)?;
    let ok = walkable(s, slope);
    let (mut tp, mut missed, mut part_yes, mut part_no) = (0, 0, 0, 0);
    let mut matched = vec![false; s.y.len()];
    let mut status = vec![0u8; s.nx * s.nz];
    for c in 0..s.nx * s.nz {
        let Some(layers) = reference.get(&c) else {
            continue;
        };
        for &(lo, hi, cov) in layers {
            let (a, b) = (h(s, lo - tol), h(s, hi + tol));
            let mut hit = false;
            for k in s.start[c]..s.start[c + 1] {
                if ok[k] && a <= s.y[k] && s.y[k] <= b {
                    matched[k] = true;
                    hit = true;
                }
            }
            if cov < 1.0 {
                part_yes += usize::from(hit);
                part_no += usize::from(!hit);
                status[c] = status[c].max(4);
            } else if hit {
                tp += 1;
                status[c] = 1;
            } else {
                missed += 1;
                status[c] = 2;
            }
        }
    }
    let t = s.pitch * slope.to_radians().tan();
    let max_dy = (if t > step { t } else { step }) + 0.05;
    let seeds: Vec<usize> = (0..matched.len()).filter(|&k| matched[k]).collect();
    let reach = flood(s, &ok, &seeds, max_dy);
    let col_of = column_of(s);
    let mut fp = 0;
    for k in 0..reach.len() {
        if reach[k] && !matched[k] {
            fp += 1;
            if status[col_of[k]] == 0 {
                status[col_of[k]] = 3;
            }
        }
    }
    let fp_raw = (0..ok.len()).filter(|&k| ok[k] && !matched[k]).count();
    Some(Compared {
        tp,
        missed,
        part_yes,
        part_no,
        fp,
        fp_raw,
        status,
    })
}

/// `navsample.py info`'s figures: (most surfaces in a column, blocked, faults, walkable).
#[must_use]
pub fn info(s: &Samples) -> (usize, usize, usize, usize) {
    let most = (0..s.nx * s.nz).map(|c| s.start[c + 1] - s.start[c]).max().unwrap_or(0);
    let blocked = s.flags.iter().filter(|&&f| f & BLOCKED != 0).count();
    let faults = s.flags.iter().filter(|&&f| f & FAULT != 0).count();
    let ok = walkable(s, 40.0).iter().filter(|&&b| b).count();
    (most, blocked, faults, ok)
}

/// `navwalk.OUTLINE_Y_OFFSET`: outline heights in `pathdata.hpd` = ground + `EntityHeight / 2`.
pub const OUTLINE_Y_OFFSET: f64 = 0.95;

/// `navwalk.score(s, keep, hpd, tol)`'s figures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkScore {
    /// Reference layers fully inside a cell (`cov >= 1`).
    pub reference: usize,
    /// Percentage of reference layers found in the exact column.
    pub found: f64,
    /// Percentage of reference layers found within one cell (0 or 1 cell away).
    pub found_near: f64,
    /// Percentage of extra kept surfaces (relative to `reference`).
    pub extra: f64,
    /// Percentage of extra kept surfaces with no reference layer within one cell.
    pub extra_far: f64,
    /// Agreement within one cell: `100 - ((full - found - near) + far) / max(full + far, 1) * 100`.
    pub within_one_cell: f64,
}

/// `navwalk.score(s, keep, hpd, tol=0.6)`: DICE layers (cells fully inside an area) found exactly / within one cell,
/// and kept surfaces with no reference layer at that height in the cell or its neighbours.
#[must_use]
pub fn score(s: &Samples, keep: &[bool], f: &hpd::HpdFile<'_>, tol: f64) -> Option<WalkScore> {
    let raw_ref = reference_cells(s, f)?;
    let reference: HashMap<usize, Vec<Layer>> = raw_ref
        .into_iter()
        .map(|(c, layers)| {
            (
                c,
                layers
                    .into_iter()
                    .map(|(lo, hi, cv)| (lo - OUTLINE_Y_OFFSET, hi - OUTLINE_Y_OFFSET, cv))
                    .collect(),
            )
        })
        .collect();
    let col_of = column_of(s);
    let kept_near = |c: usize, lo: f64, hi: f64, r: isize| -> bool {
        let i = (c % s.nx) as isize;
        let j = (c / s.nx) as isize;
        for dj in -r..=r {
            for di in -r..=r {
                let a = i + di;
                let b = j + dj;
                if a >= 0 && (a as usize) < s.nx && b >= 0 && (b as usize) < s.nz {
                    let cc = (b as usize) * s.nx + (a as usize);
                    for n in s.start[cc]..s.start[cc + 1] {
                        if keep[n] && lo - tol <= s.y[n] && s.y[n] <= hi + tol {
                            return true;
                        }
                    }
                }
            }
        }
        false
    };
    let (mut full, mut found, mut near) = (0usize, 0usize, 0usize);
    #[allow(clippy::iter_over_hash_type, reason = "accumulates commutative counts only")]
    for (&c, layers) in &reference {
        for &(lo, hi, cov) in layers {
            if cov < 1.0 {
                continue;
            }
            full += 1;
            if kept_near(c, lo, hi, 0) {
                found += 1;
            } else if kept_near(c, lo, hi, 1) {
                near += 1;
            }
        }
    }
    let (mut extra, mut far) = (0usize, 0usize);
    for (k, &is_kept) in keep.iter().enumerate() {
        if !is_kept {
            continue;
        }
        let c = col_of[k];
        let yk = s.y[k];
        if reference
            .get(&c)
            .is_some_and(|ls| ls.iter().any(|&(lo, hi, _)| lo - tol <= yk && yk <= hi + tol))
        {
            continue;
        }
        extra += 1;
        let i = (c % s.nx) as isize;
        let j = (c / s.nx) as isize;
        let mut any_near = false;
        'outer: for dj in -1isize..=1 {
            for di in -1isize..=1 {
                let a = i + di;
                let b = j + dj;
                if a >= 0 && (a as usize) < s.nx && b >= 0 && (b as usize) < s.nz {
                    let cc = (b as usize) * s.nx + (a as usize);
                    if reference
                        .get(&cc)
                        .is_some_and(|ls| ls.iter().any(|&(lo, hi, _)| lo - tol <= yk && yk <= hi + tol))
                    {
                        any_near = true;
                        break 'outer;
                    }
                }
            }
        }
        if !any_near {
            far += 1;
        }
    }
    let full_f = full as f64;
    let within = 100.0 - ((full - found - near) + far) as f64 / (full + far).max(1) as f64 * 100.0;
    Some(WalkScore {
        reference: full,
        found: found as f64 / full_f * 100.0,
        found_near: (found + near) as f64 / full_f * 100.0,
        extra: extra as f64 / full_f * 100.0,
        extra_far: far as f64 / full_f * 100.0,
        within_one_cell: within,
    })
}
