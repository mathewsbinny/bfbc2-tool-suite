//! `meshview.Index`'s tables (`bfbc2-mesh-viewer\meshview.py`, rounds O3 and PR1b-2-rest): which bundle holds each
//! entry (the first stock bundle that lists it), and every Dx9 shader database's facts the mesh tools read - mesh part
//! name -> vertex layout record (after its GUID), database entry name -> the texture names its programs' parameter
//! blocks name - and the index's cache ([`load`], `work\tools_out\meshview_index.bin`, this module's own format since
//! round PR1b-2-rest: the Python's pickle retired).
//!
//! The bundles are given in `meshview._bundles`' order. A bundle whose header cannot be read, or a database that
//! cannot be picked by its name, read or parsed (or whose records point past their sections), is left out of the index
//! and named in [`MeshIndex::skipped`] (the retired Python reference skipped the first two kinds and raised on the
//! last; no DICE database has any of them): an index with something skipped is used but never cached, so a bundle
//! locked for a moment is not left out of every later run.
//!
//! Round TEST-PRUNE2 (one copy): xenolith's (`x360_frostbite_shaders::meshindex`), re-exported; its tests are
//! xenolith's. xenolith's build writes the cache by a temporary file renamed over it, without the suite's lock file
//! around the build.

pub use x360_frostbite_shaders::meshindex::*;
