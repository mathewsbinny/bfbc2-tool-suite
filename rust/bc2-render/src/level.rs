//! A level of any root, ready to draw (round RX-TOOLS-1, AUD-BC1's C-TOOLS and AUD-BF43's CL8): its placed things read
//! with `bc2-scene` as the editor reads them, and its [`World`] - for battlefield-opfor's `engine\` and `modules\`
//! levels and a game install's as for a legacy Project OPFOR work folder, with nothing unpacked by hand.
//!
//! - **Placements** ([`placed`]): the level partition and its static groups, read from the level's prepared folders
//!   (`work\levels\<lv>`: NavKit's unpack) or the editor's prepared copy (`work\editor\levels\<lv>`, one folder per
//!   bundle of its stack). A level with neither gets the editor's copy first ([`ensure_prepared`]:
//!   [`bc2_scene::levelprep::prepare`] over the bundles the root's registry stacks - `cache\package.mft` and
//!   `modules\` on battlefield-opfor - in seconds, only what the scene opens; also when its bundles changed since).
//! - **The world** ([`load`]): [`World::load`] from the prepared folders, else [`World::load_package`] from the
//!   bundles in place.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use bc2_scene::levelprep;
use bc2_scene::scene::{self, LoadOptions, Source};

use crate::error::RenderError;
use crate::world::{Placed, World};

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> =
        fs::read_dir(dir).map_or_else(|_| Vec::new(), |r| r.flatten().map(|e| e.path()).collect());
    v.sort();
    v
}

fn lower_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().to_lowercase())
}

/// Whether the level has NavKit's prepared folders (`work\levels\<lv>\dist`): drawn from them, else from its bundles.
#[must_use]
pub fn is_prepared(opfor: &Path, lv: &str) -> bool {
    bc2_gamefs::game::work_dir(opfor)
        .join("levels")
        .join(lv.to_lowercase())
        .join("dist")
        .is_dir()
}

/// Makes the editor's prepared copy of a level that has no prepared folders, when it has none or its bundles changed
/// since it was made; a level the root's registry does not name is left as it is.
///
/// # Errors
/// Preparing failed (a bundle that does not read, a disk that cannot be written).
pub fn ensure_prepared(opfor: &Path, lv: &str) -> Result<(), RenderError> {
    let lv = lv.to_lowercase();
    if bc2_gamefs::game::work_dir(opfor).join("levels").join(&lv).is_dir() {
        return Ok(());
    }
    let Some(level) = levelprep::find_registered(opfor, &lv) else {
        return Ok(());
    };
    if levelprep::ready(opfor, &level).is_ok() {
        return Ok(());
    }
    levelprep::prepare(opfor, &level, "level", &mut |_| {}, &AtomicBool::new(false))
        .map(|_| ())
        .map_err(|e| RenderError::Data(format!("{lv}: preparing its copy: {e}")))
}

/// A level's partition name (`MP_005`), its placed things and its weather folder, read as the editor reads them
/// (`bc2-editor`'s `levels::load_options`: the level partition, Package before Dist; each group file once, Package
/// first); a level without a prepared copy is prepared first ([`ensure_prepared`]).
///
/// # Errors
/// The level cannot be prepared, or its partition is not found or does not load.
pub fn placed(opfor: &Path, lv: &str) -> Result<(String, Vec<Placed>, Option<String>), RenderError> {
    let lv = lv.to_lowercase();
    ensure_prepared(opfor, &lv)?;
    let work = bc2_gamefs::game::work_dir(opfor);
    let base = work.join("levels").join(&lv);
    let mut bases = vec![base.join("pkg"), base.join("dist")];
    // a Package level: the editor's prepared copy (`work\editor\levels\<lv>`, one folder per bundle of its stack)
    let package = work.join("editor").join("levels").join(&lv);
    if !base.is_dir() && package.is_dir() {
        bases = entries(&package)
            .into_iter()
            .filter(|d| d.is_dir() && lower_name(d) != "terrain")
            .collect();
    }
    let own = if base.is_dir() { 2 } else { bases.len() };
    bases.extend(
        entries(&work.join("navkit").join("common"))
            .into_iter()
            .filter(|d| d.is_dir()),
    );
    let partition = bases
        .iter()
        .take(own)
        .flat_map(|b| entries(&b.join("levels")))
        .find(|p| {
            p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dbx"))
                && p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase() == lv)
        })
        .ok_or_else(|| RenderError::Data(format!("{lv}: level partition not found")))?;
    let name = partition
        .file_stem()
        .map_or_else(|| lv.to_uppercase(), |s| s.to_string_lossy().into_owned());
    let mut groups: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for b in bases.iter().take(own) {
        for g in entries(&b.join("levels").join(&lv)) {
            let n = lower_name(&g);
            if n.ends_with("_havokasset.dbx") && !seen.contains(&n) {
                seen.push(n);
                groups.push(g);
            }
        }
    }
    let mut options = LoadOptions::new(name.clone(), partition, bases);
    options.groups = groups;
    options.geometry = true;
    // the editor's mesh-alias cache (`bc2-editor`'s `levels::alias_cache`), when it is there
    options.alias_cache = std::env::var_os("LOCALAPPDATA")
        .map(|b| {
            PathBuf::from(b)
                .join("bfbc2-tool-suite")
                .join("cache")
                .join("collision")
        })
        .filter(|p| p.is_dir());
    let s = scene::load(&options).map_err(|e| RenderError::Data(format!("{lv}: {e}")))?;
    let weather = s
        .entities
        .iter()
        .filter_map(|e| e.blueprint.as_deref())
        .find_map(|b| b.find("/weathersystementity").and_then(|i| b.get(..i)))
        .map(str::to_owned);
    let placed = s
        .entities
        .iter()
        .filter_map(|e| {
            Some(Placed {
                guid: e.guid.clone(),
                blueprint: e.blueprint.clone()?,
                rows: e.matrix?,
                group: match e.source {
                    Source::GroupMember { item, .. } => Some((e.group.clone()?, item)),
                    Source::Instance { .. } => None,
                },
            })
        })
        .collect();
    Ok((name, placed, weather))
}

/// A level placed ([`placed`]) and loaded: from its prepared folders ([`World::load`]), else from its bundles in
/// place as the root's registry stacks them ([`World::load_package`]).
///
/// # Errors
/// The level is not in the root, or its placements, database or weather do not read.
pub fn load(opfor: &Path, lv: &str) -> Result<World, RenderError> {
    let lv = lv.to_lowercase();
    let (name, placed, weather) = placed(opfor, &lv)?;
    if is_prepared(opfor, &lv) {
        World::load(opfor, &lv, &name, &placed, weather.as_deref())
    } else {
        World::load_package(opfor, &lv, &name, &placed, weather.as_deref())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A root with no registry and no prepared level: nothing is prepared, and the missing partition is the error.
    #[test]
    fn a_level_nothing_names_is_not_prepared_and_not_found() {
        let root = std::env::temp_dir().join(format!("bc2render_level_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("game")).unwrap();
        assert!(ensure_prepared(&root, "nowhere").is_ok());
        assert!(!root.join("work").join("editor").exists(), "nothing written");
        let e = placed(&root, "NoWhere").unwrap_err();
        assert_eq!(e.to_string(), "nowhere: level partition not found");
        assert!(!is_prepared(&root, "nowhere"));
        let _ = fs::remove_dir_all(&root);
    }
}
