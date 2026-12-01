//! Stage 4: Route Graph Generation (`0x0115D980`) and walkable `Linker` overlap stitching (`0x010D6xxx`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap, HashSet};

use bc2_navbuild::graphfile::{RouteNode, SectorGraph};
use bc2_navbuild::stage::GridInfo;
use bc2_navbuild::{Level, Rule};

use crate::config::KynapseConfig;
use crate::maps::SectorMaps;

/// Deterministic 31-bit global border node ID (with bit 31 set) from quantized world coordinates so adjacent
/// sectors sharing a border portal emit the exact same border node ID.
fn border_node_id(pos: [f64; 3]) -> u32 {
    let qx = (pos[0] * 4.0).round() as i64;
    let qy = (pos[1] * 2.0).round() as i64;
    let qz = (pos[2] * 4.0).round() as i64;
    // FNV-1a mix to 31 bits (non-zero).
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in [qx, qy, qz] {
        for b in v.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    let id31 = ((h ^ (h >> 32)) as u32) & 0x7FFF_FFFF;
    (id31.max(1)) | 0x8000_0000
}

/// Native Stage 4 Route Graph Generation (`0x0115D980`) for one sector:
/// 1. Border portal seeds (`| 0x8000_0000`) + anchor/spawn/order seeds (`KYG-SEED-2`),
/// 2. Propagation & density coverage (`0x0115D520`, `DistPropagation` spacing),
/// 3. Walkable dense edges (`0x01154B00`, verified via `Level::line_walkable`),
/// 4. Over-connection spanner (`0x01155FA0`, `OverConnectionRatio` = 1.2).
#[expect(
    clippy::too_many_lines,
    reason = "self-contained native Stage 4 RGG (seeds -> propagation -> walkable dense edges -> 1.2 spanner)"
)]
#[must_use]
pub fn build_sector_graph(
    smap: &SectorMaps,
    level: &Level,
    grid: &GridInfo,
    cfg: &KynapseConfig,
    anchors: &[[f64; 3]],
    next_id: &mut u32,
) -> SectorGraph {
    let (gi0, gj0) = smap.origin_grid;
    let (ox, oz) = smap.origin_world;
    let y_off = 0.5 * cfg.entity_height;

    let mut nodes: Vec<RouteNode> = Vec::new();
    let mut node_cells: Vec<(i64, i64, usize)> = Vec::new();
    let mut seen_border_ids: HashSet<u32> = HashSet::new();

    // Spatial hash at `max(dist_density_max, dist_propagation)` for O(1) density queries.
    let prop_cell = cfg.dist_density_max.max(cfg.dist_propagation).max(0.5);
    let mut prop_grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();

    let cell_key = |x: f64, z: f64, step: f64| -> (i64, i64) { ((x / step).floor() as i64, (z / step).floor() as i64) };

    let has_nearby = |pg: &BTreeMap<(i64, i64), Vec<usize>>,
                      ns: &[RouteNode],
                      pos: [f64; 3],
                      r_xz: f64,
                      r_y: f64|
     -> bool {
        let (cx, cz) = cell_key(pos[0], pos[2], prop_cell);
        let r2 = r_xz * r_xz;
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some(bucket) = pg.get(&(cx + dx, cz + dz)) {
                    for &idx in bucket {
                        if let Some(n) = ns.get(idx) {
                            let ddx = n.pos[0] - pos[0];
                            let ddz = n.pos[2] - pos[2];
                            if ddx * ddx + ddz * ddz < r2 && (n.pos[1] - pos[1]).abs() < r_y {
                                return true;
                            }
                        }
                    }
                }
            }
        }
        false
    };

    let push_node = |nodes: &mut Vec<RouteNode>,
                     node_cells: &mut Vec<(i64, i64, usize)>,
                     pg: &mut BTreeMap<(i64, i64), Vec<usize>>,
                     id: u32,
                     pos: [f64; 3],
                     cell: (i64, i64, usize)| {
        let idx = nodes.len();
        nodes.push(RouteNode { id, pos });
        node_cells.push(cell);
        let ck = cell_key(pos[0], pos[2], prop_cell);
        pg.entry(ck).or_default().push(idx);
    };

    // 1. Border portal seeds (locked, global bit-31 IDs shared across adjacent sectors).
    for bs in &smap.border_seeds {
        let bid = border_node_id(bs.pos);
        if !seen_border_ids.insert(bid) {
            continue;
        }
        if has_nearby(&prop_grid, &nodes, bs.pos, 0.5, 0.8) {
            continue;
        }
        let gcell = (gi0 + bs.cell.0, gj0 + bs.cell.1, bs.cell.2);
        push_node(&mut nodes, &mut node_cells, &mut prop_grid, bid, bs.pos, gcell);
    }

    // 2. Anchor seeds (soldier spawns & AI order points inside this sector).
    for &anc in anchors {
        if anc[0] < ox - 1.0 || anc[0] > ox + cfg.sector_size + 1.0 || anc[2] < oz - 1.0 || anc[2] > oz + cfg.sector_size + 1.0
        {
            continue;
        }
        let gi = ((anc[0] - grid.min_x) / grid.pitch).round() as i64;
        let gj = ((anc[2] - grid.min_z) / grid.pitch).round() as i64;
        let mut best: Option<(usize, f64)> = None;
        for k in level.surfaces(gi, gj) {
            let dy = (level.y(k) - anc[1]).abs();
            if dy <= 1.5 && best.is_none_or(|(_, bd)| dy < bd) {
                best = Some((k, dy));
            }
        }
        if let Some((k, _)) = best {
            let pos = [
                grid.min_x + gi as f64 * grid.pitch,
                level.y(k) + y_off,
                grid.min_z + gj as f64 * grid.pitch,
            ];
            if !has_nearby(&prop_grid, &nodes, pos, cfg.dist_density_min, 1.0) {
                let id = *next_id;
                *next_id = next_id.wrapping_add(1).max(1);
                push_node(&mut nodes, &mut node_cells, &mut prop_grid, id, pos, (gi, gj, k));
            }
        }
    }

    // 3. Propagation (`0x0115D520`): stamp nodes at `DistPropagation` (2.0 m) spacing over all area cells,
    //    then collapse short interior edges in Step 4b (`0x0115B3C0`).
    let mut locked: Vec<bool> = vec![true; nodes.len()];
    for area in &smap.areas {
        for &(x, z, k) in &area.cells {
            let gi = gi0 + x;
            let gj = gj0 + z;
            let pos = [
                grid.min_x + gi as f64 * grid.pitch,
                level.y(k) + y_off,
                grid.min_z + gj as f64 * grid.pitch,
            ];
            if !has_nearby(&prop_grid, &nodes, pos, cfg.dist_propagation, 1.2) {
                let id = *next_id;
                *next_id = next_id.wrapping_add(1).max(1);
                push_node(&mut nodes, &mut node_cells, &mut prop_grid, id, pos, (gi, gj, k));
                locked.push(false);
            }
        }
    }

    // 4. Dense walkable edges (`0x01154B00`) within `DistEdgeMax`, spatial-hashed for speed.
    let edge_cell = cfg.dist_edge_max.max(1.0);
    let mut edge_grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (idx, n) in nodes.iter().enumerate() {
        edge_grid
            .entry(cell_key(n.pos[0], n.pos[2], edge_cell))
            .or_default()
            .push(idx);
    }

    let empty_blocked: HashSet<(usize, usize)> = HashSet::new();
    let mut cand_edges: Vec<(f64, usize, usize)> = Vec::new();
    let max_d = cfg.dist_edge_max;

    for (a, na) in nodes.iter().enumerate() {
        let Some(&(gia, gja, ka)) = node_cells.get(a) else {
            continue;
        };
        let (cx, cz) = cell_key(na.pos[0], na.pos[2], edge_cell);
        for dx in -1..=1 {
            for dz in -1..=1 {
                let Some(bucket) = edge_grid.get(&(cx + dx, cz + dz)) else {
                    continue;
                };
                for &b in bucket {
                    if b <= a {
                        continue;
                    }
                    let Some(nb) = nodes.get(b) else {
                        continue;
                    };
                    if (na.pos[1] - nb.pos[1]).abs() > cfg.max_delta_height {
                        continue;
                    }
                    let d = dist3(na.pos, nb.pos);
                    if d <= 1e-4 || d > max_d {
                        continue;
                    }
                    let Some(&(gib, gjb, kb)) = node_cells.get(b) else {
                        continue;
                    };
                    if level.line_walkable(ka, (gia, gja), (gib, gjb), 0, 0, kb, &empty_blocked, Rule::Slope)
                        && level.line_walkable(kb, (gib, gjb), (gia, gja), 0, 0, ka, &empty_blocked, Rule::Slope)
                    {
                        cand_edges.push((d, a, b));
                    }
                }
            }
        }
    }

    // 4b. Kynapse RGG edge-collapse simplification (`0x0115B3C0`): collapse unlocked interior edges under
    //     `DistDensityMax` (4.0 m) into their walkable midpoint with a 5 m spatial lock per pass.
    let mut alive_node = vec![true; nodes.len()];
    if cfg.over_simplify && nodes.len() > 2 {
        let mut g_adj: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        for &(_, a, b) in &cand_edges {
            if let Some(va) = g_adj.get_mut(a) {
                va.push(b);
            }
            if let Some(vb) = g_adj.get_mut(b) {
                vb.push(a);
            }
        }
        let collapse_limit = cfg.dist_density_max.min(4.0);
        for _pass in 0..4 {
            let mut short_edges: Vec<(f64, usize, usize)> = Vec::new();
            for (a, nbs) in g_adj.iter().enumerate() {
                if !alive_node.get(a).copied().unwrap_or(false) || locked.get(a).copied().unwrap_or(true) {
                    continue;
                }
                let Some(na) = nodes.get(a) else {
                    continue;
                };
                for &b in nbs {
                    if b <= a
                        || !alive_node.get(b).copied().unwrap_or(false)
                        || locked.get(b).copied().unwrap_or(true)
                    {
                        continue;
                    }
                    let Some(nb) = nodes.get(b) else {
                        continue;
                    };
                    let d = dist3(na.pos, nb.pos);
                    if d <= collapse_limit {
                        short_edges.push((d, a, b));
                    }
                }
            }
            short_edges.sort_by(|x, y| x.0.total_cmp(&y.0).then_with(|| (x.1, x.2).cmp(&(y.1, y.2))));

            let mut locked_cells: HashSet<(i64, i64)> = HashSet::new();
            let mut collapsed_any = false;
            for (_, a, b) in short_edges {
                if !alive_node.get(a).copied().unwrap_or(false) || !alive_node.get(b).copied().unwrap_or(false) {
                    continue;
                }
                let (Some(na), Some(nb)) = (nodes.get(a).copied(), nodes.get(b).copied()) else {
                    continue;
                };
                let mid = [
                    f64::midpoint(na.pos[0], nb.pos[0]),
                    f64::midpoint(na.pos[1], nb.pos[1]),
                    f64::midpoint(na.pos[2], nb.pos[2]),
                ];
                let lk = ((mid[0] / 5.0).floor() as i64, (mid[2] / 5.0).floor() as i64);
                if locked_cells.contains(&lk) {
                    continue;
                }
                let Some((gim, gjm, km)) = nearest_surface_at(level, grid, mid, y_off) else {
                    continue;
                };
                let mid_pos = [
                    grid.min_x + gim as f64 * grid.pitch,
                    level.y(km) + y_off,
                    grid.min_z + gjm as f64 * grid.pitch,
                ];

                // Every neighbour of `a` and `b` must remain within `DistEdgeMax` and straight-line walkable to `mid`.
                let mut union_nbs: Vec<usize> = Vec::new();
                if let Some(va) = g_adj.get(a) {
                    for &w in va {
                        if w != b && alive_node.get(w).copied().unwrap_or(false) {
                            union_nbs.push(w);
                        }
                    }
                }
                if let Some(vb) = g_adj.get(b) {
                    for &w in vb {
                        if w != a && alive_node.get(w).copied().unwrap_or(false) && !union_nbs.contains(&w) {
                            union_nbs.push(w);
                        }
                    }
                }
                let mut ok = true;
                for &w in &union_nbs {
                    let (Some(nw), Some(&(giw, gjw, kw))) = (nodes.get(w), node_cells.get(w)) else {
                        ok = false;
                        break;
                    };
                    let d_mw = dist3(mid_pos, nw.pos);
                    if d_mw <= 1e-3
                        || d_mw > max_d
                        || !level.line_walkable(km, (gim, gjm), (giw, gjw), 0, 0, kw, &empty_blocked, Rule::Slope)
                        || !level.line_walkable(kw, (giw, gjw), (gim, gjm), 0, 0, km, &empty_blocked, Rule::Slope)
                    {
                        ok = false;
                        break;
                    }
                }
                if !ok {
                    continue;
                }

                // Collapse `b` into `a` at `mid_pos`.
                if let Some(slot) = nodes.get_mut(a) {
                    slot.pos = mid_pos;
                }
                if let Some(slot) = node_cells.get_mut(a) {
                    *slot = (gim, gjm, km);
                }
                if let Some(slot) = alive_node.get_mut(b) {
                    *slot = false;
                }
                if let Some(va) = g_adj.get_mut(a) {
                    va.clone_from(&union_nbs);
                }
                for &w in &union_nbs {
                    if let Some(vw) = g_adj.get_mut(w) {
                        vw.retain(|&x| x != b);
                        if !vw.contains(&a) {
                            vw.push(a);
                        }
                    }
                }
                if let Some(vb) = g_adj.get_mut(b) {
                    vb.clear();
                }
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        locked_cells.insert((lk.0 + dx, lk.1 + dz));
                    }
                }
                collapsed_any = true;
            }
            if !collapsed_any {
                break;
            }
        }

        // Rebuild candidate edges from collapsed graph.
        cand_edges.clear();
        for (a, nbs) in g_adj.iter().enumerate() {
            if !alive_node.get(a).copied().unwrap_or(false) {
                continue;
            }
            let Some(na) = nodes.get(a) else {
                continue;
            };
            for &b in nbs {
                if b > a
                    && alive_node.get(b).copied().unwrap_or(false)
                    && let Some(nb) = nodes.get(b)
                {
                    let d = dist3(na.pos, nb.pos);
                    if d > 1e-3 {
                        cand_edges.push((d, a, b));
                    }
                }
            }
        }
    }

    // 5. Over-connection spanner (`0x01155FA0`): keep shortest edges first when no path <= ratio * d exists.
    cand_edges.sort_by(|x, y| x.0.total_cmp(&y.0).then_with(|| (x.1, x.2).cmp(&(y.1, y.2))));
    let mut adj: BTreeMap<u32, Vec<(u32, f64)>> = BTreeMap::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (d, a, b) in cand_edges {
        let ua = u32::try_from(a).unwrap_or(0);
        let ub = u32::try_from(b).unwrap_or(0);
        if cfg.over_connection_ratio > 1.0 && has_short_path(&adj, ua, ub, cfg.over_connection_ratio * d) {
            continue;
        }
        adj.entry(ua).or_default().push((ub, d));
        adj.entry(ub).or_default().push((ua, d));
        pairs.push((a, b));
    }

    let (mut y_min, mut y_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for a in &smap.areas {
        y_min = y_min.min(a.y_min);
        y_max = y_max.max(a.y_max + cfg.entity_height);
    }
    if !y_min.is_finite() {
        y_min = 0.0;
        y_max = 1.0;
    }

    SectorGraph {
        sid: smap.sid,
        bounds: [ox, ox + cfg.sector_size, y_min, y_max, oz, oz + cfg.sector_size],
        nodes,
        pairs,
        origin: Some(smap.origin_world),
    }
}

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn has_short_path(adj: &BTreeMap<u32, Vec<(u32, f64)>>, start: u32, goal: u32, limit: f64) -> bool {
    #[derive(Copy, Clone)]
    struct State(f64, u32);
    impl Eq for State {}
    impl PartialEq for State {
        fn eq(&self, other: &Self) -> bool {
            self.0.to_bits() == other.0.to_bits() && self.1 == other.1
        }
    }
    impl Ord for State {
        fn cmp(&self, other: &Self) -> Ordering {
            other.0.total_cmp(&self.0).then_with(|| other.1.cmp(&self.1))
        }
    }
    impl PartialOrd for State {
        fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
            Some(self.cmp(other))
        }
    }

    let mut best: BTreeMap<u32, f64> = BTreeMap::new();
    let mut heap = BinaryHeap::new();
    best.insert(start, 0.0);
    heap.push(State(0.0, start));

    while let Some(State(cost, u)) = heap.pop() {
        if cost > limit {
            return false;
        }
        if u == goal {
            return true;
        }
        if best.get(&u).is_some_and(|&b| cost > b) {
            continue;
        }
        if let Some(nbs) = adj.get(&u) {
            for &(v, w) in nbs {
                let nc = cost + w;
                if nc <= limit && best.get(&v).is_none_or(|&b| nc < b) {
                    best.insert(v, nc);
                    heap.push(State(nc, v));
                }
            }
        }
    }
    false
}

/// Find the closest walkable surface in `level` at world position `pos` (accounting for Kynapse's `+EntityHeight/2`
/// node Y offset).
fn nearest_surface_at(level: &Level, grid: &GridInfo, pos: [f64; 3], y_offset: f64) -> Option<(i64, i64, usize)> {
    let gi = ((pos[0] - grid.min_x) / grid.pitch).round() as i64;
    let gj = ((pos[2] - grid.min_z) / grid.pitch).round() as i64;
    let target_y = pos[1] - y_offset;
    let mut best: Option<(usize, f64)> = None;
    for k in level.surfaces(gi, gj) {
        let dy = (level.y(k) - target_y).abs();
        if dy <= 1.2 && best.is_none_or(|(_, bd)| dy < bd) {
            best = Some((k, dy));
        }
    }
    best.map(|(k, _)| (gi, gj, k))
}

/// Walkable `Linker` cross-sector overlap stitching (`0x010D6xxx`):
/// for adjacent sectors whose 100 m squares share an edge or corner, finds candidate node pairs `(u, v)` within
/// `cfg.dist_edge_max` and `max_dy`, ordered shortest-first, and stitches `(u, v)` ONLY when:
/// 1. The combined route graph has no existing path `<= cfg.over_connection_ratio * dist(u, v)`, AND
/// 2. The straight line between `u` and `v` is walkable on `level` (`Level::line_walkable` under `Rule::Slope`),
///    preventing edges from cutting through walls, cliffs, or water.
#[expect(
    clippy::too_many_lines,
    reason = "self-contained cross-sector candidate scan, walkability verification, and border-node mirroring"
)]
pub fn linker_stitch_overlap(
    graphs: &mut [SectorGraph],
    level: &Level,
    grid: &GridInfo,
    cfg: &KynapseConfig,
    max_dy: f64,
) -> usize {
    if graphs.len() < 2 || cfg.dist_edge_max <= 0.0 {
        return 0;
    }

    let y_offset = 0.5 * cfg.entity_height;
    let empty_blocked: HashSet<(usize, usize)> = HashSet::new();

    // Global adjacency map by base node id (ignoring border bit 31) for over-connection checks.
    let mut adj: BTreeMap<u32, Vec<(u32, f64)>> = BTreeMap::new();
    for g in graphs.iter() {
        for &(a, b) in &g.pairs {
            if let (Some(na), Some(nb)) = (g.nodes.get(a), g.nodes.get(b)) {
                let d = dist3(na.pos, nb.pos);
                let ua = na.id & 0x7FFF_FFFF;
                let ub = nb.id & 0x7FFF_FFFF;
                adj.entry(ua).or_default().push((ub, d));
                adj.entry(ub).or_default().push((ua, d));
            }
        }
    }

    let mut cands: Vec<(f64, usize, usize, usize, usize)> = Vec::new();
    let s = cfg.sector_size;
    for i in 0..graphs.len() {
        let Some((oxi, ozi)) = graphs.get(i).and_then(|g| g.origin) else {
            continue;
        };
        for j in (i + 1)..graphs.len() {
            let Some((oxj, ozj)) = graphs.get(j).and_then(|g| g.origin) else {
                continue;
            };
            if (oxi - oxj).abs() > s + 1e-3 || (ozi - ozj).abs() > s + 1e-3 {
                continue;
            }
            let (Some(gi), Some(gj)) = (graphs.get(i), graphs.get(j)) else {
                continue;
            };
            for (ni, a) in gi.nodes.iter().enumerate() {
                let dist_x = (oxj - a.pos[0]).max(0.0).max(a.pos[0] - (oxj + s));
                let dist_z = (ozj - a.pos[2]).max(0.0).max(a.pos[2] - (ozj + s));
                if dist_x > cfg.dist_edge_max || dist_z > cfg.dist_edge_max {
                    continue;
                }
                for (nj, b) in gj.nodes.iter().enumerate() {
                    if (a.id & 0x7FFF_FFFF) == (b.id & 0x7FFF_FFFF) {
                        continue;
                    }
                    if (a.pos[1] - b.pos[1]).abs() > max_dy {
                        continue;
                    }
                    let d = dist3(a.pos, b.pos);
                    if d > 1e-4 && d <= cfg.dist_edge_max {
                        cands.push((d, i, ni, j, nj));
                    }
                }
            }
        }
    }

    cands.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| (a.1, a.2, a.3, a.4).cmp(&(b.1, b.2, b.3, b.4)))
    });

    let mut stitched = 0usize;
    for (d, si, ni, sj, nj) in cands {
        let Some(na) = graphs.get(si).and_then(|g| g.nodes.get(ni)).copied() else {
            continue;
        };
        let Some(nb) = graphs.get(sj).and_then(|g| g.nodes.get(nj)).copied() else {
            continue;
        };
        let id_a = na.id & 0x7FFF_FFFF;
        let id_b = nb.id & 0x7FFF_FFFF;
        let limit = cfg.over_connection_ratio * d;
        if cfg.over_connection_ratio > 1.0 && has_short_path(&adj, id_a, id_b, limit) {
            continue;
        }

        // Verify straight-line walkability on the sample grid before stitching.
        let (Some((gia, gja, ka)), Some((gib, gjb, kb))) = (
            nearest_surface_at(level, grid, na.pos, y_offset),
            nearest_surface_at(level, grid, nb.pos, y_offset),
        ) else {
            continue;
        };
        if !level.line_walkable(ka, (gia, gja), (gib, gjb), 0, 0, kb, &empty_blocked, Rule::Slope)
            || !level.line_walkable(kb, (gib, gjb), (gia, gja), 0, 0, ka, &empty_blocked, Rule::Slope)
        {
            continue;
        }

        let border_a = id_a | 0x8000_0000;
        let border_b = id_b | 0x8000_0000;
        if let Some(slot) = graphs.get_mut(si).and_then(|g| g.nodes.get_mut(ni)) {
            slot.id = border_a;
        }
        if let Some(slot) = graphs.get_mut(sj).and_then(|g| g.nodes.get_mut(nj)) {
            slot.id = border_b;
        }

        if let Some(gi) = graphs.get_mut(si) {
            let slot_b = if let Some(k) = gi.nodes.iter().position(|n| n.id == border_b) {
                k
            } else {
                gi.nodes.push(RouteNode {
                    id: border_b,
                    pos: nb.pos,
                });
                gi.nodes.len() - 1
            };
            gi.pairs.push((ni, slot_b));
        }
        if let Some(gj) = graphs.get_mut(sj) {
            let slot_a = if let Some(k) = gj.nodes.iter().position(|n| n.id == border_a) {
                k
            } else {
                gj.nodes.push(RouteNode {
                    id: border_a,
                    pos: na.pos,
                });
                gj.nodes.len() - 1
            };
            gj.pairs.push((nj, slot_a));
        }

        adj.entry(id_a).or_default().push((id_b, d));
        adj.entry(id_b).or_default().push((id_a, d));
        stitched += 1;
    }

    stitched
}
