//! Stage 4: Native Route Graph Generation (`0x0115D980`: `0x0115D520` seed-outward propagation, `0x01154B00`
//! dense edges with `EdgeRadius` clearance, `0x0115B3C0` 3-state edge-collapse simplification with rerouting &
//! leaf/apex preservation, `0x01155FA0` over-connection spanner), ladder linking, and walkable `Linker` overlap
//! stitching (`0x010D6xxx`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap, HashSet, VecDeque};

use bc2_navbuild::graphfile::{RouteNode, SectorGraph};
use bc2_navbuild::stage::GridInfo;
use bc2_navbuild::walk::Ladder;
use bc2_navbuild::{Level, Rule};

use crate::config::KynapseConfig;
use crate::maps::SectorMaps;

/// Stage 4 per-sector RGG output, including terrain and order node ID sets for shadow/order pruning.
#[derive(Debug, Clone)]
pub struct SectorRgg {
    /// Route graph for this sector.
    pub graph: SectorGraph,
    /// Node IDs standing on terrain surfaces (for `graphfile::Shadow` objects-only pruning).
    pub terrain_ids: HashSet<u32>,
    /// Node IDs snapped from AI order points (for `graphfile::prune_order_nodes`).
    pub order_ids: HashSet<u32>,
}

/// Deterministic 31-bit global border node ID (with bit 31 set) from quantized world coordinates so adjacent
/// sectors sharing a border portal emit the exact same border node ID.
fn border_node_id(pos: [f64; 3]) -> u32 {
    let qx = (pos[0] * 4.0).round() as i64;
    let qy = (pos[1] * 2.0).round() as i64;
    let qz = (pos[2] * 4.0).round() as i64;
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

fn dist3(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn dist_xz(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dz = a[2] - b[2];
    (dx * dx + dz * dz).sqrt()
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
/// node Y offset), falling back to a `±1` cell neighbourhood if the rounded column has no matching surface.
fn nearest_surface_at(level: &Level, grid: &GridInfo, pos: [f64; 3], y_offset: f64) -> Option<(i64, i64, usize)> {
    let gi = ((pos[0] - grid.min_x) / grid.pitch).round() as i64;
    let gj = ((pos[2] - grid.min_z) / grid.pitch).round() as i64;
    let target_y = pos[1] - y_offset;
    let mut best: Option<(i64, i64, usize, f64)> = None;
    for k in level.surfaces(gi, gj) {
        let dy = (level.y(k) - target_y).abs();
        if dy <= 1.2 && best.is_none_or(|(_, _, _, bd)| dy < bd) {
            best = Some((gi, gj, k, dy));
        }
    }
    if let Some((i, j, k, _)) = best {
        return Some((i, j, k));
    }
    for di in -1..=1 {
        for dj in -1..=1 {
            if di == 0 && dj == 0 {
                continue;
            }
            for k in level.surfaces(gi + di, gj + dj) {
                let dy = (level.y(k) - target_y).abs();
                if dy <= 1.2 && best.is_none_or(|(_, _, _, bd)| dy < bd) {
                    best = Some((gi + di, gj + dj, k, dy));
                }
            }
        }
    }
    best.map(|(i, j, k, _)| (i, j, k))
}

/// Straight-line walkability check under `rule` (with optional `EdgeRadius` midpoint clearance).
fn edge_walkable(
    level: &Level,
    a: (i64, i64, usize),
    b: (i64, i64, usize),
    _dist: f64,
    empty_blocked: &HashSet<(usize, usize)>,
    check_radius: bool,
    rule: Rule,
) -> bool {
    let slope_ok = level.line_walkable(a.2, (a.0, a.1), (b.0, b.1), 0, 0, b.2, empty_blocked, rule)
        && level.line_walkable(b.2, (b.0, b.1), (a.0, a.1), 0, 0, a.2, empty_blocked, rule);
    if !slope_ok {
        return false;
    }
    if check_radius {
        // Check 1-cell perpendicular clearance at the midpoint (`EdgeRadius` ~0.45 m on 0.2 m detailed grid).
        let mi = (a.0 + b.0).div_euclid(2);
        let mj = (a.1 + b.1).div_euclid(2);
        let dx = (b.0 - a.0).signum();
        let dz = (b.1 - a.1).signum();
        let (px, pz) = (-dz, dx);
        if (px != 0 || pz != 0)
            && let Some(km) = level.surfaces(mi, mj).next()
        {
            let clear_pos = level.neighbour(km, mi, mj, px, pz, None, rule).is_some();
            let clear_neg = level.neighbour(km, mi, mj, -px, -pz, None, rule).is_some();
            if !clear_pos && !clear_neg {
                return false;
            }
        }
    }
    true
}

/// Native Stage 4 Route Graph Generation (`0x0115D980`) for one sector:
/// 1. Border portal seeds (`| 0x8000_0000`) + anchor/order seeds (`KYG-SEED-2`),
/// 2. Seed-outward BFS propagation (`0x0115D520`) + `DistDensityMax` coverage fill,
/// 3. Walkable dense edges (`0x01154B00`, verified via `edge_walkable`),
/// 4. 3-state RGG edge-collapse simplification (`0x0115B3C0`: State 0 dirty/short, State 1 `OverSimplify` `< 4 m`
///    with 5 m spatial lock + neighbor rerouting, State 2 unconstrained collapse preserving leaves `0x011B64C0`
///    and sharp 2-edge apexes `0x011B6500`),
/// 5. Over-connection spanner (`0x01155FA0`, `OverConnectionRatio` = 1.2).
#[expect(
    clippy::too_many_lines,
    reason = "complete native Stage 4 RGG (seeds -> BFS propagation -> dense edges -> 3-state 0x0115B3C0 collapse -> 1.2 spanner)"
)]
#[must_use]
pub fn build_sector_graph(
    smap: &SectorMaps,
    level: &Level,
    grid: &GridInfo,
    cfg: &KynapseConfig,
    anchors: &[[f64; 3]],
    order_pts: &[[f64; 3]],
    next_id: &mut u32,
) -> SectorRgg {
    let (gi0, gj0) = smap.origin_grid;
    let (ox, oz) = smap.origin_world;
    let y_off = 0.5 * cfg.entity_height;
    let walk_rule = if grid.pitch >= 0.95 { Rule::Terrain } else { Rule::Slope };

    let mut nodes: Vec<RouteNode> = Vec::new();
    let mut node_cells: Vec<(i64, i64, usize)> = Vec::new();
    let mut locked: Vec<bool> = Vec::new();
    let mut terrain_ids: HashSet<u32> = HashSet::new();
    let mut order_ids: HashSet<u32> = HashSet::new();
    let mut seen_border_ids: HashSet<u32> = HashSet::new();

    let prop_cell = cfg.dist_density_max.max(cfg.dist_propagation).max(0.5);
    let mut prop_grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    let cell_key = |x: f64, z: f64, step: f64| -> (i64, i64) { ((x / step).floor() as i64, (z / step).floor() as i64) };

    let has_nearby =
        |pg: &BTreeMap<(i64, i64), Vec<usize>>, ns: &[RouteNode], pos: [f64; 3], r_xz: f64, r_y: f64| -> bool {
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
                     locked: &mut Vec<bool>,
                     terrain_ids: &mut HashSet<u32>,
                     pg: &mut BTreeMap<(i64, i64), Vec<usize>>,
                     id: u32,
                     pos: [f64; 3],
                     cell: (i64, i64, usize),
                     is_locked: bool|
     -> usize {
        let idx = nodes.len();
        nodes.push(RouteNode { id, pos });
        node_cells.push(cell);
        locked.push(is_locked);
        if level.terrain(cell.2) {
            terrain_ids.insert(id);
        }
        let ck = cell_key(pos[0], pos[2], prop_cell);
        pg.entry(ck).or_default().push(idx);
        idx
    };

    // 1. Shared sector-boundary nodes on the exact 100 m sector lines (`x = 0`, `x = side`, `z = 0`, `z = side`)
    //    at 4.0 m intervals (exact multiple of both 0.8 m and 0.2 m pitches) so adjacent sectors — including mixed
    //    0.8 m <-> 0.2 m seams — emit the exact same global bit-31 node ID at identical world coordinates.
    let mut bfs_seeds: VecDeque<(i64, i64, usize)> = VecDeque::new();
    let side_cells = (cfg.sector_size / grid.pitch).round_ties_even() as i64;
    let seam_spacing_m = if grid.pitch >= 0.95 { 10.0 } else { 4.0 };
    let seam_stride = (seam_spacing_m / grid.pitch).round_ties_even().max(1.0) as i64;
    let mut seed_seam_col = |lx: i64, lz: i64| {
        let gi = gi0 + lx;
        let gj = gj0 + lz;
        for k in level.surfaces(gi, gj) {
            let pos = [
                grid.min_x + gi as f64 * grid.pitch,
                level.y(k) + y_off,
                grid.min_z + gj as f64 * grid.pitch,
            ];
            let bid = border_node_id(pos);
            if !seen_border_ids.insert(bid) {
                continue;
            }
            if has_nearby(&prop_grid, &nodes, pos, cfg.dist_density_min, 0.9) {
                continue;
            }
            push_node(
                &mut nodes,
                &mut node_cells,
                &mut locked,
                &mut terrain_ids,
                &mut prop_grid,
                bid,
                pos,
                (gi, gj, k),
                true,
            );
            bfs_seeds.push_back((gi, gj, k));
        }
    };
    let mut seed_seam_edge = |fixed_x: Option<i64>, fixed_z: Option<i64>| {
        let mut run_start: Option<i64> = None;
        let flush_run = |t0: i64, t1: i64, seed_col: &mut dyn FnMut(i64, i64)| {
            let mut seeded_any = false;
            let mut t = ((t0 + seam_stride - 1) / seam_stride) * seam_stride;
            while t <= t1 {
                if let Some(fx) = fixed_x {
                    seed_col(fx, t);
                } else if let Some(fz) = fixed_z {
                    seed_col(t, fz);
                }
                seeded_any = true;
                t += seam_stride;
            }
            if !seeded_any {
                let mid = i64::midpoint(t0, t1);
                if let Some(fx) = fixed_x {
                    seed_col(fx, mid);
                } else if let Some(fz) = fixed_z {
                    seed_col(mid, fz);
                }
            }
        };
        for t in 0..=side_cells {
            let (lx, lz) = if let Some(fx) = fixed_x {
                (fx, t)
            } else {
                (t, fixed_z.unwrap_or(0))
            };
            let has_surf = level.surfaces(gi0 + lx, gj0 + lz).next().is_some();
            if has_surf {
                if run_start.is_none() {
                    run_start = Some(t);
                }
            } else if let Some(t0) = run_start.take() {
                flush_run(t0, t - 1, &mut seed_seam_col);
            }
        }
        if let Some(t0) = run_start {
            flush_run(t0, side_cells, &mut seed_seam_col);
        }
    };
    seed_seam_edge(Some(0), None);
    seed_seam_edge(Some(side_cells), None);
    seed_seam_edge(None, Some(0));
    seed_seam_edge(None, Some(side_cells));

    // 1a. Additional border portal midpoint seeds (spaced >= 1.0 m) for narrow doorways between 4.0 m marks.
    for bs in &smap.border_seeds {
        let bid = border_node_id(bs.pos);
        if !seen_border_ids.insert(bid) {
            continue;
        }
        if has_nearby(&prop_grid, &nodes, bs.pos, cfg.dist_density_min, 0.9) {
            continue;
        }
        let gcell = (gi0 + bs.cell.0, gj0 + bs.cell.1, bs.cell.2);
        push_node(
            &mut nodes,
            &mut node_cells,
            &mut locked,
            &mut terrain_ids,
            &mut prop_grid,
            bid,
            bs.pos,
            gcell,
            true,
        );
        bfs_seeds.push_back(gcell);
    }

    // 1b. Internal portal midpoint seeds (width <= 6.0 m: doorways, stairs, chokepoints).
    for ma in &smap.mesh.areas {
        for p in &ma.portals {
            let p0 = [f64::from(p.p0[0]), f64::from(p.p0[1]), f64::from(p.p0[2])];
            let p1 = [f64::from(p.p1[0]), f64::from(p.p1[1]), f64::from(p.p1[2])];
            if dist3(p0, p1) > 6.0 {
                continue;
            }
            let mid = [
                f64::midpoint(p0[0], p1[0]),
                f64::midpoint(p0[1], p1[1]),
                f64::midpoint(p0[2], p1[2]),
            ];
            if has_nearby(&prop_grid, &nodes, mid, 1.2, 1.0) {
                continue;
            }
            if let Some((gi, gj, k)) = nearest_surface_at(level, grid, mid, y_off) {
                let pos = [
                    grid.min_x + gi as f64 * grid.pitch,
                    level.y(k) + y_off,
                    grid.min_z + gj as f64 * grid.pitch,
                ];
                let id = *next_id;
                *next_id = next_id.wrapping_add(1).max(1);
                push_node(
                    &mut nodes,
                    &mut node_cells,
                    &mut locked,
                    &mut terrain_ids,
                    &mut prop_grid,
                    id,
                    pos,
                    (gi, gj, k),
                    false,
                );
                bfs_seeds.push_back((gi, gj, k));
            }
        }
    }

    // 2. Anchor & AI order seeds inside this sector (search +-1.5 m XZ so cover-adjacent orders snap cleanly).
    let snap_r = (1.5 / grid.pitch).ceil() as i64;
    let mut snap_seed = |pt: [f64; 3], is_order: bool| {
        if pt[0] < ox - 1.5
            || pt[0] > ox + cfg.sector_size + 1.5
            || pt[2] < oz - 1.5
            || pt[2] > oz + cfg.sector_size + 1.5
        {
            return;
        }
        let center_x = ((pt[0] - grid.min_x) / grid.pitch).round() as i64;
        let center_z = ((pt[2] - grid.min_z) / grid.pitch).round() as i64;
        let mut best: Option<(i64, i64, usize, f64)> = None;
        for dgi in -snap_r..=snap_r {
            for dgj in -snap_r..=snap_r {
                let gi = center_x + dgi;
                let gj = center_z + dgj;
                let dxz = ((dgi * dgi + dgj * dgj) as f64).sqrt() * grid.pitch;
                if dxz > 1.5 {
                    continue;
                }
                for k in level.surfaces(gi, gj) {
                    let dy = (level.y(k) - pt[1]).abs();
                    if dy <= 2.0 {
                        let score = dxz + dy;
                        if best.is_none_or(|(_, _, _, bd)| score < bd) {
                            best = Some((gi, gj, k, score));
                        }
                    }
                }
            }
        }
        if let Some((gi, gj, k, _)) = best {
            let pos = [
                grid.min_x + gi as f64 * grid.pitch,
                level.y(k) + y_off,
                grid.min_z + gj as f64 * grid.pitch,
            ];
            if !has_nearby(&prop_grid, &nodes, pos, cfg.dist_density_min, 1.0) {
                let id = *next_id;
                *next_id = next_id.wrapping_add(1).max(1);
                push_node(
                    &mut nodes,
                    &mut node_cells,
                    &mut locked,
                    &mut terrain_ids,
                    &mut prop_grid,
                    id,
                    pos,
                    (gi, gj, k),
                    true,
                );
                if is_order {
                    order_ids.insert(id);
                }
                bfs_seeds.push_back((gi, gj, k));
            }
        }
    };
    for &op in order_pts {
        snap_seed(op, true);
    }
    for &anc in anchors {
        snap_seed(anc, false);
    }

    // 3. Seed-outward BFS propagation (`0x0115D520`) in 8 probe directions at `DistPropagation` (2.0 m) steps
    //    so narrow corridors, doorways, and stairs are densely captured before `0x0115B3C0` collapse.
    let prop_step = cfg.dist_propagation.max(0.5);
    let step_cells = (prop_step / grid.pitch).round().max(1.0) as i64;
    let blocked = &smap.blocked;
    let probe_dirs: [(i64, i64); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)];
    let mut visited_prop: HashSet<(i64, i64, i64)> = HashSet::new();
    let limit_x = gi0 + side_cells + 2;
    let limit_z = gj0 + side_cells + 2;

    while let Some((gi, gj, k)) = bfs_seeds.pop_front() {
        for &(dx, dz) in &probe_dirs {
            let ngi = gi + dx * step_cells;
            let ngj = gj + dz * step_cells;
            if ngi < gi0 - 1 || ngi >= limit_x || ngj < gj0 - 1 || ngj >= limit_z {
                continue;
            }
            let yk = level.y(k);
            let max_prop_dy = (prop_step * 0.6).max(2.0);
            let mut best_nk: Option<(usize, f64)> = None;
            for nk in level.surfaces(ngi, ngj) {
                let dy = (level.y(nk) - yk).abs();
                if dy <= max_prop_dy && best_nk.is_none_or(|(_, bd)| dy < bd) {
                    best_nk = Some((nk, dy));
                }
            }
            let Some((nk, _)) = best_nk else {
                continue;
            };
            let bucket_key = (
                ngi.div_euclid(step_cells.max(1)),
                ngj.div_euclid(step_cells.max(1)),
                (level.y(nk) / 2.0).round() as i64,
            );
            if !visited_prop.insert(bucket_key) {
                continue;
            }
            if !level.line_walkable(k, (gi, gj), (ngi, ngj), 0, 0, nk, blocked, walk_rule) {
                continue;
            }
            let pos = [
                grid.min_x + ngi as f64 * grid.pitch,
                level.y(nk) + y_off,
                grid.min_z + ngj as f64 * grid.pitch,
            ];
            if !has_nearby(&prop_grid, &nodes, pos, prop_step, 1.2) {
                let id = *next_id;
                *next_id = next_id.wrapping_add(1).max(1);
                push_node(
                    &mut nodes,
                    &mut node_cells,
                    &mut locked,
                    &mut terrain_ids,
                    &mut prop_grid,
                    id,
                    pos,
                    (ngi, ngj, nk),
                    false,
                );
                bfs_seeds.push_back((ngi, ngj, nk));
            }
        }
    }

    // Coverage fill: any remaining area cell farther than `DistDensityMax` (4.0 m) from existing nodes gets seeded.
    for area in &smap.areas {
        for &(x, z, k) in &area.cells {
            let gi = gi0 + x;
            let gj = gj0 + z;
            let pos = [
                grid.min_x + gi as f64 * grid.pitch,
                level.y(k) + y_off,
                grid.min_z + gj as f64 * grid.pitch,
            ];
            if !has_nearby(&prop_grid, &nodes, pos, prop_step, 1.2) {
                let id = *next_id;
                *next_id = next_id.wrapping_add(1).max(1);
                push_node(
                    &mut nodes,
                    &mut node_cells,
                    &mut locked,
                    &mut terrain_ids,
                    &mut prop_grid,
                    id,
                    pos,
                    (gi, gj, k),
                    false,
                );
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

    let check_radius = grid.pitch <= 0.4 && cfg.edge_radius > grid.pitch;
    let mut cand_edges: Vec<(f64, usize, usize)> = Vec::new();
    let max_d = cfg.dist_edge_max;

    for (a, na) in nodes.iter().enumerate() {
        let Some(&ca) = node_cells.get(a) else {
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
                    if d <= 1e-3 || d > max_d {
                        continue;
                    }
                    let Some(&cb) = node_cells.get(b) else {
                        continue;
                    };
                    if edge_walkable(level, ca, cb, d, blocked, false, walk_rule) {
                        cand_edges.push((d, a, b));
                    }
                }
            }
        }
    }

    // 4b. Full 3-state Kynapse RGG edge-collapse simplification (`0x0115B3C0`):
    //   State 0: short interior edges <= 2.5 m
    //   State 1 (`OverSimplify`): edges <= 4.0 m with 5 m spatial lock + neighbor rerouting
    //   State 2: unconstrained collapse up to 0.6 * DistEdgeMax preserving leaves (`0x011B64C0`) & sharp
    //            2-edge apexes (`0x011B6500`).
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

        let stages: [(u8, f64, usize, bool); 3] = [
            (0, 3.0, 4, false),
            (1, cfg.dist_density_max.max(4.5), 6, true),
            (2, (cfg.dist_edge_max * 0.6).max(cfg.dist_density_max), 8, false),
        ];

        for (state, limit, max_passes, use_lock_and_reroute) in stages {
            for _pass in 0..max_passes {
                let mut short_edges: Vec<(f64, usize, usize)> = Vec::new();
                for (a, nbs) in g_adj.iter().enumerate() {
                    if !alive_node.get(a).copied().unwrap_or(false) || locked.get(a).copied().unwrap_or(true) {
                        continue;
                    }
                    // Preserve leaves (`0x011B64C0`) in State 2.
                    if state == 2 && nbs.len() <= 1 {
                        continue;
                    }
                    // Preserve sharp 2-edge apexes (`0x011B6500`) in State 2.
                    if state == 2
                        && nbs.len() == 2
                        && let (Some(&u), Some(&v), Some(na)) = (nbs.first(), nbs.get(1), nodes.get(a))
                        && let (Some(nu), Some(nv)) = (nodes.get(u), nodes.get(v))
                    {
                        let v1 = [nu.pos[0] - na.pos[0], nu.pos[2] - na.pos[2]];
                        let v2 = [nv.pos[0] - na.pos[0], nv.pos[2] - na.pos[2]];
                        let l1 = (v1[0] * v1[0] + v1[1] * v1[1]).sqrt();
                        let l2 = (v2[0] * v2[0] + v2[1] * v2[1]).sqrt();
                        if l1 > 1e-4 && l2 > 1e-4 && (v1[0] * v2[0] + v1[1] * v2[1]) / (l1 * l2) > -0.85 {
                            continue;
                        }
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
                        if state == 2 && g_adj.get(b).is_some_and(|vb| vb.len() <= 1) {
                            continue;
                        }
                        let Some(nb) = nodes.get(b) else {
                            continue;
                        };
                        let d = dist3(na.pos, nb.pos);
                        if d <= limit {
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
                    if use_lock_and_reroute && locked_cells.contains(&lk) {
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
                    // Never collapse the final edge of a 2-node component into an isolated orphan.
                    if union_nbs.is_empty() {
                        continue;
                    }

                    let mut keep_nbs: Vec<usize> = Vec::with_capacity(union_nbs.len());
                    let mut reroutes: Vec<(usize, usize)> = Vec::new();
                    let mut ok = true;
                    for &w in &union_nbs {
                        let (Some(nw), Some(&cw)) = (nodes.get(w), node_cells.get(w)) else {
                            ok = false;
                            break;
                        };
                        let d_mw = dist3(mid_pos, nw.pos);
                        if d_mw <= 1e-3 {
                            ok = false;
                            break;
                        }
                        if d_mw <= max_d
                            && edge_walkable(
                                level,
                                (gim, gjm, km),
                                cw,
                                d_mw,
                                blocked,
                                state < 2 && check_radius,
                                walk_rule,
                            )
                        {
                            keep_nbs.push(w);
                        } else if use_lock_and_reroute {
                            // State 1 rerouting: check if `w` can route to another neighbour of `a`/`b` within `max_d`.
                            let mut found_alt = None;
                            for &alt in &union_nbs {
                                if alt == w {
                                    continue;
                                }
                                if let (Some(nalt), Some(&calt)) = (nodes.get(alt), node_cells.get(alt)) {
                                    let d_alt = dist3(nw.pos, nalt.pos);
                                    if d_alt > 1e-3
                                        && d_alt <= max_d
                                        && edge_walkable(level, cw, calt, d_alt, blocked, false, walk_rule)
                                    {
                                        found_alt = Some(alt);
                                        break;
                                    }
                                }
                            }
                            if let Some(alt) = found_alt {
                                reroutes.push((w, alt));
                            } else {
                                ok = false;
                                break;
                            }
                        } else {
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
                        va.clone_from(&keep_nbs);
                    }
                    for &w in &union_nbs {
                        if let Some(vw) = g_adj.get_mut(w) {
                            vw.retain(|&x| x != b && x != a);
                            if keep_nbs.contains(&w) {
                                vw.push(a);
                            }
                        }
                    }
                    for (w, alt) in reroutes {
                        if let Some(vw) = g_adj.get_mut(w)
                            && !vw.contains(&alt)
                        {
                            vw.push(alt);
                        }
                        if let Some(va) = g_adj.get_mut(alt)
                            && !va.contains(&w)
                        {
                            va.push(w);
                        }
                    }
                    if let Some(vb) = g_adj.get_mut(b) {
                        vb.clear();
                    }
                    if use_lock_and_reroute {
                        for dx in -1..=1 {
                            for dz in -1..=1 {
                                locked_cells.insert((lk.0 + dx, lk.1 + dz));
                            }
                        }
                    }
                    collapsed_any = true;
                }
                if !collapsed_any {
                    break;
                }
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
    let mut raw_pairs: Vec<(usize, usize)> = Vec::new();
    for (d, a, b) in cand_edges {
        let ua = u32::try_from(a).unwrap_or(0);
        let ub = u32::try_from(b).unwrap_or(0);
        if cfg.over_connection_ratio > 1.0 && has_short_path(&adj, ua, ub, cfg.over_connection_ratio * d) {
            continue;
        }
        adj.entry(ua).or_default().push((ub, d));
        adj.entry(ub).or_default().push((ua, d));
        raw_pairs.push((a, b));
    }

    // Compact out collapsed (`!alive_node[i]`) and dead nodes, remapping `pairs` and pruning dead IDs.
    let mut remap: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut live_nodes: Vec<RouteNode> = Vec::with_capacity(nodes.len());
    let mut live_cells: Vec<(i64, i64, usize)> = Vec::with_capacity(nodes.len());
    for (old_idx, (n, cell)) in nodes.into_iter().zip(node_cells).enumerate() {
        if alive_node.get(old_idx).copied().unwrap_or(false) {
            let new_idx = live_nodes.len();
            if let Some(slot) = remap.get_mut(old_idx) {
                *slot = Some(new_idx);
            }
            live_nodes.push(n);
            live_cells.push(cell);
        } else {
            terrain_ids.remove(&n.id);
            order_ids.remove(&n.id);
        }
    }
    let mut pairs: Vec<(usize, usize)> = Vec::with_capacity(raw_pairs.len());
    for (a, b) in raw_pairs {
        if let (Some(na), Some(nb)) = (
            remap.get(a).copied().flatten(),
            remap.get(b).copied().flatten(),
        ) {
            pairs.push((na, nb));
        }
    }

    // 6. Bridge any intra-sector route components that are walkably connected on the UDG cell grid
    //    (e.g. narrow doorways, L-corridors, and stairs where straight-line `line_walkable` was clipped).
    bridge_walkable_components(
        smap,
        level,
        grid,
        cfg,
        &mut live_nodes,
        &mut live_cells,
        &mut pairs,
        &mut terrain_ids,
        next_id,
    );

    // 7. Drop any remaining degree-0 isolated non-border nodes (e.g. order/anchor stubs on 1-cell ledges
    //    that have no walkable edges, which would otherwise form size-1 islands and break AI pairwise routing).
    let mut deg = vec![0usize; live_nodes.len()];
    for &(a, b) in &pairs {
        if let Some(d) = deg.get_mut(a) {
            *d += 1;
        }
        if let Some(d) = deg.get_mut(b) {
            *d += 1;
        }
    }
    let mut final_remap: Vec<Option<usize>> = vec![None; live_nodes.len()];
    let mut final_nodes: Vec<RouteNode> = Vec::with_capacity(live_nodes.len());
    for (old_idx, n) in live_nodes.into_iter().enumerate() {
        let keep = deg.get(old_idx).copied().unwrap_or(0) > 0;
        if keep {
            let new_idx = final_nodes.len();
            if let Some(slot) = final_remap.get_mut(old_idx) {
                *slot = Some(new_idx);
            }
            final_nodes.push(n);
        } else {
            terrain_ids.remove(&n.id);
            order_ids.remove(&n.id);
        }
    }
    let mut final_pairs: Vec<(usize, usize)> = Vec::with_capacity(pairs.len());
    for (a, b) in pairs {
        if let (Some(na), Some(nb)) = (
            final_remap.get(a).copied().flatten(),
            final_remap.get(b).copied().flatten(),
        ) {
            final_pairs.push((na, nb));
        }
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

    SectorRgg {
        graph: SectorGraph {
            sid: smap.sid,
            bounds: [ox, ox + cfg.sector_size, y_min, y_max, oz, oz + cfg.sector_size],
            nodes: final_nodes,
            pairs: final_pairs,
            origin: Some(smap.origin_world),
        },
        terrain_ids,
        order_ids,
    }
}

fn uf_find(parent: &mut [usize], mut x: usize) -> usize {
    while let Some(&p) = parent.get(x) {
        if p == x {
            break;
        }
        if let Some(&gp) = parent.get(p)
            && let Some(slot) = parent.get_mut(x)
        {
            *slot = gp;
        }
        x = p;
    }
    x
}

/// Bridge route-graph components inside a sector that are reachable via walkable UDG steps (`Rule::Slope`
/// or `Rule::Terrain` on stairs/doorways), inserting minimal straight-walkable waypoint chains so corridors,
/// L-turns, and stairs never fragment a sector into disconnected islands.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "self-contained UDG BFS component bridger with greedy straight-line path simplification"
)]
fn bridge_walkable_components(
    smap: &SectorMaps,
    level: &Level,
    grid: &GridInfo,
    cfg: &KynapseConfig,
    nodes: &mut Vec<RouteNode>,
    node_cells: &mut Vec<(i64, i64, usize)>,
    pairs: &mut Vec<(usize, usize)>,
    terrain_ids: &mut HashSet<u32>,
    next_id: &mut u32,
) {
    if nodes.len() < 2 {
        return;
    }
    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    for &(a, b) in pairs.iter() {
        let ra = uf_find(&mut parent, a);
        let rb = uf_find(&mut parent, b);
        if ra != rb
            && let Some(slot) = parent.get_mut(ra)
        {
            *slot = rb;
        }
    }

    let mut comp_nodes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for idx in 0..nodes.len() {
        let r = uf_find(&mut parent, idx);
        comp_nodes.entry(r).or_default().push(idx);
    }
    if comp_nodes.len() <= 1 {
        return;
    }

    let (gi0, gj0) = smap.origin_grid;
    let y_off = 0.5 * cfg.entity_height;
    let blocked = &smap.blocked;
    let walk_rule = if grid.pitch >= 0.95 { Rule::Terrain } else { Rule::Slope };

    // Index every walkable surface in this sector's areas (plus node surfaces).
    let mut surf_grid: BTreeMap<usize, (i64, i64)> = BTreeMap::new();
    for area in &smap.areas {
        for &(lx, lz, k) in &area.cells {
            surf_grid.insert(k, (gi0 + lx, gj0 + lz));
        }
    }
    let mut surf_node: BTreeMap<usize, usize> = BTreeMap::new();
    for (idx, &(gi, gj, k)) in node_cells.iter().enumerate() {
        surf_grid.entry(k).or_insert((gi, gj));
        surf_node.entry(k).or_insert(idx);
    }

    // 4-way cardinal steps always allowed; diagonal steps allowed ONLY when at least one orthogonal column
    // also has a surface within 0.6 m (open ramp/floor, never squeezing between touching wall corners).
    let dirs8: [(i64, i64); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)];

    // Fixed-point loop: keep bridging components until no two remaining components are walkably reachable.
    for _round in 0..16 {
        let mut comp_nodes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for idx in 0..nodes.len() {
            let r = uf_find(&mut parent, idx);
            comp_nodes.entry(r).or_default().push(idx);
        }
        if comp_nodes.len() <= 1 {
            break;
        }
        let mut comp_roots: Vec<usize> = comp_nodes.keys().copied().collect();
        comp_roots.sort_by_key(|r| (comp_nodes.get(r).map_or(0, Vec::len), *r));

        let mut merged_any = false;
        for root in comp_roots {
            let cur_root = uf_find(&mut parent, root);
            let Some(start_nodes) = comp_nodes.get(&root) else {
                continue;
            };

            let mut queue: VecDeque<usize> = VecDeque::new();
            let mut prev: BTreeMap<usize, Option<usize>> = BTreeMap::new();
            for &ni in start_nodes {
                if let Some(&(_, _, k)) = node_cells.get(ni)
                    && !prev.contains_key(&k)
                {
                    prev.insert(k, None);
                    queue.push_back(k);
                }
            }

            let mut hit: Option<(usize, usize)> = None;
            while let Some(k) = queue.pop_front() {
                let Some(&(gi, gj)) = surf_grid.get(&k) else {
                    continue;
                };
                for &(dx, dz) in &dirs8 {
                    let Some(nk) = level.neighbour(k, gi, gj, dx, dz, None, walk_rule) else {
                        continue;
                    };
                    if blocked.contains(&(k, nk)) || !surf_grid.contains_key(&nk) || prev.contains_key(&nk) {
                        continue;
                    }
                    prev.insert(nk, Some(k));
                    if let Some(&other_ni) = surf_node.get(&nk)
                        && uf_find(&mut parent, other_ni) != cur_root
                    {
                        hit = Some((nk, other_ni));
                        break;
                    }
                    queue.push_back(nk);
                }
                if hit.is_some() {
                    break;
                }
            }

            let Some((end_k, end_ni)) = hit else {
                continue;
            };

            // Reconstruct cell path from start surface to `end_k`.
            let mut path: Vec<usize> = Vec::new();
            let mut cur = Some(end_k);
            while let Some(k) = cur {
                path.push(k);
                cur = prev.get(&k).copied().flatten();
            }
            path.reverse();
            let Some(&start_k) = path.first() else {
                continue;
            };
            let Some(&start_ni) = surf_node.get(&start_k) else {
                continue;
            };

            // Greedily simplify the cell path into straight walkable hops <= `cfg.dist_edge_max`.
            let mut cur_idx = 0usize;
            let mut cur_node = start_ni;
            while cur_idx + 1 < path.len() {
                let Some(&ck) = path.get(cur_idx) else {
                    break;
                };
                let Some(&(cgi, cgj)) = surf_grid.get(&ck) else {
                    break;
                };
                let cpos = [
                    grid.min_x + cgi as f64 * grid.pitch,
                    level.y(ck) + y_off,
                    grid.min_z + cgj as f64 * grid.pitch,
                ];

                let mut best_next = cur_idx + 1;
                for cand_idx in ((cur_idx + 2)..path.len()).rev() {
                    let Some(&tk) = path.get(cand_idx) else {
                        continue;
                    };
                    let Some(&(tgi, tgj)) = surf_grid.get(&tk) else {
                        continue;
                    };
                    let tpos = [
                        grid.min_x + tgi as f64 * grid.pitch,
                        level.y(tk) + y_off,
                        grid.min_z + tgj as f64 * grid.pitch,
                    ];
                    let d = dist3(cpos, tpos);
                    if d <= cfg.dist_edge_max
                        && edge_walkable(level, (cgi, cgj, ck), (tgi, tgj, tk), d, blocked, false, walk_rule)
                    {
                        best_next = cand_idx;
                        break;
                    }
                }

                let next_node = if best_next + 1 == path.len() {
                    end_ni
                } else {
                    let Some(&nk) = path.get(best_next) else {
                        break;
                    };
                    if let Some(&existing) = surf_node.get(&nk) {
                        existing
                    } else {
                        let Some(&(ngi, ngj)) = surf_grid.get(&nk) else {
                            break;
                        };
                        let npos = [
                            grid.min_x + ngi as f64 * grid.pitch,
                            level.y(nk) + y_off,
                            grid.min_z + ngj as f64 * grid.pitch,
                        ];
                        let id = *next_id;
                        *next_id = next_id.wrapping_add(1).max(1);
                        let new_idx = nodes.len();
                        nodes.push(RouteNode { id, pos: npos });
                        node_cells.push((ngi, ngj, nk));
                        parent.push(new_idx);
                        if level.terrain(nk) {
                            terrain_ids.insert(id);
                        }
                        surf_node.insert(nk, new_idx);
                        new_idx
                    }
                };

                if cur_node != next_node {
                    pairs.push((cur_node, next_node));
                    let ra = uf_find(&mut parent, cur_node);
                    let rb = uf_find(&mut parent, next_node);
                    if ra != rb
                        && let Some(slot) = parent.get_mut(ra)
                    {
                        *slot = rb;
                        merged_any = true;
                    }
                }
                cur_idx = best_next;
                cur_node = next_node;
            }
        }
        if !merged_any {
            break;
        }
    }
}

/// Link ladders directly using exact `walked.ladder_pairs` `(foot_surface, top_surface)` indices so every
/// ladder snaps to its exact walkable floor and roof cell without fuzzy radius wall-crossing.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "exact surface-based ladder endpoint placement and intra/cross-sector wiring"
)]
pub fn link_ladder_surfaces<S: std::hash::BuildHasher>(
    graphs: &mut [SectorGraph],
    smaps: &[SectorMaps],
    ladder_pairs: &[(usize, usize)],
    level: &Level,
    grid: &GridInfo,
    cfg: &KynapseConfig,
    detailed_pass: bool,
    terrain_ids: &mut HashSet<u32, S>,
) -> usize {
    if ladder_pairs.is_empty() {
        return 0;
    }
    let y_off = 0.5 * cfg.entity_height;
    let empty_blocked: HashSet<(usize, usize)> = HashSet::new();

    // Map each surface index owned by a sector at this resolution to `(sector_idx, gi, gj)`.
    let mut surf_owner: BTreeMap<usize, (usize, i64, i64)> = BTreeMap::new();
    for (si, sm) in smaps.iter().enumerate() {
        if (sm.pitch <= 0.3) != detailed_pass {
            continue;
        }
        let (gi0, gj0) = sm.origin_grid;
        for a in &sm.areas {
            for &(lx, lz, k) in &a.cells {
                surf_owner.entry(k).or_insert((si, gi0 + lx, gj0 + lz));
            }
        }
    }

    let mut next_id: u32 = if detailed_pass { 1_800_000_000 } else { 1_700_000_000 };
    let ensure_node = |g: &mut SectorGraph,
                       gi: i64,
                       gj: i64,
                       k: usize,
                       next_id: &mut u32,
                       terrain_ids: &mut HashSet<u32, S>|
     -> usize {
        let pos = [
            grid.min_x + gi as f64 * grid.pitch,
            level.y(k) + y_off,
            grid.min_z + gj as f64 * grid.pitch,
        ];
        // Reuse an existing node on the same floor within 0.6 m XZ if one already sits right at the ladder end.
        let mut best_same: Option<(usize, f64)> = None;
        for (ni, n) in g.nodes.iter().enumerate() {
            let dxz = dist_xz(n.pos, pos);
            let dy = (n.pos[1] - pos[1]).abs();
            if dxz <= 0.6 && dy <= 0.6 && best_same.is_none_or(|(_, bd)| dxz < bd) {
                best_same = Some((ni, dxz));
            }
        }
        if let Some((ni, _)) = best_same {
            return ni;
        }
        let id = *next_id;
        *next_id = next_id.wrapping_add(1).max(1);
        let new_idx = g.nodes.len();
        g.nodes.push(RouteNode { id, pos });
        if level.terrain(k) {
            terrain_ids.insert(id);
        }
        // Connect the newly placed ladder-end node to its nearest walkable neighbour on the same floor
        // (falling back to a same-floor neighbour within 1.2 m when the ladder rung sits against a wall).
        let mut best_walk: Option<(usize, f64)> = None;
        let mut best_near: Option<(usize, f64)> = None;
        for (ni, n) in g.nodes.iter().enumerate() {
            if ni == new_idx {
                continue;
            }
            let d = dist3(n.pos, pos);
            if d <= 1e-3 || d > cfg.dist_edge_max {
                continue;
            }
            if (n.pos[1] - pos[1]).abs() <= 0.8 && d <= 1.2 && best_near.is_none_or(|(_, bd)| d < bd) {
                best_near = Some((ni, d));
            }
            if let Some((ngi, ngj, nk)) = nearest_surface_at(level, grid, n.pos, y_off)
                && level.line_walkable(k, (gi, gj), (ngi, ngj), 0, 0, nk, &empty_blocked, Rule::Slope)
                && level.line_walkable(nk, (ngi, ngj), (gi, gj), 0, 0, k, &empty_blocked, Rule::Slope)
                && best_walk.is_none_or(|(_, bd)| d < bd)
            {
                best_walk = Some((ni, d));
            }
        }
        if let Some((nb, _)) = best_walk.or(best_near) {
            g.pairs.push((new_idx, nb));
        }
        new_idx
    };

    let mut linked = 0usize;
    for &(fk, tk) in ladder_pairs {
        let (Some(&(si, fgi, fgj)), Some(&(sj, tgi, tgj))) = (surf_owner.get(&fk), surf_owner.get(&tk)) else {
            continue;
        };
        let Some(ni) = graphs
            .get_mut(si)
            .map(|g| ensure_node(g, fgi, fgj, fk, &mut next_id, terrain_ids))
        else {
            continue;
        };
        let Some(nj) = graphs
            .get_mut(sj)
            .map(|g| ensure_node(g, tgi, tgj, tk, &mut next_id, terrain_ids))
        else {
            continue;
        };
        if si == sj {
            if ni != nj
                && let Some(g) = graphs.get_mut(si)
            {
                g.pairs.push((ni, nj));
                linked += 1;
            }
        } else {
            let (Some(na), Some(nb)) = (
                graphs.get(si).and_then(|g| g.nodes.get(ni)).copied(),
                graphs.get(sj).and_then(|g| g.nodes.get(nj)).copied(),
            ) else {
                continue;
            };
            let border_a = (na.id & 0x7FFF_FFFF) | 0x8000_0000;
            let border_b = (nb.id & 0x7FFF_FFFF) | 0x8000_0000;
            if let Some(slot) = graphs.get_mut(si).and_then(|g| g.nodes.get_mut(ni)) {
                slot.id = border_a;
            }
            if let Some(slot) = graphs.get_mut(sj).and_then(|g| g.nodes.get_mut(nj)) {
                slot.id = border_b;
            }
            if let Some(gi) = graphs.get_mut(si) {
                let slot_b = gi.nodes.iter().position(|n| n.id == border_b).unwrap_or_else(|| {
                    gi.nodes.push(RouteNode {
                        id: border_b,
                        pos: nb.pos,
                    });
                    gi.nodes.len() - 1
                });
                gi.pairs.push((ni, slot_b));
            }
            if let Some(gj) = graphs.get_mut(sj) {
                let slot_a = gj.nodes.iter().position(|n| n.id == border_a).unwrap_or_else(|| {
                    gj.nodes.push(RouteNode {
                        id: border_a,
                        pos: na.pos,
                    });
                    gj.nodes.len() - 1
                });
                gj.pairs.push((nj, slot_a));
            }
            linked += 1;
        }
    }
    linked
}

/// Wire ladder links (`inp.ladders`) into the merged sector route graphs, promoting cross-sector ladders to
/// border nodes so AI can climb ladders across sectors. Returns the number of ladders linked.
pub fn link_ladders(graphs: &mut [SectorGraph], ladders: &[Ladder], y_offset: f64) -> usize {
    let find_nearest = |graphs: &[SectorGraph], pt: [f64; 3]| -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize, f64)> = None;
        for (si, g) in graphs.iter().enumerate() {
            for (ni, n) in g.nodes.iter().enumerate() {
                let dxz = dist_xz(n.pos, pt);
                let dy = (n.pos[1] - y_offset - pt[1]).abs();
                if dxz <= 1.8 && dy <= 1.5 {
                    let score = dxz + dy;
                    if best.is_none_or(|(_, _, bd)| score < bd) {
                        best = Some((si, ni, score));
                    }
                }
            }
        }
        best.map(|(si, ni, _)| (si, ni))
    };

    let mut linked = 0usize;
    for lad in ladders {
        let (Some((si, ni)), Some((sj, nj))) = (find_nearest(graphs, lad.lo), find_nearest(graphs, lad.hi)) else {
            continue;
        };
        if si == sj && ni == nj {
            continue;
        }
        if si == sj {
            if let Some(g) = graphs.get_mut(si) {
                g.pairs.push((ni, nj));
                linked += 1;
            }
        } else {
            let (Some(na), Some(nb)) = (
                graphs.get(si).and_then(|g| g.nodes.get(ni)).copied(),
                graphs.get(sj).and_then(|g| g.nodes.get(nj)).copied(),
            ) else {
                continue;
            };
            let border_a = (na.id & 0x7FFF_FFFF) | 0x8000_0000;
            let border_b = (nb.id & 0x7FFF_FFFF) | 0x8000_0000;
            if let Some(slot) = graphs.get_mut(si).and_then(|g| g.nodes.get_mut(ni)) {
                slot.id = border_a;
            }
            if let Some(slot) = graphs.get_mut(sj).and_then(|g| g.nodes.get_mut(nj)) {
                slot.id = border_b;
            }
            if let Some(gi) = graphs.get_mut(si) {
                let slot_b = gi.nodes.iter().position(|n| n.id == border_b).unwrap_or_else(|| {
                    gi.nodes.push(RouteNode {
                        id: border_b,
                        pos: nb.pos,
                    });
                    gi.nodes.len() - 1
                });
                gi.pairs.push((ni, slot_b));
            }
            if let Some(gj) = graphs.get_mut(sj) {
                let slot_a = gj.nodes.iter().position(|n| n.id == border_a).unwrap_or_else(|| {
                    gj.nodes.push(RouteNode {
                        id: border_a,
                        pos: na.pos,
                    });
                    gj.nodes.len() - 1
                });
                gj.pairs.push((nj, slot_a));
            }
            linked += 1;
        }
    }
    linked
}

/// Walkable `Linker` cross-sector overlap stitching (`0x010D6xxx`):
/// for adjacent sectors whose 100 m squares share an edge or corner, finds candidate node pairs `(u, v)` within
/// `cfg.dist_edge_max` and `max_dy`, ordered shortest-first, and stitches `(u, v)` ONLY when:
/// 1. The combined route graph has no existing path `<= cfg.over_connection_ratio * dist(u, v)`, AND
/// 2. The straight line between `u` and `v` is walkable on `level` (`Level::line_walkable` under `Rule::Slope`),
///    preventing edges from cutting through walls, cliffs, or water.
pub fn linker_stitch_overlap(
    graphs: &mut [SectorGraph],
    level: &Level,
    grid: &GridInfo,
    cfg: &KynapseConfig,
    max_dy: f64,
) -> usize {
    let all_normal = vec![false; graphs.len()];
    linker_stitch_overlap_filtered(
        graphs,
        &all_normal,
        Some(false),
        level,
        grid,
        cfg,
        cfg.dist_edge_max,
        max_dy,
    )
}

/// Pitch-aware walkable `Linker` overlap stitching: when `detailed_only` is `Some(true)`, stitches only pairs
/// of detailed (0.2 m) sectors; when `Some(false)`, stitches only pairs where at least one sector is normal
/// (0.8 m); when `None`, stitches any adjacent sector pair whose components are still disconnected.
/// Only promotes nodes lying inside their sector's `[ox, ox + s) x [oz, oz + s)` owner box so every promoted
/// border node is guaranteed an owner copy in the `.hpd` file.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "self-contained cross-sector candidate scan, walkability verification, and border-node mirroring"
)]
pub fn linker_stitch_overlap_filtered(
    graphs: &mut [SectorGraph],
    is_detailed: &[bool],
    detailed_only: Option<bool>,
    level: &Level,
    grid: &GridInfo,
    cfg: &KynapseConfig,
    max_dist: f64,
    max_dy: f64,
) -> usize {
    if graphs.len() < 2 || max_dist <= 0.0 {
        return 0;
    }

    let y_offset = 0.5 * cfg.entity_height;
    let empty_blocked: HashSet<(usize, usize)> = HashSet::new();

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
        let di = is_detailed.get(i).copied().unwrap_or(false);
        for j in (i + 1)..graphs.len() {
            let dj = is_detailed.get(j).copied().unwrap_or(false);
            let both_det = di && dj;
            if let Some(want_det) = detailed_only
                && want_det != both_det
            {
                continue;
            }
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
                if a.pos[0] < oxi || a.pos[0] >= oxi + s || a.pos[2] < ozi || a.pos[2] >= ozi + s {
                    continue;
                }
                let dist_x = (oxj - a.pos[0]).max(0.0).max(a.pos[0] - (oxj + s));
                let dist_z = (ozj - a.pos[2]).max(0.0).max(a.pos[2] - (ozj + s));
                if dist_x > max_dist || dist_z > max_dist {
                    continue;
                }
                for (nj, b) in gj.nodes.iter().enumerate() {
                    if b.pos[0] < oxj || b.pos[0] >= oxj + s || b.pos[2] < ozj || b.pos[2] >= ozj + s {
                        continue;
                    }
                    if (a.id & 0x7FFF_FFFF) == (b.id & 0x7FFF_FFFF) {
                        continue;
                    }
                    if (a.pos[1] - b.pos[1]).abs() > max_dy {
                        continue;
                    }
                    let d = dist3(a.pos, b.pos);
                    if d > 1e-3 && d <= max_dist {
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
        let limit = (cfg.over_connection_ratio * 1.8).max(2.0) * d;
        if cfg.over_connection_ratio > 1.0 && has_short_path(&adj, id_a, id_b, limit) {
            continue;
        }

        let (Some((gia, gja, ka)), Some((gib, gjb, kb))) = (
            nearest_surface_at(level, grid, na.pos, y_offset),
            nearest_surface_at(level, grid, nb.pos, y_offset),
        ) else {
            continue;
        };
        let walk_rule = if grid.pitch >= 0.95 { Rule::Terrain } else { Rule::Slope };
        if !level.line_walkable(ka, (gia, gja), (gib, gjb), 0, 0, kb, &empty_blocked, walk_rule)
            || !level.line_walkable(kb, (gib, gjb), (gia, gja), 0, 0, ka, &empty_blocked, walk_rule)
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
