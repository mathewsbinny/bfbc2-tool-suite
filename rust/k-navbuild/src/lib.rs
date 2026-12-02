//! `k-navbuild`: end-to-end Rust reconstruction of Kynapse's `CMapBuilder` (`0x011460F0`) and `Linker`
//! (`0x010D6xxx`) pipeline for BFBC2 `.hpd` path data.
//!
//! Runs all four Kynapse stages natively without delegating to `bc2-navbuild::build::build_graphs`:
//! 1. [`udg`]: Uniform Discrete Grid walkability flood + `0x0114FE50` corner/diagonal mask cleanup + speck pruning.
//! 2. [`areas`]: Tile area partitioning (`0x011B4050` / `0x011B2970` / `0x011B2870`) + merge pass (`0x011B31C0`).
//! 3. [`maps`]: Local map rebuild loop (`0x011B2160`: `0x011AE660` segment tracing, `0x011B1F70` portal merging,
//!    `0x011ACE20` outline simplification, `0x011AD550` exact post-simplification record byte size, and
//!    `0x011B4BB0` 4-way midline cut).
//! 4. [`rgg`]: Route Graph Generation (`0x0115D980`) + walkable `Linker` cross-sector stitching (`0x010D6xxx`).

#![forbid(unsafe_code)]
#![allow(
    clippy::cast_precision_loss,
    reason = "grid coordinates and sector indices are well within f64/f32 exact integer ranges"
)]

pub mod areas;
pub mod config;
pub mod maps;
pub mod rgg;
pub mod udg;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use bc2_formats::kymesh;
use bc2_navbuild::build::{self, Inputs, Report};
use bc2_navbuild::graphfile::{self, FileSettings, Layout, SectorGraph, Shadow};
use bc2_navbuild::navfeat;
use bc2_navbuild::stage::{BuildSettings, GridInfo, Log, StageGraph, Switches, sector_id};
use bc2_navbuild::walk::{self, StageInputs, WalkInputs, WalkSettings};
use bc2_navbuild::{Level, NavError, Rule};
use rayon::prelude::*;

pub use crate::areas::KaimMap;
pub use crate::config::KynapseConfig;
pub use crate::maps::SectorMaps;
pub use crate::udg::{UdgSector, UdgTile, UdgVertex};

/// Run Stages 1–3 (`udg::build_udg` -> `areas::partition_sector` -> `maps::enforce_midline_cuts`) on a single
/// sector of `level`.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "matches sector grid window + tiling + config parameters"
)]
pub fn build_sector_maps(
    level: &Level,
    gi0: i64,
    gj0: i64,
    window: (i64, i64),
    start: (i64, i64),
    tile: i64,
    tiles: i64,
    cfg: &KynapseConfig,
    rule: Rule,
) -> (UdgSector, Vec<KaimMap>) {
    let udg = udg::build_udg(level, gi0, gj0, window, start, tile, tiles, rule);
    let raw_maps = areas::partition_sector(&udg, level, cfg, rule);
    let cut_maps = maps::enforce_midline_cuts(raw_maps, level, gi0, gj0, cfg, rule);
    (udg, cut_maps)
}

/// Discover all `(sx, sy)` 100 m sectors containing at least one kept walkable surface.
fn active_sectors(level: &Level, grid: &GridInfo, xoff: i64, zoff: i64, sector_size: f64) -> Vec<(i64, i64)> {
    let mut set: BTreeSet<(i64, i64)> = BTreeSet::new();
    for gj in 0..grid.nz {
        let wz = grid.min_z + gj as f64 * grid.pitch;
        let sy = (wz / sector_size).floor() as i64 - zoff;
        for gi in 0..grid.nx {
            if level.surfaces(gi as i64, gj as i64).next().is_some() {
                let wx = grid.min_x + gi as f64 * grid.pitch;
                let sx = (wx / sector_size).floor() as i64 - xoff;
                set.insert((sx, sy));
            }
        }
    }
    set.into_iter().collect()
}

/// Run Stages 1–4 natively on a walked `Level` for the given `sectors`, returning `SectorMaps` and `SectorRgg`s.
#[expect(
    clippy::too_many_arguments,
    reason = "native multi-sector Kynapse CMapBuilder stage runner"
)]
fn run_resolution_pass(
    level: &Level,
    grid: &GridInfo,
    sectors: &[(i64, i64)],
    min_sector: (i64, i64),
    xoff: i64,
    zoff: i64,
    cfg: &KynapseConfig,
    anchors: &[[f64; 3]],
    order_pts: &[[f64; 3]],
    base_node_id: u32,
) -> (Vec<SectorMaps>, Vec<rgg::SectorRgg>) {
    let side = (cfg.sector_size / grid.pitch).round_ties_even() as i64;
    let detailed = grid.pitch <= 0.3;
    let tiles_per_axis = if detailed { 6 } else { 3 };
    let tile_cells = if grid.pitch >= 0.95 {
        50
    } else {
        ((if detailed { 20.0 } else { 40.0 }) / grid.pitch).round_ties_even() as i64
    };
    // Match Kynapse/DICE sector overlap window `(-1, side + 2)` (`-1..127` at 0.8 m, `-1..502` at 0.2 m, `-1..102` at 1.0 m).
    let window = (-1, side + 2);

    // Stages 1 -> 2 -> 3 in parallel across sectors (with Kynapse's non-edge tile origin shift `(-1, -1)`).
    let smaps: Vec<SectorMaps> = sectors
        .par_iter()
        .map(|&(sx, sy)| {
            let sid = sector_id(sx, sy);
            let ox = (sx + xoff) as f64 * cfg.sector_size;
            let oz = (sy + zoff) as f64 * cfg.sector_size;
            let gi0 = ((ox - grid.min_x) / grid.pitch).round_ties_even() as i64;
            let gj0 = ((oz - grid.min_z) / grid.pitch).round_ties_even() as i64;
            let start = (
                if sx == min_sector.0 { 0 } else { -1 },
                if sy == min_sector.1 { 0 } else { -1 },
            );
            let udg = udg::build_udg(
                level,
                gi0,
                gj0,
                window,
                start,
                tile_cells,
                tiles_per_axis,
                Rule::Terrain,
            );
            let raw_areas = areas::partition_sector(&udg, level, cfg, Rule::Terrain);
            maps::build_sector_mesh(
                sid,
                (sx, sy),
                (gi0, gj0),
                (ox, oz),
                window,
                tiles_per_axis,
                raw_areas,
                level,
                grid,
                cfg,
                Rule::Terrain,
            )
        })
        .collect();

    // Stage 4: native RGG per sector (deterministic unique node IDs per sector block).
    let rggs: Vec<rgg::SectorRgg> = smaps
        .par_iter()
        .enumerate()
        .map(|(idx, sm)| {
            let mut next_id = base_node_id.wrapping_add((idx as u32).saturating_mul(200_000)).max(1);
            rgg::build_sector_graph(sm, level, grid, cfg, anchors, order_pts, &mut next_id)
        })
        .collect();

    (smaps, rggs)
}

/// Wire cross-sector `kymesh::NeighbourLink`s across ALL merged sectors (normal 0.8 m AND detailed 0.2 m,
/// resolving border portals in world coordinates so mixed-resolution and diagonal `KYN-LINK-1` seams connect).
fn wire_merged_mesh_links(smaps: &mut [SectorMaps]) {
    let mut by_xy: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    for (idx, sm) in smaps.iter().enumerate() {
        by_xy.insert(sm.sector_xy, idx);
    }

    let links_per_sec: Vec<Vec<kymesh::NeighbourLink>> = smaps
        .iter()
        .map(|sm| {
            let portals: Vec<usize> = sm.mesh.areas.iter().map(|a| a.portals.len()).collect();
            graphfile::sector_links(sm.sector_xy.0, sm.sector_xy.1, &sm.borders, &portals, |other_xy, b| {
                let &oidx = by_xy.get(&other_xy)?;
                let other = smaps.get(oidx)?;
                let (li, lj) = b.inner_cell();
                // Convert target cell across the border to world coordinates, then into `other`'s pitch grid.
                let wx = sm.origin_world.0 + (li + b.di) as f64 * sm.pitch;
                let wz = sm.origin_world.1 + (lj + b.dj) as f64 * sm.pitch;
                let oli = ((wx - other.origin_world.0) / other.pitch).round() as i64;
                let olj = ((wz - other.origin_world.1) / other.pitch).round() as i64;
                for (a_idx, a) in other.areas.iter().enumerate() {
                    if a.cells
                        .iter()
                        .any(|&(cx, cz, _)| (cx - oli).abs() <= 1 && (cz - olj).abs() <= 1)
                    {
                        let ma = other.mesh.areas.get(a_idx)?;
                        return Some([ma.ids[1], ma.ids[2], ma.ids[3]]);
                    }
                }
                None
            })
        })
        .collect();

    for (sm, links) in smaps.iter_mut().zip(links_per_sec) {
        sm.mesh.links = links;
    }
}

/// Collect kept 0.8 m terrain seeds inside each detailed sector plus any non-terrain kept surfaces within
/// `1.6 m` of a detailed sector's edges (bridges/buildings entering from normal sectors) so the 0.2 m flood
/// reaches every walkable courtyard and building entrance.
fn detailed_terrain_seeds(
    level: &Level,
    grid: &GridInfo,
    det_xy: &BTreeSet<(i64, i64)>,
    xoff: i64,
    zoff: i64,
    sector_size: f64,
) -> Vec<(f64, f64, f64)> {
    let mut pts = Vec::new();
    for gj in 0..grid.nz {
        let wz = grid.min_z + gj as f64 * grid.pitch;
        let sy = (wz / sector_size).floor() as i64 - zoff;
        for gi in 0..grid.nx {
            let wx = grid.min_x + gi as f64 * grid.pitch;
            let sx = (wx / sector_size).floor() as i64 - xoff;
            if !det_xy.contains(&(sx, sy)) {
                continue;
            }
            let ox = (sx + xoff) as f64 * sector_size;
            let oz = (sy + zoff) as f64 * sector_size;
            let on_perim = (wx - ox).min(ox + sector_size - wx) <= 1.6 || (wz - oz).min(oz + sector_size - wz) <= 1.6;
            for k in level.surfaces(gi as i64, gj as i64) {
                if level.terrain(k) || on_perim {
                    pts.push((wx, level.y(k), wz));
                }
            }
        }
    }
    pts
}

/// Walked level, grid metadata, exact `(foot_surface, top_surface)` ladder pairs, and optional `navfeat` survey.
type WalkedGrid = (Level, GridInfo, Vec<(usize, usize)>, Option<navfeat::StageSurvey>);
/// Sector inclusion/exclusion scope `(only, skip)` for `navfeat::survey`.
type SurveyScope<'a> = (Option<&'a BTreeSet<(i64, i64)>>, Option<&'a BTreeSet<(i64, i64)>>);

/// Walk a sample file into [`WalkedGrid`] using `bc2_navbuild::walk::stage`.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "forwards walk stage inputs and optional navfeat survey"
)]
fn walk_samples(
    inp: &Inputs,
    samples: &Path,
    high: Option<&Path>,
    extra_seed_pts: &[(f64, f64, f64)],
    pitch: f64,
    ws: &WalkSettings,
    feat: navfeat::Features,
    scope: SurveyScope<'_>,
) -> Result<WalkedGrid, NavError> {
    let si = StageInputs {
        samples: samples.to_path_buf(),
        high: high.map(Path::to_path_buf),
        narrow: inp.narrow.clone(),
        pitch,
        coarse_pitch: 0.8,
        edits: inp.edits.as_ref().map(|e| e.regions.clone()),
        water: match (&inp.water, inp.max_water_depth) {
            (Some(w), Some(l)) => Some((w.clone(), l)),
            _ => None,
        },
        bounds: inp.bounds,
        terrain_fill: None,
    };
    let mut seeds = inp.seeds.clone();
    let mut unseeds = Vec::new();
    let soldiers = inp.seeds.clone();
    if let Some(e) = &inp.edits {
        seeds.extend(e.seeds.iter().copied());
        unseeds.clone_from(&e.unseeds);
    }
    let orders = inp.order_points.clone().unwrap_or_default();
    let area_orders = inp.area_orders.clone().unwrap_or_default();
    let mut anchors = seeds.clone();
    anchors.extend_from_slice(&orders);
    let mut extra_seeds = seeds;
    extra_seeds.extend_from_slice(&area_orders);
    extra_seeds.extend_from_slice(extra_seed_pts);
    let wi = WalkInputs {
        forbid: inp.forbid.clone(),
        dynamic: inp.dynamic.clone(),
        stair_tris: inp.stairs.clone(),
        exclude: inp.exclude.clone(),
        exclude_foot: inp.exclude_foot.clone(),
        high: None,
        narrow: None,
        step: inp.step,
        terrain_seeds_only: false,
        stairs: true,
        raised_bars: false,
        forbid_tol: 0.08,
        extra_seeds,
        force_walkable: None,
        force_unwalkable: None,
        unseeds,
        soldier_points: soldiers,
        ladders: inp.ladders.clone().unwrap_or_default(),
        anchors,
        objective_points: inp.area_orders.clone().unwrap_or_default(),
        ladder_all_ground: feat.ladder_all_ground && feat.ladder_side(),
        capture: feat.surveys(),
    };
    let (s, _, walked) = walk::stage(&si, wi, ws)?;
    let terrain: Vec<bool> = match &s.hit {
        Some(h) => h.iter().map(|w| w[0] == ws.terrain_vtable).collect(),
        None => vec![true; s.len()],
    };
    let grid = GridInfo {
        nx: s.nx,
        nz: s.nz,
        min_x: s.min_x,
        min_z: s.min_z,
        pitch: s.pitch,
    };
    let ends: Vec<(usize, usize, usize)> = if walked.ladder_options.is_empty() {
        walked
            .ladder_pairs
            .iter()
            .enumerate()
            .filter_map(|(li, &(f, t))| Some((li, f?, t?)))
            .filter(|&(_, f, t)| f != t)
            .collect()
    } else {
        walked
            .ladder_options
            .iter()
            .enumerate()
            .flat_map(|(li, (feet, tops))| {
                feet.iter()
                    .flat_map(move |&f| tops.iter().map(move |&t| (li, f, t)))
                    .filter(|&(_, f, t)| f != t)
            })
            .collect()
    };
    let ladder_pairs: Vec<(usize, usize)> = if feat.ladder_edges() {
        ends.iter().map(|&(_, f, t)| (f, t)).collect()
    } else {
        Vec::new()
    };
    let reasons = walked.reasons.clone();
    let before_roof = walked.before_roof.clone();
    let ok = walked.level.keep().to_vec();
    let link_step = if pitch <= 0.3 { 0.3 } else { 0.6 };
    let level = walked.level.with_keep_terrain(walked.keep, terrain, pitch, link_step)?;
    let survey = if feat.surveys()
        && let (Some(reasons), Some(before_roof)) = (reasons, before_roof)
    {
        Some(navfeat::survey(&navfeat::SurveyIn {
            level: &level,
            ok: &ok,
            reasons: &reasons,
            before_roof: &before_roof,
            grid,
            ladders: inp.ladders.as_deref().unwrap_or(&[]),
            ladder_ends: &ends,
            objects: inp.objects.as_deref().unwrap_or(&[]),
            only: scope.0,
            skip: scope.1,
            off: (inp.xoff, inp.zoff),
            detailed: pitch <= 0.3,
        }))
    } else {
        None
    };
    Ok((level, grid, ladder_pairs, survey))
}

/// Build a complete vehicle `pathdata.hpd` byte buffer natively from a ready 1 m vehicle walkability grid
/// (`bc2_navbuild::vehicle::vehicle_grid` + `flood_per_sector`) using Kynapse Stages 1–4 and walkable `Linker`.
///
/// # Errors
/// Returns [`NavError`] if grid construction or `.hpd` serialization fails.
pub fn build_vehicle_hpd(
    s1: &walk::Samples,
    keep: Vec<bool>,
    xoff: i64,
    zoff: i64,
    cfg: &KynapseConfig,
    clock: (u32, u32),
    log: &mut dyn Log,
) -> Result<(Vec<u8>, Report), NavError> {
    let (data, report, _graphs) = build_1m_domain_hpd(s1, keep, xoff, zoff, cfg, clock, "vehicle", log)?;
    Ok((data, report))
}

/// Build a complete naval/water `pathdata.hpd` byte buffer natively from a ready 1 m naval walkability grid
/// (`bc2_navbuild::naval::build_naval_grid`), returning the `.hpd` bytes, build [`Report`], and final
/// [`SectorGraph`] list (for snapping amphibious beach-landing traversal links).
///
/// # Errors
/// Returns [`NavError`] if grid construction or `.hpd` serialization fails.
pub fn build_naval_hpd(
    s1: &walk::Samples,
    keep: Vec<bool>,
    xoff: i64,
    zoff: i64,
    cfg: &KynapseConfig,
    clock: (u32, u32),
    log: &mut dyn Log,
) -> Result<(Vec<u8>, Report, Vec<SectorGraph>), NavError> {
    build_1m_domain_hpd(s1, keep, xoff, zoff, cfg, clock, "naval", log)
}

/// Build a complete 1 m domain (land vehicle or naval) `.hpd` natively via Kynapse Stages 1–4 + walkable `Linker`.
///
/// # Errors
/// Returns [`NavError`] if grid construction or `.hpd` serialization fails.
#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "self-contained native Kynapse 1m domain CMapBuilder + Linker + .hpd serializer"
)]
pub fn build_1m_domain_hpd(
    s1: &walk::Samples,
    keep: Vec<bool>,
    xoff: i64,
    zoff: i64,
    cfg: &KynapseConfig,
    clock: (u32, u32),
    domain: &str,
    log: &mut dyn Log,
) -> Result<(Vec<u8>, Report, Vec<SectorGraph>), NavError> {
    if log.cancelled() {
        return Err(NavError::Cancelled);
    }
    let vcfg = bc2_navbuild::vehicle::vehicle_settings(Some(true));
    let (gx, gz) = bc2_navbuild::vehicle::gradients_f32(s1);
    let terrain: Vec<bool> = match &s1.hit {
        Some(h) if !h.is_empty() => h.iter().map(|w| w[0] == 0x0145_4D14).collect(),
        _ => vec![true; s1.y.len()],
    };
    let grid = GridInfo {
        nx: s1.nx,
        nz: s1.nz,
        min_x: s1.min_x,
        min_z: s1.min_z,
        pitch: s1.pitch,
    };
    let ground = build::grid_ground(
        grid,
        s1.start.to_vec(),
        s1.y.to_vec(),
        keep,
        bc2_navbuild::Floats::F32(gx),
        bc2_navbuild::Floats::F32(gz),
        vec![false; s1.y.len()],
        terrain,
        cfg.step_max,
        &vcfg,
    )?;
    let level = &ground.level;
    let secs = active_sectors(level, &grid, xoff, zoff, cfg.sector_size);
    let min_sector = (
        secs.iter().map(|&(sx, _)| sx).min().unwrap_or(0),
        secs.iter().map(|&(_, sy)| sy).min().unwrap_or(0),
    );
    log.line(&format!(
        "k-navbuild {domain} (native 0x011460F0): {} sector(s), pitch={}, radius={}, DistEdgeMax={}",
        secs.len(),
        grid.pitch,
        cfg.edge_radius,
        cfg.dist_edge_max
    ));
    let (smaps, rggs) = run_resolution_pass(level, &grid, &secs, min_sector, xoff, zoff, cfg, &[], &[], 1);

    let mut order: Vec<usize> = (0..smaps.len()).collect();
    order.sort_by_key(|&i| smaps.get(i).map_or(0, |s| s.sid));
    let mut smaps: Vec<SectorMaps> = order.iter().filter_map(|&i| smaps.get(i).cloned()).collect();
    let mut graphs: Vec<SectorGraph> = order.iter().filter_map(|&i| rggs.get(i).map(|r| r.graph.clone())).collect();

    wire_merged_mesh_links(&mut smaps);

    if cfg.linker_stitch {
        let is_detailed = vec![false; graphs.len()];
        let stitched = rgg::linker_stitch_overlap_filtered(
            &mut graphs,
            &is_detailed,
            Some(false),
            level,
            &grid,
            cfg,
            cfg.dist_edge_max,
            25.0,
        );
        log.line(&format!(
            "k-navbuild {domain} linker: {stitched} walkable cross-sector edges stitched"
        ));
    }

    // Clamp unowned shared border nodes into their first containing sector; strip single-sector bit-31 IDs.
    let square_of = |p: [f64; 3]| -> (i64, i64) {
        (
            (p[0] / cfg.sector_size).floor() as i64,
            (p[2] / cfg.sector_size).floor() as i64,
        )
    };
    let mut id_counts: BTreeMap<u32, usize> = BTreeMap::new();
    let mut first_origin: BTreeMap<u32, (f64, f64)> = BTreeMap::new();
    let mut has_owner: HashSet<u32> = HashSet::new();
    let mut used_ids: HashSet<u32> = HashSet::new();
    for g in &graphs {
        let sec_sq = g
            .origin
            .map(|(ox, oz)| square_of([ox + 0.5 * cfg.sector_size, 0.0, oz + 0.5 * cfg.sector_size]));
        for n in &g.nodes {
            used_ids.insert(n.id & 0x7FFF_FFFF);
            if n.id & 0x8000_0000 != 0 {
                *id_counts.entry(n.id).or_insert(0) += 1;
                if let Some(orig) = g.origin {
                    first_origin.entry(n.id).or_insert(orig);
                }
                if sec_sq == Some(square_of(n.pos)) {
                    has_owner.insert(n.id);
                }
            }
        }
    }
    let mut next_free: u32 = 1_500_000_000;
    for g in &mut graphs {
        for n in &mut g.nodes {
            if n.id & 0x8000_0000 == 0 {
                continue;
            }
            if id_counts.get(&n.id).copied().unwrap_or(0) <= 1 {
                let mut new_id = n.id & 0x7FFF_FFFF;
                if new_id == 0 || used_ids.contains(&new_id) {
                    while used_ids.contains(&next_free) {
                        next_free = next_free.wrapping_add(1).max(1);
                    }
                    new_id = next_free;
                    next_free = next_free.wrapping_add(1).max(1);
                }
                used_ids.insert(new_id);
                n.id = new_id;
            } else if !has_owner.contains(&n.id)
                && let Some(&(ox, oz)) = first_origin.get(&n.id)
            {
                n.pos[0] = n.pos[0].clamp(ox + 1e-3, ox + cfg.sector_size - 1e-3);
                n.pos[2] = n.pos[2].clamp(oz + 1e-3, oz + cfg.sector_size - 1e-3);
            }
        }
    }

    let meshes: Vec<Vec<u8>> = smaps
        .par_iter()
        .map(|s| kymesh::write(&s.mesh).map_err(|e| NavError::Shape(format!("sector {:04x} mesh: {e:?}", s.sid))))
        .collect::<Result<Vec<_>, _>>()?;

    let sw = Switches::default();
    let fs = FileSettings {
        shadow: None,
        orders: None,
        layout: Layout {
            sort_by_id: true,
            border_owner: true,
            dist_edge_max: cfg.dist_edge_max,
            owner_edges: true,
            node_bounds: true,
            round_edge_costs: false,
        },
        header: sw.header,
        date: clock.0,
        clock: clock.1,
    };
    let w = graphfile::write_file(&graphs, &meshes, &fs).map_err(|e| NavError::Shape(e.to_string()))?;
    let report = Report {
        sectors: graphs.len(),
        nodes: w.nodes,
        edges: w.edges,
        bytes: w.data.len(),
        ..Report::default()
    };
    Ok((w.data, report, graphs))
}

/// Register `k-navbuild` as the default infantry navmesh builder for `bc2_navbuild::inputs::run_build`
/// (`bfbc2 navkit build|apply|all`, `stockmp`, and `bfbc2-editor`). Set `BFBC2_LEGACY_NAVBUILD=1` to
/// fall back to the legacy `bc2_navbuild::build::build` pipeline.
pub fn install_as_default() {
    bc2_navbuild::inputs::set_default_builder(|inp, out, run, log| {
        build_level_with_features(inp, out, &KynapseConfig::infantry(false), run.clock, run.features, log)
    });
}

/// End-to-end native Kynapse `CMapBuilder` (`0x011460F0`) + walkable `Linker` (`0x010D6xxx`) build from `Inputs`,
/// writing a complete `.hpd` file to `out` (with default `navfeat::Features`).
///
/// # Errors
/// Returns [`NavError`] if inputs are invalid, a stage refuses, or writing `out` fails.
pub fn build_level(
    inp: &Inputs,
    out: &Path,
    cfg: &KynapseConfig,
    clock: (u32, u32),
    log: &mut dyn Log,
) -> Result<Report, NavError> {
    build_level_with_features(inp, out, cfg, clock, navfeat::Features::default(), log)
}

/// Nearest kept surface index `(k, gi, gj)` for a route node position `pos` (accounting for `+EntityHeight/2`).
fn nearest_node_surface(level: &Level, grid: &GridInfo, pos: [f64; 3], y_off: f64) -> (usize, i64, i64) {
    let gi = ((pos[0] - grid.min_x) / grid.pitch).round() as i64;
    let gj = ((pos[2] - grid.min_z) / grid.pitch).round() as i64;
    let target_y = pos[1] - y_off;
    let mut best: Option<(usize, i64, i64, f64)> = None;
    for di in -1..=1 {
        for dj in -1..=1 {
            for k in level.surfaces(gi + di, gj + dj) {
                let dy = (level.y(k) - target_y).abs();
                let score = dy + (di.abs() + dj.abs()) as f64 * 0.25;
                if dy <= 1.5 && best.is_none_or(|(_, _, _, bs)| score < bs) {
                    best = Some((k, gi + di, gj + dj, score));
                }
            }
        }
    }
    best.map_or((usize::MAX, gi, gj), |(k, x, z, _)| (k, x, z))
}

/// End-to-end native Kynapse `CMapBuilder` (`0x011460F0`) + walkable `Linker` (`0x010D6xxx`) + optional OPFOR
/// `navfeat` (`doors`, `entries`, `breaches`, `ladders`, `report`) build from `Inputs`, writing `.hpd` to `out`.
///
/// # Errors
/// Returns [`NavError`] if inputs are invalid, a stage refuses, or writing `out` fails.
#[expect(
    clippy::too_many_lines,
    reason = "native 4-stage CMapBuilder + detailed merge + walkable Linker + navfeat + .hpd write"
)]
pub fn build_level_with_features(
    inp: &Inputs,
    out: &Path,
    cfg: &KynapseConfig,
    clock: (u32, u32),
    feat: navfeat::Features,
    log: &mut dyn Log,
) -> Result<Report, NavError> {
    if log.cancelled() {
        return Err(NavError::Cancelled);
    }
    let mut report = Report::default();
    let ws = WalkSettings::navkit(cfg.ground_slope_max);
    let anchors = build::anchors(inp);
    let order_pts: Vec<[f64; 3]> = inp
        .order_points
        .iter()
        .flatten()
        .chain(inp.area_orders.iter().flatten())
        .map(|p| [p.0, p.1, p.2])
        .collect();

    log.line(&format!(
        "k-navbuild (native 0x011460F0): EntityHeight={}, DistEdgeMax={}, OverSimplify={}, Linker={}",
        cfg.entity_height, cfg.dist_edge_max, cfg.over_simplify, cfg.linker_stitch
    ));

    let det_xy: BTreeSet<(i64, i64)> = inp
        .detailed
        .as_ref()
        .map_or_default(|d| d.sectors.iter().copied().collect());
    let normal_skip = (!det_xy.is_empty()).then_some(&det_xy);

    // Normal-pitch (0.8 m) walk + Stages 1–4.
    let (level_n, grid_n, ladders_n, survey_n) = walk_samples(
        inp,
        &inp.samples,
        inp.high.as_deref(),
        &[],
        0.8,
        &ws,
        feat,
        (None, normal_skip),
    )?;
    if let Some(sv) = survey_n {
        report.surveys.push(sv);
    }
    let all_secs = active_sectors(&level_n, &grid_n, inp.xoff, inp.zoff, cfg.sector_size);
    let min_sector = (
        all_secs.iter().map(|&(sx, _)| sx).min().unwrap_or(0),
        all_secs.iter().map(|&(_, sy)| sy).min().unwrap_or(0),
    );

    let normal_secs: Vec<(i64, i64)> = all_secs.iter().copied().filter(|xy| !det_xy.contains(xy)).collect();
    let det_secs: Vec<(i64, i64)> = all_secs.iter().copied().filter(|xy| det_xy.contains(xy)).collect();

    log.line(&format!(
        "k-navbuild stages 1-4 (pitch 0.8): {} normal sector(s)",
        normal_secs.len()
    ));
    let (mut smaps, mut rggs) = run_resolution_pass(
        &level_n,
        &grid_n,
        &normal_secs,
        min_sector,
        inp.xoff,
        inp.zoff,
        cfg,
        &anchors,
        &order_pts,
        1,
    );

    // Detailed-pitch (0.2 m) pass when detailed samples are provided; any detailed sector that yields 0 areas
    // at pitch 0.2 falls back to the normal pitch 0.8 pass (matching `bc2-navbuild`).
    let mut det_walked: Option<WalkedGrid> = None;
    if let Some(det) = &inp.detailed
        && !det_secs.is_empty()
    {
        let det_cfg = KynapseConfig { pitch: 0.2, ..*cfg };
        let det_set: BTreeSet<(i64, i64)> = det_secs.iter().copied().collect();
        let det_seeds = detailed_terrain_seeds(&level_n, &grid_n, &det_set, inp.xoff, inp.zoff, cfg.sector_size);
        log.line(&format!(
            "k-navbuild stages 1-4 (pitch 0.2): {} detailed sector(s), {} terrain seeds",
            det_secs.len(),
            det_seeds.len()
        ));
        let (level_d, grid_d, ladders_d, survey_d) = walk_samples(
            inp,
            &det.samples,
            det.high.as_deref(),
            &det_seeds,
            0.2,
            &ws,
            feat,
            (Some(&det_xy), None),
        )?;
        if let Some(sv) = survey_d {
            report.surveys.push(sv);
        }
        let (det_maps, det_rggs) = run_resolution_pass(
            &level_d,
            &grid_d,
            &det_secs,
            min_sector,
            inp.xoff,
            inp.zoff,
            &det_cfg,
            &anchors,
            &order_pts,
            500_000_000,
        );
        let mut fallback_secs = Vec::new();
        for (sm, rg) in det_maps.into_iter().zip(det_rggs) {
            if sm.mesh.areas.is_empty() {
                fallback_secs.push(sm.sector_xy);
            } else {
                smaps.push(sm);
                rggs.push(rg);
            }
        }
        if !fallback_secs.is_empty() {
            log.line(&format!(
                "k-navbuild: {} empty detailed sector(s) kept at normal pitch 0.8",
                fallback_secs.len()
            ));
            let (fb_maps, fb_rggs) = run_resolution_pass(
                &level_n,
                &grid_n,
                &fallback_secs,
                min_sector,
                inp.xoff,
                inp.zoff,
                cfg,
                &anchors,
                &order_pts,
                900_000_000,
            );
            smaps.extend(fb_maps);
            rggs.extend(fb_rggs);
        }
        det_walked = Some((level_d, grid_d, ladders_d, None));
    }

    // Sort merged sectors deterministically by `sid`.
    let mut order: Vec<usize> = (0..smaps.len()).collect();
    order.sort_by_key(|&i| smaps.get(i).map_or(0, |s| s.sid));
    let mut smaps: Vec<SectorMaps> = order.iter().filter_map(|&i| smaps.get(i).cloned()).collect();
    let mut graphs: Vec<SectorGraph> = Vec::with_capacity(order.len());
    let mut terrain_ids: HashSet<u32> = HashSet::new();
    let mut order_ids: HashSet<u32> = HashSet::new();
    for &i in &order {
        if let Some(r) = rggs.get(i) {
            graphs.push(r.graph.clone());
            terrain_ids.extend(r.terrain_ids.iter().copied());
            order_ids.extend(r.order_ids.iter().copied());
        }
    }

    // Wire cross-resolution & diagonal `KYN-LINK-1` mesh neighbour links across all merged sectors.
    wire_merged_mesh_links(&mut smaps);

    let total_areas: usize = smaps.iter().map(|s| s.mesh.areas.len()).sum();
    let total_d: usize = smaps
        .iter()
        .map(|s| s.mesh.areas.iter().map(|a| a.d_lines.len()).sum::<usize>())
        .sum();
    let total_f: usize = smaps
        .iter()
        .map(|s| s.mesh.areas.iter().map(|a| a.cells.len()).sum::<usize>())
        .sum();
    log.line(&format!(
        "k-navbuild merged: {} sectors, {} areas ({} D lines, {} F cells)",
        smaps.len(),
        total_areas,
        total_d,
        total_f
    ));

    if let Some(ladders) = &inp.ladders
        && !ladders.is_empty()
    {
        let mut linked = rgg::link_ladder_surfaces(
            &mut graphs,
            &smaps,
            &ladders_n,
            &level_n,
            &grid_n,
            cfg,
            false,
            &mut terrain_ids,
        );
        if let Some((level_d, grid_d, ladders_d, _)) = &det_walked {
            linked += rgg::link_ladder_surfaces(
                &mut graphs,
                &smaps,
                ladders_d,
                level_d,
                grid_d,
                cfg,
                true,
                &mut terrain_ids,
            );
        }
        report.stats.ladders_linked = linked;
        log.line(&format!("k-navbuild ladders: {linked} of {} linked", ladders.len()));
    }

    if cfg.linker_stitch {
        let is_detailed: Vec<bool> = smaps.iter().map(|s| s.pitch <= 0.3).collect();
        // Stitch detailed<->detailed on 0.2 m first, then normal/mixed seams on 0.8 m, then a short (<= 6 m)
        // disconnected-component fallback on 0.8 m for any remaining detailed<->detailed seam gap.
        let mut stitched = 0usize;
        if let Some((level_d, grid_d, _, _)) = &det_walked {
            stitched += rgg::linker_stitch_overlap_filtered(
                &mut graphs,
                &is_detailed,
                Some(true),
                level_d,
                grid_d,
                cfg,
                cfg.dist_edge_max,
                1.2,
            );
        }
        stitched += rgg::linker_stitch_overlap_filtered(
            &mut graphs,
            &is_detailed,
            Some(false),
            &level_n,
            &grid_n,
            cfg,
            cfg.dist_edge_max,
            1.2,
        );
        stitched += rgg::linker_stitch_overlap_filtered(
            &mut graphs,
            &is_detailed,
            None,
            &level_n,
            &grid_n,
            cfg,
            6.0,
            1.2,
        );
        log.line(&format!(
            "k-navbuild linker: {stitched} walkable cross-sector edges stitched"
        ));
    }

    // Guarantee every bit-31 border node in the `.hpd` has an owner copy without breaking shared links:
    // - Single-sector bit-31 IDs (`count <= 1`): strip bit 31 (they are interior nodes).
    // - Shared bit-31 IDs (`count >= 2`) whose `square(pos)` has no copy (e.g. corner/overlap-ring nodes):
    //   clamp `(x, z)` by 1 mm into their first containing sector's `[ox, ox + s)` box on all copies so
    //   that sector becomes the guaranteed owner while preserving the shared cross-sector ID.
    let square_of = |p: [f64; 3]| -> (i64, i64) {
        (
            (p[0] / cfg.sector_size).floor() as i64,
            (p[2] / cfg.sector_size).floor() as i64,
        )
    };
    let mut id_counts: BTreeMap<u32, usize> = BTreeMap::new();
    let mut first_origin: BTreeMap<u32, (f64, f64)> = BTreeMap::new();
    let mut has_owner: HashSet<u32> = HashSet::new();
    let mut used_ids: HashSet<u32> = HashSet::new();
    for g in &graphs {
        let sec_sq = g
            .origin
            .map(|(ox, oz)| square_of([ox + 0.5 * cfg.sector_size, 0.0, oz + 0.5 * cfg.sector_size]));
        for n in &g.nodes {
            used_ids.insert(n.id & 0x7FFF_FFFF);
            if n.id & 0x8000_0000 != 0 {
                *id_counts.entry(n.id).or_insert(0) += 1;
                if let Some(orig) = g.origin {
                    first_origin.entry(n.id).or_insert(orig);
                }
                if sec_sq == Some(square_of(n.pos)) {
                    has_owner.insert(n.id);
                }
            }
        }
    }
    let mut next_free: u32 = 1_500_000_000;
    for g in &mut graphs {
        for n in &mut g.nodes {
            if n.id & 0x8000_0000 == 0 {
                continue;
            }
            if id_counts.get(&n.id).copied().unwrap_or(0) <= 1 {
                let old_id = n.id;
                let mut new_id = old_id & 0x7FFF_FFFF;
                if new_id == 0 || used_ids.contains(&new_id) {
                    while used_ids.contains(&next_free) {
                        next_free = next_free.wrapping_add(1).max(1);
                    }
                    new_id = next_free;
                    next_free = next_free.wrapping_add(1).max(1);
                }
                used_ids.insert(new_id);
                n.id = new_id;
                if terrain_ids.remove(&old_id) {
                    terrain_ids.insert(new_id);
                }
                if order_ids.remove(&old_id) {
                    order_ids.insert(new_id);
                }
            } else if !has_owner.contains(&n.id)
                && let Some(&(ox, oz)) = first_origin.get(&n.id)
            {
                n.pos[0] = n.pos[0].clamp(ox + 1e-3, ox + cfg.sector_size - 1e-3);
                n.pos[2] = n.pos[2].clamp(oz + 1e-3, oz + cfg.sector_size - 1e-3);
            }
        }
    }

    let meshes: Vec<Vec<u8>> = smaps
        .par_iter()
        .map(|s| kymesh::write(&s.mesh).map_err(|e| NavError::Shape(format!("sector {:04x} mesh: {e:?}", s.sid))))
        .collect::<Result<Vec<_>, _>>()?;

    let sw = Switches::default();
    let fs = FileSettings {
        shadow: Some((Shadow::default(), anchors, terrain_ids)),
        orders: (!order_ids.is_empty()).then_some((order_ids, 25)),
        layout: Layout {
            sort_by_id: true,
            border_owner: true,
            dist_edge_max: cfg.dist_edge_max,
            owner_edges: true,
            node_bounds: true,
            round_edge_costs: false,
        },
        header: sw.header,
        date: clock.0,
        clock: clock.1,
    };

    let w = graphfile::write_file(&graphs, &meshes, &fs).map_err(|e| NavError::Shape(e.to_string()))?;
    report.sectors = graphs.len();
    report.nodes = w.nodes;
    report.edges = w.edges;
    report.bytes = w.data.len();

    if feat.surveys() && !report.surveys.is_empty() {
        let y_off = 0.5 * cfg.entity_height;
        let stage_graphs: Vec<StageGraph> = graphs
            .iter()
            .zip(&smaps)
            .map(|(g, sm)| {
                let is_det = sm.pitch <= 0.3;
                let (lvl, grd) = match (is_det, &det_walked) {
                    (true, Some((ld, gd, _, _))) => (ld, gd),
                    _ => (&level_n, &grid_n),
                };
                let origin = g.origin.unwrap_or(sm.origin_world);
                let nodes = g
                    .nodes
                    .iter()
                    .map(|n| {
                        let (k, gi, gj) = nearest_node_surface(lvl, grd, n.pos, y_off);
                        (n.id, (n.pos[0], n.pos[1], n.pos[2]), k, gi, gj)
                    })
                    .collect();
                let pairs = g
                    .pairs
                    .iter()
                    .filter_map(|&(a, b)| {
                        let na = g.nodes.get(a)?;
                        let nb = g.nodes.get(b)?;
                        let d = ((na.pos[0] - nb.pos[0]).powi(2)
                            + (na.pos[1] - nb.pos[1]).powi(2)
                            + (na.pos[2] - nb.pos[2]).powi(2))
                        .sqrt();
                        Some((a, b, d))
                    })
                    .collect();
                StageGraph {
                    sid: g.sid,
                    bounds: g.bounds,
                    mesh: sm.mesh.clone(),
                    nodes,
                    pairs,
                    origin,
                }
            })
            .collect();
        let bcfg = BuildSettings {
            features: feat,
            ..BuildSettings::default()
        };
        build::features(inp, &bcfg, &stage_graphs, &w.data, &mut report, log);
    }

    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| NavError::Shape(format!("{}: {e}", parent.display())))?;
    }
    std::fs::write(out, &w.data).map_err(|e| NavError::Shape(format!("{}: {e}", out.display())))?;
    log.line(&format!(
        "k-navbuild wrote {}: {} sectors, {} nodes, {} edges, {} bytes",
        out.display(),
        report.sectors,
        report.nodes,
        report.edges,
        report.bytes
    ));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use bc2_navbuild::graphfile::{RouteNode, SectorGraph};
    use bc2_navbuild::stage::GridInfo;
    use bc2_navbuild::{Floats, Level, LevelData, Rule};

    use super::*;

    fn flat_level(nx: usize, nz: usize, height: impl Fn(usize, usize) -> f64) -> Level {
        let n = nx * nz;
        let mut y = Vec::with_capacity(n);
        for j in 0..nz {
            for i in 0..nx {
                y.push(height(i, j));
            }
        }
        let data = LevelData {
            nx,
            nz,
            start: (0..=n).collect(),
            keep: vec![true; n],
            y,
            gx: Floats::F64(vec![0.0; n]),
            gz: Floats::F64(vec![0.0; n]),
            stair: vec![false; n],
            terrain: vec![true; n],
            pitch: 1.0,
            step: 0.5,
            link_step: 0.6,
        };
        Level::new(data).unwrap_or_else(|_| unreachable!())
    }

    #[test]
    fn stage1_udg_corner_mask_cleanup_matches_0114fe50() {
        assert_eq!(udg::corner_mask_cleanup(0x00), 0xF0);
        assert_eq!(udg::corner_mask_cleanup(0x0F), 0x0F);
        assert_eq!(udg::corner_mask_cleanup(0x01), 0xF1);
    }

    #[test]
    fn stage1_to_3_ramp_merges_and_midline_cuts() {
        let cfg = KynapseConfig::infantry(false);
        let ramp = flat_level(8, 2, |i, _| f64::from(u32::try_from(i).unwrap_or(0)) * 0.3);
        let (udg_sec, areas) = build_sector_maps(&ramp, 0, 0, (0, 8), (0, 0), 10, 1, &cfg, Rule::Raw);
        assert_eq!(udg_sec.tiles.len(), 1);
        assert_eq!(areas.len(), 1, "gentle ramp merges via Phase 2 (0x011B31C0)");
        assert_eq!(areas.first().map(|a| a.cells.len()), Some(16));

        let mut tight = cfg;
        tight.max_local_map_binary_size = 128;
        let (_, cut) = build_sector_maps(&ramp, 0, 0, (0, 8), (0, 0), 10, 1, &tight, Rule::Raw);
        assert!(cut.len() > 1, "Stage 3 0x011B4BB0 midline cut splits oversized area");
    }

    #[test]
    fn stage3_and_4_native_mesh_and_rgg_roundtrip() {
        let cfg = KynapseConfig::infantry(false);
        let lvl = flat_level(10, 10, |_, _| 0.0);
        let grid = GridInfo {
            nx: 10,
            nz: 10,
            min_x: 0.0,
            min_z: 0.0,
            pitch: 1.0,
        };
        let udg_sec = udg::build_udg(&lvl, 0, 0, (0, 10), (0, 0), 5, 2, Rule::Raw);
        let raw_areas = areas::partition_sector(&udg_sec, &lvl, &cfg, Rule::Raw);
        let smap = maps::build_sector_mesh(
            0x0101,
            (1, 1),
            (0, 0),
            (0.0, 0.0),
            (0, 10),
            2,
            raw_areas,
            &lvl,
            &grid,
            &cfg,
            Rule::Raw,
        );
        assert_eq!(smap.mesh.areas.len(), 4, "2x2 tiles -> 4 areas");
        let bytes = kymesh::write(&smap.mesh).unwrap_or_else(|_| unreachable!());
        assert_ne!(bytes.len(), 0);

        let mut next_id = 1;
        let rgg_out = rgg::build_sector_graph(&smap, &lvl, &grid, &cfg, &[], &[], &mut next_id);
        assert!(!rgg_out.graph.nodes.is_empty(), "RGG places coverage nodes");
        assert!(!rgg_out.graph.pairs.is_empty(), "RGG connects walkable pairs");
    }

    #[test]
    fn stage4_linker_stitches_open_ground_but_blocks_wall() {
        let cfg = KynapseConfig::infantry(false);
        let grid = GridInfo {
            nx: 20,
            nz: 10,
            min_x: 90.0,
            min_z: 0.0,
            pitch: 1.0,
        };
        let make_graphs = || {
            vec![
                SectorGraph {
                    sid: 1,
                    bounds: [0.0, 100.0, 0.0, 2.0, 0.0, 100.0],
                    origin: Some((0.0, 0.0)),
                    nodes: vec![RouteNode {
                        id: 10,
                        pos: [98.0, 0.95, 5.0],
                    }],
                    pairs: Vec::new(),
                },
                SectorGraph {
                    sid: 2,
                    bounds: [100.0, 200.0, 0.0, 2.0, 0.0, 100.0],
                    origin: Some((100.0, 0.0)),
                    nodes: vec![RouteNode {
                        id: 20,
                        pos: [102.0, 0.95, 5.0],
                    }],
                    pairs: Vec::new(),
                },
            ]
        };

        let open = flat_level(20, 10, |_, _| 0.0);
        let mut g_open = make_graphs();
        let n_open = rgg::linker_stitch_overlap(&mut g_open, &open, &grid, &cfg, 2.5);
        assert_eq!(n_open, 1, "open walkable seam is stitched");

        let walled = flat_level(20, 10, |i, _| if i == 10 { 5.0 } else { 0.0 });
        let mut g_wall = make_graphs();
        let n_wall = rgg::linker_stitch_overlap(&mut g_wall, &walled, &grid, &cfg, 2.5);
        assert_eq!(n_wall, 0, "wall between adjacent sectors blocks Linker stitch");
    }
}
