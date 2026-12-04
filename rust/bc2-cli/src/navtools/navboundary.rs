//! `bfbc2 navboundary <level> [<candidate.hpd>] [--out <folder>] [--region x0,z0,x1,z1] [--root <folder>]`: NavKit's
//! `tools\navboundary.py` (round PX1) over `bc2_navbuild::boundary::diagnose` - the cell-by-cell area boundary
//! diagnostic against DICE's path data. cells.csv, edges.csv, portals.csv and summary.json are the Python's byte for
//! byte (its `csv` module's rows, `round` - numpy's on the edges' coordinates -, `json.dump(indent=1)`); the maps
//! (`overview.png` and `worst_sector.png`, or `region.png`) are raster pictures in the Python's colours without matplotlib's
//! axes, title and legend (navplot). A level without DICE path data, a file the core does not read and a region that
//! is not four numbers hand the command line to the Python.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::too_many_lines,
    reason = "a port of Python: indexes after their lengths are checked, the Python's functions' shape kept"
)]

use bc2_navbuild::boundary::{self, Diagnosis, Kind};
use bc2_navbuild::navdata::{self, GRID};
use bc2_navbuild::pyjson::{self, Value};
use bc2_navbuild::pymath::round_to;

use super::navplot::{Canvas, Rgb, hex};
use super::pycommon::{find_opfor, fixed, original_file, py_float};
use crate::pyfmt::{docstring, float_repr};
use crate::pyos;
use crate::pyproc::{Fail, Py, PyErr, PyResult, os_error, read_file};

const SOURCE: &str = r#""""NavKit: cell-by-cell area boundary diagnostic against DICE's path data (normal pitch, single-layer columns).

  navboundary.py <level> [<candidate.hpd>] [--out <folder>] [--region x0,z0,x1,z1] [--root <folder>]

The candidate defaults to the root's work\\navkit\\regress\\<level>.hpd (navregress.py's build). Every straight
neighbour edge between two cells that both datasets have is classified:
  match      a boundary in both (the two cells are in different areas in DICE's data and in NavKit's)
  missing    a DICE boundary NavKit does not have (NavKit merges the two DICE areas there)
  extra      a NavKit boundary DICE does not have
  (interior) no boundary in either
Per cell: DICE and NavKit area, terrain height and slope, whether the DICE area is a single cell (DICE cuts steep
cells off on their own) and whether NavKit merges the DICE area with others. Columns with more than one floor in
either dataset are left out (counted in the summary).

Measures (summary.json): boundary precision / recall at 0, 1 and 2 cells' tolerance, exact area matches, DICE areas
merged / split, portal count and displacement (each portal's midpoint to the nearest portal midpoint of the other
dataset, both ways), ground in one dataset only.

Writes to --out (default the root's work\\navkit\\boundary\\<level>): cells.csv, edges.csv (non-interior edges),
portals.csv, summary.json, and maps: overview.png (whole level) and worst_sector.png (the 100 m square with the
most missing + extra edges), or region.png for --region.""""#;

/// A value as Python's `str()` prints it.
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => float_repr(*f),
        Value::Str(s) => s.clone(),
        other => pyjson::dumps(other, None),
    }
}

/// One field of a `csv.writer` row.
pub enum Field {
    /// An int.
    I(i64),
    /// A float (written as `str()` writes it).
    F(f64),
    /// Text.
    S(String),
}

/// A `csv.writer` row (minimal quoting, `\r\n`).
pub fn csv_row(out: &mut String, fields: &[Field]) {
    let parts: Vec<String> = fields
        .iter()
        .map(|f| match f {
            Field::I(i) => i.to_string(),
            Field::F(x) => float_repr(*x),
            Field::S(s) => {
                if s.contains([',', '"', '\r', '\n']) {
                    format!("\"{}\"", s.replace('"', "\"\""))
                } else {
                    s.clone()
                }
            }
        })
        .collect();
    let line = parts.join(",");
    out.push_str(if line.is_empty() && fields.len() == 1 {
        "\"\""
    } else {
        &line
    });
    out.push_str("\r\n");
}

/// Writes a file's bytes as `open(path, 'w', newline='')` does (ASCII text).
pub fn write_bytes(path: &str, data: &str) -> PyResult<()> {
    std::fs::write(path, data).map_err(|e| os_error(path, &e))
}

/// numpy's `round(np.float64(x), n)`: `rint(x * 10 ** n) / 10 ** n`.
fn np_round(x: f64, n: i32) -> f64 {
    let p = 10f64.powi(n);
    (x * p).round_ties_even() / p
}

fn heads(names: &[&str]) -> Vec<Field> {
    names.iter().map(|s| Field::S((*s).to_owned())).collect()
}

fn opt_round(v: Option<&Vec<f64>>, k: usize, n: usize) -> Field {
    v.map_or_else(|| Field::S(String::new()), |h| Field::F(round_to(h[k], n)))
}

/// `export(out, cells, edges, portals)`.
fn export(out: &str, d: &Diagnosis) -> PyResult<()> {
    let c = &d.cells;
    let mut t = String::new();
    csv_row(
        &mut t,
        &heads(&[
            "x",
            "z",
            "dice_area",
            "navkit_area",
            "height",
            "slope_deg",
            "dice_single_cell",
            "dice_area_merged",
        ]),
    );
    for (k, ij) in c.ij.iter().enumerate() {
        csv_row(
            &mut t,
            &[
                Field::F(round_to(ij[0] as f64 * GRID, 2)),
                Field::F(round_to(ij[1] as f64 * GRID, 2)),
                Field::I(c.dice_area[k]),
                Field::I(c.navkit_area[k]),
                opt_round(c.height.as_ref(), k, 3),
                opt_round(c.slope.as_ref(), k, 1),
                Field::I(i64::from(c.dice_single[k])),
                Field::I(i64::from(c.dice_merged[k])),
            ],
        );
    }
    write_bytes(&pyos::join2(out, "cells.csv")?, &t)?;
    let mut t = String::new();
    csv_row(
        &mut t,
        &heads(&[
            "x",
            "z",
            "along",
            "kind",
            "dice_area_a",
            "dice_area_b",
            "navkit_area_a",
            "navkit_area_b",
            "height_step",
        ]),
    );
    let e = &d.edges;
    for k in 0..e.kind.len() {
        if e.kind[k] == Kind::Interior {
            continue;
        }
        let (p, q, m) = (e.p[k], e.q[k], e.mid[k]);
        csv_row(
            &mut t,
            &[
                Field::F(np_round(m[0] as f64 / 2.0 * GRID, 2)),
                Field::F(np_round(m[1] as f64 / 2.0 * GRID, 2)),
                Field::S(if m[0] % 2 != 0 { "z" } else { "x" }.into()),
                Field::S(e.kind[k].word().into()),
                Field::I(c.dice_area[p]),
                Field::I(c.dice_area[q]),
                Field::I(c.navkit_area[p]),
                Field::I(c.navkit_area[q]),
                c.height.as_ref().map_or_else(
                    || Field::S(String::new()),
                    |h| Field::F(round_to((h[q] - h[p]).abs(), 3)),
                ),
            ],
        );
    }
    write_bytes(&pyos::join2(out, "edges.csv")?, &t)?;
    let mut t = String::new();
    csv_row(&mut t, &heads(&["source", "x", "z", "length"]));
    for (name, list) in [("dice", &d.portals_dice), ("navkit", &d.portals_navkit)] {
        for p in list {
            csv_row(
                &mut t,
                &[
                    Field::S(name.into()),
                    Field::F(round_to(p[0], 2)),
                    Field::F(round_to(p[1], 2)),
                    Field::F(round_to(p[2], 2)),
                ],
            );
        }
    }
    write_bytes(&pyos::join2(out, "portals.csv")?, &t)
}

/// `render(path, cells, edges, portals, only, region, title)` as a raster picture (navplot).
fn render(path: &str, d: &Diagnosis, region: [f64; 4]) -> PyResult<()> {
    let [x0, z0, x1, z1] = region;
    let mut cv = Canvas::world(region, 1200, [255, 255, 255]);
    let inside = |x: f64, z: f64| x0 <= x && x <= x1 && z0 <= z && z <= z1;
    let c = &d.cells;
    for (k, ij) in c.ij.iter().enumerate() {
        let (x, z) = (ij[0] as f64 * GRID, ij[1] as f64 * GRID);
        if inside(x, z) {
            let col: Rgb = match &c.slope {
                // matplotlib's Greys from 0 (white) to 50 degrees (black)
                Some(s) => {
                    let g = (255.0 * (1.0 - (s[k] / 50.0).clamp(0.0, 1.0))).round() as u8;
                    [g, g, g]
                }
                None => [217, 217, 217],
            };
            cv.cell(x, z, GRID, col);
        }
    }
    for (only, colour) in [(&d.only_dice, "#d6a400"), (&d.only_navkit, "#7a3db8")] {
        for ij in only {
            let (x, z) = (ij[0] as f64 * GRID, ij[1] as f64 * GRID);
            if inside(x, z) {
                cv.cell(x, z, GRID, hex(colour));
            }
        }
    }
    let ring = (cv.scale() * GRID * 0.8).round().max(2.0) as i64;
    for (k, ij) in c.ij.iter().enumerate() {
        let (x, z) = (ij[0] as f64 * GRID, ij[1] as f64 * GRID);
        if c.dice_single[k] && inside(x, z) {
            let (u, v) = cv.at(x, z);
            cv.ring(u, v, ring, hex("#e0007a"));
        }
    }
    for (kind, colour) in [
        (Kind::Match, "#1a9850"),
        (Kind::Missing, "#d73027"),
        (Kind::Extra, "#4575b4"),
    ] {
        let e = &d.edges;
        for k in 0..e.kind.len() {
            if e.kind[k] != kind {
                continue;
            }
            let m = e.mid[k];
            let (mx, mz) = (m[0] as f64 / 2.0 * GRID, m[1] as f64 / 2.0 * GRID);
            if !inside(mx, mz) {
                continue;
            }
            let h = GRID / 2.0;
            let (a, b) = if m[0] % 2 == 1 || m[0] % 2 == -1 {
                ((mx, mz - h), (mx, mz + h))
            } else {
                ((mx - h, mz), (mx + h, mz))
            };
            let (pa, pb) = (cv.at(a.0, a.1), cv.at(b.0, b.1));
            cv.line(pa, pb, hex(colour));
        }
    }
    for (list, colour, diagonal) in [
        (&d.portals_dice, "#000000", true),
        (&d.portals_navkit, "#ff7f00", false),
    ] {
        for p in list {
            if inside(p[0], p[1]) {
                let (u, v) = cv.at(p[0], p[1]);
                cv.mark(u, v, 3, diagonal, hex(colour));
            }
        }
    }
    cv.save(path)
}

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    let opt = |k: &str| -> PyResult<Option<&str>> {
        match args.iter().position(|a| a == k) {
            None => Ok(None),
            Some(i) => args.get(i + 1).map(|s| Some(s.as_str())).ok_or(Fail::Python),
        }
    };
    let pos: Vec<&String> = args
        .iter()
        .enumerate()
        .filter(|(k, a)| !a.starts_with("--") && (*k == 0 || !args[k - 1].starts_with("--")))
        .map(|(_, a)| a)
        .collect();
    if pos.is_empty() {
        py.print(&docstring(SOURCE))?;
        return Ok(2);
    }
    if !pos[0].is_ascii() {
        return Err(Fail::Python);
    }
    let lv = pos[0].to_ascii_lowercase();
    let root = find_opfor(opt("--root")?, "NavKitError")?;
    let cand_path = match pos.get(1) {
        Some(p) => (*p).clone(),
        None => pyos::join(&bc2_navbuild::inputs::work_of(&root), &["navkit", "regress", &format!("{lv}.hpd")])?,
    };
    if !pyos::isfile(&cand_path) {
        return Err(Fail::Err(PyErr::new(
            "FileNotFoundError",
            format!("no NavKit file {cand_path} (build it with navregress.py --levels {lv})"),
        )));
    }
    let out = match opt("--out")?.filter(|s| !s.is_empty()) {
        Some(o) => o.to_owned(),
        None => pyos::join(&bc2_navbuild::inputs::work_of(&root), &["navkit", "boundary", &lv])?,
    };
    pyos::makedirs(&out)?;
    let t = std::time::Instant::now();
    let installed = pyos::join(
        &bc2_navbuild::inputs::game_of(&root),
        &[
            "Output",
            "win32",
            "ai",
            "levels",
            &lv,
            "infantry",
            "pathdata.hpd",
        ],
    )?;
    let reference = original_file(&installed)?.ok_or(Fail::Python)?;
    let load = |p: &str| -> PyResult<navdata::NavData> {
        let data = read_file(p)?;
        let f = bc2_formats::hpd::parse(&data).map_err(|_| Fail::Python)?;
        navdata::build(std::path::Path::new(p), &f, None).map_err(|_| Fail::Python)
    };
    let rnav = load(&reference)?;
    let cnav = load(&cand_path)?;
    let hf = match bc2_navbuild::inputs::level_terrain(&root, &lv, &bc2_navbuild::inputs::quiet_tool) {
        Ok(h) => h,
        Err(bc2_navbuild::ntpath::Fail::Raised(r)) => {
            py.print(&format!("no terrain heights ({}); maps without slope", r.msg))?;
            None
        }
        Err(e) => return Err(crate::navshared::fail(e)),
    };
    let mut d = boundary::diagnose(&rnav, &cnav, hf.as_ref());
    let now = crate::clock::now();
    d.summary.extend([
        ("level".into(), Value::Str(lv.clone())),
        ("candidate".into(), Value::Str(cand_path.clone())),
        (
            "date".into(),
            Value::Str(format!("{} {:02}:{:02}", now.date(), now.hour, now.minute)),
        ),
    ]);
    export(&out, &d)?;
    if let Some(r) = opt("--region")? {
        let v = r.split(',').map(py_float).collect::<PyResult<Vec<f64>>>()?;
        let Ok(region) = <[f64; 4]>::try_from(v) else {
            return Err(Fail::Python); // not four values: the Python's unpacking error
        };
        render(&pyos::join2(&out, "region.png")?, &d, region)?;
    } else {
        let ij = &d.cells.ij;
        let whole = if ij.is_empty() {
            [0.0, 0.0, 100.0, 100.0]
        } else {
            let xs = ij.iter().map(|c| c[0] as f64 * GRID);
            let zs = ij.iter().map(|c| c[1] as f64 * GRID);
            [
                xs.clone().fold(f64::INFINITY, f64::min) - 5.0,
                zs.clone().fold(f64::INFINITY, f64::min) - 5.0,
                xs.fold(f64::NEG_INFINITY, f64::max) + 5.0,
                zs.fold(f64::NEG_INFINITY, f64::max) + 5.0,
            ]
        };
        render(&pyos::join2(&out, "overview.png")?, &d, whole)?;
        if let Some(w) = boundary::worst_square(&d.edges, 100.0) {
            d.summary.push((
                "worst_square".into(),
                Value::List(w.iter().map(|&x| Value::Float(x)).collect()),
            ));
            render(&pyos::join2(&out, "worst_sector.png")?, &d, w)?;
        }
    }
    let text = pyjson::dumps(&Value::Dict(d.summary.clone()), Some(1));
    pyos::write_text_plain(&pyos::join2(&out, "summary.json")?, &text)?;
    for k in [
        "shared_cells",
        "match",
        "missing",
        "extra",
        "boundary_precision_0",
        "boundary_recall_0",
        "boundary_precision_1",
        "boundary_recall_1",
        "boundary_precision_2",
        "boundary_recall_2",
        "exact_areas_pct",
        "dice_areas_merged_by_navkit",
        "dice_areas_split_by_navkit",
        "portals_dice",
        "portals_navkit",
        "portal_displacement_dice_to_navkit_median",
        "dice_portals_within_1m",
    ] {
        let v = d
            .summary
            .iter()
            .find(|(n, _)| n == k)
            .map_or(Value::Null, |(_, v)| v.clone());
        py.print(&format!("  {k:<42} {}", py_str(&v)))?;
    }
    py.print(&format!("wrote {out} ({} s)", fixed(t.elapsed().as_secs_f64(), 0)))?;
    Ok(0)
}
