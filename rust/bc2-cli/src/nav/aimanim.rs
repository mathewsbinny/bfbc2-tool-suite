//! `bfbc2 aimanim <file.res> [--big]`: `bfbc2-anim-tools\aimanim.py`'s command line (the bones and the first pose)
//! over `bc2_formats::aimanim::parse`. Where the core refuses (the reference raises `AimError`, or a value is a
//! NaN) and where the Python would raise `IndexError` (no poses), the Python answers.

use bc2_formats::aimanim::{self, Block, Quad};

use crate::pyfmt::{docstring, float_repr};
use crate::pyproc::{Fail, Py, PyResult, read_file};

const SOURCE: &str = r###""""Generated aim poses (AimAnimation resources, `*_generatedaimanimation.res`): read, written for the PC, bones
renumbered - Battlefield 1943's (Xbox 360, big-endian) to BFBC2's.

A third-person weapon's aim pose: the upper body and the weapon bones over a grid of aim directions (25 poses: 5 x 5).
Layout (decoded 2026-11-08 from BFBC2's and BF1943's files; every file of both games reads to its exact size):

  0x00  u32 1 (version)
  0x04  u32 an address (the build tool's; the data's at 0x0c - kept as is)
  0x08  u32 data size (the file less 12 bytes)
  0x0c  u32 the address + 0x10
  0x10  u32 bone count
  0x14  u8 pose count (25), 3 bytes 0
  0x18  u32 0
  0x1c  bone count x (u8 skeleton bone index, u8 kind)
  then 0 bytes to a 16-byte boundary counted from 0x0c, and per bone in table order:
    kind 0 (fixed)      position (x, y, z, 1) and rotation quaternion (x, y, z, w)          32 bytes
    kind 1 (rotation)   position (x, y, z, 0), then pose count x quaternion                 16 + 16 n
    kind 2 (moving)     pose count x (position (x, y, z, 1), quaternion)                    32 n
All numbers 32-bit floats. Nothing else (the \"memory addresses\" the importer listed were the two header words).

    python aimanim.py <file.res> [--big]          prints the bones and the first pose

parse, write and to_pc run in the suite's Rust core (round F3: bc2_native.aimanim_parse / aimanim_write /
aimanim_to_pc, bc2_formats::aimanim), which they need (bfbc2core.native.NativeMissing says how to get it). Their
Python reference was retired in round RT1 against its recorded answers (tests/f3_golden_aim.json); a file or a value
the core does not take (cut or damaged, a NaN, a value out of range or of another type) raises AimError.""""###;

/// A pose's four floats as Python prints a tuple of them.
fn quad(q: &Quad) -> String {
    let parts: Vec<String> = q.iter().map(|&v| float_repr(f64::from(v))).collect();
    format!("({})", parts.join(", "))
}

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    let Some(path) = args.first() else {
        py.print(&docstring(SOURCE))?;
        return Ok(2);
    };
    let big = args.iter().any(|a| a == "--big");
    let data = read_file(path)?;
    let a = aimanim::parse(&data, big).map_err(|_| Fail::Python)?;
    py.print(&format!("{} bones, {} poses", a.bones.len(), a.poses))?;
    for (bone, kind, block) in &a.bones {
        let (name, first) = match block {
            Block::Fixed(p, _) => ("fixed", quad(p)),
            Block::Rotation(p, qs) => (
                "rotation",
                format!("({}, {})", quad(p), quad(qs.first().ok_or(Fail::Python)?)),
            ),
            Block::Moving(ps) => {
                let (p, q) = ps.first().ok_or(Fail::Python)?;
                ("moving", format!("({}, {})", quad(p), quad(q)))
            }
        };
        // KIND_NAMES[kind]: the parser reads kinds 0..=2 only (others are refused)
        let name = match kind {
            0 => "fixed",
            1 => "rotation",
            2 => "moving",
            _ => name,
        };
        py.print(&format!("  bone {bone:3} {name:8} {first}"))?;
    }
    Ok(0)
}
