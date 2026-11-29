//! The exe's extern / FSCommand name -> id table and its getters' switch cases (`aptrefs.extern_table` /
//! `getter_cases`), out of `bfbc2.exe`'s `aptrefs` command line (round AV-P17) so that the asset viewer's APT panel
//! ([`crate::aptview`]) reads the same table the command line prints. Reads the exe's data only: its strings, the
//! table of `{char* name, u32 id}` pairs around `presenceRequestOnline`, and for build 795745 the jump tables of the
//! main menu getter and the generic getter (spec APT-LOAD-3).

#![allow(
    clippy::doc_markdown,
    reason = "the exe's and the getters' names as the spec writes them"
)]
#![allow(
    clippy::indexing_slicing,
    reason = "each index is bounded by the check before it, as aptrefs' (the code moved here)"
)]
#![allow(clippy::many_single_char_names, reason = "the Python names: p, i, s, w, o")]

use bc2_pyrt::py::OMap;

use crate::common::PeImage;
use crate::error::{MenuError, MenuResult};

/// Build 795745's link time stamp: only that build's getter switches are read.
pub const BUILD_STAMP: u32 = 0x4E55_445D;

/// One switch of a getter: (index table, case count, first id, jump table).
pub type Switch = (u64, usize, i64, u64);

/// The getters read: (key, default target, switches) - the main menu getter and the UI manager's generic getter.
pub const GETTERS: [(&str, u64, &[Switch]); 2] = [
    (
        "menu",
        0x0076_FD20,
        &[
            (0x0076_FE2C, 0xE6, 0x35, 0x0076_FD78),
            (0x0076_FF4C, 0x3B, 0x123, 0x0076_FF14),
        ],
    ),
    ("generic", 0x0095_D934, &[(0x0095_DB68, 0x15F, 1, 0x0095_D98C)]),
];

/// The name table: (name, id, the entry's virtual address).
pub type Table = Vec<(String, i64, Option<u64>)>;

/// The getters' cases: {getter key: {id: case target}}.
pub type Cases = OMap<&'static str, OMap<i64, u64>>;

fn ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_') && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

/// `extern_table(img)`: the longest run of `{char* name, u32 id}` pairs that holds `presenceRequestOnline`.
///
/// # Errors
/// [`MenuError::Menu`] when no run of at least 50 names is found (not BFBC2Game.exe).
pub fn extern_table(img: &PeImage) -> MenuResult<Table> {
    let pair = |off: i64| -> Option<(String, i64)> {
        let o = usize::try_from(off).ok()?;
        let w = img.b.get(o..o.checked_add(8)?)?;
        let p = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        let i = u32::from_le_bytes([w[4], w[5], w[6], w[7]]);
        let s = img.cstr(u64::from(p), 80)?;
        (ident(&s) && i < 0x1000).then_some((s, i64::from(i)))
    };
    let mut best: Table = Vec::new();
    for va in img.find_cstring("presenceRequestOnline") {
        let va = u32::try_from(va).map_err(|_| MenuError::Reference)?;
        for j in img.find_dword(va) {
            let j = j as i64;
            if pair(j).is_none() {
                continue;
            }
            let mut lo = j;
            while pair(lo - 8).is_some() {
                lo -= 8;
            }
            let mut hi = j;
            while pair(hi + 8).is_some() {
                hi += 8;
            }
            let mut run = Vec::new();
            let mut o = lo;
            while o < hi + 8 {
                let (s, i) = pair(o).ok_or(MenuError::Reference)?;
                run.push((s, i, img.va(o as usize)));
                o += 8;
            }
            if run.len() > best.len() {
                best = run;
            }
        }
    }
    if best.len() < 50 {
        return Err(MenuError::Menu(format!(
            "{}: the extern / FSCommand name table was not found (is it BFBC2Game.exe?)",
            img.path
        )));
    }
    Ok(best)
}

/// `getter_cases(img)`: for build 795745 the ids each getter has a case for (empty for any other build).
///
/// # Errors
/// [`MenuError::Reference`] where a switch's table lies outside the file (the Python fails there).
pub fn getter_cases(img: &PeImage) -> MenuResult<Cases> {
    let mut out = Cases::default();
    if img.h.timestamp != BUILD_STAMP {
        return Ok(out);
    }
    for (key, default, switches) in GETTERS {
        let mut cases = OMap::default();
        for &(index, count, first, jumps) in switches {
            let io = img.off(index).ok_or(MenuError::Reference)?;
            for k in 0..count {
                let t = u64::from(*img.b.get(io + k).ok_or(MenuError::Reference)?);
                let o = img.off(jumps + 4 * t).ok_or(MenuError::Reference)?;
                let w = img.b.get(o..o + 4).ok_or(MenuError::Reference)?;
                let target = u64::from(u32::from_le_bytes([w[0], w[1], w[2], w[3]]));
                if target != default {
                    cases.insert(first + k as i64, target);
                }
            }
        }
        out.insert(key, cases);
    }
    Ok(out)
}
