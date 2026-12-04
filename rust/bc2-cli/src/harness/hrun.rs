//! `harness.py run` (round PX1): per level, every path-data file asked for through the offline tests (structure,
//! reachability, the path batteries, orders, sector offsets, NavKit's DICE parity) and the AI-readiness checks, the
//! run saved and reported, and compared with a reference run. What the Python would record as a test's or a level's
//! error (an exception's text and traceback in the log) hands the whole command line to the Python, so every run this
//! answers is the Python's value for value; the times (`seconds`) and the run's date are the clock's.
//!
//! The Python's stdout is line-buffered; here the lines are kept until the run is done (a run that hands off has
//! printed nothing), then written.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    clippy::indexing_slicing,
    reason = "a port of Python: seconds as Python rounds them, indexes inside lengths just checked"
)]

use std::time::Instant;

use super::checks::{self, Nav, Pair, Routed, TestResult};
use super::cli::{opt, positional};
use super::levelinfo::{self, Point};
use super::pycommon::{ljust, py_float, py_int, py_str};
use super::runs::{self, BAD, PARITY_HIGHER, PARITY_LOWER, PARITY_TOL};
use crate::navshared::{hpdcheck, parityrow};
use crate::pyjson::{self, Value};
use crate::pyos;
use crate::pyproc::{Fail, Py, PyErr, PyResult};

/// `harness.TESTS`.
const TESTS: [&str; 7] = [
    "structure",
    "reachability",
    "battery",
    "orders",
    "offsets",
    "parity",
    "level",
];

/// The run's options (`options` in the saved run).
struct Options {
    files: Vec<String>,
    navkit: String,
    tests: Vec<String>,
    pairs: i64,
    level_pairs: i64,
    seed: i64,
}

fn d(items: Vec<(&str, Value)>) -> Value {
    Value::Dict(items.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn strs(v: &[String]) -> Value {
    Value::List(v.iter().map(|s| Value::Str(s.clone())).collect())
}

fn usize_of(n: i64) -> PyResult<usize> {
    usize::try_from(n).map_err(|_| Fail::Python)
}

/// `navparity.save_path(root, name)` (the folder made).
fn save_path(root: &str, name: &str) -> PyResult<String> {
    let dir = pyos::join(&bc2_navbuild::inputs::work_of(&root), &["navkit", "parity"])?;
    pyos::makedirs(&dir)?;
    pyos::join2(&dir, &format!("{}.json", name.replace(' ', "_")))
}

/// `time.mktime(time.strptime(date, '%Y-%m-%d %H:%M'))`: `Ok(None)` where strptime raises; a spelling it may read
/// otherwise than the plain `YYYY-MM-DD HH:MM` hands off.
fn mktime(date: &str) -> PyResult<Option<f64>> {
    let b = date.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r.clone()).is_some_and(|s| s.iter().all(u8::is_ascii_digit));
    if b.len() != 16
        || !digits(0..4)
        || b[4] != b'-'
        || !digits(5..7)
        || b[7] != b'-'
        || !digits(8..10)
        || b[10] != b' '
        || !digits(11..13)
        || b[13] != b':'
        || !digits(14..16)
    {
        return Err(Fail::Python);
    }
    let n = |r: std::ops::Range<usize>| date[r].parse::<u16>().unwrap_or(0);
    let (y, mo, dd, h, mi) = (n(0..4), n(5..7), n(8..10), n(11..13), n(14..16));
    let mdays = [
        31,
        if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
            29
        } else {
            28
        },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=12).contains(&mo) || dd == 0 || dd > mdays[usize::from(mo - 1)] || h > 23 || mi > 59 {
        return Ok(None);
    }
    local_to_epoch(y, mo, dd, h, mi).map(Some)
}

/// A local wall-clock time as seconds since the epoch (Windows' time zone rules, as the C runtime's `mktime`).
#[cfg(windows)]
#[allow(unsafe_code)]
fn local_to_epoch(y: u16, mo: u16, d: u16, h: u16, mi: u16) -> PyResult<f64> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};
    let local = SYSTEMTIME {
        wYear: y,
        wMonth: mo,
        wDayOfWeek: 0,
        wDay: d,
        wHour: h,
        wMinute: mi,
        wSecond: 0,
        wMilliseconds: 0,
    };
    let mut utc = local;
    let mut ft = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: both calls only read and write the structures given, which live for the calls.
    let ok = unsafe {
        TzSpecificLocalTimeToSystemTime(std::ptr::null(), &raw const local, &raw mut utc) != 0
            && SystemTimeToFileTime(&raw const utc, &raw mut ft) != 0
    };
    if !ok {
        return Err(Fail::Python);
    }
    let t = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    Ok((t / 10_000_000) as f64 - 11_644_473_600.0)
}

/// Elsewhere: the time as UTC.
#[cfg(not(windows))]
fn local_to_epoch(y: u16, mo: u16, d: u16, h: u16, mi: u16) -> PyResult<f64> {
    let (y, m) = (i64::from(y), i64::from(mo));
    let (yy, mm) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * mm + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Ok((days * 86_400 + i64::from(h) * 3600 + i64::from(mi) * 60) as f64)
}

/// `os.path.normcase(os.path.abspath(p))`.
fn norm_abs(p: &str) -> PyResult<String> {
    Ok(pyos::normcase(&pyos::abspath(p)?))
}

/// The row as the harness's JSON (`bc2_navbuild`'s values, by their text).
fn row_value(row: Vec<(String, bc2_navbuild::pyjson::Value)>) -> PyResult<Value> {
    let text = bc2_navbuild::pyjson::dumps(&bc2_navbuild::pyjson::Value::Dict(row), None);
    pyjson::loads(&text).ok_or(Fail::Python)
}

/// `parity_row(root, lv, path, cache)`: (row or None, its source).
fn parity_row(root: &str, lv: &str, path: &str, cache: &str) -> PyResult<(Option<Value>, String)> {
    let mtime = pyos::getmtime(path)?;
    let me = norm_abs(path)?;
    let mut my_sha: Option<String> = None;
    for name in ["regression_last", "regression"] {
        let p = save_path(root, name)?;
        if !pyos::isfile(&p) {
            continue;
        }
        let run = pyjson::loads_ansi(&pyos::read(&p)?).ok_or(Fail::Python)?;
        let date = run.get("date").and_then(Value::as_str).ok_or(Fail::Python)?.to_owned();
        let Some(when) = mktime(&date)? else { continue };
        for row in run.get("levels").and_then(Value::as_list).ok_or(Fail::Python)? {
            let Value::Dict(_) = row else { return Err(Fail::Python) };
            if row.get("level").and_then(Value::as_str) != Some(lv) {
                continue;
            }
            let cand = match row.get("candidate") {
                None => "",
                Some(Value::Str(s)) => s.as_str(),
                Some(_) => return Err(Fail::Python),
            };
            if norm_abs(cand)? != me || mtime > when {
                continue;
            }
            let sha = match &my_sha {
                Some(s) => s.clone(),
                None => my_sha.insert(levelinfo::sha1(path)?).clone(),
            };
            if row.get("candidate_sha1").and_then(Value::as_str) == Some(sha.as_str()) {
                let rn = run.get("name").map(py_str).ok_or(Fail::Python)?;
                return Ok((Some(row.clone()), format!("navparity run '{rn}' ({date})")));
            }
        }
    }
    let Some(reference) = parityrow::reference_of(root, lv)? else {
        return Ok((None, "no DICE path data to compare with".to_owned()));
    };
    let key = format!(
        "{}_{}",
        &levelinfo::sha1(&reference)?[..12],
        &levelinfo::sha1(path)?[..12]
    );
    let cp = pyos::join(cache, &["parity", &format!("{lv}_{key}.json")])?;
    if pyos::isfile(&cp) {
        let row = pyjson::loads_ansi(&pyos::read(&cp)?).ok_or(Fail::Python)?;
        return Ok((Some(row), "the harness cache".to_owned()));
    }
    let row = row_value(parityrow::row(root, lv, path)?)?;
    pyos::makedirs(&pyos::dirname(&cp)?)?;
    pyos::atomic_write(&cp, pyjson::dumps(&row, Some(1)).as_bytes())?;
    Ok((Some(row), "measured now".to_owned()))
}

/// A parity measure as navregress.compare takes it (a bool or another type: the Python's own arithmetic).
fn num(v: &Value) -> PyResult<f64> {
    match v {
        Value::Int(i) => Ok(*i as f64),
        Value::Float(f) => Ok(*f),
        _ => Err(Fail::Python),
    }
}

/// `parity(root, lv, path, cache)`.
#[allow(clippy::many_single_char_names, reason = "port of run.py parity check")]
fn parity(root: &str, lv: &str, path: &str, cache: &str) -> PyResult<TestResult> {
    let (row, source) = parity_row(root, lv, path, cache)?;
    let Some(row) = row else {
        return Ok(TestResult::new(
            "skip",
            format!("no parity measures: {source}"),
            Vec::new(),
            Vec::new(),
        ));
    };
    let Value::Dict(items) = &row else {
        return Err(Fail::Python);
    };
    let m: Vec<(String, Value)> = items
        .iter()
        .filter(|(k, v)| matches!(v, Value::Int(_) | Value::Float(_)) && k != "seconds")
        .cloned()
        .collect();
    let g = |k: &str| -> f64 {
        m.iter()
            .find(|(n, _)| n == k)
            .and_then(|(_, v)| v.as_f64())
            .unwrap_or(0.0)
    };
    let mut summ = format!(
        "ground {:.1} % (+{:.1} % extra), nodes {:.1} %, connectivity {:.1} % (over {:.1} %), AI positions {:.0} %; \
         from {source}",
        g("ground"),
        g("extra_ground"),
        g("nodes_same"),
        g("connectivity"),
        g("over_connection"),
        g("ai_coverage")
    );
    let mut status = "info";
    let mut details = Vec::new();
    let rp = save_path(root, "regression")?;
    if pyos::isfile(&rp) {
        let run = pyjson::loads_ansi(&pyos::read(&rp)?).ok_or(Fail::Python)?;
        let mut reference = None;
        for r in run.get("levels").and_then(Value::as_list).ok_or(Fail::Python)? {
            let l = r.get("level").ok_or(Fail::Python)?;
            if l.as_str() == Some(lv) {
                reference = Some(r);
            }
        }
        if let Some(rf) = reference {
            let (mut worse, mut better) = (Vec::new(), Vec::new());
            for k in PARITY_HIGHER.iter().chain(&PARITY_LOWER) {
                let (Some(a), Some(b)) = (
                    rf.get(k).filter(|v| **v != Value::Null),
                    row.get(k).filter(|v| **v != Value::Null),
                ) else {
                    continue;
                };
                let (x, y) = (num(a)?, num(b)?);
                let dd = if PARITY_HIGHER.contains(k) { y - x } else { x - y };
                if dd < -PARITY_TOL {
                    worse.push((*k, py_str(a), py_str(b)));
                } else if dd > PARITY_TOL {
                    better.push((*k, py_str(a), py_str(b)));
                }
            }
            status = if worse.is_empty() { "pass" } else { "fail" };
            details = worse
                .iter()
                .map(|(k, a, b)| format!("worse than navregress's reference: {k} {a} -> {b}"))
                .collect();
            details.extend(
                better
                    .iter()
                    .map(|(k, a, b)| format!("better than navregress's reference: {k} {a} -> {b}")),
            );
            let _ = std::fmt::Write::write_fmt(
                &mut summ,
                format_args!(
                    "; {} navregress's reference",
                    if worse.is_empty() {
                        "not worse than"
                    } else {
                        "worse than"
                    }
                ),
            );
        }
    }
    Ok(TestResult::new(status, summ, m, details))
}

/// A test run with its time (`timed`); an error the Python would record hands off.
fn timed(f: impl FnOnce() -> PyResult<TestResult>) -> PyResult<TestResult> {
    let t0 = Instant::now();
    let mut r = f()?;
    r.seconds = t0.elapsed().as_secs_f64();
    Ok(r)
}

/// `runs.shown(path, root)`.
fn shown(path: &str, root: &str) -> String {
    pyos::relpath(path, root).unwrap_or_else(|_| path.to_owned())
}

/// The lines of the status labels (`LABEL[status].strip()`).
fn labels(res: &[(String, Value)]) -> String {
    res.iter()
        .map(|(t, r)| {
            let l = runs::label(r.get("status").unwrap_or(&Value::Null));
            format!("{t} {}", l.trim())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn counts_value(c: &[(String, i128)]) -> Value {
    Value::Dict(c.iter().map(|(k, n)| (k.clone(), Value::Int(*n))).collect())
}

/// What the reference file's tests leave for the others.
#[derive(Default)]
struct RefData {
    reach: Option<String>,
    orders: Option<String>,
    pairs: Vec<(&'static str, Vec<Pair>)>,
    routes: Vec<(&'static str, Vec<Routed>)>,
}

/// `run_level(root, lv, opts, cache, log)`: the level's entry of the run, and its log lines.
fn run_level(root: &str, lv: &str, o: &Options, cache: &str, log: &mut Vec<String>) -> PyResult<Value> {
    let t0 = Instant::now();
    let mut info = levelinfo::gather(root, lv)?;
    let mut notes: Vec<String> = info.notes.clone();
    log.push(format!(
        "  level read ({:.0} s): {} spawns, {} targets, {} orders",
        t0.elapsed().as_secs_f64(),
        info.sources.len(),
        info.targets.len(),
        info.orders.len()
    ));
    let mut files = levelinfo::pathdata_files(root, lv, &o.files, &o.navkit)?;
    let mut file_entries: Vec<(String, Value)> = Vec::new();
    for key in &o.files {
        if !files.iter().any(|(k, _)| k == key) {
            notes.push(format!("no {key} path-data file found for this level"));
            let r = if key == "installed" {
                TestResult::new(
                    "skip",
                    "the game loads DICE's own path data (nothing else installed)",
                    Vec::new(),
                    Vec::new(),
                )
            } else {
                TestResult::new(
                    "error",
                    format!("{key} path data not found for this level"),
                    Vec::new(),
                    Vec::new(),
                )
            };
            let entry = d(vec![("tests", d(vec![("missing", r.as_dict())]))]);
            match file_entries.iter_mut().find(|(k, _)| k == key) {
                Some(e) => e.1 = entry,
                None => file_entries.push((key.clone(), entry)),
            }
        }
    }
    let ref_key = if files.iter().any(|(k, _)| k == "dice") {
        Some("dice".to_owned())
    } else {
        files.first().map(|(k, _)| k.clone())
    };
    files.sort_by_key(|(k, _)| Some(k) != ref_key.as_ref());
    let navs: Vec<bc2_navbuild::navdata::NavData> = files
        .iter()
        .map(|(_, p)| {
            let data = pyos::read(p)?;
            let f = bc2_formats::hpd::parse(&data).map_err(|_| Fail::Python)?;
            bc2_navbuild::navdata::build(std::path::Path::new(p), &f, None).map_err(|_| Fail::Python)
        })
        .collect::<PyResult<_>>()?;
    let mut sources_all = std::mem::take(&mut info.sources);
    let mut targets_all = std::mem::take(&mut info.targets);
    let mut orders_all = std::mem::take(&mut info.orders);
    let ground = levelinfo::Ground::new(navs.first(), &info)?;
    for pts in [&mut sources_all, &mut targets_all, &mut orders_all] {
        levelinfo::by_ground(pts, &ground)?;
    }
    drop(ground);
    info.sources = sources_all;
    info.targets = targets_all;
    info.orders = orders_all;
    let (sources, ex_s) = levelinfo::split(&info.sources);
    let (targets, ex_t) = levelinfo::split(&info.targets);
    let (orders, ex_o) = levelinfo::split(&info.orders);
    let points = d(vec![
        ("sources", Value::Int(info.sources.len() as i128)),
        ("targets", Value::Int(info.targets.len() as i128)),
        ("orders", Value::Int(info.orders.len() as i128)),
        ("infantry_sources", Value::Int(sources.len() as i128)),
        ("infantry_targets", Value::Int(targets.len() as i128)),
        ("infantry_orders", Value::Int(orders.len() as i128)),
    ]);
    let examples: Vec<Value> = info
        .sources
        .iter()
        .chain(&info.targets)
        .chain(&info.orders)
        .filter(|p: &&Point| p.cls != levelinfo::INFANTRY)
        .take(12)
        .map(|p| Value::Str(p.label()))
        .collect();
    let excluded = d(vec![
        ("sources", counts_value(&ex_s)),
        ("targets", counts_value(&ex_t)),
        ("orders", counts_value(&ex_o)),
        ("examples", Value::List(examples)),
    ]);
    let ex_parts: Vec<String> = [("spawns", &ex_s), ("targets", &ex_t), ("orders", &ex_o)]
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k} {}", levelinfo::excluded_text(v)))
        .collect();
    log.push(format!(
        "  infantry points: {} spawns, {} targets, {} orders; not infantry: {}",
        sources.len(),
        targets.len(),
        orders.len(),
        ex_parts.join("; ")
    ));
    let has = |t: &str| o.tests.iter().any(|x| x == t);
    let mut rd = RefData::default();
    for ((key, path), nav) in files.iter().zip(&navs) {
        let tf = Instant::now();
        let is_ref = Some(key) == ref_key.as_ref();
        let sha = levelinfo::sha1(path)?;
        let size = pyos::getsize(path)?;
        let nv = Nav::new(nav)?;
        let mut res: Vec<(String, TestResult)> = Vec::new();
        if has("structure") {
            let r = timed(|| {
                let found = hpdcheck::check(path)?;
                let problems: Vec<(&str, Vec<String>)> = hpdcheck::CHECKS.iter().copied().zip(found).collect();
                Ok(checks::structure(&problems))
            })?;
            res.push(("structure".to_owned(), r));
        }
        if has("reachability") {
            let reference = if is_ref { None } else { rd.reach.clone() };
            let r = timed(|| checks::reachability(&nv, &sources, &targets, reference.as_deref(), key == "dice"))?;
            if is_ref {
                rd.reach = r
                    .data
                    .iter()
                    .find(|(k, _)| k == "bits")
                    .and_then(|(_, v)| v.as_str())
                    .map(str::to_owned);
            }
            res.push(("reachability".to_owned(), r));
        }
        if has("battery") {
            let r = timed(|| {
                if is_ref {
                    let pts = checks::random_points(nav, 2 * usize_of(o.pairs)?, o.seed, lv)?;
                    let random: Vec<Pair> = pts.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect();
                    let level = checks::level_pairs(&sources, &targets, usize_of(o.level_pairs)?, o.seed, lv)?;
                    rd.pairs = vec![("random", random), ("level", level)];
                    rd.routes = Vec::new();
                }
                let mut out = Vec::new();
                let mut names = Vec::new();
                for (name, pairs) in &rd.pairs {
                    let routes = checks::route_pairs(&nv, pairs);
                    let reference = if is_ref {
                        None
                    } else {
                        rd.routes.iter().find(|(n, _)| n == name).map(|(_, r)| r.as_slice())
                    };
                    out.push(checks::battery(name, pairs, &routes, reference));
                    if is_ref {
                        rd.routes.push((name, routes));
                    }
                    names.push(*name);
                }
                Ok(checks::merge(&out, &names))
            })?;
            res.push(("battery".to_owned(), r));
        }
        if has("orders") {
            let data = pyos::read(path)?;
            let f = bc2_formats::hpd::parse(&data).map_err(|_| Fail::Python)?;
            let r = timed(|| {
                let meshes: Vec<&[u8]> = f.sectors.iter().map(|s| s.mesh).collect();
                let areas = bc2_navbuild::measures::order_areas(&meshes, bc2_navbuild::navdata::Y_OFFSET)
                    .ok_or(Fail::Python)?;
                let on_area = |p: [f64; 3]| bc2_navbuild::measures::on_area(&areas, (p[0], p[1], p[2]), 2.5);
                let reference = if is_ref { None } else { rd.orders.clone() };
                Ok(checks::orders(
                    &nv,
                    &orders,
                    &on_area,
                    reference.as_deref(),
                    key == "dice",
                ))
            })?;
            if is_ref {
                rd.orders = r
                    .data
                    .iter()
                    .find(|(k, _)| k == "near")
                    .and_then(|(_, v)| v.as_str())
                    .map(str::to_owned);
            }
            res.push(("orders".to_owned(), r));
        }
        if has("offsets") {
            let r = timed(|| {
                let data = pyos::read(path)?;
                let f = bc2_formats::hpd::parse(&data).map_err(|_| Fail::Python)?;
                Ok(checks::offsets(checks::sector_offsets(&f), info.asset("Infantry")))
            })?;
            res.push(("offsets".to_owned(), r));
        }
        if has("parity") && key != "dice" && ref_key.as_deref() == Some("dice") {
            let r = timed(|| parity(root, lv, path, cache))?;
            res.push(("parity".to_owned(), r));
        }
        let tests: Vec<(String, Value)> = res.into_iter().map(|(t, r)| (t, r.as_dict())).collect();
        log.push(format!(
            "  {} {}: {} ({:.0} s)",
            ljust(key, 9),
            shown(path, root),
            labels(&tests),
            tf.elapsed().as_secs_f64()
        ));
        let entry = d(vec![
            ("path", Value::Str(path.clone())),
            ("sha1", Value::Str(sha)),
            ("size", Value::Int(i128::from(size))),
            ("tests", Value::Dict(tests)),
        ]);
        match file_entries.iter_mut().find(|(k, _)| k == key) {
            Some(e) => e.1 = entry,
            None => file_entries.push((key.clone(), entry)),
        }
    }
    let mut level: Vec<(String, Value)> = Vec::new();
    let mut ingame: Vec<(String, Value)> = Vec::new();
    if has("level") {
        for (name, r) in checks::level_checks(&info) {
            if r.status == "hold" {
                ingame.push((name, r.as_dict()));
            } else {
                level.push((name, r.as_dict()));
            }
        }
        for (name, r) in checks::telemetry_tests() {
            ingame.push((name, r.as_dict()));
        }
        log.push(format!("  level checks: {}", labels(&level)));
    }
    let name = if info.name.is_empty() {
        lv.to_owned()
    } else {
        info.name.clone()
    };
    Ok(Value::Dict(vec![
        ("name".to_owned(), Value::Str(name)),
        ("notes".to_owned(), strs(&notes)),
        ("points".to_owned(), points),
        ("files".to_owned(), Value::Dict(file_entries)),
        ("level".to_owned(), Value::Dict(level)),
        ("ingame".to_owned(), Value::Dict(ingame)),
        ("excluded".to_owned(), excluded),
    ]))
}

/// `runs.suite_version(suite)`.
fn suite_version(suite: &str) -> Value {
    let git = |args: &[&str]| -> Option<String> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(suite)
            .args(args)
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    match (git(&["rev-parse", "--short", "HEAD"]), git(&["status", "--porcelain"])) {
        (Some(c), Some(s)) => {
            let c = c.trim();
            d(vec![
                (
                    "commit",
                    if c.is_empty() {
                        Value::Null
                    } else {
                        Value::Str(c.to_owned())
                    },
                ),
                ("changed", Value::Bool(!s.trim().is_empty())),
            ])
        }
        _ => d(vec![("commit", Value::Null), ("changed", Value::Null)]),
    }
}

/// `socket.gethostname()` where `COMPUTERNAME` is not set: the hand-off decides.
fn host() -> PyResult<String> {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|h| !h.is_empty())
        .ok_or(Fail::Python)
}

/// `harness.py run [<name>] ...`.
pub fn cmd_run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    let root = crate::navshared::find_opfor(opt(args, "--root")?, "NavKitError")?;
    let folder = match opt(args, "--runs")?.filter(|g| !g.is_empty()) {
        Some(g) => g.to_owned(),
        None => pyos::join(&bc2_navbuild::inputs::work_of(&root), &["harness", "runs"])?,
    };
    pyos::makedirs(&folder)?;
    let pos = positional(args);
    let name = pos.first().copied().unwrap_or("last").to_owned();
    let levels: Vec<String> = if let Some(l) = opt(args, "--levels")?.filter(|l| !l.is_empty()) {
        l.split(',').map(|x| x.trim().to_lowercase()).collect()
    } else {
        let mut v = Vec::new();
        for lv in parityrow::LEVELS.iter().chain(&parityrow::ONSLAUGHT) {
            if parityrow::reference_of(&root, lv)?.is_some() {
                v.push((*lv).to_owned());
            }
        }
        v
    };
    let tests: Vec<String> = opt(args, "--tests")?
        .map_or_else(|| TESTS.join(","), str::to_owned)
        .split(',')
        .map(|t| t.trim().to_owned())
        .collect();
    let unknown: Vec<&str> = tests
        .iter()
        .map(String::as_str)
        .filter(|t| !TESTS.contains(t))
        .collect();
    if !unknown.is_empty() {
        return Err(Fail::Err(PyErr::new(
            "ValueError",
            format!(
                "unknown test kind(s) {} (known: {})",
                unknown.join(", "),
                TESTS.join(", ")
            ),
        )));
    }
    let files: Vec<String> = opt(args, "--files")?
        .unwrap_or("dice,navkit")
        .split(',')
        .map(|f| f.trim().to_owned())
        .collect();
    let navkit = opt(args, "--navkit")?.unwrap_or("auto").to_owned();
    let int_opt = |k: &str, dflt: i64| -> PyResult<i64> {
        match opt(args, k)? {
            None => Ok(dflt),
            Some(v) => py_int(v),
        }
    };
    let o = Options {
        files,
        navkit,
        tests,
        pairs: int_opt("--pairs", 200)?,
        level_pairs: int_opt("--level-pairs", 100)?,
        seed: int_opt("--seed", 1)?,
    };
    let reference = opt(args, "--reference")?.filter(|r| !r.is_empty());
    let ref_path = match reference {
        Some(r) => Some(runs::path_of(r, &folder)?),
        None => None,
    };
    if let (Some(r), Some(rp)) = (reference, &ref_path)
        && !pyos::isfile(rp)
    {
        py.print(&format!("no saved run \"{r}\" ({rp}); see: harness.py list"))?;
        return Ok(2);
    }
    let out_path = runs::path_of(&name, &folder)?;
    if let (Some(r), Some(rp)) = (reference, &ref_path)
        && norm_abs(&out_path)? == norm_abs(rp)?
    {
        py.print(&format!(
            "--reference \"{r}\" names the same file as the output run \"{name}\" ({out_path}); give the output a \
             different name so the baseline is not overwritten"
        ))?;
        return Ok(2);
    }
    let base = match &ref_path {
        Some(rp) => Some(runs::load(rp)?),
        None => None,
    };
    let suite = crate::navshared::suite()?;
    let now = crate::clock::now();
    let options = d(vec![
        ("levels", strs(&levels)),
        ("files", strs(&o.files)),
        ("navkit", Value::Str(o.navkit.clone())),
        ("tests", strs(&o.tests)),
        ("pairs", Value::Int(i128::from(o.pairs))),
        ("level_pairs", Value::Int(i128::from(o.level_pairs))),
        ("seed", Value::Int(i128::from(o.seed))),
    ]);
    let mut run_items: Vec<(String, Value)> = vec![
        ("format".to_owned(), Value::Str(runs::FORMAT.to_owned())),
        ("version".to_owned(), Value::Int(runs::VERSION)),
        ("name".to_owned(), Value::Str(name.clone())),
        (
            "date".to_owned(),
            Value::Str(format!("{} {:02}:{:02}", now.date(), now.hour, now.minute)),
        ),
        ("host".to_owned(), Value::Str(host()?)),
        ("suite".to_owned(), suite_version(&suite)),
        ("options".to_owned(), options),
    ];
    let cache = pyos::join(&bc2_navbuild::inputs::work_of(&root), &["harness", "cache"])?;
    pyos::makedirs(&cache)?;
    let start = Instant::now();
    py.print(&format!(
        "harness run '{name}': {} level(s), files {}, tests {}",
        levels.len(),
        o.files.join(", "),
        o.tests.join(", ")
    ))?;
    let mut lvs: Vec<(String, Value)> = Vec::new();
    for (n, lv) in levels.iter().enumerate() {
        py.print(&format!("[{}/{}] {lv}", n + 1, levels.len()))?;
        let mut log = Vec::new();
        let entry = run_level(&root, lv, &o, &cache, &mut log)?;
        for l in log {
            py.print(&l)?;
        }
        match lvs.iter_mut().find(|(k, _)| k == lv) {
            Some(e) => e.1 = entry,
            None => lvs.push((lv.clone(), entry)),
        }
    }
    run_items.push(("levels".to_owned(), Value::Dict(lvs)));
    let secs = start.elapsed().as_secs_f64().round_ties_even();
    run_items.push(("seconds".to_owned(), Value::Int(secs as i128)));
    let run = Value::Dict(run_items);
    runs::save(&run, &out_path)?;
    py.print("")?;
    for line in runs::report(&run, 3)? {
        py.print(&line)?;
    }
    py.print(&format!("saved: {out_path}"))?;
    let mut bad = runs::results(&run).ok_or(Fail::Python)?.iter().any(|(_, _, _, r)| {
        r.get("status")
            .and_then(Value::as_str)
            .is_some_and(|s| BAD.contains(&s))
    });
    if let Some(b) = base {
        py.print("")?;
        let scale = match opt(args, "--scale")? {
            None => 1.0,
            Some(s) => py_float(s)?,
        };
        let found = runs::compare(&b, &run, scale)?;
        let (lines, n) = runs::compare_report(&b, &run, &found)?;
        for l in lines {
            py.print(&l)?;
        }
        bad |= n > 0;
    }
    Ok(i32::from(bad))
}
