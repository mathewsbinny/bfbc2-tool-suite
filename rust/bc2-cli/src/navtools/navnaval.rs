//! `bfbc2 navnaval`: Naval / water navigation mesh builder (`WW2-NAV1`) using `bc2_navbuild::naval`
//! and `k_navbuild::build_naval_hpd`. Produces Kynapse-compatible `pathdata.hpd` water meshes plus
//! `<level>.naval.traversal.json` amphibious beach-landing links (`bfbc2-traversal` v2).

use std::path::{Path, PathBuf};

use bc2_navbuild::build;
use bc2_navbuild::inputs;
use bc2_navbuild::naval::{self, NavalProfile};
use bc2_navbuild::stage::Log;
use bc2_navbuild::vehicle;
use bc2_navbuild::walk::Samples;

use super::pycommon::find_opfor;
use crate::navshared::hpdcheck;
use crate::navshared::parityrow::level_xml;
use crate::pyproc::{Fail, Py, PyResult};

const USAGE: &str = "\
bfbc2 navnaval - build Kynapse water navigation meshes and beach-landing links for boats/landing craft.

Usage:
    bfbc2 navnaval inspect <level> [--class rhib|jetski|landingcraft] [--draft <m>] [--clearance <m>] [--mast <m>] [--root <root>]
    bfbc2 navnaval build <level> [--class rhib|jetski|landingcraft] [--draft <m>] [--clearance <m>] [--mast <m>] [--out <path>] [--root <root>]";

struct PyLog<'a>(Option<&'a mut Py>);

impl Log for PyLog<'_> {
    fn line(&mut self, msg: &str) {
        if let Some(p) = self.0.as_deref_mut() {
            let _ = p.print(&format!("  {msg}"));
        }
    }

    fn seconds(&self) -> f64 {
        0.0
    }
}

fn opt_arg<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w.first().map(String::as_str) == Some(flag))
        .and_then(|w| w.get(1))
        .map(String::as_str)
}

fn samples_of(root: &Path, lv: &str) -> Option<PathBuf> {
    for suffix in ["_navkit.bin", "_full.bin"] {
        let p = bc2_gamefs::game::work_dir(root)
            .join("navsample")
            .join(format!("{lv}{suffix}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn parse_profile(args: &[String]) -> NavalProfile {
    let mut prof = opt_arg(args, "--class")
        .and_then(NavalProfile::by_name)
        .unwrap_or_default();
    if let Some(d) = opt_arg(args, "--draft").and_then(|s| s.parse::<f64>().ok()) {
        prof.min_draft_m = d;
    }
    if let Some(c) = opt_arg(args, "--clearance").and_then(|s| s.parse::<f64>().ok()) {
        prof.hull_radius_m = c;
    }
    if let Some(m) = opt_arg(args, "--mast").and_then(|s| s.parse::<f64>().ok()) {
        prof.mast_height_m = m;
    }
    prof
}

fn resolve_root(args: &[String]) -> PyResult<PathBuf> {
    find_opfor(opt_arg(args, "--root"), "RuntimeError").map(PathBuf::from)
}

fn load_spawns(root_str: &str, lv: &str) -> Vec<vehicle::VehicleSpawn> {
    level_xml(root_str, lv)
        .ok()
        .flatten()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map_or_else(Vec::new, |xml| vehicle::vehicle_spawns(&xml))
}

fn inspect_cmd(py: &mut Py, args: &[String]) -> PyResult<i32> {
    let Some(lv_raw) = args.get(1) else {
        py.print(USAGE)?;
        return Ok(1);
    };
    let lv = lv_raw.to_ascii_lowercase();
    let root = resolve_root(args)?;
    let root_str = root.to_string_lossy().into_owned();
    let Some(sp) = samples_of(&root, &lv) else {
        py.print(&format!("navnaval: no samples_08.npz for {lv}"))?;
        return Ok(1);
    };
    let Some((w_verts, w_tris)) = inputs::level_water(&root_str, &lv, &|_| 1).ok().flatten() else {
        py.print(&format!("navnaval: {lv} has no water mesh"))?;
        return Ok(1);
    };
    let (s8, _) = Samples::load(&sp).map_err(|_| Fail::Python)?;
    let spawns = load_spawns(&root_str, &lv);
    let prof = parse_profile(args);
    let grid = naval::build_naval_grid(&s8, &w_verts, &w_tris, &spawns, &prof).map_err(|_| Fail::Python)?;
    py.print(&format!(
        "{{\"level\": \"{lv}\", \"profile\": \"{}\", \"min_draft\": {:.2}, \"hull_radius\": {:.2}, \"mast_height\": {:.2}, \"water_m2\": {}, \"raw_water_m2\": {}, \"cand_m2\": {}, \"navigable_m2\": {}, \"sea_seeds\": {}, \"landing_zones\": {}}}",
        prof.name,
        prof.min_draft_m,
        prof.hull_radius_m,
        prof.mast_height_m,
        grid.water_cols,
        grid.raw_water_cols,
        grid.cand_cols,
        grid.kept_cols,
        grid.sea_seeds_matched,
        grid.landings.len(),
    ))?;
    Ok(0)
}

fn build_cmd(py: &mut Py, args: &[String]) -> PyResult<i32> {
    let Some(lv_raw) = args.get(1) else {
        py.print(USAGE)?;
        return Ok(1);
    };
    let lv = lv_raw.to_ascii_lowercase();
    let root = resolve_root(args)?;
    let root_str = root.to_string_lossy().into_owned();
    let Some(sp) = samples_of(&root, &lv) else {
        py.print(&format!("navnaval: no samples_08.npz for {lv}"))?;
        return Ok(1);
    };
    let Some((w_verts, w_tris)) = inputs::level_water(&root_str, &lv, &|_| 1).ok().flatten() else {
        py.print(&format!("navnaval: {lv} has no water mesh"))?;
        return Ok(1);
    };
    let (s8, _) = Samples::load(&sp).map_err(|_| Fail::Python)?;
    let spawns = load_spawns(&root_str, &lv);
    let prof = parse_profile(args);
    let grid = naval::build_naval_grid(&s8, &w_verts, &w_tris, &spawns, &prof).map_err(|_| Fail::Python)?;
    if grid.kept_cols == 0 {
        py.print(&format!(
            "navnaval: {lv} has no navigable water matching profile '{}' (draft>={:.1}m, hull>={:.1}m)",
            prof.name, prof.min_draft_m, prof.hull_radius_m
        ))?;
        return Ok(1);
    }

    let (xoff, zoff) = ((s8.min_x / 100.0).floor() as i64, (s8.min_z / 100.0).floor() as i64);
    let out_path = opt_arg(args, "--out").map_or_else(
        || {
            bc2_gamefs::game::work_dir(&root)
                .join("navnaval")
                .join(&lv)
                .join("pathdata.hpd")
        },
        PathBuf::from,
    );
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let cfg = k_navbuild::KynapseConfig::naval(prof.hull_radius_m);
    let clock = build::clock_words(2026, 12, 1, 0, 0, 0);
    let (data, report, graphs) = {
        let mut log = PyLog(Some(py));
        k_navbuild::build_naval_hpd(&grid.samples, grid.keep, xoff, zoff, &cfg, clock, &mut log)
            .map_err(|_| Fail::Python)?
    };
    std::fs::write(&out_path, &data).map_err(|_| Fail::Python)?;

    // Emit `<lv>.naval.traversal.json` amphibious beach-landing links beside `pathdata.hpd`.
    let sha1 = sha1_smol::Sha1::from(&data).digest().to_string();
    let pathdata_name = out_path.file_name().and_then(|n| n.to_str()).unwrap_or("pathdata.hpd");
    let trav_json = naval::naval_traversal_json(&lv, pathdata_name, &sha1, &prof, &graphs, &grid.landings);
    let trav_path = out_path.with_file_name(format!("{lv}.naval.traversal.json"));
    std::fs::write(&trav_path, trav_json).map_err(|_| Fail::Python)?;

    let problems: usize = hpdcheck::check(&out_path.to_string_lossy()).map_or(1, |v| v.iter().map(Vec::len).sum());
    py.print(&format!(
        "{{\"level\": \"{lv}\", \"profile\": \"{}\", \"navigable_m2\": {}, \"sea_seeds\": {}, \"sectors\": {}, \"nodes\": {}, \"edges\": {}, \"bytes\": {}, \"landing_zones\": {}, \"hpdcheck_problems\": {}}}",
        prof.name,
        grid.kept_cols,
        grid.sea_seeds_matched,
        report.sectors,
        report.nodes,
        report.edges,
        report.bytes,
        grid.landings.len(),
        problems,
    ))?;
    Ok(i32::from(problems > 0))
}

/// Entry point for `bfbc2 navnaval`.
pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    match args.first().map(String::as_str) {
        Some("inspect") => inspect_cmd(py, args),
        Some("build") => build_cmd(py, args),
        _ => {
            py.print(USAGE)?;
            Ok(1)
        }
    }
}
