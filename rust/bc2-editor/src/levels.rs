//! Finding Project OPFOR BFBC2's game copy, its levels, and a level's files, as the suite's Python finds them
//! (`core/bfbc2core/paths.find_opfor`, NavKit's `Project.level_dirs`, `level.load`), without writing anything.
//!
//! Reading here writes nothing: a level NavKit has not prepared yet (`work\levels\<lv>\dist`), or whose terrain
//! unpack is missing or older than its bundle, is prepared first when it is opened (`prepare`: NavKit's prepare and
//! the terrain unpack, in the suite's Python); a terrain unpack that is still not current is not used (the level
//! opens without its terrain and says so). The one thing written while loading is the collision index's mesh-alias
//! cache, outside the game data, as `level.load` writes it (`%LOCALAPPDATA%\bfbc2-tool-suite\cache\collision`,
//! `BFBC2_COLLISION_CACHE`; `0` turns it off).

use std::fs;
use std::path::{Path, PathBuf};

use bc2_scene::scene::{self, LoadOptions};
use bc2_scene::walk;

use crate::error::EditorError;
use crate::factions::{self, Profile};
use crate::package;

pub use bc2_gamefs::game::{BFO_DIR, BFO_ENV, OPFOR_DIR, OPFOR_ENV, walk_up};

/// The suite's root folder as this crate was built in it (`rust\bc2-editor\..\..`).
#[must_use]
pub fn suite_root() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.parent().and_then(Path::parent).unwrap_or(here).to_path_buf()
}

/// The folders the editor starts looking from: the suite, then its own folder ([`bc2_gamefs::game::Beside::Above`]).
fn starts() -> Vec<PathBuf> {
    let mut s = vec![suite_root()];
    s.extend(
        std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf)),
    );
    s
}

/// The folders tried for the root the editor reads, in order: `given`, `BFO_ROOT`, `OPFOR_ROOT`, then
/// `battlefield-opfor` in the suite and every folder above it, then in the editor's own folder and those above it
/// ([`bc2_gamefs::game::opfor_candidates`]; round BFO-DATA1: the legacy `project-opfor-bfbc2` only when given or
/// named by `OPFOR_ROOT`).
#[must_use]
pub fn opfor_candidates(given: Option<&Path>) -> Vec<PathBuf> {
    let given = given.map(|g| g.to_string_lossy().into_owned());
    let starts = starts();
    let starts: Vec<&Path> = starts.iter().map(PathBuf::as_path).collect();
    bc2_gamefs::game::opfor_candidates(given.as_deref(), true, bc2_gamefs::game::Beside::Above(&starts))
}

/// The root the editor reads: battlefield-opfor, a game install, or (given / `OPFOR_ROOT`) a legacy folder with a
/// `game` folder ([`bc2_gamefs::game::find_opfor`]).
///
/// # Errors
///
/// None has one: the message names every folder tried, as `paths.GameCopyNotFound`'s does.
pub fn find_opfor(given: Option<&Path>) -> Result<PathBuf, EditorError> {
    let given = given.map(|g| g.to_string_lossy().into_owned());
    let starts = starts();
    let starts: Vec<&Path> = starts.iter().map(PathBuf::as_path).collect();
    bc2_gamefs::game::find_opfor(given.as_deref(), true, bc2_gamefs::game::Beside::Above(&starts))
        .map_err(|e| EditorError::Level(e.to_string()))
}

/// A level of the game copy, as the start screen lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelInfo {
    /// The level's name, lower case (`mp_005`).
    pub lv: String,
    /// It can be opened as it is: NavKit has prepared it (`work\levels\<lv>\dist`), or for a Package level, the
    /// editor's copy is current (`work\editor\levels\<lv>`, [`crate::package`]).
    pub prepared: bool,
    /// Its terrain unpack is there and current (a Package level's copy holds its terrain).
    pub terrain_current: bool,
    /// It lives only in `game\Package` (Vietnam, Pacific War ...): prepared by the editor, not NavKit (round G3).
    pub package: bool,
    /// Its content profile (factions, a project's profile).
    pub profile: Profile,
    /// The set of maps the start screen groups it in (and its badge).
    pub set: ContentSet,
}

/// The sets of maps the start screen groups the levels in, each with a heading and a toggle (round G3, the user's
/// ruling: all 45 Package levels kept, grouped).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum ContentSet {
    /// Bad Company 2's own levels: `game\Dist`'s and the extra mode layouts of `game\Package` (`MP_005GR` ...).
    Bfbc2,
    /// The Bad Company 1 maps of `game\Package` (`bc1_*`).
    Bfbc1,
    /// Vietnam: the levels that load `nam_common`.
    Vietnam,
    /// The Pacific War: the levels that load `ww2_common`.
    Ww2,
}

/// Whether `lv` is a native BFBC1 Xbox 360 disc level name (or `bc1_*` alias).
#[must_use]
pub fn is_bfbc1_level_name(lv: &str) -> bool {
    let low = lv.to_ascii_lowercase();
    low.starts_with("bc1_")
        || low.starts_with("mp_beachhead_")
        || low.starts_with("mp_harbour_")
        || low.starts_with("mp_ignition_")
        || low.starts_with("mp_monastery_")
        || matches!(
            low.as_str(),
            "sp_01_greenacres"
                | "sp_02_traitor_of_zabograd"
                | "sp_03_crossroads"
                | "sp_05_par_for_the_course"
                | "sp_06_hot_zone"
                | "sp_07_pow"
                | "sp_08_ghost_town"
        )
}

impl ContentSet {
    /// Every set, in the start screen's order.
    pub const ALL: [Self; 4] = [Self::Bfbc2, Self::Bfbc1, Self::Vietnam, Self::Ww2];

    /// The set of a level from its data: the bundles it loads (`nam_common`: Vietnam, `ww2_common`: WW2, through its
    /// profile) and, for the Bad Company 1 maps, `bc1_*` or native BFBC1 disc level names; everything else is BFBC2.
    #[must_use]
    pub fn of(lv: &str, profile: Profile, package: bool) -> Self {
        match profile {
            Profile::Vietnam => Self::Vietnam,
            Profile::Ww2 => Self::Ww2,
            Profile::Bfbc2 if package && is_bfbc1_level_name(lv) => Self::Bfbc1,
            Profile::Bfbc2 => Self::Bfbc2,
        }
    }

    /// Its heading and toggle text.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Bfbc2 => "BFBC2",
            Self::Bfbc1 => "BFBC1",
            Self::Vietnam => "Vietnam",
            Self::Ww2 => "WW2 / Pacific War",
        }
    }

    /// Its badge.
    #[must_use]
    pub fn badge(self) -> &'static str {
        match self {
            Self::Bfbc2 => "BFBC2",
            Self::Bfbc1 => "BFBC1",
            Self::Vietnam => "VIETNAM",
            Self::Ww2 => "WW2 - PACIFIC WAR",
        }
    }
}

/// The entries of `dir` in the order the file system lists them (Python's `os.listdir` / `glob` order).
fn entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).map_or_else(|_| Vec::new(), |r| r.flatten().map(|e| e.path()).collect())
}

fn lower_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().to_lowercase())
}

/// The levels of the game copy: those of `game\Dist\win32\levels` as NavKit lists them (`navkit.Project.level_dirs`:
/// every folder with a `level-00.fbrb`, except the `_common` folders and OPFOR's `opfor_*` data-fill bundles), and the
/// installed levels that live only in `game\Package` ([`package::package_levels`]: Vietnam, Pacific War and DICE's
/// other Package-only levels; one not installed is not listed); sorted by name. Each Package level's profile, as its
/// bundles say, is remembered for [`Profile::of`].
#[must_use]
pub fn list_levels(opfor: &Path) -> Vec<LevelInfo> {
    let base = bc2_gamefs::game::game_dir(opfor)
        .join("Dist")
        .join("win32")
        .join("levels");
    let mut out: Vec<LevelInfo> = entries(&base)
        .into_iter()
        .filter(|d| d.join("level-00.fbrb").is_file())
        .map(|d| lower_name(&d))
        .filter(|lv| !lv.ends_with("_common") && !lv.starts_with("opfor_"))
        .map(|lv| LevelInfo {
            prepared: bc2_gamefs::game::work_dir(opfor)
                .join("levels")
                .join(&lv)
                .join("dist")
                .is_dir(),
            terrain_current: terrain_unpack(opfor, &lv).is_ok(),
            package: false,
            profile: Profile::of(&lv),
            set: ContentSet::of(&lv, Profile::of(&lv), false),
            lv,
        })
        .collect();
    for p in package::package_levels(opfor) {
        factions::remember(&p.lv, p.profile);
        let current = package::recorded(opfor, &p).is_ok();
        out.push(LevelInfo {
            prepared: current,
            terrain_current: current,
            package: true,
            profile: p.profile,
            set: ContentSet::of(&p.lv, p.profile, true),
            lv: p.lv,
        });
    }
    out.sort_by(|a, b| a.lv.cmp(&b.lv));
    out
}

/// The size and modification time of a file as `level._terrain_file`'s stamp writes them (`st_size st_mtime_ns`).
fn stamp_of(path: &Path) -> Option<String> {
    let m = fs::metadata(path).ok()?;
    let ns = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{} {ns}", m.len()))
}

/// The level's terrain bundle (`terrain-00.fbrb`): Dist first, then Package.
#[must_use]
pub fn terrain_bundle(opfor: &Path, lv: &str) -> Option<PathBuf> {
    let game = bc2_gamefs::game::game_dir(opfor);
    let mut tops = vec![
        game.join("Dist").join("win32").join("levels"),
        game.join("Package").join("levels"),
    ];
    for mdir in bc2_gamefs::game::bfo_module_dirs(opfor) {
        tops.push(mdir.join("levels"));
    }
    for top in tops {
        for d in entries(&top) {
            if lower_name(&d) == lv && d.join("terrain-00.fbrb").is_file() {
                return Some(d.join("terrain-00.fbrb"));
            }
        }
    }
    None
}

/// The level's terrain unpack folder (`work\levels\<lv>\terrain`) when it can be used as it is: there and stamped
/// from the current bundle (or there and no bundle to compare with, as `level._terrain_file` takes it).
///
/// # Errors
///
/// Why it cannot be used, in words.
pub fn terrain_unpack(opfor: &Path, lv: &str) -> Result<PathBuf, EditorError> {
    let dest = bc2_gamefs::game::work_dir(opfor)
        .join("levels")
        .join(lv)
        .join("terrain");
    if !dest.is_dir() {
        return Err(EditorError::Level("its terrain is not unpacked yet".into()));
    }
    let Some(bundle) = terrain_bundle(opfor, lv) else {
        return Ok(dest);
    };
    let have = fs::read_to_string(dest.join(".source.stamp")).unwrap_or_default();
    if stamp_of(&bundle).is_some_and(|want| want == have.trim()) {
        Ok(dest)
    } else {
        Err(EditorError::Level(
            "its terrain unpack is older than the terrain bundle".into(),
        ))
    }
}

/// The first file under `dir` (walk order) named `name`, any case (`terrain.find`).
fn find_named(dir: &Path, name: &str) -> Option<PathBuf> {
    let want = name.to_lowercase();
    walk::find(dir, &[want.as_str()])
        .into_iter()
        .flatten()
        .find(|f| f.rel.rsplit('/').next() == Some(want.as_str()))
        .map(|f| f.path)
}

/// The last file under `dir` (walk order) named `name`, any case (`water.find_files`).
fn find_named_last(dir: &Path, name: &str) -> Option<PathBuf> {
    let want = name.to_lowercase();
    walk::find(dir, &[want.as_str()])
        .into_iter()
        .flatten()
        .rfind(|f| f.rel.rsplit('/').next() == Some(want.as_str()))
        .map(|f| f.path)
}

/// The mesh-alias cache folder `level.load` uses (`collision.cache_folder`).
#[must_use]
pub fn alias_cache() -> Option<PathBuf> {
    match std::env::var_os("BFBC2_COLLISION_CACHE") {
        Some(v) if v == "0" => None,
        Some(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => {
            let base = std::env::var_os("LOCALAPPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))?;
            Some(base.join("bfbc2-tool-suite").join("cache").join("collision"))
        }
    }
}

/// What [`load_options`] found: the scene's options and what the level opens without.
#[derive(Debug, Clone)]
pub struct Found {
    /// The scene's options.
    pub options: LoadOptions,
    /// Notes in words (no terrain unpack ...).
    pub notes: Vec<String>,
}

/// The scene options `level.load(lv)` builds, with geometry (static groups, collision, terrain, water).
///
/// # Errors
///
/// The level is not prepared, or has no partition.
pub fn load_options(opfor: &Path, lv: &str) -> Result<Found, EditorError> {
    let lv = lv.to_lowercase();
    if let Some(p) = package::find(opfor, &lv) {
        // a level of game\Package only: the editor's own copy (work\editor\levels\<lv>), not NavKit's
        return package::load_options(opfor, &p);
    }
    let base = bc2_gamefs::game::work_dir(opfor).join("levels").join(&lv);
    if !base.join("dist").is_dir() {
        return Err(EditorError::Level(format!(
            "{lv} is not prepared yet: open it from the start screen, which prepares it first"
        )));
    }
    let mut bases = vec![base.join("pkg"), base.join("dist")];
    bases.extend(
        entries(&bc2_gamefs::game::work_dir(opfor).join("navkit").join("common"))
            .into_iter()
            .filter(|d| d.is_dir()),
    );
    // the level partition: a Package overlay wins over Dist
    let partition = bases
        .iter()
        .take(2)
        .flat_map(|b| entries(&b.join("levels")))
        .find(|p| {
            p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dbx"))
                && p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase() == lv)
        })
        .ok_or_else(|| EditorError::Level(format!("{lv}: level partition not found under {}", base.display())))?;
    let name = partition
        .file_stem()
        .map_or_else(|| lv.to_uppercase(), |s| s.to_string_lossy().into_owned());
    // static model groups: each group file once, the Package copy first
    let mut groups: Vec<PathBuf> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for b in bases.iter().take(2) {
        for g in entries(&b.join("levels").join(&lv)) {
            let n = lower_name(&g);
            if n.ends_with("_havokasset.dbx") && !seen.contains(&n) {
                seen.push(n);
                groups.push(g);
            }
        }
    }
    let mut notes = Vec::new();
    let tname = scene::terrain_name(&partition)
        .ok()
        .flatten()
        .unwrap_or_else(|| lv.clone());
    let (heightfield, water) = match terrain_unpack(opfor, &lv) {
        Ok(dest) => {
            let hf = find_named(&dest, &format!("{tname}.heightfield-000.res"));
            let mesh = find_named_last(&dest, &format!("{tname}.water.mesh.res"));
            let visual = find_named_last(&dest, &format!("{tname}.water.res"));
            (hf, mesh.map(|m| (m, visual)))
        }
        Err(why) => {
            notes.push(format!(
                "Terrain not shown: {why}. Close the map and open it again to unpack it."
            ));
            (None, None)
        }
    };
    let options = LoadOptions {
        groups,
        geometry: true,
        heightfield,
        terrain_stride: 2,
        water,
        alias_cache: alias_cache(),
        ..LoadOptions::new(name, partition, bases)
    };
    Ok(Found { options, notes })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn candidates_walk_up() {
        let c = walk_up(Path::new(r"C:\a\b"), BFO_DIR);
        assert_eq!(c.first().unwrap(), Path::new(r"C:\a\b\battlefield-opfor"));
        assert_eq!(c.last().unwrap(), Path::new(r"C:\battlefield-opfor"));
        let given = opfor_candidates(Some(Path::new(r"X:\given")));
        assert_eq!(given.first().unwrap(), Path::new(r"X:\given"));
        // round BFO-DATA1: the legacy folder is never a discovered candidate (only OPFOR_ROOT names it)
        assert!(
            std::env::var_os(OPFOR_ENV).is_some()
                || given
                    .iter()
                    .all(|p| !p.to_string_lossy().to_lowercase().contains(OPFOR_DIR)),
            "{given:?}"
        );
    }

    #[test]
    fn a_stand_in_tree() {
        let root = std::env::temp_dir().join(format!("bc2_editor_levels_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let levels = root.join("game").join("Dist").join("win32").join("levels");
        for (d, bundle) in [
            ("MP_005", true),
            ("mp_common", true),
            ("OPFOR_fill", true),
            ("sp_01", true),
            ("empty", false),
        ] {
            fs::create_dir_all(levels.join(d)).unwrap();
            if bundle {
                fs::write(levels.join(d).join("level-00.fbrb"), b"x").unwrap();
            }
        }
        fs::create_dir_all(root.join("work").join("levels").join("sp_01").join("dist")).unwrap();
        assert_eq!(find_opfor(Some(&root)).unwrap(), std::path::absolute(&root).unwrap());
        let l = list_levels(&root);
        let names: Vec<_> = l.iter().map(|i| i.lv.as_str()).collect();
        assert_eq!(names, ["mp_005", "sp_01"]);
        assert!(!l[0].prepared && l[1].prepared);
        assert!(load_options(&root, "mp_005").unwrap_err().contains("not prepared"));
        assert!(
            load_options(&root, "sp_01")
                .unwrap_err()
                .contains("partition not found")
        );
        // a terrain unpack is used only while its stamp is the bundle's
        fs::write(levels.join("sp_01").join("terrain-00.fbrb"), b"terrain").unwrap();
        let dest = root.join("work").join("levels").join("sp_01").join("terrain");
        fs::create_dir_all(&dest).unwrap();
        assert!(terrain_unpack(&root, "sp_01").is_err());
        fs::write(
            dest.join(".source.stamp"),
            stamp_of(&levels.join("sp_01").join("terrain-00.fbrb")).unwrap(),
        )
        .unwrap();
        assert_eq!(terrain_unpack(&root, "sp_01").unwrap(), dest);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn bfo_option_b_lists_native_bfbc1_levels_and_classifies_them() {
        assert_eq!(
            ContentSet::of("mp_beachhead_day1", Profile::Bfbc2, true),
            ContentSet::Bfbc1
        );
        assert_eq!(
            ContentSet::of("mp_harbour_day1", Profile::Bfbc2, true),
            ContentSet::Bfbc1
        );
        assert_eq!(
            ContentSet::of("mp_ignition_day1", Profile::Bfbc2, true),
            ContentSet::Bfbc1
        );
        assert_eq!(
            ContentSet::of("mp_monastery_day1", Profile::Bfbc2, true),
            ContentSet::Bfbc1
        );
        assert_eq!(
            ContentSet::of("sp_01_greenacres", Profile::Bfbc2, true),
            ContentSet::Bfbc1
        );
        assert_eq!(ContentSet::of("bc1_mp_001", Profile::Bfbc2, true), ContentSet::Bfbc1);
        assert_eq!(ContentSet::of("mp_005", Profile::Bfbc2, true), ContentSet::Bfbc2);
        assert_eq!(ContentSet::of("sp_01", Profile::Bfbc2, false), ContentSet::Bfbc2);

        let root = std::env::temp_dir().join(format!("bc2_editor_bfo_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let bc1_lv = root
            .join("modules")
            .join("bfbc1")
            .join("levels")
            .join("mp_beachhead_day1");
        fs::create_dir_all(root.join("engine").join("Dist").join("win32").join("levels")).unwrap();
        fs::create_dir_all(&bc1_lv).unwrap();
        fs::create_dir_all(root.join("cache")).unwrap();
        fs::write(bc1_lv.join("level-00.fbrb"), b"x").unwrap();
        fs::write(bc1_lv.join("terrain-00.fbrb"), b"t").unwrap();
        fs::write(
            root.join("cache").join("package.mft"),
            b"Name package\n\nBundleSource game:levels/mp_beachhead_day1/level-00.fbrb\nBundleTarget package:levels/mp_beachhead_day1/level-00.fbrb\n",
        )
        .unwrap();

        assert_eq!(find_opfor(Some(&root)).unwrap(), std::path::absolute(&root).unwrap());
        let l = list_levels(&root);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].lv, "mp_beachhead_day1");
        assert_eq!(l[0].set, ContentSet::Bfbc1);
        assert_eq!(
            terrain_bundle(&root, "mp_beachhead_day1"),
            Some(bc1_lv.join("terrain-00.fbrb"))
        );
        let _ = fs::remove_dir_all(&root);
    }
}
