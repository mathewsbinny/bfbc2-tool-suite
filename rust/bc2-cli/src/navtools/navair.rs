//! `bfbc2 navair`: Free-3D aerial navigation envelope builder (`bfbc2-traversal` v3) and Frostbite 1.5
//! expanded Air `CombatAreaTriggerEntityData` XML generator for helicopters, propeller planes, jets, and bombers.

use std::path::{Path, PathBuf};

use bc2_navbuild::airnav;
use bc2_navbuild::vehicle;
use bc2_navbuild::walk::Samples;

use super::pycommon::find_opfor;
use crate::navshared::parityrow::level_xml;
use crate::pyproc::{Fail, Py, PyResult};

const USAGE: &str = "\
bfbc2 navair - build free-3D aerial obstacle floors, LZs, portals, and expanded Air CombatArea XML.

Usage:
    bfbc2 navair inspect <level> [--pitch <m>] [--pad <m>] [--root <root>]
    bfbc2 navair build <level> [--pitch <m>] [--pad <m>] [--out <path>] [--root <root>]
    bfbc2 navair expand-airspace <level> [--pad <m>] [--spawn-height <m>] [--speed <m/s>] [--vehicles <v1,v2,...>] [--out <path.xml>] [--root <root>]";

const DEFAULT_AIR_VEHICLES: &[&str] = &[
    "Objects/Vehicles/Air/UH60/UH60",
    "Objects/Vehicles/Air/AH64/AH64",
    "Objects/Vehicles/Air/MI24/MI24",
    "Objects/Vehicles/Air/MI28/MI28",
    "Objects/Vehicles/Air/Zero_Fighter/Zero_Fighter",
    "Objects/Vehicles/Air/Corsair/Corsair",
];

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

fn build_env_for(args: &[String]) -> PyResult<(String, PathBuf, airnav::AirEnvelopeV3)> {
    let Some(lv_raw) = args.get(1) else {
        return Err(Fail::Python);
    };
    let lv = lv_raw.to_ascii_lowercase();
    let root = resolve_root(args)?;
    let root_str = root.to_string_lossy().into_owned();
    let Some(sp) = samples_of(&root, &lv) else {
        return Err(Fail::Python);
    };
    let (s8, _) = Samples::load(&sp).map_err(|_| Fail::Python)?;
    let spawns = load_spawns(&root_str, &lv);
    let pitch = opt_arg(args, "--pitch")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(16.0);
    let pad = opt_arg(args, "--pad")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(500.0);
    let env = airnav::build_air_envelope(&lv, &s8, &spawns, pitch, pad);
    Ok((lv, root, env))
}

fn inspect_cmd(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.len() < 2 {
        py.print(USAGE)?;
        return Ok(1);
    }
    let (lv, _root, env) = build_env_for(args)?;
    let min_y = env.floor.y.iter().copied().fold(f64::INFINITY, f64::min);
    let max_y = env.floor.y.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let helipads = env.landing_zones.iter().filter(|z| z.kind == "helipad").count();
    let clearings = env.landing_zones.iter().filter(|z| z.kind == "clearing").count();
    py.print(&format!(
        "{{\"level\": \"{lv}\", \"floor_grid\": [{}, {}], \"floor_pitch_m\": {:.1}, \"floor_y_range\": [{:.1}, {:.1}], \"ground_box\": [{:.0}, {:.0}, {:.0}, {:.0}], \"air_box\": [{:.0}, {:.0}, {:.0}, {:.0}], \"ceiling_y\": {:.1}, \"helipads\": {}, \"clearings\": {}, \"air_portals\": {}}}",
        env.floor.nx,
        env.floor.nz,
        env.floor.pitch,
        min_y,
        max_y,
        env.bounds.ground_box[0],
        env.bounds.ground_box[1],
        env.bounds.ground_box[2],
        env.bounds.ground_box[3],
        env.bounds.air_box[0],
        env.bounds.air_box[1],
        env.bounds.air_box[2],
        env.bounds.air_box[3],
        env.bounds.ceiling_y,
        helipads,
        clearings,
        env.air_portals.len(),
    ))?;
    Ok(0)
}

fn build_cmd(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.len() < 2 {
        py.print(USAGE)?;
        return Ok(1);
    }
    let (lv, root, env) = build_env_for(args)?;
    let out_path = opt_arg(args, "--out").map_or_else(
        || {
            bc2_gamefs::game::work_dir(&root)
                .join("navair")
                .join(&lv)
                .join(format!("{lv}.air.traversal.json"))
        },
        PathBuf::from,
    );
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let json = serde_json::to_string_pretty(&env).map_err(|_| Fail::Python)?;
    std::fs::write(&out_path, &json).map_err(|_| Fail::Python)?;
    py.print(&format!(
        "{{\"level\": \"{lv}\", \"out\": \"{}\", \"bytes\": {}, \"floor_cells\": {}, \"landing_zones\": {}, \"air_portals\": {}, \"profiles\": {}}}",
        out_path.display().to_string().replace('\\', "/"),
        json.len(),
        env.floor.y.len(),
        env.landing_zones.len(),
        env.air_portals.len(),
        env.profiles.len(),
    ))?;
    Ok(0)
}

fn expand_airspace_cmd(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.len() < 2 {
        py.print(USAGE)?;
        return Ok(1);
    }
    let (lv, root, env) = build_env_for(args)?;
    let spawn_height = opt_arg(args, "--spawn-height")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(180.0);
    let speed = opt_arg(args, "--speed")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(65.0);
    let custom_vehicles: Vec<&str> =
        opt_arg(args, "--vehicles").map_or_default(|v| v.split(',').map(str::trim).filter(|s| !s.is_empty()).collect());
    let vehicles: &[&str] = if custom_vehicles.is_empty() {
        DEFAULT_AIR_VEHICLES
    } else {
        &custom_vehicles
    };
    let xml = airnav::air_combat_area_xml(
        &format!("AirCombatArea_{lv}"),
        env.bounds.air_box,
        spawn_height,
        speed,
        vehicles,
        "A1000000",
    );
    let out_path = opt_arg(args, "--out").map_or_else(
        || {
            bc2_gamefs::game::work_dir(&root)
                .join("navair")
                .join(&lv)
                .join(format!("{lv}_air_combat_area.xml"))
        },
        PathBuf::from,
    );
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&out_path, &xml).map_err(|_| Fail::Python)?;
    py.print(&format!(
        "{{\"level\": \"{lv}\", \"out\": \"{}\", \"air_box\": [{:.0}, {:.0}, {:.0}, {:.0}], \"spawn_height\": {:.1}, \"initial_speed\": {:.1}, \"allowed_vehicles\": {}}}",
        out_path.display().to_string().replace('\\', "/"),
        env.bounds.air_box[0],
        env.bounds.air_box[1],
        env.bounds.air_box[2],
        env.bounds.air_box[3],
        spawn_height,
        speed,
        vehicles.len(),
    ))?;
    Ok(0)
}

/// Entry point for `bfbc2 navair`.
pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    match args.first().map(String::as_str) {
        Some("inspect") => inspect_cmd(py, args),
        Some("build") => build_cmd(py, args),
        Some("expand-airspace") => expand_airspace_cmd(py, args),
        _ => {
            py.print(USAGE)?;
            Ok(1)
        }
    }
}
