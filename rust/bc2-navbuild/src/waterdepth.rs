//! `navwater.py`'s measure (round PX1): does DICE's path data leave out ground under water? Every floor of every cell
//! (navdiff's 0.8 m cells, stacked floors apart) of a candidate file and of DICE's gets a water depth - the level's water
//! surface above it minus the ground (the terrain's height where the floor lies on terrain) - and the floors are
//! counted in depth bands. The Python's arithmetic and order: the barycentric expressions as NumPy evaluates them, the
//! cells in the order their sectors and areas come, `round(y, 1)` floors, numpy's `percentile` (linear) and `median`.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    reason = "a port of Python: counts far inside f64's exact integers, indexes after their lengths are checked, the Python's names"
)]

use std::collections::HashMap;

use bc2_formats::terrain::Heightfield;
use bc2_formats::{hpd, kymesh};

use crate::navdata::{GRID, STACK_TOL, Y_OFFSET};
use crate::pyjson::Value;
use crate::pymath::round_to;

/// The depth bands: (from, to, label).
pub const BANDS: [(f64, f64, &str); 8] = [
    (-1e9, -0.5, "dry (water more than 0.5 m below)"),
    (-0.5, 0.0, "at the shore (0-0.5 m below)"),
    (0.0, 0.5, "under 0-0.5 m"),
    (0.5, 1.0, "under 0.5-1 m"),
    (1.0, 1.5, "under 1-1.5 m"),
    (1.5, 2.0, "under 1.5-2 m"),
    (2.0, 3.0, "under 2-3 m"),
    (3.0, 1e9, "under more than 3 m"),
];
/// The water tiles' side (m).
pub const TILE: f64 = 16.0;
/// No water above a point.
pub const NO_WATER: f64 = -1e9;

/// An insertion-ordered map of cells to their height estimates.
pub type CellMap = Vec<((i64, i64), Vec<f64>)>;

/// `cells(path)`: (i, j) -> the ground height estimates of every area of every sector, in first-seen order; `None`
/// for a mesh the core does not read, a boundary value that is not finite, or two sectors with one id (the Python's
/// dict of sectors).
#[must_use]
pub fn cells(f: &hpd::HpdFile<'_>) -> Option<CellMap> {
    let mut ids = std::collections::HashSet::new();
    if !f.sectors.iter().all(|s| ids.insert(s.id)) {
        return None;
    }
    let mut out: CellMap = Vec::new();
    let mut at: HashMap<(i64, i64), usize> = HashMap::new();
    for s in &f.sectors {
        let m = kymesh::parse(s.mesh).ok()?;
        for a in &m.areas {
            let p = |v: [f32; 3]| (f64::from(v[0]), f64::from(v[1]), f64::from(v[2]));
            let mut segs = Vec::new();
            for line in &a.outline {
                for k in 0..line.len().saturating_sub(1) {
                    segs.push((p(line[k]), p(line[k + 1])));
                }
            }
            segs.extend(a.portals.iter().map(|b| (p(b.p0), p(b.p1))));
            segs.extend(a.border_portals.iter().map(|b| (p(b.p0), p(b.p1))));
            if segs
                .iter()
                .any(|(q, r)| [q.0, q.1, q.2, r.0, r.1, r.2].iter().any(|v| !v.is_finite()))
            {
                return None;
            }
            for (ij, y) in crate::parity::area_cells(&segs, GRID, Y_OFFSET) {
                let slot = *at.entry(ij).or_insert_with(|| {
                    out.push((ij, Vec::new()));
                    out.len() - 1
                });
                out[slot].1.push(y);
            }
        }
    }
    Some(out)
}

/// `water_heights(points, water)`: the water surface over each (x, z) point (the highest where pieces overlap),
/// [`NO_WATER`] where none; `None` for a triangle naming a vertex the mesh does not have.
#[must_use]
pub fn water_heights(points: &[[f64; 2]], verts: &[[f32; 3]], tris: &[[u32; 3]]) -> Option<Vec<f64>> {
    let mut top = vec![NO_WATER; points.len()];
    if tris.is_empty() {
        return Some(top);
    }
    let mut tiles: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (n, p) in points.iter().enumerate() {
        tiles
            .entry(((p[0] / TILE).floor() as i64, (p[1] / TILE).floor() as i64))
            .or_default()
            .push(n);
    }
    for t in tris {
        let mut v = [[0.0f64; 3]; 3];
        for (slot, &i) in v.iter_mut().zip(t) {
            let w = verts.get(i as usize)?;
            *slot = [f64::from(w[0]), f64::from(w[1]), f64::from(w[2])];
        }
        let lox = v[0][0].min(v[1][0]).min(v[2][0]);
        let hix = v[0][0].max(v[1][0]).max(v[2][0]);
        let loz = v[0][2].min(v[1][2]).min(v[2][2]);
        let hiz = v[0][2].max(v[1][2]).max(v[2][2]);
        let [[ax, ay, az], [bx, by, bz], [cx, cy, cz]] = v;
        let d = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
        let (a0, a1) = ((lox / TILE).floor() as i64, (hix / TILE).floor() as i64);
        let (b0, b1) = ((loz / TILE).floor() as i64, (hiz / TILE).floor() as i64);
        let mut any = false;
        for a in a0..=a1 {
            for b in b0..=b1 {
                any |= tiles.contains_key(&(a, b));
            }
        }
        if !any || d.abs() < 1e-12 {
            continue;
        }
        for a in a0..=a1 {
            for b in b0..=b1 {
                let Some(idx) = tiles.get(&(a, b)) else { continue };
                for &k in idx {
                    let p = points[k];
                    let l1 = ((bz - cz) * (p[0] - cx) + (cx - bx) * (p[1] - cz)) / d;
                    let l2 = ((cz - az) * (p[0] - cx) + (ax - cx) * (p[1] - cz)) / d;
                    let l3 = 1.0 - l1 - l2;
                    if l1 >= -1e-9 && l2 >= -1e-9 && l3 >= -1e-9 {
                        let y = l1 * ay + l2 * by + l3 * cy;
                        // np.maximum: a NaN on either side wins
                        top[k] = if top[k].is_nan() || y.is_nan() {
                            f64::NAN
                        } else {
                            top[k].max(y)
                        };
                    }
                }
            }
        }
    }
    Some(top)
}

/// `floors(cellmap)`: every floor of every cell, ((i, j), height estimate).
#[must_use]
pub fn floors(cm: &CellMap) -> Vec<((i64, i64), f64)> {
    let mut out: Vec<((i64, i64), f64)> = Vec::new();
    for (ij, ys) in cm {
        let mut r: Vec<f64> = ys.iter().map(|&v| round_to(v, 1)).collect();
        r.sort_by(f64::total_cmp);
        r.dedup();
        for y in r {
            if out.last().is_none_or(|l| l.0 != *ij || (l.1 - y).abs() > 1.0) {
                out.push((*ij, y));
            }
        }
    }
    out
}

/// `depths(entries, heightfield, water)`: per floor its water depth (NaN where no water is above).
#[must_use]
pub fn depths(
    entries: &[((i64, i64), f64)],
    hf: Option<&Heightfield>,
    verts: &[[f32; 3]],
    tris: &[[u32; 3]],
) -> Option<Vec<f64>> {
    let pts: Vec<[f64; 2]> = entries
        .iter()
        .map(|((i, j), _)| [*i as f64 * GRID, *j as f64 * GRID])
        .collect();
    let ground: Vec<f64> = entries
        .iter()
        .zip(&pts)
        .map(|((_, est), p)| match hf {
            Some(h) => {
                let t = h.height(p[0], p[1]);
                if (t - est).abs() < 1.5 { t } else { *est }
            }
            None => *est,
        })
        .collect();
    let w = water_heights(&pts, verts, tris)?;
    Some(
        w.iter()
            .zip(&ground)
            .map(|(&w, &g)| if w > NO_WATER / 2.0 { w - g } else { f64::NAN })
            .collect(),
    )
}

/// `band_of(d)`.
#[must_use]
pub fn band_of(d: f64) -> usize {
    if d.is_nan() {
        return 0;
    }
    BANDS
        .iter()
        .position(|&(a, b, _)| a <= d && d < b)
        .unwrap_or(BANDS.len() - 1)
}

/// `np.percentile(v, q)` (linear; v not empty, no NaN).
#[must_use]
pub fn percentile(v: &[f64], q: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    let virt = (n - 1) as f64 * (q / 100.0);
    let lo = virt.floor();
    let g = virt - lo;
    let lo = lo as usize;
    let hi = (lo + 1).min(n - 1);
    let (a, b) = (s[lo], s[hi]);
    let diff = b - a;
    if g >= 0.5 { b - diff * (1.0 - g) } else { a + diff * g }
}

fn int(n: usize) -> Value {
    Value::Int(n as i128)
}

/// `level_report`'s numbers for one level, after its water was found: the report's values in the Python's key order
/// (`None` where the core refuses).
#[must_use]
pub fn report(
    lv: &str,
    dice: &CellMap,
    navkit: &CellMap,
    hf: Option<&Heightfield>,
    verts: &[[f32; 3]],
    tris: &[[u32; 3]],
) -> Option<Vec<(String, Value)>> {
    let (fnk, fd) = (floors(navkit), floors(dice));
    let dn = depths(&fnk, hf, verts, tris)?;
    let dd = depths(&fd, hf, verts, tris)?;
    let mut floors_d: HashMap<(i64, i64), Vec<f64>> = HashMap::new();
    for (ij, y) in &fd {
        floors_d.entry(*ij).or_default().push(*y);
    }
    let mut count_n: HashMap<(i64, i64), usize> = HashMap::new();
    for (ij, _) in &fnk {
        *count_n.entry(*ij).or_default() += 1;
    }
    let has: Vec<bool> = fnk
        .iter()
        .map(|(ij, y)| match floors_d.get(ij) {
            Some(d) if !d.is_empty() => {
                (count_n[ij] == 1 && d.len() == 1) || d.iter().any(|yd| (y - yd).abs() <= STACK_TOL)
            }
            _ => false,
        })
        .collect();
    let bn: Vec<usize> = dn.iter().map(|&x| band_of(x)).collect();
    let bd: Vec<usize> = dd.iter().map(|&x| band_of(x)).collect();
    let mut rows = Vec::new();
    for (n, &(_, _, label)) in BANDS.iter().enumerate() {
        let sel: Vec<usize> = (0..bn.len()).filter(|&k| bn[k] == n).collect();
        let hs = sel.iter().filter(|&&k| has[k]).count();
        rows.push(Value::Dict(vec![
            ("band".into(), Value::Str(label.into())),
            ("navkit".into(), int(sel.len())),
            ("dice".into(), int(bd.iter().filter(|&&b| b == n).count())),
            ("navkit_in_dice".into(), int(hs)),
            (
                "share".into(),
                if sel.is_empty() {
                    Value::Null
                } else {
                    Value::Float(round_to(100.0 * hs as f64 / sel.len() as f64, 1))
                },
            ),
        ]));
    }
    let extra: Vec<bool> = has.iter().map(|h| !h).collect();
    let n_extra = extra.iter().filter(|&&e| e).count();
    let wet = (0..fnk.len())
        .filter(|&k| extra[k] && !dn[k].is_nan() && dn[k] >= 0.0)
        .count();
    let dice_wet: Vec<f64> = dd.iter().copied().filter(|d| !d.is_nan() && *d >= 0.0).collect();
    let limit = (!dice_wet.is_empty()).then(|| percentile(&dice_wet, 99.9));
    let bar = limit.unwrap_or(0.0);
    let deep = dn.iter().filter(|d| !d.is_nan() && **d > bar).count();
    Some(vec![
        ("level".into(), Value::Str(lv.into())),
        ("bands".into(), Value::List(rows)),
        ("navkit_cells".into(), int(fnk.len())),
        ("dice_cells".into(), int(fd.len())),
        ("extra_cells".into(), int(n_extra)),
        ("extra_under_water".into(), int(wet)),
        (
            "extra_under_water_pct".into(),
            Value::Float(round_to(100.0 * wet as f64 / n_extra.max(1) as f64, 1)),
        ),
        ("dice_under_water".into(), int(dice_wet.len())),
        (
            "dice_depth_limit".into(),
            limit.map_or(Value::Null, |l| Value::Float(round_to(l, 2))),
        ),
        ("navkit_deeper_than_dice".into(), int(deep)),
        (
            "navkit_deeper_pct_of_extra".into(),
            Value::Float(round_to(100.0 * deep as f64 / n_extra.max(1) as f64, 1)),
        ),
        ("water_triangles".into(), int(tris.len())),
    ])
}
