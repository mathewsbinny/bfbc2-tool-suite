//! Kynapse `0x011ACE20` / `0x011AA3A0` segment-chain chaining and simplification (round `NKM1`).
//!
//! `trace_emit` produces individual directed outline segments `(a, b)`. Kynapse chains connected
//! segments into polylines and runs `0x011AA3A0` before computing `inplace_size` (the midline-cut
//! trigger `KYG-AREA-4` / `KYG-AREA-5`) and writing the runtime mesh:
//! - D / E chains: `min_dev = -0.1 * pitch`, `max_dev = +0.8 * pitch`
//! - Outline / border chains: `min_dev = -0.1 * pitch`, `max_dev = +0.1 * pitch`
//! - Cumulative vertical deviation bounded by `±0.5 * entity_height` (`±0.95 m` for infantry)
//! - Direction turn dot product `>= -0.5` (no >120° hairpin collapse)
#![allow(
    clippy::indexing_slicing,
    reason = "outline chaining and RDP simplification index validated segment/vertex arrays"
)]

use std::collections::HashMap;

use bc2_formats::kymesh::Vec3;

/// Quantized endpoint key (0.1 mm resolution) for chaining directed segments without float-noise mismatches.
fn pt_key(p: Vec3) -> (i64, i64, i64) {
    (
        (f64::from(p[0]) * 10_000.0).round() as i64,
        (f64::from(p[1]) * 10_000.0).round() as i64,
        (f64::from(p[2]) * 10_000.0).round() as i64,
    )
}

/// Chains directed segments `(a, b)` into maximal polylines (preserving closed loops and all endpoints).
#[must_use]
pub fn chain_segments(segs: &[(Vec3, Vec3)]) -> Vec<Vec<Vec3>> {
    if segs.is_empty() {
        return Vec::new();
    }
    let n = segs.len();
    let mut by_start: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::with_capacity(n);
    let mut in_deg: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(n);
    for (idx, &(a, b)) in segs.iter().enumerate() {
        by_start.entry(pt_key(a)).or_default().push(idx);
        *in_deg.entry(pt_key(b)).or_default() += 1;
    }

    let mut used = vec![false; n];
    let mut chains = Vec::new();

    // First pass: start from open-chain heads (nodes with more outgoing than incoming segments)
    // Second pass: remaining unused segments (closed loops)
    for pass in 0..2 {
        for start_idx in 0..n {
            if used.get(start_idx).copied().unwrap_or(true) {
                continue;
            }
            let Some(&(a, b)) = segs.get(start_idx) else {
                continue;
            };
            if pass == 0 {
                let k = pt_key(a);
                let out_c = by_start.get(&k).map_or(0, Vec::len);
                let in_c = in_deg.get(&k).copied().unwrap_or(0);
                if out_c <= in_c {
                    continue;
                }
            }
            if let Some(u) = used.get_mut(start_idx) {
                *u = true;
            }
            let mut chain = vec![a, b];
            let mut cur_end = b;
            while let Some(cands) = by_start.get(&pt_key(cur_end)) {
                let next = cands
                    .iter()
                    .copied()
                    .find(|&idx| !used.get(idx).copied().unwrap_or(true));
                let Some(next_idx) = next else {
                    break;
                };
                if let Some(u) = used.get_mut(next_idx) {
                    *u = true;
                }
                if let Some(&(_, nb)) = segs.get(next_idx) {
                    chain.push(nb);
                    cur_end = nb;
                }
            }
            chains.push(chain);
        }
    }
    chains
}

#[derive(Clone, Copy)]
struct Seg {
    start: [f64; 3],
    end: [f64; 3],
    max_dev_pt: [f64; 3],
    pos_y_err: f64,
    neg_y_err: f64,
}

fn to_f64(p: Vec3) -> [f64; 3] {
    [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]
}

fn to_f32(p: [f64; 3]) -> Vec3 {
    [p[0] as f32, p[1] as f32, p[2] as f32]
}

/// Simplifies a single polyline using Kynapse's `0x011AA3A0` segment-merge criteria.
///
/// Endpoints of the chain are never moved, so closed loops remain strictly closed.
#[must_use]
pub fn simplify_polyline(pts: &[Vec3], min_dev: f64, max_dev: f64, half_h: f64) -> Vec<Vec3> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut segs: Vec<Seg> = pts
        .windows(2)
        .map(|w| {
            let s = to_f64(w[0]);
            let e = to_f64(w[1]);
            Seg {
                start: s,
                end: e,
                max_dev_pt: e,
                pos_y_err: 0.0,
                neg_y_err: 0.0,
            }
        })
        .collect();

    loop {
        let mut merged_any = false;
        let mut i = 0;
        while i + 1 < segs.len() {
            let (Some(cur), Some(next)) = (segs.get(i).copied(), segs.get(i + 1).copied()) else {
                break;
            };
            if let Some(combined) = try_merge(cur, next, min_dev, max_dev, half_h) {
                if let Some(slot) = segs.get_mut(i) {
                    *slot = combined;
                }
                segs.remove(i + 1);
                merged_any = true;
            } else {
                i += 1;
            }
        }
        if !merged_any {
            break;
        }
    }

    let mut out = Vec::with_capacity(segs.len() + 1);
    if let Some(first) = segs.first() {
        out.push(to_f32(first.start));
    }
    for s in &segs {
        out.push(to_f32(s.end));
    }
    out
}

fn try_merge(cur: Seg, next: Seg, min_dev: f64, max_dev: f64, half_h: f64) -> Option<Seg> {
    let d1 = [
        cur.end[0] - cur.start[0],
        cur.end[1] - cur.start[1],
        cur.end[2] - cur.start[2],
    ];
    let d2 = [
        next.end[0] - cur.end[0],
        next.end[1] - cur.end[1],
        next.end[2] - cur.end[2],
    ];
    let l1 = (d1[0] * d1[0] + d1[1] * d1[1] + d1[2] * d1[2]).sqrt();
    let l2 = (d2[0] * d2[0] + d2[1] * d2[1] + d2[2] * d2[2]).sqrt();
    if l1 <= 1e-6 || l2 <= 1e-6 {
        return None;
    }
    let dot = (d1[0] * d2[0] + d1[1] * d2[1] + d1[2] * d2[2]) / (l1 * l2);
    if dot < -0.5 {
        return None;
    }

    let vx = next.end[0] - cur.start[0];
    let vz = next.end[2] - cur.start[2];
    let len_xz = vx.hypot(vz);
    if len_xz <= 1e-6 {
        return None;
    }
    let ux = vx / len_xz;
    let uz = vz / len_xz;

    let cross = |p: [f64; 3]| ux * (p[2] - cur.start[2]) - uz * (p[0] - cur.start[0]);
    let f2 = cross(cur.max_dev_pt);
    if f2 > max_dev {
        return None;
    }
    let f10 = cross(cur.end);
    if f10 > max_dev || f10 < min_dev {
        return None;
    }
    let f9 = cross(next.max_dev_pt);
    if f9 > max_dev {
        return None;
    }

    // Vertical deviation of cur.end from the merged chord cur.start -> next.end
    let t = (((cur.end[0] - cur.start[0]) * ux + (cur.end[2] - cur.start[2]) * uz) / len_xz).clamp(0.0, 1.0);
    let y_interp = cur.start[1] + t * (next.end[1] - cur.start[1]);
    let err_y = cur.end[1] - y_interp;
    let (pos_y_err, neg_y_err) = if err_y >= 0.0 {
        let ny = cur.pos_y_err + err_y;
        if ny > half_h {
            return None;
        }
        (ny, cur.neg_y_err)
    } else {
        let ny = cur.neg_y_err + err_y;
        if ny < -half_h {
            return None;
        }
        (cur.pos_y_err, ny)
    };

    let max_dev_pt = if f10 > f2 && f10 >= f9 {
        cur.end
    } else if f9 > f2 && f9 > f10 {
        next.max_dev_pt
    } else {
        cur.max_dev_pt
    };

    Some(Seg {
        start: cur.start,
        end: next.end,
        max_dev_pt,
        pos_y_err,
        neg_y_err,
    })
}

/// Chains and simplifies an area's outline segments with Kynapse's `0x011ACE20` outline tolerances
/// (`[-0.1 * pitch, +0.1 * pitch]`, `±0.5 * entity_height`).
#[must_use]
pub fn simplify_outline(segs: &[(Vec3, Vec3)], pitch: f64, entity_height: f64) -> Vec<Vec<Vec3>> {
    let chains = chain_segments(segs);
    let min_dev = -0.1 * pitch;
    let max_dev = 0.1 * pitch;
    let half_h = 0.5 * entity_height;
    chains
        .into_iter()
        .map(|c| simplify_polyline(&c, min_dev, max_dev, half_h))
        .collect()
}

/// Simplifies an area's D-line chains with Kynapse's `0x011ACE20` D/E tolerances
/// (`[-0.1 * pitch, +0.8 * pitch]`, `±0.5 * entity_height`).
#[must_use]
pub fn simplify_d_lines(chains: &[Vec<Vec3>], pitch: f64, entity_height: f64) -> Vec<Vec<Vec3>> {
    let min_dev = -0.1 * pitch;
    let max_dev = 0.8 * pitch;
    let half_h = 0.5 * entity_height;
    chains
        .iter()
        .map(|c| simplify_polyline(c, min_dev, max_dev, half_h))
        .collect()
}

/// Simplifies a polyline in canonical endpoint order so reversed twins (`A -> B` and `B -> A`)
/// produce bit-identical reversed segment lists (preserving portal symmetry and boundary closure).
fn simplify_symmetric(pts: &[Vec3], tol: f64, half_h: f64) -> Vec<Vec3> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let reverse = match (pts.first(), pts.last()) {
        (Some(&a), Some(&b)) => pt_key(a) > pt_key(b),
        _ => false,
    };
    if reverse {
        let mut rev: Vec<Vec3> = pts.iter().rev().copied().collect();
        rev = simplify_polyline(&rev, -tol, tol, half_h);
        rev.reverse();
        rev
    } else {
        simplify_polyline(pts, -tol, tol, half_h)
    }
}

/// Chains and simplifies an area's intra-sector portals grouped by `target` area using Kynapse's
/// `0x011ACE20` portal tolerance (`±0.1 * pitch`, `±0.5 * entity_height`), preserving symmetry.
#[must_use]
pub fn simplify_portals(portals: &[(Vec3, Vec3, usize)], pitch: f64, entity_height: f64) -> Vec<(Vec3, Vec3, usize)> {
    if portals.len() < 2 {
        return portals.to_vec();
    }
    let mut order: Vec<usize> = Vec::new();
    let mut by_target: HashMap<usize, Vec<(Vec3, Vec3)>> = HashMap::new();
    for &(p0, p1, target) in portals {
        by_target
            .entry(target)
            .or_insert_with(|| {
                order.push(target);
                Vec::new()
            })
            .push((p0, p1));
    }
    let tol = 0.1 * pitch;
    let half_h = 0.5 * entity_height;
    let mut out = Vec::with_capacity(portals.len());
    for target in order {
        let Some(segs) = by_target.get(&target) else {
            continue;
        };
        for chain in chain_segments(segs) {
            let simp = simplify_symmetric(&chain, tol, half_h);
            for w in simp.windows(2) {
                out.push((w[0], w[1], target));
            }
        }
    }
    out
}

/// Chains and simplifies an area's border portals grouped by direction `(dx, dz)` using Kynapse's
/// `0x011ACE20` border-portal tolerance (`±0.1 * pitch`, `±0.5 * entity_height`), preserving symmetry.
#[must_use]
pub fn simplify_border_portals(
    borders: &[(Vec3, Vec3, (i64, i64))],
    pitch: f64,
    entity_height: f64,
) -> Vec<(Vec3, Vec3, (i64, i64))> {
    if borders.len() < 2 {
        return borders.to_vec();
    }
    let mut order: Vec<(i64, i64)> = Vec::new();
    let mut by_dir: HashMap<(i64, i64), Vec<(Vec3, Vec3)>> = HashMap::new();
    for &(p0, p1, dir) in borders {
        by_dir
            .entry(dir)
            .or_insert_with(|| {
                order.push(dir);
                Vec::new()
            })
            .push((p0, p1));
    }
    let tol = 0.1 * pitch;
    let half_h = 0.5 * entity_height;
    let mut out = Vec::with_capacity(borders.len());
    for dir in order {
        let Some(segs) = by_dir.get(&dir) else {
            continue;
        };
        for chain in chain_segments(segs) {
            let simp = simplify_symmetric(&chain, tol, half_h);
            for w in simp.windows(2) {
                out.push((w[0], w[1], dir));
            }
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::many_single_char_names, reason = "vertex labels a..e in unit test")]
mod tests {
    use super::*;

    #[test]
    fn chains_closed_square_and_preserves_closure() {
        let a = [0.0, 1.0, 0.0];
        let b = [1.0, 1.0, 0.0];
        let c = [2.0, 1.0, 0.0];
        let d = [2.0, 1.0, 2.0];
        let e = [0.0, 1.0, 2.0];
        // Collinear (a->b->c) plus other 3 sides of rectangle
        let segs = vec![(a, b), (b, c), (c, d), (d, e), (e, a)];
        let out = simplify_outline(&segs, 0.8, 1.9);
        assert_eq!(out.len(), 1);
        // Collinear midpoint b should be merged away, leaving a 4-edge closed loop (5 points, start == end)
        assert_eq!(out[0].len(), 5);
        assert_eq!(out[0].first(), out[0].last());
    }

    #[test]
    fn preserves_corner_exceeding_tolerance() {
        let pts = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.5], [2.0, 0.0, 0.0]];
        // Deviation 0.5 m exceeds 0.1 * 0.8 = 0.08 m -> corner kept
        let out = simplify_polyline(&pts, -0.08, 0.08, 0.95);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn merges_gentle_step_within_d_line_tolerance() {
        // 0.3 m bulge inside 0.8 * 0.8 = 0.64 m D-line tolerance -> merged
        let pts = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.3], [2.0, 0.0, 0.0]];
        let out = simplify_polyline(&pts, -0.08, 0.64, 0.95);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], [0.0, 0.0, 0.0]);
        assert_eq!(out[1], [2.0, 0.0, 0.0]);
    }

    #[test]
    fn portal_simplification_preserves_symmetry_between_twin_areas() {
        let p0 = [0.0, 1.0, 0.0];
        let p1 = [1.0, 1.0, 0.03];
        let p2 = [2.0, 1.0, 0.0];
        let fwd = simplify_portals(&[(p0, p1, 7), (p1, p2, 7)], 0.8, 1.9);
        let rev = simplify_portals(&[(p2, p1, 3), (p1, p0, 3)], 0.8, 1.9);
        assert_eq!(fwd.len(), 1);
        assert_eq!(rev.len(), 1);
        assert_eq!((fwd[0].0, fwd[0].1), (rev[0].1, rev[0].0));
    }
}
