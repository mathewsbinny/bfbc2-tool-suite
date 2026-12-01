//! Stage 2: Tile area partitioning (`0x011B4F30` -> `0x011B4050` -> `0x011B2970` + `0x011B2870` -> `0x011B31C0`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bc2_navbuild::{Cell, Level, Rule};

use crate::config::KynapseConfig;
use crate::udg::{DIRS4, UdgSector, UdgTile, diag_index};

/// One partitioned local area (`Kaim::Map`) inside a tile.
#[derive(Debug, Clone)]
pub struct KaimMap {
    /// Tile key `(tx, tz)`.
    pub tile: (i64, i64),
    /// Cells `(x, z, surface)` belonging to this area.
    pub cells: Vec<Cell>,
    /// Minimum surface height in metres (`Map+0x1C`).
    pub y_min: f64,
    /// Maximum surface height in metres (`Map+0x20`).
    pub y_max: f64,
}

struct SeedPatch {
    cells: Vec<Cell>,
    y_min: f64,
    y_max: f64,
    above: Option<usize>,
    below: Option<usize>,
}

fn uf_find(parent: &mut [usize], mut u: usize) -> usize {
    while let Some(&p) = parent.get(u) {
        if p == u {
            break;
        }
        if let Some(&gp) = parent.get(p)
            && let Some(slot) = parent.get_mut(u)
        {
            *slot = gp;
        }
        u = p;
    }
    u
}

/// Partition one `UdgTile` into `KaimMap` areas via Phase 1 (`0x011B4050`/`0x011B2970`/`0x011B2870`)
/// followed by Phase 2 (`0x011B31C0` area merge pass).
#[expect(
    clippy::too_many_lines,
    reason = "faithfully mirrors 0x011B4050 Phase 1 and 0x011B31C0 Phase 2 in sequence"
)]
fn partition_tile(
    tile: &UdgTile,
    level: &Level,
    gi0: i64,
    gj0: i64,
    cfg: &KynapseConfig,
    rule: Rule,
) -> Vec<KaimMap> {
    let max_span = 0.75 * cfg.entity_height;
    let min_sep = 0.9 * cfg.entity_height;
    let seam_dy = 0.5 * cfg.entity_height;

    let mut patches: Vec<SeedPatch> = Vec::new();
    let mut assigned: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();

    let mut xs: Vec<i64> = tile.columns.keys().map(|&(x, _)| x).collect();
    xs.sort_unstable();
    xs.dedup();

    // Phase 1 (`0x011B4050` + `0x011B2970` + `0x011B2870`): 4-connected scan over columns `(x, z)`.
    for x in xs {
        let mut queue: VecDeque<i64> = tile
            .columns
            .keys()
            .filter(|&&(i, _)| i == x)
            .map(|&(_, j)| j)
            .collect();
        while let Some(z) = queue.pop_front() {
            if assigned.contains_key(&(x, z)) {
                continue;
            }
            let Some(vids) = tile.columns.get(&(x, z)) else {
                continue;
            };
            let m = vids.len();
            if tile.columns.contains_key(&(x, z - 1)) && !assigned.contains_key(&(x, z - 1)) {
                queue.push_front(z - 1);
            }
            if tile.columns.contains_key(&(x, z + 1)) && !assigned.contains_key(&(x, z + 1)) {
                queue.push_front(z + 1);
            }

            // `0x011B2970`: check 4-connected visited neighbours with the same stacked-layer count `m`.
            let mut joined: Option<Vec<usize>> = None;
            for (dir_idx, &(dx, dz)) in DIRS4.iter().enumerate() {
                let nb = (x + dx, z + dz);
                let (Some(n_vids), Some(n_areas)) = (tile.columns.get(&nb), assigned.get(&nb)) else {
                    continue;
                };
                if n_vids.len() != m {
                    continue;
                }
                let opp_idx = dir_idx ^ 1;
                let mut ok = true;
                for p in 0..m {
                    let (Some(&vid), Some(&nvid), Some(&a_idx)) = (vids.get(p), n_vids.get(p), n_areas.get(p)) else {
                        ok = false;
                        break;
                    };
                    let (Some(v), Some(nv), Some(a)) =
                        (tile.vertices.get(vid), tile.vertices.get(nvid), patches.get(a_idx))
                    else {
                        ok = false;
                        break;
                    };
                    let fwd = v.nb4.get(dir_idx).copied().flatten() == Some(nvid);
                    let rev = nv.nb4.get(opp_idx).copied().flatten() == Some(vid);
                    if !fwd && !rev {
                        ok = false;
                        break;
                    }
                    // `0x011B2870`: above/below clearance and 0.75 * EntityHeight span.
                    if let Some(bi) = a.below
                        && patches.get(bi).is_some_and(|b| b.y_max > v.y - min_sep)
                    {
                        ok = false;
                        break;
                    }
                    if let Some(ai) = a.above
                        && patches.get(ai).is_some_and(|u| u.y_min < v.y + min_sep)
                    {
                        ok = false;
                        break;
                    }
                    let nmin = a.y_min.min(v.y);
                    let nmax = a.y_max.max(v.y);
                    if nmax - nmin > max_span {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    joined = Some(n_areas.clone());
                    break;
                }
            }

            if let Some(target_areas) = joined {
                for (p, &a_idx) in target_areas.iter().enumerate() {
                    if let (Some(&vid), Some(a)) = (vids.get(p), patches.get_mut(a_idx))
                        && let Some(v) = tile.vertices.get(vid)
                    {
                        a.cells.push((x, z, v.surface));
                        a.y_min = a.y_min.min(v.y);
                        a.y_max = a.y_max.max(v.y);
                    }
                }
                assigned.insert((x, z), target_areas);
            } else {
                let base = patches.len();
                let mut new_ids = Vec::with_capacity(m);
                for (p, &vid) in vids.iter().enumerate() {
                    if let Some(v) = tile.vertices.get(vid) {
                        patches.push(SeedPatch {
                            cells: vec![(x, z, v.surface)],
                            y_min: v.y,
                            y_max: v.y,
                            above: (p + 1 < m).then_some(base + p + 1),
                            below: p.checked_sub(1).map(|q| base + q),
                        });
                        new_ids.push(base + p);
                    }
                }
                assigned.insert((x, z), new_ids);
            }
        }
    }

    // Phase 2 (`0x011B31C0`): merge adjacent compatible patches in the tile.
    let n_areas = patches.len();
    if n_areas <= 1 {
        return patches
            .into_iter()
            .filter(|p| !p.cells.is_empty())
            .map(|p| KaimMap {
                tile: tile.key,
                cells: p.cells,
                y_min: p.y_min,
                y_max: p.y_max,
            })
            .collect();
    }

    let mut alive = vec![true; n_areas];
    let mut parent: Vec<usize> = (0..n_areas).collect();
    let mut area_cols: Vec<BTreeSet<(i64, i64)>> = patches
        .iter()
        .map(|p| p.cells.iter().map(|&(x, z, _)| (x, z)).collect())
        .collect();
    let mut walk_nbs: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n_areas];
    let mut block_nbs: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n_areas];

    for (&(x, z), vids) in &tile.columns {
        let Some(a_ids) = assigned.get(&(x, z)) else {
            continue;
        };
        for &(dx, dz) in &[(1, 0), (0, 1), (1, 1), (1, -1)] {
            let nb = (x + dx, z + dz);
            let (Some(n_vids), Some(adj_areas)) = (tile.columns.get(&nb), assigned.get(&nb)) else {
                continue;
            };
            let cardinal = dx == 0 || dz == 0;
            for (p, &vid) in vids.iter().enumerate() {
                let (Some(&a), Some(v)) = (a_ids.get(p), tile.vertices.get(vid)) else {
                    continue;
                };
                for (q, &nvid) in n_vids.iter().enumerate() {
                    let (Some(&b), Some(nv)) = (adj_areas.get(q), tile.vertices.get(nvid)) else {
                        continue;
                    };
                    if a == b {
                        continue;
                    }
                    let fwd = level.neighbour(v.surface, gi0 + x, gj0 + z, dx, dz, None, rule) == Some(nv.surface);
                    let rev =
                        level.neighbour(nv.surface, gi0 + x + dx, gj0 + z + dz, -dx, -dz, None, rule)
                            == Some(v.surface);
                    // Enforce `0x0114FE50` cleaned diagonal mask on diagonal steps.
                    let diag_ok = if cardinal {
                        true
                    } else {
                        let d_fwd = diag_index(dx, dz).is_some_and(|di| tile.can_step_diag(vid, di));
                        let d_rev = diag_index(-dx, -dz).is_some_and(|di| tile.can_step_diag(nvid, di));
                        d_fwd || d_rev
                    };
                    if (fwd || rev) && diag_ok {
                        if let Some(s) = walk_nbs.get_mut(a) {
                            s.insert(b);
                        }
                        if let Some(s) = walk_nbs.get_mut(b) {
                            s.insert(a);
                        }
                    } else if cardinal && (cfg.strict_area_seams || (v.y - nv.y).abs() >= seam_dy) {
                        // `0x011B31C0` (`011B.c:2035-2540` for `this[0x596] == 0`): allow merge if a 2-step
                        // cardinal walk-around exists on either perpendicular side of the seam.
                        let has_walkaround = !cfg.strict_area_seams && {
                            let perp: [(i64, i64); 2] = if dx != 0 { [(0, 1), (0, -1)] } else { [(1, 0), (-1, 0)] };
                            perp.iter().any(|&(px, pz)| {
                                level
                                    .neighbour(v.surface, gi0 + x, gj0 + z, px, pz, None, rule)
                                    .and_then(|s1| level.neighbour(s1, gi0 + x + px, gj0 + z + pz, dx, dz, None, rule))
                                    .and_then(|s2| {
                                        level.neighbour(s2, gi0 + x + px + dx, gj0 + z + pz + dz, -px, -pz, None, rule)
                                    })
                                    == Some(nv.surface)
                            })
                        };
                        if !has_walkaround {
                            if let Some(s) = block_nbs.get_mut(a) {
                                s.insert(b);
                            }
                            if let Some(s) = block_nbs.get_mut(b) {
                                s.insert(a);
                            }
                        }
                    }
                }
            }
        }
    }

    let mut changed = true;
    while changed {
        changed = false;
        for a in 0..n_areas {
            if !alive.get(a).copied().unwrap_or(false) {
                continue;
            }
            let cands: Vec<usize> = walk_nbs
                .get(a)
                .map_or_default(|s| s.iter().copied().collect());
            for b_raw in cands {
                let b = uf_find(&mut parent, b_raw);
                if b == a || !alive.get(b).copied().unwrap_or(false) {
                    continue;
                }
                if block_nbs.get(a).is_some_and(|s| s.contains(&b)) {
                    continue;
                }
                // Single-layer-per-column invariant: disjoint `(x, z)` columns.
                let overlap = match (area_cols.get(a), area_cols.get(b)) {
                    (Some(ca), Some(cb)) => {
                        let (small, large) = if ca.len() <= cb.len() { (ca, cb) } else { (cb, ca) };
                        small.iter().any(|c| large.contains(c))
                    }
                    _ => true,
                };
                if overlap {
                    continue;
                }

                // Merge b into a.
                let (b_cells, b_ymin, b_ymax) = match patches.get_mut(b) {
                    Some(pb) => (std::mem::take(&mut pb.cells), pb.y_min, pb.y_max),
                    None => continue,
                };
                if let Some(pa) = patches.get_mut(a) {
                    pa.cells.extend(b_cells);
                    pa.y_min = pa.y_min.min(b_ymin);
                    pa.y_max = pa.y_max.max(b_ymax);
                }
                let b_cols = area_cols.get_mut(b).map_or_default(std::mem::take);
                if let Some(ca) = area_cols.get_mut(a) {
                    ca.extend(b_cols);
                }

                let b_walk = walk_nbs.get_mut(b).map_or_default(std::mem::take);
                for nb_raw in b_walk {
                    let nb = uf_find(&mut parent, nb_raw);
                    if nb != a && alive.get(nb).copied().unwrap_or(false) {
                        if let Some(s) = walk_nbs.get_mut(nb) {
                            s.remove(&b);
                            s.insert(a);
                        }
                        if let Some(s) = walk_nbs.get_mut(a) {
                            s.insert(nb);
                        }
                    }
                }
                if let Some(s) = walk_nbs.get_mut(a) {
                    s.remove(&b);
                    s.remove(&a);
                }

                let b_block = block_nbs.get_mut(b).map_or_default(std::mem::take);
                for nb_raw in b_block {
                    let nb = uf_find(&mut parent, nb_raw);
                    if nb != a && alive.get(nb).copied().unwrap_or(false) {
                        if let Some(s) = block_nbs.get_mut(nb) {
                            s.remove(&b);
                            s.insert(a);
                        }
                        if let Some(s) = block_nbs.get_mut(a) {
                            s.insert(nb);
                        }
                    }
                }
                if let Some(s) = block_nbs.get_mut(a) {
                    s.remove(&b);
                    s.remove(&a);
                }

                if let Some(slot) = alive.get_mut(b) {
                    *slot = false;
                }
                if let Some(slot) = parent.get_mut(b) {
                    *slot = a;
                }
                changed = true;
            }
        }
    }

    patches
        .into_iter()
        .enumerate()
        .filter(|(i, p)| alive.get(*i).copied().unwrap_or(false) && !p.cells.is_empty())
        .map(|(_, p)| KaimMap {
            tile: tile.key,
            cells: p.cells,
            y_min: p.y_min,
            y_max: p.y_max,
        })
        .collect()
}

/// Partition every tile of a `UdgSector` into `KaimMap` areas (Stage 2).
#[must_use]
pub fn partition_sector(sector: &UdgSector, level: &Level, cfg: &KynapseConfig, rule: Rule) -> Vec<KaimMap> {
    let (gi0, gj0) = sector.origin;
    let mut out = Vec::new();
    for tile in &sector.tiles {
        out.extend(partition_tile(tile, level, gi0, gj0, cfg, rule));
    }
    out
}
