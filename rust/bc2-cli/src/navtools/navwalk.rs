//! `bfbc2 navwalk score <samples.bin> <pathdata.hpd> [tris.npy] [--slope N] [--step N]`: NavKit's
//! `tools\navwalk.py` command line over `bc2_navbuild::walk` and `bc2_navbuild::samplecheck::score`.

#![allow(
    clippy::float_cmp,
    clippy::indexing_slicing,
    reason = "exact parity with navwalk.py's pitch comparison and CLI arg parsing"
)]

use std::collections::HashMap;
use std::path::Path;

use bc2_navbuild::build::read_tris_npy;
use bc2_navbuild::samplecheck;
use bc2_navbuild::walk::{Samples, WalkInputs, WalkSettings, walkable};

use super::pycommon::fixed;
use crate::pyfmt::docstring;
use crate::pyproc::{Fail, Py, PyResult, read_file};

const SOURCE: &str = r#""""NavKit: walkable surfaces from in-game collision samples, and scoring against an existing pathdata.hpd.

Rules (research/KYNAPSE_SPEC.md section 3):
  1. a sampled surface is a candidate when the soldier capsule fits and its normal is within
     GroundSlopeMax (40 deg) of vertical;
  2. surfaces lying on a ForbidPathfinding object (forbid_tris.npy from levelobjects.py) are removed;
  3. regions grow 8-connected between neighbouring samples when the height step, relative to the local
     ground plane (from both normals), is at most StepMax (0.28 m);
  4. regions are seeded on the sector perimeter lines (1.6 m inside every 100 m sector edge), on terrain
     and objects alike (terrain-only seeding cut off decks, platforms and building floors: sp_01's AI order
     positions went from 463 to 613 of DICE's 633 with object seeds; terrain_seeds_only=True restores it).

Usage:
  navwalk.py score <samples.bin> <pathdata.hpd> [forbid_tris.npy] [--step 0.28] [--slope 40]
                   scores at the 0.8 m sample grid (a 0.2 m run is subsampled)""""#;
const PITCH: f64 = 0.8;

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.len() < 3 || args[0] != "score" {
        py.print(&docstring(SOURCE))?;
        return Ok(1);
    }
    let rest = &args[1..];
    let pos: Vec<&str> = rest
        .iter()
        .filter(|a| !a.starts_with("--"))
        .map(String::as_str)
        .collect();
    let mut opts: HashMap<&str, &str> = HashMap::new();
    for pair in rest.windows(2) {
        opts.insert(pair[0].as_str(), pair[1].as_str());
    }
    if pos.len() < 2 {
        return Err(Fail::Python);
    }
    let (f, _) = Samples::load(Path::new(pos[0])).map_err(|_| Fail::Python)?;
    let s = if (f.pitch - PITCH).abs() > 1e-3 {
        f.coarse(PITCH).map_err(|_| Fail::Python)?
    } else {
        f
    };
    let tris = match pos.get(2) {
        Some(p) => read_tris_npy(Path::new(p)).map_err(|_| Fail::Python)?,
        None => None,
    };
    let slope: f64 = match opts.get("--slope") {
        Some(v) => v.parse().map_err(|_| Fail::Python)?,
        None => 40.0,
    };
    let step: f64 = match opts.get("--step") {
        Some(v) => v.parse().map_err(|_| Fail::Python)?,
        None => 0.28,
    };
    let inp = WalkInputs {
        forbid: tris,
        step,
        stairs: true,
        forbid_tol: 0.08,
        ..WalkInputs::default()
    };
    let set = WalkSettings::navkit(slope);
    let walked = walkable(&s, &inp, &set).map_err(|_| Fail::Python)?;
    let hpd_data = read_file(pos[1])?;
    let hpd_file = bc2_formats::hpd::parse(&hpd_data).map_err(|_| Fail::Python)?;
    let r = samplecheck::score(&s, &walked.keep, &hpd_file, 0.6).ok_or(Fail::Python)?;
    py.print(&format!(
        "reference layers {}: found {}% (within 0.8 m {}%), extra {}% (far {}%); agreement within 0.8 m: {}%",
        r.reference,
        fixed(r.found, 1),
        fixed(r.found_near, 1),
        fixed(r.extra, 1),
        fixed(r.extra_far, 1),
        fixed(r.within_one_cell, 2),
    ))?;
    Ok(0)
}
