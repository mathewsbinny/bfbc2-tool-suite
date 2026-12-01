//! `bfbc2 navsample info <samples.bin>` / `compare <samples.bin> <pathdata.hpd> [out.png]`: NavKit's
//! `tools\navsample.py` command line (round PX1) over `bc2_navbuild::samplecheck` - the run's figures, and its
//! agreement with an existing path-data file (reference layers found, missed, cut by a diagonal; extra ground connected
//! to the reference). The picture is the status grid as a raster PNG, one pixel per column in the Python's colours
//! (matplotlib's axes and title are not drawn: a deliberate difference). A run or file the core does not read hands
//! the command line to the Python, which says why in its own words.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    reason = "a port of Python: indexes after their lengths are checked, ints as Python turns them into floats"
)]

use bc2_navbuild::samplecheck;
use bc2_navbuild::walk::Samples;

use super::navplot::Canvas;
use super::pycommon::fixed;
use crate::pyfmt::{docstring, float_repr};
use crate::pyproc::{Fail, Py, PyResult, read_file};

const SOURCE: &str = r###""""NavKit: reader and checks for collision samples taken in game by OPFOR's [dev] navsample option.

Usage:
  navsample.py info    <samples.bin>
  navsample.py compare <samples.bin> <pathdata.hpd> [out.png]   agreement with an existing pathdata.hpd

File format: see src/dll/navsample.cpp. Columns are j-major (z), then i (x); sample (i, j) is at
(minX + i * pitch, minZ + j * pitch), minX/minZ being whole multiples of the pitch (as in the original,
whose outlines run halfway between samples).

load reads the records in the suite's Rust core (versions 1 and 2 since round E3c, version 3 since round F3), which
it needs (bfbc2core.native.NativeMissing says how to get it). Its Python (load_reference: the record loop of versions
1 / 2, NumPy's pass of version 3) was retired in round RT2 against its recorded answers (tests/f3_golden_navsample*.json:
built, damaged and every OPFOR work sample file; f3_golden_navsample12.json: built and damaged version 1 / 2 files).""""###;

/// The status colours: none, both, only the reference, only NavKit (connected), a cell cut by a diagonal.
const COLOURS: [[u8; 3]; 5] = [
    [0x20, 0x20, 0x20],
    [0x3c, 0xb4, 0x4b],
    [0xe6, 0x19, 0x4b],
    [0x43, 0x63, 0xd8],
    [0x7a, 0x9a, 0x7a],
];

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.len() < 2 {
        py.print(&docstring(SOURCE))?;
        return Ok(1);
    }
    let (s, cols) = Samples::load(std::path::Path::new(&args[1])).map_err(|_| Fail::Python)?;
    match args[0].as_str() {
        "info" => {
            let (most, blocked, faults, ok) = samplecheck::info(&s);
            let hd = &s.header;
            py.print(&format!(
                "{} x {} columns at {} m from ({}, {}); {cols} sampled",
                s.nx,
                s.nz,
                float_repr(s.pitch),
                float_repr(s.min_x),
                float_repr(s.min_z)
            ))?;
            py.print(&format!(
                "surfaces {}, per column max {most}, blocked {blocked}, faults {faults}, walkable {ok}",
                s.y.len()
            ))?;
            py.print(&format!(
                "agent capsule r {} from {} to {} m, ray radius {}",
                float_repr(hd[2]),
                float_repr(hd[3]),
                float_repr(hd[4]),
                float_repr(hd[5])
            ))?;
        }
        "compare" => {
            let Some(hpd_path) = args.get(2) else {
                return Err(Fail::Python); // IndexError: the Python's
            };
            let data = read_file(hpd_path)?;
            let f = bc2_formats::hpd::parse(&data).map_err(|_| Fail::Python)?;
            let c = samplecheck::compare(&s, &f, 40.0, 0.28, 0.6).ok_or(Fail::Python)?;
            let total = c.tp + c.missed;
            let den = total.max(1) as f64;
            py.print(&format!(
                "reference cells (layers) fully inside: {total}; cut by a diagonal: {} (we mark {} walkable)",
                c.part_yes + c.part_no,
                c.part_yes
            ))?;
            py.print(&format!(
                "  found walkable by sampling: {} ({}%)",
                c.tp,
                fixed(c.tp as f64 / den * 100.0, 1)
            ))?;
            py.print(&format!(
                "  missed:                     {} ({}%)",
                c.missed,
                fixed(c.missed as f64 / den * 100.0, 1)
            ))?;
            py.print(&format!(
                "extra walkable, connected to the reference: {} ({}% of reference); unconnected walkable surfaces: {}",
                c.fp,
                fixed(c.fp as f64 / den * 100.0, 1),
                c.fp_raw - c.fp
            ))?;
            if let Some(png) = args.get(3).filter(|p| !p.is_empty()) {
                let mut cv = Canvas::new(s.nx, s.nz, COLOURS[0]);
                for j in 0..s.nz {
                    for i in 0..s.nx {
                        // origin='lower': row j = 0 at the bottom
                        cv.set(i, s.nz - 1 - j, COLOURS[usize::from(c.status[j * s.nx + i].min(4))]);
                    }
                }
                cv.save(png)?;
                py.print(&format!("wrote {png}"))?;
            }
        }
        _ => {
            py.print(&docstring(SOURCE))?;
            return Ok(1);
        }
    }
    Ok(0)
}
