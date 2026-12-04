//! `bfbc2 navregress [--levels a,b] [--reference <run>] [--save <run>] [--tolerance 0.05] [--root <folder>]`:
//! NavKit's `tools\navregress.py` in Rust (round PX1). Per level the build of `navregress.build_level`
//! (`bc2_navbuild::inputs::regress_inputs`, then `bc2_navbuild::build::build`) into `work\navkit\regress\<lv>.hpd`, its
//! structure (`hpdcheck.check`), the DICE-parity row (`navparity.run_level`: `crate::navshared::parityrow::row`), the
//! comparison with the reference run, the progress estimates, and the run saved as `regression_last` (and `--save`).
//!
//! `--help` prints the usage, and an argument the Python does not take (or `--save` without a name) is an error
//! (exit code 2), so neither starts the hours-long run the Python would (round PX1, NAVREGRESS-HELP). Handed to the
//! Python before the first line is printed: a saved run the port does not read as the Python does. Once the run has
//! started, a level the Rust core refuses is a failed level (`FAIL`), as an exception is in the Python.
//!
//! `BFBC2_NAVKIT_CLOCK` (`Y,M,D,h,m,s`) fixes the sectors' build clock for parity runs against the Python (whose
//! `time.localtime` a parity script fixes the same way).

#![allow(
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::float_cmp,
    clippy::too_many_lines,
    reason = "a port of Python: indexes after their lengths are checked, ints as Python turns them into floats, == as Python compares floats, the Python's functions' shape kept"
)]

use std::path::Path;

use bc2_navbuild::inputs::{self, Root};
use bc2_navbuild::pyjson::{self as njson, Value as NValue};

use super::navparity::save_path;
use super::pycommon::{find_opfor, fixed, ljust, py_float, rjust};
use crate::navshared::parityrow::{LEVELS, ONSLAUGHT, reference_of, row as parity_row};
use crate::pyfmt::{docstring, float_repr, str_repr};
use crate::pyos;
use crate::pyproc::{Fail, Py, PyErr, PyResult, read_file};

const SOURCE: &str = r#""""NavKit regression test: rebuilds levels with the current code and checks that no DICE-parity measure got
worse than a saved reference run.

  navregress.py [--levels sp_004_b,sp_009] [--reference <run>] [--save <run>] [--tolerance 0.05] [--root <folder>]

Per level: build with the same inputs as `navkit.py build` (in-game samples, ForbidPathfinding, dynamic-object
and stair triangles, the high-capsule samples, soldier spawns as seeds; the level's SectorOffsets), into
the root's work\\navkit\\regress\\<level>.hpd; its structure (hpdcheck.py: closed boundaries, node order, edges - a
problem fails the level); then navparity's measures (navparity.py) against DICE's file.

Each measure is compared with the reference run (default \"regression\"; navparity.py's work\\navkit\\parity\\
<run>.json). Measures where higher is better must not drop, measures where lower is better must not rise, by
more than the tolerance (points); counts are listed when they change but do not fail. Exit code 0: nothing
worse; 1: something worse (or a level failed to build); 2: no reference run.

Progress: before each level, its number, its expected time and the run's share done and time left (from each
level's time in the last run or the reference - saved per level as \"seconds\" - else from its sample file size at the seconds per MB of the timed levels; each finished level
updates the estimates of the rest, and the time left is scaled by the pace so far);
the build's stages are printed indented as they finish.

The run is saved as \"regression_last\". After an intended improvement, make it the reference:
  navregress.py --save regression          (or: copy regression_last.json to regression.json)
Default levels: the 13 campaign levels and the Onslaught maps with DICE path data (ONS_MP_002 / 004, when imported) -
about 5 hours with detailed zones; --levels for a subset.""""#;

const HIGHER: [&str; 19] = [
    "ground",
    "areas_same",
    "portals",
    "outline",
    "borders",
    "nodes_near",
    "nodes_paired",
    "edges_paired",
    "costs_paired",
    "nodes_paired_candidate",
    "connectivity",
    "runtime_connectivity",
    "strong_share",
    "ai_coverage",
    "ai_pairwise",
    "df_d_precision",
    "df_d_recall",
    "df_f_precision",
    "df_f_recall",
];
const LOWER: [&str; 3] = ["extra_ground", "over_connection", "sectors_missing"];
const INFO: [&str; 3] = ["nodes_same", "edges_same", "costs"];
const COUNTS: [&str; 8] = [
    "sectors_candidate",
    "areas_candidate",
    "detailed_candidate",
    "islands_candidate",
    "large_islands_candidate",
    "ai_main_candidate",
    "df_d_candidate",
    "df_f_candidate",
];
/// `DEFAULT_SECONDS`: a level with no earlier timing.
const DEFAULT_SECONDS: f64 = 210.0;
/// The options the Python reads, each with a value.
const OPTIONS: [&str; 5] = ["--levels", "--reference", "--save", "--tolerance", "--root"];

/// `duration(s)`.
pub fn duration(s: f64) -> String {
    let s = s.round_ties_even() as i64;
    if s < 90 {
        return format!("{s} s");
    }
    if s < 3600 {
        return format!("{} min", (s as f64 / 60.0).round_ties_even() as i64);
    }
    format!("{} h {:02} min", s.div_euclid(3600), s.rem_euclid(3600) / 60)
}

/// `str()` of a JSON value.
fn py_str(v: Option<&NValue>) -> String {
    match v {
        None | Some(NValue::Null) => "None".to_owned(),
        Some(NValue::Bool(b)) => if *b { "True" } else { "False" }.to_owned(),
        Some(NValue::Int(i)) => i.to_string(),
        Some(NValue::Float(f)) => float_repr(*f),
        Some(NValue::Str(s)) => s.clone(),
        Some(NValue::List(l)) => format!(
            "[{}]",
            l.iter()
                .map(|x| match x {
                    NValue::Str(s) => str_repr(s),
                    o => py_str(Some(o)),
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Some(NValue::Dict(_)) => "{...}".to_owned(),
    }
}

/// Python's `a == b` on JSON values (`1 == 1.0`).
fn py_eq(a: Option<&NValue>, b: Option<&NValue>) -> bool {
    let a = a.unwrap_or(&NValue::Null);
    let b = b.unwrap_or(&NValue::Null);
    match (a, b) {
        (NValue::Int(x), NValue::Float(y)) | (NValue::Float(y), NValue::Int(x)) => (*x as f64) == *y,
        (NValue::List(x), NValue::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(Some(p), Some(q)))
        }
        _ => a == b,
    }
}

/// `{r['level']: r for r in run['levels']}` (the first position of a level, its last row).
fn rows_by_level(run: &NValue) -> Option<Vec<(String, NValue)>> {
    let mut out: Vec<(String, NValue)> = Vec::new();
    for r in run.get("levels")?.as_list()? {
        let lv = r.get("level")?.as_str()?.to_owned();
        match out.iter_mut().find(|(k, _)| *k == lv) {
            Some(slot) => slot.1 = r.clone(),
            None => out.push((lv, r.clone())),
        }
    }
    Some(out)
}

fn lookup<'a>(rows: &'a [(String, NValue)], lv: &str) -> Option<&'a NValue> {
    rows.iter().find(|(k, _)| k == lv).map(|(_, v)| v)
}

/// A saved run's rows by level (a file the port does not read as `json.load` does hands off).
fn load_run(path: &str) -> PyResult<Vec<(String, NValue)>> {
    let data = read_file(path)?;
    let v = njson::loads_ansi(&data).ok_or(Fail::Python)?;
    rows_by_level(&v).ok_or(Fail::Python)
}

/// `estimates(root, levels, *runs)`: expected seconds per level - its time in the first run that times it, else its
/// sample file's size at the median seconds per MB of the timed levels, else [`DEFAULT_SECONDS`].
fn estimates(r: &Root, levels: &[String], runs: &[&[(String, NValue)]]) -> Vec<f64> {
    let mut known: Vec<(String, f64)> = Vec::new();
    for rows in runs {
        for (lv, row) in *rows {
            if known.iter().any(|(k, _)| k == lv) {
                continue;
            }
            if let Some(s) = row.get("seconds").filter(|s| s.truthy()).and_then(NValue::as_f64) {
                known.push((lv.clone(), s));
            }
        }
    }
    let mut names: Vec<&String> = levels.iter().chain(known.iter().map(|(k, _)| k)).collect();
    names.sort();
    names.dedup();
    let size: Vec<(&String, f64)> = names
        .into_iter()
        .filter_map(|lv| {
            let (p, _, _) = inputs::regress_samples(r, lv).ok()?;
            Some((lv, std::fs::metadata(&p).ok()?.len() as f64 / 1e6))
        })
        .collect();
    let size_of = |lv: &str| size.iter().find(|(k, _)| *k == lv).map(|(_, s)| *s);
    let mut rates: Vec<f64> = known
        .iter()
        .filter_map(|(lv, s)| size_of(lv).filter(|z| *z != 0.0).map(|z| s / z))
        .collect();
    rates.sort_by(f64::total_cmp);
    let rate = rates.get(rates.len() / 2).copied();
    levels
        .iter()
        .map(|lv| match known.iter().find(|(k, _)| k == lv) {
            Some((_, s)) => *s,
            None => match (rate.filter(|x| *x != 0.0), size_of(lv)) {
                (Some(rt), Some(z)) => rt * z,
                _ => DEFAULT_SECONDS,
            },
        })
        .collect()
}

/// A measure that changed: its name, the reference's value and the run's (`str()` of each).
type Change = (String, String, String);

/// `compare(ref, now, tol)`: (worse, better, count changes).
#[allow(clippy::many_single_char_names, reason = "short comparison bindings")]
fn compare(rf: &NValue, now: &NValue, tol: f64) -> (Vec<Change>, Vec<Change>, Vec<Change>) {
    let (mut worse, mut better, mut counts) = (Vec::new(), Vec::new(), Vec::new());
    for k in HIGHER.iter().chain(LOWER.iter()) {
        let (Some(a), Some(b)) = (rf.get(k), now.get(k)) else {
            continue;
        };
        let (Some(x), Some(y)) = (a.as_f64(), b.as_f64()) else {
            continue; // None (or a value that is not a number) is left out
        };
        let d = if HIGHER.contains(k) { y - x } else { x - y };
        let item = ((*k).to_owned(), py_str(Some(a)), py_str(Some(b)));
        if d < -tol {
            worse.push(item);
        } else if d > tol {
            better.push(item);
        }
    }
    for k in INFO.iter().chain(COUNTS.iter()) {
        if !py_eq(rf.get(k), now.get(k)) {
            counts.push(((*k).to_owned(), py_str(rf.get(k)), py_str(now.get(k))));
        }
    }
    (worse, better, counts)
}

/// The sectors' build clock: `BFBC2_NAVKIT_CLOCK` (`Y,M,D,h,m,s`), else now in the local time zone.
fn build_clock() -> (u32, u32) {
    if let Ok(v) = std::env::var("BFBC2_NAVKIT_CLOCK") {
        let p: Vec<u32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if let [y, mo, d, h, mi, s] = p[..] {
            return bc2_navbuild::build::clock_words(y, mo, d, h, mi, s);
        }
    }
    inputs::local_clock()
}

/// The build's log lines, printed at once with six spaces before each (`print(f'      {m}')`).
struct Lines<'a> {
    py: &'a mut Py,
    t0: std::time::Instant,
    err: Option<Fail>,
}

impl bc2_navbuild::stage::Log for Lines<'_> {
    fn line(&mut self, text: &str) {
        if self.err.is_none() {
            match self.py.print(&format!("      {text}")) {
                Ok(()) => self.py.flush_now(),
                Err(e) => self.err = Some(e),
            }
        }
    }

    fn seconds(&self) -> f64 {
        self.t0.elapsed().as_secs_f64()
    }
}

/// `str(e)` of what a level's step raised.
fn message(e: &Fail) -> String {
    match e {
        Fail::Err(e) => e.msg.clone(),
        Fail::Python => "an input the Rust port does not read as NavKit's Python did".to_owned(),
    }
}

/// `build_level(root, lv, out, log)`.
fn build_level(py: &mut Py, r: &Root, lv: &str, out: &str) -> PyResult<()> {
    let inp = inputs::regress_inputs(r, lv, &inputs::quiet_tool).map_err(crate::navshared::fail)?;
    let mut lg = Lines {
        py,
        t0: std::time::Instant::now(),
        err: None,
    };
    let got = if std::env::var_os("BFBC2_LEGACY_NAVBUILD").is_none() {
        k_navbuild::build_level(
            &inp,
            Path::new(out),
            &k_navbuild::KynapseConfig::infantry(false),
            build_clock(),
            &mut lg,
        )
    } else {
        bc2_navbuild::build::build(
            &inp,
            Path::new(out),
            &inputs::settings(false),
            &bc2_navbuild::stage::Switches::default(),
            &bc2_navbuild::walk::WalkSettings::navkit(40.0),
            build_clock(),
            &mut lg,
        )
    };
    if let Some(e) = lg.err {
        return Err(e);
    }
    got.map(|_| ())
        .map_err(|e| Fail::Err(PyErr::new("RuntimeError", e.to_string())))
}

/// The usage (`--help`: exit code 0), or an argument error and the usage (exit code 2).
fn usage(py: &mut Py, error: Option<&str>) -> PyResult<i32> {
    if let Some(e) = error {
        py.print(&format!("navregress: {e}"))?;
    }
    py.print(&docstring(SOURCE))?;
    Ok(if error.is_some() { 2 } else { 0 })
}

/// A level's build, structure and row; the structure's problems by check.
type Measured = (Vec<(String, NValue)>, Vec<(String, Vec<String>)>);

/// One level: built, its structure printed, measured (`navregress.main`'s `try`).
fn level_step(py: &mut Py, r: &Root, lv: &str, out: &str, t0: std::time::Instant) -> PyResult<Measured> {
    build_level(py, r, lv, out)?;
    let problems = crate::navshared::hpdcheck::check(out)?;
    let structure: Vec<(String, Vec<String>)> = crate::navshared::hpdcheck::CHECKS
        .iter()
        .zip(problems)
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| ((*k).to_owned(), v))
        .collect();
    for (k, v) in &structure {
        py.print(&format!("      structure: {k}: {} - {}", v.len(), v[0]))?;
    }
    py.print(&format!(
        "      measuring parity against DICE ({} in)",
        duration(t0.elapsed().as_secs_f64())
    ))?;
    py.flush_now();
    Ok((parity_row(&r.root, lv, out)?, structure))
}

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    // --help and an argument the Python does not read are answered here: the Python would start the whole run
    let mut values = vec![false; args.len()];
    for (i, a) in args.iter().enumerate() {
        if OPTIONS.contains(&a.as_str()) && i + 1 < args.len() {
            values[i + 1] = true;
        }
    }
    for (i, a) in args.iter().enumerate() {
        if values[i] || OPTIONS.contains(&a.as_str()) {
            continue;
        }
        if matches!(a.as_str(), "--help" | "-h" | "/?") {
            return usage(py, None);
        }
        return usage(py, Some(&format!("unknown argument {}", str_repr(a))));
    }
    if args.last().is_some_and(|a| a == "--save") {
        return usage(py, Some("--save needs the name of the run to save"));
    }
    // opt = lambda k, d=None: args[args.index(k) + 1] if k in args else d
    let opt = |k: &str| -> PyResult<Option<&str>> {
        match args.iter().position(|a| a == k) {
            None => Ok(None),
            Some(i) => args
                .get(i + 1)
                .map(|s| Some(s.as_str()))
                .ok_or_else(|| Fail::Err(PyErr::new("IndexError", "list index out of range"))),
        }
    };
    let root = find_opfor(opt("--root")?, "NavKitError")?;
    let levels: Vec<String> = match opt("--levels")? {
        Some(l) if !l.is_empty() => l.split(',').map(str::to_owned).collect(),
        _ => {
            let mut v = Vec::new();
            for lv in LEVELS.iter().chain(ONSLAUGHT.iter()) {
                if reference_of(&root, lv)?.is_some() {
                    v.push((*lv).to_owned());
                }
            }
            v
        }
    };
    let reference = opt("--reference")?.unwrap_or("regression").to_owned();
    let tol = match opt("--tolerance")? {
        Some(t) => py_float(t)?,
        None => 0.05,
    };
    let save = args.iter().any(|a| a == "--save");
    let save_name = opt("--save")?.map(str::to_owned);
    let ref_path = save_path(&root, &reference)?;
    let ref_rows = if pyos::isfile(&ref_path) {
        load_run(&ref_path)?
    } else if !save {
        py.print(&format!(
            "no reference run \"{reference}\" ({ref_path}); make one with: navregress.py --save {reference}"
        ))?;
        return Ok(2);
    } else {
        Vec::new()
    };
    let r = Root::new(&root).map_err(crate::navshared::fail)?;
    let outdir = pyos::join(&bc2_navbuild::inputs::work_of(&root), &["navkit", "regress"])?;
    let last_path = save_path(&root, "regression_last")?;
    let last_rows = if pyos::isfile(&last_path) {
        load_run(&last_path)?
    } else {
        Vec::new()
    };
    pyos::makedirs(&outdir)?;
    let mut est = estimates(&r, &levels, &[&last_rows, &ref_rows]);
    let mut total: f64 = est.iter().sum();
    py.print(&format!(
        "NavKit regression: {} level(s), reference \"{reference}\", tolerance {} points; expected about {}",
        levels.len(),
        float_repr(tol),
        duration(total)
    ))?;
    py.flush_now(); // past every hand-off: the run prints as it goes
    let start = std::time::Instant::now();
    let mut done_est = 0.0;
    let mut timed: Vec<(String, NValue)> = Vec::new();
    let mut rows: Vec<NValue> = Vec::new();
    let mut failed = 0;
    for (n, lv) in levels.iter().enumerate() {
        let t0 = std::time::Instant::now();
        let elapsed = start.elapsed().as_secs_f64();
        let pace = if done_est == 0.0 { 1.0 } else { elapsed / done_est };
        let left = (total - done_est).max(0.0) * pace;
        py.print(&format!(
            "[{}/{}] {lv}: building (about {}); run {} % done, {} so far, about {} left",
            n + 1,
            levels.len(),
            duration(est[n]),
            fixed(100.0 * done_est / total, 0),
            duration(elapsed),
            duration(left)
        ))?;
        py.flush_now();
        let out = pyos::join2(&outdir, &format!("{lv}.hpd"))?;
        let step = level_step(py, &r, lv, &out, t0);
        done_est += est[n];
        let (mut row, structure) = match step {
            Ok(v) => v,
            Err(e) => {
                failed += 1;
                py.print(&format!("FAIL {lv}: {}", message(&e)))?;
                py.flush_now();
                continue;
            }
        };
        let seconds = t0.elapsed().as_secs_f64().round_ties_even() as i128;
        let problems: usize = structure.iter().map(|(_, v)| v.len()).sum();
        row.push(("seconds".to_owned(), NValue::Int(seconds)));
        row.push(("structure_problems".to_owned(), NValue::Int(problems as i128)));
        let row = NValue::Dict(row);
        rows.push(row.clone());
        // re-estimate the levels to come with this run's times
        timed.push((
            lv.clone(),
            NValue::Dict(vec![("seconds".to_owned(), NValue::Int(seconds))]),
        ));
        let rest = &levels[n + 1..];
        if !rest.is_empty() {
            let new = estimates(&r, rest, &[&timed, &last_rows, &ref_rows]);
            for (k, x) in new.iter().enumerate() {
                total += x - est[n + 1 + k];
                est[n + 1 + k] = *x;
            }
        }
        let secs = || fixed(t0.elapsed().as_secs_f64(), 0);
        let Some(rf) = lookup(&ref_rows, lv) else {
            failed += usize::from(!structure.is_empty());
            py.print(&format!(
                "{} {lv}: not in the reference run ({} s)",
                if structure.is_empty() { "new " } else { "FAIL" },
                secs()
            ))?;
            py.flush_now();
            continue;
        };
        let (mut worse, better, counts) = compare(rf, &row, tol);
        if !structure.is_empty() {
            worse.push((
                "structure (hpdcheck)".to_owned(),
                py_str(Some(rf.get("structure_problems").unwrap_or(&NValue::Int(0)))),
                problems.to_string(),
            ));
        }
        failed += usize::from(!worse.is_empty());
        let f = |k: &str, w: usize, p: usize| {
            row.get(k)
                .and_then(NValue::as_f64)
                .map_or_else(|| "None".to_owned(), |x| rjust(&fixed(x, p), w))
        };
        py.print(&format!(
            "{} {} ground {}  extra {}  paired {}  connect {}  over {}  AI {}  ({} s)",
            if worse.is_empty() { "ok  " } else { "FAIL" },
            ljust(lv, 9),
            f("ground", 6, 2),
            f("extra_ground", 6, 2),
            f("nodes_paired", 5, 2),
            f("connectivity", 6, 2),
            f("over_connection", 6, 2),
            f("ai_coverage", 5, 1),
            secs()
        ))?;
        for (k, a, b) in &worse {
            py.print(&format!("       worse:  {k} {a} -> {b}"))?;
        }
        for (k, a, b) in &better {
            py.print(&format!("       better: {k} {a} -> {b}"))?;
        }
        for (k, a, b) in &counts {
            py.print(&format!("       count:  {k} {a} -> {b}"))?;
        }
        py.flush_now();
    }
    let now = crate::clock::now();
    let date = format!("{} {:02}:{:02}", now.date(), now.hour, now.minute);
    let run_of = |name: &str, levels: Vec<NValue>| {
        NValue::Dict(vec![
            ("name".to_owned(), NValue::Str(name.to_owned())),
            ("date".to_owned(), NValue::Str(date.clone())),
            ("levels".to_owned(), NValue::List(levels)),
        ])
    };
    // json.dump(run, open(path, 'w'), indent=1): the text mode's \r\n
    let write = |path: &str, v: &NValue| -> PyResult<()> {
        let text = njson::dumps(v, Some(1));
        std::fs::write(path, text.replace('\n', "\r\n")).map_err(|e| crate::pyproc::os_error(path, &e))
    };
    write(&last_path, &run_of("regression_last", rows.clone()))?;
    if let Some(name) = save_name {
        let mut levels_out = rows.clone();
        if name == reference && !ref_rows.is_empty() {
            // a subset run keeps the other levels' reference rows
            let done: Vec<&str> = rows
                .iter()
                .filter_map(|r| r.get("level").and_then(NValue::as_str))
                .collect();
            levels_out.extend(
                ref_rows
                    .iter()
                    .filter(|(lv, _)| !done.contains(&lv.as_str()))
                    .map(|(_, r)| r.clone()),
            );
        }
        write(&save_path(&root, &name)?, &run_of(&name, levels_out))?;
        py.print(&format!("saved as reference run \"{name}\""))?;
    }
    py.print(&format!(
        "{} ({})",
        if failed == 0 {
            "all passed".to_owned()
        } else {
            format!("{failed} level(s) worse or failed")
        },
        duration(start.elapsed().as_secs_f64())
    ))?;
    Ok(i32::from(failed != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_as_python() {
        // navregress.duration: whole seconds rounded half to even, then minutes, then hours
        assert_eq!(duration(0.4), "0 s");
        assert_eq!(duration(2.5), "2 s");
        assert_eq!(duration(89.4), "89 s");
        assert_eq!(duration(90.0), "2 min");
        assert_eq!(duration(150.0), "2 min");
        assert_eq!(duration(210.0), "4 min");
        assert_eq!(duration(3599.0), "60 min");
        assert_eq!(duration(3600.0), "1 h 00 min");
        assert_eq!(duration(18_125.0), "5 h 02 min");
    }

    #[test]
    fn compare_as_python() {
        let rf = NValue::dict([
            ("ground", NValue::Float(90.0)),
            ("extra_ground", NValue::Float(5.0)),
            ("connectivity", NValue::Null),
            ("nodes_same", NValue::Int(3)),
            ("sectors_candidate", NValue::Int(12)),
        ]);
        let now = NValue::dict([
            ("ground", NValue::Float(89.9)),
            ("extra_ground", NValue::Float(4.0)),
            ("connectivity", NValue::Float(1.0)),
            ("nodes_same", NValue::Float(3.0)),
            ("sectors_candidate", NValue::Int(13)),
        ]);
        let (w, b, c) = compare(&rf, &now, 0.05);
        assert_eq!(w, vec![("ground".to_owned(), "90.0".to_owned(), "89.9".to_owned())]);
        assert_eq!(b, vec![("extra_ground".to_owned(), "5.0".to_owned(), "4.0".to_owned())]);
        // 3 == 3.0 in Python, and a measure missing on both sides is equal: only the changed count is listed
        assert_eq!(
            c,
            vec![("sectors_candidate".to_owned(), "12".to_owned(), "13".to_owned())]
        );
    }

    fn run_args(args: &[&str]) -> (i32, String) {
        let mut py = Py::for_test("navregress");
        let a: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        let code = run(&mut py, &a).unwrap_or(-1);
        (code, py.captured())
    }

    #[test]
    fn help_and_unknown_arguments_never_start_the_run() {
        // NAVREGRESS-HELP: the Python ignores both and starts the whole regression
        let (code, out) = run_args(&["--help"]);
        assert_eq!(code, 0);
        assert!(out.contains("NavKit regression test"), "{out}");
        let (code, out) = run_args(&["--root", "C:\\nowhere", "-h"]);
        assert_eq!(code, 0);
        assert!(out.contains("navregress.py [--levels"), "{out}");
        let (code, out) = run_args(&["--levles", "sp_009"]);
        assert_eq!(code, 2);
        assert!(out.starts_with("navregress: unknown argument '--levles'"), "{out}");
        let (code, out) = run_args(&["--levels", "sp_009", "--save"]);
        assert_eq!(code, 2);
        assert!(out.starts_with("navregress: --save needs"), "{out}");
    }
}
