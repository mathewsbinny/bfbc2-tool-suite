//! A path-data file as NavKit's measures and the map editor's AI workspace read it (`core/bfbc2core/navdata.py`,
//! step for step; moved here from the editor in round OR16 so `navparity`'s ladder ground runs without the editor):
//! its walkable cells on the 0.8 m grid (NavKit's `navdiff.area_cells`, [`crate::parity::area_cells`]; heights from
//! the terrain's height field where a cell lies on it), the areas with their boundaries, the route graph and its
//! islands, ladder links and the ground reached only through them; [`compare_cells`]: which cells of one file the
//! other also has (`navdiff`'s rule).

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "cell indices and counts of a level: far inside f64's exact integers and u32; the Python's names; build is the reference's load step by step"
)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bc2_formats::terrain::Heightfield;
use bc2_formats::{hpd, kymesh};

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
/// Stacked floors pair by height up to this difference (m): `navdiff.STACK_TOL`.
pub const STACK_TOL: f64 = 4.0;
/// Islands under this many nodes are small.
pub const SMALL_ISLAND: usize = 25;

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

/// Why [`build`] refused a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavDataError {
    /// A sector mesh does not read (the reader's error).
    Mesh(String),
    /// A boundary value that is not a finite number.
    NotFinite,
    /// A route edge to no node.
    EdgeToNoNode,
}

/// A parsed path-data file as [`NavData`] (`navdata.load(path)`); `path` is only recorded. `heightfield`: the level's
/// terrain, for cell heights where a cell lies on it.
///
/// # Errors
/// [`NavDataError`]: a sector mesh does not read, a boundary value is not finite, a route edge leads to no node.
pub fn build(path: &Path, f: &hpd::HpdFile<'_>, heightfield: Option<&Heightfield>) -> Result<NavData, NavDataError> {
    let meshes: Vec<kymesh::Mesh> = f
        .sectors
        .iter()
        .map(|s| kymesh::parse(s.mesh))
        .collect::<Result<_, _>>()
        .map_err(|e| NavDataError::Mesh(format!("{e:?}")))?;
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
        return Err(NavDataError::NotFinite);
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
                return Err(NavDataError::EdgeToNoNode);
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
    // the other file's cells sorted by key, then height (np.lexsort is stable)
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
    // composite (key, height) values, sorted: the neighbours of (key, y) are the nearest floors below and above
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
