//! Round NAV-FEAT's measurement of a level prepared outside OPFOR's work folder: BF1943's NavKit layout
//! (`<level>\objects\`, `<level>\samples\`, `<level>\navkit\navkit.json`, the retired BF1943 tool suite's work
//! folder, read only), built with the suite's BFBC2 generator and the features asked for.
//!
//!   cargo run --release -p bc2-navbuild --example navfeat_level -- <level dir> <out dir> <features>
//!
//! Writes `<out>\<level>.hpd`, `<level>.traversal.json` (with links) and `<level>.navfeat.json` (with the report),
//! and prints the build's log. The water: a plane at the level's `sea_level` (ground more than 1.5 m under it left
//! out, as the BFBC2 water rule); the detailed sectors: `navkit.json`'s `detailed_sectors` (hex `XXYY`).
#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::doc_markdown,
    reason = "a measurement tool on known inputs"
)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use bc2_navbuild::build::{self, DetailedInputs, Inputs};
use bc2_navbuild::navfeat::Features;
use bc2_navbuild::pyjson::{self, Value};
use bc2_navbuild::stage::{BuildSettings, Log, Switches};
use bc2_navbuild::walk::{Ladder, WalkSettings};

struct Print(std::time::Instant);

impl Log for Print {
    fn line(&mut self, text: &str) {
        println!("  {text}");
    }
    fn seconds(&self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}

fn json(p: &Path) -> Value {
    pyjson::loads_utf8(&std::fs::read(p).unwrap()).unwrap()
}

fn points(v: &Value) -> Vec<(f64, f64, f64)> {
    v.as_list()
        .unwrap_or(&[])
        .iter()
        .filter_map(|p| match p.as_list() {
            Some([a, b, c, ..]) => Some((a.as_f64()?, b.as_f64()?, c.as_f64()?)),
            _ => None,
        })
        .collect()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (dir, out, feat) = (
        PathBuf::from(&a[0]),
        PathBuf::from(&a[1]),
        Features::from_name(&a[2]).unwrap(),
    );
    let lv = dir.file_name().unwrap().to_string_lossy().to_lowercase();
    let (obj, smp) = (dir.join("objects"), dir.join("samples"));
    let nk = json(&dir.join("navkit").join("navkit.json"));
    let off = nk.get("sector_offsets").and_then(Value::as_list).unwrap();
    let (xoff, zoff) = (off[0].as_int().unwrap() as i64, off[1].as_int().unwrap() as i64);
    let mut inp = Inputs::new(smp.join("samples.bin"), xoff, zoff);
    inp.high = Some(smp.join("samples_high.bin"));
    // a list of hex `XXYY` strings (or the list's Python repr)
    let det: Vec<String> = match nk.get("detailed_sectors") {
        Some(Value::List(l)) => l.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        Some(Value::Str(s)) => s.split('\'').map(str::to_owned).collect(),
        _ => Vec::new(),
    };
    let sectors: BTreeSet<(i64, i64)> = det
        .iter()
        .filter(|s| s.len() == 4 && s.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|s| {
            (
                i64::from_str_radix(&s[..2], 16).unwrap(),
                i64::from_str_radix(&s[2..], 16).unwrap(),
            )
        })
        .collect();
    if smp.join("samples_02.bin").is_file() && !sectors.is_empty() {
        inp.detailed = Some(DetailedInputs {
            samples: smp.join("samples_02.bin"),
            high: Some(smp.join("samples_02_high.bin")).filter(|p| p.is_file()),
            sectors,
        });
    }
    let npy = |n: &str| build::read_tris_npy(&obj.join(n)).unwrap();
    inp.forbid = npy("forbid_tris.npy");
    inp.dynamic = npy("dynamic_tris.npy");
    inp.stairs = npy("stair_tris.npy");
    inp.exclude = npy("exclude_tris.npy");
    inp.exclude_foot = npy("exclude_footprint_tris.npy");
    inp.seeds = points(&json(&obj.join("soldier_spawns.json")));
    inp.order_points = Some(points(&json(&obj.join("order_points.json"))));
    inp.ladders = Some(
        json(&obj.join("ladders.json"))
            .as_list()
            .unwrap()
            .iter()
            .map(|l| {
                let p = |k: &str| {
                    let v = l.get(k).and_then(Value::as_list).unwrap();
                    [v[0].as_f64().unwrap(), v[1].as_f64().unwrap(), v[2].as_f64().unwrap()]
                };
                Ladder {
                    lo: p("lo"),
                    hi: p("hi"),
                }
            })
            .collect(),
    );
    inp.objects = Some(bc2_navbuild::inputs::placed_objects(&json(&obj.join("objects.json"))));
    if let Some(sea) = nk.get("sea_level").and_then(Value::as_f64) {
        let r = 4000.0;
        inp.water = Some((
            vec![[-r, sea, -r], [r, sea, -r], [r, sea, r], [-r, sea, r]],
            vec![[0, 1, 2], [0, 2, 3]],
        ));
    }
    let cfg = BuildSettings {
        features: feat,
        ..BuildSettings::default()
    };
    std::fs::create_dir_all(&out).unwrap();
    let hpd = out.join(format!("{lv}.hpd"));
    let mut log = Print(std::time::Instant::now());
    println!("== {lv}: {}", feat.describe());
    let rep = build::build(
        &inp,
        &hpd,
        &cfg,
        &Switches::default(),
        &WalkSettings::navkit(40.0),
        build::clock_words(2026, 11, 28, 0, 0, 0),
        &mut log,
    )
    .unwrap();
    if let Some(f) = &rep.features {
        if !f.links.is_empty() {
            let t = bc2_navbuild::navfeat::side_file(&lv, &format!("{lv}.hpd"), &rep.sha1, f.links.clone());
            std::fs::write(out.join(format!("{lv}.traversal.json")), t).unwrap();
        }
        if let Some(v) = &f.report {
            std::fs::write(out.join(format!("{lv}.navfeat.json")), pyjson::dumps(v, Some(1)) + "\n").unwrap();
        }
    }
}
