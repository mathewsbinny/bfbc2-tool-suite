//! `bfbc2 sample_all [--pitch 0.2] [--levels a,b] [--smoke lv] [--budget N] [--log <file>] [--root <folder>]`:
//! Batch sampler over `crate::navkit::sample::offline` (zero Python).

use std::io::Write;
use std::time::Instant;

use super::pycommon::{find_opfor, py_float, py_int};
use crate::navkit::project::Project;
use crate::navkit::sample::{Opts, offline};
use crate::pyos;
use crate::pyproc::{Py, PyErr, PyResult};

const LEVELS: &[&str] = &[
    "sp_01",
    "sp_02",
    "sp_03",
    "sp_04",
    "sp_003_b",
    "sp_004_b",
    "sp_005",
    "sp_005_b",
    "sp_006",
    "sp_007",
    "sp_008",
    "sp_008_b",
    "sp_009",
    "ons_mp_002",
    "ons_mp_004",
];

#[allow(
    clippy::too_many_lines,
    clippy::indexing_slicing,
    reason = "CLI argument parsing and batch driver"
)]
pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    let mut opts: Vec<(&str, &str)> = Vec::new();
    for w in args.windows(2) {
        if let Some(slot) = opts.iter_mut().find(|(k, _)| *k == w[0]) {
            slot.1 = &w[1];
        } else {
            opts.push((&w[0], &w[1]));
        }
    }
    let get = |k: &str| opts.iter().find(|(o, _)| *o == k).map(|(_, v)| *v);
    let pitch = match get("--pitch") {
        Some(p) => py_float(p)?,
        None => 0.2,
    };
    if let Some(b) = get("--budget") {
        let _ = py_int(b)?;
    }
    // round BFO-DATA4: --root (battlefield-opfor, a game install or a legacy folder), its game data and work folder
    let root = find_opfor(get("--root").filter(|r| !r.is_empty()), "navkit.NavKitError")?;
    let pr = match Project::new(Some(&root)) {
        Ok(pr) => pr,
        Err(crate::pyproc::Fail::Err(e)) if e.kind == "NavKitError" => {
            return Err(PyErr::new("navkit.NavKitError", e.msg).into());
        }
        Err(e) => return Err(e),
    };
    let levels: Vec<String> = match get("--levels") {
        Some(s) => s.split(',').filter(|x| !x.is_empty()).map(ToOwned::to_owned).collect(),
        None => LEVELS.iter().map(|&s| s.to_owned()).collect(),
    };
    let smoke = get("--smoke").map(ToOwned::to_owned);
    let mut order: Vec<String> = Vec::with_capacity(levels.len() + 1);
    if let Some(ref sm) = smoke {
        order.push(sm.clone());
    }
    for lv in levels {
        if smoke.as_deref() != Some(lv.as_str()) {
            order.push(lv);
        }
    }
    let log_path = get("--log").map_or_else(
        || format!("{}\\navsample\\sample_all.log", pr.work),
        ToOwned::to_owned,
    );
    if let Some(parent) = std::path::Path::new(&log_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut logf = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();
    let mut emit = |py: &mut Py, msg: &str| {
        let _ = py.print(msg);
        if let Some(f) = logf.as_mut() {
            let _ = writeln!(f, "{msg}");
        }
    };
    let pitch_str = format!("{pitch}");
    let t0 = Instant::now();
    emit(
        py,
        &format!(
            "== sample_all: {} levels at pitch {pitch}: {}",
            order.len(),
            order.join(", ")
        ),
    );
    let mut done = Vec::new();
    let mut failed: Vec<(String, String)> = Vec::new();
    for (idx, lv) in order.iter().enumerate() {
        let t1 = Instant::now();
        let o = Opts {
            pitch: Some(&pitch_str),
            out: None,
            stage: None,
            base: None,
        };
        let lv_args = vec![lv.clone()];
        match offline(py, &pr, &lv_args, &o) {
            Ok(0) => {
                done.push(lv.clone());
                emit(
                    py,
                    &format!(
                        "[{}/{}] {lv}: done in {:.1} min (total {:.0} min)",
                        idx + 1,
                        order.len(),
                        t1.elapsed().as_secs_f64() / 60.0,
                        t0.elapsed().as_secs_f64() / 60.0
                    ),
                );
            }
            Ok(code) => {
                let err = format!("exit code {code}");
                emit(py, &format!("[{}/{}] {lv}: FAILED - {err}", idx + 1, order.len()));
                failed.push((lv.clone(), err));
                if smoke.as_deref() == Some(lv.as_str()) {
                    emit(py, "smoke test failed - stopping");
                    break;
                }
            }
            Err(e) => {
                let err = format!("{e:?}");
                emit(py, &format!("[{}/{}] {lv}: FAILED - {err}", idx + 1, order.len()));
                failed.push((lv.clone(), err));
                if smoke.as_deref() == Some(lv.as_str()) {
                    emit(py, "smoke test failed - stopping");
                    break;
                }
            }
        }
    }
    emit(
        py,
        &format!(
            "== sample_all finished in {:.0} min: {} done, {} failed",
            t0.elapsed().as_secs_f64() / 60.0,
            done.len(),
            failed.len()
        ),
    );
    Ok(i32::from(!failed.is_empty()))
}
