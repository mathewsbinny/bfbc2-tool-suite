//! Stage 3: Native local map rebuild loop (`0x011B2160`: `0x011AE660` segment extraction, `0x011B1F70` portal
//! & border-portal merging, `0x011ACE20` outline simplification, `0x011AD550` exact post-simplification record
//! byte size check vs `this+0x598`, and `0x011B4BB0` 4-way midline cut).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use bc2_formats::kymesh::{Area as MeshArea, BorderPortal, Cell as MeshCell, Mesh, Portal, TileItem, Vec3};
use bc2_navbuild::graphfile::Border;
use bc2_navbuild::simplify;
use bc2_navbuild::stage::GridInfo;
use bc2_navbuild::{Level, Rule};

use crate::areas::KaimMap;
use crate::config::KynapseConfig;

/// A border portal midpoint recorded during Stage 3 for Stage 4 RGG border-node seeding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderSeed {
    /// World-space midpoint `[x, y, z]` (with `+0.5 * EntityHeight` Y offset).
    pub pos: [f64; 3],
    /// Local grid column `(x, z)` inside the sector and surface index `k`.
    pub cell: (i64, i64, usize),
    /// Outward sector direction `(di, dj)`.
    pub dir: (i64, i64),
}

/// Complete Stage 3 output for one sector.
#[derive(Debug, Clone)]
pub struct SectorMaps {
    /// Sector id (`0xXXYY`).
    pub sid: u32,
    /// Sector grid indices `(sx, sy)`.
    pub sector_xy: (i64, i64),
    /// Sector origin in global grid coordinates `(gi0, gj0)` and world coordinates `(ox, oz)`.
    pub origin_grid: (i64, i64),
    /// Sector 100 m world-space minimum corner `(ox, oz)`.
    pub origin_world: (f64, f64),
    /// Sample pitch of this sector (0.8 normal, 0.2 detailed).
    pub pitch: f64,
    /// Final areas (after any `0x011B4BB0` midline cuts).
    pub areas: Vec<KaimMap>,
    /// Serialized-ready `KynogonRuntimeMesh` structure.
    pub mesh: Mesh,
    /// Border portal descriptors for `graphfile::sector_links`.
    pub borders: Vec<Border>,
    /// Border portal seeds for Stage 4 RGG.
    pub border_seeds: Vec<BorderSeed>,
    /// Steep non-stair interior surface pairs (`D` detail drops) blocked to Stage 4 route edges.
    pub blocked: HashSet<(usize, usize)>,
}

/// Half-cell quantized corner `(2*x + ox, 2*z + oz)` for exact topological chaining.
type HalfPt = (i64, i64);
/// Local cell identifier `(x, z, surface)`.
type LocalCell = (i64, i64, usize);
/// Raw directed portal segment `(key, start, end, y, cell)`.
type PortalSeg<K> = (K, HalfPt, HalfPt, f64, LocalCell);
/// Merged collinear portal run `(key, start, end, y0, y1, cell0)`.
type PortalRun<K> = (K, HalfPt, HalfPt, f64, f64, LocalCell);

/// Exact in-place `Kaim::Map` binary record size in bytes (`0x011AD550`).
#[must_use]
pub fn exact_area_bytes(area: &MeshArea) -> usize {
    let outline_bytes: usize = area.outline.iter().map(|line| 8 + line.len() * 12).sum();
    let d_bytes: usize = area.d_lines.iter().map(|line| 8 + line.len() * 12).sum();
    let f_bytes: usize = area.cells.iter().map(|c| 16 + c.points.len() * 12).sum();
    0x50 + area.portals.len() * 0x20 + area.border_portals.len() * 0x2C + outline_bytes + d_bytes + f_bytes
}

/// Conservative pre-trace estimate used by standalone Stage 1–3 tests.
#[must_use]
pub fn estimate_record_bytes(map: &KaimMap) -> usize {
    64 + map.cells.len().saturating_mul(16)
}

/// Apply Kynapse's 4-way midline cut (`0x011B4BB0`, KYG-AREA-4) recursively to any `KaimMap` whose estimated
/// binary record size reaches `cfg.max_local_map_binary_size` (`this+0x598`, 32,767 B).
#[must_use]
pub fn enforce_midline_cuts(
    maps: Vec<KaimMap>,
    level: &Level,
    gi0: i64,
    gj0: i64,
    cfg: &KynapseConfig,
    rule: Rule,
) -> Vec<KaimMap> {
    let mut out = Vec::with_capacity(maps.len());
    let mut stack = maps;
    stack.reverse();

    while let Some(map) = stack.pop() {
        if estimate_record_bytes(&map) >= cfg.max_local_map_binary_size && map.cells.len() > 1 {
            let pieces = level.split_box(&map.cells, gi0, gj0, rule);
            if pieces.len() > 1 {
                for cells in pieces.into_iter().rev() {
                    let (mut y_min, mut y_max) = (f64::INFINITY, f64::NEG_INFINITY);
                    for &(_, _, k) in &cells {
                        let y = level.y(k);
                        y_min = y_min.min(y);
                        y_max = y_max.max(y);
                    }
                    stack.push(KaimMap {
                        tile: map.tile,
                        cells,
                        y_min,
                        y_max,
                    });
                }
                continue;
            }
        }
        out.push(map);
    }

    out
}

/// Directed CCW half-grid endpoints for the 4 cardinal sides of cell `(x, z)`.
const fn cell_side_half(x: i64, z: i64, dir_idx: usize) -> (HalfPt, HalfPt, (i64, i64)) {
    match dir_idx {
        0 => ((2 * x + 1, 2 * z - 1), (2 * x + 1, 2 * z + 1), (1, 0)),
        1 => ((2 * x - 1, 2 * z + 1), (2 * x - 1, 2 * z - 1), (-1, 0)),
        2 => ((2 * x + 1, 2 * z + 1), (2 * x - 1, 2 * z + 1), (0, 1)),
        _ => ((2 * x - 1, 2 * z - 1), (2 * x + 1, 2 * z - 1), (0, -1)),
    }
}

fn half_to_world(pt: HalfPt, y: f64, grid: &GridInfo, gi0: i64, gj0: i64) -> Vec3 {
    let wx = grid.min_x + (gi0 as f64 + pt.0 as f64 * 0.5) * grid.pitch;
    let wz = grid.min_z + (gj0 as f64 + pt.1 as f64 * 0.5) * grid.pitch;
    [wx as f32, y as f32, wz as f32]
}

/// Chain directed half-grid segments `(u -> v, y)` into open polylines and closed loops (`0x011AE660`),
/// and simplify interior points via Kynapse's `0x011AA3A0` chain simplification.
fn chain_and_simplify_outlines(
    segs: Vec<(HalfPt, HalfPt, f64, f64)>,
    grid: &GridInfo,
    gi0: i64,
    gj0: i64,
    entity_height: f64,
    over_simplify: bool,
) -> Vec<Vec<Vec3>> {
    if segs.is_empty() {
        return Vec::new();
    }
    let world_segs: Vec<(Vec3, Vec3)> = segs
        .into_iter()
        .map(|(u, v, y0, y1)| {
            (
                half_to_world(u, y0, grid, gi0, gj0),
                half_to_world(v, y1, grid, gi0, gj0),
            )
        })
        .collect();
    if over_simplify {
        return simplify::simplify_outline(&world_segs, grid.pitch, entity_height);
    }
    world_segs.into_iter().map(|(a, b)| vec![a, b]).collect()
}

/// Merge collinear consecutive portal segments sharing the same `(dir, target)` key (`0x011B1F70`).
fn merge_collinear_runs<K: Ord + Copy>(segs: Vec<PortalSeg<K>>) -> Vec<PortalRun<K>> {
    type SegEntry = (HalfPt, HalfPt, f64, LocalCell);
    type StartEntry = (HalfPt, f64, LocalCell);
    let mut by_key: BTreeMap<K, Vec<SegEntry>> = BTreeMap::new();
    for (k, u, v, y, cell) in segs {
        by_key.entry(k).or_default().push((u, v, y, cell));
    }

    let mut out = Vec::new();
    for (key, list) in by_key {
        let mut by_start: BTreeMap<HalfPt, Vec<StartEntry>> = BTreeMap::new();
        let mut has_prev: BTreeSet<HalfPt> = BTreeSet::new();
        for (u, v, y, cell) in list {
            by_start.entry(u).or_default().push((v, y, cell));
            has_prev.insert(v);
        }
        let mut starts: Vec<HalfPt> = by_start.keys().filter(|p| !has_prev.contains(p)).copied().collect();
        starts.extend(by_start.keys().copied());

        for start in starts {
            loop {
                let first = by_start
                    .get_mut(&start)
                    .and_then(|v| if v.is_empty() { None } else { Some(v.remove(0)) });
                let Some((mut end, y0, cell0)) = first else {
                    break;
                };
                let dx0 = (end.0 - start.0).signum();
                let dz0 = (end.1 - start.1).signum();
                let mut y1 = y0;
                loop {
                    let pos = by_start.get(&end).and_then(|v| {
                        v.iter()
                            .position(|&(nxt, _, _)| (nxt.0 - end.0).signum() == dx0 && (nxt.1 - end.1).signum() == dz0)
                    });
                    let Some(idx) = pos else {
                        break;
                    };
                    if let Some(v) = by_start.get_mut(&end) {
                        let (nxt, ny, _) = v.remove(idx);
                        end = nxt;
                        y1 = ny;
                    } else {
                        break;
                    }
                }
                out.push((key, start, end, y0, y1, cell0));
            }
        }
    }
    out
}

/// Build Stage 3's complete `SectorMaps` (`KynogonRuntimeMesh` + exact `0x011AD550` / `0x011B4BB0` midline cuts
/// + border portal seeds) natively from Stage 2's `Vec<KaimMap>`.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "native Stage 3 local map rebuild loop with exact post-simplification midline cut"
)]
#[must_use]
pub fn build_sector_mesh(
    sid: u32,
    sector_xy: (i64, i64),
    origin_grid: (i64, i64),
    origin_world: (f64, f64),
    window: (i64, i64),
    tiles_per_axis: i64,
    mut areas: Vec<KaimMap>,
    level: &Level,
    grid: &GridInfo,
    cfg: &KynapseConfig,
    rule: Rule,
) -> SectorMaps {
    let (gi0, gj0) = origin_grid;
    let y_off = 0.5 * cfg.entity_height;

    // Sort areas deterministically by `(tile, y_min)`.
    areas.sort_by(|a, b| a.tile.cmp(&b.tile).then_with(|| a.y_min.total_cmp(&b.y_min)));

    // Up to 6 passes of exact `0x011AD550` size test + `0x011B4BB0` midline cut (emitting on the final pass
    // regardless so a sector is never silently dropped).
    let max_passes = 6usize;
    for pass in 0..max_passes {
        let mut cell_owner: BTreeMap<(i64, i64, usize), usize> = BTreeMap::new();
        for (a_idx, a) in areas.iter().enumerate() {
            for &(x, z, k) in &a.cells {
                cell_owner.insert((x, z, k), a_idx);
            }
        }

        let mut oversized: Vec<usize> = Vec::new();
        let mut mesh_areas = Vec::with_capacity(areas.len());
        let mut borders = Vec::new();
        let mut border_seeds = Vec::new();
        let mut blocked: HashSet<(usize, usize)> = HashSet::new();
        let mut per_tile_layer: BTreeMap<(i64, i64), u32> = BTreeMap::new();

        for (a_idx, a) in areas.iter().enumerate() {
            // Single-layer-per-column map for this area: any shared cardinal side between two cells of the
            // same area is ALWAYS interior (guaranteeing closed boundaries); if `Rule::Slope` refuses the step,
            // it is recorded as an internal `D` detail line (`0x011B1F70`).
            let area_col_surf: BTreeMap<(i64, i64), usize> = a.cells.iter().map(|&(x, z, k)| ((x, z), k)).collect();

            // Compute a single canonical Y (max over incident cells) per half-grid corner vertex `HalfPt`
            // within this area so every outline, portal, and border-portal sharing a corner has identical
            // 3-D `(x, y, z)` coordinates without shaving peak heights.
            let mut corner_y_max: BTreeMap<HalfPt, f64> = BTreeMap::new();
            for &(x, z, k) in &a.cells {
                let y = level.y(k) + y_off;
                for (ox, oz) in [(-1, -1), (1, -1), (1, 1), (-1, 1)] {
                    corner_y_max
                        .entry((2 * x + ox, 2 * z + oz))
                        .and_modify(|cur| *cur = cur.max(y))
                        .or_insert(y);
                }
            }
            let corner_y = |pt: HalfPt, fallback: f64| -> f64 { corner_y_max.get(&pt).copied().unwrap_or(fallback) };

            let mut outline_segs: Vec<(HalfPt, HalfPt, f64, f64)> = Vec::new();
            let mut d_segs: Vec<(Vec3, Vec3)> = Vec::new();
            let mut f_cells: Vec<MeshCell> = Vec::new();
            let mut portal_segs: Vec<PortalSeg<usize>> = Vec::new();
            let mut border_segs: Vec<PortalSeg<(i64, i64)>> = Vec::new();

            for &(x, z, k) in &a.cells {
                let y = level.y(k) + y_off;
                let y_raw = level.y(k);
                let mut steep_dir: Option<(f64, f64, f64)> = None;
                for dir_idx in 0..4 {
                    let (u, v, (dx, dz)) = cell_side_half(x, z, dir_idx);
                    let nx = x + dx;
                    let nz = z + dz;
                    if let Some(&nk_same) = area_col_surf.get(&(nx, nz)) {
                        // Interior side: if `Rule::Slope` rejects the step, emit a `D` detail line (`0x011B1F70`).
                        // Vehicle navmeshes (`pitch >= 0.95`) use `detail_features = false, detail_blocks_edges = false`.
                        if grid.pitch < 0.95 {
                            let dy = level.y(nk_same) - y_raw;
                            if level.neighbour(k, gi0 + x, gj0 + z, dx, dz, None, Rule::Slope) != Some(nk_same)
                                && dy.abs() >= 0.15
                            {
                                d_segs.push((
                                    half_to_world(u, corner_y(u, y), grid, gi0, gj0),
                                    half_to_world(v, corner_y(v, y), grid, gi0, gj0),
                                ));
                                if dy.abs() >= 0.28 {
                                    blocked.insert((k, nk_same));
                                    blocked.insert((nk_same, k));
                                }
                            }
                            // Track steepest interior step for `F` detail cells (`0x011B14C0`): normal-pitch sectors only
                            // (matching DICE's `detail_in_detailed = false`), non-terrain real stair/step drops (0.25..0.65 m).
                            if grid.pitch > 0.4 && !level.terrain(k) && dy.abs() >= 0.25 && dy.abs() <= 0.65 {
                                let mag = dy.abs();
                                if steep_dir.is_none_or(|(_, _, best)| mag > best) {
                                    let sign = if dy < 0.0 { 1.0 } else { -1.0 };
                                    steep_dir = Some((dx as f64 * sign, dz as f64 * sign, mag));
                                }
                            }
                        }
                        continue;
                    }
                    let nk = level.neighbour(k, gi0 + x, gj0 + z, dx, dz, None, rule);
                    if let Some(nk_surf) = nk {
                        if nx < window.0 || nx >= window.1 || nz < window.0 || nz >= window.1 {
                            border_segs.push(((dx, dz), u, v, corner_y(u, y), (x, z, k)));
                        } else if let Some(&other) = cell_owner.get(&(nx, nz, nk_surf)) {
                            if other == a_idx {
                                outline_segs.push((u, v, corner_y(u, y), corner_y(v, y)));
                            } else {
                                portal_segs.push((other, u, v, corner_y(u, y), (x, z, k)));
                            }
                        } else {
                            outline_segs.push((u, v, corner_y(u, y), corner_y(v, y)));
                        }
                    } else {
                        outline_segs.push((u, v, corner_y(u, y), corner_y(v, y)));
                    }
                }
                if let Some((sdx, sdz, _)) = steep_dir {
                    let c0 = half_to_world(
                        (2 * x - 1, 2 * z - 1),
                        corner_y((2 * x - 1, 2 * z - 1), y),
                        grid,
                        gi0,
                        gj0,
                    );
                    let c1 = half_to_world(
                        (2 * x + 1, 2 * z - 1),
                        corner_y((2 * x + 1, 2 * z - 1), y),
                        grid,
                        gi0,
                        gj0,
                    );
                    let c2 = half_to_world(
                        (2 * x + 1, 2 * z + 1),
                        corner_y((2 * x + 1, 2 * z + 1), y),
                        grid,
                        gi0,
                        gj0,
                    );
                    let c3 = half_to_world(
                        (2 * x - 1, 2 * z + 1),
                        corner_y((2 * x - 1, 2 * z + 1), y),
                        grid,
                        gi0,
                        gj0,
                    );
                    f_cells.push(MeshCell {
                        direction: [sdx as f32, 0.0, sdz as f32],
                        points: vec![c0, c1, c2, c3, c0],
                    });
                }
            }

            let merged_portals = merge_collinear_runs(portal_segs);
            let raw_portals: Vec<(Vec3, Vec3, usize)> = merged_portals
                .into_iter()
                .map(|(target, u, v, y0, _, _)| {
                    (
                        half_to_world(u, y0, grid, gi0, gj0),
                        half_to_world(v, corner_y(v, y0), grid, gi0, gj0),
                        target,
                    )
                })
                .collect();
            let simp_portals = if cfg.over_simplify {
                simplify::simplify_portals(&raw_portals, grid.pitch, cfg.entity_height)
            } else {
                raw_portals
            };
            let portals: Vec<Portal> = simp_portals
                .into_iter()
                .map(|(p0, p1, target)| Portal { p0, p1, target })
                .collect();

            let side_cells = (cfg.sector_size / grid.pitch).round() as i64;
            let merged_borders = merge_collinear_runs(border_segs);
            let mut border_portals = Vec::with_capacity(merged_borders.len());
            for (b_idx, ((dx, dz), u, v, y0, _, cell)) in merged_borders.into_iter().enumerate() {
                let p0 = half_to_world(u, y0, grid, gi0, gj0);
                let p1 = half_to_world(v, corner_y(v, y0), grid, gi0, gj0);
                border_portals.push(BorderPortal {
                    p0,
                    p1,
                    direction: [dx as f32, 0.0, dz as f32],
                    runtime: (0, 0),
                });
                let mid = [
                    f64::midpoint(f64::from(p0[0]), f64::from(p1[0])),
                    f64::midpoint(f64::from(p0[1]), f64::from(p1[1])),
                    f64::midpoint(f64::from(p0[2]), f64::from(p1[2])),
                ];
                border_seeds.push(BorderSeed {
                    pos: mid,
                    cell,
                    dir: (dx, dz),
                });
                let (line, t0, t1) = if dx != 0 {
                    (u.0 as f64 * 0.5, u.1.min(v.1) / 2, u.1.max(v.1) / 2)
                } else {
                    (u.1 as f64 * 0.5, u.0.min(v.0) / 2, u.0.max(v.0) / 2)
                };
                // `KYN-LINK-1`: border portal pieces lying past `[0, side]` link to the diagonal neighbour sector.
                let tmid = (t0 + t1).div_euclid(2);
                let along = if tmid < 0 { -1 } else { i64::from(tmid >= side_cells) };
                borders.push(Border {
                    area: a_idx,
                    index: b_idx,
                    di: dx,
                    dj: dz,
                    along,
                    line,
                    t0,
                    t1,
                });
            }

            let d_lines = if d_segs.is_empty() {
                Vec::new()
            } else {
                let chains = simplify::chain_segments(&d_segs);
                if cfg.over_simplify {
                    simplify::simplify_d_lines(&chains, grid.pitch, cfg.entity_height)
                } else {
                    chains
                }
            };
            // Kynapse `0x011AE660` 45-degree diagonal corner bridges: when two cells `(x, z)` and `(x+dx, z+dz)`
            // of the same area touch diagonally across empty side cells `(x+dx, z)` and `(x, z+dz)` with all 4
            // cardinal exits blocked, replace each pinched 90-degree pair `A -> M -> B` with the 45-degree bridge
            // `A -> B` (preserving exact closed boundary topology).
            let dir_of = |dx: i64, dz: i64| -> usize {
                match (dx, dz) {
                    (1, 0) => 0,
                    (-1, 0) => 1,
                    (0, 1) => 2,
                    _ => 3,
                }
            };
            let mut empty_bridge_count: BTreeMap<(i64, i64), usize> = BTreeMap::new();
            let mut diag_bridges: Vec<(i64, i64, i64, i64)> = Vec::new();
            for &(x, z, k) in &a.cells {
                for (dx, dz) in [(1, 1), (1, -1)] {
                    let Some(&kd) = area_col_surf.get(&(x + dx, z + dz)) else {
                        continue;
                    };
                    if area_col_surf.contains_key(&(x + dx, z)) || area_col_surf.contains_key(&(x, z + dz)) {
                        continue;
                    }
                    let all_blocked = [
                        (k, x, z, dx, 0),
                        (k, x, z, 0, dz),
                        (kd, x + dx, z + dz, -dx, 0),
                        (kd, x + dx, z + dz, 0, -dz),
                    ]
                    .into_iter()
                    .all(|(kk, cx, cz, ddx, ddz)| {
                        level.neighbour(kk, gi0 + cx, gj0 + cz, ddx, ddz, None, rule).is_none()
                    });
                    if all_blocked {
                        diag_bridges.push((x, z, dx, dz));
                        *empty_bridge_count.entry((x + dx, z)).or_insert(0) += 1;
                        *empty_bridge_count.entry((x, z + dz)).or_insert(0) += 1;
                    }
                }
            }
            if !diag_bridges.is_empty() {
                let mut drop_segs: BTreeSet<(HalfPt, HalfPt)> = BTreeSet::new();
                let mut add_segs: Vec<(HalfPt, HalfPt, f64, f64)> = Vec::new();
                for (x, z, dx, dz) in diag_bridges {
                    for (empty, (u1, v1), (u2, v2)) in [
                        (
                            (x + dx, z),
                            {
                                let (u, v, _) = cell_side_half(x, z, dir_of(dx, 0));
                                (u, v)
                            },
                            {
                                let (u, v, _) = cell_side_half(x + dx, z + dz, dir_of(0, -dz));
                                (u, v)
                            },
                        ),
                        (
                            (x, z + dz),
                            {
                                let (u, v, _) = cell_side_half(x, z, dir_of(0, dz));
                                (u, v)
                            },
                            {
                                let (u, v, _) = cell_side_half(x + dx, z + dz, dir_of(-dx, 0));
                                (u, v)
                            },
                        ),
                    ] {
                        if empty_bridge_count.get(&empty).copied().unwrap_or(0) != 1 {
                            continue;
                        }
                        if v1 == u2 {
                            drop_segs.insert((u1, v1));
                            drop_segs.insert((u2, v2));
                            add_segs.push((u1, v2, corner_y(u1, a.y_min + y_off), corner_y(v2, a.y_min + y_off)));
                        } else if v2 == u1 {
                            drop_segs.insert((u1, v1));
                            drop_segs.insert((u2, v2));
                            add_segs.push((u2, v1, corner_y(u2, a.y_min + y_off), corner_y(v1, a.y_min + y_off)));
                        }
                    }
                }
                if !drop_segs.is_empty() {
                    outline_segs.retain(|&(u, v, _, _)| !drop_segs.contains(&(u, v)));
                    outline_segs.extend(add_segs);
                }
            }

            let outline =
                chain_and_simplify_outlines(outline_segs, grid, gi0, gj0, cfg.entity_height, cfg.over_simplify);
            let layer = per_tile_layer.entry(a.tile).or_insert(0);
            let layer_id = *layer;
            *layer += 1;

            let mesh_area = MeshArea {
                ids: [
                    sid,
                    u32::try_from(a.tile.0.max(0)).unwrap_or(0),
                    u32::try_from(a.tile.1.max(0)).unwrap_or(0),
                    layer_id,
                ],
                values: [
                    cfg.edge_radius as f32,
                    grid.pitch as f32,
                    (a.y_max + 0.8 * cfg.entity_height) as f32,
                    a.y_min as f32,
                ],
                portals,
                border_portals,
                d_lines,
                outline,
                cells: f_cells,
                end_row: [0.0, 0.0, 0.0],
                null_offsets: Vec::new(),
            };

            if exact_area_bytes(&mesh_area) >= cfg.max_local_map_binary_size && a.cells.len() > 1 {
                oversized.push(a_idx);
            }
            mesh_areas.push(mesh_area);
        }

        if oversized.is_empty() || pass + 1 == max_passes {
            let tcount = usize::try_from(tiles_per_axis.max(1)).unwrap_or(1);
            let mut tile_items: Vec<Vec<TileItem>> = vec![Vec::new(); tcount * tcount];
            for (a_idx, a) in areas.iter().enumerate() {
                let tx = usize::try_from(a.tile.0.max(0)).unwrap_or(0).min(tcount - 1);
                let tz = usize::try_from(a.tile.1.max(0)).unwrap_or(0).min(tcount - 1);
                if let Some(bucket) = tile_items.get_mut(tx * tcount + tz) {
                    bucket.push(TileItem {
                        area: a_idx,
                        a: a.y_min as f32,
                        b: (a.y_max + 0.8 * cfg.entity_height) as f32,
                    });
                }
            }
            let mesh_resolution = if grid.pitch >= 0.95 {
                0.02f32
            } else if grid.pitch <= 0.3 {
                0.05f32
            } else {
                0.025f32
            };
            let mesh = Mesh {
                version: 6,
                flags: 0,
                loaded: 0,
                sector_id: sid,
                resolution: mesh_resolution,
                pitch: grid.pitch as f32,
                rect: [
                    origin_world.0 as f32,
                    (origin_world.0 + cfg.sector_size) as f32,
                    origin_world.1 as f32,
                    (origin_world.1 + cfg.sector_size) as f32,
                ],
                tiles_x: u32::try_from(tcount).unwrap_or(1),
                tiles_z: u32::try_from(tcount).unwrap_or(1),
                radius: cfg.edge_radius as f32,
                tiles: tile_items,
                areas: mesh_areas,
                links: Vec::new(),
                end_slot: vec![0, 0, 0, 0],
                links_null_offset: None,
            };
            return SectorMaps {
                sid,
                sector_xy,
                origin_grid,
                origin_world,
                pitch: grid.pitch,
                areas,
                mesh,
                borders,
                border_seeds,
                blocked,
            };
        }

        // Split oversized areas via `0x011B4BB0` (`level.split_box`) and re-trace.
        let oversized_set: BTreeSet<usize> = oversized.into_iter().collect();
        let mut next_areas = Vec::with_capacity(areas.len() + oversized_set.len() * 3);
        for (a_idx, a) in areas.into_iter().enumerate() {
            if oversized_set.contains(&a_idx) {
                let pieces = level.split_box(&a.cells, gi0, gj0, rule);
                if pieces.len() > 1 {
                    for cells in pieces {
                        let (mut y_min, mut y_max) = (f64::INFINITY, f64::NEG_INFINITY);
                        for &(_, _, k) in &cells {
                            let y = level.y(k);
                            y_min = y_min.min(y);
                            y_max = y_max.max(y);
                        }
                        next_areas.push(KaimMap {
                            tile: a.tile,
                            cells,
                            y_min,
                            y_max,
                        });
                    }
                    continue;
                }
            }
            next_areas.push(a);
        }
        next_areas.sort_by(|a, b| a.tile.cmp(&b.tile).then_with(|| a.y_min.total_cmp(&b.y_min)));
        areas = next_areas;
    }

    // Fallback (unreachable unless an area still exceeds limit after 3 recursive 4-way splits).
    let tcount = usize::try_from(tiles_per_axis.max(1)).unwrap_or(1);
    SectorMaps {
        sid,
        sector_xy,
        origin_grid,
        origin_world,
        pitch: grid.pitch,
        areas: Vec::new(),
        mesh: Mesh {
            version: 6,
            flags: 0,
            loaded: 0,
            sector_id: sid,
            resolution: grid.pitch as f32,
            pitch: grid.pitch as f32,
            rect: [
                origin_world.0 as f32,
                (origin_world.0 + cfg.sector_size) as f32,
                origin_world.1 as f32,
                (origin_world.1 + cfg.sector_size) as f32,
            ],
            tiles_x: u32::try_from(tcount).unwrap_or(1),
            tiles_z: u32::try_from(tcount).unwrap_or(1),
            radius: cfg.edge_radius as f32,
            tiles: vec![Vec::new(); tcount * tcount],
            areas: Vec::new(),
            links: Vec::new(),
            end_slot: vec![0, 0, 0, 0],
            links_null_offset: None,
        },
        borders: Vec::new(),
        border_seeds: Vec::new(),
        blocked: HashSet::new(),
    }
}
