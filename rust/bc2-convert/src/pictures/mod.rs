//! Project OPFOR's WW2 pictures (round OR4, "OPFOR in Rust" stage 4): the NumPy and Pillow work of its picture
//! tools, pixel for pixel - so the WW2 rebuild's pictures stay the bytes its oracle holds.
//!
//! | Project OPFOR (Python until OR4) | here |
//! |---|---|
//! | `pictures.py`: `render`, `framed`, `bleed`, `down` (the loadout pictures' renderer) | [`weapon`] |
//! | `ww2_loading.py`: `picture`, `level_picture`, `check`, `level_check` | [`loading`] |
//! | `weapon_icons.py`: `dxt5_alpha`, `silhouette`, `fit`; `minimap_icons.py`: `box_colours`, `paint` | [`icons`] |
//! | Pillow's `Image.resize` (`LANCZOS`, `BOX`) for 8-bit pictures, `Image.crop` | [`resample`] |
//! | `type95_icon.py`: `silhouette` (round OR14; `onslaught/console_icons.py` uses it too) | [`side`] |
//! | Pillow's `ImageDraw.polygon(xy, fill=ink)` on an 8-bit picture | [`polygon`] |
//!
//! The DXT encoding stays the suite's `texwrite` (its principal axes `numpy.linalg.eigh`'s to the bit, computed in
//! [`crate::eigh3`] since round OR14); the preview sheets
//! (Pillow's text) stay OPFOR's Python.
//!
//! Round TEST-PRUNE2: the picture types and the tools above but [`loading`] are xenolith's
//! (`x360_frostbite::picture`, re-exported: one copy); the loading pictures stay the suite's.

pub use x360_frostbite::picture::*;

#[allow(
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::needless_range_loop,
    clippy::doc_markdown,
    clippy::float_cmp,
    clippy::manual_midpoint,
    clippy::chunks_exact_to_as_chunks,
    clippy::too_many_lines,
    clippy::manual_is_multiple_of,
    clippy::if_not_else,
    reason = "pixel loops over pictures whose sizes are checked on entry; NumPy's names and its exact float compares \
              kept for review against the Python"
)]
pub mod loading;
