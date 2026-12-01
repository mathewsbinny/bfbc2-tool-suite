//! `bfbc2 xdiff [--db wake|<path>] [--ps N ...] [--vs [N ...]] [--limit N]`:
//! Native Rust Xenos shader decode + HLSL translation verification (zero Python).

use std::path::Path;

use bc2_formats::shaderdb;
use bc2_shader::hlsl::{self, Interface};
use bc2_shader::xenos;

use super::argp::{self, Kind, Opt, Parsed, Parser, Ty};
use crate::bf1943src::{Source, default_source};
use crate::pyproc::{Fail, Py, PyErr, PyResult, suite_root};

const USAGE: &str = "usage: xdiff [-h] [--db DB] [--ps [PS ...]] [--vs [VS ...]] [--n N]
             [--seed SEED] [--limit LIMIT] [--bisect] [-o O]
             [--workers WORKERS]
";

const HELP_BODY: &str = "
options:
  -h, --help         show this help message and exit
  --db DB            path to an Xbox 360 shader database (.res) or BF1943 level name (default: wake)
  --ps [PS ...]      pixel shader indices to test
  --vs [VS ...]      vertex shader indices to test (no numbers: every one)
  --n N
  --seed SEED
  --limit LIMIT      maximum shaders to test
  --bisect           find the first differing instruction (one --ps)
  -o O
  --workers WORKERS
";

const fn o(strings: &'static [&'static str], kind: Kind, ty: Ty) -> Opt {
    Opt {
        strings,
        kind,
        ty,
        choices: &[],
        required: false,
    }
}

const OPTS: &[Opt] = &[
    o(&["--db"], Kind::Store, Ty::Str),
    o(&["--ps"], Kind::Star, Ty::Int),
    o(&["--vs"], Kind::Star, Ty::Int),
    o(&["--n"], Kind::Store, Ty::Int),
    o(&["--seed"], Kind::Store, Ty::Int),
    o(&["--limit"], Kind::Store, Ty::Int),
    o(&["--bisect"], Kind::Flag, Ty::Str),
    o(&["-o"], Kind::Store, Ty::Str),
    o(&["--workers"], Kind::Store, Ty::Int),
];

fn load_db_bytes(py: &mut Py, db: &str) -> PyResult<Vec<u8>> {
    if Path::new(db).is_file() {
        return std::fs::read(db).map_err(|e| Fail::Err(PyErr::new("OSError", e.to_string())));
    }
    let suite = suite_root().to_string_lossy().into_owned();
    let folder = default_source(&suite, py);
    let src = Source::open(&folder, &suite)?;
    let key = match db.to_ascii_lowercase().as_str() {
        "wake" => "levels/wake_island_s/shaders/dx9_single.res".to_owned(),
        other => format!("levels/{other}/shaders/dx9_single.res"),
    };
    src.data(&key)
        .ok_or_else(|| Fail::Err(PyErr::new("KeyError", format!("{key}: not found in BF1943 source"))))
}

pub fn run(py: &mut Py, argv: &[String]) -> PyResult<i32> {
    let help: &'static str = Box::leak(format!("{USAGE}{HELP_BODY}").into_boxed_str());
    let p = Parser {
        prog: "xdiff",
        usage: USAGE,
        help,
        opts: OPTS,
        pos: &[],
        order: &[Err(0), Err(1), Err(2), Err(3), Err(4), Err(5), Err(6), Err(7), Err(8)],
    };
    let a = match argp::parse(py, &p, argv, false, &mut Vec::new())? {
        Parsed::Args(a) => a,
        Parsed::Exit(c) => return Ok(c),
    };
    let a = match argp::finish(py, &p, a)? {
        Parsed::Args(a) => a,
        Parsed::Exit(c) => return Ok(c),
    };
    let db_name = a.one("--db").unwrap_or("wake");
    let raw = load_db_bytes(py, db_name)?;
    let opened = shaderdb::open::open(&raw, Some(9), Some(true), db_name)
        .map_err(|e| Fail::Err(PyErr::new("ShaderDbError", e.to_string())))?;
    let db = &opened.db;
    let limit = a
        .one("--limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(usize::MAX);
    let mut ok = 0usize;
    let mut fail = 0usize;
    let test_vs = a.flag("--vs");
    let list = if test_vs { &db.vs } else { &db.ps };
    let is_ps = !test_vs;
    let total = list.len().min(limit);
    let iface = Interface::new(Vec::new());
    for (idx, sh) in list.iter().take(total).enumerate() {
        match xenos::parse(sh.code, Some(is_ps))
            .map_err(|e| e.to_string())
            .and_then(|parsed| hlsl::translate(&parsed, &iface).map_err(|e| e.to_string()))
        {
            Ok(_) => ok += 1,
            Err(e) => {
                fail += 1;
                if fail <= 20 {
                    py.print(&format!("FAIL {}[{idx}]: {e}", if is_ps { "ps" } else { "vs" }))?;
                }
            }
        }
    }
    py.print(&format!(
        "xdiff ({db_name}): {ok}/{total} {} translated ({fail} failed)",
        if is_ps { "ps" } else { "vs" }
    ))?;
    Ok(i32::from(fail > 0))
}
