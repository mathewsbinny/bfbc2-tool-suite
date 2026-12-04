//! What the examples and tests share: a level's placed objects and group members, read with `bc2-scene` as the editor
//! reads them (`bc2_render::level::placed`, round RX-TOOLS-1: a level of any root, its copy prepared when missing), as
//! [`Placed`]s; and the C++ harness to compare with.
#![allow(dead_code, reason = "each example uses part of it")]

use std::fs;
use std::path::{Path, PathBuf};

use bc2_render::world::Placed;

/// A level without a prepared copy gets the editor's ([`bc2_render::level::ensure_prepared`]).
///
/// # Errors
/// Preparing failed.
pub fn ensure_prepared(opfor: &Path, lv: &str) -> Result<(), String> {
    bc2_render::level::ensure_prepared(opfor, lv).map_err(|e| e.to_string())
}

/// A level's partition name (`MP_005`), its placed things and its weather folder ([`bc2_render::level::placed`]).
///
/// # Errors
/// The level cannot be prepared or its partition does not load.
pub fn placed(opfor: &Path, lv: &str) -> Result<(String, Vec<Placed>, Option<String>), String> {
    bc2_render::level::placed(opfor, lv).map_err(|e| e.to_string())
}

/// The C++ harness: `SHADERVIEW`, else the suite's `build\shaderview.exe` or `bfbc2-shader-tools\native\shaderview.exe`
/// (of this checkout, then of the main checkout beside it).
#[must_use]
pub fn shaderview() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("SHADERVIEW") {
        return Some(PathBuf::from(p));
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let main = here.join("..").join("bfbc2-tool-suite");
    [here, main]
        .iter()
        .flat_map(|r| {
            [
                r.join("build").join("shaderview.exe"),
                r.join("tools").join("shaderview").join("shaderview.exe"),
            ]
        })
        .find(|p| p.is_file())
}

/// The root the examples and tests read (round BFO-DATA1): `OPFOR` when set (any root: battlefield-opfor, a game
/// install, a legacy folder), else [`bc2_gamefs::game::find_opfor`] - `BFO_ROOT`, `OPFOR_ROOT`, then
/// `battlefield-opfor` beside the suite. The legacy `project-opfor-bfbc2` is never discovered; when nothing is found
/// the default `battlefield-opfor` beside the suite is answered (its levels simply are not prepared).
#[must_use]
pub fn opfor() -> PathBuf {
    if let Some(p) = std::env::var_os("OPFOR").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    bc2_gamefs::game::find_opfor(None, true, bc2_gamefs::game::Beside::Above(&[here]))
        .unwrap_or_else(|_| here.ancestors().nth(3).unwrap_or(here).join(bc2_gamefs::game::BFO_DIR))
}

/// Writes RGBA8 as a PNG.
///
/// # Errors
/// The file cannot be written.
pub fn save_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    let file = fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut wr| wr.write_image_data(rgba))
        .map_err(|e| e.to_string())
}
