//! A Kynapse path-data file (`pathdata.hpd`) as the suite's tools measure and draw it: its walkable cells on the
//! 0.8 m grid, the areas with their boundaries, the route graph and its islands, ladder links and the ground reached
//! only through them - as `core/bfbc2core/navdata.py` read it, step for step (the cells by NavKit's
//! `navdiff.area_cells`, [`crate::parity::area_cells`]; heights from the terrain's height field where a cell lies
//! on it) - and the path test over it ([`join`], [`route`]: `navpath.route`'s A* over the file's own directed edges
//! and stored costs, [`crate::astar`]).
//!
//! Moved here from the map editor's AI workspace (`bc2_editor::navdata`, round GR2) in round BOT-MEAS1, so the bot
//! measurement gate (`crate::botmeasure`, `bfbc2 botmeasure`) reads a file exactly as the workspace does; the
//! editor re-exports it and its recorded answers (`bc2-editor/tests/nav_parity.rs`) still check it. Nothing here
//! writes a file.

#![allow(
    clippy::many_single_char_names,
    reason = "coordinates (x, y, z), points (p, q) and the reference's own names"
)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bc2_formats::terrain::Heightfield;
use bc2_formats::{hpd, kymesh};
use thiserror::Error;

use crate::astar::{Graph, Norm};
use crate::trace::P3;

/// The cells' grid (m): `navdiff.GRID`.
pub const GRID: f64 = 0.8;
/// How far above the ground Kynapse stores boundaries and route nodes (m): `navdiff.Y_OFFSET`.
pub const Y_OFFSET: f64 = 0.95;
/// Areas with a smaller pitch are detailed zones (DICE's 0.2 m).
pub const DETAILED: f64 = 0.5;
/// A ladder link climbs more than this (m) ...
pub const LADDER_DY: f64 = 2.5;
/// ... and more than this many metres per metre across.
pub const LADDER_SLOPE: f64 = 1.5;
/// The path test and the spawn check join a point to a route node within this horizontal distance (m) ...
pub const JOIN_XZ: f64 = 15.0;
/// ... and this height (m).
pub const JOIN_Y: f64 = 4.0;
/// Islands under this many nodes are small.
pub const SMALL_ISLAND: usize = 25;
/// Stacked floors pair by height up to this difference (m): `navdiff.STACK_TOL`.
pub const STACK_TOL: f64 = 4.0;

/// Why a path-data file does not load: the file, then what is wrong with it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct LoadError(pub String);

/// One walkable area of a sector's mesh.
#[derive(Debug, Clone)]
pub struct NavArea {
    /// Its sector's id.
    pub sector: u32,
    /// Its index within the sector.
    pub index: usize,
    /// Its tile.
    pub tile: (i64, i64),
    /// Its layer.
    pub layer: i64,
    /// Its sampling pitch (m).
    pub pitch: f64,
    /// Its lowest height.
    pub min_y: f64,
    /// Its highest height.
    pub max_y: f64,
    /// Its outline's polylines (two points or more; stored 0.95 m above the ground).
    pub outline: Vec<Vec<[f32; 3]>>,
    /// Its portals: the two ends and the area it leads to within the sector.
    pub portals: Vec<([f64; 3], [f64; 3], usize)>,
    /// Its border portals' ends.
    pub borders: Vec<([f64; 3], [f64; 3])>,
    /// Its island (an index into [`NavData::islands`]; -1 without a route node in its sector).
    pub island: i64,
    /// Its walkable cells.
    pub cells: usize,
    /// Reached only through a ladder link.
    pub ladder: bool,
}

impl NavArea {
    /// A detailed zone (pitch under 0.5 m).
    #[must_use]
    pub fn detailed(&self) -> bool {
        self.pitch < DETAILED
    }
}

/// A connected part of the route graph.
#[derive(Debug, Clone)]
pub struct Island {
    /// Its route nodes.
    pub nodes: usize,
    /// The cells of its areas.
    pub cells: usize,
    /// The mean of its nodes' positions (stored height).
    pub centre: [f64; 3],
}

/// A path-data file as the AI workspace draws it.
#[derive(Debug, Clone, Default)]
pub struct NavData {
    /// The file.
    pub path: PathBuf,
    /// Its areas, sector after sector.
    pub areas: Vec<NavArea>,
    /// Every walkable cell's grid position (i, j): its centre is (i, j) x 0.8 m.
    pub cell_ij: Vec<[i64; 2]>,
    /// Each cell's ground height.
    pub cell_y: Vec<f64>,
    /// Each cell's area.
    pub cell_area: Vec<u32>,
    /// The route nodes' positions (as stored: 0.95 m above the ground).
    pub node_pos: Vec<[f64; 3]>,
    /// Each node's sector.
    pub node_sector: Vec<u32>,
    /// The route edges (source, destination).
    pub edges: Vec<[usize; 2]>,
    /// Each edge's cost (m, as stored).
    pub edge_cost: Vec<f64>,
    /// Each node's island.
    pub node_island: Vec<u32>,
    /// The islands, largest first (island 0 is the main network).
    pub islands: Vec<Island>,
    /// Each edge: a ladder link.
    pub ladder_edge: Vec<bool>,
}

impl NavData {
    /// A cell's centre on the xz plane.
    #[must_use]
    pub fn cell_xz(&self, k: usize) -> [f64; 2] {
        self.cell_ij
            .get(k)
            .map_or([0.0; 2], |c| [c[0] as f64 * GRID, c[1] as f64 * GRID])
    }

    /// Whether each cell is ladder ground.
    #[must_use]
    pub fn ladder_cells(&self) -> Vec<bool> {
        self.cell_area
            .iter()
            .map(|&a| self.areas.get(a as usize).is_some_and(|x| x.ladder))
            .collect()
    }

    /// The sectors of its areas, sorted.
    #[must_use]
    pub fn sectors(&self) -> Vec<u32> {
        let mut s: Vec<u32> = self.areas.iter().map(|a| a.sector).collect();
        s.sort_unstable();
        s.dedup();
        s
    }
}

/// `navdata.summary`: the Navigation panel's figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Summary {
    /// Areas.
    pub areas: usize,
    /// Detailed areas.
    pub detailed_areas: usize,
    /// Cells.
    pub cells: usize,
    /// Route nodes.
    pub nodes: usize,
    /// Route edges.
    pub edges: usize,
    /// Islands.
    pub islands: usize,
    /// Islands of 25 nodes or more.
    pub large_islands: usize,
    /// Sectors.
    pub sectors: usize,
    /// Ladder links (each two edges).
    pub ladder_links: usize,
    /// Cells of ladder ground.
    pub ladder_ground_cells: usize,
}

/// The file's figures.
#[must_use]
pub fn summary(nav: &NavData) -> Summary {
    Summary {
        areas: nav.areas.len(),
        detailed_areas: nav.areas.iter().filter(|a| a.detailed()).count(),
        cells: nav.cell_ij.len(),
        nodes: nav.node_pos.len(),
        edges: nav.edges.len(),
        islands: nav.islands.len(),
        large_islands: nav.islands.iter().filter(|i| i.nodes >= SMALL_ISLAND).count(),
        sectors: nav.sectors().len(),
        ladder_links: nav.ladder_edge.iter().filter(|&&l| l).count() / 2,
        ladder_ground_cells: nav.areas.iter().filter(|a| a.ladder).map(|a| a.cells).sum(),
    }
}

fn p64(v: [f32; 3]) -> [f64; 3] {
    v.map(f64::from)
}

/// `navdiff.segments(area)`: the outline's consecutive point pairs, then the portals, then the border portals.
fn segments(a: &kymesh::Area) -> Vec<(P3, P3)> {
    let p = |v: [f32; 3]| (f64::from(v[0]), f64::from(v[1]), f64::from(v[2]));
    let mut out = Vec::new();
    for l in &a.outline {
        out.extend(l.iter().zip(l.iter().skip(1)).map(|(&a, &b)| (p(a), p(b))));
    }
    out.extend(a.portals.iter().map(|q| (p(q.p0), p(q.p1))));
    out.extend(a.border_portals.iter().map(|q| (p(q.p0), p(q.p1))));
    out
}

/// `navdata._union_roots`: each node's root after joining every edge's ends (but those `skip` marks) in order, by a
/// union-find with path halving.
#[must_use]
pub fn union_roots(n: usize, edges: &[[usize; 2]], skip: Option<&[bool]>) -> Vec<usize> {
    let mut parent: Vec<usize> = (0..n).collect();
    let find = |parent: &mut Vec<usize>, mut a: usize| {
        while let Some(&p) = parent.get(a)
            && p != a
        {
            let gp = parent.get(p).copied().unwrap_or(p);
            if let Some(x) = parent.get_mut(a) {
                *x = gp;
            }
            a = gp;
        }
        a
    };
    for (k, &[a, b]) in edges.iter().enumerate() {
        if skip.is_some_and(|s| s.get(k).copied().unwrap_or(false)) || a >= n || b >= n {
            continue;
        }
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb
            && let Some(x) = parent.get_mut(ra)
        {
            *x = rb;
        }
    }
    (0..n).map(|k| find(&mut parent, k)).collect()
}

/// Reads a path-data file. `heightfield`: the level's terrain, for cell heights where a cell lies on it.
///
/// # Errors
/// The file does not read, is not path data, or a sector mesh does not read.
pub fn load(path: &Path, heightfield: Option<&Heightfield>) -> Result<NavData, LoadError> {
    let data = std::fs::read(path).map_err(|e| LoadError(format!("{}: {e}", path.display())))?;
    let f = hpd::parse(&data).map_err(|e| LoadError(format!("{}: not Kynapse path data ({e})", path.display())))?;
    build(path, &f, heightfield)
}

/// Builds a [`NavData`] from an already-parsed [`hpd::HpdFile`].
///
/// # Errors
/// A sector mesh does not read, a boundary has non-finite values, or a route edge references no node.
#[expect(clippy::too_many_lines, reason = "navdata._load's passes in one, in its order")]
pub fn build(path: &Path, f: &hpd::HpdFile<'_>, heightfield: Option<&Heightfield>) -> Result<NavData, LoadError> {
    let meshes: Vec<kymesh::Mesh> = f
        .sectors
        .iter()
        .map(|s| kymesh::parse(s.mesh))
        .collect::<Result<_, _>>()
        .map_err(|e| LoadError(format!("{}: a sector mesh does not read ({e:?})", path.display())))?;
    // the areas, numbered across the file
    let mut areas = Vec::new();
    let mut segs = Vec::new();
    for (s, m) in f.sectors.iter().zip(&meshes) {
        for (n, a) in m.areas.iter().enumerate() {
            let [_, tx, tz, layer] = a.ids;
            let [_, pitch, max_y, min_y] = a.values;
            areas.push(NavArea {
                sector: s.id,
                index: n,
                tile: (i64::from(tx), i64::from(tz)),
                layer: i64::from(layer),
                pitch: f64::from(pitch),
                min_y: f64::from(min_y),
                max_y: f64::from(max_y),
                outline: a.outline.iter().filter(|l| l.len() >= 2).cloned().collect(),
                portals: a.portals.iter().map(|p| (p64(p.p0), p64(p.p1), p.target)).collect(),
                borders: a.border_portals.iter().map(|b| (p64(b.p0), p64(b.p1))).collect(),
                island: -1,
                cells: 0,
                ladder: false,
            });
            segs.push(segments(a));
        }
    }
    let finite = |p: &P3| p.0.is_finite() && p.1.is_finite() && p.2.is_finite();
    if !segs.iter().flatten().all(|(a, b)| finite(a) && finite(b)) {
        return Err(LoadError(format!(
            "{}: a boundary value that is not a finite number",
            path.display()
        )));
    }
    // the cells: every area's boundary sampled on the 0.8 m grid (as navdata._cells, in the Rust core)
    let mut cell_ij = Vec::new();
    let mut est = Vec::new();
    let mut cell_area = Vec::new();
    for (k, s) in segs.iter().enumerate() {
        for ((i, j), y) in crate::parity::area_cells(s, GRID, Y_OFFSET) {
            cell_ij.push([i, j]);
            est.push(y);
            cell_area.push(k as u32);
        }
    }
    // navdata._ground: the terrain's height where the cell lies on it (within 1.5 m of the estimate)
    let cell_y: Vec<f64> = match heightfield {
        Some(hf) => cell_ij
            .iter()
            .zip(&est)
            .map(|(c, &e)| {
                let t = hf.height(c[0] as f64 * GRID, c[1] as f64 * GRID);
                if (t - e).abs() < 1.5 { t } else { e }
            })
            .collect(),
        None => est,
    };
    let mut counts = vec![0usize; areas.len()];
    for &a in &cell_area {
        if let Some(c) = counts.get_mut(a as usize) {
            *c += 1;
        }
    }
    for (a, c) in areas.iter_mut().zip(&counts) {
        a.cells = *c;
    }
    // the route graph: border nodes repeat in both sectors with the same id - one node per id
    let mut index: HashMap<u32, usize> = HashMap::new();
    let mut node_pos: Vec<[f64; 3]> = Vec::new();
    let mut node_sector = Vec::new();
    let mut edges = Vec::new();
    let mut edge_cost = Vec::new();
    for s in &f.sectors {
        let mut local = Vec::with_capacity(s.nodes.len());
        for nd in &s.nodes {
            let k = *index.entry(nd.id).or_insert_with(|| {
                node_pos.push(p64(nd.pos));
                node_sector.push(s.id);
                node_pos.len() - 1
            });
            local.push(k);
        }
        for e in &s.edges {
            let (Some(&a), Some(&b)) = (local.get(e.src as usize), local.get(e.dst as usize)) else {
                return Err(LoadError(format!("{}: a route edge to no node", path.display())));
            };
            edges.push([a, b]);
            edge_cost.push(f64::from(e.tag & 0x7FFF_FFFF) / 16.0);
        }
    }
    let n = node_pos.len();
    let roots = union_roots(n, &edges, None);
    let pos = |k: usize| node_pos.get(k).copied().unwrap_or_default();
    let ladder_edge: Vec<bool> = edges
        .iter()
        .map(|&[a, b]| {
            let (p, q) = (pos(a), pos(b));
            let (dx, dy, dz) = (q[0] - p[0], (q[1] - p[1]).abs(), q[2] - p[2]);
            let h = dx.hypot(dz);
            dy > LADDER_DY && dy > LADDER_SLOPE * h
        })
        .collect();
    let walk_root = union_roots(n, &edges, Some(&ladder_edge));
    // each island's base: its largest walking part (ground on any other is reached through a ladder)
    let mut base: HashMap<usize, usize> = HashMap::new();
    if ladder_edge.iter().any(|&l| l) {
        let mut wsize: HashMap<usize, usize> = HashMap::new();
        for &w in &walk_root {
            *wsize.entry(w).or_default() += 1;
        }
        let size = |w: usize| wsize.get(&w).copied().unwrap_or(0);
        for (&r, &w) in roots.iter().zip(&walk_root) {
            match base.get(&r) {
                Some(&b) if size(w) <= size(b) => {}
                _ => {
                    base.insert(r, w);
                }
            }
        }
    }
    // islands by size, largest first; equal sizes in the order their roots first appear (Counter.most_common)
    let mut order: Vec<usize> = Vec::new();
    let mut sizes: HashMap<usize, usize> = HashMap::new();
    for &r in &roots {
        let c = sizes.entry(r).or_insert(0);
        if *c == 0 {
            order.push(r);
        }
        *c += 1;
    }
    order.sort_by_key(|r| std::cmp::Reverse(sizes.get(r).copied().unwrap_or(0)));
    let rank: HashMap<usize, u32> = order.iter().enumerate().map(|(k, &r)| (r, k as u32)).collect();
    let node_island: Vec<u32> = roots.iter().map(|r| rank.get(r).copied().unwrap_or(0)).collect();
    // each area's island: its sector's route node nearest its cells' centre (height weighted 3 to 1)
    let mut sec_nodes: HashMap<u32, Vec<usize>> = HashMap::new();
    for (k, &s) in node_sector.iter().enumerate() {
        sec_nodes.entry(s).or_default().push(k);
    }
    let mut sums = vec![[0.0f64; 3]; areas.len()];
    for ((c, &y), &a) in cell_ij.iter().zip(&cell_y).zip(&cell_area) {
        if let Some(s) = sums.get_mut(a as usize) {
            s[0] += c[0] as f64 * GRID;
            s[2] += c[1] as f64 * GRID;
            s[1] += y;
        }
    }
    for (k, a) in areas.iter_mut().enumerate() {
        let Some(cand) = sec_nodes.get(&a.sector).filter(|c| !c.is_empty()) else {
            continue;
        };
        let cnt = counts.get(k).copied().unwrap_or(0).max(1) as f64;
        let s = sums.get(k).copied().unwrap_or_default();
        let centre = [s[0] / cnt, s[1] / cnt, s[2] / cnt];
        let mut best = (f64::INFINITY, None);
        for &kn in cand {
            let p = pos(kn);
            let d = (p[0] - centre[0]).hypot(p[2] - centre[2]) + 3.0 * (p[1] - Y_OFFSET - centre[1]).abs();
            // np.argmin: the first of the least (a NaN would win; there are none)
            if best.1.is_none() || d < best.0 {
                best = (d, Some(kn));
            }
        }
        if let Some(kn) = best.1 {
            a.island = i64::from(node_island.get(kn).copied().unwrap_or(0));
            let r = roots.get(kn).copied().unwrap_or(kn);
            a.ladder = !base.is_empty() && walk_root.get(kn) != base.get(&r);
        }
    }
    let mut island_cells: HashMap<i64, usize> = HashMap::new();
    for a in &areas {
        *island_cells.entry(a.island).or_default() += a.cells;
    }
    let mut isl_sum = vec![([0.0f64; 3], 0usize); order.len()];
    for (k, &i) in node_island.iter().enumerate() {
        if let Some(s) = isl_sum.get_mut(i as usize) {
            let p = pos(k);
            s.0[0] += p[0];
            s.0[1] += p[1];
            s.0[2] += p[2];
            s.1 += 1;
        }
    }
    let islands = isl_sum
        .iter()
        .enumerate()
        .map(|(k, (s, c))| {
            let c1 = (*c).max(1) as f64;
            Island {
                nodes: *c,
                cells: island_cells.get(&(k as i64)).copied().unwrap_or(0),
                centre: [s[0] / c1, s[1] / c1, s[2] / c1],
            }
        })
        .collect();
    Ok(NavData {
        path: path.to_owned(),
        areas,
        cell_ij,
        cell_y,
        cell_area,
        node_pos,
        node_sector,
        edges,
        edge_cost,
        node_island,
        islands,
        ladder_edge,
    })
}

/// The path test's answer for one file (`navpath.Route`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Route {
    /// A route was found.
    pub found: bool,
    /// Its nodes, start to end.
    pub nodes: Vec<usize>,
    /// The sum of its edges' stored costs (m).
    pub cost: f64,
    /// The node chain's length (m).
    pub length: f64,
    /// Start to end, straight (m).
    pub straight: f64,
    /// The start's route node.
    pub start_node: Option<usize>,
    /// The end's route node.
    pub end_node: Option<usize>,
    /// Metres from the start to its node.
    pub start_join: f64,
    /// Metres from the end to its node.
    pub end_join: f64,
    /// The start's island.
    pub start_island: Option<u32>,
    /// The end's island.
    pub end_island: Option<u32>,
    /// Where the two islands come closest: a node of each and the distance.
    pub gap: Option<(usize, usize, f64)>,
    /// Why there is no route.
    pub reason: String,
}

/// `navpath.join`: the route node nearest a point within 15 m horizontally and 4 m in height, and the distance.
#[must_use]
pub fn join(nav: &NavData, p: [f64; 3]) -> (Option<usize>, f64) {
    if nav.node_pos.is_empty() {
        return (None, f64::INFINITY);
    }
    let mut best = (f64::INFINITY, 0usize);
    for (k, g) in nav.node_pos.iter().enumerate() {
        let d = if (g[1] - Y_OFFSET - p[1]).abs() <= JOIN_Y {
            (g[0] - p[0]).hypot(g[2] - p[2])
        } else {
            f64::INFINITY
        };
        if k == 0 || d < best.0 {
            best = (d, k);
        }
    }
    if best.0 <= JOIN_XZ {
        (Some(best.1), best.0)
    } else {
        (None, best.0)
    }
}

/// Portal-connected mesh index for [`MeshJoinIndex::join`] (spec: `KYRT-NODE-1`, round `NAV-JOINGAP`).
///
/// Locates a point on its walkable area at its height and resolves to the nearest route node within
/// `JOIN_XZ` / `JOIN_Y` whose area belongs to the same portal-connected mesh component, falling back
/// to [`join`] when the point does not lie over any walkable cell or no node of its component is in reach.
#[derive(Debug, Clone)]
pub struct MeshJoinIndex {
    area_group: Vec<usize>,
    cell_map: HashMap<(i64, i64), Vec<(f64, u32)>>,
    node_group: Vec<Option<usize>>,
}

impl MeshJoinIndex {
    /// Builds the portal-connected area groups and cell lookup for `nav`.
    #[must_use]
    pub fn new(nav: &NavData) -> Self {
        type BorderSeg = (usize, [f64; 3], [f64; 3]);
        let na = nav.areas.len();
        let mut parent: Vec<usize> = (0..na).collect();
        let find = |p: &mut [usize], mut a: usize| -> usize {
            while let Some(&r) = p.get(a) {
                if r == a {
                    break;
                }
                if let Some(&g) = p.get(r)
                    && let Some(slot) = p.get_mut(a)
                {
                    *slot = g;
                }
                a = r;
            }
            a
        };
        let unite = |p: &mut [usize], a: usize, b: usize| {
            let (ra, rb) = (find(p, a), find(p, b));
            if ra != rb
                && let Some(slot) = p.get_mut(ra)
            {
                *slot = rb;
            }
        };

        // 1. Intra-sector portals: (sector_id, local_area_index) -> global area index
        let mut by_sec_idx: HashMap<(u32, usize), usize> = HashMap::with_capacity(na);
        for (k, a) in nav.areas.iter().enumerate() {
            by_sec_idx.insert((a.sector, a.index), k);
        }
        for (k, a) in nav.areas.iter().enumerate() {
            for &(_, _, target) in &a.portals {
                if let Some(&other) = by_sec_idx.get(&(a.sector, target)) {
                    unite(&mut parent, k, other);
                }
            }
        }

        // 2. Cross-sector border portals: bucket by quantized midpoint (0.25 m grid) and match endpoints within 0.25 m
        let mut border_buckets: HashMap<(i64, i64, i64), Vec<BorderSeg>> = HashMap::new();
        for (k, a) in nav.areas.iter().enumerate() {
            for &(p0, p1) in &a.borders {
                let mx = f64::midpoint(p0[0], p1[0]);
                let my = f64::midpoint(p0[1], p1[1]);
                let mz = f64::midpoint(p0[2], p1[2]);
                let bk = (
                    (mx * 4.0).round_ties_even() as i64,
                    (my * 4.0).round_ties_even() as i64,
                    (mz * 4.0).round_ties_even() as i64,
                );
                let mut matched = Vec::new();
                for dx in -1..=1 {
                    for dy in -1..=1 {
                        for dz in -1..=1 {
                            if let Some(v) = border_buckets.get(&(bk.0 + dx, bk.1 + dy, bk.2 + dz)) {
                                for &(ok, q0, q1) in v {
                                    let same_dir = (p0[0] - q0[0]).hypot(p0[2] - q0[2]) <= 0.25
                                        && (p0[1] - q0[1]).abs() <= 0.5
                                        && (p1[0] - q1[0]).hypot(p1[2] - q1[2]) <= 0.25
                                        && (p1[1] - q1[1]).abs() <= 0.5;
                                    let rev_dir = (p0[0] - q1[0]).hypot(p0[2] - q1[2]) <= 0.25
                                        && (p0[1] - q1[1]).abs() <= 0.5
                                        && (p1[0] - q0[0]).hypot(p1[2] - q0[2]) <= 0.25
                                        && (p1[1] - q0[1]).abs() <= 0.5;
                                    if same_dir || rev_dir {
                                        matched.push(ok);
                                    }
                                }
                            }
                        }
                    }
                }
                for ok in matched {
                    unite(&mut parent, k, ok);
                }
                border_buckets.entry(bk).or_default().push((k, p0, p1));
            }
        }
        let area_group: Vec<usize> = (0..na).map(|k| find(&mut parent, k)).collect();

        // 3. Cell lookup map: (i, j) -> list of (cell_y, area_idx)
        let mut cell_map: HashMap<(i64, i64), Vec<(f64, u32)>> = HashMap::with_capacity(nav.cell_ij.len());
        for ((&ij, &y), &a) in nav.cell_ij.iter().zip(&nav.cell_y).zip(&nav.cell_area) {
            cell_map.entry((ij[0], ij[1])).or_default().push((y, a));
        }

        let mut index = Self {
            area_group,
            cell_map,
            node_group: Vec::with_capacity(nav.node_pos.len()),
        };
        index.node_group = nav
            .node_pos
            .iter()
            .map(|g| {
                index
                    .locate_area([g[0], g[1] - Y_OFFSET, g[2]])
                    .and_then(|a| index.area_group.get(a).copied())
            })
            .collect();
        index
    }

    /// Locates the walkable area directly under `p` (within 1.5 m vertically and one cell step horizontally).
    #[must_use]
    pub fn locate_area(&self, p: [f64; 3]) -> Option<usize> {
        let ci = (p[0] / GRID).round_ties_even() as i64;
        let cj = (p[2] / GRID).round_ties_even() as i64;
        let mut best: Option<(f64, f64, usize)> = None;
        for di in -1..=1 {
            for dj in -1..=1 {
                let Some(entries) = self.cell_map.get(&(ci + di, cj + dj)) else {
                    continue;
                };
                let cx = (ci + di) as f64 * GRID;
                let cz = (cj + dj) as f64 * GRID;
                let d_xz = (cx - p[0]).hypot(cz - p[2]);
                if d_xz > GRID * 1.25 {
                    continue;
                }
                for &(cy, area_idx) in entries {
                    let d_y = (cy - p[1]).abs();
                    if d_y > 1.5 {
                        continue;
                    }
                    let score = d_xz + d_y;
                    if best.is_none_or(|b| score < b.0 || (score.to_bits() == b.0.to_bits() && d_y < b.1)) {
                        best = Some((score, d_y, area_idx as usize));
                    }
                }
            }
        }
        best.map(|b| b.2)
    }

    /// `KYRT-NODE-1` mesh-aware join: prefers the nearest route node in `p`'s portal-connected area group,
    /// falling back to [`join`] when `p` is off-mesh or has no node in its group within `JOIN_XZ`.
    #[must_use]
    pub fn join(&self, nav: &NavData, p: [f64; 3]) -> (Option<usize>, f64) {
        if let Some(group) = self.locate_area(p).and_then(|a| self.area_group.get(a).copied()) {
            let mut best = (f64::INFINITY, 0usize);
            let mut found = false;
            for (k, g) in nav.node_pos.iter().enumerate() {
                if self.node_group.get(k).copied().flatten() != Some(group) {
                    continue;
                }
                if (g[1] - Y_OFFSET - p[1]).abs() <= JOIN_Y {
                    let d = (g[0] - p[0]).hypot(g[2] - p[2]);
                    if !found || d < best.0 {
                        best = (d, k);
                        found = true;
                    }
                }
            }
            if found && best.0 <= JOIN_XZ {
                return (Some(best.1), best.0);
            }
        }
        join(nav, p)
    }
}

/// The norm of a vector as `np.linalg.norm` gives it (numpy's float64 dot: x*x, then fused multiply-adds).
fn norm3(v: [f64; 3]) -> f64 {
    Norm::Fma.of(v[0], v[1], v[2])
}

/// `navpath.route`: the route from `start` to `end` over the file's route graph, or why there is none.
#[must_use]
pub fn route(nav: &NavData, graph: &Graph, start: [f64; 3], end: [f64; 3]) -> Route {
    let mut r = Route {
        straight: norm3([end[0] - start[0], end[1] - start[1], end[2] - start[2]]),
        ..Route::default()
    };
    (r.start_node, r.start_join) = join(nav, start);
    (r.end_node, r.end_join) = join(nav, end);
    let (Some(a), Some(b)) = (r.start_node, r.end_node) else {
        let (which, d) = if r.start_node.is_none() {
            ("start", r.start_join)
        } else {
            ("end", r.end_join)
        };
        r.reason = format!(
            "no route node within {JOIN_XZ:.0} m of the {which} point (nearest {:.0} m)",
            d.min(9999.0)
        );
        return r;
    };
    r.start_island = nav.node_island.get(a).copied();
    r.end_island = nav.node_island.get(b).copied();
    let found = graph.search(Norm::Fma, a, b);
    if found.nodes.is_empty() {
        if r.start_island == r.end_island {
            "same island, but no route along the edges' directions (one-way edges)".clone_into(&mut r.reason);
        } else {
            r.gap = closest_between(nav, r.start_island, r.end_island);
            let (i, j) = (r.start_island.unwrap_or(0), r.end_island.unwrap_or(0));
            r.reason = match r.gap {
                Some(g) => format!(
                    "the points are on different islands ({i} and {j}); they come closest {:.1} m apart",
                    g.2
                ),
                None => format!("the points are on different islands ({i}, {j})"),
            };
        }
        return r;
    }
    r.length = chain_length(nav, &found.nodes);
    r.nodes = found.nodes;
    r.cost = found.cost;
    r.found = true;
    r
}

/// A node chain's 3-D length (m): its legs' norms, summed in order from 0 (`navpath.Route.length`; a chain of one
/// node is 0 m, not the -0.0 an empty `f64` sum gives).
#[must_use]
pub fn chain_length(nav: &NavData, nodes: &[usize]) -> f64 {
    let pos = |k: usize| nav.node_pos.get(k).copied().unwrap_or_default();
    nodes.iter().zip(nodes.iter().skip(1)).fold(0.0, |s, (&a, &b)| {
        let (p, q) = (pos(a), pos(b));
        s + norm3([q[0] - p[0], q[1] - p[1], q[2] - p[2]])
    })
}

/// `navpath._closest`: the closest pair of nodes of two islands (horizontal metres).
fn closest_between(nav: &NavData, ia: Option<u32>, ib: Option<u32>) -> Option<(usize, usize, f64)> {
    let of = |i: Option<u32>| -> Vec<usize> {
        nav.node_island
            .iter()
            .enumerate()
            .filter(|(_, x)| Some(**x) == i)
            .map(|(k, _)| k)
            .collect()
    };
    let (a, b) = (of(ia), of(ib));
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let pos = |k: usize| nav.node_pos.get(k).copied().unwrap_or_default();
    let mut best: Option<(usize, usize, f64)> = None;
    // in blocks of 512 of a, each block's first least (row-major), kept when strictly less than the best so far
    for chunk in a.chunks(512) {
        let mut blk: Option<(usize, usize, f64)> = None;
        for &i in chunk {
            let p = pos(i);
            for &j in &b {
                let q = pos(j);
                let d = (p[0] - q[0]).hypot(p[2] - q[2]);
                if blk.is_none_or(|x| d < x.2) {
                    blk = Some((i, j, d));
                }
            }
        }
        if let Some(x) = blk
            && best.is_none_or(|b| x.2 < b.2)
        {
            best = Some(x);
        }
    }
    best
}

/// The route graph of a file for [`route`] (`navpath._adjacency`: the edges by source, stably).
#[must_use]
pub fn graph(nav: &NavData) -> Graph {
    let mut order: Vec<usize> = (0..nav.edges.len()).collect();
    order.sort_by_key(|&k| nav.edges.get(k).map_or(0, |e| e[0]));
    let n = nav.node_pos.len();
    let mut first = vec![0usize; n + 1];
    for &k in &order {
        if let Some(e) = nav.edges.get(k)
            && let Some(f) = first.get_mut(e[0] + 1)
        {
            *f += 1;
        }
    }
    for k in 1..first.len() {
        let prev = first.get(k - 1).copied().unwrap_or(0);
        if let Some(f) = first.get_mut(k) {
            *f += prev;
        }
    }
    Graph {
        first,
        to: order.iter().map(|&k| nav.edges.get(k).map_or(0, |e| e[1])).collect(),
        cost: order
            .iter()
            .map(|&k| nav.edge_cost.get(k).copied().unwrap_or(0.0))
            .collect(),
        pos: nav.node_pos.clone(),
    }
}

/// `navdata.compare_cells`: per cell of each file, whether the other has the same ground (the same 0.8 m cell; one
/// floor on each side is the same ground, stacked floors pair by height within 4 m). (NavKit's, DICE's.)
#[must_use]
pub fn compare_cells(cand: &NavData, reference: &NavData) -> (Vec<bool>, Vec<bool>) {
    let keyed = |nav: &NavData| -> Vec<i64> {
        nav.cell_ij
            .iter()
            .map(|c| (c[0] + 50_000) * 100_000 + (c[1] + 50_000))
            .collect()
    };
    let (kc, kr) = (keyed(cand), keyed(reference));
    (
        same(&kc, &cand.cell_y, &kr, &reference.cell_y),
        same(&kr, &reference.cell_y, &kc, &cand.cell_y),
    )
}

/// For each (key, y): does the other file have the key, and (one floor each) or a floor within [`STACK_TOL`]?
fn same(keys: &[i64], y: &[f64], okeys: &[i64], oy: &[f64]) -> Vec<bool> {
    let mut mine_n: HashMap<i64, usize> = HashMap::new();
    for &k in keys {
        *mine_n.entry(k).or_default() += 1;
    }
    let mut order: Vec<usize> = (0..okeys.len()).collect();
    order.sort_by(|&a, &b| {
        let (ka, kb) = (okeys.get(a), okeys.get(b));
        ka.cmp(&kb).then_with(|| {
            let (ya, yb) = (oy.get(a).copied().unwrap_or(0.0), oy.get(b).copied().unwrap_or(0.0));
            ya.partial_cmp(&yb).unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    let sk: Vec<i64> = order.iter().map(|&k| okeys.get(k).copied().unwrap_or(0)).collect();
    let sy: Vec<f64> = order.iter().map(|&k| oy.get(k).copied().unwrap_or(0.0)).collect();
    let comp_o: Vec<f64> = sk.iter().zip(&sy).map(|(&k, &h)| k as f64 * 1e5 + (h + 2e4)).collect();
    keys.iter()
        .zip(y)
        .map(|(&key, &h)| {
            let lo = sk.partition_point(|&k| k < key);
            let hi = sk.partition_point(|&k| k <= key);
            let other_n = hi - lo;
            if other_n == 0 {
                return false;
            }
            let mine = mine_n.get(&key).copied().unwrap_or(0);
            let comp_m = key as f64 * 1e5 + (h + 2e4);
            let p = comp_o.partition_point(|&c| c < comp_m);
            let mut best = f64::INFINITY;
            for q in [p.wrapping_sub(1), p] {
                if let (Some(&k), Some(&oyq)) = (sk.get(q), sy.get(q))
                    && k == key
                {
                    best = best.min((oyq - h).abs());
                }
            }
            (other_n == 1 && mine == 1) || best <= STACK_TOL
        })
        .collect()
}
