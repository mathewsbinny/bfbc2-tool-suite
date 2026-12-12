//! The converter pipeline's hot spots in pure Rust (`docs/dev/explanation/editor-architecture.md` 3.8: the
//! pipeline stays in Python; what a profile shows the time goes to is ported here, one at a time, measured in
//! `rust/BENCHMARKS.md`).
//!
//! Each module is a port of a Python reference that stays the fallback; a port replaces it only when it gives the
//! same bytes on every real input the pipeline converts. This crate has no Python types: the bindings live in
//! `bc2-py`.
//!
//! - [`texture`]: Xbox 360 textures to the PC's (`bfbc2-console-convert/texture.py`'s `convert`): the Xenos
//!   untiling, the byte swap and the three decoded console formats.
//! - [`audio`]: EA-XAS v1 audio (`bfbc2-console-convert/audio.py`'s `xas_encode_frames` / `xas_decode_frames`):
//!   the PC's in-memory sound codec, encoded group by group on all cores.
//! - [`mesh`]: Xbox 360 mesh vertices to the PC's (`bfbc2-console-convert/mesh.py`'s `convert`, its vertex loop):
//!   element by element, the packed normals and colours decoded to halves (round E3g).
//! - [`havok`]: Xbox 360 Havok 5.5.0 packfiles to the PC's (`bfbc2-console-convert/havok.py`'s
//!   `Packfile.convert`): the field walk over the game's class layouts (round E3g).
//! - [`granny`]: Xbox 360 Granny resources to the PC's (`bfbc2-anim-tools/granny.py`'s `to_pc`), DICE's bone
//!   table renumbered onto another skeleton; many on all cores.
//! - [`dbxport`]: BF1943's DBX partitions in BFBC2's schema (`bfbc2-bf1943-import/dbxport.py`'s `port`): the
//!   template choice, alignment, reference rules and value passes over trees kept here (round E4d).
//! - [`texcheck`] (round F0): a PC texture's levels and a level decoded to pixels (`texture.py`'s `levels` /
//!   `decode`); [`hkclasses`] (round F0): the Havok class layouts of BFBC2Game.exe (`havok.py`'s `classes`).
//! - round F2b, `bfbc2-bf1943-import`'s remaining Python: [`mopp`] (`mopp.py`'s MOPP queries and ray casts),
//!   [`havokport`] (`havokport.py`: the 4.6.1 restructure, the material table, the shape subparts, the physics
//!   materials), [`emitteratlas`] (`emitteratlas.py`'s build, proof and tree comparison), [`dbxcatalogue`]
//!   (`dbxcatalogue.build`'s pass), [`meshport`] (`Porter.pc_layout`'s search) and [`pyfmt`] (the Python number
//!   rules they reproduce).
//! - Round F2a: [`terrain`] (`terrain.py`'s console terrain, water and visual terrain / water; `soot.py`),
//!   [`meshconv`] (`mesh.py`'s `console_layouts`, `decode`, `relayout`), `havok::convert_wrapper`,
//!   `texcheck::check` (`texture.check`'s statistics), [`texwrite`] (`bfbc2-model-tools/texwrite.py`'s encoders),
//!   [`skinmesh`] (`skinmesh.py`'s vertex work) and [`granny_edit`] (`granny.py`'s writing side).
//! - Round `OR3b`: [`shaderlevels`] (`shaderdb.py`'s level cover index and its cache, `level_scan`): the game copy's
//!   level shader databases read as a whole.
//! - Round `OR10`: [`shadercmd`] (`shaderdb.py`'s `needs` and `merge`, moved from `bfbc2.exe shaderdb`): Project
//!   OPFOR's console port stage 7 merges in process.
//! - Round `OR3c`: [`shadertranslate`] (Project OPFOR's BF1943 shader translation driver: `translate_db`'s plan,
//!   the entries made for missing and foreign materials, the soldier glue).
//! - Round `OR4`: [`physmat`] (Project OPFOR's `physmat.py`: part and face materials) and [`pictures`] (its picture
//!   tools' NumPy and Pillow work: the loadout renderer, Pillow's resize, the loading pictures, the icons), and
//!   `meshview::page` (the preview page).
//! - Round `OR8`: [`effectport`] (`bfbc2-bf1943-import/effectport.py`: BF1943's effects, their emitters and
//!   textures, the emitter index) and [`soundport`] (Project OPFOR's `wake_level.port_sounds`: BF1943's sound
//!   partitions with their waves), their Python retired.
//! - Round GR3: [`meshview`] (`bfbc2-mesh-viewer/meshview.py`'s index and its cache, `load_mesh`, `stack_models` and
//!   `render`, pixel for pixel), for the map editor's asset preview.
//! - Round PR1b-2-rest2: [`decimate`] (`bfbc2-model-tools/decimate.py`'s edge collapses) and [`shapes`]
//!   (`shapes.py`'s products, tangents and windings), `OpenBLAS`' products written out as the reference machine's
//!   kernels compute them.
//! - Round `OR14`: [`eigh3`] (`numpy.linalg.eigh` of a 3 x 3 matrix: LAPACK `dsyevd` through `OpenBLAS`' kernels,
//!   step for step), the principal axes [`texwrite`] encodes with.
//! - Round AV-CORE: [`assetview`] (the asset viewer's core: asset kinds, panels P1 / P2 / P13 and their checks,
//!   for the map editor's asset browser and `bfbc2 assetview`).
#![deny(unsafe_code)]
//!
//! Round TEST-PRUNE2 (the user's ruling, 2026-12-11: one copy): the modules xenolith carries are its crates'
//! (`x360_frostbite`, `x360_frostbite_shaders`, `x360_havok`, `x360_granny`), re-exported under their suite names;
//! their tests are xenolith's. The suite's own: [`assetview`], [`dbxparity`], [`havok`]'s glue, [`meshview`]'s page,
//! [`pictures`]' loading pictures, [`shadercmd`], [`shaderlevels`], [`texqa`] and [`texture`].

pub mod assetview;
pub use x360_frostbite::audio;
pub use x360_frostbite::dbxcatalogue;
pub mod dbxparity;
pub use x360_frostbite::dbxport;
pub use x360_frostbite::decimate;
pub use x360_frostbite::effectport;
pub use x360_frostbite::eigh3;
pub use x360_frostbite::emitteratlas;
pub use x360_granny::convert as granny;
pub use x360_granny::edit as granny_edit;
pub mod havok;
pub use x360_frostbite::hkclasses;
pub use x360_frostbite::mesh;
pub use x360_frostbite::meshconv;
pub use x360_frostbite_shaders::meshport;
pub use x360_havok::port as havokport;
pub mod meshview;
pub use x360_frostbite::physmat;
pub use x360_havok::mopp;
pub mod pictures;
pub use x360_frostbite::pyfmt;
pub mod shadercmd;
pub mod shaderlevels;
pub use x360_frostbite::shapes;
pub use x360_frostbite::skinmesh;
pub use x360_frostbite::soundport;
pub use x360_frostbite::terrain;
pub use x360_frostbite::texcheck;
pub use x360_frostbite_shaders::plan as shadertranslate;
pub mod texqa;
pub mod texture;
pub use x360_frostbite::texwrite;
pub use x360_frostbite::wavport;
