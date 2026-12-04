//! `bfbc2 detailed <level> --offsets X,Z [--samples <bin>] [--score]`: NavKit's `tools\detailed.py`. Round O4 answered
//! the usage and what fails before the choice; round O5 makes the choice itself (`choose`: the sectors near a
//! `NeedsDetailedPathfinding` object's collision box, through the suite's Havok index and triangle reader; the stacked
//! floors of the 0.8 m samples, through NavKit's sample reader). The run prints one line at its end, so anything the
//! port does not read as the Python does hands the whole run to the Python (round PX1: `--score`, the choice against
//! DICE's detailed sectors, is Rust; a level without DICE path data hands off): objects of another shape, a packfile the reader refuses, a sample file it refuses.

#![allow(
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::float_cmp,
    clippy::verbose_bit_mask,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::format_push_string,
    clippy::type_complexity,
    reason = "a port of Python: indexes after their lengths are checked, ints as Python turns them into floats, == as Python compares floats, the Python's names and its functions' shape kept"
)]

use std::collections::BTreeSet;

use bc2_navbuild::inputs;

use super::pycommon::{find_opfor_text, py_int};
use crate::pyfmt::{docstring, str_repr};
use crate::pyos::join;
use crate::pyproc::{Fail, Py, PyErr, PyResult};

const SOURCE: &str = r#""""NavKit: which sectors to build as detailed zones (pitch 0.2), from the level alone - no DICE path data.

A sector is detailed when
  - a placed object whose blueprint sets NeedsDetailedPathfinding has its collision box within MARGIN m of the
    sector's square (the level's own trigger - the field DICE's generator reads), or
  - at least STACKED_MIN columns of NavKit's 0.8 m samples in the sector hold two standable surfaces at least 2 m apart
    (stacked floors: what the 0.8 m grid cannot separate well).
Scored against DICE's choice on the 14 levels that have both (2026-10-21): it finds 445 of DICE's 481 detailed
sectors (93 %; the flag alone 84 %) and adds 243 of about 2,500 that DICE builds at 0.8 m. The misses have neither a
flagged object nor stacked floors and stay at 0.8 m; the additions cost sampling and build time, not quality.

Usage: detailed.py <level> [--samples <0.8 m samples.bin>] [--offsets X,Z] [--score] [--root <folder>]
       (--score: against DICE's file; --root: battlefield-opfor, a game install or a legacy folder)""""#;

/// `flagged_sectors(level_dir, common, xoff, zoff)` (round NK6: `bc2_navbuild::inputs`, the level driver's).
fn flagged_sectors(level_dir: &str, common: &[String], xoff: i64, zoff: i64) -> PyResult<BTreeSet<(i64, i64)>> {
    inputs::flagged_sectors(level_dir, common, xoff, zoff).map_err(crate::navshared::fail)
}

/// `stacked_columns(samples_path, xoff, zoff)`.
fn stacked_columns(path: &str, xoff: i64, zoff: i64) -> PyResult<std::collections::BTreeMap<(i64, i64), u64>> {
    inputs::stacked_columns(path, xoff, zoff).map_err(crate::navshared::fail)
}

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.is_empty() {
        py.print(&docstring(SOURCE))?;
        return Ok(1);
    }
    // opts = dict(zip(argv[2:], argv[3:])): the last pair of a key wins
    let rest = &args[1..];
    let mut offsets: Option<&str> = None;
    let mut samples: Option<&str> = None;
    let mut given: Option<&str> = None;
    for w in rest.windows(2) {
        if w[0] == "--offsets" {
            offsets = Some(&w[1]);
        }
        if w[0] == "--samples" {
            samples = Some(&w[1]);
        }
        if w[0] == "--root" {
            given = Some(&w[1]);
        }
    }
    // round BFO-DATA4: --root, else the root the tools find (BFO_ROOT, OPFOR_ROOT, battlefield-opfor beside the
    // suite; GameCopyNotFound uncaught)
    let root = match find_opfor_text(given.filter(|g| !g.is_empty()), true)? {
        Ok(r) => r,
        Err(m) => return Err(PyErr::new("bfbc2core.paths.GameCopyNotFound", m).into()),
    };
    let Some(off) = offsets else {
        return Err(PyErr::new("KeyError", str_repr("--offsets")).into());
    };
    let parts: Vec<&str> = off.split(',').collect();
    let mut nums = Vec::new();
    for p in parts.iter().take(3) {
        nums.push(py_int(p)?);
    }
    if parts.len() < 2 {
        return Err(PyErr::new(
            "ValueError",
            format!("not enough values to unpack (expected 2, got {})", parts.len()),
        )
        .into());
    }
    if parts.len() > 2 {
        return Err(PyErr::new("ValueError", "too many values to unpack (expected 2)").into());
    }
    let lv = &args[0];
    if !lv.is_ascii() {
        return Err(Fail::Python);
    }
    let lv = lv.to_ascii_lowercase();
    let (xoff, zoff) = (nums[0], nums[1]);
    let work = inputs::work_of(&root);
    let l = join(&work, &["levels", &lv])?;
    let common = inputs::common_dirs(&work, &["mp_common", "sp_common"]).map_err(crate::navshared::fail)?;
    let flag = flagged_sectors(&l, &common, xoff, zoff)?;
    let stacked: BTreeSet<(i64, i64)> = match samples {
        // `if samples_path`: an empty argument is no samples
        Some(p) if !p.is_empty() => stacked_columns(p, xoff, zoff)?
            .into_iter()
            .filter(|(_, n)| *n >= inputs::STACKED_MIN)
            .map(|(k, _)| k)
            .collect(),
        _ => BTreeSet::new(),
    };
    let chosen = flag.union(&stacked).count();
    let only = stacked.difference(&flag).count();
    py.print(&format!(
        "{lv}: {chosen} detailed sectors ({{'flag': {}, 'stacked': {}, 'stacked only': {only}}})",
        flag.len(),
        stacked.len()
    ))?;
    if args.iter().any(|a| a == "--score") {
        // score(chosen, navparity.need_reference(root, lv)): against DICE's detailed (pitch 0.2) sectors
        let Some(reference) = crate::navshared::parityrow::reference_of(&root, &lv)? else {
            return Err(Fail::Python); // need_reference's error (with the game copy's write note): the Python's
        };
        let data = crate::pyproc::read_file(&reference)?;
        let f = bc2_formats::hpd::parse(&data).map_err(|_| Fail::Python)?;
        let mut det: BTreeSet<(i64, i64)> = BTreeSet::new();
        let mut norm: BTreeSet<(i64, i64)> = BTreeSet::new();
        for s in &f.sectors {
            let m = bc2_formats::kymesh::parse(s.mesh).map_err(|_| Fail::Python)?;
            let id = (i64::from(s.id >> 8), i64::from(s.id & 0xff));
            if (f64::from(m.pitch) - 0.2).abs() < 1e-3 {
                det.insert(id);
            } else {
                norm.insert(id);
            }
        }
        let c: BTreeSet<(i64, i64)> = flag.union(&stacked).copied().collect();
        py.print(&format!(
            "  against DICE: {} of its {} detailed sectors, {} more",
            det.intersection(&c).count(),
            det.len(),
            norm.intersection(&c).count()
        ))?;
    }
    Ok(0)
}
