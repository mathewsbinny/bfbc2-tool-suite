//! `navboundary.diagnose` (round PX1): the cell-by-cell area boundary diagnostic of a candidate path-data file against
//! DICE's - single-layer normal cells both files have, every straight neighbour edge between two of them classified
//! (a boundary in both, DICE's only, NavKit's only), DICE areas merged / split / matched exactly, boundary precision
//! and recall within 0 / 1 / 2 cells, portal midpoints and their displacement. The Python's order everywhere: the cells
//! sorted by their key, the edges along x then along z, the counters in first-seen order, `np.median`, `np.hypot`
//! (the C library's), numpy's mean of a boolean array.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::similar_names,
    clippy::many_single_char_names,
    clippy::too_many_lines,
    clippy::manual_midpoint,
    reason = "a port of Python: counts of a level far inside f64's exact integers, indexes into arrays of one length, the Python's names"
)]

use std::collections::{HashMap, HashSet};

use bc2_formats::terrain::Heightfield;

use crate::navdata::{GRID, NavData};
use crate::pyjson::Value;
use crate::pymath::round_to;

/// `TOLERANCES`: cells.
pub const TOLERANCES: [i64; 3] = [0, 1, 2];
const OFF: i64 = 1 << 20;

fn key(ij: [i64; 2]) -> i64 {
    (ij[0] + OFF) * (1 << 21) + (ij[1] + OFF)
}

/// `cells_of(nav)`: the single-layer normal cells (ij, area, key) sorted by key, and the multi-layer keys (sorted).
fn cells_of(nav: &NavData) -> (Vec<[i64; 2]>, Vec<i64>, Vec<i64>, Vec<i64>) {
    let mut all: Vec<(i64, [i64; 2], i64)> = Vec::new();
    for (k, &a) in nav.cell_area.iter().enumerate() {
        if !nav.areas[a as usize].detailed() {
            let ij = nav.cell_ij[k];
            all.push((key(ij), ij, i64::from(a)));
        }
    }
    let mut count: HashMap<i64, usize> = HashMap::new();
    for c in &all {
        *count.entry(c.0).or_default() += 1;
    }
    let mut one: Vec<(i64, [i64; 2], i64)> = all.iter().copied().filter(|c| count[&c.0] == 1).collect();
    one.sort_by_key(|c| c.0);
    let mut multi: Vec<i64> = count.iter().filter(|&(_, &n)| n > 1).map(|(&k, _)| k).collect();
    multi.sort_unstable();
    (
        one.iter().map(|c| c.1).collect(),
        one.iter().map(|c| c.2).collect(),
        one.iter().map(|c| c.0).collect(),
        multi,
    )
}

/// Whether each point (half-cell integer coordinates) has a target within `r` half cells (Chebyshev).
fn near(points: &[[i64; 2]], targets: &[[i64; 2]], r: i64) -> Vec<bool> {
    let t: HashSet<[i64; 2]> = targets.iter().copied().collect();
    points
        .iter()
        .map(|p| (-r..=r).any(|a| (-r..=r).any(|b| t.contains(&[p[0] + a, p[1] + b]))))
        .collect()
}

/// `_portal_mids(nav)`: (mid x, mid z, length) of every normal area's portals.
fn portal_mids(nav: &NavData) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    for a in &nav.areas {
        if a.detailed() {
            continue;
        }
        for (p0, p1, _) in &a.portals {
            out.push([
                (p0[0] + p1[0]) / 2.0,
                (p0[2] + p1[2]) / 2.0,
                (p1[0] - p0[0]).hypot(p1[2] - p0[2]),
            ]);
        }
    }
    out
}

/// `int(x // cell)`.
fn bucket(x: f64, cell: f64) -> i64 {
    crate::pymath::floordiv(x, cell).unwrap_or(0.0) as i64
}

/// `_nearest(a, b)`: each point of a's distance to the nearest of b (10 m buckets, rings up to 29).
fn nearest(a: &[[f64; 3]], b: &[[f64; 3]]) -> Vec<f64> {
    if a.is_empty() {
        return Vec::new();
    }
    if b.is_empty() {
        return vec![f64::INFINITY; a.len()];
    }
    let cell = 10.0;
    let mut buckets: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (k, p) in b.iter().enumerate() {
        buckets
            .entry((bucket(p[0], cell), bucket(p[1], cell)))
            .or_default()
            .push(k);
    }
    let mut out = vec![f64::INFINITY; a.len()];
    for (n, p) in a.iter().enumerate() {
        let (x, z) = (p[0], p[1]);
        let (bx, bz) = (bucket(x, cell), bucket(z, cell));
        for r in 0..30i64 {
            let mut d = f64::INFINITY;
            let mut any = false;
            for i in bx - r..=bx + r {
                for j in bz - r..=bz + r {
                    if (i - bx).abs().max((j - bz).abs()) != r {
                        continue;
                    }
                    if let Some(v) = buckets.get(&(i, j)) {
                        for &k in v {
                            any = true;
                            let e = (b[k][0] - x).hypot(b[k][1] - z);
                            if e < d {
                                d = e;
                            }
                        }
                    }
                }
            }
            if any {
                if d < out[n] {
                    out[n] = d;
                }
                if out[n] <= r as f64 * cell {
                    break;
                }
            }
        }
    }
    out
}

/// `np.median(v)` (no NaN here).
fn median(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

/// The share (percent, rounded to 2) of true values: `round(100.0 * float(np.mean(m)), 2)`.
fn pct_mean(m: &[bool]) -> f64 {
    let c = m.iter().filter(|&&b| b).count() as f64;
    round_to(100.0 * (c / m.len() as f64), 2)
}

/// The shared cells and their attributes (`cells` of the Python).
#[derive(Debug, Clone, Default)]
pub struct Cells {
    /// Grid positions.
    pub ij: Vec<[i64; 2]>,
    /// DICE's area per cell.
    pub dice_area: Vec<i64>,
    /// NavKit's area per cell.
    pub navkit_area: Vec<i64>,
    /// The terrain height (with a height field).
    pub height: Option<Vec<f64>>,
    /// The terrain slope in degrees (with a height field).
    pub slope: Option<Vec<f64>>,
    /// DICE's area is a single cell.
    pub dice_single: Vec<bool>,
    /// DICE's area is merged by NavKit.
    pub dice_merged: Vec<bool>,
}

/// One classified edge kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// No boundary in either.
    Interior,
    /// A boundary in both.
    Match,
    /// DICE's only.
    Missing,
    /// NavKit's only.
    Extra,
}

impl Kind {
    /// The Python's word ('' for interior).
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Kind::Interior => "",
            Kind::Match => "match",
            Kind::Missing => "missing",
            Kind::Extra => "extra",
        }
    }
}

/// The edges: their cells (indexes into [`Cells`]), midpoints in half-cell coordinates, kinds.
#[derive(Debug, Clone, Default)]
pub struct Edges {
    /// First cell.
    pub p: Vec<usize>,
    /// Second cell.
    pub q: Vec<usize>,
    /// Midpoint (half cells).
    pub mid: Vec<[i64; 2]>,
    /// Kind.
    pub kind: Vec<Kind>,
}

/// `diagnose`'s answer.
#[derive(Debug, Clone)]
pub struct Diagnosis {
    /// The summary's values in the Python's key order.
    pub summary: Vec<(String, Value)>,
    /// The shared cells.
    pub cells: Cells,
    /// The edges.
    pub edges: Edges,
    /// DICE's portal midpoints (x, z, length).
    pub portals_dice: Vec<[f64; 3]>,
    /// NavKit's.
    pub portals_navkit: Vec<[f64; 3]>,
    /// Cells only DICE has.
    pub only_dice: Vec<[i64; 2]>,
    /// Cells only NavKit has.
    pub only_navkit: Vec<[i64; 2]>,
}

fn int(n: usize) -> Value {
    Value::Int(n as i128)
}

fn opt(v: Option<f64>) -> Value {
    v.map_or(Value::Null, Value::Float)
}

/// `navboundary.diagnose(ref, cand, heightfield)`.
#[must_use]
pub fn diagnose(reference: &NavData, cand: &NavData, heightfield: Option<&Heightfield>) -> Diagnosis {
    let (rij, rarea, rkey, rmulti) = cells_of(reference);
    let (cij, carea, ckey, cmulti) = cells_of(cand);
    let mut multi: Vec<i64> = rmulti.iter().chain(cmulti.iter()).copied().collect();
    multi.sort_unstable();
    multi.dedup();
    let mset: HashSet<i64> = multi.iter().copied().collect();
    let keep = |ij: &[[i64; 2]], area: &[i64], key: &[i64]| {
        let mut out = (Vec::new(), Vec::new(), Vec::new());
        for k in 0..key.len() {
            if !mset.contains(&key[k]) {
                out.0.push(ij[k]);
                out.1.push(area[k]);
                out.2.push(key[k]);
            }
        }
        out
    };
    let (rij, rarea, rkey) = keep(&rij, &rarea, &rkey);
    let (cij, carea, ckey) = keep(&cij, &carea, &ckey);
    let cpos: HashMap<i64, usize> = ckey.iter().enumerate().map(|(k, &v)| (v, k)).collect();
    let both: Vec<bool> = rkey.iter().map(|k| cpos.contains_key(k)).collect();
    let mut ij = Vec::new();
    let mut a_r = Vec::new();
    let mut a_c = Vec::new();
    let mut keys = Vec::new();
    for k in 0..rkey.len() {
        if both[k] {
            ij.push(rij[k]);
            a_r.push(rarea[k]);
            a_c.push(carea[cpos[&rkey[k]]]);
            keys.push(rkey[k]);
        }
    }
    let n = keys.len();
    // Counter(rarea): first-seen order
    let mut size_r: Vec<(i64, usize)> = Vec::new();
    let mut size_at: HashMap<i64, usize> = HashMap::new();
    for &r in &rarea {
        let slot = *size_at.entry(r).or_insert_with(|| {
            size_r.push((r, 0));
            size_r.len() - 1
        });
        size_r[slot].1 += 1;
    }
    let mut pairs: Vec<((i64, i64), usize)> = Vec::new();
    let mut pair_at: HashMap<(i64, i64), usize> = HashMap::new();
    for k in 0..n {
        let rc = (a_r[k], a_c[k]);
        let slot = *pair_at.entry(rc).or_insert_with(|| {
            pairs.push((rc, 0));
            pairs.len() - 1
        });
        pairs[slot].1 += 1;
    }
    let mut best: HashMap<i64, (i64, usize)> = HashMap::new();
    let mut best_order: Vec<i64> = Vec::new();
    for &((r, c), k) in &pairs {
        match best.get(&r) {
            Some(&(_, b)) if k <= b => {}
            prev => {
                if prev.is_none() {
                    best_order.push(r);
                }
                best.insert(r, (c, k));
            }
        }
    }
    let mut c_to_r: HashMap<i64, HashSet<i64>> = HashMap::new();
    let mut r_to_c: HashMap<i64, HashSet<i64>> = HashMap::new();
    let mut r_shared: HashMap<i64, usize> = HashMap::new();
    for &((r, c), k) in &pairs {
        c_to_r.entry(c).or_default().insert(r);
        r_to_c.entry(r).or_default().insert(c);
        *r_shared.entry(r).or_default() += k;
    }
    let merged_r: HashSet<i64> = best_order
        .iter()
        .copied()
        .filter(|r| c_to_r[&best[r].0].len() > 1)
        .collect();
    let exact = r_to_c
        .iter()
        .filter(|&(r, cs)| {
            cs.len() == 1
                && cs
                    .iter()
                    .next()
                    .is_some_and(|c| c_to_r[c].len() == 1 && c_to_r[c].contains(r))
                && size_at.get(r).map(|&s| size_r[s].1) == Some(r_shared[r])
        })
        .count();
    let split_r = r_to_c.values().filter(|cs| cs.len() > 1).count();

    let (height, slope) = match heightfield {
        Some(hf) => {
            let e = 0.05;
            let mut h = Vec::with_capacity(n);
            let mut sl = Vec::with_capacity(n);
            for c in &ij {
                let (x, z) = (c[0] as f64 * GRID, c[1] as f64 * GRID);
                h.push(hf.height(x, z));
                let gx = (hf.height(x + e, z) - hf.height(x - e, z)) / (2.0 * e);
                let gz = (hf.height(x, z + e) - hf.height(x, z - e)) / (2.0 * e);
                sl.push(gx.hypot(gz).atan().to_degrees());
            }
            (Some(h), Some(sl))
        }
        None => (None, None),
    };

    let kpos: HashMap<i64, usize> = keys.iter().enumerate().map(|(k, &v)| (v, k)).collect();
    let mut edges = Edges::default();
    let mut bd_all = Vec::new();
    let mut bc_all = Vec::new();
    for (di, dj) in [(1i64, 0i64), (0, 1)] {
        for p in 0..n {
            if let Some(&q) = kpos.get(&key([ij[p][0] + di, ij[p][1] + dj])) {
                let bd = a_r[p] != a_r[q];
                let bc = a_c[p] != a_c[q];
                edges.p.push(p);
                edges.q.push(q);
                edges.mid.push([2 * ij[p][0] + di, 2 * ij[p][1] + dj]);
                edges.kind.push(match (bd, bc) {
                    (true, true) => Kind::Match,
                    (true, false) => Kind::Missing,
                    (false, true) => Kind::Extra,
                    (false, false) => Kind::Interior,
                });
                bd_all.push(bd);
                bc_all.push(bc);
            }
        }
    }
    let count = |f: &dyn Fn(bool, bool) -> bool| (0..bd_all.len()).filter(|&k| f(bd_all[k], bc_all[k])).count();
    let shared_c = both.iter().filter(|&&b| b).count();
    let mut summary: Vec<(String, Value)> = vec![
        ("shared_cells".into(), int(n)),
        ("dice_only_cells".into(), int(both.len() - shared_c)),
        (
            "navkit_only_cells".into(),
            Value::Int(ckey.len() as i128 - shared_c as i128),
        ),
        ("multi_layer_columns_left_out".into(), int(multi.len())),
        ("edges".into(), int(bd_all.len())),
        ("match".into(), int(count(&|d, c| d && c))),
        ("missing".into(), int(count(&|d, c| d && !c))),
        ("extra".into(), int(count(&|d, c| !d && c))),
        ("dice_areas".into(), int(size_r.len())),
        (
            "dice_single_cell_areas".into(),
            int(size_r.iter().filter(|s| s.1 == 1).count()),
        ),
        ("dice_areas_merged_by_navkit".into(), int(merged_r.len())),
        ("dice_areas_split_by_navkit".into(), int(split_r)),
        ("exact_areas".into(), int(exact)),
        (
            "exact_areas_pct".into(),
            Value::Float(round_to(100.0 * exact as f64 / size_r.len().max(1) as f64, 2)),
        ),
    ];
    let pick =
        |want: &[bool]| -> Vec<[i64; 2]> { (0..want.len()).filter(|&k| want[k]).map(|k| edges.mid[k]).collect() };
    let (pb, db) = (pick(&bc_all), pick(&bd_all));
    for t in TOLERANCES {
        let p = (!pb.is_empty()).then(|| pct_mean(&near(&pb, &db, 2 * t)));
        let r = (!db.is_empty()).then(|| pct_mean(&near(&db, &pb, 2 * t)));
        summary.push((format!("boundary_precision_{t}"), opt(p)));
        summary.push((format!("boundary_recall_{t}"), opt(r)));
    }
    let (pr, pc) = (portal_mids(reference), portal_mids(cand));
    let (d_rc, d_cr) = (nearest(&pr, &pc), nearest(&pc, &pr));
    let within = |d: &[f64]| (!d.is_empty()).then(|| pct_mean(&d.iter().map(|&x| x <= 1.0).collect::<Vec<_>>()));
    summary.extend([
        ("portals_dice".into(), int(pr.len())),
        ("portals_navkit".into(), int(pc.len())),
        (
            "portal_displacement_dice_to_navkit_median".into(),
            opt((!d_rc.is_empty()).then(|| round_to(median(&d_rc), 2))),
        ),
        (
            "portal_displacement_navkit_to_dice_median".into(),
            opt((!d_cr.is_empty()).then(|| round_to(median(&d_cr), 2))),
        ),
        ("dice_portals_within_1m".into(), opt(within(&d_rc))),
        ("navkit_portals_within_1m".into(), opt(within(&d_cr))),
    ]);
    let single = |r: i64| size_at.get(&r).is_some_and(|&s| size_r[s].1 == 1);
    let cells = Cells {
        dice_single: a_r.iter().map(|&r| single(r)).collect(),
        dice_merged: a_r.iter().map(|r| merged_r.contains(r)).collect(),
        ij,
        dice_area: a_r,
        navkit_area: a_c,
        height,
        slope,
    };
    let rset: HashSet<i64> = rkey.iter().copied().collect();
    Diagnosis {
        summary,
        cells,
        edges,
        portals_dice: pr,
        portals_navkit: pc,
        only_dice: (0..rij.len()).filter(|&k| !both[k]).map(|k| rij[k]).collect(),
        only_navkit: (0..cij.len())
            .filter(|&k| !rset.contains(&ckey[k]))
            .map(|k| cij[k])
            .collect(),
    }
}

/// `worst_square(edges)`: the 100 m square with the most missing + extra edges (the first seen of equals), or `None`.
#[must_use]
pub fn worst_square(e: &Edges, size: f64) -> Option<[f64; 4]> {
    let mut sq: Vec<((i64, i64), usize)> = Vec::new();
    let mut at: HashMap<(i64, i64), usize> = HashMap::new();
    for k in 0..e.kind.len() {
        if matches!(e.kind[k], Kind::Missing | Kind::Extra) {
            let (x, z) = (e.mid[k][0] as f64 / 2.0 * GRID, e.mid[k][1] as f64 / 2.0 * GRID);
            let c = ((x / size).floor() as i64, (z / size).floor() as i64);
            let slot = *at.entry(c).or_insert_with(|| {
                sq.push((c, 0));
                sq.len() - 1
            });
            sq[slot].1 += 1;
        }
    }
    let mut best: Option<((i64, i64), usize)> = None;
    for &(c, n) in &sq {
        if best.is_none_or(|(_, b)| n > b) {
            best = Some((c, n));
        }
    }
    best.map(|((i, j), _)| {
        [
            i as f64 * size,
            j as f64 * size,
            (i + 1) as f64 * size,
            (j + 1) as f64 * size,
        ]
    })
}
