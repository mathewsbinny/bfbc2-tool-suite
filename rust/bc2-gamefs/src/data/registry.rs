//! The data registry (`bfbc2-data-registry/1`) and the resolver: where each data set is, mirrored by the Python
//! `bfbc2core.datareg` (both read the one built-in registry, `core/bfbc2core/data_registry.json`).
//!
//! **The data root** ([`data_root`]): `BFBC2_DATA` when set, else the settings file's `data_root`
//! (`%APPDATA%\bfbc2-tool-suite\settings.json`, `BFBC2_SETTINGS` naming another), else `<projects>\_data`.
//!
//! **The projects folder** ([`projects_root`]): the first folder at or above the start (the binary's folder, then the
//! working folder) that holds `_data`; else the first that holds a checkout (a `.git`) of one of the projects (`bfbc2-tool-suite`,
//! `project-opfor-bfbc2`, `battlefield-opfor`, `xenolith`) and is neither `_rounds` nor a round's folder inside it -
//! so a round's worktree (`_rounds\<round>\bfbc2-tool-suite`) resolves to the same projects folder as the main
//! checkout.
//!
//! **A set's location** ([`Registry::locate`]): its home `<data root>\<kind>\<path>` when that exists; else the first
//! of its legacy paths that exists (today's layout, until the move); else its home (missing). A set registered in
//! place (`"move": false`) is its first legacy path that exists, else its first.
//!
//! The machine's registry, `<data root>\registry.json` (same format), adds sets and replaces built-in ones by name.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The registry's format.
pub const FORMAT: &str = "bfbc2-data-registry/1";
/// The environment variable naming the data root.
pub const DATA_ENV: &str = "BFBC2_DATA";
/// The settings file's environment variable (as OR15's `bc2_gamefs::settings`).
pub const SETTINGS_ENV: &str = "BFBC2_SETTINGS";
/// The data root's folder name inside the projects folder.
pub const DATA_DIR: &str = "_data";
/// The round worktrees' folder inside the projects folder.
pub const ROUNDS_DIR: &str = "_rounds";
/// The project folders that mark the projects folder.
pub const PROJECTS: [&str; 4] = [
    "bfbc2-tool-suite",
    "project-opfor-bfbc2",
    "battlefield-opfor",
    "xenolith",
];
/// The built-in registry (the suite's `core/bfbc2core/data_registry.json`).
pub const BUILTIN: &str = include_str!("../../../../core/bfbc2core/data_registry.json");

/// The fixed categories, in the order reports list them.
pub const KINDS: [&str; 7] = [
    "sources",
    "extracted",
    "work",
    "staging",
    "installs",
    "private",
    "archive",
];

/// One data set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Set {
    /// Its name, unique in the registry.
    pub name: String,
    /// Its category: one of [`KINDS`].
    pub kind: String,
    /// Its home below `<data root>\<kind>` (`/`-separated); empty for a set registered in place.
    #[serde(default)]
    pub path: String,
    /// Where it is today, before the move (`{projects}`, `{drive}`, `{data}` replaced; `/`-separated).
    #[serde(default)]
    pub legacy: Vec<String>,
    /// A single file, not a folder.
    #[serde(default)]
    pub file: bool,
    /// False: registered where it is, never moved by a plan.
    #[serde(default = "yes")]
    pub moves: bool,
    /// What makes it.
    #[serde(default)]
    pub producer: String,
    /// What reads it.
    #[serde(default)]
    pub consumers: Vec<String>,
    /// `no`, `yes` or `from-sources`.
    #[serde(default)]
    pub regenerable: String,
    /// What regenerating it costs.
    #[serde(default)]
    pub regen_cost: String,
    /// Its size budget in GB (powers of 1,000); none: no budget.
    #[serde(default)]
    pub budget_gb: Option<f64>,
    /// EA-derived or otherwise never to leave the machine.
    #[serde(default)]
    pub private: bool,
    /// What the old path becomes after the move: `junction`, `hardlink` (a file), or nothing.
    #[serde(default)]
    pub compat: Option<String>,
    /// A manifest outside the data root, used until the set has its own (`manifests\<name>.json`).
    #[serde(default)]
    pub legacy_manifest: Option<String>,
    /// The rounds its move waits for.
    #[serde(default)]
    pub wait_for: Vec<String>,
    /// Its per-step scratch folders (top-level names inside it; caches.py `WORK_KINDS` 'scratch').
    #[serde(default)]
    pub scratch: Vec<String>,
    /// The rounds the scratch's deletion waits for (they may compare against it).
    #[serde(default)]
    pub scratch_wait_for: Vec<String>,
}

const fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct RawSet {
    #[serde(flatten)]
    set: Set,
    #[serde(rename = "move")]
    mv: Option<bool>,
}

#[derive(Deserialize)]
struct RawRegistry {
    format: String,
    #[serde(default)]
    categories: BTreeMap<String, String>,
    #[serde(default)]
    private_roots: Vec<String>,
    #[serde(default)]
    scope: Vec<String>,
    #[serde(default)]
    sets: Vec<RawSet>,
}

/// Where a set was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Where {
    /// At its home in the data root.
    Home,
    /// At a legacy path (today's layout).
    Legacy,
    /// A set registered in place, there.
    InPlace,
    /// Nowhere: the path given is where it belongs.
    Missing,
}

/// A located set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    /// The path.
    pub path: PathBuf,
    /// How it was found.
    pub at: Where,
}

/// The registry with the paths it is resolved against.
#[derive(Debug, Clone)]
pub struct Registry {
    /// The data root.
    pub root: PathBuf,
    /// The projects folder (`{projects}`).
    pub projects: PathBuf,
    /// The categories' rules.
    pub categories: BTreeMap<String, String>,
    /// The sets, by name.
    pub sets: BTreeMap<String, Set>,
    /// The projects folder's top-level folders the doctor walks (empty: all).
    pub scope: Vec<String>,
    /// Folders whose every part is private (attlefield-decomp-work: one folder per game), unexpanded.
    pub private_roots: Vec<String>,
}

fn parse(text: &str, what: &str) -> Result<RawRegistry, String> {
    let r: RawRegistry = serde_json::from_str(text).map_err(|e| format!("{what}: not a data registry ({e})"))?;
    if r.format != FORMAT {
        return Err(format!("{what}: format is {:?}, not {FORMAT}", r.format));
    }
    Ok(r)
}

fn check(set: &Set, what: &str) -> Result<(), String> {
    if !KINDS.contains(&set.kind.as_str()) {
        return Err(format!(
            "{what}: set {} has kind {:?}, not one of {}",
            set.name,
            set.kind,
            KINDS.join(", ")
        ));
    }
    if set.name.is_empty() || set.name.contains(['/', '\\', ':']) {
        return Err(format!("{what}: {:?} is not a set name", set.name));
    }
    if set.path.split('/').any(|p| p == "..") {
        return Err(format!("{what}: set {} leaves its category ({:?})", set.name, set.path));
    }
    if set.moves && set.path.is_empty() {
        return Err(format!("{what}: set {} moves but has no home path", set.name));
    }
    Ok(())
}

impl Registry {
    /// The built-in registry, then the machine's (`<root>\registry.json`, when there) over it.
    ///
    /// # Errors
    /// Either registry is not one, in words.
    pub fn load(root: &Path, projects: &Path) -> Result<Self, String> {
        let mut reg = Self::from_text(BUILTIN, "the built-in registry", root, projects)?;
        let own = root.join("registry.json");
        match fs::read_to_string(&own) {
            Ok(t) => reg.overlay(&t, &own.display().to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", own.display())),
        }
        Ok(reg)
    }

    /// One registry's text alone.
    ///
    /// # Errors
    /// The text is not a registry.
    pub fn from_text(text: &str, what: &str, root: &Path, projects: &Path) -> Result<Self, String> {
        let mut reg = Self {
            root: root.to_path_buf(),
            projects: projects.to_path_buf(),
            categories: BTreeMap::new(),
            sets: BTreeMap::new(),
            private_roots: Vec::new(),
            scope: Vec::new(),
        };
        reg.overlay(text, what)?;
        Ok(reg)
    }

    /// Another registry's sets over these (replaced by name) and its categories' rules.
    ///
    /// # Errors
    /// The text is not a registry, or a set in it is not one.
    pub fn overlay(&mut self, text: &str, what: &str) -> Result<(), String> {
        let raw = parse(text, what)?;
        self.categories.extend(raw.categories);
        for s in raw.scope {
            if !self.scope.contains(&s) {
                self.scope.push(s);
            }
        }
        for p in raw.private_roots {
            if !self.private_roots.contains(&p) {
                self.private_roots.push(p);
            }
        }
        for r in raw.sets {
            let mut s = r.set;
            s.moves = r.mv.unwrap_or(true);
            check(&s, what)?;
            self.sets.insert(s.name.clone(), s);
        }
        Ok(())
    }

    /// A registry path with its placeholders replaced: `{projects}`, `{data}`, `{drive}` (`SystemDrive`, else `C:`).
    #[must_use]
    pub fn expand(&self, p: &str) -> PathBuf {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let t = p
            .replace("{projects}", &self.projects.display().to_string())
            .replace("{data}", &self.root.display().to_string())
            .replace("{drive}", &drive);
        PathBuf::from(t.replace('/', std::path::MAIN_SEPARATOR_STR))
    }

    /// A set's home: `<root>\<kind>\<path>` (None: registered in place).
    #[must_use]
    pub fn home(&self, set: &Set) -> Option<PathBuf> {
        if !set.moves {
            return None;
        }
        let mut p = self.root.join(&set.kind);
        for part in set.path.split('/').filter(|p| !p.is_empty()) {
            p.push(part);
        }
        Some(p)
    }

    /// A set's legacy paths, expanded.
    #[must_use]
    pub fn legacy(&self, set: &Set) -> Vec<PathBuf> {
        set.legacy.iter().map(|l| self.expand(l)).collect()
    }

    /// Where a set is (see the module's rules).
    #[must_use]
    pub fn locate(&self, set: &Set) -> Located {
        let legacy = self.legacy(set);
        let Some(home) = self.home(set) else {
            let path = legacy
                .iter()
                .find(|p| p.exists())
                .or(legacy.first())
                .cloned()
                .unwrap_or_default();
            let at = if path.exists() { Where::InPlace } else { Where::Missing };
            return Located { path, at };
        };
        if home.exists() {
            return Located {
                path: home,
                at: Where::Home,
            };
        }
        if let Some(l) = legacy.iter().find(|p| p.exists()) {
            return Located {
                path: l.clone(),
                at: Where::Legacy,
            };
        }
        Located {
            path: home,
            at: Where::Missing,
        }
    }

    /// The set of this kind and name.
    ///
    /// # Errors
    /// No such set, in words.
    pub fn get(&self, kind: &str, name: &str) -> Result<&Set, String> {
        match self.sets.get(name) {
            Some(s) if s.kind == kind => Ok(s),
            Some(s) => Err(format!("data set {name} is {}, not {kind}", s.kind)),
            None => Err(format!("no data set {kind}/{name} in the registry")),
        }
    }

    /// `data_path(kind, name)`: where the set is ([`Registry::locate`]).
    ///
    /// # Errors
    /// No such set.
    pub fn data_path(&self, kind: &str, name: &str) -> Result<PathBuf, String> {
        Ok(self.locate(self.get(kind, name)?).path)
    }

    /// A set's manifest: `<root>\manifests\<name>.json` when there, else its legacy manifest when that is there.
    #[must_use]
    pub fn manifest(&self, set: &Set) -> Option<PathBuf> {
        let own = self.own_manifest(set);
        if own.is_file() {
            return Some(own);
        }
        set.legacy_manifest
            .as_deref()
            .map(|m| self.expand(m))
            .filter(|p| p.is_file())
    }

    /// Where a set's own manifest goes: `<root>\manifests\<name>.json`.
    #[must_use]
    pub fn own_manifest(&self, set: &Set) -> PathBuf {
        self.root.join("manifests").join(format!("{}.json", set.name))
    }

    /// Everything private: the private roots and every private set's location (expanded; only what exists).
    #[must_use]
    pub fn private_paths(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.private_roots.iter().map(|r| self.expand(r)).collect();
        v.extend(self.sets.values().filter(|s| s.private).map(|s| self.locate(s).path));
        v.retain(|p| p.exists());
        v.sort();
        v.dedup();
        v
    }

    /// The sets in report order: by category ([`KINDS`]), then name.
    #[must_use]
    pub fn ordered(&self) -> Vec<&Set> {
        let mut v: Vec<&Set> = self.sets.values().collect();
        v.sort_by_key(|s| {
            (
                KINDS.iter().position(|k| *k == s.kind).unwrap_or(KINDS.len()),
                s.name.clone(),
            )
        });
        v
    }
}

/// The projects folder from `start` (see the module's rules); None: none above it.
#[must_use]
pub fn projects_from(start: &Path) -> Option<PathBuf> {
    let ancestors: Vec<&Path> = start.ancestors().collect();
    if let Some(d) = ancestors.iter().find(|d| d.join(DATA_DIR).is_dir()) {
        return Some(d.to_path_buf());
    }
    ancestors
        .iter()
        .find(|d| {
            let name = d.file_name().map(|n| n.to_string_lossy().to_lowercase());
            let parent = d
                .parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().to_lowercase());
            name.as_deref() != Some(ROUNDS_DIR)
                && parent.as_deref() != Some(ROUNDS_DIR)
                && PROJECTS.iter().any(|p| d.join(p).join(".git").exists())
        })
        .map(|d| d.to_path_buf())
}

/// The projects folder: from this binary's folder, else from the working folder.
#[must_use]
pub fn projects_root() -> Option<PathBuf> {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf));
    exe.as_deref()
        .and_then(projects_from)
        .or_else(|| std::env::current_dir().ok().as_deref().and_then(projects_from))
}

/// The settings file: `BFBC2_SETTINGS`, else `%APPDATA%\bfbc2-tool-suite\settings.json`.
#[must_use]
pub fn settings_file() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os(SETTINGS_ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    std::env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .map(|a| PathBuf::from(a).join("bfbc2-tool-suite").join("settings.json"))
}

/// The settings file's `data_root` (None: no file, no such key, or not a settings file).
#[must_use]
pub fn settings_data_root() -> Option<PathBuf> {
    let text = fs::read_to_string(settings_file()?).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("data_root")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// Where the data root came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RootFrom {
    /// `--data-root`.
    Given,
    /// `BFBC2_DATA`.
    Env,
    /// The settings file's `data_root`.
    Settings,
    /// `<projects>\_data`.
    Default,
}

/// The data root and where it came from: `given`, `BFBC2_DATA`, the settings' `data_root`, `<projects>\_data`.
///
/// # Errors
/// None of them, and no projects folder found.
pub fn data_root(given: Option<&Path>, projects: Option<&Path>) -> Result<(PathBuf, RootFrom), String> {
    if let Some(g) = given {
        return Ok((g.to_path_buf(), RootFrom::Given));
    }
    if let Some(v) = std::env::var_os(DATA_ENV).filter(|v| !v.is_empty()) {
        return Ok((PathBuf::from(v), RootFrom::Env));
    }
    if let Some(s) = settings_data_root() {
        return Ok((s, RootFrom::Settings));
    }
    let p = projects.map(Path::to_path_buf).or_else(projects_root).ok_or(
        "no data root: set BFBC2_DATA, or data_root in the suite's settings, or run from inside the projects folder",
    )?;
    Ok((p.join(DATA_DIR), RootFrom::Default))
}

/// The registry for this machine: the data root and projects folder resolved (each as given, else found), then
/// [`Registry::load`].
///
/// # Errors
/// No data root, or a registry that is not one.
pub fn open(root: Option<&Path>, projects: Option<&Path>) -> Result<(Registry, RootFrom), String> {
    let proj = projects.map(Path::to_path_buf).or_else(projects_root);
    let (r, from) = data_root(root, proj.as_deref())?;
    let proj = proj.or_else(|| r.parent().map(Path::to_path_buf)).unwrap_or_default();
    Ok((Registry::load(&r, &proj)?, from))
}

/// `data_path(kind, name)` on this machine's registry.
///
/// # Errors
/// As [`open`] and [`Registry::data_path`].
pub fn data_path(kind: &str, name: &str) -> Result<PathBuf, String> {
    open(None, None)?.0.data_path(kind, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bc2-datareg-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).ok();
        d
    }

    #[test]
    fn the_builtin_registry_reads_and_every_kind_is_known() {
        let r = Registry::from_text(BUILTIN, "builtin", Path::new("D:/data"), Path::new("D:/p")).unwrap_or_else(|e| {
            unreachable!("{e}");
        });
        assert!(r.sets.len() >= 15);
        for k in KINDS {
            assert!(r.categories.contains_key(k), "{k} has no rule");
        }
        let bf = r.get("extracted", "bf1943").unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(r.home(bf), Some(Path::new("D:/data").join("extracted").join("bf1943")));
        assert!(!r.get("sources", "bfbc2-retail").is_ok_and(|s| s.moves));
        assert!(r.get("sources", "bf1943").is_err());
    }

    #[test]
    fn home_then_legacy_then_missing() {
        let d = tmp("locate");
        let projects = d.join("projects");
        let root = projects.join(DATA_DIR);
        let text = r#"{"format":"bfbc2-data-registry/1","sets":[
            {"name":"a","kind":"sources","path":"x/a","legacy":["{projects}/old/a","{projects}/older/a"]},
            {"name":"b","kind":"work","legacy":["{projects}/b"],"move":false}]}"#;
        let r = Registry::from_text(text, "t", &root, &projects).unwrap_or_else(|e| unreachable!("{e}"));
        let a = r.get("sources", "a").unwrap_or_else(|e| unreachable!("{e}")).clone();
        assert_eq!(r.locate(&a).at, Where::Missing);
        assert_eq!(r.locate(&a).path, root.join("sources").join("x").join("a"));
        fs::create_dir_all(projects.join("older").join("a")).ok();
        assert_eq!(
            r.locate(&a),
            Located {
                path: projects.join("older").join("a"),
                at: Where::Legacy
            }
        );
        fs::create_dir_all(projects.join("old").join("a")).ok();
        assert_eq!(r.locate(&a).path, projects.join("old").join("a"));
        fs::create_dir_all(root.join("sources").join("x").join("a")).ok();
        assert_eq!(r.locate(&a).at, Where::Home);
        let b = r.get("work", "b").unwrap_or_else(|e| unreachable!("{e}")).clone();
        assert_eq!(r.locate(&b).at, Where::Missing);
        fs::create_dir_all(projects.join("b")).ok();
        assert_eq!(r.locate(&b).at, Where::InPlace);
        assert!(r.data_path("work", "a").is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn bad_registries_are_refused_in_words() {
        let p = Path::new("x");
        for (text, says) in [
            (r#"{"format":"x"}"#, "format"),
            (
                r#"{"format":"bfbc2-data-registry/1","sets":[{"name":"a","kind":"cache","path":"a"}]}"#,
                "kind",
            ),
            (
                r#"{"format":"bfbc2-data-registry/1","sets":[{"name":"a","kind":"work","path":"../a"}]}"#,
                "leaves",
            ),
            (
                r#"{"format":"bfbc2-data-registry/1","sets":[{"name":"a/b","kind":"work","path":"a"}]}"#,
                "set name",
            ),
            (
                r#"{"format":"bfbc2-data-registry/1","sets":[{"name":"a","kind":"work"}]}"#,
                "no home",
            ),
        ] {
            let e = Registry::from_text(text, "t", p, p).err().unwrap_or_default();
            assert!(e.contains(says), "{e}");
        }
    }

    #[test]
    fn the_machine_registry_overrides_by_name() {
        let d = tmp("overlay");
        fs::write(
            d.join("registry.json"),
            r#"{"format":"bfbc2-data-registry/1","sets":[{"name":"bf1943","kind":"extracted","path":"elsewhere"},
                {"name":"mine","kind":"work","path":"mine"}]}"#,
        )
        .ok();
        let r = Registry::load(&d, &d).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(r.sets.get("bf1943").map(|s| s.path.as_str()), Some("elsewhere"));
        assert!(r.sets.contains_key("mine") && r.sets.contains_key("bfbc1-iso"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_rounds_worktree_resolves_to_the_projects_folder() {
        let d = tmp("projects");
        let wt = d.join(ROUNDS_DIR).join("r1").join("bfbc2-tool-suite");
        fs::create_dir_all(wt.join("rust")).ok();
        fs::create_dir_all(d.join("bfbc2-tool-suite").join(".git")).ok();
        assert_eq!(projects_from(&wt.join("rust")), Some(d.clone()));
        fs::create_dir_all(d.join(DATA_DIR)).ok();
        assert_eq!(projects_from(&wt), Some(d.clone()));
        let _ = fs::remove_dir_all(&d);
    }
}
