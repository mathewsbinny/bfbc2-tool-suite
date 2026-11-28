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

const SOURCE: &str = include_str!("../../../../bfbc2-auto-navkit/tools/hpdcheck.py");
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
