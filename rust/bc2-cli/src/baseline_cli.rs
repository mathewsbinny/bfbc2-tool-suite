//! `bfbc2 baseline [run|check] [--save] [--json] [--file <path>]` (PX7):
//! Functionality, performance, and accuracy/parity baselines from the Rust tool suite (runs without game data).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use bc2_convert::shapes::{extrude, lathe, triangulate};
use bc2_formats::{fbrb, xmlinst};
use bc2_navbuild::vehicle::{
    FloodMode, SEED_DY, SEED_REACH, STEP_MAX, flood_per_sector, gradients_f32, road_points, seed_surfaces,
    vehicle_kind, vehicle_spawns,
};
use bc2_navbuild::walk::{Normals, Samples};
use serde::{Deserialize, Serialize};

use crate::pystdio;

const USAGE: &str = "\
Usage:
  bfbc2 baseline [--save] [--json] [--file <path>]
  bfbc2 baseline check [--file <path>] [--json]

Measures functionality, performance, and accuracy/parity on the synthetic Rust corpus
and diffs against the recorded baseline (default: baselines/rust_baseline.json).";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CheckRow {
    name: String,
    category: String,
    passed: bool,
    ms: f64,
    detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BaselineDoc {
    schema: u32,
    suite_version: String,
    checks: Vec<CheckRow>,
    total_ms: f64,
    passed: usize,
    failed: usize,
}

fn timed<F>(name: &str, category: &str, f: F) -> CheckRow
where
    F: FnOnce() -> Result<String, String>,
{
    let t0 = Instant::now();
    let res = f();
    let ms = (t0.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
    match res {
        Ok(detail) => CheckRow {
            name: name.to_owned(),
            category: category.to_owned(),
            passed: true,
            ms,
            detail,
        },
        Err(detail) => CheckRow {
            name: name.to_owned(),
            category: category.to_owned(),
            passed: false,
            ms,
            detail,
        },
    }
}

#[allow(
    clippy::too_many_lines,
    clippy::indexing_slicing,
    reason = "baseline self-check runner"
)]
fn run_checks() -> BaselineDoc {
    let t_all = Instant::now();
    let mut checks = Vec::new();

    // 1. Accuracy/Parity: XML instance parser + field_ref extraction
    checks.push(timed("xmlinst_parse", "accuracy", || {
        let xml = r#"<?xml version="1.0"?>
<partition guid="11111111-2222-3333-4444-555555555555" primaryInstance="aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" exportMode="All">
	<instance guid="aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee" type="GameSharedResources.LevelDescriptionAsset">
		<field name="Name">Levels/Baseline_Test</field>
		<field name="SubWorld" ref="Levels/Baseline_Test/Baseline_Test/1234"/>
	</instance>
</partition>
"#;
        let insts = xmlinst::instances(xml, Some(".LevelDescriptionAsset")).ok_or("parse failed")?;
        if insts.len() != 1 {
            return Err(format!("expected 1 instance, got {}", insts.len()));
        }
        let r = xmlinst::field_ref(insts[0].2, "SubWorld").flatten();
        if r != Some("Levels/Baseline_Test/Baseline_Test/1234") {
            return Err(format!("unexpected SubWorld ref: {r:?}"));
        }
        Ok("1 instance + SubWorld ref exact".into())
    }));

    // 2. Accuracy/Parity: FBRB pack -> parse -> read roundtrip
    checks.push(timed("fbrb_roundtrip", "accuracy", || {
        let payload = b"bfbc2-baseline-synthetic-payload-0123456789".to_vec();
        let entry = fbrb::PackItem {
            name: "levels/baseline/test.dbx",
            data: &payload,
            type_name: "dbx",
            flags: 0,
            size2: u32::try_from(payload.len()).unwrap_or(0),
        };
        let packed = fbrb::pack(&[entry], &fbrb::Layout::default()).map_err(|e| e.to_string())?;
        let dir = std::env::temp_dir().join(format!("bc2_baseline_{}.fbrb", std::process::id()));
        std::fs::write(&dir, &packed).map_err(|e| e.to_string())?;
        let got =
            fbrb::read_path_uncached(&dir, &["levels/baseline/test.dbx".to_owned()]).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&dir);
        if got.first().map(Vec::as_slice) != Some(payload.as_slice()) {
            return Err("FBRB unpack payload mismatch".into());
        }
        Ok(format!("{} bytes packed, payload exact", packed.len()))
    }));

    // 3. Functionality/Accuracy: 3D shapes (lathe, triangulate, extrude)
    checks.push(timed("shapes_geometry", "functionality", || {
        let g = lathe(
            &[[0.0, 1.0], [2.0, 1.0]],
            [0.0, 0.0],
            [0.0, 0.0, 1.0, 1.0],
            8,
            1,
            0.0,
            false,
        )?;
        let poly = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let tris = triangulate(&poly);
        let ext = extrude(
            &poly,
            |_, _| 0.5,
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
            true,
            0.0,
        );
        if g.tris.len() != 16 || tris.len() != 2 || ext.tris.len() != 12 {
            return Err(format!(
                "unexpected geometry counts: lathe={}, tri={}, extrude={}",
                g.tris.len(),
                tris.len(),
                ext.tris.len()
            ));
        }
        Ok(format!("lathe={} tris, extrude={} tris", g.tris.len(), ext.tris.len()))
    }));

    // 4. Functionality/Accuracy: Vehicle navbuild (spawns, roads, seed match, sector flood)
    checks.push(timed("navvehicle_flood", "functionality", || {
        if vehicle_kind("Objects/Vehicles/Land/M1A2/M1A2") != "land"
            || vehicle_kind("Objects/Vehicles/Sea/PBL/PBL") != "sea"
        {
            return Err("vehicle_kind classification mismatch".into());
        }
        let xml = r#"
<instance guid="p1" type="Terrain.TerrainSplinePointData"><complex name="Position">0/1/0</complex></instance>
<instance guid="p2" type="Terrain.TerrainSplinePointData"><complex name="Position">4/1/0</complex></instance>
<instance guid="s1" type="Terrain.TerrainSplineData"><array name="Points"><item ref="p1"/><item ref="p2"/></array></instance>
<instance guid="v1" type="GameSharedResources.VehicleSpawnEntityData">
  <complex name="Transform">1/0/0/0/0/1/0/0/0/0/1/0/2/1/2</complex>
  <field name="Vehicle" ref="Objects/Vehicles/Land/Humvee/Humvee"/>
</instance>"#;
        let spawns = vehicle_spawns(xml);
        let roads = road_points(xml, 2.0);
        let start: Vec<usize> = (0..=16).collect();
        let s = Samples {
            nx: 4,
            nz: 4,
            pitch: 1.0,
            min_x: 0.0,
            min_z: 0.0,
            start: start.into(),
            y: vec![1.0; 16].into(),
            y_f32: true,
            normal: Normals::F32(vec![[0.0, 1.0, 0.0]; 16]),
            flags: vec![0; 16],
            hit: None,
            header: [0.0; 6],
        };
        let mut cand = vec![true; 16];
        cand[15] = false;
        let seeds: Vec<usize> = seed_surfaces(&s, &cand, &[spawns[0].pos], SEED_REACH, SEED_DY)
            .into_iter()
            .flatten()
            .collect();
        let (gx, gz) = gradients_f32(&s);
        let kept = flood_per_sector(&s, &cand, &seeds, STEP_MAX, &gx, &gz, FloodMode::Sector)
            .into_iter()
            .filter(|&b| b)
            .count();
        if spawns.len() != 1 || roads.len() != 3 || kept != 15 {
            return Err(format!("spawns={}, roads={}, kept={kept}", spawns.len(), roads.len()));
        }
        Ok("spawns=1, roads=3, flooded=15/16".to_string())
    }));

    // 5. Performance: 200x synthetic FBRB pack throughput
    checks.push(timed("perf_fbrb_200x", "performance", || {
        let payload = b"bfbc2-baseline-perf-payload-0123456789abcdef".to_vec();
        let entry = fbrb::PackItem {
            name: "levels/perf/test.dbx",
            data: &payload,
            type_name: "dbx",
            flags: 0,
            size2: u32::try_from(payload.len()).unwrap_or(0),
        };
        let layout = fbrb::Layout::default();
        let mut total_bytes = 0usize;
        for _ in 0..200 {
            let packed = fbrb::pack(&[entry], &layout).map_err(|e| e.to_string())?;
            total_bytes += packed.len();
        }
        Ok(format!("200 packs ({total_bytes} bytes)"))
    }));

    let passed = checks.iter().filter(|c| c.passed).count();
    let failed = checks.len() - passed;
    let total_ms = (t_all.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
    BaselineDoc {
        schema: 1,
        suite_version: include_str!("../../../VERSION").trim().to_owned(),
        checks,
        total_ms,
        passed,
        failed,
    }
}

fn default_baseline_path() -> PathBuf {
    crate::pyproc::suite_root().join("baselines").join("rust_baseline.json")
}

pub fn main(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        pystdio::emit(&format!("{USAGE}\n"), "");
        return ExitCode::SUCCESS;
    }
    let save = args.iter().any(|a| a == "--save");
    let json_out = args.iter().any(|a| a == "--json");
    let file_path = args
        .windows(2)
        .find(|w| w.first().map(String::as_str) == Some("--file"))
        .and_then(|w| w.get(1))
        .map_or_else(default_baseline_path, PathBuf::from);

    let doc = run_checks();
    let mut regressions: Vec<String> = Vec::new();

    if save {
        if let Some(parent) = file_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match serde_json::to_string_pretty(&doc) {
            Ok(txt) => {
                if let Err(e) = std::fs::write(&file_path, format!("{txt}\n")) {
                    pystdio::emit(
                        "",
                        &format!("bfbc2 baseline: failed to write {}: {e}\n", file_path.display()),
                    );
                    return ExitCode::FAILURE;
                }
            }
            Err(e) => {
                pystdio::emit("", &format!("bfbc2 baseline: serialize error: {e}\n"));
                return ExitCode::FAILURE;
            }
        }
    } else if Path::new(&file_path).is_file()
        && let Ok(raw) = std::fs::read_to_string(&file_path)
        && let Ok(prev) = serde_json::from_str::<BaselineDoc>(&raw)
    {
        let prev_map: BTreeMap<&str, &CheckRow> = prev.checks.iter().map(|c| (c.name.as_str(), c)).collect();
        for cur in &doc.checks {
            if let Some(old) = prev_map.get(cur.name.as_str())
                && old.passed
                && !cur.passed
            {
                regressions.push(format!("{}: PASS -> FAIL ({})", cur.name, cur.detail));
            }
        }
    }

    if json_out {
        if let Ok(txt) = serde_json::to_string_pretty(&doc) {
            pystdio::emit(&format!("{txt}\n"), "");
        }
    } else {
        for c in &doc.checks {
            let tag = if c.passed { "PASS" } else { "FAIL" };
            pystdio::emit(
                &format!(
                    "[{tag}] {:18} {:13} {:6.2} ms  {}\n",
                    c.name, c.category, c.ms, c.detail
                ),
                "",
            );
        }
        pystdio::emit(
            &format!(
                "baseline: {}/{} passed in {:.2} ms (regressions: {})\n",
                doc.passed,
                doc.checks.len(),
                doc.total_ms,
                regressions.len()
            ),
            "",
        );
        for r in &regressions {
            pystdio::emit("", &format!("REGRESSION: {r}\n"));
        }
    }

    if doc.failed > 0 || !regressions.is_empty() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
