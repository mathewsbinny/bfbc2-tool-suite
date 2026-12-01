//! `bfbc2 hpdcheck <pathdata.hpd> ...`: NavKit's `tools\hpdcheck.py` (the structural checks DICE's files satisfy)
//! over `bc2_formats::hpd` / `kymesh`. A file or mesh the core refuses, or a NaN where the checks key points by their
//! rounded coordinates, hands the command line to the Python.

#![allow(
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::format_push_string,
    clippy::type_complexity,
    reason = "a port of Python: indexes after their lengths are checked, ints as Python turns them into floats, == as Python compares floats, the Python's names and its functions' shape kept"
)]

use crate::navshared::hpdcheck::{CHECKS, check};
use crate::pyfmt::docstring;
use crate::pyos;
use crate::pyproc::{Py, PyResult};

const SOURCE: &str = r###""""NavKit: structural checks of a pathdata.hpd - what DICE's files always satisfy and the game relies on.

  hpdcheck.py <pathdata.hpd> [...]          exit code 0 when every file passes, 1 otherwise

Checks, per file:
  closed boundaries   every area's outline, portals and border portals meet in pairs at every end point (DICE: no
                      open area; an open one misleads point-in-area tests - trace_emit's exact union of the bridges)
  edges               every edge's two node indices exist in its sector
  node order          each sector's nodes sorted by unsigned id, border nodes (id flag 80000000h) after the others
                      (the game binary-searches these arrays - the build's sort_nodes_by_id)
  zero-length edges   no edge between two different nodes at one position (build_graph: one route node per surface)
  detail features     every D line has 2+ points; every F polygon is closed (first point repeated) with a horizontal
                      unit direction (infantry files: +-x / +-z; vehicle files also diagonals) - the build's detail_features
Every check holds on DICE's 15 files (13 campaign levels, ONS_MP_002 / 004; 2026-10-23). Not checked: the owner bit
of border nodes (field c bit 16) - DICE's files have border nodes with no owner copy and with two or more.""""###;
pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.is_empty() {
        py.print(&docstring(SOURCE))?;
        return Ok(1);
    }
    let mut bad = 0;
    for path in args {
        let res = check(path)?;
        let fails: Vec<(&str, &Vec<String>)> = CHECKS
            .iter()
            .copied()
            .zip(res.iter())
            .filter(|(_, v)| !v.is_empty())
            .collect();
        if !fails.is_empty() {
            bad += 1;
        }
        let mut line = format!(
            "{} {}",
            if fails.is_empty() { "ok  " } else { "FAIL" },
            pyos::basename(path)?
        );
        for (k, v) in fails {
            line.push_str(&format!("\n       {k}: {} - {}", v.len(), v[0]));
        }
        py.print(&line)?;
    }
    Ok(i32::from(bad > 0))
}
