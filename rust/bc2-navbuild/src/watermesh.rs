//! `navwater_mesh.py` (round PX1, ported as it is: the boats' navigation side file is a prototype the ROADMAP's later
//! rounds replace): a grid of cells over a level's water - water, blocked (terrain, in-game samples or object
//! collision in the hull band), navigable, free for the hull's centre -, its regions, route nodes and edges with
//! repair paths, shore links to infantry ground, the sea-vehicle spawns attached, the structural checks and the routes
//! from the spawns. The Python's arithmetic and order step for step: NumPy's `round` (`rint(x * 10 ** n) / 10 ** n`)
//! where the Python rounds a NumPy float, Python's where it rounds a Python float, `np.linspace`, `math.hypot` /
//! `math.dist` (CPython's own), `np.hypot` (the C library's), `default_rng(0).choice` ([`crate::npyrandom`]).
//!
//! One figure may differ: `validate`'s sampled sight coverage takes the 24 nearest nodes by `np.argsort`, whose order
//! of equal distances is NumPy's SIMD sort's; the port takes them in index order and counts the samples where the
//! cut through equal distances could change the answer ([`Validation::ambiguous`]).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::type_complexity,
    reason = "a port of Python: grid indices as NumPy holds them, indexes after their ranges are checked, the Python's names and functions' shape"
)]

use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet, VecDeque};

use bc2_formats::terrain::Heightfield;

use crate::pyjson::Value;
use crate::pymath::{self, round_to};
use crate::walk::Samples;

/// `BLOCK`: cells per node block side.
pub const BLOCK: i64 = 8;
/// `EDGE_BLOCKS`.
pub const EDGE_BLOCKS: i64 = 2;
/// `WADE_DEPTH`.
pub const WADE_DEPTH: f64 = 1.5;
/// `DOCK_RISE`.
pub const DOCK_RISE: f64 = 3.0;
/// `SHORE_SPACING`.
pub const SHORE_SPACING: f64 = 20.0;
/// Cell flags.
pub const F_WATER: u8 = 1;
/// Blocked.
pub const F_BLOCKED: u8 = 2;
/// Navigable.
pub const F_NAV: u8 = 4;
/// Free for the hull's centre.
pub const F_FREE: u8 = 8;
/// Terrain above the surface.
pub const F_DRY: u8 = 16;
/// `NODE_SNAP`.
pub const NODE_SNAP: f64 = 10.0;
/// `SPAWN_LAUNCH`.
pub const SPAWN_LAUNCH: f64 = 15.0;
/// `navwalk.CHARACTER_SHAPE_VTABLE`.
pub const CHARACTER_SHAPE_VTABLE: u32 = 0x0148_3378;

/// numpy's `round(np.float64(x), n)`.
#[must_use]
pub fn np_round(x: f64, n: i32) -> f64 {
    let p = 10f64.powi(n);
    (x * p).round_ties_even() / p
}

/// A boat profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// Its name.
    pub name: &'static str,
    /// The hull's half length (m).
    pub radius: f64,
    /// The draft under the surface (m).
    pub draft: f64,
    /// The height above it (m).
    pub height: f64,
    /// The AI's speed (m/s).
    pub speed: f64,
    /// Boarding reach beyond the radius (m).
    pub reach: f64,
}

/// `PROFILES[name]`.
#[must_use]
pub fn profile(name: &str) -> Option<Profile> {
    match name {
        "lcvp" => Some(Profile {
            name: "lcvp",
            radius: 2.5,
            draft: 0.9,
            height: 2.0,
            speed: 11.0,
            reach: 5.5,
        }),
        "pbl" => Some(Profile {
            name: "pbl",
            radius: 3.5,
            draft: 1.0,
            height: 3.0,
            speed: 17.0,
            reach: 2.0,
        }),
        "pwc" => Some(Profile {
            name: "pwc",
            radius: 1.5,
            draft: 0.5,
            height: 1.5,
            speed: 20.0,
            reach: 2.0,
        }),
        _ => None,
    }
}

/// The grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    /// Cell side (m).
    pub pitch: f64,
    /// Cell (0, 0)'s centre x.
    pub x0: f64,
    /// Its z.
    pub z0: f64,
    /// Cells along x.
    pub nx: i64,
    /// Along z.
    pub nz: i64,
}

impl Grid {
    /// `make_grid(box, pitch)`.
    #[must_use]
    pub fn make(b: [f64; 4], pitch: f64) -> Grid {
        let x0 = (b[0] / pitch).floor() * pitch;
        let z0 = (b[1] / pitch).floor() * pitch;
        Grid {
            pitch,
            x0,
            z0,
            nx: ((b[2] - x0) / pitch).floor() as i64 + 1,
            nz: ((b[3] - z0) / pitch).floor() as i64 + 1,
        }
    }

    /// Cells in all.
    #[must_use]
    pub fn len(&self) -> usize {
        (self.nx * self.nz) as usize
    }

    /// No cells.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `cell_of(x, z)`.
    #[must_use]
    pub fn cell_of(&self, x: f64, z: f64) -> (i64, i64) {
        (
            ((x - self.x0) / self.pitch + 0.5).floor() as i64,
            ((z - self.z0) / self.pitch + 0.5).floor() as i64,
        )
    }

    /// `inside(i, j)`.
    #[must_use]
    pub fn inside(&self, i: i64, j: i64) -> bool {
        i >= 0 && i < self.nx && j >= 0 && j < self.nz
    }

    /// A cell's index.
    #[must_use]
    pub fn at(&self, i: i64, j: i64) -> usize {
        (j * self.nx + i) as usize
    }

    /// A cell centre's x (`x0 + i * pitch`).
    #[must_use]
    pub fn x(&self, i: i64) -> f64 {
        self.x0 + i as f64 * self.pitch
    }

    /// A cell centre's z.
    #[must_use]
    pub fn z(&self, j: i64) -> f64 {
        self.z0 + j as f64 * self.pitch
    }
}

/// `surface_heights(grid, vertices, triangles)`: the water surface over each cell centre (NaN where none).
///
/// # Errors
/// [`crate::NavError::Shape`] for a triangle past the vertices.
pub fn surface_heights(g: &Grid, verts: &[[f32; 3]], tris: &[[u32; 3]]) -> Result<Vec<f64>, crate::NavError> {
    if tris.is_empty() {
        return Ok(vec![f64::NAN; g.len()]);
    }
    let v: Vec<[f64; 3]> = verts.iter().map(|p| p.map(f64::from)).collect();
    let t: Vec<[i64; 3]> = tris.iter().map(|p| p.map(i64::from)).collect();
    let top = crate::walk::water_tops(g.nx as usize, g.nz as usize, g.pitch, g.x0, g.z0, &v, &t)?;
    Ok(top
        .into_iter()
        .map(|h| if h.is_finite() { h } else { f64::NAN })
        .collect())
}

/// `np.maximum(a, b)` (a NaN on either side wins).
fn np_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}

/// `terrain_heights(grid, heightfield)`: the highest terrain height at the cell centre and the four points half a
/// cell away; -inf outside the terrain (or without one).
#[must_use]
pub fn terrain_heights(g: &Grid, hf: Option<&Heightfield>) -> Vec<f64> {
    let Some(hf) = hf else {
        return vec![f64::NEG_INFINITY; g.len()];
    };
    let h = g.pitch / 2.0;
    let (lo, hi) = (hf.min.map(f64::from), hf.max.map(f64::from));
    let mut out = Vec::with_capacity(g.len());
    for j in 0..g.nz {
        let z = g.z(j);
        for i in 0..g.nx {
            let x = g.x(i);
            let mut v = hf.height(x, z);
            for (dx, dz) in [(-h, 0.0), (h, 0.0), (0.0, -h), (0.0, h)] {
                v = np_max(v, hf.height(x + dx, z + dz));
            }
            let outside = lo[0] > x || hi[0] < x || lo[2] > z || hi[2] < z;
            out.push(if outside { f64::NEG_INFINITY } else { v });
        }
    }
    out
}

/// `mark_points(grid, surface, blocked, pts, profile)`: points of collision in their cell's hull band block it; the
/// number of such points.
pub fn mark_points(g: &Grid, surface: &[f64], blocked: &mut [bool], pts: &[[f64; 3]], p: &Profile) -> usize {
    pts.iter().filter(|&&q| mark_point(g, surface, blocked, q, p)).count()
}

/// `np.linalg.norm(v)` of a 3-vector: `sqrt(x*x + y*y + z*z)` added left to right.
fn norm3(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// `triangle_points(tris, step)`, each point handed to `f` as it is made: the corners, then the barycentric lattice of
/// each triangle (the order does not matter to the counts; the Python's arrays are not held).
pub fn triangle_points(tris: &[[[f64; 3]; 3]], step: f64, f: &mut dyn FnMut([f64; 3])) {
    for p in tris.iter().flatten() {
        f(*p);
    }
    for t in tris {
        let [a, b, c] = *t;
        let sub = |p: [f64; 3], q: [f64; 3]| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
        let l = norm3(sub(b, a)).max(norm3(sub(c, b))).max(norm3(sub(a, c)));
        let k = (l / step).ceil().max(1.0) as i64;
        let (ba, ca) = (sub(b, a), sub(c, a));
        for v in 0..=k {
            for u in 0..=k {
                if u + v > k {
                    continue;
                }
                let (fu, fv) = (u as f64 / k as f64, v as f64 / k as f64);
                f([
                    a[0] + ba[0] * fu + ca[0] * fv,
                    a[1] + ba[1] * fu + ca[1] * fv,
                    a[2] + ba[2] * fu + ca[2] * fv,
                ]);
            }
        }
    }
}

/// [`mark_points`] of one point.
fn mark_point(g: &Grid, surface: &[f64], blocked: &mut [bool], q: [f64; 3], p: &Profile) -> bool {
    let (i, j) = g.cell_of(q[0], q[2]);
    if !g.inside(i, j) {
        return false;
    }
    let s = surface[g.at(i, j)];
    if s.is_finite() && q[1] > s - p.draft && q[1] < s + p.height {
        blocked[g.at(i, j)] = true;
        return true;
    }
    false
}

/// `mark_triangles(grid, surface, blocked, tris, profile)`: collision triangles crossing the hull band over water.
pub fn mark_triangles(g: &Grid, surface: &[f64], blocked: &mut [bool], tris: &[[[f32; 3]; 3]], p: &Profile) -> usize {
    if tris.is_empty() {
        return 0;
    }
    let fin: Vec<f64> = surface.iter().copied().filter(|v| v.is_finite()).collect();
    let (lo, hi) = if fin.is_empty() {
        (0.0, 0.0)
    } else {
        (
            fin.iter().copied().fold(f64::INFINITY, f64::min) - p.draft,
            fin.iter().copied().fold(f64::NEG_INFINITY, f64::max) + p.height,
        )
    };
    // the x / z bounds are Python floats against the float32 triangles: compared in float32
    let x0 = (g.x0 - g.pitch) as f32;
    let x1 = (g.x0 + g.nx as f64 * g.pitch) as f32;
    let z0 = (g.z0 - g.pitch) as f32;
    let z1 = (g.z0 + g.nz as f64 * g.pitch) as f32;
    let f32_lo = |a: f32, b: f32| if a.is_nan() || b.is_nan() { f32::NAN } else { a.min(b) };
    let f32_hi = |a: f32, b: f32| if a.is_nan() || b.is_nan() { f32::NAN } else { a.max(b) };
    let sel: Vec<[[f64; 3]; 3]> = tris
        .iter()
        .filter(|t| {
            let c = |k: usize| {
                (
                    f32_lo(f32_lo(t[0][k], t[1][k]), t[2][k]),
                    f32_hi(f32_hi(t[0][k], t[1][k]), t[2][k]),
                )
            };
            let ((ymin, ymax), (xmin, xmax), (zmin, zmax)) = (c(1), c(0), c(2));
            f64::from(ymax) > lo && f64::from(ymin) < hi && xmax > x0 && xmin < x1 && zmax > z0 && zmin < z1
        })
        .map(|t| t.map(|v| v.map(f64::from)))
        .collect();
    let mut n = 0;
    triangle_points(&sel, g.pitch / 3.0, &mut |q| {
        n += usize::from(mark_point(g, surface, blocked, q, p));
    });
    n
}

/// `mark_samples(grid, surface, blocked, samples, profile)`: every recorded surface in the hull band (soldiers'
/// shapes left out).
pub fn mark_samples(g: &Grid, surface: &[f64], blocked: &mut [bool], s: &Samples, p: &Profile) -> usize {
    let mut pts = Vec::with_capacity(s.y.len());
    for c in 0..s.nx * s.nz {
        let x = s.min_x + (c % s.nx) as f64 * s.pitch;
        let z = s.min_z + (c / s.nx) as f64 * s.pitch;
        for k in s.start[c]..s.start[c + 1] {
            if s.hit.as_ref().is_some_and(|h| h[k][0] == CHARACTER_SHAPE_VTABLE) {
                continue;
            }
            pts.push([x, s.y[k], z]);
        }
    }
    mark_points(g, surface, blocked, &pts, p)
}

/// `disk(radius_cells)`.
#[must_use]
pub fn disk(rc: f64) -> Vec<(i64, i64)> {
    let r = rc.ceil() as i64;
    let mut out = Vec::new();
    for dj in -r..=r {
        for di in -r..=r {
            if ((di * di + dj * dj) as f64) < rc * rc {
                out.push((di, dj));
            }
        }
    }
    out
}

/// `dilate(mask, offsets)`.
#[must_use]
pub fn dilate(mask: &[bool], nx: i64, nz: i64, offs: &[(i64, i64)]) -> Vec<bool> {
    let mut out = mask.to_vec();
    for &(di, dj) in offs {
        if (di == 0 && dj == 0) || dj.abs() >= nz || di.abs() >= nx {
            continue;
        }
        for j in 0.max(dj)..nz + 0.min(dj) {
            for i in 0.max(di)..nx + 0.min(di) {
                if mask[((j - dj) * nx + i - di) as usize] {
                    out[(j * nx + i) as usize] = true;
                }
            }
        }
    }
    out
}

/// `clearance(free, pitch)`: the chamfer 3-4 distance (m) to the nearest cell that is not free (the box edge
/// counts).
#[must_use]
pub fn clearance(free: &[bool], nx: i64, nz: i64, pitch: f64) -> Vec<f64> {
    let (w, h) = ((nx + 2) as usize, (nz + 2) as usize);
    let inf: i64 = 1_000_000_000;
    let mut pad = vec![0i64; w * h];
    for j in 0..nz as usize {
        for i in 0..nx as usize {
            pad[(j + 1) * w + i + 1] = if free[j * nx as usize + i] { inf } else { 0 };
        }
    }
    let n = nx as usize;
    for j in 1..=nz as usize {
        let up: Vec<i64> = pad[(j - 1) * w..j * w].to_vec();
        let row = &mut pad[j * w..(j + 1) * w];
        for i in 1..=n {
            row[i] = row[i].min(up[i - 1] + 4).min(up[i] + 3).min(up[i + 1] + 4);
        }
        for i in 1..=n {
            if row[i] > row[i - 1] + 3 {
                row[i] = row[i - 1] + 3;
            }
        }
    }
    for j in (1..=nz as usize).rev() {
        let dn: Vec<i64> = pad[(j + 1) * w..(j + 2) * w].to_vec();
        let row = &mut pad[j * w..(j + 1) * w];
        for i in 1..=n {
            row[i] = row[i].min(dn[i - 1] + 4).min(dn[i] + 3).min(dn[i + 1] + 4);
        }
        for i in (1..=n).rev() {
            if row[i] > row[i + 1] + 3 {
                row[i] = row[i + 1] + 3;
            }
        }
    }
    let mut out = Vec::with_capacity(free.len());
    for j in 1..=nz as usize {
        for i in 1..=n {
            out.push(pad[j * w + i] as f64 / 3.0 * pitch);
        }
    }
    out
}

/// `NEIGHBOURS`.
pub const NEIGHBOURS: [(i64, i64); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

/// A boolean grid.
#[derive(Debug, Clone)]
pub struct Mask<'a> {
    /// The cells, row-major.
    pub m: &'a [bool],
    /// Along x.
    pub nx: i64,
    /// Along z.
    pub nz: i64,
}

impl Mask<'_> {
    /// `free[j, i]` with NumPy's negative indexes counting from the end.
    #[must_use]
    pub fn get(&self, i: i64, j: i64) -> bool {
        let i = if i < 0 { i + self.nx } else { i };
        let j = if j < 0 { j + self.nz } else { j };
        self.m[(j * self.nx + i) as usize]
    }

    /// `step_ok(free, i, j, di, dj)`.
    #[must_use]
    pub fn step_ok(&self, i: i64, j: i64, di: i64, dj: i64) -> bool {
        if !self.get(i + di, j + dj) {
            return false;
        }
        di == 0 || dj == 0 || self.get(i + di, j) || self.get(i, j + dj)
    }
}

/// `regions_of(free)`: (region per cell, -1 where not free; the regions' sizes, largest first).
#[must_use]
pub fn regions_of(f: &Mask<'_>) -> (Vec<i64>, Vec<usize>) {
    let (nx, nz) = (f.nx, f.nz);
    let mut lab = vec![-1i64; f.m.len()];
    let mut sizes: Vec<usize> = Vec::new();
    for j0 in 0..nz {
        for i0 in 0..nx {
            let at = (j0 * nx + i0) as usize;
            if !f.m[at] || lab[at] >= 0 {
                continue;
            }
            let r = sizes.len() as i64;
            lab[at] = r;
            let mut q = VecDeque::from([(i0, j0)]);
            let mut n = 0;
            while let Some((i, j)) = q.pop_front() {
                n += 1;
                for (di, dj) in NEIGHBOURS {
                    let (a, b) = (i + di, j + dj);
                    if 0 <= a && a < nx && 0 <= b && b < nz && lab[(b * nx + a) as usize] < 0 && f.step_ok(i, j, di, dj)
                    {
                        lab[(b * nx + a) as usize] = r;
                        q.push_back((a, b));
                    }
                }
            }
            sizes.push(n);
        }
    }
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|&a, &b| sizes[b].cmp(&sizes[a]));
    let mut remap = vec![-1i64; sizes.len()];
    for (k, &o) in order.iter().enumerate() {
        remap[o] = k as i64;
    }
    (
        lab.iter()
            .map(|&l| if l >= 0 { remap[l as usize] } else { -1 })
            .collect(),
        order.iter().map(|&k| sizes[k]).collect(),
    )
}

/// `np.linspace(0, 1, n)`.
fn linspace01(num: usize) -> Vec<f64> {
    let div = (num - 1) as f64;
    let step = 1.0 / div;
    let mut y: Vec<f64> = (0..num).map(|k| k as f64 * step + 0.0).collect();
    if num > 1 {
        y[num - 1] = 1.0;
    }
    y
}

/// `line_free(free, a, b)`.
#[must_use]
pub fn line_free(f: &Mask<'_>, a: (i64, i64), b: (i64, i64)) -> bool {
    let ((i0, j0), (i1, j1)) = (a, b);
    let n = ((i1 - i0).abs().max((j1 - j0).abs()) * 3 + 1) as usize;
    let t = linspace01(n + 1);
    let (fi0, fj0) = (i0 as f64, j0 as f64);
    let (di, dj) = ((i1 - i0) as f64, (j1 - j0) as f64);
    let ii: Vec<i64> = t.iter().map(|&t| (fi0 + di * t + 0.5).floor() as i64).collect();
    let jj: Vec<i64> = t.iter().map(|&t| (fj0 + dj * t + 0.5).floor() as i64).collect();
    if !(0..ii.len()).all(|k| f.get(ii[k], jj[k])) {
        return false;
    }
    for k in 0..ii.len() - 1 {
        let (a, b) = (ii[k + 1] - ii[k], jj[k + 1] - jj[k]);
        if a != 0 && b != 0 && !(f.get(ii[k] + a, jj[k]) || f.get(ii[k], jj[k] + b)) {
            return false;
        }
    }
    true
}

/// `UnionFind`.
#[derive(Debug, Clone)]
pub struct UnionFind {
    p: Vec<usize>,
}

impl UnionFind {
    /// n singletons.
    #[must_use]
    pub fn new(n: usize) -> Self {
        UnionFind { p: (0..n).collect() }
    }

    /// `find(a)` (path halving).
    pub fn find(&mut self, mut a: usize) -> usize {
        while self.p[a] != a {
            self.p[a] = self.p[self.p[a]];
            a = self.p[a];
        }
        a
    }

    /// `union(a, b)`.
    pub fn union(&mut self, a: usize, b: usize) -> bool {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.p[ra] = rb;
            return true;
        }
        false
    }

    /// `grow()`.
    pub fn grow(&mut self) -> usize {
        self.p.push(self.p.len());
        self.p.len() - 1
    }
}

/// `grid_path(free, sources, targets)`.
fn grid_path(f: &Mask<'_>, sources: &[(i64, i64)], targets: &HashSet<(i64, i64)>) -> Option<Vec<(i64, i64)>> {
    let mut prev: HashMap<(i64, i64), Option<(i64, i64)>> = sources.iter().map(|&s| (s, None)).collect();
    let mut q: VecDeque<(i64, i64)> = sources.iter().copied().collect();
    while let Some(c) = q.pop_front() {
        if targets.contains(&c) {
            let mut out = Vec::new();
            let mut cur = Some(c);
            while let Some(x) = cur {
                out.push(x);
                cur = prev[&x];
            }
            out.reverse();
            return Some(out);
        }
        let (i, j) = c;
        for (di, dj) in NEIGHBOURS {
            let (a, b) = (i + di, j + dj);
            if 0 <= a && a < f.nx && 0 <= b && b < f.nz && !prev.contains_key(&(a, b)) && f.step_ok(i, j, di, dj) {
                prev.insert((a, b), Some(c));
                q.push_back((a, b));
            }
        }
    }
    None
}

/// `string_pull(free, path)`.
fn string_pull(f: &Mask<'_>, path: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = vec![path[0]];
    let mut k = 0;
    while k < path.len() - 1 {
        let mut m = path.len() - 1;
        while m > k + 1 && !line_free(f, path[k], path[m]) {
            m -= 1;
        }
        out.push(path[m]);
        k = m;
    }
    out
}

/// `build_graph(...)`: (nodes (i, j), their regions, edges sorted, repair paths).
#[must_use]
pub fn build_graph(
    f: &Mask<'_>,
    region: &[i64],
    clear: &[f64],
) -> (Vec<(i64, i64)>, Vec<i64>, Vec<(usize, usize)>, usize) {
    let (nx, nz) = (f.nx, f.nz);
    let mut nodes: Vec<(i64, i64)> = Vec::new();
    let mut node_region: Vec<i64> = Vec::new();
    let mut node_block: Vec<(i64, i64)> = Vec::new();
    let mut by_block: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for bj in (0..nz).step_by(BLOCK as usize) {
        for bi in (0..nx).step_by(BLOCK as usize) {
            let (w, h) = ((nx - bi).min(BLOCK), (nz - bj).min(BLOCK));
            let sub: Vec<i64> = (0..h)
                .flat_map(|cj| (0..w).map(move |ci| (ci, cj)))
                .map(|(ci, cj)| region[((bj + cj) * nx + bi + ci) as usize])
                .collect();
            if !sub.iter().any(|&r| r >= 0) {
                continue;
            }
            let m: Vec<bool> = sub.iter().map(|&r| r >= 0).collect();
            let (piece, sizes) = regions_of(&Mask { m: &m, nx: w, nz: h });
            for pc in 0..sizes.len() as i64 {
                // np.argmax(np.where(m, cl, -1.0)): the first of the largest
                let mut best = (f64::NEG_INFINITY, 0usize);
                for k in 0..piece.len() {
                    let (ci, cj) = (k as i64 % w, k as i64 / w);
                    let s = if piece[k] == pc {
                        clear[((bj + cj) * nx + bi + ci) as usize]
                    } else {
                        -1.0
                    };
                    if s > best.0 || (k == 0 && best.0 == f64::NEG_INFINITY) {
                        best = (s, k);
                    }
                }
                let (ci, cj) = (best.1 as i64 % w, best.1 as i64 / w);
                let k = nodes.len();
                nodes.push((bi + ci, bj + cj));
                node_region.push(sub[best.1]);
                node_block.push((bi / BLOCK, bj / BLOCK));
                by_block.entry((bi / BLOCK, bj / BLOCK)).or_default().push(k);
            }
        }
    }
    let mut edges: HashSet<(usize, usize)> = HashSet::new();
    for (k, &(b0, b1)) in node_block.iter().enumerate() {
        for db in -EDGE_BLOCKS..=EDGE_BLOCKS {
            for dc in -EDGE_BLOCKS..=EDGE_BLOCKS {
                for &m in by_block.get(&(b0 + db, b1 + dc)).map_or(&[][..], Vec::as_slice) {
                    if m <= k || node_region[m] != node_region[k] {
                        continue;
                    }
                    if line_free(f, nodes[k], nodes[m]) {
                        edges.insert((k, m));
                    }
                }
            }
        }
    }
    let mut uf = UnionFind::new(nodes.len());
    let mut sorted: Vec<(usize, usize)> = edges.iter().copied().collect();
    sorted.sort_unstable();
    for &(a, b) in &sorted {
        uf.union(a, b);
    }
    let mut repairs = 0;
    let mut node_at: HashMap<(i64, i64), usize> = nodes.iter().enumerate().map(|(k, &n)| (n, k)).collect();
    let mut regions: Vec<i64> = node_region.clone();
    regions.sort_unstable();
    regions.dedup();
    for r in regions {
        let mut members: Vec<usize> = (0..nodes.len()).filter(|&k| node_region[k] == r).collect();
        loop {
            let roots: HashSet<usize> = members.iter().map(|&k| uf.find(k)).collect();
            if roots.len() <= 1 {
                break;
            }
            let root = uf.find(members[0]);
            let mut src = Vec::new();
            let mut targets = HashSet::new();
            for &k in &members {
                if uf.find(k) == root {
                    src.push(nodes[k]);
                } else {
                    targets.insert(nodes[k]);
                }
            }
            let Some(path) = grid_path(f, &src, &targets) else {
                break;
            };
            let pts = string_pull(f, &path);
            let mut prev = node_at[&pts[0]];
            for &p in &pts[1..] {
                let cur = match node_at.entry(p) {
                    std::collections::hash_map::Entry::Occupied(o) => *o.get(),
                    std::collections::hash_map::Entry::Vacant(v) => {
                        let k = *v.insert(nodes.len());
                        nodes.push(p);
                        node_region.push(r);
                        uf.grow();
                        members.push(k);
                        k
                    }
                };
                edges.insert((prev.min(cur), prev.max(cur)));
                uf.union(prev, cur);
                prev = cur;
            }
            repairs += 1;
        }
    }
    let mut out: Vec<(usize, usize)> = edges.into_iter().collect();
    out.sort_unstable();
    (nodes, node_region, out, repairs)
}

/// One shore link.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// `beach` or `dock`.
    pub kind: &'static str,
    /// The boat end (rounded).
    pub boat: [f64; 3],
    /// The boat end's cell.
    pub boat_cell: (i64, i64),
    /// The boat region.
    pub region: i64,
    /// The land end (rounded).
    pub land: [f64; 3],
    /// The land end's island.
    pub land_island: i64,
    /// Its route nodes.
    pub land_island_nodes: i64,
    /// The distance (m, rounded).
    pub distance_m: f64,
    /// The infantry route node at the land end.
    pub land_node: Option<usize>,
    /// The link's id (after attach).
    pub id: usize,
    /// The boat node (after attach).
    pub boat_node: Option<usize>,
}

/// The infantry cells (`infantry_cells(nav)`): positions, heights, islands, island node counts; route nodes and
/// their islands.
#[derive(Debug, Clone, Default)]
pub struct Infantry {
    /// Cell centres (x, z).
    pub xz: Vec<[f64; 2]>,
    /// Cell heights.
    pub y: Vec<f64>,
    /// Each cell's island.
    pub isl: Vec<i64>,
    /// Each island's nodes.
    pub sizes: Vec<i64>,
    /// Route node positions.
    pub node_pos: Vec<[f64; 3]>,
    /// Each node's island.
    pub node_island: Vec<i64>,
}

impl Infantry {
    /// From a path-data file read as `navdata.load` reads it.
    #[must_use]
    pub fn of(nav: &crate::navdata::NavData) -> Infantry {
        Infantry {
            xz: (0..nav.cell_ij.len()).map(|k| nav.cell_xz(k)).collect(),
            y: nav.cell_y.clone(),
            isl: nav.cell_area.iter().map(|&a| nav.areas[a as usize].island).collect(),
            sizes: nav.islands.iter().map(|i| i.nodes as i64).collect(),
            node_pos: nav.node_pos.clone(),
            node_island: nav.node_island.iter().map(|&i| i64::from(i)).collect(),
        }
    }
}

/// `shore_links(grid, surface, flags, region, clear, cells, heightfield, profile, nav_nodes, node_island)`.
#[must_use]
pub fn shore_links(
    g: &Grid,
    surface: &[f64],
    flags: &[u8],
    region: &[i64],
    cells: &Infantry,
    hf: Option<&Heightfield>,
    p: &Profile,
) -> Vec<Link> {
    let n = cells.xz.len();
    if n == 0 {
        return Vec::new();
    }
    let reach = p.radius + p.reach;
    let win = (reach / g.pitch).ceil() as i64;
    let mut ic = Vec::with_capacity(n);
    let mut ok = Vec::with_capacity(n);
    for q in &cells.xz {
        let (i, j) = g.cell_of(q[0], q[1]);
        ok.push(g.inside(i, j));
        ic.push((i.clamp(0, g.nx - 1), j.clamp(0, g.nz - 1)));
    }
    let mut surf: Vec<f64> = (0..n)
        .map(|k| {
            if ok[k] {
                surface[g.at(ic[k].0, ic[k].1)]
            } else {
                f64::NAN
            }
        })
        .collect();
    for r in 1..=win {
        let miss: Vec<bool> = (0..n).map(|k| ok[k] && surf[k].is_nan()).collect();
        if !miss.iter().any(|&m| m) {
            break;
        }
        for di in -r..=r {
            for dj in -r..=r {
                if di.abs().max(dj.abs()) != r {
                    continue;
                }
                for k in 0..n {
                    let (a, b) = (ic[k].0 + di, ic[k].1 + dj);
                    if miss[k] && g.inside(a, b) && surf[k].is_nan() {
                        let s = surface[g.at(a, b)];
                        if !s.is_nan() {
                            surf[k] = s;
                        }
                    }
                }
            }
        }
    }
    let on_object: Vec<bool> = (0..n)
        .map(|k| {
            let terrain = hf.map_or(cells.y[k], |h| h.height(cells.xz[k][0], cells.xz[k][1]));
            (cells.y[k] - terrain).abs() > 0.5
        })
        .collect();
    let cand: Vec<usize> = (0..n)
        .filter(|&k| {
            let dy = cells.y[k] - surf[k];
            let beach = !on_object[k] && (-WADE_DEPTH..=0.5).contains(&dy);
            let dock = on_object[k] && dy > 0.3 && dy <= DOCK_RISE;
            ok[k] && !surf[k].is_nan() && (beach || dock)
        })
        .collect();
    let free = |a: i64, b: i64| flags[g.at(a, b)] & F_FREE != 0;
    let mut best_d = vec![f64::INFINITY; cand.len()];
    let mut best_c = vec![(-1i64, -1i64); cand.len()];
    for di in -win..=win {
        for dj in -win..=win {
            for (m, &c) in cand.iter().enumerate() {
                let (a, b) = (ic[c].0 + di, ic[c].1 + dj);
                let hit = g.inside(a, b) && free(a, b);
                let d = (g.x(a) - cells.xz[c][0]).hypot(g.z(b) - cells.xz[c][1]);
                if hit && d <= reach && d < best_d[m] {
                    best_d[m] = d;
                    best_c[m] = (a, b);
                }
            }
        }
    }
    let mut keep: BTreeMap<(i64, i64, i64, i64), usize> = BTreeMap::new();
    for m in 0..cand.len() {
        if !best_d[m].is_finite() {
            continue;
        }
        let c = cand[m];
        let reg = region[g.at(best_c[m].0, best_c[m].1)];
        let key = (
            (cells.xz[c][0] / SHORE_SPACING).floor() as i64,
            (cells.xz[c][1] / SHORE_SPACING).floor() as i64,
            cells.isl[c],
            reg,
        );
        if keep.get(&key).is_none_or(|&o| best_d[m] < best_d[o]) {
            keep.insert(key, m);
        }
    }
    let mut out = Vec::new();
    for (key, &m) in &keep {
        let c = cand[m];
        let (bi, bj) = best_c[m];
        let isl = cells.isl[c];
        let mut link = Link {
            kind: if on_object[c] { "dock" } else { "beach" },
            boat: [
                round_to(g.x(bi), 2),
                round_to(surface[g.at(bi, bj)], 2),
                round_to(g.z(bj), 2),
            ],
            boat_cell: (bi, bj),
            region: key.3,
            land: [
                round_to(cells.xz[c][0], 2),
                round_to(cells.y[c], 2),
                round_to(cells.xz[c][1], 2),
            ],
            land_island: isl,
            land_island_nodes: if 0 <= isl && (isl as usize) < cells.sizes.len() {
                cells.sizes[isl as usize]
            } else {
                0
            },
            distance_m: round_to(best_d[m], 2),
            land_node: None,
            id: 0,
            boat_node: None,
        };
        if !cells.node_pos.is_empty() {
            let mut bk = (f64::INFINITY, usize::MAX);
            for (k, q) in cells.node_pos.iter().enumerate() {
                let mut d =
                    (q[0] - cells.xz[c][0]).hypot(q[2] - cells.xz[c][1]) + 2.0 * (q[1] - 0.95 - cells.y[c]).abs();
                if cells.node_island[k] != isl {
                    d = f64::INFINITY;
                }
                // np.argmin: the first of the smallest
                if bk.1 == usize::MAX || d < bk.0 {
                    bk = (d, k);
                }
            }
            if bk.0 <= NODE_SNAP {
                link.land_node = Some(bk.1);
            }
        }
        out.push(link);
    }
    out
}

/// One sea-vehicle spawn of the level: (name, vehicle, team, position).
pub type SeaSpawn = (String, String, String, [f64; 3]);

/// `float(text)` for the Transform's numbers (`None`: a spelling the port leaves to the Python).
fn py_float(t: &str) -> Option<f64> {
    let s = t.trim();
    if s.is_empty() || s.contains('_') {
        return None;
    }
    s.parse::<f64>().ok()
}

/// `sea_spawns(level_xml_text)`; `None` where the Python would raise or the reader leaves it to the Python.
#[must_use]
pub fn sea_spawns(xml: &str) -> Option<Vec<SeaSpawn>> {
    let sea = regex::Regex::new(r"(?i)vehicles/sea/|/pbl|/pwc|zodiac|lcrs|rhib").ok()?;
    let tr = regex::Regex::new(r#"<complex name="Transform">([^<]*)</complex>"#).ok()?;
    let nm = regex::Regex::new(r#"<field name="Name">([^<]*)</field>"#).ok()?;
    let tm = regex::Regex::new(r#"<field name="Team">([^<]*)</field>"#).ok()?;
    let mut out = Vec::new();
    for (_t, _g, body) in bc2_formats::xmlinst::instances(xml, Some(".VehicleSpawnEntityData"))? {
        let r = bc2_formats::xmlinst::field_ref(body, "Vehicle")?.unwrap_or("");
        if !sea.is_match(r) {
            continue;
        }
        let Some(t) = tr.captures(body) else { continue };
        let v = t[1].split('/').map(py_float).collect::<Option<Vec<f64>>>()?;
        if v.len() < 15 {
            return None;
        }
        let name = nm.captures(body).map_or(String::new(), |c| c[1].to_owned());
        let team = tm.captures(body).map_or(String::new(), |c| c[1].to_owned());
        let head = r.rsplit_once('/').map_or(r, |(h, _)| h);
        let veh = head.rsplit('/').next().unwrap_or("").to_owned();
        out.push((name, veh, team, [v[12], v[13], v[14]]));
    }
    Some(out)
}

/// One attached spawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Spawn {
    /// Its name.
    pub name: String,
    /// The vehicle.
    pub vehicle: String,
    /// The team.
    pub team: String,
    /// The position (rounded).
    pub pos: [f64; 3],
    /// Its cell is free.
    pub cell_free: bool,
    /// The region.
    pub region: Option<i64>,
    /// The node.
    pub node: Option<usize>,
    /// The launch point.
    pub launch: Option<[f64; 3]>,
    /// The launch distance.
    pub launch_distance_m: Option<f64>,
}

/// The mesh.
#[derive(Debug, Clone)]
pub struct WaterMesh {
    /// The level.
    pub level: String,
    /// The profile.
    pub profile: Profile,
    /// The grid.
    pub grid: Grid,
    /// Cell flags.
    pub flags: Vec<u8>,
    /// The water surface (float32, NaN where none).
    pub surface: Vec<f32>,
    /// Regions per cell.
    pub region: Vec<i64>,
    /// The regions' sizes.
    pub region_sizes: Vec<usize>,
    /// The clearance per cell (m).
    pub clear: Vec<f64>,
    /// Route nodes (i, j).
    pub nodes: Vec<(i64, i64)>,
    /// Their regions.
    pub node_region: Vec<i64>,
    /// Edges.
    pub edges: Vec<(usize, usize)>,
    /// Repair paths.
    pub repairs: usize,
    /// Shore links.
    pub shore: Vec<Link>,
    /// Spawns.
    pub spawns: Vec<Spawn>,
    /// The statistics, in the Python's key order.
    pub stats: Vec<(String, Value)>,
}

impl WaterMesh {
    /// `node_pos(k)`.
    #[must_use]
    pub fn node_pos(&self, k: usize) -> [f64; 3] {
        let (i, j) = self.nodes[k];
        [
            self.grid.x(i),
            f64::from(self.surface[self.grid.at(i, j)]),
            self.grid.z(j),
        ]
    }

    /// `edge_cost(a, b)`: `math.dist`.
    #[must_use]
    pub fn edge_cost(&self, a: usize, b: usize) -> f64 {
        let (p, q) = (self.node_pos(a), self.node_pos(b));
        pymath::dist3((p[0], p[1], p[2]), (q[0], q[1], q[2]))
    }

    /// The free cells.
    #[must_use]
    pub fn free(&self) -> Vec<bool> {
        self.flags.iter().map(|f| f & F_FREE != 0).collect()
    }
}

fn int(n: usize) -> Value {
    Value::Int(n as i128)
}

/// `build(surface, bed, grid, profile, extra_blocked, level)`.
#[must_use]
pub fn build(surface: &[f64], bed: &[f64], g: &Grid, p: &Profile, extra: &[bool], level: &str) -> WaterMesh {
    let n = g.len();
    let water: Vec<bool> = (0..n).map(|k| surface[k].is_finite() && bed[k] < surface[k]).collect();
    let dry: Vec<bool> = (0..n).map(|k| surface[k].is_finite() && !water[k]).collect();
    let shallow: Vec<bool> = (0..n).map(|k| water[k] && bed[k] > surface[k] - p.draft).collect();
    let blocked: Vec<bool> = (0..n).map(|k| shallow[k] || (water[k] && extra[k])).collect();
    let nav: Vec<bool> = (0..n).map(|k| water[k] && !blocked[k]).collect();
    let stop: Vec<bool> = nav.iter().map(|v| !v).collect();
    let grown = dilate(&stop, g.nx, g.nz, &disk(p.radius / g.pitch));
    let free: Vec<bool> = (0..n).map(|k| nav[k] && !grown[k]).collect();
    let fm = Mask {
        m: &free,
        nx: g.nx,
        nz: g.nz,
    };
    let (region, sizes) = regions_of(&fm);
    let clear = clearance(&free, g.nx, g.nz, g.pitch);
    let (nodes, node_region, edges, repairs) = build_graph(&fm, &region, &clear);
    let flags: Vec<u8> = (0..n)
        .map(|k| {
            (u8::from(water[k]) * F_WATER)
                | (u8::from(blocked[k]) * F_BLOCKED)
                | (u8::from(nav[k]) * F_NAV)
                | (u8::from(free[k]) * F_FREE)
                | (u8::from(dry[k]) * F_DRY)
        })
        .collect();
    let count = |m: &[bool]| m.iter().filter(|&&b| b).count();
    let (nw, nf, nn) = (count(&water), count(&free), count(&nav));
    let a = pymath::sq(g.pitch);
    let collision = (0..n).filter(|&k| water[k] && extra[k] && !shallow[k]).count();
    let stats = vec![
        ("cells".into(), int(n)),
        ("water_cells".into(), int(nw)),
        ("water_m2".into(), Value::Int((nw as f64 * a).round_ties_even() as i128)),
        ("shallow_cells".into(), int(count(&shallow))),
        ("collision_cells".into(), int(collision)),
        ("navigable_cells".into(), int(nn)),
        ("free_cells".into(), int(nf)),
        (
            "free_pct_of_water".into(),
            Value::Float(np_round(100.0 * nf as f64 / nw.max(1) as f64, 1)),
        ),
        (
            "navigable_pct_of_water".into(),
            Value::Float(np_round(100.0 * nn as f64 / nw.max(1) as f64, 1)),
        ),
        ("regions".into(), int(sizes.len())),
        (
            "largest_region_pct_of_free".into(),
            Value::Float(if sizes.is_empty() {
                0.0
            } else {
                np_round(100.0 * sizes[0] as f64 / nf.max(1) as f64, 1)
            }),
        ),
        ("nodes".into(), int(nodes.len())),
        ("edges".into(), int(edges.len())),
        ("repair_paths".into(), int(repairs)),
    ];
    WaterMesh {
        level: level.to_owned(),
        profile: p.clone(),
        grid: *g,
        flags,
        surface: surface.iter().map(|&v| v as f32).collect(),
        region,
        region_sizes: sizes,
        clear,
        nodes,
        node_region,
        edges,
        repairs,
        shore: Vec::new(),
        spawns: Vec::new(),
        stats,
    }
}

/// `validate(wm)`'s answer.
#[derive(Debug, Clone)]
pub struct Validation {
    /// Every structural check passed.
    pub ok: bool,
    /// The figures in the Python's key order.
    pub figures: Vec<(String, Value)>,
    /// Sampled cells whose answer depends on the order `np.argsort` gives equal distances.
    pub ambiguous: usize,
}

/// `validate(wm)`.
#[must_use]
pub fn validate(wm: &WaterMesh) -> Validation {
    let free = wm.free();
    let g = wm.grid;
    let fm = Mask {
        m: &free,
        nx: g.nx,
        nz: g.nz,
    };
    let bad_nodes = wm
        .nodes
        .iter()
        .zip(&wm.node_region)
        .filter(|&(&(i, j), &r)| !free[g.at(i, j)] || wm.region[g.at(i, j)] != r)
        .count();
    let bad_edges = wm
        .edges
        .iter()
        .filter(|&&(a, b)| wm.node_region[a] != wm.node_region[b] || !line_free(&fm, wm.nodes[a], wm.nodes[b]))
        .count();
    let mut uf = UnionFind::new(wm.nodes.len());
    for &(a, b) in &wm.edges {
        uf.union(a, b);
    }
    let mut comps: HashMap<i64, HashSet<usize>> = HashMap::new();
    for (k, &r) in wm.node_region.iter().enumerate() {
        comps.entry(r).or_default().insert(uf.find(k));
    }
    let split = comps.values().filter(|c| c.len() > 1).count();
    let no_node = (0..wm.region_sizes.len() as i64)
        .filter(|r| !comps.contains_key(r))
        .count();
    let cells: Vec<(i64, i64)> = (0..g.nz)
        .flat_map(|j| (0..g.nx).map(move |i| (i, j)))
        .filter(|&(i, j)| free[g.at(i, j)])
        .collect();
    let mut rng = crate::npyrandom::Pcg64::new(0);
    let pick = if cells.is_empty() {
        Vec::new()
    } else {
        rng.choice_set(cells.len() as u64, cells.len().min(2000) as u64)
    };
    let (mut seen, mut ambiguous) = (0usize, 0usize);
    for &k in &pick {
        let c = cells[k as usize];
        let r = wm.region[g.at(c.0, c.1)];
        let d: Vec<i64> = wm
            .nodes
            .iter()
            .map(|n| (n.0 - c.0).abs().max((n.1 - c.1).abs()))
            .collect();
        let mut order: Vec<usize> = (0..d.len()).collect();
        order.sort_by_key(|&m| d[m]);
        let take = order.len().min(24);
        let visible = |m: usize| d[m] <= 3 * BLOCK && wm.node_region[m] == r && line_free(&fm, c, wm.nodes[m]);
        let got = order[..take].iter().any(|&m| visible(m));
        if take == 24 && order.len() > 24 {
            let cut = d[order[23]];
            let sure = order.iter().filter(|&&m| d[m] < cut).any(|&m| visible(m));
            let tied = order.iter().filter(|&&m| d[m] == cut).any(|&m| visible(m));
            let all_tied_in =
                order[..24].iter().filter(|&&m| d[m] == cut).count() == order.iter().filter(|&&m| d[m] == cut).count();
            if !sure && tied && !all_tied_in {
                ambiguous += 1;
            }
        }
        if got {
            seen += 1;
        }
    }
    let figures = vec![
        ("nodes_off_free".into(), int(bad_nodes)),
        ("edges_blocked_or_cross_region".into(), int(bad_edges)),
        ("regions_with_split_graph".into(), int(split)),
        ("regions_without_node".into(), int(no_node)),
        ("free_cells_sampled".into(), int(pick.len())),
        (
            "free_cells_seeing_a_node_pct".into(),
            Value::Float(round_to(100.0 * seen as f64 / pick.len().max(1) as f64, 1)),
        ),
    ];
    Validation {
        ok: bad_nodes == 0 && bad_edges == 0 && split == 0 && no_node == 0,
        figures,
        ambiguous,
    }
}

/// `nearest_node(wm, i, j, region, sight)`.
#[must_use]
pub fn nearest_node(wm: &WaterMesh, i: i64, j: i64, region: Option<i64>, sight: bool) -> Option<usize> {
    let free = wm.free();
    let fm = Mask {
        m: &free,
        nx: wm.grid.nx,
        nz: wm.grid.nz,
    };
    let mut best = None;
    let mut bd = f64::INFINITY;
    for (k, &(a, b)) in wm.nodes.iter().enumerate() {
        if region.is_some_and(|r| wm.node_region[k] != r) {
            continue;
        }
        let d = pymath::hypot((a - i) as f64, (b - j) as f64);
        if d < bd && (!sight || d > (3 * BLOCK) as f64 || line_free(&fm, (i, j), (a, b))) {
            best = Some(k);
            bd = d;
        }
    }
    if best.is_none() && sight {
        return nearest_node(wm, i, j, region, false);
    }
    best
}

/// `attach(wm, links, spawns)`.
pub fn attach(wm: &mut WaterMesh, mut links: Vec<Link>, spawns: &[SeaSpawn]) {
    for (n, l) in links.iter_mut().enumerate() {
        l.id = n;
        l.boat_node = nearest_node(wm, l.boat_cell.0, l.boat_cell.1, Some(l.region), true);
    }
    wm.shore = links;
    let g = wm.grid;
    let free = wm.free();
    let mut out = Vec::new();
    for (name, veh, team, [x, y, z]) in spawns {
        let (mut i, mut j) = g.cell_of(*x, *z);
        let mut rec = Spawn {
            name: name.clone(),
            vehicle: veh.clone(),
            team: team.clone(),
            pos: [round_to(*x, 2), round_to(*y, 2), round_to(*z, 2)],
            cell_free: false,
            region: None,
            node: None,
            launch: None,
            launch_distance_m: None,
        };
        if g.inside(i, j) {
            rec.cell_free = free[g.at(i, j)];
            if !free[g.at(i, j)] {
                let r = (SPAWN_LAUNCH / g.pitch).ceil() as i64;
                let mut best: Option<(f64, i64, i64)> = None;
                for b in 0.max(j - r)..g.nz.min(j + r + 1) {
                    for a in 0.max(i - r)..g.nx.min(i + r + 1) {
                        if free[g.at(a, b)] {
                            let d = pymath::hypot((a - i) as f64, (b - j) as f64) * g.pitch;
                            if d <= SPAWN_LAUNCH && best.is_none_or(|bb| d < bb.0) {
                                best = Some((d, a, b));
                            }
                        }
                    }
                }
                if let Some((d, a, b)) = best {
                    i = a;
                    j = b;
                    rec.launch_distance_m = Some(round_to(d, 2));
                }
            }
            if free[g.at(i, j)] {
                let reg = wm.region[g.at(i, j)];
                rec.region = Some(reg);
                rec.node = nearest_node(wm, i, j, Some(reg), true);
                rec.launch = Some([
                    round_to(g.x(i), 2),
                    round_to(f64::from(wm.surface[g.at(i, j)]), 2),
                    round_to(g.z(j), 2),
                ]);
                // `or 0.0`: a distance of 0.0 is falsy too
                rec.launch_distance_m = Some(rec.launch_distance_m.filter(|&d| d != 0.0).unwrap_or(0.0));
            }
        }
        out.push(rec);
    }
    wm.spawns = out;
}

#[derive(PartialEq)]
struct Item(f64, usize);

impl Eq for Item {}

impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Item {
    // a min-heap of (distance, node) as heapq orders its tuples
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0).then_with(|| o.1.cmp(&self.1))
    }
}

/// `dijkstra(n, adj, src)`.
fn dijkstra(adj: &[Vec<(usize, f64)>], src: usize) -> Vec<f64> {
    let mut dist = vec![f64::INFINITY; adj.len()];
    dist[src] = 0.0;
    let mut h = BinaryHeap::from([Item(0.0, src)]);
    while let Some(Item(d, a)) = h.pop() {
        if d > dist[a] {
            continue;
        }
        for &(b, c) in &adj[a] {
            if d + c < dist[b] {
                dist[b] = d + c;
                h.push(Item(d + c, b));
            }
        }
    }
    dist
}

/// `route_check(wm)`: per spawn, the shore links reached and the nearest / farthest route (m).
#[must_use]
pub fn route_check(wm: &WaterMesh) -> Vec<Value> {
    let mut adj: Vec<Vec<(usize, f64)>> = vec![Vec::new(); wm.nodes.len()];
    for &(a, b) in &wm.edges {
        let c = wm.edge_cost(a, b);
        adj[a].push((b, c));
        adj[b].push((a, c));
    }
    let mut out = Vec::new();
    for s in &wm.spawns {
        let Some(node) = s.node else {
            out.push(Value::Dict(vec![
                ("spawn".into(), Value::Str(s.name.clone())),
                ("reached".into(), Value::Int(0)),
                ("links".into(), int(wm.shore.len())),
            ]));
            continue;
        };
        let d = dijkstra(&adj, node);
        let fin: Vec<f64> = wm
            .shore
            .iter()
            .filter_map(|l| l.boat_node.map(|b| d[b]))
            .filter(|x| x.is_finite())
            .collect();
        let pick = |lo: bool| {
            fin.iter()
                .copied()
                .reduce(|a, v| if (lo && v < a) || (!lo && v > a) { v } else { a })
        };
        out.push(Value::Dict(vec![
            ("spawn".into(), Value::Str(s.name.clone())),
            (
                "pos".into(),
                Value::List(s.pos.iter().map(|&v| Value::Float(v)).collect()),
            ),
            (
                "region".into(),
                s.region.map_or(Value::Null, |r| Value::Int(i128::from(r))),
            ),
            ("reached".into(), int(fin.len())),
            ("links".into(), int(wm.shore.len())),
            (
                "nearest_m".into(),
                pick(true).map_or(Value::Null, |v| Value::Float(round_to(v, 1))),
            ),
            (
                "farthest_m".into(),
                pick(false).map_or(Value::Null, |v| Value::Float(round_to(v, 1))),
            ),
        ]));
    }
    out
}

/// The world-space collision triangles of placed objects: `(t @ m[:3, :3] + m[3, :3]).astype(np.float32)` for each
/// object's local triangles and its 4 x 4 matrix (row-major, translation in the last row).
#[must_use]
pub fn world_triangles(local: &[[[f32; 3]; 3]], m: &[f64; 16]) -> Vec<[[f32; 3]; 3]> {
    local
        .iter()
        .map(|t| {
            t.map(|v| {
                let (x, y, z) = (f64::from(v[0]), f64::from(v[1]), f64::from(v[2]));
                let mut o = [0f32; 3];
                for (c, slot) in o.iter_mut().enumerate() {
                    *slot = (x * m[c] + y * m[4 + c] + z * m[8 + c] + m[12 + c]) as f32;
                }
                o
            })
        })
        .collect()
}

/// A value as Python's `repr()` prints it inside a dict or list (`str()` of a str at the top is the caller's).
#[must_use]
pub fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => {
            if f.is_nan() {
                "nan".into()
            } else if f.is_infinite() {
                if *f > 0.0 { "inf" } else { "-inf" }.into()
            } else {
                bc2_shader::pyrepr::float_repr(*f)
            }
        }
        Value::Str(s) => {
            let mut o = String::from("'");
            for c in s.chars() {
                match c {
                    '\'' => o.push_str("\\'"),
                    '\\' => o.push_str("\\\\"),
                    '\n' => o.push_str("\\n"),
                    '\r' => o.push_str("\\r"),
                    '\t' => o.push_str("\\t"),
                    c => o.push(c),
                }
            }
            o.push('\'');
            o
        }
        Value::List(l) => format!("[{}]", l.iter().map(py_repr).collect::<Vec<_>>().join(", ")),
        Value::Dict(d) => format!(
            "{{{}}}",
            d.iter()
                .map(|(k, v)| format!("{}: {}", py_repr(&Value::Str(k.clone())), py_repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `json.dumps(v, separators=(',', ':'))`.
#[must_use]
pub fn dumps_compact(v: &Value) -> String {
    let mut out = String::new();
    compact(v, &mut out);
    out
}

fn compact(v: &Value, out: &mut String) {
    match v {
        Value::List(l) => {
            out.push('[');
            for (n, x) in l.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                compact(x, out);
            }
            out.push(']');
        }
        Value::Dict(d) => {
            out.push('{');
            for (n, (k, x)) in d.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                crate::pyjson::string(k, out);
                out.push(':');
                compact(x, out);
            }
            out.push('}');
        }
        other => out.push_str(&crate::pyjson::dumps(other, None)),
    }
}

/// A link as the side file holds it.
#[must_use]
pub fn link_value(l: &Link) -> Value {
    let f3 = |v: [f64; 3]| Value::List(v.iter().map(|&x| Value::Float(x)).collect());
    Value::Dict(vec![
        ("kind".into(), Value::Str(l.kind.into())),
        ("boat".into(), f3(l.boat)),
        ("region".into(), Value::Int(i128::from(l.region))),
        ("land".into(), f3(l.land)),
        ("land_island".into(), Value::Int(i128::from(l.land_island))),
        ("land_island_nodes".into(), Value::Int(i128::from(l.land_island_nodes))),
        ("distance_m".into(), Value::Float(l.distance_m)),
        ("land_node".into(), l.land_node.map_or(Value::Null, int)),
        ("id".into(), int(l.id)),
        ("boat_node".into(), l.boat_node.map_or(Value::Null, int)),
    ])
}

/// A spawn as the side file holds it.
#[must_use]
pub fn spawn_value(s: &Spawn) -> Value {
    let f3 = |v: [f64; 3]| Value::List(v.iter().map(|&x| Value::Float(x)).collect());
    Value::Dict(vec![
        ("name".into(), Value::Str(s.name.clone())),
        ("vehicle".into(), Value::Str(s.vehicle.clone())),
        ("team".into(), Value::Str(s.team.clone())),
        ("pos".into(), f3(s.pos)),
        ("cell_free".into(), Value::Bool(s.cell_free)),
        (
            "region".into(),
            s.region.map_or(Value::Null, |r| Value::Int(i128::from(r))),
        ),
        ("node".into(), s.node.map_or(Value::Null, int)),
        ("launch".into(), s.launch.map_or(Value::Null, f3)),
        (
            "launch_distance_m".into(),
            s.launch_distance_m.map_or(Value::Null, Value::Float),
        ),
    ])
}

/// The side file's `nodes`, `edges` and `regions` (the grids are the caller's: base64 of zlib).
#[must_use]
pub fn graph_values(wm: &WaterMesh) -> (Value, Value, Value) {
    let g = wm.grid;
    let nodes = (0..wm.nodes.len())
        .map(|k| {
            let [x, y, z] = wm.node_pos(k);
            let (i, j) = wm.nodes[k];
            Value::List(vec![
                Value::Float(np_round(x, 2)),
                Value::Float(round_to(y, 2)),
                Value::Float(np_round(z, 2)),
                Value::Int(i128::from(wm.node_region[k])),
                Value::Float(round_to(wm.clear[g.at(i, j)], 2)),
            ])
        })
        .collect();
    let edges = wm
        .edges
        .iter()
        .map(|&(a, b)| Value::List(vec![int(a), int(b), Value::Float(round_to(wm.edge_cost(a, b), 2))]))
        .collect();
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for &r in &wm.node_region {
        *counts.entry(r).or_default() += 1;
    }
    let a = pymath::sq(g.pitch);
    let regions = wm
        .region_sizes
        .iter()
        .enumerate()
        .map(|(r, &n)| {
            Value::Dict(vec![
                ("id".into(), int(r)),
                ("cells".into(), int(n)),
                ("area_m2".into(), Value::Int((n as f64 * a).round_ties_even() as i128)),
                ("nodes".into(), int(counts.get(&(r as i64)).copied().unwrap_or(0))),
            ])
        })
        .collect();
    (Value::List(nodes), Value::List(edges), Value::List(regions))
}
