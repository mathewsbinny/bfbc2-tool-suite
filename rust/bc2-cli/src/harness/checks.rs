//! `testharness.checks` and `testharness.levelchecks` (round PX1): the harness's offline test kinds on data already
//! loaded - structure, reachability, the path batteries (NumPy's seeded draws: [`super::nprand`]), orders, sector
//! offsets - and the AI-readiness checks from files. Each gives a [`TestResult`], saved as `Result.as_dict()`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::too_many_arguments,
    reason = "a port of Python: ints as Python turns them into floats, == as Python compares floats, indexes inside lengths just checked"
)]

use bc2_navbuild::navdata::{NavData, Y_OFFSET};

use super::levelinfo::{LevelInfo, PLACEHOLDER, Point};
use super::nprand;
use crate::pyfmt::{float_repr, round_to};
use crate::pyjson::Value;
use crate::pyproc::{Fail, PyResult};

const MAX_DETAILS: usize = 25;
const MIN_AGREEMENT: f64 = 0.75;
const STAND_XZ: f64 = 1.2;
const STAND_DY: f64 = 2.5;
const JOIN_XZ: f64 = 15.0;
const JOIN_Y: f64 = 4.0;

/// `checks.Result`.
#[derive(Debug, Clone)]
pub struct TestResult {
    pub status: String,
    pub summary: String,
    pub metrics: Vec<(String, Value)>,
    pub details: Vec<String>,
    pub data: Vec<(String, Value)>,
    pub seconds: f64,
}

impl TestResult {
    /// `Result(status, summary, metrics, details, data)`.
    pub fn new(status: &str, summary: impl Into<String>, metrics: Vec<(String, Value)>, details: Vec<String>) -> Self {
        Self {
            status: status.to_owned(),
            summary: summary.into(),
            metrics,
            details,
            data: Vec::new(),
            seconds: 0.0,
        }
    }

    fn with_data(mut self, data: Vec<(String, Value)>) -> Self {
        self.data = data;
        self
    }

    /// `Result.as_dict()`.
    pub fn as_dict(&self) -> Value {
        let mut details: Vec<Value> = self
            .details
            .iter()
            .take(MAX_DETAILS)
            .map(|d| Value::Str(d.clone()))
            .collect();
        if self.details.len() > MAX_DETAILS {
            details.push(Value::Str(format!("... and {} more", self.details.len() - MAX_DETAILS)));
        }
        let mut d = vec![
            ("status".to_owned(), Value::Str(self.status.clone())),
            ("summary".to_owned(), Value::Str(self.summary.clone())),
            ("metrics".to_owned(), Value::Dict(self.metrics.clone())),
            ("details".to_owned(), Value::List(details)),
            ("seconds".to_owned(), Value::Float(round_to(self.seconds, 1))),
        ];
        if !self.data.is_empty() {
            d.push(("data".to_owned(), Value::Dict(self.data.clone())));
        }
        Value::Dict(d)
    }
}

fn int(n: impl TryInto<i128>) -> Value {
    Value::Int(n.try_into().unwrap_or(0))
}

fn m(k: &str, v: Value) -> (String, Value) {
    (k.to_owned(), v)
}

/// `pct(a, b)`.
fn pct(a: f64, b: f64) -> f64 {
    if b == 0.0 { 0.0 } else { round_to(100.0 * a / b, 2) }
}

fn pctv(a: usize, b: usize) -> Value {
    Value::Float(pct(a as f64, b as f64))
}

fn get_f(metrics: &[(String, Value)], k: &str) -> f64 {
    metrics
        .iter()
        .find(|(n, _)| n == k)
        .and_then(|(_, v)| v.as_f64())
        .unwrap_or(0.0)
}

/// `worst(statuses)`.
pub fn worst(statuses: &[&str]) -> String {
    let order = |s: &str| match s {
        "error" => 6,
        "fail" => 5,
        "warn" => 4,
        "hold" => 3,
        "pass" => 2,
        "info" => 1,
        _ => 0,
    };
    let mut best: Option<&str> = None;
    for &s in statuses {
        if best.is_none_or(|b| order(s) > order(b)) {
            best = Some(s);
        }
    }
    best.unwrap_or("skip").to_owned()
}

/// `Counter(...).most_common()` of strings in first-seen order: count descending, ties in first-seen order.
fn most_common<'a>(items: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut c: Vec<(&str, usize)> = Vec::new();
    for s in items {
        match c.iter_mut().find(|(k, _)| *k == s) {
            Some(e) => e.1 += 1,
            None => c.push((s, 1)),
        }
    }
    c.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    c
}

// ------------------------------------------------------------------------------------------------ structure

/// `structure(problems)`: hpdcheck's {check: [descriptions]} in its order.
pub fn structure(problems: &[(&str, Vec<String>)]) -> TestResult {
    let total: usize = problems.iter().map(|(_, v)| v.len()).sum();
    let details: Vec<String> = problems
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| {
            let more = if v.len() > 1 {
                format!(" (and {} more)", v.len() - 1)
            } else {
                String::new()
            };
            format!("{k}: {}{more}", v[0])
        })
        .collect();
    let summary = if total > 0 {
        let parts: Vec<String> = problems
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k} {}", v.len()))
            .collect();
        format!("{total} problem(s): {}", parts.join(", "))
    } else {
        let names: Vec<&str> = problems.iter().map(|(k, _)| *k).collect();
        format!("{total} problem(s) ({})", names.join(", "))
    };
    let mut metrics = vec![m("problems", int(total))];
    metrics.extend(problems.iter().map(|(k, v)| (k.replace(' ', "_"), int(v.len()))));
    TestResult::new(if total > 0 { "fail" } else { "pass" }, summary, metrics, details)
}

// ------------------------------------------------------------------------------------------------ the route graph

/// A file's route graph and the indexes the tests use (`navpath._adjacency`, `checks._cell_index`, the A* graph).
#[allow(clippy::struct_field_names, reason = "Nav wraps &'a NavData as nav")]
pub struct Nav<'a> {
    pub nav: &'a NavData,
    start: Vec<i64>,
    nbr: Vec<i64>,
    graph: bc2_navbuild::astar::Graph,
    cell_keys: Vec<(i64, usize)>,
    ground: Vec<[f64; 3]>,
}

impl<'a> Nav<'a> {
    /// The indexes of a loaded file (`Fail::Python` for a graph the A* does not search: navpath raises).
    pub fn new(nav: &'a NavData) -> PyResult<Self> {
        let n = nav.node_pos.len();
        let mut order: Vec<usize> = (0..nav.edges.len()).collect();
        order.sort_by_key(|&k| nav.edges[k][0]);
        let src: Vec<usize> = order.iter().map(|&k| nav.edges[k][0]).collect();
        let mut first = Vec::with_capacity(n + 1);
        for node in 0..=n {
            first.push(src.partition_point(|&s| s < node));
        }
        let to: Vec<usize> = order.iter().map(|&k| nav.edges[k][1]).collect();
        let cost: Vec<f64> = order.iter().map(|&k| nav.edge_cost[k]).collect();
        let graph = bc2_navbuild::astar::Graph {
            first: first.clone(),
            to: to.clone(),
            cost,
            pos: nav.node_pos.clone(),
        };
        if !graph.valid() {
            return Err(Fail::Python);
        }
        let mut cell_keys: Vec<(i64, usize)> = nav
            .cell_ij
            .iter()
            .enumerate()
            .map(|(k, c)| ((c[0] + 50_000) * 100_000 + (c[1] + 50_000), k))
            .collect();
        cell_keys.sort_by_key(|&(key, _)| key);
        let ground = nav
            .node_pos
            .iter()
            .map(|p| [p[0] - 0.0, p[1] - Y_OFFSET, p[2] - 0.0])
            .collect();
        Ok(Self {
            nav,
            start: first.iter().map(|&v| v as i64).collect(),
            nbr: to.iter().map(|&v| v as i64).collect(),
            graph,
            cell_keys,
            ground,
        })
    }

    /// `navpath.join(nav, p)`: (node or None, horizontal metres).
    pub fn join_plain(&self, p: [f64; 3]) -> (Option<usize>, f64) {
        if self.ground.is_empty() {
            return (None, f64::INFINITY);
        }
        self.nearest(p, None)
    }

    /// `np.argmin` of the joins' distances (nodes out of height or, with `island`, of another island at infinity).
    fn nearest(&self, p: [f64; 3], island: Option<u32>) -> (Option<usize>, f64) {
        let mut best = (0usize, f64::INFINITY);
        let mut first = true;
        for (k, g) in self.ground.iter().enumerate() {
            let mut d = (g[0] - p[0]).hypot(g[2] - p[2]);
            let ok = (g[1] - p[1]).abs() <= JOIN_Y && island.is_none_or(|i| self.nav.node_island[k] == i);
            if !ok {
                d = f64::INFINITY;
            }
            if d.is_nan() {
                best = (k, d);
                break;
            }
            if first || d < best.1 {
                best = (k, d);
                first = false;
            }
        }
        if best.1 <= JOIN_XZ {
            (Some(best.0), best.1)
        } else {
            (None, best.1)
        }
    }

    /// `checks.join(nav, pos)`: from the area the point stands on, its island's nearest node; else `navpath.join`.
    pub fn join(&self, pos: [f64; 3]) -> (Option<usize>, f64) {
        let nav = self.nav;
        if !nav.cell_ij.is_empty() && !nav.node_pos.is_empty() {
            let gi = (pos[0] / bc2_navbuild::navdata::GRID).round_ties_even() as i64;
            let gj = (pos[2] / bc2_navbuild::navdata::GRID).round_ties_even() as i64;
            let mut best: Option<usize> = None;
            let mut best_d = f64::INFINITY;
            for di in [-1, 0, 1] {
                for dj in [-1, 0, 1] {
                    let k = (gi + di + 50_000) * 100_000 + (gj + dj + 50_000);
                    let lo = self.cell_keys.partition_point(|&(x, _)| x < k);
                    let hi = self.cell_keys.partition_point(|&(x, _)| x <= k);
                    for &(_, c) in &self.cell_keys[lo..hi] {
                        let xz = nav.cell_xz(c);
                        let dxz = (xz[0] - pos[0]).hypot(xz[1] - pos[2]);
                        let dy = (nav.cell_y[c] - pos[1]).abs();
                        if dxz <= STAND_XZ && dy <= STAND_DY && dxz + dy < best_d {
                            best = Some(c);
                            best_d = dxz + dy;
                        }
                    }
                }
            }
            if let Some(c) = best {
                let isl = nav.areas[nav.cell_area[c] as usize].island;
                if isl >= 0 {
                    let (k, d) = self.nearest(pos, Some(isl as u32));
                    if k.is_some() {
                        return (k, d);
                    }
                }
            }
        }
        self.join_plain(pos)
    }

    /// `navpath.route(nav, a, b)`: (found, length, cost).
    #[allow(clippy::many_single_char_names, reason = "point labels a, b, p, q")]
    fn route(&self, a: [f64; 3], b: [f64; 3]) -> (bool, f64, f64) {
        let (Some(na), Some(nb)) = (self.join_plain(a).0, self.join_plain(b).0) else {
            return (false, 0.0, 0.0);
        };
        let f = self.graph.search(bc2_navbuild::astar::Norm::Fma, na, nb);
        if f.nodes.is_empty() {
            return (false, 0.0, 0.0);
        }
        let length = if f.nodes.len() > 1 {
            let pos = &self.nav.node_pos;
            let lens: Vec<f64> = f
                .nodes
                .windows(2)
                .map(|w| {
                    let (p, q) = (pos[w[0]], pos[w[1]]);
                    nprand::norm_row([q[0] - p[0], q[1] - p[1], q[2] - p[2]])
                })
                .collect();
            nprand::sum(&lens)
        } else {
            0.0
        };
        (true, length, f.cost)
    }
}

fn near_text(d: f64) -> String {
    if d.is_finite() {
        format!("nearest {d:.0} m")
    } else {
        "none within 4 m in height".to_owned()
    }
}

fn baseline_cap(status: &str, baseline: bool) -> String {
    if baseline && status == "fail" { "warn" } else { status }.to_owned()
}

/// `reachability(nav, sources, targets, reference, baseline=...)`: the reference is the reference file's pair bits.
#[allow(clippy::naive_bytecount, reason = "no bytecount crate dependency")]
pub fn reachability(
    nav: &Nav<'_>,
    sources: &[Point],
    targets: &[Point],
    reference: Option<&str>,
    baseline: bool,
) -> PyResult<TestResult> {
    let js: Vec<(Option<usize>, f64)> = sources.iter().map(|p| nav.join(p.pos)).collect();
    let jt: Vec<(Option<usize>, f64)> = targets.iter().map(|p| nav.join(p.pos)).collect();
    let sn: Vec<Option<i64>> = js.iter().map(|(n, _)| n.map(|v| v as i64)).collect();
    let tn: Vec<Option<i64>> = jt.iter().map(|(n, _)| n.map(|v| v as i64)).collect();
    let bits = bc2_harness::graph::pair_bits(&nav.start, &nav.nbr, &sn, &tn).map_err(|_| Fail::Python)?;
    let b = bits.as_bytes();
    let (s_n, t_n) = (sources.len(), targets.len());
    let joined_s = js.iter().filter(|(n, _)| n.is_some()).count();
    let joined_t = jt.iter().filter(|(n, _)| n.is_some()).count();
    let reached = b.iter().filter(|&&c| c == b'1').count();
    let pairs = reached + b.iter().filter(|&&c| c == b'0').count();
    let t_reached: Vec<bool> = (0..t_n).map(|j| (0..s_n).any(|i| b[i * t_n + j] == b'1')).collect();
    let s_reached: Vec<bool> = (0..s_n).map(|i| (0..t_n).any(|j| b[i * t_n + j] == b'1')).collect();
    let sizes: Vec<usize> = nav.nav.islands.iter().map(|i| i.nodes).collect();
    let main: i64 = if sizes.is_empty() {
        -1
    } else {
        let mx = *sizes.iter().max().unwrap_or(&0);
        sizes.iter().position(|&s| s == mx).unwrap_or(0) as i64
    };
    let on_main = |j: &[(Option<usize>, f64)]| {
        j.iter()
            .filter(|(n, _)| n.is_some_and(|n| i64::from(nav.nav.node_island[n]) == main))
            .count()
    };
    let mut mm = vec![
        m("sources", int(s_n)),
        m("targets", int(t_n)),
        m("sources_joined_pct", pctv(joined_s, s_n)),
        m("targets_joined_pct", pctv(joined_t, t_n)),
        m("pairs", int(pairs)),
        m("pairs_reached_pct", pctv(reached, pairs)),
        m(
            "targets_reached_pct",
            pctv(t_reached.iter().filter(|x| **x).count(), t_n),
        ),
        m(
            "sources_reaching_pct",
            pctv(s_reached.iter().filter(|x| **x).count(), s_n),
        ),
        m("sources_on_main_pct", pctv(on_main(&js), s_n)),
        m("targets_on_main_pct", pctv(on_main(&jt), t_n)),
        m("islands", int(nav.nav.islands.len())),
        m("large_islands", int(sizes.iter().filter(|&&n| n >= 25).count())),
        m(
            "main_island_nodes_pct",
            pctv(sizes.iter().copied().max().unwrap_or(0), nav.nav.node_pos.len()),
        ),
    ];
    let mut teams: Vec<i64> = sources
        .iter()
        .filter_map(|p| p.team)
        .filter(|t| *t == 1 || *t == 2)
        .collect();
    teams.sort_unstable();
    teams.dedup();
    for team in teams {
        let mut ones = 0;
        let mut zeros = 0;
        for (i, p) in sources.iter().enumerate() {
            if p.team != Some(team) {
                continue;
            }
            for j in 0..t_n {
                match b[i * t_n + j] {
                    b'1' => ones += 1,
                    b'0' => zeros += 1,
                    _ => {}
                }
            }
        }
        mm.push((format!("team{team}_pairs_reached_pct"), pctv(ones, ones + zeros)));
    }
    let mut details: Vec<String> = js
        .iter()
        .chain(&jt)
        .zip(sources.iter().chain(targets))
        .filter(|((n, _), _)| n.is_none())
        .map(|((_, d), p)| format!("no route node near {} ({})", p.label(), near_text(*d)))
        .collect();
    details.extend(
        (0..t_n)
            .filter(|&j| !t_reached[j] && jt[j].0.is_some())
            .map(|j| format!("reached from no spawn: {}", targets[j].label())),
    );
    let mut status = if t_n > 0 && s_n == 0 { "skip" } else { "info" }.to_owned();
    let mut parity = None;
    if let Some(rb) = reference.filter(|rb| !rb.is_empty() && rb.len() == bits.len() && rb.contains('1')) {
        let r = rb.as_bytes();
        let both = b.iter().zip(r).filter(|(x, y)| **x == b'1' && **y == b'1').count();
        let ref_n = r.iter().filter(|&&c| c == b'1').count();
        let only_here = b.iter().zip(r).filter(|(x, y)| **x == b'1' && **y != b'1').count();
        let rp = pct(both as f64, ref_n as f64);
        mm.push(m("reach_parity_pct", Value::Float(rp)));
        mm.push(m("reach_over_pct", pctv(only_here, reached.max(1))));
        let lost: Vec<usize> = (0..t_n)
            .filter(|&j| (0..s_n).any(|i| r[i * t_n + j] == b'1') && !t_reached[j])
            .collect();
        mm.push(m("targets_lost", int(lost.len())));
        let mut d: Vec<String> = lost
            .iter()
            .map(|&j| format!("reached in the reference, from no spawn here: {}", targets[j].label()))
            .collect();
        d.extend(details);
        details = d;
        let next_status = if !lost.is_empty() || rp < 100.0 - 5.0 {
            "fail"
        } else if rp < 100.0 {
            "warn"
        } else {
            "pass"
        };
        next_status.clone_into(&mut status);
        parity = Some(rp);
    } else if status != "skip" {
        let next_status = if t_n == 0 || !t_reached.iter().all(|x| *x) {
            "warn"
        } else {
            "pass"
        };
        next_status.clone_into(&mut status);
    }
    let mut summ = format!(
        "{s_n} spawns -> {t_n} targets: {:.1} % of {pairs} pairs reached, {:.0} % of targets from some spawn; {} \
         islands, main {:.0} % of nodes",
        get_f(&mm, "pairs_reached_pct"),
        get_f(&mm, "targets_reached_pct"),
        nav.nav.islands.len(),
        get_f(&mm, "main_island_nodes_pct")
    );
    if let Some(rp) = parity {
        let _ = std::fmt::Write::write_fmt(&mut summ, format_args!("; {rp:.1} % of the reference's pairs"));
    }
    Ok(TestResult::new(&baseline_cap(&status, baseline), summ, mm, details)
        .with_data(vec![m("bits", Value::Str(bits))]))
}

// ------------------------------------------------------------------------------------------------ path batteries

/// A pair of positions.
pub type Pair = ([f64; 3], [f64; 3]);

/// `random_points(nav, n, seed, level)`.
pub fn random_points(nav: &NavData, n: usize, seed: i64, level: &str) -> PyResult<Vec<[f64; 3]>> {
    if nav.cell_ij.is_empty() {
        return Ok(Vec::new());
    }
    let seed = u128::try_from(seed).map_err(|_| Fail::Python)?;
    let mut rng = nprand::Generator::new(&[seed, u128::from(nprand::crc32(level.as_bytes()))]);
    let size = n.min(nav.cell_ij.len());
    let idx = rng.choice(nav.cell_ij.len(), size).ok_or(Fail::Python)?;
    Ok(idx
        .into_iter()
        .map(|k| {
            let xz = nav.cell_xz(k);
            [xz[0], nav.cell_y[k], xz[1]]
        })
        .collect())
}

/// `level_pairs(sources, targets, n, seed, level)`.
pub fn level_pairs(sources: &[Point], targets: &[Point], n: usize, seed: i64, level: &str) -> PyResult<Vec<Pair>> {
    let all: Vec<Pair> = sources
        .iter()
        .flat_map(|s| targets.iter().map(move |t| (s.pos, t.pos)))
        .collect();
    if all.len() <= n {
        return Ok(all);
    }
    let seed = u128::try_from(seed).map_err(|_| Fail::Python)?;
    let mut rng = nprand::Generator::new(&[seed, u128::from(nprand::crc32(level.as_bytes())), 1]);
    let mut idx = rng.choice(all.len(), n).ok_or(Fail::Python)?;
    idx.sort_unstable();
    Ok(idx.into_iter().map(|k| all[k]).collect())
}

/// `points_key(pairs)`.
fn points_key(pairs: &[Pair]) -> String {
    let rows: Vec<String> = pairs
        .iter()
        .map(|(a, b)| {
            let v: Vec<String> = a.iter().chain(b).map(|c| float_repr(round_to(*c, 2))).collect();
            format!("({})", v.join(", "))
        })
        .collect();
    format!("{:08x}", nprand::crc32(format!("[{}]", rows.join(", ")).as_bytes()))
}

/// A route of the battery: (found, length, cost, reason).
pub type Routed = (bool, f64, f64, &'static str);

/// `route_pairs(nav, pairs)`.
pub fn route_pairs(nav: &Nav<'_>, pairs: &[Pair]) -> Vec<Routed> {
    pairs
        .iter()
        .map(|(a, b)| {
            let (na, nb) = (nav.join_plain(*a).0, nav.join_plain(*b).0);
            match (na, nb) {
                (Some(x), Some(y)) if nav.nav.node_island[x] != nav.nav.node_island[y] => (false, 0.0, 0.0, "islands"),
                (Some(_), Some(_)) => {
                    let (found, length, cost) = nav.route(*a, *b);
                    (found, length, cost, if found { "" } else { "one-way" })
                }
                _ => (false, 0.0, 0.0, "no node near"),
            }
        })
        .collect()
}

/// `battery(name, pairs, routes, ref_routes)`.
pub fn battery(name: &str, pairs: &[Pair], routes: &[Routed], ref_routes: Option<&[Routed]>) -> TestResult {
    let n = pairs.len();
    let found: Vec<bool> = routes.iter().map(|r| r.0).collect();
    let why = |w: &str| routes.iter().filter(|r| !r.0 && r.3 == w).count();
    let mut mm = vec![
        m("pairs", int(n)),
        m("found_pct", pctv(found.iter().filter(|f| **f).count(), n)),
        m("no_node_pct", pctv(why("no node near"), n)),
        m("other_island_pct", pctv(why("islands"), n)),
        m("one_way_pct", pctv(why("one-way"), n)),
    ];
    let detour: Vec<f64> = pairs
        .iter()
        .zip(routes)
        .filter(|((a, b), r)| r.0 && bc2_pyrt::math::dist3(*a, *b) > 5.0)
        .map(|((a, b), r)| r.1 / bc2_pyrt::math::dist3(*a, *b).max(1e-6))
        .collect();
    if !detour.is_empty() {
        mm.push(m("detour_median", Value::Float(round_to(nprand::median(&detour), 3))));
    }
    let bits: String = found.iter().map(|f| if *f { '1' } else { '0' }).collect();
    let mut details = Vec::new();
    let mut status = "info";
    let mut summ = format!("{name} {n}: {:.1} % routed", get_f(&mm, "found_pct"));
    if let Some(rr) = ref_routes.filter(|rr| rr.len() == n && rr.iter().any(|r| r.0)) {
        let rf: Vec<bool> = rr.iter().map(|r| r.0).collect();
        let ref_n = rf.iter().filter(|x| **x).count();
        let both: Vec<usize> = (0..n).filter(|&k| found[k] && rf[k]).collect();
        let of_ref = pct(both.len() as f64, ref_n as f64);
        mm.push(m("found_of_ref_pct", Value::Float(of_ref)));
        mm.push(m("extra_pct", pctv((0..n).filter(|&k| found[k] && !rf[k]).count(), n)));
        let ratio: Vec<f64> = both
            .iter()
            .filter(|&&k| rr[k].1 > 1.0)
            .map(|&k| routes[k].1 / rr[k].1)
            .collect();
        let mut ratios = None;
        if !ratio.is_empty() {
            let (med, p90) = (
                round_to(nprand::median(&ratio), 3),
                round_to(nprand::percentile(&ratio, 90.0), 3),
            );
            mm.push(m("length_ratio_median", Value::Float(med)));
            mm.push(m("length_ratio_p90", Value::Float(p90)));
            ratios = Some((med, p90));
        }
        for k in 0..n {
            if rf[k] && !found[k] {
                let ((a, b), r) = (pairs[k], routes[k]);
                details.push(format!(
                    "routed in the reference ({:.0} m), not here ({}): ({:.0}, {:.0}, {:.0}) -> ({:.0}, {:.0}, {:.0})",
                    rr[k].1, r.3, a[0], a[1], a[2], b[0], b[1], b[2]
                ));
            }
        }
        status = if of_ref < 100.0 - 2.0 {
            "fail"
        } else if of_ref < 100.0 {
            "warn"
        } else {
            "pass"
        };
        let _ = std::fmt::Write::write_fmt(&mut summ, format_args!(", {of_ref:.1} % of the reference's"));
        if let Some((med, p90)) = ratios {
            let _ = std::fmt::Write::write_fmt(&mut summ, format_args!(", length x{med:.2} (p90 x{p90:.2})"));
        }
    }
    TestResult::new(status, summ, mm, details).with_data(vec![
        m("bits", Value::Str(bits)),
        m("points", Value::Str(points_key(pairs))),
    ])
}

/// `merge(results, names)`.
pub fn merge(results: &[TestResult], names: &[&str]) -> TestResult {
    let mut mm = Vec::new();
    let mut details = Vec::new();
    let mut data = Vec::new();
    for (name, r) in names.iter().zip(results) {
        mm.extend(r.metrics.iter().map(|(k, v)| (format!("{name}.{k}"), v.clone())));
        details.extend(r.details.iter().map(|d| format!("{name}: {d}")));
        data.push(((*name).to_owned(), Value::Dict(r.data.clone())));
    }
    let statuses: Vec<&str> = results.iter().map(|r| r.status.as_str()).collect();
    let summ: Vec<&str> = results.iter().map(|r| r.summary.as_str()).collect();
    TestResult::new(&worst(&statuses), summ.join("; "), mm, details).with_data(data)
}

// ------------------------------------------------------------------------------------------------ orders

/// `orders(nav, points, on_area, reference, baseline)`: the reference is the reference file's `near` bits.
pub fn orders(
    nav: &Nav<'_>,
    points: &[Point],
    on_area: &dyn Fn([f64; 3]) -> bool,
    reference: Option<&str>,
    baseline: bool,
) -> TestResult {
    if points.is_empty() {
        return TestResult::new(
            "skip",
            "no AI orders in the level",
            vec![m("orders", int(0))],
            Vec::new(),
        );
    }
    let js: Vec<(Option<usize>, f64)> = points.iter().map(|p| nav.join(p.pos)).collect();
    let near: Vec<bool> = js.iter().map(|(n, _)| n.is_some()).collect();
    let area: Vec<bool> = points.iter().map(|p| on_area(p.pos)).collect();
    let big = nav.nav.islands.iter().map(|i| i.nodes).max().unwrap_or(0);
    let large = js
        .iter()
        .filter(|(n, _)| {
            n.is_some_and(|n| nav.nav.islands[nav.nav.node_island[n] as usize].nodes as f64 >= 0.25 * big as f64)
        })
        .count();
    let np = points.len();
    let mut mm = vec![
        m("orders", int(np)),
        m("near_node_pct", pctv(near.iter().filter(|x| **x).count(), np)),
        m("on_area_pct", pctv(area.iter().filter(|x| **x).count(), np)),
        m("in_large_island_pct", pctv(large, np)),
    ];
    let mut details: Vec<String> = js
        .iter()
        .zip(points)
        .filter(|((n, _), _)| n.is_none())
        .map(|((_, d), p)| format!("no route node within 15 m of {} ({})", p.label(), near_text(*d)))
        .collect();
    details.extend(
        points
            .iter()
            .zip(&area)
            .zip(&near)
            .filter(|((_, a), nn)| !**a && **nn)
            .map(|((p, _), _)| format!("not on an area: {}", p.label())),
    );
    let bits: String = near.iter().map(|x| if *x { '1' } else { '0' }).collect();
    let status = match reference.filter(|rb| !rb.is_empty() && rb.len() == bits.len()) {
        Some(rb) => {
            let r = rb.as_bytes();
            let lost: Vec<usize> = (0..np).filter(|&k| r[k] == b'1' && !near[k]).collect();
            mm.push(m("orders_lost", int(lost.len())));
            let mut d: Vec<String> = lost
                .iter()
                .map(|&k| {
                    format!(
                        "a route node near it in the reference, none here: {}",
                        points[k].label()
                    )
                })
                .collect();
            d.extend(details);
            details = d;
            if !lost.is_empty() {
                "fail".to_owned()
            } else if !near.iter().all(|x| *x) || !area.iter().all(|x| *x) {
                "warn".to_owned()
            } else {
                "pass".to_owned()
            }
        }
        None => baseline_cap(
            if !near.iter().all(|x| *x) {
                "fail"
            } else if !area.iter().all(|x| *x) {
                "warn"
            } else {
                "pass"
            },
            baseline,
        ),
    };
    let kinds: Vec<String> = most_common(points.iter().map(|p| p.kind.as_str()))
        .into_iter()
        .map(|(k, v)| format!("{v} {k}"))
        .collect();
    let summ = format!(
        "{np} orders ({}): {:.0} % with a route node within 15 m, {:.0} % on an area",
        kinds.join(", "),
        get_f(&mm, "near_node_pct"),
        get_f(&mm, "on_area_pct")
    );
    TestResult::new(&status, summ, mm, details).with_data(vec![m("near", Value::Str(bits))])
}

// ------------------------------------------------------------------------------------------------ sector offsets

/// `sector_offsets(sectors)`: ((x, z), (share x, share z)), or None without sectors.
pub fn sector_offsets(f: &bc2_formats::hpd::HpdFile<'_>) -> Option<((i64, i64), (f64, f64))> {
    let mut cx: Vec<(i64, usize)> = Vec::new();
    let mut cz: Vec<(i64, usize)> = Vec::new();
    let bump = |c: &mut Vec<(i64, usize)>, v: i64| match c.iter_mut().find(|(k, _)| *k == v) {
        Some(e) => e.1 += 1,
        None => c.push((v, 1)),
    };
    for s in &f.sectors {
        let b = s.bounds.map(f64::from);
        bump(&mut cx, ((b[0] + b[1]) / 200.0).floor() as i64 - i64::from(s.id >> 8));
        bump(&mut cz, ((b[4] + b[5]) / 200.0).floor() as i64 - i64::from(s.id & 0xff));
    }
    if cx.is_empty() {
        return None;
    }
    let n: usize = cx.iter().map(|(_, c)| c).sum();
    let top = |c: &[(i64, usize)]| {
        let mut best = c[0];
        for &e in &c[1..] {
            if e.1 > best.1 {
                best = e;
            }
        }
        best
    };
    let ((x, nx), (z, nz)) = (top(&cx), top(&cz));
    Some(((x, z), (nx as f64 / n as f64, nz as f64 / n as f64)))
}

/// `format(x, '.0%')`.
fn pct0(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

/// `offsets(implied, asset)`.
pub fn offsets(implied: Option<((i64, i64), (f64, f64))>, asset: Option<(i64, i64)>) -> TestResult {
    let kind = "Infantry";
    let Some(((x, z), (ax, az))) = implied else {
        return TestResult::new("skip", "no sectors", Vec::new(), Vec::new());
    };
    let mut mm = vec![
        m("implied_x", int(x)),
        m("implied_z", int(z)),
        m("agreement_pct", Value::Float(pct(ax.min(az), 1.0))),
    ];
    if ax.min(az) < MIN_AGREEMENT {
        return TestResult::new(
            "warn",
            format!(
                "sector ids disagree ({} / {} of sectors give {x},{z})",
                pct0(ax),
                pct0(az)
            ),
            mm,
            Vec::new(),
        );
    }
    let Some((sx, sz)) = asset else {
        mm.push(m("matches", int(0)));
        return TestResult::new(
            "fail",
            format!(
                "sector ids imply {x},{z}; the level loads no {kind} SectorOffsets asset (the runtime then numbers \
                 sectors from 0,0 and route requests from some sectors fail)"
            ),
            mm,
            Vec::new(),
        );
    };
    let ok = (sx, sz) == (x, z);
    mm.push(m("asset_x", int(sx)));
    mm.push(m("asset_z", int(sz)));
    mm.push(m("matches", int(i32::from(ok))));
    TestResult::new(
        if ok { "pass" } else { "fail" },
        format!(
            "sector ids imply {x},{z}; the {kind} SectorOffsets asset says {sx},{sz}{}",
            if ok { "" } else { " - they differ" }
        ),
        mm,
        Vec::new(),
    )
}

// ------------------------------------------------------------------------------------------------ levelchecks

/// `levelchecks.INGAME`.
const INGAME: [(&str, &str); 3] = [
    ("loads-ai-init", "the level loads, reaches the match, and AI init runs"),
    (
        "offsets-read",
        "both SectorOffsets loads read the asset's values (no [dev] override)",
    ),
    ("pathfinders", "pathfinders appear after spawning (OPFOR unit counters)"),
];
const HOLD: &str = "ON HOLD - needs playtest: run testrun.bat <level> yourself, then harness.py import-log";
/// `ingame.TELEMETRY_TESTS`.
const TELEMETRY: [(&str, &str); 4] = [
    ("bot-traversal", "bots reach given points within a time"),
    ("stuck", "no bot without progress for N seconds"),
    ("squads", "squad members keep together and follow their orders"),
    ("vehicles", "bots enter and drive vehicles"),
];

/// `levelchecks.all_checks(info, PLACEHOLDER)`: the file checks in order, then the in-game ones (on hold).
pub fn level_checks(info: &LevelInfo) -> Vec<(String, TestResult)> {
    let mut out = Vec::new();
    let r = |s: &str, t: String, mm: Vec<(String, Value)>, d: Vec<String>| TestResult::new(s, t, mm, d);
    // has-ai
    out.push((
        "has-ai".to_owned(),
        match info.has_ai {
            None => r("error", "no LevelData.HasAI read".to_owned(), Vec::new(), Vec::new()),
            Some(h) => r(
                if h { "pass" } else { "fail" },
                if h {
                    "HasAI true".to_owned()
                } else {
                    "HasAI false: the server level load skips AI init (OPFOR's force_ai sets it at load; not yet tried \
                     on a stock map)"
                        .to_owned()
                },
                vec![m("has_ai", int(i32::from(h)))],
                Vec::new(),
            ),
        },
    ));
    // ai-spawners
    let ai: Vec<&super::levelinfo::Spawner> = info.spawners.iter().filter(|s| s.ai).collect();
    let on = ai.iter().filter(|s| s.enabled).count();
    let team = |t: i64| ai.iter().filter(|s| s.team == Some(t)).count();
    out.push((
        "ai-spawners".to_owned(),
        r(
            if ai.is_empty() { "fail" } else { "pass" },
            if ai.is_empty() {
                "no AI spawners (PlayerType SSAiPlayer)".to_owned()
            } else {
                format!(
                    "{} AI spawners ({on} enabled at level start; team 1: {}, team 2: {})",
                    ai.len(),
                    team(1),
                    team(2)
                )
            },
            vec![
                m("ai_spawners", int(ai.len())),
                m("ai_spawners_enabled", int(on)),
                m("ai_team1", int(team(1))),
                m("ai_team2", int(team(2))),
            ],
            Vec::new(),
        ),
    ));
    // ai-templates
    out.push((
        "ai-templates".to_owned(),
        if ai.is_empty() {
            r("skip", "no AI spawners".to_owned(), Vec::new(), Vec::new())
        } else {
            let ph: Vec<_> = ai
                .iter()
                .filter(|s| s.template.as_deref() == Some(PLACEHOLDER))
                .collect();
            let null: Vec<_> = ai
                .iter()
                .filter(|s| s.template.as_deref().is_none_or(str::is_empty))
                .collect();
            let real: Vec<_> = ai
                .iter()
                .filter(|s| s.template.as_deref().is_some_and(|t| !t.is_empty() && t != PLACEHOLDER))
                .collect();
            let mm = vec![
                m("real_template", int(real.len())),
                m("placeholder_template", int(ph.len())),
                m("null_template", int(null.len())),
                m(
                    "real_template_pct",
                    Value::Float(round_to(100.0 * real.len() as f64 / ai.len() as f64, 2)),
                ),
            ];
            let used = most_common(real.iter().map(|s| {
                let t = s.template.as_deref().unwrap_or("");
                t.rsplit('/').next().unwrap_or(t)
            }));
            let mut details: Vec<String> = ph
                .iter()
                .map(|s| format!("placeholder (DefaultSoldier): \"{}\" {}", s.name, s.guid))
                .collect();
            details.extend(null.iter().map(|s| format!("null template: \"{}\" {}", s.name, s.guid)));
            let status = if real.is_empty() {
                "fail"
            } else if !ph.is_empty() || !null.is_empty() {
                "warn"
            } else {
                "pass"
            };
            let mut t = format!("{} of {} AI spawners with a real template", real.len(), ai.len());
            if !used.is_empty() {
                let u: Vec<String> = used.iter().take(4).map(|(k, v)| format!("{k} {v}")).collect();
                let _ = std::fmt::Write::write_fmt(&mut t, format_args!(" ({})", u.join(", ")));
            }
            if !ph.is_empty() {
                let _ = std::fmt::Write::write_fmt(
                    &mut t,
                    format_args!("; {} on the DefaultSoldier placeholder", ph.len()),
                );
            }
            if !null.is_empty() {
                let _ = std::fmt::Write::write_fmt(&mut t, format_args!("; {} null", null.len()));
            }
            r(status, t, mm, details)
        },
    ));
    // templates-loaded
    let mut tpls: Vec<&str> = ai
        .iter()
        .filter_map(|s| s.template.as_deref())
        .filter(|t| !t.is_empty() && *t != PLACEHOLDER)
        .collect();
    tpls.sort_unstable();
    tpls.dedup();
    out.push((
        "templates-loaded".to_owned(),
        if tpls.is_empty() {
            r("skip", "no real AI templates used".to_owned(), Vec::new(), Vec::new())
        } else {
            let mut missing = Vec::new();
            let mut chain = Vec::new();
            let mut checked = 0usize;
            for t in &tpls {
                if info.in_load_set(t).is_none() {
                    missing.push(*t);
                    continue;
                }
                for rr in info
                    .template_refs
                    .get(*t)
                    .and_then(Option::as_ref)
                    .into_iter()
                    .flatten()
                {
                    checked += 1;
                    if info.in_load_set(rr).is_none() {
                        chain.push(format!("{t} -> {rr}"));
                    }
                }
            }
            let mm = vec![
                m("templates", int(tpls.len())),
                m("templates_missing", int(missing.len())),
                m("chain_partitions", int(checked)),
                m("chain_missing", int(chain.len())),
            ];
            let mut details: Vec<String> = missing.iter().map(|t| format!("not in the load set: {t}")).collect();
            details.extend(
                chain
                    .iter()
                    .map(|c| format!("referenced partition not in the load set: {c}")),
            );
            r(
                if missing.is_empty() && chain.is_empty() {
                    "pass"
                } else {
                    "fail"
                },
                format!(
                    "{} of {} templates in the load set ({} bundles), {} of {checked} partitions they refer to",
                    tpls.len() - missing.len(),
                    tpls.len(),
                    info.load_set.len(),
                    checked - chain.len()
                ),
                mm,
                details,
            )
        },
    ));
    // kits-loaded
    let mut kits: Vec<&str> = ai
        .iter()
        .filter_map(|s| s.kit.as_deref())
        .filter(|k| !k.is_empty())
        .collect();
    kits.sort_unstable();
    kits.dedup();
    out.push((
        "kits-loaded".to_owned(),
        if kits.is_empty() {
            r("skip", "no kits on AI spawners".to_owned(), Vec::new(), Vec::new())
        } else {
            let missing: Vec<&str> = kits.iter().copied().filter(|k| info.in_load_set(k).is_none()).collect();
            r(
                if missing.is_empty() { "pass" } else { "warn" },
                format!(
                    "{} of {} AI soldier kits in the load set",
                    kits.len() - missing.len(),
                    kits.len()
                ),
                vec![m("kits", int(kits.len())), m("kits_missing", int(missing.len()))],
                missing.iter().map(|k| format!("not in the load set: {k}")).collect(),
            )
        },
    ));
    // orders
    let n = info.area_orders;
    out.push((
        "orders".to_owned(),
        r(
            if n > 0 { "pass" } else { "fail" },
            if n > 0 {
                format!("{n} AreaOrders")
            } else {
                "no AreaOrders: the AI has no destinations".to_owned()
            },
            vec![m("area_orders", int(n))],
            Vec::new(),
        ),
    ));
    // offsets-asset
    out.push((
        "offsets-asset".to_owned(),
        match info.asset("Infantry") {
            None => r(
                "fail",
                "no Precomputed/Infantry/SectorOffsets asset in the level's bundles (the runtime uses 0,0)".to_owned(),
                vec![m("asset", int(0))],
                Vec::new(),
            ),
            Some((ax, az)) => {
                let v = info.asset("Vehicle");
                let vt = v.map_or_else(String::new, |(vx, vz)| format!("; Vehicle {vx},{vz}"));
                let mut mm = vec![m("asset", int(1)), m("x", int(ax)), m("z", int(az))];
                if let Some((vx, vz)) = v {
                    mm.push(m("vx", int(vx)));
                    mm.push(m("vz", int(vz)));
                }
                r("pass", format!("Infantry SectorOffsets {ax},{az}{vt}"), mm, Vec::new())
            }
        },
    ));
    // path-data
    let inst = info.installed.is_some();
    out.push((
        "path-data".to_owned(),
        r(
            if inst { "pass" } else { "fail" },
            if inst {
                "infantry path data installed".to_owned()
            } else {
                "no infantry path data in the game copy (Output\\win32\\ai\\levels\\<level>\\infantry\\pathdata.hpd)"
                    .to_owned()
            },
            vec![m("installed", int(i32::from(inst)))],
            Vec::new(),
        ),
    ));
    for (name, what) in INGAME {
        out.push((
            name.to_owned(),
            r("hold", format!("{what} - {HOLD}"), Vec::new(), Vec::new()),
        ));
    }
    out
}

/// `ingame.telemetry_tests()`.
pub fn telemetry_tests() -> Vec<(String, TestResult)> {
    TELEMETRY
        .iter()
        .map(|(name, what)| {
            (
                (*name).to_owned(),
                TestResult::new(
                    "hold",
                    format!("{what} - ON HOLD: needs OPFOR's telemetry module (milestone M6)"),
                    Vec::new(),
                    Vec::new(),
                ),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worst_status_wins() {
        assert_eq!(worst(&[]), "skip");
        assert_eq!(worst(&["pass", "info", "skip"]), "pass");
        assert_eq!(worst(&["warn", "fail"]), "fail");
        assert_eq!(worst(&["skip", "skip"]), "skip");
    }

    #[test]
    fn structure_summaries() {
        let ok = structure(&[("edges", Vec::new()), ("node order", Vec::new())]);
        assert_eq!(ok.status, "pass");
        assert_eq!(ok.summary, "0 problem(s) (edges, node order)");
        let bad = structure(&[("edges", vec!["a".into(), "b".into()]), ("node order", Vec::new())]);
        assert_eq!(bad.summary, "2 problem(s): edges 2");
        assert_eq!(bad.details, vec!["edges: a (and 1 more)".to_owned()]);
    }

    #[test]
    fn percent_format() {
        assert_eq!(pct0(0.746), "75%");
        assert_eq!(pct(1.0, 3.0), 33.33);
        assert_eq!(pct(1.0, 0.0), 0.0);
    }
}
