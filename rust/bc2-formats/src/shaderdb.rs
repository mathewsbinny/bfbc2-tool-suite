//! Per-level compiled shader databases: `Levels/<LV>/Shaders/Dx9_Single.res`, `Dx10_Single.res`, `Dx11_Single.res`
//! (FbrbTool types `Dx9ShaderDatabase` ...) and the Xbox 360 `Single.res` of BFBC2's Xbox levels and Battlefield
//! 1943; a port of the reader and writer of `bfbc2-shader-tools/shaderdb.py` (`ShaderDb._parse`, `ShaderDb.to_bytes`;
//! the format: `bfbc2-shader-tools/FORMAT.md`).
//!
//! The file is a list of sections, each a `u32` count and its records: parameter blocks, binding tables, register
//! tables, vertex shaders, pixel shaders, programs, program keys, vertex layouts, entry / fragment / mesh-part
//! names, entry groups. PC files are little-endian; Xbox 360 files big-endian (recognised by [`is_big_endian`]).
//! Records are kept as slices of the file, in its byte order, so writing a parsed file gives its bytes back.
//!
//! | Python (`shaderdb.py`) | here |
//! |---|---|
//! | `ShaderDb.is_big_endian(data)` | [`is_big_endian`] |
//! | `ShaderDb._parse(data, dx, where, big_endian)` | [`parse`] (the message without `where: `) |
//! | `ShaderDb.to_bytes()` | [`write`] |
//!
//! ```
//! use bc2_formats::shaderdb::{self, Named, ShaderDb};
//!
//! let mut db = ShaderDb { version: 120, ..ShaderDb::default() };
//! db.entries.push(Named { name: b"Meshes/Box/Shaders/Box".as_slice().into(), guid: &[7; 16] });
//! db.groups.push((&[7; 16], vec![]));
//! let bytes = shaderdb::write(&db);
//! let again = shaderdb::parse(&bytes, 9, false)?;
//! assert_eq!(again.entries, db.entries);
//! assert_eq!(shaderdb::write(&again), bytes);
//! # Ok::<(), shaderdb::ShaderDbError>(())
//! ```
//!
//! Round TEST-PRUNE2 (one copy): the reader, the writer and the [`open`] / [`query`] parts are xenolith's
//! (`x360_frostbite_shaders::shaderdb`, re-exported, their tests xenolith's). The suite's [`merge`] (ahead of
//! xenolith's by SHDB-MRG-1 / SHDB-MRG-2, round CV1), [`levels`] and [`terrain`] stay here until xenolith carries them.

pub use x360_frostbite_shaders::shaderdb::*;

pub mod levels;
pub mod merge;
pub mod terrain;
