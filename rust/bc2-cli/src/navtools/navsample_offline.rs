//! `bfbc2 navsample_offline <compare|sample|like|validate|stage> ...`: Rust CLI over `bc2_navbuild::sampler`.
#![allow(clippy::indexing_slicing, reason = "CLI argument parsing over validated lengths")]

use bc2_navbuild::sampler::compare::{FileColumns, compare};

use crate::navkit::project::Project;
use crate::navkit::sample::{Opts, offline};
use crate::navtools::pycommon::find_opfor;
use crate::pyproc::{Fail, Py, PyErr, PyResult};

const USAGE: &str = "\
navsample_offline: offline physics sampling over bc2_navbuild::sampler
Usage:
  bfbc2 navsample_offline compare <a.bin> <b.bin>
  bfbc2 navsample_offline sample <level> [--pitch 0.8|0.2] [--opfor <folder>] [--out <folder>]
  bfbc2 navsample_offline like <level> <in-game.bin>... [--opfor <folder>]
  bfbc2 navsample_offline validate <level> <in-game.bin>... [--opfor <folder>]
  bfbc2 navsample_offline stage <stage-folder> --level <name> --base <base> [--opfor <folder>]";

fn opt<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].as_str())
}

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        py.print(USAGE)?;
        return Ok(0);
    }
    match args[0].as_str() {
        "compare" => {
            if args.len() < 3 {
                return Err(Fail::Err(PyErr::new("ValueError", "compare needs two .bin files")));
            }
            let mut ca = FileColumns::open(&args[1]).map_err(|e| Fail::Err(PyErr::new("OSError", e.to_string())))?;
            let mut cb = FileColumns::open(&args[2]).map_err(|e| Fail::Err(PyErr::new("OSError", e.to_string())))?;
            let rows = compare(&mut ca, &mut cb, 0.25).map_err(|e| Fail::Err(PyErr::new("OSError", e.to_string())))?;
            let line: Vec<String> = rows.iter().map(|(k, v)| format!("{k}={v:.4}")).collect();
            py.print(&line.join(", "))?;
            Ok(0)
        }
        "sample" | "like" | "validate" | "stage" => {
            let root = find_opfor(opt(args, "--opfor"), "RuntimeError")?;
            let pr = Project::new(Some(&root))?;
            let o = Opts {
                pitch: opt(args, "--pitch"),
                out: opt(args, "--out"),
                stage: (args[0] == "stage").then(|| args.get(1).map(String::as_str)).flatten(),
                base: opt(args, "--base"),
            };
            let mut forwarded: Vec<String> = Vec::new();
            if args[0] == "stage" {
                if let Some(lv) = opt(args, "--level") {
                    forwarded.push(lv.to_owned());
                }
            } else if let Some(lv) = args.get(1) {
                forwarded.push(lv.clone());
                if matches!(args[0].as_str(), "like" | "validate") {
                    forwarded.push("--like".to_owned());
                    forwarded.extend(args[2..].iter().cloned());
                }
            }
            offline(py, &pr, &forwarded, &o)
        }
        _ => {
            py.print(USAGE)?;
            Ok(1)
        }
    }
}
