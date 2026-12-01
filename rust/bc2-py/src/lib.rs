//! Python bindings for the suite's Rust core: the module `bc2_native`, built by `rust/build_native.py` into
//! `core/` (README.md, "The Rust core").
//!
//! The bindings only convert: every format lives in `bc2-formats`. `core/bfbc2core/dbx.py` calls this module when
//! it is importable and falls back to its own Python reader otherwise (`BFBC2_PURE_PYTHON=1` forces the
//! fallback). Texture conversion and NavKit's grid walks have no Python twin since 2026-11-17: they need the module,
//! and `bfbc2core.native` uses it only when its `__source_hash__` matches the checkout's sources. The work runs with
//! the interpreter released, the batch functions on all cores.
//!
//! Errors are `ValueError`s with `bc2-formats`' message, as the Python reader raises them (and, for bundles,
//! `KeyError` for an entry that is not there and `OSError` for a file that cannot be read). The binding is tested
//! from Python (`core/tests/test_dbx_native.py`, `core/tests/test_fbrb_native.py`), where an interpreter exists.
//!
//! `core/bfbc2core/fbrb.py` calls the `fbrb_*` functions the same way: the reading, decompression and the batch
//! function's bundles run with the interpreter released. `fbrb_read` / `fbrb_read_many` go through the bundle
//! cache (round E3e, `fbrb_cache.rs`: `fbrb_cache_config`, `fbrb_cache_configure`, `fbrb_cache_stats`,
//! `fbrb_cache_clear`, `fbrb_cache_superseded` (round QW1), and `fbrb_read_uncached`, the read without it).
//!
//! APT movies (`apt.rs`, round E3n): `apt_constants`, `apt_decode` / `apt_decode_many`, for
//! `bfbc2-console-readers/apt/apt.py`; the menu tools' movie model `AptModel` and `apt_roundtrip_many`,
//! `apt_check_many`, `apt_refs_many` (`aptmodel.rs`, round E4c) for aptgraft, aptcheck and aptrefs.
//! `pacific_main_nav` / `pacific_main_root` / `apt_dump_text` / `LocFile` / `loc_languages` / `loc_load`
//! (`menuedits.rs`, round OR14); `AptMovie` / `AptError` / `apt_split_image_part` (`aptmovie.rs`, round OR14): aptgraft.py's movie API over
//! `bc2_menu::graft` for Project OPFOR's WW2 and Onslaught icon / crosshair tools.
//!
//! BF1943's bundles (`bf1943.rs`, round PR1b-1-rest): `bf1943_check`, `bf1943_read` (restart points),
//! `bf1943_reader`, `bf1943_restarts` / `bf1943_restarts_clear`, for `bfbc2-bf1943-import/bf1943import.py`'s `Source`.
//!
//! DbxEdit's commands (`dbxedit.rs`): `dbxedit_run` / `dbxedit_run_many`, for `core/bfbc2core/dbxedit.py`; FbrbTool's
//! (`fbrbtool.rs`): `fbrbtool_run` / `fbrbtool_run_many`, for `core/bfbc2core/fbrbtool.py`.
//!
//! The stock-MP AI layer (`stockmp.rs`, round E4a): `stockmp_*`, for `bfbc2-stockmp-ai` (`bc2_stockmp`).
//!
//! Round F0's formats, each answering `None` where the Python reference must run: `hpd_parse` / `hpd_write` /
//! `kymesh_write` (`pathdata.rs`), `loc_*`, `LocTable`, `bigf_parse` (`loc.rs`), `stfs_open`, `StfsReader`,
//! `xiso_*` (`console.rs`), `wave_read` / `wave_write_pc` / `sps_read` / `snr_read` / `sps_write` (`wave.rs`),
//! `mesh_parse` / `mesh_write` / `meshset_parse` / `meshset_write` (`meshdata.rs`), `texture_tiled` / `_packed` /
//! `_layout` / `_levels` / `_decode` and `havok_classes` (`texcheck.rs`).
//!
//! The writers (`writers.rs`): `dbx_write` (`dbx.write` of a Python tree), `fbrb_pack` / `fbrb_pack_many`
//! (FbrbTool's `pack`, `fbrb.pack`), `fbrb_unpack` (FbrbTool's `unpack`, `fbrb.unpack`) and `zlib_deflate`.
//!
//! Granny resources (`granny.rs`): the `Granny` class (`granny.Granny`), `granny_root` / `granny_roots_many` and
//! `granny_to_pc` / `granny_to_pc_many`, for `bfbc2-anim-tools/granny.py`.
//!
//! The converter's (`convert.rs`): `texture_convert` / `texture_convert_many`, and the EA-XAS audio codec
//! (`xas_encode_many`, `xas_decode_frames`) that `bfbc2-console-convert/audio.py` needs;
//! `mesh_vertices`, `havok_convert_packfile` / `havok_verify_packfile` / `HavokClasses` (rounds E3g, E3o) for
//! `mesh.py` and `havok.py`.
//!
//! The map and bot test harness and the crash-reader tools (`harness.rs`, round E4f): `harness_sessions` /
//! `harness_sessions_file`, `crash_log_before`, `harness_pair_bits`, `HarnessCells` and `ExeHandle`.
//!
//! Round F2b (`importer.rs`): `mopp_*`, `havokport_*` / `PortLayouts`, `catalogue_build` /
//! `catalogue_exe_identifiers` / `catalogue_load` / `catalogue_key` / `catalogue_cache_bytes` (PR1b-1e), `emitteratlas_*`, `MeshLayouts` for `bfbc2-bf1943-import` (through `importcore.py`);
//! `pefile.rs`: `pe_raw_*` for `menucommon.PEImage`; `coretext.rs`: `xmlinst_*` and `navtune_*` for `bfbc2core`.
//!
//! Round F3 (`aim_pathmesh_audio.rs`): `aimanim_*`, `hpd_mesh_layout` / `hpd_mesh_coverage`, `audio_xma_parts` /
//! `audio_xma2_riff` / `audio_xas_blocks`, `navkit_navsample_v3` /
//! `navkit_navsample_write`, `hkpack_parse`; `xenos_disasm_body` (`xenos.rs`).
//!
//! Round F4 (`culltree_audio_havok.rs`): `culltree_strings`, `audio_convert` / `audio_decode`, `hkpack_open` / `HkPackfile`,
//! `navkit_asset_bodies`, `texqa_read`; `xenos_disasm` (`xenos.rs`). (`meshview_part` went in round PR1b-2-rest:
//! `load_mesh` is the Rust port's, `MeshViewIndex.load_mesh`.)

mod aim_pathmesh_audio;
mod apt;
mod aptmodel;
mod aptmovie;
mod bf1943;
mod budget;
mod console;
mod convert;
mod converters;
mod coretext;
mod culltree;
mod culltree_audio_havok;
mod dbxedit;
mod dbxport;
mod effectport;
mod fbrb_cache;
mod fbrbtool;
mod geometry;
mod granny;
mod harness;
mod importer;
mod kymesh;
mod ledger;
mod loc;
mod menuart;
mod menuedits;
mod meshdata;
mod meshindex;
mod navapply;
mod navbuild;
mod navdetail;
mod navfile;
mod navgraph;
mod navpath;
mod navsampler;
mod navstage;
mod navtools;
mod navtrace;
mod navwalk;
mod onslaught;
mod onsport_fixes;
mod onsport_late;
mod pathdata;
mod pefile;
mod physmat;
mod pictures;
mod rebuild;
mod scene;
mod shaderdb_handle;
mod shaderdb_levels;
mod shaderdb_merge;
mod shaderdb_open;
mod shaders;
mod shadertranslate;
mod stockmp;
mod testrun;
mod texcheck;
mod wave;
mod window;
mod writers;
mod ww2build;
mod xenos;

use bc2_formats::dbx::{self, DbxError, DbxTree};
use bc2_formats::fbrb::{self, FbrbError};
use pyo3::exceptions::{PyKeyError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyBytesMethods, PyList, PyString, PyTuple};

/// `bc2-formats`' error as Python's: a `ValueError` with the same message.
fn value_error(e: &DbxError) -> PyErr {
    PyValueError::new_err(e.to_string())
}

/// The bytes of each item of `items` (a sequence of `bytes`).
fn byte_slices<'a>(items: &'a [Bound<'_, PyBytes>]) -> Vec<&'a [u8]> {
    items.iter().map(PyBytesMethods::as_bytes).collect()
}

/// Builds the Python tree of a parsed file through the caller's `Element` and `DbxFile` classes, so the result is
/// exactly what `dbx.parse` returns (dataclass instances, mutable, deep-copyable). It reads the compact
/// [`DbxTree`] (no owned Rust tree in between) and walks it in file order without recursion: each container's
/// children list is made with it and filled as the walk passes its subtree.
struct Builder<'py> {
    py: Python<'py>,
    element: Bound<'py, PyAny>,
    strings: Vec<Bound<'py, PyString>>,
    empty_str: Bound<'py, PyString>,
    empty_bytes: Bound<'py, PyBytes>,
}

impl<'py> Builder<'py> {
    fn new(py: Python<'py>, element: &Bound<'py, PyAny>, tree: &DbxTree<'_>) -> Self {
        Self {
            py,
            element: element.clone(),
            strings: tree.strings().iter().map(|s| PyString::new(py, s)).collect(),
            empty_str: PyString::new(py, ""),
            empty_bytes: PyBytes::new(py, b""),
        }
    }

    fn s(&self, id: dbx::StrId) -> Bound<'py, PyString> {
        self.strings.get(id as usize).unwrap_or(&self.empty_str).clone()
    }

    fn file(&self, file_cls: &Bound<'py, PyAny>, tree: &DbxTree<'_>) -> PyResult<Bound<'py, PyAny>> {
        let strings = PyList::new(self.py, &self.strings)?;
        let roots = PyList::empty(self.py);
        // the levels being walked, innermost last: their remaining elements and the list they go to
        let mut stack = vec![(tree.roots(), roots.clone())];
        while let Some((level, list)) = stack.last_mut() {
            let Some(n) = level.next() else {
                stack.pop();
                continue;
            };
            let attributes = PyList::empty(self.py);
            for (k, v) in n.attribute_ids() {
                attributes.append(PyTuple::new(self.py, [self.s(k), self.s(v)])?)?;
            }
            let none = || self.py.None().into_bound(self.py);
            let children = n.is_container().then(|| PyList::empty(self.py));
            let (text, raw, kids) = match (&children, n.text_id()) {
                (Some(c), _) => (self.empty_str.clone(), self.empty_bytes.clone(), c.clone().into_any()),
                (None, Some(t)) => (self.s(t), self.empty_bytes.clone(), none()),
                (None, None) => (self.empty_str.clone(), PyBytes::new(self.py, n.raw()), none()),
            };
            list.append(
                self.element
                    .call1((self.s(n.tag_id()), n.kind(), attributes, text, raw, kids))?,
            )?;
            if let Some(c) = children {
                stack.push((n.children(), c));
            }
        }
        file_cls.call1((strings, roots))
    }
}

/// `dbx.parse(data)` through Rust: `element_cls(tag, kind, attributes, text, raw, children)` per element and
/// `file_cls(strings, roots)` for the file.
#[pyfunction]
fn dbx_parse<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyBytes>,
    element_cls: &Bound<'py, PyAny>,
    file_cls: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let bytes = data.as_bytes();
    let tree = py.detach(|| dbx::parse_tree(bytes)).map_err(|e| value_error(&e))?;
    Builder::new(py, element_cls, &tree).file(file_cls, &tree)
}

/// `dbx.to_xml(data)` through Rust.
#[pyfunction]
fn dbx_to_xml(py: Python<'_>, data: &Bound<'_, PyBytes>) -> PyResult<String> {
    let bytes = data.as_bytes();
    py.detach(|| dbx::to_xml(bytes)).map_err(|e| value_error(&e))
}

/// `dbx_parse` of many files: parsed on all cores, then built as Python trees in order. Each item is a file or the
/// `ValueError` it raised (returned, not raised).
#[pyfunction]
#[expect(
    clippy::needless_pass_by_value,
    reason = "PyO3 extracts a list argument as an owned Vec"
)]
fn dbx_parse_many<'py>(
    py: Python<'py>,
    items: Vec<Bound<'py, PyBytes>>,
    element_cls: &Bound<'py, PyAny>,
    file_cls: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyList>> {
    let slices = byte_slices(&items);
    let out = PyList::empty(py);
    window::map(
        py,
        &slices,
        |s| s.len(),
        |s| dbx::parse_tree(s),
        |r| match r {
            Ok(t) => out.append(Builder::new(py, element_cls, &t).file(file_cls, &t)?),
            Err(e) => out.append(value_error(&e).into_value(py)),
        },
    )?;
    Ok(out)
}

/// `dbx_to_xml` of many files on all cores. Each item is the XML or the `ValueError` it raised (returned).
#[pyfunction]
#[expect(
    clippy::needless_pass_by_value,
    reason = "PyO3 extracts a list argument as an owned Vec"
)]
fn dbx_to_xml_many<'py>(py: Python<'py>, items: Vec<Bound<'py, PyBytes>>) -> PyResult<Bound<'py, PyList>> {
    let slices = byte_slices(&items);
    let out = PyList::empty(py);
    window::map(
        py,
        &slices,
        |s| s.len(),
        |s| dbx::to_xml(s),
        |r| match r {
            Ok(s) => out.append(s),
            Err(e) => out.append(value_error(&e).into_value(py)),
        },
    )?;
    Ok(out)
}

/// Each file's instance types (`[i.attr('type') for i in dbx.parse(d).instances]`, `None` for an instance without
/// one) with, for each, whether its UTF-8 bytes occur in the file - parsed on all cores, no Python tree built
/// (effectport's emitter index, round E3g). Each item is `(types, present)` or the `ValueError` (returned; a file
/// with no partition is one too: the Python tree has no `roots[0]`).
#[pyfunction]
#[expect(
    clippy::needless_pass_by_value,
    reason = "PyO3 extracts a list argument as an owned Vec"
)]
fn dbx_instance_types_many<'py>(py: Python<'py>, items: Vec<Bound<'py, PyBytes>>) -> PyResult<Bound<'py, PyList>> {
    use rayon::prelude::*;
    type Types = (Vec<Option<String>>, Vec<bool>);
    let slices = byte_slices(&items);
    let found: Vec<Result<Types, String>> = py.detach(|| {
        slices
            .par_iter()
            .map(|d| {
                if d.is_empty() || !dbx::is_binary(d) {
                    return Err("not a binary .dbx file".to_owned()); // dbx.parse's _check
                }
                let tree = dbx::parse_tree(d).map_err(|e| e.to_string())?;
                if tree.partition().is_none() {
                    return Err("no partition".to_owned());
                }
                let types: Vec<Option<String>> = tree.instances().map(|n| n.attr("type").map(str::to_owned)).collect();
                let present = types
                    .iter()
                    .map(|t| {
                        t.as_ref()
                            .is_some_and(|t| t.is_empty() || d.windows(t.len()).any(|w| w == t.as_bytes()))
                    })
                    .collect();
                Ok((types, present))
            })
            .collect()
    });
    let out = PyList::empty(py);
    for r in found {
        match r {
            Ok(t) => out.append(t)?,
            Err(e) => out.append(PyValueError::new_err(e).into_value(py))?,
        }
    }
    Ok(out)
}

/// `bc2-formats`' bundle error as `fbrb.py` raises it: `KeyError` for a missing entry (named as `keys` gives it),
/// `OSError` for a file that cannot be read, else `ValueError`, each naming the bundle as the Python reader does.
pub(crate) fn fbrb_error(e: FbrbError, path: &str, keys: &[String]) -> PyErr {
    match e {
        FbrbError::Io(io) => io.into(),
        FbrbError::NotBundle => PyValueError::new_err(format!("{path} is not an FbRB bundle")),
        FbrbError::MissingEntry { index } => {
            let name = keys.get(index).map_or("?", String::as_str);
            PyKeyError::new_err(format!("{name} is not an entry of {path}"))
        }
        FbrbError::PayloadEnds => {
            PyValueError::new_err(format!("{path}: the payload ends before entry data (damaged bundle)"))
        }
        other => PyValueError::new_err(format!("{path}: {other}")),
    }
}

/// `fbrb._header(path)` through Rust: `([entry_cls(name, type, flags, offset, size, size2), ...], zipped, payload
/// start)`. Only the header is read.
#[pyfunction]
fn fbrb_header<'py>(
    py: Python<'py>,
    path: &str,
    entry_cls: &Bound<'py, PyAny>,
) -> PyResult<(Bound<'py, PyList>, bool, u64)> {
    let h = py
        .detach(|| fbrb::entries_path(path))
        .map_err(|e| fbrb_error(e, path, &[]))?;
    let out = PyList::empty(py);
    for e in &h.entries {
        out.append(entry_cls.call1((&e.name, &e.type_name, e.flags, e.offset, e.size, e.size2))?)?;
    }
    Ok((out, h.zipped, h.payload_start))
}

pub(crate) fn bytes_list<'py>(py: Python<'py>, data: &[Vec<u8>]) -> PyResult<Bound<'py, PyList>> {
    PyList::new(py, data.iter().map(|d| PyBytes::new(py, d)))
}

/// `fbrb.read(path, keys)` through Rust: the data of each entry, in the order of `keys` (`lowered`: each key's
/// `str.lower()`, which entry names are matched against).
#[pyfunction]
#[expect(
    clippy::needless_pass_by_value,
    reason = "PyO3 extracts a list argument as an owned Vec"
)]
fn fbrb_read<'py>(
    py: Python<'py>,
    path: &str,
    keys: Vec<String>,
    lowered: Vec<String>,
) -> PyResult<Bound<'py, PyList>> {
    let data = py
        .detach(|| bc2_gamefs::bundles::read_path(path, &lowered))
        .map_err(|e| fbrb_error(e, path, &keys))?;
    bytes_list(py, &data)
}

/// `fbrb_read` of many `(path, keys, lowered)` items, one bundle per core. Each result is the list of the entries'
/// data or the exception it raised (returned, not raised).
#[pyfunction]
#[expect(
    clippy::needless_pass_by_value,
    reason = "PyO3 extracts a list argument as an owned Vec"
)]
fn fbrb_read_many(py: Python<'_>, items: Vec<(String, Vec<String>, Vec<String>)>) -> PyResult<Bound<'_, PyList>> {
    let jobs: Vec<(&str, Vec<&str>)> = items
        .iter()
        .map(|(p, _, low)| (p.as_str(), low.iter().map(String::as_str).collect()))
        .collect();
    let out = PyList::empty(py);
    let mut names = items.iter();
    // One bundle per core at a time: a bundle's entries are the large thing here (round PR1b-1).
    window::map_min(
        py,
        &jobs,
        |_| window::WINDOW_BYTES,
        threads(),
        |(p, n)| bc2_gamefs::bundles::read_path(p, n),
        |r| {
            let (path, keys, _) = names
                .next()
                .ok_or_else(|| PyValueError::new_err("fbrb_read_many: results past the items"))?;
            match r {
                Ok(data) => out.append(bytes_list(py, &data)?),
                Err(e) => out.append(fbrb_error(e, path, keys).into_value(py)),
            }
        },
    )?;
    Ok(out)
}

/// The number of worker threads the batch functions use (`BFBC2_WORKERS`, else `RAYON_NUM_THREADS`, else every core:
/// `bc2_gamefs::workers`).
#[pyfunction]
fn threads() -> usize {
    bc2_formats::threads()
}

/// The suite's Rust core (`rust/`): binary DBX parsing, XML and writing, used by `bfbc2core.dbx` when built; bundle
/// reading and packing, used by `bfbc2core.fbrb`; terrain, water and collision, used by `bfbc2core.terrain`, `water`
/// and `collision`.
#[pymodule]
mod bc2_native {
    #[pymodule_export]
    use super::{
        dbx_instance_types_many, dbx_parse, dbx_parse_many, dbx_to_xml, dbx_to_xml_many, fbrb_header, fbrb_read,
        fbrb_read_many, threads,
    };

    #[pymodule_export]
    use super::geometry::{
        collision_index, havok_index, havok_triangles, havok_triangles_files, terrain_heights, terrain_tail,
        water_mesh, water_shaders, water_visual,
    };

    #[pymodule_export]
    use super::scene::scene_load;

    #[pymodule_export]
    use super::budget::{caches_clear, caches_prune, caches_prune_total};
    #[pymodule_export]
    use super::dbxedit::{dbxedit_run, dbxedit_run_many};
    #[pymodule_export]
    use super::dbxport::{DbxCatalogue, DbxRules, DbxTemplates, dbx_instance_guids, dbxport_port};
    #[pymodule_export]
    use super::fbrb_cache::{
        fbrb_cache_clear, fbrb_cache_config, fbrb_cache_configure, fbrb_cache_stats, fbrb_cache_superseded,
        fbrb_read_uncached,
    };
    #[pymodule_export]
    use super::fbrbtool::{fbrbtool_gunzip, fbrbtool_run, fbrbtool_run_many};

    #[pymodule_export]
    use super::bf1943::{
        bf1943_check, bf1943_read, bf1943_reader, bf1943_restarts, bf1943_restarts_clear, dbxparity_instances,
    };

    #[pymodule_export]
    use super::writers::{dbx_write, fbrb_pack, fbrb_pack_many, fbrb_unpack, zlib_deflate};

    #[pymodule_export]
    use super::shaderdb_handle::{
        ShaderDbHandle, shaderdb_block_constants, shaderdb_block_engine_textures, shaderdb_block_textures,
        shaderdb_texture_kind,
    };
    #[pymodule_export]
    use super::shaderdb_levels::{shadercover_levels, shaderdb_level_scan, shaderdb_retexture};

    // round OR5: OPFOR's console Onslaught import (console_onslaught.build / install, bc2_install::onslaught)
    #[pymodule_export]
    use super::menuart::{menuart_atlas_infos, menuart_dxt5_decode, menuart_dxt5_encode};
    #[pymodule_export]
    use super::onslaught::{onslaught_build, onslaught_install_plan};
    // round OR9: the console port's stages 2 - 4 (console_linux_base / console_mode / console_loadset)
    #[pymodule_export]
    use super::onslaught::{onsport_linux, onsport_loadset, onsport_mode};
    // round OR10: stages 5 - 7 (console_vehicles / console_soldiers / console_shaders)
    #[pymodule_export]
    use super::onslaught::{onsport_shaders, onsport_soldiers, onsport_vehicles};
    #[pymodule_export]
    use super::testrun::{testrun_ini_get, testrun_ini_restore, testrun_ini_set, testrun_ini_unset, testrun_watch};
    // round OR7: OPFOR's WW2 rebuild as a step graph (rebuild_all's runner, stepstamps' decisions: bc2_install::rebuild)
    #[pymodule_export]
    use super::rebuild::{rebuild_derive, rebuild_graph, rebuild_run};
    // round OR15: the one install ledger (bc2_install::ledgerapi) for bfbc2core.gameledger and opforcore.stages
    #[pymodule_export]
    use super::ledger::ledger_call;
    // round OR12: the console port's stages 11 - 13 (console_cull / console_loading / console_hud)
    #[pymodule_export]
    use super::onsport_late::{onsport_cull, onsport_hud, onsport_hud_movie, onsport_loading};
    // round OR13: the Napisal-level fixes (apply_ai_template / apply_combat_squads / apply_sector_offsets)
    #[pymodule_export]
    use super::onsport_fixes::{
        onsport_aitemplate_bundle, onsport_aitemplate_decide, onsport_aitemplate_sources, onsport_sectoroff_assets,
        onsport_sectoroff_bundle, onsport_sectoroff_plan, onsport_squads_bundle, onsport_squads_plan,
    };
    // round OR13: stage 14 (console_icons), the shader audit (console_shader_audit), the driver (console_port)
    #[pymodule_export]
    use super::onsport_fixes::{
        onsport_audit, onsport_driver_blocks, onsport_driver_plan, onsport_icons, onsport_icons_coverage,
        onsport_icons_staged,
    };
    // round OR2: OPFOR's WW2 level build (wake_install.build's parts, bc2_install::levelbuild)
    #[pymodule_export]
    use super::shaderdb_merge::ShaderMerger;
    #[pymodule_export]
    use super::shaderdb_open::{shaderdb_dx_in_name, shaderdb_open, shaderdb_pick};
    #[pymodule_export]
    use super::shaders::{shaderdb_parse, shaderdb_write};
    #[pymodule_export]
    use super::ww2build::{
        Ww2Index, Ww2PackJob, ww2build_air_superiority_mode, ww2build_closure, ww2build_description,
        ww2build_edit_level, ww2build_emitter_atlas, ww2build_fetch_stock, ww2build_forget_index, ww2build_icon_gate,
        ww2build_kit_voices, ww2build_level_list_items, ww2build_level_list_query, ww2build_level_list_xml,
        ww2build_level_names, ww2build_live_entries, ww2build_loaded_names, ww2build_masked_names, ww2build_mesh_flags,
        ww2build_model_group_check, ww2build_ondemand_bundles, ww2build_ondemand_waves, ww2build_our_files,
        ww2build_pack_lines, ww2build_pack_many, ww2build_pack_start, ww2build_patch_bundle, ww2build_patch_ours,
        ww2build_patch_refs, ww2build_port_missing, ww2build_primary_type, ww2build_remap_targets, ww2build_root_files,
        ww2build_sky_patch, ww2build_stage_reset, ww2build_stock_bundles, ww2build_stock_index, ww2build_terrain_files,
        ww2build_undergrowth_files, ww2build_undergrowth_scales, ww2build_write_stage, ww2build_ww2_common,
    };

    // round OR8: the WW2 effect porter and sound porter (effectport.py's and OPFOR's port_sounds' Python retired)
    #[pymodule_export]
    use super::effectport::{
        effectport_forget, effectport_levels, effectport_port, effectport_port_many, effectport_templates,
        effectport_walk, soundport_fills, soundport_not_streaming, soundport_port,
    };

    // round OR11: the console port's stages 8 - 10 (console_markv / console_input / console_deps) and the seat rules
    // the shader audit shares
    #[pymodule_export]
    use super::onslaught::{onsport_deps, onsport_input, onsport_markv, onsport_role_inputs, onsport_seat_edits};

    // round OR4: OPFOR's material grid and pictures (physmat, the texture glue, the pictures)
    #[pymodule_export]
    use super::physmat::{physmat_group_faces, physmat_havok_lists, physmat_list_hashes, physmat_set_parts};
    #[pymodule_export]
    use super::pictures::{
        meshview_page, pictures_box_colours, pictures_down, pictures_fit, pictures_level_check, pictures_level_picture,
        pictures_loading_check, pictures_loading_picture, pictures_paint, pictures_resize, pictures_silhouette,
        pictures_weapon_framed, pictures_weapon_render,
    };
    // round OR14: type95_icon.silhouette (a mesh from the side) and Pillow's polygon fill
    #[pymodule_export]
    use super::pictures::{pictures_polygon, pictures_side_silhouette, pictures_side_ties};
    #[pymodule_export]
    use super::ww2build::{
        ww2build_grid_merge, ww2build_grid_names, ww2build_grid_redirect, ww2build_grid_roots, ww2build_res_types,
        ww2build_stage_textures,
    };

    #[pymodule_export]
    use super::shadertranslate::{
        shadertranslate_by_role, shadertranslate_discards, shadertranslate_element_map, shadertranslate_entry_blocks,
        shadertranslate_foreign, shadertranslate_match_entries, shadertranslate_mesh_of, shadertranslate_missing,
        shadertranslate_offer_kinds, shadertranslate_part_users, shadertranslate_patch_inputs, shadertranslate_perms,
        shadertranslate_plan, shadertranslate_soldier_element_map, shadertranslate_vertex_elements,
    };

    #[pymodule_export]
    use super::stockmp::{
        stockmp_author, stockmp_author_refusal, stockmp_check_changes, stockmp_check_external, stockmp_check_structure,
        stockmp_dbx_round_trips, stockmp_folder_index, stockmp_instance_facts, stockmp_level_model, stockmp_new_guid,
        stockmp_packed_check,
    };

    #[pymodule_export]
    use super::culltree::{culltree_contains, culltree_dbx_files, culltree_elements};

    #[pymodule_export]
    use super::harness::{
        ExeHandle, HarnessCells, crash_log_before, harness_pair_bits, harness_sessions, harness_sessions_file,
        harness_x86_decode,
    };

    #[pymodule_export]
    use super::convert::{
        HavokClasses, havok_convert_packfile, havok_verify_packfile, mesh_vertices, texture_convert,
        texture_convert_many, xas_decode_frames, xas_encode_many,
    };

    #[pymodule_export]
    use super::apt::{AptLines, apt_constants, apt_decode, apt_decode_many};

    #[pymodule_export]
    use super::coretext::{navtune_dumps, navtune_summary, navtune_validate, xmlinst_field_ref, xmlinst_instances};

    #[pymodule_export]
    use super::pefile::{pe_raw_find_cstring, pe_raw_find_dword, pe_raw_header, pe_raw_strings};

    #[pymodule_export]
    use super::importer::{
        MeshLayouts, PortLayouts, catalogue_build, catalogue_cache_bytes, catalogue_exe_identifiers, catalogue_key,
        catalogue_load, emitteratlas_build, emitteratlas_prove, emitteratlas_same_but_uv, havokport_bodies,
        havokport_finish, havokport_havok_materials, havokport_part_materials, havokport_part_run,
        havokport_restructure, havokport_run_table, havokport_run_table_to_pc, havokport_subparts,
        havokport_ufloat8_table, havokport_with_face_materials, havokport_with_havok_materials,
        havokport_with_part_materials, havokport_wrapper, mopp_complete, mopp_query, mopp_query_box, mopp_ray_cast,
        mopp_ray_cast_brute,
    };

    #[pymodule_export]
    use super::aptmodel::{AptModel, apt_check_many, apt_refs_many, apt_roundtrip_many};
    // round OR14: aptgraft's movie API for OPFOR's WW2 / Onslaught tools (bc2_menu::graft)
    #[pymodule_export]
    use super::aptmovie::{AptError, AptMovie, apt_split_image_part};
    // round OR14: menu_install.py's edits, the dump, bc2loc's LocFile (bc2_menu::pacific / loc)
    #[pymodule_export]
    use super::menuedits::{LocFile, apt_dump_text, loc_languages, loc_load, pacific_main_nav, pacific_main_root};

    #[pymodule_export]
    use super::granny::{Granny, granny_root, granny_roots_many, granny_to_pc, granny_to_pc_many};

    #[pymodule_export]
    use super::navbuild::{
        NavGrid, NavLevel, navkit_centre_cells, navkit_float_ops, navkit_matched_flags, navkit_nearest_cells,
    };

    #[pymodule_export]
    use super::navgraph::{NavAreas, NavLinkScope, navkit_area_cells, navkit_round3};

    #[pymodule_export]
    use super::xenos::{
        XenosProgram, xenos_disasm, xenos_disasm_body, xenos_float_repr, xenos_helpers, xenos_microcode, xenos_parse,
        xenos_parse_many, xenos_translate, xenos_translate_many, xenos_tree_program,
    };

    #[pymodule_export]
    use super::aim_pathmesh_audio::{
        aimanim_parse, aimanim_to_pc, aimanim_write, audio_xas_blocks, audio_xma_parts, audio_xma2_riff, hkpack_parse,
        hpd_mesh_coverage, hpd_mesh_layout, navkit_navsample_v3, navkit_navsample_write,
    };

    // round F4: F3's leftovers
    #[pymodule_export]
    use super::culltree_audio_havok::{
        HkPackfile, audio_convert, audio_decode, audio_xma_decode, culltree_strings, hkpack_open, navkit_asset_bodies,
        texqa_read,
    };

    #[pymodule_export]
    use super::navpath::PathGraph;

    #[pymodule_export]
    use super::kymesh::{kymesh_parse, navkit_mesh_cells, navkit_navdata_areas, navkit_union_roots};

    #[pymodule_export]
    use super::console::{
        StfsReader, stfs_open, stfs_refusal, xiso_find_partition, xiso_find_partition_bytes, xiso_walk, xiso_walk_bytes,
    };

    #[pymodule_export]
    use super::wave::{snr_read, sps_read, sps_write, wave_read, wave_write_pc};

    #[pymodule_export]
    use super::meshdata::{mesh_parse, mesh_write, meshset_parse, meshset_write};

    #[pymodule_export]
    use super::texcheck::{
        havok_classes, texture_decode, texture_layout, texture_levels, texture_packed, texture_tiled,
    };

    #[pymodule_export]
    use super::loc::{LocTable, bigf_parse, loc_decode, loc_histogram, loc_khash, loc_parse, loc_write};

    #[pymodule_export]
    use super::pathdata::{hpd_parse, hpd_write, kymesh_write};

    #[pymodule_export]
    use super::converters::{
        TexWriteJob, granny_add_tracks, granny_curve_keys, granny_orientation_plan, granny_sample, granny_shift_plan,
        havok_convert_wrapper, mesh_console_layouts, mesh_decode, mesh_relayout, mesh_relayout_blocks, skin_bounds,
        skin_cut, skin_decode, skin_encode, skin_lay_out, skin_winding, terrain_convert, terrain_heightfield,
        terrain_material_names, terrain_road_strips, terrain_visual_terrain_parts, terrain_visual_water_parts,
        texture_check, texwrite_alpha, texwrite_l8_bytes, texwrite_l8_down, texwrite_levels, texwrite_principal_axes,
        texwrite_resource, texwrite_wrapped,
    };

    // round PR1b-2-rest2: decimate.py's edge collapses and shapes.py's products, tangents and windings
    // (bfbc2-model-tools)
    #[pymodule_export]
    use super::converters::{model_decimate, shapes_matmul, shapes_tangents, shapes_turn_over};

    // round PR1b-2-rest: the mesh viewer's Python API on its Rust port (bfbc2-mesh-viewer\meshview.py; round O3's
    // meshview_index went with the pickle cache)
    #[pymodule_export]
    use super::meshindex::{MeshViewIndex, meshview_open, meshview_render, meshview_stack};

    // round NK1: navkit apply's edit stage (navlinks.py / navtraversal.py retired)
    #[pymodule_export]
    use super::navapply::{navkit_graph_edits, navkit_traversal};

    // round NK2: a build's graphs to its file (navislands.prune, prune_order_nodes, finalize_graph, write_file's
    // assembly retired; sector_links is NavLevel.sector_links)
    #[pymodule_export]
    use super::navfile::{navkit_shadow_islands, navkit_write_graphs};

    // round NK3: an area's detail features (navdetail.py's broken_sides ... _f_point retired)
    #[pymodule_export]
    use super::navdetail::{navkit_detail_f_cells, navkit_detail_features};

    // round NK4: walkability end to end (navsample.load's run, coarse, the hand edits, water, the extent, walkable)
    #[pymodule_export]
    use super::navwalk::{
        navkit_coarse, navkit_deep_water, navkit_edit_masks, navkit_ladder_ends, navkit_navsample_stream,
        navkit_near_points, navkit_outside_bounds, navkit_region_mask, navkit_walk_stage, navkit_walkable,
        navkit_water_tops,
    };

    // round NK5: the whole build (the stage, merge_detailed, detail_pass's glue, the meshes' assembly retired);
    // NK5-rest: the settings' defaults in Rust (navbuild.py retired), a whole stage's answer for the tests
    #[pymodule_export]
    use super::navstage::{
        NavStageGraphs, navkit_build, navkit_settings, navkit_stage_answer, navkit_stage_grid, navkit_write_stage,
    };

    #[pymodule_export]
    use super::navtrace::{navkit_gabriel, navkit_navsample_parse, navkit_roof_drop};

    // round NKS-deep C: NavKit's offline sampler (navsample_offline's sample_grid, navkit.py sample --offline)
    #[pymodule_export]
    use super::navsampler::{navkit_offline_sample, navkit_offline_sample_level};

    #[pymodule_export]
    use super::navtools::{
        DomainGraph, OrderAreas, navkit_df, navkit_diff, navkit_domain_graph, navkit_level_scan,
        navkit_obstacle_distance, navkit_order_areas, navkit_parity_row, navkit_terrain_blocks,
    };

    /// The crate version, to tell builds apart.
    #[pymodule_export]
    const VERSION: &str = env!("CARGO_PKG_VERSION");

    use pyo3::prelude::*;

    /// `__version__` (the crates' version) and `__source_hash__`: the fingerprint of the Rust sources the module was
    /// built from (`bfbc2core.native.fingerprint`, passed by `rust/build_native.py` as `BC2_SOURCE_HASH`; empty for
    /// a build without it), which `bfbc2core.native` compares with the checkout's before using the module.
    #[pymodule_init]
    fn init(m: &Bound<'_, PyModule>) -> PyResult<()> {
        // the one worker pool (BFBC2_WORKERS), made before any batch function runs
        bc2_gamefs::workers::init();
        m.add("__version__", env!("CARGO_PKG_VERSION"))?;
        m.add("__source_hash__", option_env!("BC2_SOURCE_HASH").unwrap_or(""))
    }
}
