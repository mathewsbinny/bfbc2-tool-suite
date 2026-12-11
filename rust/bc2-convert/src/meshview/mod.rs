//! The mesh viewer's model in Rust (round GR3): `bfbc2-mesh-viewer\meshview.py`'s `Index`, `load_mesh`,
//! `stack_models` and `render` ported, so the map editor's asset preview shows a mesh as the mesh viewer read and drew
//! it - the same index (its cache shared, [`cache`]), the same parts, vertices, texture coordinates, indices, colour
//! textures and, for the side / top / front pictures, the same pixels ([`render`]). The Python stays the reference
//! (and `meshview.py --png` the picture command line); `tests/test_meshview_gr3.py`'s recorded answers and the
//! editor's `gr3` tests hold the two together.
//!
//! How a mesh is read (the console converter's `FORMAT.md` sections 3-4): `<mesh>_lod<N>_data.res` (`MeshData`) names
//! its parts and their vertex and index ranges; each part's vertex layout is in a level's Dx9 shader database
//! (`<mesh>_lod<N>/<part>/standard`); the mesh blueprint (`<mesh>.dbx`) gives each surface its shader, and the
//! database entry `<mesh>/<shader>` names the shader's textures. Positions are the rest positions.
//!
//! Round TEST-PRUNE2: the index, its cache and the renderer are xenolith's (`x360_frostbite_shaders::meshview`,
//! re-exported: one copy); the preview page ([`page`]) stays the suite's.

pub use x360_frostbite_shaders::meshview::*;

#[allow(clippy::many_single_char_names, reason = "pixel and colour names: x, y, r, g, b")]
pub mod page;
