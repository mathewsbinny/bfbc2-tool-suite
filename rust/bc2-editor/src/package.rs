//! The levels that live only in the game copy's `game\Package` (round G3): DICE's Vietnam levels (`nam_*`), Project
//! OPFOR BFBC2's Pacific War (WW2) levels converted from Battlefield 1943, and DICE's other Package-only levels (the
//! Bad Company 1 maps, the extra mode layouts such as `mp_005gr`). NavKit's prepare lists only `game\Dist` levels,
//! so these are prepared here, in Rust, without unpacking whole bundles.
//!
//! **Which bundles a level loads** is the game's own registry, `game\Dist\win32\package.mft`: for each level's
//! `level-00.fbrb` and `terrain-00.fbrb`, the bundles in the order the game looks a name up in them
//! (`package:levels/nam_mp_002cq`, then `package:levels/nam_common`, then `game:levels/mp_common`). The first bundle
//! that lists a name decides it: its data, or - for a `*deleted*` marker - nothing (a Vietnam level's markers hide
//! `nam_common`'s other terrains; `nam_common`'s hide `mp_common`'s partitions, as `wake_install.masked_names` says).
//! A level is listed when the registry names it and every bundle of its level stack is in the game copy: Pacific War
//! (an optional subproject) and Vietnam (opt-in owned content) simply are not listed when they are not installed.
//!
//! **Preparing** ([`prepare`]) reads, in memory, only what [`bc2_scene::scene::load`] opens: the level partition and
//! its static groups, then the partitions of the placed blueprints and their collision packfiles (`*_Havok.res`),
//! the second-level blueprints, the packfiles the blueprints' `Mesh` aliases name, and the terrain's height field and
//! water. Each bundle's payload is streamed once per round, the entries kept and the rest passed over; nothing else
//! is decompressed to disk. The files are written under `work\editor\levels\<level>\` ([`cache_dir`]), one folder per
//! bundle of the stack (`00_nam_mp_002cq`, `01_nam_common`, `02_mp_common`) so the scene's own first-wins lookups see
//! them in the game's order, with each placed blueprint's readable XML beside its partition (the collision index
//! counts a partition by its XML, as NavKit's unpack has it), and `editor-level.json` ([`MANIFEST`]): the bundles' sizes
//! and times it was made from and every file written. A copy whose bundles changed, or with a file missing, is
//! prepared again ([`ready`]).
//!
//! **Not `work\levels`:** several suite tests and tools enumerate every folder of `work\levels` against recorded
//! corpora (the cull tree's, the geometry's, the shader tests' goldens), so the editor's copies stay out of it. The
//! folder is a cache in the suite's sense (`bfbc2core.caches`, the project cache `editor`): everything in it is made
//! again from the game copy on its next use, `python -m bfbc2core.caches --list` shows it and `--prune` / `--clear`
//! trim it; the editor itself keeps it under [`CAP_ENV`] (default [`DEFAULT_CAP_MB`] MiB), dropping the least
//! recently opened levels first ([`prune`]).
//!
//! Round BFO-DATA1: the reading and writing moved to [`bc2_scene::levelprep`] (so `bfbc2 prepare_level` prepares these
//! levels too, without the editor); this module keeps the editor's API: the content profile, its errors, and opening a
//! prepared copy ([`load_options`]). The copies of battlefield-opfor and of a game install are kept in the data root
//! ([`bc2_gamefs::game::work_dir`]), never in battlefield-opfor or the game install.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use bc2_scene::levelprep::{self, PrepError};
use bc2_scene::scene::LoadOptions;

use crate::error::EditorError;
use crate::factions::Profile;
use crate::levels::{self, Found};

pub use bc2_scene::levelprep::{
    Bundle, CAP_ENV, DEFAULT_CAP_MB, Event, FORMAT, FileRecord, MANIFEST, Prepared, Registry, Stamp, Stats,
    bundle_path, cache_dir, cache_root, cap_bytes, prune,
};

/// A level that lives only in `game\Package` (or a battlefield-opfor module), installed, with its content profile.
pub type PackageLevel = levelprep::PackageLevel<Profile>;

impl From<PrepError> for EditorError {
    fn from(e: PrepError) -> Self {
        match e {
            PrepError::Level(t) => Self::Level(t),
            PrepError::Io(t) => Self::Io(t),
        }
    }
}

fn lower_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().to_lowercase())
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).map_or_else(|_| Vec::new(), |r| r.flatten().map(|e| e.path()).collect())
}

/// The profile of a level stack.
#[must_use]
pub fn profile_of_stack(lv: &str, stack: &[Bundle]) -> Profile {
    let has = |common: &str| stack.iter().any(|b| b.label().starts_with(&format!("{common}/")));
    if has("ww2_common") {
        Profile::Ww2
    } else if has("nam_common") {
        Profile::Vietnam
    } else {
        Profile::of(lv)
    }
}

fn with_profile(l: levelprep::PackageLevel) -> PackageLevel {
    PackageLevel {
        profile: profile_of_stack(&l.lv, &l.level),
        lv: l.lv,
        level: l.level,
        terrain: l.terrain,
    }
}

/// The installed Package-only levels of the root at `opfor`, sorted by name, with their profiles
/// ([`levelprep::package_levels`]).
#[must_use]
pub fn package_levels(opfor: &Path) -> Vec<PackageLevel> {
    levelprep::package_levels(opfor).into_iter().map(with_profile).collect()
}

/// The installed Package-only level `lv`, if it is one ([`levelprep::find`]).
#[must_use]
pub fn find(opfor: &Path, lv: &str) -> Option<PackageLevel> {
    levelprep::find(opfor, lv).map(with_profile)
}

/// [`levelprep::recorded`].
///
/// # Errors
///
/// Why it is not ready, in words.
pub fn recorded(opfor: &Path, level: &PackageLevel) -> Result<Prepared, EditorError> {
    Ok(levelprep::recorded(opfor, level)?)
}

/// [`levelprep::ready`].
///
/// # Errors
///
/// Why it has to be prepared (again), in words.
pub fn ready(opfor: &Path, level: &PackageLevel) -> Result<Prepared, EditorError> {
    Ok(levelprep::ready(opfor, level)?)
}

/// [`levelprep::prepare`] with the level's profile.
///
/// # Errors
///
/// Why it stopped, in plain words: a bundle that cannot be read, a disk that cannot be written, cancelled.
pub fn prepare(
    opfor: &Path,
    level: &PackageLevel,
    report: &mut dyn FnMut(Event),
    cancel: &AtomicBool,
) -> Result<Prepared, EditorError> {
    Ok(levelprep::prepare(opfor, level, level.profile.word(), report, cancel)?)
}

// ------------------------------------------------------------------------------------------------ opening

/// The scene options for a prepared Package level (as [`levels::load_options`] builds them for NavKit's levels): the
/// copy's level partition, its static groups, its bundles' folders as the bases in the game's order, the terrain and
/// the water. Marks the copy used now (the least recently used copies are pruned first).
///
/// # Errors
///
/// It is not prepared, or its copy is not current.
pub fn load_options(opfor: &Path, level: &PackageLevel) -> Result<Found, EditorError> {
    let p = ready(opfor, level).map_err(|why| {
        EditorError::Level(format!(
            "{} cannot be opened yet ({why}): open it from the start screen, which prepares it first",
            level.lv
        ))
    })?;
    let dir = cache_dir(opfor, &level.lv);
    if let Ok(f) = File::options().write(true).open(dir.join(MANIFEST)) {
        let _ = f.set_modified(SystemTime::now());
    }
    let bases: Vec<PathBuf> = p.layers.iter().map(|l| dir.join(l)).collect();
    // the static groups: each group file once, in the bundles' order (a level's own come first)
    let mut groups: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for b in &bases {
        for sub in ["levels", "Levels"] {
            let folder = entries(&b.join(sub))
                .into_iter()
                .find(|d| lower_name(d) == level.lv && d.is_dir());
            let Some(folder) = folder else { continue };
            for g in entries(&folder) {
                let n = lower_name(&g);
                if n.ends_with("_havokasset.dbx") && seen.insert(n) {
                    groups.push(g);
                }
            }
            break;
        }
    }
    let options = LoadOptions {
        groups,
        geometry: true,
        heightfield: p.heightfield.as_ref().map(|h| dir.join(h)),
        terrain_stride: 2,
        water: p
            .water
            .as_ref()
            .map(|(m, v)| (dir.join(m), v.as_ref().map(|v| dir.join(v)))),
        alias_cache: levels::alias_cache(),
        ..LoadOptions::new(p.name.clone(), dir.join(&p.partition), bases)
    };
    Ok(Found {
        options,
        notes: p.notes,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn registry_and_paths() {
        let r = Registry::parse(
            "BundleSource game:levels/nam_x/level-00.fbrb\r\nBundleTarget package:levels/nam_x/level-00.fbrb\r\n\
             BundleTarget package:levels/nam_common/level-00.fbrb\r\nBundleTarget game:levels/mp_common/level-00.fbrb\r\n\
             \r\nBundleSource game:levels/nam_x/terrain-00.fbrb\r\nBundleTarget package:levels/nam_common/terrain-00.fbrb\r\n",
        );
        assert_eq!(r.stack("NAM_X", "level").unwrap().len(), 3);
        assert_eq!(r.stack("nam_x", "terrain").unwrap().len(), 1);
        assert!(r.stack("nam_y", "level").is_none());
        let g = Path::new(r"C:\g");
        assert_eq!(
            bundle_path(g, "game:levels/mp_common/level-00.fbrb").unwrap(),
            Path::new(r"C:\g\Dist\win32\levels\mp_common\level-00.fbrb")
        );
        assert_eq!(
            bundle_path(g, "package:levels/nam_common/level-00.fbrb").unwrap(),
            Path::new(r"C:\g\Package\levels\nam_common\level-00.fbrb")
        );
        assert!(bundle_path(g, "other:x").is_none());
        let b = Bundle {
            reference: "package:levels/nam_common/level-00.fbrb".into(),
            path: PathBuf::new(),
        };
        assert_eq!(b.label(), "nam_common/level-00.fbrb");
        assert_eq!(b.folder(1), "01_nam_common");
        assert_eq!(profile_of_stack("anything", std::slice::from_ref(&b)), Profile::Vietnam);
    }
}
