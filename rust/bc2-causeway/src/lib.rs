//! `bc2-causeway`: the Battlefield: Bad Company 2 level adapter for causeway (round CW4; causeway docs/02-integration.md
//! 2.5 and 2.7). It reads a level NavKit's prepare unpacked ([`level`]) and writes causeway's source scene
//! (`.cwscene`, [`scene`]); `bake` hands the scene to `causeway-build` (round CW1's tile cache today, the navmesh
//! once causeway's CW2 stages exist).
//!
//! The crate is its own cargo workspace, outside the suite's (`rust/Cargo.toml` excludes it): causeway is a local
//! repository the suite's CI cannot fetch, so nothing in the suite's workspace depends on it. `bc2tools causeway ...`
//! runs this crate's binary (`rust/bc2-cli/src/causeway_cli.rs`). The BFBC2 reading ([`level`]) uses no causeway
//! type, so it can move into the suite's workspace on its own.
#![deny(unsafe_code)]

pub mod cli;
pub mod ground;
pub mod level;
pub mod measure;
pub mod scene;
pub mod ugmask;
