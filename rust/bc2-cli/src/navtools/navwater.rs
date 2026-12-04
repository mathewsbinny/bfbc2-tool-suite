//! `bfbc2 navwater [level ...] [--candidate <pattern with {lv}>] [--json out.json] [--root <folder>]`: NavKit's
//! `tools\navwater.py` (round PX1) over `bc2_navbuild::waterdepth` - water depth against path-data coverage, per
//! level and over all, printed and saved as the Python does. A level without DICE path data, a file the core does not
//! read and a terrain the port does not name as the Python does hand the command line to the Python.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    reason = "a port of Python: indexes after their lengths are checked, the Python's functions' shape kept"
)]

use bc2_navbuild::pyjson::{self, Value};
use bc2_navbuild::waterdepth::{self, BANDS};

use super::navparity::LEVELS;
use super::pycommon::{find_opfor, fixed, original_file, rjust};
use crate::pyfmt::thousands;
use crate::pyos;
use crate::pyproc::{Fail, Py, PyResult, read_file};

/// `level.terrain_name` of a binary partition (`None`: the partition has no terrain entity).
pub fn terrain_name(part: &str) -> PyResult<Option<String>> {
    let f = bc2_formats::dbx::read(part).map_err(|_| Fail::Python)?;
    for el in f.instances() {
        if f.attr(el, "type").unwrap_or("").ends_with(".TerrainEntityData") {
            let r = f.child(el, "TerrainAsset").and_then(|a| f.attr(a, "ref")).unwrap_or("");
            let parts: Vec<&str> = r.split('/').collect();
            return Ok((parts.len() >= 3).then(|| parts[1].to_lowercase()));
        }
    }
    Ok(None)
}

/// `water.read(folder, name)`'s mesh: (vertices, triangles), or `None` without a water mesh file.
pub fn water_mesh(folder: &str, name: &str) -> PyResult<Option<bc2_formats::water::WaterMesh>> {
    let want = format!("{}.water.mesh.res", name.to_lowercase());
    let mut mesh = None;
    if pyos::isdir(folder) {
        for (root, _, files) in pyos::walk(folder)? {
            for f in files {
                if f.to_lowercase() == want {
                    mesh = Some(pyos::join2(&root, &f)?);
                }
            }
        }
    }
    let Some(mesh) = mesh else { return Ok(None) };
    let data = read_file(&mesh)?;
    Ok(Some(bc2_formats::water::parse_mesh(&data).map_err(|_| Fail::Python)?))
}

/// The level's terrain name as `navwater.level_report` finds it (the first partition per folder, Package first).
fn navwater_terrain(root: &str, lv: &str) -> PyResult<Option<String>> {
    for b in ["pkg", "dist"] {
        let mut name = None;
        for f in pyos::glob(&pyos::join(&bc2_navbuild::inputs::work_of(&root), &["levels", lv, b, "levels", "*.dbx"])?)? {
            if pyos::splitext(&pyos::basename(&f)?).0.to_lowercase() == lv {
                name = terrain_name(&f)?;
                break;
            }
        }
        if name.as_deref().is_some_and(|n| !n.is_empty()) {
            return Ok(name);
        }
    }
    Ok(None)
}

fn hpd_cells(path: &str) -> PyResult<waterdepth::CellMap> {
    let data = read_file(path)?;
    let f = bc2_formats::hpd::parse(&data).map_err(|_| Fail::Python)?;
    waterdepth::cells(&f).ok_or(Fail::Python)
}

/// `level_report(root, lv, candidate)`: the report, or `None` (no water: its line printed).
fn level_report(py: &mut Py, root: &str, lv: &str, candidate: &str) -> PyResult<Option<Vec<(String, Value)>>> {
    let installed = pyos::join(
        &bc2_navbuild::inputs::game_of(&root),
        &[
            "Output",
            "win32",
            "ai",
            "levels",
            lv,
            "infantry",
            "pathdata.hpd",
        ],
    )?;
    let reference = original_file(&installed)?;
    let name = navwater_terrain(root, lv)?;
    let tool = &bc2_navbuild::inputs::quiet_tool;
    // heightfield_of(name=name) reads the terrain named; the core's names it from the first partition
    let found =
        bc2_navbuild::inputs::heightfield_of(root, lv, &mut |_| Ok(()), tool).map_err(crate::navshared::fail)?;
    if name.as_ref().is_some_and(|n| *n != found) {
        return Err(Fail::Python);
    }
    let hf = bc2_navbuild::inputs::level_terrain(root, lv, tool).map_err(crate::navshared::fail)?;
    let w = water_mesh(
        &pyos::join(&bc2_navbuild::inputs::work_of(&root), &["levels", lv, "terrain"])?,
        name.as_deref().unwrap_or(lv),
    )?;
    let Some(w) = w.filter(|w| !w.triangles.is_empty()) else {
        py.print(&format!("{lv}: no water"))?;
        return Ok(None);
    };
    let reference = reference.ok_or(Fail::Python)?;
    let d = hpd_cells(&reference)?;
    let n = hpd_cells(candidate)?;
    waterdepth::report(lv, &d, &n, hf.as_ref(), &w.vertices, &w.triangles)
        .map(Some)
        .ok_or(Fail::Python)
}

fn get<'a>(r: &'a [(String, Value)], k: &str) -> &'a Value {
    r.iter().find(|(n, _)| n == k).map_or(&Value::Null, |(_, v)| v)
}

fn int(v: &Value) -> i128 {
    match v {
        Value::Int(i) => *i,
        _ => 0,
    }
}

fn float(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    let opt = |k: &str| -> PyResult<Option<&str>> {
        match args.iter().position(|a| a == k) {
            None => Ok(None),
            Some(i) => args.get(i + 1).map(|s| Some(s.as_str())).ok_or(Fail::Python),
        }
    };
    let root = find_opfor(opt("--root")?, "NavKitError")?;
    let pattern = match opt("--candidate")? {
        Some(p) => p.to_owned(),
        None => pyos::join(&bc2_navbuild::inputs::work_of(&root), &["navbuild", "{lv}_W.hpd"])?,
    };
    let skip = [opt("--candidate")?, opt("--json")?, opt("--root")?];
    let mut levels: Vec<String> = args
        .iter()
        .filter(|a| !a.starts_with("--") && !skip.contains(&Some(a.as_str())))
        .cloned()
        .collect();
    if levels.is_empty() {
        levels = LEVELS
            .iter()
            .filter(|lv| !matches!(**lv, "sp_006" | "sp_009"))
            .map(|s| (*s).to_owned())
            .collect();
    }
    let mut reports = Vec::new();
    // totals per band: [NavKit, NavKit in DICE, DICE]
    let mut totals = [[0i128; 3]; BANDS.len()];
    for lv in &levels {
        let Some(r) = level_report(py, &root, lv, &pattern.replace("{lv}", lv))? else {
            continue;
        };
        let lim = match float(get(&r, "dice_depth_limit")) {
            Some(l) => format!("{} m", fixed(l, 2)),
            None => "n/a (no DICE ground under water)".to_owned(),
        };
        let pct = float(get(&r, "navkit_deeper_pct_of_extra")).unwrap_or(0.0);
        py.print(&format!(
            "\n{lv}: NavKit {} floors, DICE {}; DICE under water {}, 99.9 % of it within {lim}; NavKit deeper than that: {} ({} % of NavKit's extra ground {})",
            thousands(int(get(&r, "navkit_cells"))),
            thousands(int(get(&r, "dice_cells"))),
            thousands(int(get(&r, "dice_under_water"))),
            thousands(int(get(&r, "navkit_deeper_than_dice"))),
            crate::pyfmt::float_repr(pct),
            thousands(int(get(&r, "extra_cells")))
        ))?;
        if let Value::List(bands) = get(&r, "bands") {
            for (n, b) in bands.iter().enumerate() {
                let (nk, nd, d) = (
                    int(b.get("navkit").unwrap_or(&Value::Null)),
                    int(b.get("navkit_in_dice").unwrap_or(&Value::Null)),
                    int(b.get("dice").unwrap_or(&Value::Null)),
                );
                totals[n][0] += nk;
                totals[n][1] += nd;
                totals[n][2] += d;
                if nk != 0 || d != 0 {
                    let share = match b.get("share").and_then(float) {
                        Some(s) => format!("{} %", rjust(&fixed(s, 1), 5)),
                        None => "   -   ".to_owned(),
                    };
                    py.print(&format!(
                        "  {:<36} NavKit {}  DICE has {share}   DICE cells {}",
                        BANDS[n].2,
                        rjust(&thousands(nk), 9),
                        rjust(&thousands(d), 9)
                    ))?;
                }
            }
        }
        reports.push(r);
    }
    py.print(&format!("\nall {} levels:", reports.len()))?;
    for (n, &(_, _, label)) in BANDS.iter().enumerate() {
        let [nk, both, d] = totals[n];
        if nk != 0 || d != 0 {
            let share = if nk != 0 { 100.0 * both as f64 / nk as f64 } else { 0.0 };
            py.print(&format!(
                "  {label:<36} NavKit {}  DICE has {} %   DICE cells {}",
                rjust(&thousands(nk), 9),
                rjust(&fixed(share, 1), 5),
                rjust(&thousands(d), 9)
            ))?;
        }
    }
    let sum = |k: &str| reports.iter().map(|r| int(get(r, k))).sum::<i128>();
    let (ex, wet, deep) = (
        sum("extra_cells"),
        sum("extra_under_water"),
        sum("navkit_deeper_than_dice"),
    );
    let den = ex.max(1) as f64;
    py.print(&format!(
        "  NavKit extra ground under water: {} of {} floors ({} %); deeper than DICE goes on the level: {} ({} %)",
        thousands(wet),
        thousands(ex),
        fixed(100.0 * wet as f64 / den, 1),
        thousands(deep),
        fixed(100.0 * deep as f64 / den, 1)
    ))?;
    let lims: Vec<f64> = reports
        .iter()
        .filter_map(|r| float(get(r, "dice_depth_limit")))
        .collect();
    if !lims.is_empty() {
        let mut s = lims.clone();
        s.sort_by(f64::total_cmp);
        let m = s.len();
        let med = if m % 2 == 1 {
            s[m / 2]
        } else {
            (s[m / 2 - 1] + s[m / 2]) / 2.0
        };
        // Python's min / max: the first of equals (no NaN here)
        let lo = lims.iter().copied().fold(lims[0], |a, v| if v < a { v } else { a });
        let hi = lims.iter().copied().fold(lims[0], |a, v| if v > a { v } else { a });
        py.print(&format!(
            "  DICE's depth limit per level (99.9 % of its ground under water is within): {} - {} m, median {} m",
            fixed(lo, 2),
            fixed(hi, 2),
            fixed(med, 2)
        ))?;
    }
    if let Some(j) = opt("--json")?.filter(|s| !s.is_empty()) {
        let v = Value::List(reports.into_iter().map(Value::Dict).collect());
        pyos::write_text_plain(j, &pyjson::dumps(&v, Some(1)))?;
    }
    Ok(0)
}
