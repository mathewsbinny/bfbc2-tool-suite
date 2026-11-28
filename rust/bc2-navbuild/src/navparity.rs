//! NavKit's DICE-parity row of one level (`tools\navparity.py`'s `run_level`, round OR16): every measure of the
//! level's candidate path data against DICE's, as the row `navparity.py run` saves and `navregress` / the harness
//! compare - the sector comparison (`navdiff.diff`: [`measures::compare_many`]), the D lines and F cells
//! (`navdf.compare_sectors`: [`measures::df_compare`]), the AI order positions (`navcompare.compare` on
//! `ordercheck.PathData`), the stale reference nodes, the islands, the ladder ground (`navdata`: [`navdata::build`])
//! and the directed measures (`runtime_islands`).
//!
//! **The same row.** Each value is computed as the Python computes it: the same float operations in the same order
//! (`100.0 * a / b`, `a / b * 100`), Python's `round(x, n)` ([`round_to`]), `x ** 2` ([`pymath::sq`]), NumPy 2's
//! float32 arithmetic where the reference's arrays are float32 (the stale test's sample heights), the first of equal
//! nearest candidates in the reference's loop order; the row's keys in the reference's order. Where the reference
//! would raise (an edge out of range, a value that is not finite, a mesh the core does not read, duplicate sector ids
//! whose dict the Python would fold) the answer is `None` and the caller runs the Python, which says what it says.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::indexing_slicing,
    clippy::items_after_statements,
    clippy::option_option,
    clippy::too_many_lines,
    reason = "counts and cell indices of a level as the Python makes them floats; == as Python compares floats; the Python's names (x, y, z, d, g, ...) and its step-by-step functions kept for side-by-side reading; indexes into lists made beside them (each file's edges checked against its nodes first); Some(None) is the reference's 'no Transform', None its error"
)]

use std::collections::{HashMap, HashSet};
use std::path::Path;

use bc2_formats::hpd::HpdFile;

use crate::measures::{self, DiffCfg};
use crate::navdata;
use crate::pyjson::Value;
use crate::pymath::{round_to, sq};
use crate::walk::Samples;

/// A route node's match radius in plan (m): `navparity.NEAR`.
pub const NEAR: f64 = 2.0;
/// ... and in height: `navparity.NEAR_DY`.
pub const NEAR_DY: f64 = 1.0;
/// A reference node with no sampled surface within this of its ground is stale: `navparity.STALE_DY`.
pub const STALE_DY: f32 = 1.0;
/// Route nodes and boundaries sit this far above the ground: `navdiff.Y_OFFSET` / `ordercheck.Y_OFFSET`.
pub const Y_OFFSET: f64 = 0.95;
/// `navdiff`'s module settings.
pub const DIFF: DiffCfg = DiffCfg {
    grid: 0.8,
    y_offset: 0.95,
    stack_tol: 4.0,
    node_xz: 0.05,
    node_y: 0.3,
};
/// `navdf.GRID`.
pub const DF_GRID: f64 = 0.8;
/// `navdf.DY`.
pub const DF_DY: f64 = 1.0;
/// `navdiff.DIST_KEYS`.
pub const DIST_KEYS: [&str; 8] = [
    "nd_005", "nd_010", "nd_025", "nd_050", "nd_100", "nd_200", "nd_400", "nd_far",
];
/// `navparity.DF_KEYS`: the D and F figures a row keeps.
pub const DF_KEYS: [&str; 19] = [
    "df_d_precision",
    "df_d_recall",
    "df_d_recall_near",
    "df_d_recall_shared",
    "df_f_precision",
    "df_f_recall",
    "df_d_precision_n",
    "df_d_recall_n",
    "df_f_precision_n",
    "df_f_recall_n",
    "df_d_precision_d",
    "df_d_recall_d",
    "df_f_precision_d",
    "df_f_recall_d",
    "df_d_dy",
    "df_d_reference",
    "df_d_candidate",
    "df_f_reference",
    "df_f_candidate",
];

type Clip = Option<[f64; 4]>;

fn p64(v: [f32; 3]) -> [f64; 3] {
    v.map(f64::from)
}

fn in_clip(clip: Clip, p: [f64; 3]) -> bool {
    clip.is_none_or(|c| c[0] <= p[0] && p[0] <= c[2] && c[1] <= p[2] && p[2] <= c[3])
}

fn pairs(n: i128) -> i128 {
    n * (n - 1) / 2
}

/// `round(x, 2)`.
fn r2(x: f64) -> Value {
    Value::Float(round_to(x, 2))
}

fn int(n: impl Into<i128>) -> Value {
    Value::Int(n.into())
}

fn count(n: usize) -> Value {
    Value::Int(n as i128)
}

/// `math.floor(x / NEAR)` (`None` for a value that is not finite: the reference raises).
fn cell_of(x: f64) -> Option<i64> {
    let v = (x / NEAR).floor();
    v.is_finite().then_some(v as i64)
}

// ------------------------------------------------------------------------------------- the AI order positions

/// A text file's bytes as `open(path, encoding='utf-8', errors='replace').read()` gives them (universal newlines).
#[must_use]
pub fn universal_text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).replace("\r\n", "\n").replace('\r', "\n")
}

/// One AI order position: (kind, (x, y, z)) (`ordercheck.order_points`' entries without their names).
pub type Point = (String, [f64; 3]);

/// `float(a)` of a Transform value: plain numbers only (`None`: the reference decides).
fn py_float(s: &str) -> Option<f64> {
    let t = s.trim_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() || t.contains('_') || !t.bytes().all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b)) {
        return None;
    }
    t.parse().ok()
}

/// `re.search(r'<complex name="Transform">([^<]*)</complex>', body)`'s values; `Some(None)`: no Transform.
fn transform(body: &str) -> Option<Option<Vec<f64>>> {
    const OPEN: &str = "<complex name=\"Transform\">";
    let mut from = 0;
    while let Some(p) = body.get(from..).and_then(|r| r.find(OPEN)) {
        let s = from + p + OPEN.len();
        let rest = body.get(s..).unwrap_or("");
        let end = rest.find('<').unwrap_or(rest.len());
        if rest.get(end..).is_some_and(|r| r.starts_with("</complex>")) {
            let v: Option<Vec<f64>> = rest.get(..end)?.split('/').map(py_float).collect();
            return Some(Some(v?));
        }
        from = from + p + 1;
    }
    Some(None)
}

/// `ordercheck.order_points`' `pos(body)`.
fn pos(body: &str) -> Option<Option<[f64; 3]>> {
    let Some(v) = transform(body)? else {
        return Some(None);
    };
    if v.len() < 15 || v.iter().any(|x| !x.is_finite()) {
        return None; // an IndexError or a NaN / infinity: the reference's
    }
    let far = v[12..15].iter().any(|c| c.abs() > 1e-3);
    Some(far.then(|| [v[12], v[13], v[14]]))
}

fn is_guid(s: &str) -> bool {
    s.len() == 36
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-')
}

/// `re.search(r'<field name="Name">([^<]*)</field>', body)` exists (the names are not measured).
fn ref_guids(body: &str) -> Vec<&str> {
    // re.findall(r'ref="([0-9a-f-]{36})"', body)
    let mut out = Vec::new();
    let b = body.as_bytes();
    let mut at = 0;
    while let Some(p) = body.get(at..).and_then(|r| r.find("ref=\"")) {
        let s = at + p + 5;
        if let Some(g) = body.get(s..s + 36)
            && is_guid(g)
            && b.get(s + 36) == Some(&b'"')
        {
            out.push(g);
            at = s + 37;
            continue;
        }
        at = at + p + 1;
    }
    out
}

/// `ordercheck.order_points(xml)` on the level partition's text (read as `open(path, encoding='utf-8',
/// errors='replace')` reads it): the `AreaOrder` / `PatrolOrder` / `InterludeOrder` / `FireAtAreaOrder` positions and the
/// patrol waypoints, one per (kind, x and z to 0.1 m). `None`: left to the reference.
#[must_use]
pub fn order_points(x: &str) -> Option<Vec<Point>> {
    Some(order_points_named(x)?.into_iter().map(|(k, _n, p)| (k, p)).collect())
}

/// `re.search(r'<field name="Name">([^<]*)</field>', body)`'s text, or `''`.
fn order_name(body: &str) -> String {
    const OPEN: &str = "<field name=\"Name\">";
    let mut from = 0;
    while let Some(p) = body.get(from..).and_then(|r| r.find(OPEN)) {
        let s = from + p + OPEN.len();
        let rest = body.get(s..).unwrap_or("");
        let end = rest.find('<').unwrap_or(rest.len());
        if rest.get(end..).is_some_and(|r| r.starts_with("</field>")) {
            return rest.get(..end).unwrap_or("").to_owned();
        }
        from = from + p + 1;
    }
    String::new()
}

/// [`order_points`] with each order's `Name` (the waypoints carry their patrol order's): `ordercheck.order_points`'
/// (kind, name, position) entries, for the harness (round PX1).
#[must_use]
pub fn order_points_named(x: &str) -> Option<Vec<(String, String, [f64; 3])>> {
    let mut order: Vec<String> = Vec::new();
    let mut inst: HashMap<String, (&str, &str)> = HashMap::new();
    for (typ, guid, body) in bc2_formats::xmlinst::instances(x, None)? {
        let g = guid.to_lowercase();
        if !inst.contains_key(&g) {
            order.push(g.clone());
        }
        inst.insert(g, (typ, body));
    }
    let mut pts: Vec<(String, String, [f64; 3])> = Vec::new();
    for g0 in &order {
        let (typ, body) = inst[g0];
        let short = typ.rsplit('.').next().unwrap_or("");
        if !matches!(
            short,
            "AreaOrderEntityData" | "PatrolOrderEntityData" | "InterludeOrderEntityData" | "FireAtAreaOrderEntityData"
        ) {
            continue;
        }
        let name = order_name(body);
        if let Some(p) = pos(body)? {
            pts.push((short.replace("EntityData", ""), name.clone(), p));
        }
        if short == "PatrolOrderEntityData" {
            for r in ref_guids(body) {
                let mut seen: HashSet<String> = HashSet::new();
                let mut g = r.to_lowercase();
                while let Some(&(t, b)) = inst.get(&g) {
                    if seen.contains(&g) || !t.ends_with("AreaGeometryEntityData") {
                        break;
                    }
                    seen.insert(g.clone());
                    if let Some(q) = pos(b)? {
                        pts.push(("PatrolWaypoint".to_owned(), name.clone(), q));
                    }
                    g = match bc2_formats::xmlinst::field_ref(b, "Next")? {
                        Some(n) if !n.is_empty() && is_guid(n) => n.to_lowercase(),
                        _ => String::new(),
                    };
                }
            }
        }
    }
    // unique by (kind, round(x, 1), round(z, 1)); -0.0 and 0.0 are one key in Python
    let key = |v: f64| {
        let r = round_to(v, 1);
        if r == 0.0 { 0 } else { r.to_bits() }
    };
    let mut seen: HashSet<(String, u64, u64)> = HashSet::new();
    let mut out = Vec::new();
    for (k, n, p) in pts {
        if seen.insert((k.clone(), key(p[0]), key(p[2]))) {
            out.push((k, n, p));
        }
    }
    Some(out)
}

// ------------------------------------------------------------------------------------- ordercheck.PathData

/// `ordercheck.PathData(path, clip, drop)`'s route graph: every sector's nodes in order (a border node once per
/// sector, as the reference lists them), each node id's group and the groups' sizes (node ids per group).
struct PathGraph {
    nodes: Vec<(u32, [f64; 3])>,
    group: HashMap<u32, usize>,
    group_size: Vec<usize>,
    /// The nodes' indices by 15 m plan cell (`nearest_group`'s reach).
    cells: HashMap<(i64, i64), Vec<usize>>,
}

/// `nearest_group`'s reach (m).
const GROUP_REACH: f64 = 15.0;

fn reach_cell(x: f64) -> i64 {
    (x / GROUP_REACH).floor() as i64
}

impl PathGraph {
    fn new(f: &HpdFile<'_>, clip: Clip, drop: Option<&HashSet<u32>>) -> Option<Self> {
        let inside = |id: u32, p: [f64; 3]| drop.is_none_or(|d| !d.contains(&id)) && in_clip(clip, p);
        let mut index: HashMap<u32, usize> = HashMap::new();
        let mut parent: Vec<usize> = Vec::new();
        let mut at = |id: u32, parent: &mut Vec<usize>| -> usize {
            *index.entry(id).or_insert_with(|| {
                parent.push(parent.len());
                parent.len() - 1
            })
        };
        fn find(parent: &mut [usize], mut a: usize) -> usize {
            while parent[a] != a {
                parent[a] = parent[parent[a]];
                a = parent[a];
            }
            a
        }
        let mut nodes = Vec::new();
        for s in &f.sectors {
            for e in &s.edges {
                let na = s.nodes.get(e.src as usize)?;
                let nb = s.nodes.get(e.dst as usize)?;
                if inside(na.id, p64(na.pos)) && inside(nb.id, p64(nb.pos)) {
                    let a = at(na.id, &mut parent);
                    let b = at(nb.id, &mut parent);
                    let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                    parent[ra] = rb;
                }
            }
            for n in &s.nodes {
                let p = p64(n.pos);
                if inside(n.id, p) {
                    nodes.push((n.id, p));
                    at(n.id, &mut parent);
                }
            }
        }
        let mut root_group: HashMap<usize, usize> = HashMap::new();
        let mut group = HashMap::new();
        let mut group_size: Vec<usize> = Vec::new();
        for &(id, _) in &nodes {
            if group.contains_key(&id) {
                continue;
            }
            let r = find(&mut parent, index[&id]);
            let g = *root_group.entry(r).or_insert_with(|| {
                group_size.push(0);
                group_size.len() - 1
            });
            group_size[g] += 1;
            group.insert(id, g);
        }
        if nodes.iter().any(|(_, p)| p.iter().any(|v| !v.is_finite())) {
            return None; // a NaN node: np.argmin's and math.floor's own ways
        }
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (k, (_, p)) in nodes.iter().enumerate() {
            cells.entry((reach_cell(p[0]), reach_cell(p[2]))).or_default().push(k);
        }
        Some(PathGraph {
            nodes,
            group,
            group_size,
            cells,
        })
    }

    /// `nearest_group(p)`: (group, its size) of the nearest node within 15 m in plan and 4 m in height.
    fn nearest_group(&self, p: [f64; 3]) -> Option<(usize, usize)> {
        if self.nodes.is_empty() {
            return None;
        }
        // np.argmin over every node (the first of the least; nodes out of height at 1e9): only a node within 15 m
        // can be the answer, and every such node is in the point's 15 m cell or a neighbour - the least of those,
        // the first by index on a tie (no position is NaN: PathGraph::new)
        let (cx, cz) = (reach_cell(p[0]), reach_cell(p[2]));
        let mut best: Option<(usize, f64)> = None;
        for dx in -1..=1 {
            for dz in -1..=1 {
                for &k in self.cells.get(&(cx + dx, cz + dz)).map_or(&[][..], Vec::as_slice) {
                    let q = self.nodes[k].1;
                    if (q[1] - Y_OFFSET - p[1]).abs() > 4.0 {
                        continue;
                    }
                    let d = (q[0] - p[0]).hypot(q[2] - p[2]);
                    if d <= GROUP_REACH && best.is_none_or(|b| d < b.1 || (d == b.1 && k < b.0)) {
                        best = Some((k, d));
                    }
                }
            }
        }
        let best = best?;
        let g = self.group[&self.nodes[best.0].0];
        Some((g, self.group_size[g]))
    }

    fn largest(&self) -> usize {
        self.group_size.iter().copied().max().unwrap_or(0)
    }
}

/// `navcompare.compare`'s figures the row keeps: coverage %, pairwise %, main network (reference, candidate).
fn meshes<'a>(f: &HpdFile<'a>) -> Vec<&'a [u8]> {
    f.sectors.iter().map(|s| s.mesh).collect()
}

fn navcompare(
    points: &[Point],
    rf: &HpdFile<'_>,
    cf: &HpdFile<'_>,
    rg: &PathGraph,
    cg: &PathGraph,
) -> Option<(f64, f64, usize, usize)> {
    let (ra, ca) = rayon::join(
        || measures::order_areas(&meshes(rf), Y_OFFSET),
        || measures::order_areas(&meshes(cf), Y_OFFSET),
    );
    let (ra, ca) = (ra?, ca?);
    if points.iter().any(|(_, p)| p.iter().any(|v| !v.is_finite())) {
        return None;
    }
    let on_ref: Vec<bool> = points
        .iter()
        .map(|(_, p)| measures::on_area(&ra, (p[0], p[1], p[2]), 2.5))
        .collect();
    let on_cand: Vec<bool> = points
        .iter()
        .map(|(_, p)| measures::on_area(&ca, (p[0], p[1], p[2]), 2.5))
        .collect();
    let group = |g: &PathGraph, on: &[bool]| -> Vec<Option<usize>> {
        points
            .iter()
            .zip(on)
            .map(|((_, p), &o)| if o { g.nearest_group(*p).map(|x| x.0) } else { None })
            .collect()
    };
    let (gr, gc) = (group(rg, &on_ref), group(cg, &on_cand));
    let both = on_ref.iter().zip(&on_cand).filter(|(a, b)| **a && **b).count();
    let idx: Vec<usize> = (0..points.len()).filter(|&i| gr[i].is_some()).collect();
    let (mut npairs, mut connected) = (0usize, 0usize);
    for a in 0..idx.len() {
        for b in a + 1..idx.len() {
            let (x, y) = (idx[a], idx[b]);
            if gr[x] == gr[y] {
                npairs += 1;
                if gc[x].is_some() && gc[x] == gc[y] {
                    connected += 1;
                }
            }
        }
    }
    let main = |g: &PathGraph| {
        let largest = g.largest() as f64;
        points
            .iter()
            .filter(|(_, p)| {
                g.nearest_group(*p)
                    .is_some_and(|(_, s)| s > 0 && s as f64 >= 0.25 * largest)
            })
            .count()
    };
    let on = on_ref.iter().filter(|&&o| o).count();
    Some((
        round_to(both as f64 / on.max(1) as f64 * 100.0, 1),
        round_to(connected as f64 / npairs.max(1) as f64 * 100.0, 1),
        main(rg),
        main(cg),
    ))
}

// ------------------------------------------------------------------------------------- islands

/// The nearest candidate node of each reference node within [`NEAR`] / [`NEAR_DY`]: for each reference entry the
/// index of its partner in `cand` (the first of equal distances in the reference's loop order).
fn near_pairs(reference: &[(u32, [f64; 3])], cand: &[(u32, [f64; 3])]) -> Option<Vec<Option<usize>>> {
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (k, (_, p)) in cand.iter().enumerate() {
        grid.entry((cell_of(p[0])?, cell_of(p[2])?)).or_default().push(k);
    }
    let mut out = Vec::with_capacity(reference.len());
    for (_, p) in reference {
        let (gx, gz) = (cell_of(p[0])?, cell_of(p[2])?);
        let mut best: Option<(usize, f64)> = None;
        for dx in -1..=1 {
            for dz in -1..=1 {
                for &k in grid.get(&(gx + dx, gz + dz)).map_or(&[][..], Vec::as_slice) {
                    let q = cand[k].1;
                    if (q[1] - p[1]).abs() > NEAR_DY {
                        continue;
                    }
                    let d = sq(q[0] - p[0]) + sq(q[2] - p[2]);
                    if d <= NEAR * NEAR && best.is_none_or(|b| d < b.1) {
                        best = Some((k, d));
                    }
                }
            }
        }
        out.push(best.map(|b| b.0));
    }
    Some(out)
}

/// `navparity.islands(reference, candidate, clip, drop)`.
fn islands(rg: &PathGraph, cg: &PathGraph) -> Option<Vec<(&'static str, Value)>> {
    let near = near_pairs(&rg.nodes, &cg.nodes)?;
    let mut table: HashMap<(usize, usize), i128> = HashMap::new();
    let mut matched = 0usize;
    for ((nid, _), best) in rg.nodes.iter().zip(&near) {
        if let Some(k) = best {
            matched += 1;
            *table.entry((rg.group[nid], cg.group[&cg.nodes[*k].0])).or_default() += 1;
        }
    }
    let (mut by_ref, mut by_cand): (HashMap<usize, i128>, HashMap<usize, i128>) = (HashMap::new(), HashMap::new());
    #[allow(clippy::iter_over_hash_type, reason = "sums: the order does not matter")]
    for (&(gr, gc), &n) in &table {
        *by_ref.entry(gr).or_default() += n;
        *by_cand.entry(gc).or_default() += n;
    }
    let both: i128 = table.values().map(|&n| pairs(n)).sum();
    let ref_pairs: i128 = by_ref.values().map(|&n| pairs(n)).sum();
    let cand_pairs: i128 = by_cand.values().map(|&n| pairs(n)).sum();
    let large = |g: &PathGraph| g.group_size.iter().filter(|&&n| n >= 25).count();
    Some(vec![
        ("reference", count(rg.group_size.len())),
        ("candidate", count(cg.group_size.len())),
        ("large_reference", count(large(rg))),
        ("large_candidate", count(large(cg))),
        ("nodes_near", r2(100.0 * matched as f64 / rg.nodes.len().max(1) as f64)),
        ("connectivity", r2(100.0 * both as f64 / ref_pairs.max(1) as f64)),
        (
            "over_connection",
            r2(100.0 * (cand_pairs - both) as f64 / cand_pairs.max(1) as f64),
        ),
    ])
}

/// Each masked node id's component, the nodes (masked id, position), the strong and the weak pairs.
type Components = (HashMap<u32, usize>, Vec<(u32, [f64; 3])>, i128, i128);

/// `navparity.runtime_components(path, clip, drop)`: each masked node id's strongly connected component, the nodes
/// (masked id, position) in first-seen order, the strong and the weak pairs.
fn runtime_components(f: &HpdFile<'_>, clip: Clip, drop: Option<&HashSet<u32>>) -> Option<Components> {
    let dropped: HashSet<u32> = drop.map_or_else(HashSet::new, |d| d.iter().map(|x| x & 0x7FFF_FFFF).collect());
    let inside = |id: u32, p: [f64; 3]| !dropped.contains(&(id & 0x7FFF_FFFF)) && in_clip(clip, p);
    let mut index: HashMap<u32, usize> = HashMap::new();
    let mut nodes = Vec::new();
    for s in &f.sectors {
        for n in &s.nodes {
            let m = n.id & 0x7FFF_FFFF;
            if inside(n.id, p64(n.pos)) && !index.contains_key(&m) {
                index.insert(m, index.len());
                nodes.push((m, p64(n.pos)));
            }
        }
    }
    let owned: HashSet<u32> = f
        .sectors
        .iter()
        .flat_map(|s| &s.nodes)
        .filter(|n| n.id & 0x8000_0000 == 0 || n.c & 0x10000 == 0)
        .map(|n| n.id)
        .collect();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); index.len()];
    for s in &f.sectors {
        for e in &s.edges {
            let a = s.nodes.get(e.src as usize)?;
            let b = s.nodes.get(e.dst as usize)?;
            if !owned.contains(&b.id) {
                continue; // into a border node with no owner copy: dropped (0x0105C8C0)
            }
            if let (Some(&ia), Some(&ib)) = (index.get(&(a.id & 0x7FFF_FFFF)), index.get(&(b.id & 0x7FFF_FFFF)))
                && inside(a.id, p64(a.pos))
                && inside(b.id, p64(b.pos))
            {
                adj[ia].push(ib);
            }
        }
    }
    let comp = tarjan(&adj);
    let mut parent: Vec<usize> = (0..adj.len()).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for (src, out) in adj.iter().enumerate() {
        for &dst in out {
            let (ra, rb) = (find(&mut parent, src), find(&mut parent, dst));
            if ra != rb {
                parent[ra] = rb;
            }
        }
    }
    let sizes = |labels: &[usize]| -> i128 {
        let mut c: HashMap<usize, i128> = HashMap::new();
        for &l in labels {
            *c.entry(l).or_default() += 1;
        }
        c.values().map(|&n| pairs(n)).sum()
    };
    let weak_labels: Vec<usize> = (0..adj.len()).map(|x| find(&mut parent, x)).collect();
    let (strong, weak) = (sizes(&comp), sizes(&weak_labels));
    let by_id = nodes.iter().enumerate().map(|(k, (m, _))| (*m, comp[k])).collect();
    Some((by_id, nodes, strong, weak))
}

/// `navparity._tarjan`: strongly connected components (Tarjan's, iterative), a component number per node.
fn tarjan(adj: &[Vec<usize>]) -> Vec<usize> {
    let n = adj.len();
    let (mut index, mut low, mut comp) = (vec![usize::MAX; n], vec![0usize; n], vec![usize::MAX; n]);
    let mut on = vec![false; n];
    let mut stack: Vec<usize> = Vec::new();
    let (mut nxt, mut ncomp) = (0usize, 0usize);
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        index[root] = nxt;
        low[root] = nxt;
        nxt += 1;
        stack.push(root);
        on[root] = true;
        let mut call: Vec<(usize, usize)> = vec![(root, 0)];
        while let Some(&(v, i)) = call.last() {
            if i < adj[v].len() {
                if let Some(top) = call.last_mut() {
                    top.1 = i + 1;
                }
                let w = adj[v][i];
                if index[w] == usize::MAX {
                    index[w] = nxt;
                    low[w] = nxt;
                    nxt += 1;
                    stack.push(w);
                    on[w] = true;
                    call.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            call.pop();
            if let Some(&(u, _)) = call.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                while let Some(w) = stack.pop() {
                    on[w] = false;
                    comp[w] = ncomp;
                    if w == v {
                        break;
                    }
                }
                ncomp += 1;
            }
        }
    }
    comp
}

/// `navparity.runtime_islands(reference, candidate, clip, drop)`.
fn runtime_islands(
    rf: &HpdFile<'_>,
    cf: &HpdFile<'_>,
    clip: Clip,
    drop: Option<&HashSet<u32>>,
) -> Option<Vec<(&'static str, Value)>> {
    let (r, c) = rayon::join(
        || runtime_components(rf, clip, drop),
        || runtime_components(cf, None, None),
    );
    let ((rc, rnodes, rs, rw), (cc, cnodes, cs, cw)) = (r?, c?);
    let near = near_pairs(&rnodes, &cnodes)?;
    let mut table: HashMap<(usize, usize), i128> = HashMap::new();
    for ((nid, _), best) in rnodes.iter().zip(&near) {
        if let Some(k) = best {
            *table.entry((rc[nid], cc[&cnodes[*k].0])).or_default() += 1;
        }
    }
    let mut by_ref: HashMap<usize, i128> = HashMap::new();
    #[allow(clippy::iter_over_hash_type, reason = "sums: the order does not matter")]
    for (&(gr, _), &n) in &table {
        *by_ref.entry(gr).or_default() += n;
    }
    let both: i128 = table.values().map(|&n| pairs(n)).sum();
    let ref_pairs: i128 = by_ref.values().map(|&n| pairs(n)).sum();
    Some(vec![
        (
            "runtime_connectivity",
            r2(100.0 * both as f64 / ref_pairs.max(1) as f64),
        ),
        ("strong_share", r2(100.0 * cs as f64 / cw.max(1) as f64)),
        ("strong_share_reference", r2(100.0 * rs as f64 / rw.max(1) as f64)),
    ])
}

// ------------------------------------------------------------------------------------- stale nodes, ladder ground

/// `navparity.stale_nodes`: the ids of the reference's route nodes with no sampled surface within [`STALE_DY`] of
/// their ground (the column and its neighbours), on NavKit's 0.8 m samples of the level.
fn stale_nodes(s: &Samples, f: &HpdFile<'_>, clip: Clip) -> Option<HashSet<u32>> {
    let (nx, nz) = (s.nx as i64, s.nz as i64);
    let mut out = HashSet::new();
    for sec in &f.sectors {
        for n in &sec.nodes {
            let [x, y, z] = p64(n.pos);
            if clip.is_some() && !in_clip(clip, [x, y, z]) {
                continue;
            }
            let (fi, fj) = (
                ((x - s.min_x) / s.pitch).round_ties_even(),
                ((z - s.min_z) / s.pitch).round_ties_even(),
            );
            if !fi.is_finite() || !fj.is_finite() {
                return None; // int(round(nan)) raises
            }
            let (i, j) = (fi as i64, fj as i64);
            if !(1 <= i && i < nx - 1 && 1 <= j && j < nz - 1) {
                continue;
            }
            let g = y - 0.95;
            let mut ok = false;
            for dj in [-1i64, 0, 1] {
                let c0 = ((j + dj) * nx + i) as usize;
                let (a, b) = (*s.start.get(c0 - 1)?, *s.start.get(c0 + 2)?);
                if b > a {
                    let ys = s.y.get(a..b)?;
                    // np.min(np.abs(s.y[a:b] - g)) <= STALE_DY: float32 arithmetic for float32 heights (NEP 50:
                    // the Python float g meets a float32 array as float32); a NaN makes the minimum NaN
                    let hit = if s.y_f32 {
                        let g32 = g as f32;
                        let d: Vec<f32> = ys.iter().map(|&v| ((v as f32) - g32).abs()).collect();
                        !d.iter().any(|v| v.is_nan()) && d.iter().any(|&v| v <= STALE_DY)
                    } else {
                        let d: Vec<f64> = ys.iter().map(|&v| (v - g).abs()).collect();
                        !d.iter().any(|v| v.is_nan()) && d.iter().any(|&v| v <= f64::from(STALE_DY))
                    };
                    if hit {
                        ok = true;
                        break;
                    }
                }
            }
            if !ok {
                out.insert(n.id);
            }
        }
    }
    Some(out)
}

/// `navparity.ladder_ground`: (percent of the reference's cells, cells the reference lacks, cells).
fn ladder_ground(rf: &HpdFile<'_>, cf: &HpdFile<'_>, reference_cells: i64) -> Option<(f64, usize, usize)> {
    let cn = navdata::build(Path::new(""), cf, None).ok()?;
    if cn.cell_area.is_empty() || !cn.areas.iter().any(|a| a.ladder) {
        return Some((0.0, 0, 0));
    }
    let rn = navdata::build(Path::new(""), rf, None).ok()?;
    let (same_c, _) = navdata::compare_cells(&cn, &rn);
    let lad = cn.ladder_cells();
    let cells = lad.iter().filter(|&&l| l).count();
    let extra = lad.iter().zip(&same_c).filter(|(l, s)| **l && !**s).count();
    Some((
        round_to(100.0 * cells as f64 / reference_cells.max(1) as f64, 2),
        extra,
        cells,
    ))
}

// ------------------------------------------------------------------------------------- navdiff.diff, navdf

fn graph_of(s: &bc2_formats::hpd::Sector<'_>) -> measures::Graph {
    measures::Graph {
        nodes: s
            .nodes
            .iter()
            .map(|n| {
                let p = p64(n.pos);
                (p[0], p[1], p[2])
            })
            .collect(),
        edges: s
            .edges
            .iter()
            .map(|e| (e.src as usize, e.dst as usize, e.tag))
            .collect(),
    }
}

/// `navdiff.pct(a, b)`.
fn pct(a: i64, b: i64) -> f64 {
    if b == 0 { 100.0 } else { 100.0 * a as f64 / b as f64 }
}

/// `navdf.pct(a, b)`.
fn df_pct(a: i64, b: i64) -> Value {
    if b == 0 {
        Value::Float(100.0)
    } else {
        r2(100.0 * a as f64 / b as f64)
    }
}

/// `navdiff.diff`'s totals: the summed counts of every common sector's comparison and the sectors only one file has.
struct Diff {
    tot: HashMap<&'static str, i64>,
    sectors: (usize, usize, usize, usize),
}

impl Diff {
    fn get(&self, k: &str) -> i64 {
        self.tot.get(k).copied().unwrap_or(0)
    }
}

fn sector_ids_unique(f: &HpdFile<'_>) -> bool {
    let mut seen = HashSet::new();
    f.sectors.iter().all(|s| seen.insert(s.id))
}

fn diff(rf: &HpdFile<'_>, cf: &HpdFile<'_>, clip: Clip) -> Option<Diff> {
    use rayon::prelude::*;
    let rids: HashSet<u32> = rf.sectors.iter().map(|s| s.id).collect();
    let cids: HashSet<u32> = cf.sectors.iter().map(|s| s.id).collect();
    let mut common: Vec<u32> = rids.intersection(&cids).copied().collect();
    let mut only_r: Vec<u32> = rids.difference(&cids).copied().collect();
    let mut only_c: Vec<u32> = cids.difference(&rids).copied().collect();
    common.sort_unstable();
    only_r.sort_unstable();
    only_c.sort_unstable();
    let at =
        |f: &HpdFile<'_>| -> HashMap<u32, usize> { f.sectors.iter().enumerate().map(|(k, s)| (s.id, k)).collect() };
    let (ra, ca) = (at(rf), at(cf));
    let load = |f: &HpdFile<'_>, at: &HashMap<u32, usize>, ids: &[u32], clip: Clip| -> Option<Vec<measures::Sector>> {
        ids.par_iter()
            .map(|id| {
                let s = f.sectors.get(*at.get(id)?)?;
                measures::Sector::new(s.mesh, graph_of(s), &DIFF, clip)
            })
            .collect()
    };
    let (rc, cc) = (load(rf, &ra, &common, clip)?, load(cf, &ca, &common, None)?);
    let (ro, co) = (load(rf, &ra, &only_r, clip)?, load(cf, &ca, &only_c, None)?);
    let pairs: Vec<(&measures::Sector, &measures::Sector)> = rc.iter().zip(&cc).collect();
    let rows = measures::compare_many(&pairs, &DIFF)?;
    let mut tot: HashMap<&'static str, i64> = HashMap::new();
    for r in &rows {
        for &(k, v) in &r.counts {
            *tot.entry(k).or_default() += v;
        }
    }
    for (s, id) in ro.iter().zip(&only_r) {
        let hs = rf.sectors.get(*ra.get(id)?)?;
        *tot.entry("cells_ref").or_default() += s.cell_count() as i64;
        *tot.entry("areas_ref").or_default() += s.area_count() as i64;
        *tot.entry("nodes_ref").or_default() += hs.nodes.len() as i64;
        *tot.entry("nd_far").or_default() += hs.nodes.len() as i64; // no NavKit node of the sector at all
        *tot.entry("edges_ref").or_default() += hs.edges.len() as i64;
    }
    for s in &co {
        *tot.entry("cells_cand").or_default() += s.cell_count() as i64;
    }
    Some(Diff {
        tot,
        sectors: (rf.sectors.len(), cf.sectors.len(), only_r.len(), only_c.len()),
    })
}

/// `navdf.compare_sectors(R, C, clip)`'s figures the row keeps (`DF_KEYS`, in the reference's dict order).
fn df(rf: &HpdFile<'_>, cf: &HpdFile<'_>, clip: Clip) -> Option<Vec<(String, Value)>> {
    let r: Vec<&[u8]> = rf.sectors.iter().map(|s| s.mesh).collect();
    let c: Vec<&[u8]> = cf.sectors.iter().map(|s| s.mesh).collect();
    let ((fr, fc), ground) = rayon::join(
        || rayon::join(|| measures::df_features(&r, clip), || measures::df_features(&c, None)),
        || measures::ground_of(&c, DIFF.grid, DIFF.y_offset),
    );
    let fig = measures::df_compare(&fr?, &fc?, Some(&ground?), DF_GRID, DF_DY)?;
    let mut row: Vec<(String, Value)> = Vec::new();
    for (cls, k) in ["", "n", "d"].iter().zip(&fig.classes) {
        let suf = if cls.is_empty() {
            String::new()
        } else {
            format!("_{cls}")
        };
        let [nr, nc, hit, near] = k.d;
        let [fr, fc, fhit] = k.f;
        row.push((format!("df_d_precision{suf}"), df_pct(hit, nc)));
        row.push((format!("df_d_recall{suf}"), df_pct(hit, nr)));
        row.push((format!("df_d_recall_near{suf}"), df_pct(near, nr)));
        row.push((format!("df_f_precision{suf}"), df_pct(fhit, fc)));
        row.push((format!("df_f_recall{suf}"), df_pct(fhit, fr)));
        if cls.is_empty() {
            row.push((
                "df_d_dy".to_owned(),
                fig.median_dy.map_or(Value::Null, |m| Value::Float(round_to(m, 3))),
            ));
            let (a, b) = fig.shared?;
            row.push(("df_d_recall_shared".to_owned(), df_pct(a, b)));
        }
    }
    for (side, k) in [("reference", fig.counts[0]), ("candidate", fig.counts[1])] {
        row.push((format!("df_d_{side}"), int(k[0] + k[1])));
        row.push((format!("df_f_{side}"), int(k[2] + k[3])));
        row.push((format!("df_d_{side}_n"), int(k[0])));
        row.push((format!("df_d_{side}_d"), int(k[1])));
        row.push((format!("df_f_{side}_n"), int(k[2])));
        row.push((format!("df_f_{side}_d"), int(k[3])));
    }
    row.retain(|(k, _)| DF_KEYS.contains(&k.as_str()));
    Some(row)
}

// ------------------------------------------------------------------------------------- the row

/// What a level's row is measured from.
pub struct LevelInputs<'a> {
    /// DICE's path data (the earliest kept original).
    pub reference: &'a HpdFile<'a>,
    /// The candidate's.
    pub candidate: &'a HpdFile<'a>,
    /// The level's AI order positions (`ordercheck.order_points`).
    pub points: &'a [Point],
    /// The level's terrain bounds (minX, minZ, maxX, maxZ): the reference is clipped to them.
    pub clip: Clip,
    /// NavKit's 0.8 m samples of the level (`work\navsample\<level>_navkit.bin` or `_full.bin`), for the stale test.
    pub samples: Option<&'a Samples>,
}

/// `navparity.run_level`'s row from `stale_reference_nodes` on (the caller puts `level`, `candidate`,
/// `candidate_sha1` and `reference_clip` first), and the figures its log line shows. `None`: the reference runs.
#[must_use]
pub fn level_row(inp: &LevelInputs<'_>) -> Option<Vec<(String, Value)>> {
    let (rf, cf, clip) = (inp.reference, inp.candidate, inp.clip);
    if !sector_ids_unique(rf) || !sector_ids_unique(cf) {
        return None; // navdiff.load's dict by sector id would keep the last of two
    }
    let ((d, dfrow), stale) = rayon::join(
        || rayon::join(|| diff(rf, cf, clip), || df(rf, cf, clip)),
        || match inp.samples {
            Some(s) => stale_nodes(s, rf, clip),
            None => Some(HashSet::new()),
        },
    );
    let (d, dfrow, stale) = (d?, dfrow?, stale?);
    let drop = Some(&stale);
    let ((rg_clip, rg, cg), directed) = rayon::join(
        || {
            (
                PathGraph::new(rf, clip, drop),
                PathGraph::new(rf, None, None),
                PathGraph::new(cf, None, None),
            )
        },
        || runtime_islands(rf, cf, clip, drop),
    );
    let (rg_clip, rg, cg, directed) = (rg_clip?, rg?, cg?, directed?);
    let cells_ref = d.get("cells_ref");
    let ((isl, ai), lad) = rayon::join(
        || rayon::join(|| islands(&rg_clip, &cg), || navcompare(inp.points, rf, cf, &rg, &cg)),
        || ladder_ground(rf, cf, cells_ref),
    );
    let (isl, (coverage, pairwise, main_r, main_c), lad) = (isl?, ai?, lad?);
    let isl = |k: &str| {
        isl.iter()
            .find(|(n, _)| *n == k)
            .map_or(Value::Null, |(_, v)| v.clone())
    };
    let t = |k: &str| d.get(k);
    let only_candidate = t("cells_cand") - t("cells_same");
    let mut row: Vec<(String, Value)> = Vec::new();
    let mut put = |k: &str, v: Value| row.push((k.to_owned(), v));
    put("stale_reference_nodes", count(stale.len()));
    put("sectors_reference", count(d.sectors.0));
    put("sectors_candidate", count(d.sectors.1));
    put("sectors_missing", count(d.sectors.2));
    put("sectors_extra", count(d.sectors.3));
    put("ground", r2(pct(t("cells_same"), cells_ref)));
    put(
        "extra_ground",
        r2(100.0 * (only_candidate - lad.1 as i64).max(0) as f64 / cells_ref.max(1) as f64),
    );
    put("ladder_ground", Value::Float(lad.0));
    put("areas_same", r2(pct(t("areas_same"), t("areas_ref"))));
    put("areas_reference", int(t("areas_ref")));
    put("areas_candidate", int(t("areas_cand")));
    put("detailed_reference", int(t("detailed_ref")));
    put("detailed_candidate", int(t("detailed_cand")));
    put("outline", r2(pct(t("outline_same"), t("areas_same"))));
    put("portals", r2(pct(t("portals_same"), t("areas_same"))));
    put("borders", r2(pct(t("borders_same"), t("areas_same"))));
    put("nodes_same", r2(pct(t("nodes_same"), t("nodes_ref"))));
    put("edges_same", r2(pct(t("edges_same"), t("edges_ref"))));
    put("costs", r2(pct(t("costs_same"), t("edges_same"))));
    put("nodes_paired", r2(pct(t("nodes_paired"), t("nodes_ref"))));
    put("edges_paired", r2(pct(t("edges_paired"), t("edges_ref"))));
    put("nodes_paired_candidate", r2(pct(t("nodes_paired"), t("nodes_cand"))));
    put("nodes_reference", int(t("nodes_ref")));
    put("nodes_candidate", int(t("nodes_cand")));
    put("costs_paired", r2(pct(t("costs_paired"), t("edges_ref"))));
    put(
        "node_distance",
        Value::Dict(
            DIST_KEYS
                .iter()
                .map(|k| ((*k).to_owned(), r2(pct(t(k), t("nodes_ref")))))
                .collect(),
        ),
    );
    put("islands_reference", isl("reference"));
    put("islands_candidate", isl("candidate"));
    put("large_islands_reference", isl("large_reference"));
    put("large_islands_candidate", isl("large_candidate"));
    put("nodes_near", isl("nodes_near"));
    put("connectivity", isl("connectivity"));
    put("over_connection", isl("over_connection"));
    put("ai_coverage", Value::Float(coverage));
    put("ai_pairwise", Value::Float(pairwise));
    put("ai_main_reference", count(main_r));
    put("ai_main_candidate", count(main_c));
    for (k, v) in directed {
        put(k, v);
    }
    row.extend(dfrow);
    Some(row)
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing, reason = "a test")]
mod tests {
    use super::*;

    #[test]
    fn tarjan_components() {
        // 0 -> 1 -> 2 -> 0, 2 -> 3, 3 alone; 4 -> 4
        let adj = vec![vec![1], vec![2], vec![0, 3], vec![], vec![4]];
        let c = tarjan(&adj);
        assert_eq!(c[0], c[1]);
        assert_eq!(c[1], c[2]);
        assert_ne!(c[2], c[3]);
        assert_ne!(c[3], c[4]);
        // components numbered as they close: 3 first, then {0, 1, 2}, then 4
        assert_eq!(c, vec![1, 1, 1, 0, 2]);
    }

    #[test]
    fn order_points_dedup_and_waypoints() {
        let t = |x: f64| format!("<complex name=\"Transform\">1/0/0/0/0/1/0/0/0/0/1/0/{x}/2/3/1</complex>");
        let xml = format!(
            "<instance guid=\"A\" type=\"Entity.AreaOrderEntityData\">{}</instance>\
             <instance guid=\"b\" type=\"Entity.AreaOrderEntityData\">{}</instance>\
             <instance guid=\"c\" type=\"Entity.PatrolOrderEntityData\"><field name=\"Points\" \
             ref=\"00000000-0000-0000-0000-000000000001\"/></instance>\
             <instance guid=\"00000000-0000-0000-0000-000000000001\" type=\"Entity.AreaGeometryEntityData\">{}\
             <field name=\"Next\" ref=\"00000000-0000-0000-0000-000000000001\"/></instance>",
            t(10.0),
            t(10.04),
            t(5.0)
        );
        let p = order_points(&xml).expect("plain XML");
        assert_eq!(p.len(), 2, "{p:?}");
        assert_eq!(p[0].0, "AreaOrder");
        assert_eq!(p[1], ("PatrolWaypoint".to_owned(), [5.0, 2.0, 3.0]));
    }

    #[test]
    fn near_pairs_first_of_equal_and_height() {
        let cand = vec![
            (1, [1.0, 0.0, 0.0]),
            (2, [-1.0, 0.0, 0.0]),
            (3, [0.5, 1.5, 0.0]),
            (4, [9.0, 0.0, 0.0]),
        ];
        let reference = vec![(9, [0.0, 0.0, 0.0]), (8, [20.0, 0.0, 0.0]), (7, [f64::NAN, 0.0, 0.0])];
        // the NaN reference node: math.floor raises in the reference
        assert!(near_pairs(&reference, &cand).is_none());
        let got = near_pairs(&reference[..2], &cand).expect("finite");
        // 1 and 2 are equally near: the first met in the loop's cell order (dx -1 first: node 2's cell)
        assert_eq!(got, vec![Some(1), None]);
    }

    #[test]
    fn transform_refuses_odd_numbers() {
        assert!(transform("<complex name=\"Transform\">1_0/2</complex>").is_none());
        assert_eq!(transform("<x/>"), Some(None));
    }
}
