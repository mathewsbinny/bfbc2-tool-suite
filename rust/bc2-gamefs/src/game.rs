//! The games the suite knows, and a game copy found from a file in it.
//!
//! Only Battlefield: Bad Company 2 today. The suite is to cover more Frostbite games later (MOH 2010, BFBC1, BF3,
//! MOH Warfighter, BF4: the user, 2026-11-22); what differs per game is asked of [`Game`], so a second game is a new
//! variant and its answers, not a change in every tool.

use std::path::{Path, PathBuf};

use crate::ledger;

/// A game the suite reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Game {
    /// Battlefield: Bad Company 2 (PC, Frostbite 1.5): FBRB bundles of binary DBX partitions.
    Bfbc2,
}

impl Game {
    /// Every game the suite knows.
    pub const ALL: [Game; 1] = [Game::Bfbc2];

    /// The game's name as the suite shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Game::Bfbc2 => "Battlefield: Bad Company 2",
        }
    }

    /// The game's executable, in the copy's top folder.
    #[must_use]
    pub const fn executable(self) -> &'static str {
        match self {
            Game::Bfbc2 => "BFBC2Game.exe",
        }
    }

    /// Whether `dir` is a copy of this game (its executable is there).
    #[must_use]
    pub fn is_copy(self, dir: &Path) -> bool {
        dir.join(self.executable()).is_file()
    }

    /// The game whose copy `dir` is.
    #[must_use]
    pub fn of_copy(dir: &Path) -> Option<Game> {
        Game::ALL.into_iter().find(|g| g.is_copy(dir))
    }
}

/// The game copy a file is in that the suite installs into: the nearest folder above it holding the install ledger
/// (`opfor\ledger`; `None`: no ledger there).
#[must_use]
pub fn find_game(path: &Path) -> Option<PathBuf> {
    let mut d = path.parent();
    while let Some(a) = d {
        if ledger::default_root(a).is_dir() {
            return Some(a.to_path_buf());
        }
        d = a.parent();
    }
    None
}

// ------------------------------------------------------------------------------------------- Project OPFOR BFBC2

/// `XM9`: battlefield-opfor's folder name beside the suite (replaces legacy `project-opfor-bfbc2`).
pub const BFO_DIR: &str = "battlefield-opfor";
/// `XM9`: The environment variable naming battlefield-opfor's folder (round REPO-05: the only one; the retired
/// `OPFOR_ROOT` is gone).
pub const BFO_ENV: &str = "BFO_ROOT";

/// Where battlefield-opfor is looked for after the folder given and `BFO_ROOT` (round PR1b-2-rest: the one finder of
/// the many copies the tools' ports had; round BFO-DATA1: battlefield-opfor only; round REPO-05: Project OPFOR BFBC2
/// is retired and archived, and no variable names it).
#[derive(Debug, Clone, Copy)]
pub enum Beside<'a> {
    /// `battlefield-opfor` beside this folder only (`shaderdb.find_opfor`: beside the suite).
    Only(&'a Path),
    /// `battlefield-opfor` in each of these folders and every folder above it, each once
    /// (`bfbc2core.paths.find_opfor`: from the suite; the editor also from its own folder).
    Above(&'a [&'a Path]),
}

/// `<start>\<name>`, then `<each folder above start>\<name>` (`paths.walk_up`; `start` made absolute first).
#[must_use]
pub fn walk_up(start: &Path, name: &str) -> Vec<PathBuf> {
    let start = std::path::absolute(start).unwrap_or_else(|_| start.to_path_buf());
    start.ancestors().map(|d| d.join(name)).collect()
}

/// The folders tried, in order: `given` (when not empty), `BFO_ROOT` (when `env` and set), then `battlefield-opfor`
/// as [`Beside`] says.
#[must_use]
pub fn opfor_candidates(given: Option<&str>, env: bool, beside: Beside<'_>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = given.filter(|g| !g.is_empty()).map(PathBuf::from).into_iter().collect();
    if env && let Some(v) = std::env::var_os(BFO_ENV).filter(|v| !v.is_empty()) {
        out.push(PathBuf::from(v));
    }
    match beside {
        Beside::Only(dir) => {
            let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
            out.push(dir.parent().unwrap_or(&dir).join(BFO_DIR));
        }
        Beside::Above(starts) => {
            let mut above: Vec<PathBuf> = Vec::new();
            for s in starts {
                for c in walk_up(s, BFO_DIR) {
                    if !above.contains(&c) {
                        above.push(c);
                    }
                }
            }
            out.extend(above);
        }
    }
    out
}

/// battlefield-opfor (or a game folder) was not found: the folders tried, in order.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "battlefield-opfor not found - pass --root <folder> (--opfor in the older tools) or set BFO_ROOT (looked for \
     engine\\ + modules\\, a game\\ folder or a game install in: {})",
    .looked.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
)]
pub struct OpforNotFound {
    /// The folders tried.
    pub looked: Vec<PathBuf>,
}

/// Whether `dir` is a root the tools read a game from: battlefield-opfor's Option B layout, a folder holding a game
/// copy in `game\` (the legacy Project OPFOR layout, and the NavKit roots battlefield-opfor builds), or a game
/// install itself (round BFO-DATA1: the user's retail install, read only).
#[must_use]
pub fn is_root(dir: &Path) -> bool {
    is_bfo_layout(dir) || dir.join("game").is_dir() || Game::of_copy(dir).is_some()
}

/// `XM9` / BFO-DATA1: Resolve the root the tools read: `given`, `BFO_ROOT`, then `battlefield-opfor` beside / above
/// `beside` (round REPO-05: the retired `OPFOR_ROOT` override is gone).
///
/// An explicit choice always wins over discovery: `given`, then `BFO_ROOT`, and only then the folders found beside /
/// above `beside`.
///
/// # Errors
/// Returns [`OpforNotFound`] if no valid root is found.
pub fn find_opfor(given: Option<&str>, env: bool, beside: Beside<'_>) -> Result<PathBuf, OpforNotFound> {
    if let Some(g) = given.filter(|s| !s.is_empty()) {
        let p = PathBuf::from(g);
        if is_root(&p) {
            return Ok(std::path::absolute(&p).unwrap_or(p));
        }
    }
    if env && let Some(v) = std::env::var_os(BFO_ENV).filter(|v| !v.is_empty()) {
        let p = PathBuf::from(v);
        if is_bfo_layout(&p) {
            return Ok(std::path::absolute(&p).unwrap_or(p));
        }
    }
    match beside {
        Beside::Only(dir) => {
            let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
            let bfo = dir.parent().unwrap_or(&dir).join(BFO_DIR);
            if is_bfo_layout(&bfo) {
                return Ok(bfo);
            }
        }
        Beside::Above(starts) => {
            for s in starts {
                for c in walk_up(s, BFO_DIR) {
                    if is_bfo_layout(&c) {
                        return Ok(c);
                    }
                }
            }
        }
    }
    Err(OpforNotFound {
        looked: opfor_candidates(given, env, beside),
    })
}

// ------------------------------------------------------------------------------------------- prepared levels

/// Round BFO-DATA1: the data set holding the levels the tools prepare (NavKit's unpacks, the editor's copies) for
/// every root that is not a legacy Project OPFOR checkout: `<data root>\work\prepared-levels\<source>`.
pub const PREPARED_SET: &str = "prepared-levels";

/// The registered battlefield-opfor install and the prepared-levels set's home, read once from this machine's
/// registry (None: no registry, or no such set).
fn registered() -> &'static (Option<PathBuf>, Option<PathBuf>) {
    static REG: std::sync::OnceLock<(Option<PathBuf>, Option<PathBuf>)> = std::sync::OnceLock::new();
    REG.get_or_init(|| {
        let Ok((reg, _)) = crate::data::registry::open(None, None) else {
            return (None, None);
        };
        let bfo = Some(reg.expand(&format!("{{projects}}/{BFO_DIR}")));
        let home = reg.get("work", PREPARED_SET).ok().and_then(|s| reg.home(s));
        (bfo, home)
    })
}

/// The same folder, however it is spelled (both must exist).
fn same_folder(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x.to_string_lossy().to_lowercase() == y.to_string_lossy().to_lowercase(),
        _ => false,
    }
}

/// The folder a root's prepared levels go in, below the prepared-levels set: `bfo` for a battlefield-opfor layout,
/// `bfbc2` for a game install, otherwise the root's folder name (lower case, spaces as dashes). Short on purpose:
/// DICE's deepest entries (`sp_common`'s cutscene animations, 175 characters below `work\`) must stay under the
/// 260 characters the unpacker can write (`battlefield-bad-company-2` did not).
#[must_use]
pub fn prepared_source_name(root: &Path) -> String {
    if is_bfo_layout(root) {
        return "bfo".to_owned();
    }
    if let Some(Game::Bfbc2) = Game::of_copy(root) {
        return "bfbc2".to_owned();
    }
    let abs = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    abs.file_name().map_or_else(
        || "game".to_owned(),
        |n| n.to_string_lossy().to_lowercase().replace(' ', "-"),
    )
}

/// Round BFO-DATA1: the work folder of a root - where its prepared levels are (`levels\<lv>`, `navkit\common`,
/// `navkit\<lv>` and NavKit's other outputs, `editor\levels\<lv>`). The editor's picture caches and the map export's
/// stages stay in `<root>\work`. Where it is:
///
/// - a legacy layout (`game\` beside `work\`, given as `--root`: the NavKit roots battlefield-opfor builds):
///   `<root>\work`, as before;
/// - the registered battlefield-opfor install, and any game install (the retail game is never written):
///   `<data root>\work\prepared-levels\<source>` ([`PREPARED_SET`], [`prepared_source_name`]);
/// - any other battlefield-opfor layout (a test's tree): `<root>\work`.
#[must_use]
pub fn work_dir(root: &Path) -> PathBuf {
    let bfo = is_bfo_layout(root);
    if !bfo && root.join("game").is_dir() {
        return root.join("work");
    }
    let (reg_bfo, home) = registered();
    let install = !bfo && Game::of_copy(root).is_some();
    let ours = bfo && reg_bfo.as_deref().is_some_and(|b| same_folder(b, root));
    if install || ours {
        if let Some(h) = home {
            return h.join(prepared_source_name(root));
        }
        if install {
            return std::env::temp_dir()
                .join("bfbc2-prepared-levels")
                .join(prepared_source_name(root));
        }
    }
    root.join("work")
}

/// Round BFO-DATA2: the folder of a root's in-game navigation samples (the DLL's play recordings,
/// `<lv>_navkit.bin`). `<work>/navsample` when that is there (a legacy root, or one whose `work/navsample` is a
/// junction to the data set), else the registered `opfor-navsample` set's home (battlefield-opfor has no such
/// folder: the recordings live only in the data root), else `<work>/navsample` again.
#[must_use]
pub fn samples_dir(root: &Path, lv: &str) -> PathBuf {
    let own = work_dir(root).join("navsample");
    let home = crate::data::registry::data_path("sources", "opfor-navsample").ok();
    pick_samples(own, home, lv)
}

/// [`samples_dir`]'s choice for level `lv`: the first of the root's own folder and the set's home that holds the
/// level's recording (`<lv>_navkit.bin`, else `<lv>_full.bin`); else the own folder, else the home.
fn pick_samples(own: PathBuf, home: Option<PathBuf>, lv: &str) -> PathBuf {
    let has = |d: &Path| d.join(format!("{lv}_navkit.bin")).is_file() || d.join(format!("{lv}_full.bin")).is_file();
    if has(&own) {
        return own;
    }
    match home.filter(|h| h.is_dir()) {
        Some(h) if has(&h) || !own.is_dir() => h,
        _ => own,
    }
}

/// Whether `dir` uses battlefield-opfor's Option B layout (`engine\` + `modules\`).
#[must_use]
pub fn is_bfo_layout(dir: &Path) -> bool {
    dir.join("engine").is_dir() && dir.join("modules").is_dir()
}

/// The game data root inside a root: `engine\` for battlefield-opfor's Option B layout (`engine\` + `modules\`),
/// the root itself for a game install (round BFO-DATA1: the user's retail install), otherwise `game\` (the legacy
/// layout).
#[must_use]
pub fn game_dir(opfor: &Path) -> PathBuf {
    if is_bfo_layout(opfor) {
        opfor.join("engine")
    } else if !opfor.join("game").is_dir() && Game::of_copy(opfor).is_some() {
        opfor.to_path_buf()
    } else {
        opfor.join("game")
    }
}

/// The bundle registry (`package.mft`) for `opfor`: `cache\package.mft` on Option B
/// battlefield-opfor when present, otherwise `<game_dir>\Dist\win32\package.mft`.
#[must_use]
pub fn package_mft(opfor: &Path) -> PathBuf {
    if is_bfo_layout(opfor) {
        let cached = opfor.join("cache").join("package.mft");
        if cached.is_file() {
            return cached;
        }
    }
    game_dir(opfor).join("Dist").join("win32").join("package.mft")
}

/// Sorted module directories under `opfor\modules\` when `opfor` uses Option B layout.
#[must_use]
pub fn bfo_module_dirs(opfor: &Path) -> Vec<PathBuf> {
    if !is_bfo_layout(opfor) {
        return Vec::new();
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(opfor.join("modules"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// Round BFO-DATA4: every level of a battlefield-opfor root by its lower-case name, sorted, and the folder holding its
/// level bundle (`level-00.fbrb`) - the folder NavKit and the nav tools read as the level's Dist folder:
///
/// 1. a module's Dist layer (`modules\<m>\dist\levels\<lv>`: the base half of a level built as a base + patch pair,
///    Onslaught's), as [`resolve_bundle_ref`] serves `game:` references;
/// 2. `engine\Dist\win32\levels\<lv>` (the game's own levels);
/// 3. `engine\Package\levels\<lv>` (the levels the game has only in its Package layer: the extra modes);
/// 4. a module's `levels\<lv>` (Vietnam, BFBC1, BF1943, Onslaught's patch half), except `stockmp`'s, which only
///    overlays a level that is elsewhere.
///
/// The first holding a level wins. `*_common` and `opfor_*` folders are not levels. These are the folders
/// battlefield-opfor used to link into its NavKit roots (`work\navkit_mp`, `work\navkit_bf1943`) before this round.
#[must_use]
pub fn bfo_level_dirs(root: &Path) -> Vec<(String, PathBuf)> {
    let modules = bfo_module_dirs(root);
    let mut bases: Vec<PathBuf> = modules.iter().map(|m| m.join("dist").join("levels")).collect();
    let engine = root.join("engine");
    bases.push(engine.join("Dist").join("win32").join("levels"));
    bases.push(engine.join("Package").join("levels"));
    bases.extend(
        modules
            .iter()
            .filter(|m| m.file_name().is_none_or(|n| !n.eq_ignore_ascii_case("stockmp")))
            .map(|m| m.join("levels")),
    );
    let mut out: std::collections::BTreeMap<String, PathBuf> = std::collections::BTreeMap::new();
    for base in bases {
        let Ok(rd) = std::fs::read_dir(&base) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        dirs.sort();
        for d in dirs {
            let low = d
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().to_lowercase());
            if low.is_empty()
                || low.ends_with("_common")
                || low.starts_with("opfor_")
                || !d.join("level-00.fbrb").is_file()
            {
                continue;
            }
            out.entry(low).or_insert(d);
        }
    }
    out.into_iter().collect()
}

/// Round BFO-DATA4: the folder of a level's bundle in a root - [`bfo_level_dirs`]' on battlefield-opfor, else
/// `<game_dir>\Dist\win32\levels\<lv>` (any case of the folder's name).
#[must_use]
pub fn level_bundle_dir(root: &Path, lv: &str) -> Option<PathBuf> {
    let lv = lv.to_lowercase();
    if is_bfo_layout(root) {
        return bfo_level_dirs(root).into_iter().find(|(k, _)| *k == lv).map(|(_, p)| p);
    }
    let base = game_dir(root).join("Dist").join("win32").join("levels");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&base)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .rfind(|d| d.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == lv))
        .filter(|d| d.join("level-00.fbrb").is_file())
}

// ------------------------------------------------------------------------------------------- the game tier's data

/// Round BFO-DATA7: the root a game-tier test reads, as the tools find it ([`find_opfor`] with no folder given):
/// `BFO_ROOT`, then `battlefield-opfor` in `start` (a test's
/// `CARGO_MANIFEST_DIR`) or any folder above it - so a round's worktree under `_rounds\` finds the projects folder's
/// battlefield-opfor. None: no root (the test skips with a note).
#[must_use]
pub fn test_root(start: &Path) -> Option<PathBuf> {
    find_opfor(None, true, Beside::Above(&[start])).ok()
}

/// Round BFO-DATA7: the game copy a game-tier test reads - [`game_dir`] of [`test_root`] (battlefield-opfor's
/// `engine\`, a legacy root's `game\`), when it holds `Dist\win32\package.mft`.
#[must_use]
pub fn test_game_copy(start: &Path) -> Option<PathBuf> {
    test_root(start)
        .map(|r| game_dir(&r))
        .filter(|g| g.join("Dist").join("win32").join("package.mft").is_file())
}

/// Round BFO-DATA7: DICE's own data for the corpus tests that measure it (bc2-formats' spec / terrain / AI corpora,
/// bc2-terragen's ring and visual): the retail install ([`retail_install`]: DICE's BFBC2 with its Vietnam levels, as
/// those tests' counts were recorded), else [`test_game_copy`] (battlefield-opfor's `engine\`, which holds BFBC2
/// without Vietnam: Vietnam is its module there).
#[must_use]
pub fn test_dice_copy(start: &Path) -> Option<PathBuf> {
    retail_install()
        .filter(|g| g.join("Dist").join("win32").join("package.mft").is_file())
        .or_else(|| test_game_copy(start))
}

/// Round BFO-DATA7: the whole game a game-tier test reads as one flat game copy (`Dist\win32` + `Package` +
/// `package.mft`, as levelwrite's export reads one): for battlefield-opfor its [`flat_view`] (the game copy with its
/// modules - Vietnam, BF1943, BFBC1, Onslaught - laid over it as the game's router serves them; not the stock-MP
/// overlay), otherwise [`test_game_copy`]. None without one.
#[must_use]
pub fn test_game_view(start: &Path) -> Option<PathBuf> {
    static VIEW: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let root = test_root(start)?;
    if !is_bfo_layout(&root) {
        return test_game_copy(start);
    }
    VIEW.get_or_init(|| flat_view(&root).ok())
        .clone()
        .filter(|g| g.join("Dist").join("win32").join("package.mft").is_file())
}

/// Round BFO-DATA7: battlefield-opfor's game as one flat folder, for the readers that take a flat game copy
/// (`Dist\win32`, `Package`, `Dist\win32\package.mft`: levelwrite's export and its tests). Each file is a hard link to
/// the file the game's router serves at that path - [`resolve_bundle_ref`]'s order: a module's `dist\<rel>` before
/// `engine\Dist\win32\<rel>`, a module's `<rel>` before `engine\Package\<rel>`, a module's `ai\<rel>` before
/// `engine\Output\win32\ai\<rel>`, and the host's merged `cache\startup-00.fbrb` / `cache\overlay-00.fbrb` (the
/// modules' level descriptions) over `Package\async\startup-00.fbrb` / `Dist\win32\overlay-00.fbrb`, as
/// `levelcheck`'s routed view has them - and `package.mft` / `bundleManifest` are copies of the merged ones in
/// `cache\` (when there), `maps.ini` of `config\maps.ini`; the stock-MP bots layer (`modules\stockmp`,
/// battlefield-opfor's own overlay on DICE's levels, and its path data in `modules\bfbc2\ai`) is left out. Nothing in battlefield-opfor is written; the view is
/// `%TEMP%\bfbc2-game-view\<folder name>`, brought up to date on each call (a link whose size or time is not its
/// source's is made again, a file no source has any more is removed). Its readers only read it.
///
/// # Errors
/// The view could not be made (no temporary folder, a link refused).
#[allow(
    clippy::too_many_lines,
    reason = "the router's layers in order, then the view brought up to date"
)]
pub fn flat_view(root: &Path) -> std::io::Result<PathBuf> {
    fn files(dir: &Path, rel: &Path, skip_top: &[&str], out: &mut Vec<(PathBuf, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let name = e.file_name();
            if rel.as_os_str().is_empty() && skip_top.iter().any(|s| name.eq_ignore_ascii_case(s)) {
                continue;
            }
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                files(&p, &rel.join(&name), skip_top, out);
            } else {
                out.push((rel.join(&name), p));
            }
        }
    }
    let same = |a: &Path, b: &Path| match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.len() == y.len() && x.modified().ok() == y.modified().ok(),
        _ => false,
    };
    let abs = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    let name = abs
        .file_name()
        .map_or_else(|| "root".to_owned(), |n| n.to_string_lossy().to_lowercase());
    let view = std::env::temp_dir().join("bfbc2-game-view").join(name);
    let engine = root.join("engine");
    // not the stock-MP bots layer: battlefield-opfor's own overlay on DICE's multiplayer levels (the tests measure
    // DICE's levels, as the legacy game copy held them)
    let modules: Vec<PathBuf> = bfo_module_dirs(root)
        .into_iter()
        .filter(|m| m.file_name().is_none_or(|n| !n.eq_ignore_ascii_case("stockmp")))
        .collect();
    let dist = Path::new("Dist").join("win32");
    // (path in the view, source): the first source of a path wins, in the router's order
    let mut want: std::collections::BTreeMap<String, (PathBuf, PathBuf)> = std::collections::BTreeMap::new();
    // the host's merged startup and overlay bundles first: they hold every module's level descriptions
    for (file, at) in [
        (
            "startup-00.fbrb",
            Path::new("Package").join("async").join("startup-00.fbrb"),
        ),
        ("overlay-00.fbrb", dist.join("overlay-00.fbrb")),
    ] {
        let src = root.join("cache").join(file);
        if src.is_file() {
            want.insert(at.to_string_lossy().to_lowercase(), (at, src));
        }
    }
    let mut layer = |base: &Path, under: &Path, skip: &[&str]| {
        let mut v = Vec::new();
        files(base, Path::new(""), skip, &mut v);
        for (rel, src) in v {
            let at = under.join(&rel);
            want.entry(at.to_string_lossy().to_lowercase()).or_insert((at, src));
        }
    };
    let ai = Path::new("Output").join("win32").join("ai");
    for m in &modules {
        layer(&m.join("dist"), &dist, &[]);
    }
    layer(
        &engine.join("Dist").join("win32"),
        &dist,
        &["package.mft", "bundleManifest"],
    );
    for m in &modules {
        layer(m, Path::new("Package"), &["dist", "ai", "manifest.toml", "module.toml"]);
    }
    layer(&engine.join("Package"), Path::new("Package"), &[]);
    // not the BFBC2 module's path data either: the stock-MP bots' (built for the stock-MP layer's levels and their
    // SectorOffsets), not DICE's
    for m in modules
        .iter()
        .filter(|m| m.file_name().is_none_or(|n| !n.eq_ignore_ascii_case("bfbc2")))
    {
        layer(&m.join("ai"), &ai, &[]);
    }
    layer(
        &engine.join("Output").join("win32"),
        &Path::new("Output").join("win32"),
        &[],
    );
    // a file no source has any more (a module's file gone, a layer left out) removed; the view's own copies stay
    let own: Vec<String> = ["package.mft", "bundleManifest"]
        .iter()
        .map(|f| dist.join(f).to_string_lossy().to_lowercase())
        .chain(std::iter::once("maps.ini".to_owned()))
        .collect();
    let mut had = Vec::new();
    files(&view, Path::new(""), &[], &mut had);
    for (rel, p) in had {
        let key = rel.to_string_lossy().to_lowercase();
        if !own.contains(&key) && !want.contains_key(&key) {
            std::fs::remove_file(&p)?;
        }
    }
    for (at, src) in want.values() {
        let to = view.join(at);
        if to.is_file() && same(&to, src) {
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if to.exists() {
            std::fs::remove_file(&to)?;
        }
        std::fs::hard_link(src, &to)?;
    }
    std::fs::create_dir_all(view.join(&dist))?;
    for f in ["package.mft", "bundleManifest"] {
        let merged = root.join("cache").join(f);
        let src = if merged.is_file() {
            merged
        } else {
            engine.join("Dist").join("win32").join(f)
        };
        if src.is_file() {
            std::fs::copy(&src, view.join(&dist).join(f))?;
        }
    }
    // the server browser's list, where a flat game copy has it
    let maps = root.join("config").join("maps.ini");
    if maps.is_file() {
        std::fs::copy(&maps, view.join("maps.ini"))?;
    }
    Ok(view)
}

/// The environment variable naming the suite's command-line binary to run (round BFO-DATA7).
pub const CLI_EXE_ENV: &str = "BFBC2_EXE";

/// Round BFO-DATA7: the suite's command-line binary (`bfbc2.exe`) the tools run: `BFBC2_EXE` when set, else
/// `<suite>\bin\bfbc2.exe` (the prebuilt one in a checkout), else the one cargo built beside the running program (a
/// round's worktree has no prebuilt `bin\`: a test's `target\<profile>\deps\<test>.exe`, or
/// `target\<profile>\build\<crate>\<hash>\out\<test>.exe`, finds `target\<profile>\bfbc2.exe`). The `bin\` path when
/// none is there (the caller says what is missing).
#[must_use]
pub fn cli_exe(suite: &Path) -> PathBuf {
    if let Some(v) = std::env::var_os(CLI_EXE_ENV).filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    let bin = suite.join("bin").join("bfbc2.exe");
    if bin.is_file() {
        return bin;
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.ancestors()
                .skip(1)
                .take(5)
                .map(|d| d.join("bfbc2.exe"))
                .find(|p| p.is_file())
        })
        .unwrap_or(bin)
}

/// The environment variable naming a retail BFBC2 install for the tests that need DICE's own files (round BFO-DATA7).
pub const RETAIL_ENV: &str = "BFBC2_RETAIL";

/// Round BFO-DATA7: the retail BFBC2 install (DICE's files as shipped, read only): `BFBC2_RETAIL`, else the data
/// registry's `sources/bfbc2-retail` set (the user's install: `<drive>\Games\Battlefield Bad Company 2`). None when
/// neither is a game install.
#[must_use]
pub fn retail_install() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os(RETAIL_ENV).filter(|v| !v.is_empty()) {
        let p = PathBuf::from(v);
        return Game::of_copy(&p).is_some().then_some(p);
    }
    let (reg, _) = crate::data::registry::open(None, None).ok()?;
    let set = reg.get("sources", "bfbc2-retail").ok()?;
    let p = reg.locate(set).path;
    Game::of_copy(&p).is_some().then_some(p)
}

/// The executables a BFBC2 game folder runs: DICE's `BFBC2Game.exe`, then battlefield-opfor's `OPFOREngine.exe`
/// (its `engine\`).
pub const ENGINE_EXES: [&str; 2] = ["BFBC2Game.exe", "OPFOREngine.exe"];

/// Round REPO-05: the game executable a tool reads addresses or classes from when none is given (it replaces the
/// retired Project OPFOR BFBC2's `game\BFBC2Game.exe`): one of [`ENGINE_EXES`] in [`game_dir`] of the root
/// [`find_opfor`] finds from `start` (`BFO_ROOT`, then battlefield-opfor in `start` or above it), or in the retail
/// install ([`retail_install`]); `retail_first` tries DICE's unmodified install first (an image to import as
/// shipped). None: neither holds one.
#[must_use]
pub fn find_game_exe(start: &Path, retail_first: bool) -> Option<PathBuf> {
    let bfo = || {
        find_opfor(None, true, Beside::Above(&[start]))
            .ok()
            .map(|r| game_dir(&r))
    };
    let dirs: Vec<PathBuf> = if retail_first {
        retail_install().into_iter().chain(bfo()).collect()
    } else {
        bfo().into_iter().chain(retail_install()).collect()
    };
    dirs.iter()
        .flat_map(|d| ENGINE_EXES.iter().map(move |n| d.join(n)))
        .find(|p| p.is_file())
}

/// Resolves a `package.mft` bundle reference (`game:<rest>` or `package:<rest>`) against
/// `opfor`, checking `modules\<era>\<rest>` first on Option B battlefield-opfor before
/// falling back to `<game_dir>\Package\<rest>`.
#[must_use]
pub fn resolve_bundle_ref(opfor: &Path, reference: &str) -> Option<PathBuf> {
    let game = game_dir(opfor);
    if let Some(rest) = reference.strip_prefix("game:") {
        // round BFO-DATA1: a module's Dist layer (`modules\<m>\dist\<rest>`, battlefield-opfor's router: the base half
        // of a level built as a base + patch pair, e.g. Onslaught's) before `engine\Dist\win32`
        for mdir in bfo_module_dirs(opfor) {
            let cand = rest.split('/').fold(mdir.join("dist"), |p, s| p.join(s));
            if cand.is_file() {
                return Some(cand);
            }
        }
        return Some(rest.split('/').fold(game.join("Dist").join("win32"), |p, s| p.join(s)));
    }
    let rest = reference.strip_prefix("package:")?;
    for mdir in bfo_module_dirs(opfor) {
        let cand = rest.split('/').fold(mdir, |p, s| p.join(s));
        if cand.is_file() {
            return Some(cand);
        }
    }
    Some(rest.split('/').fold(game.join("Package"), |p, s| p.join(s)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn samples_come_from_the_roots_folder_else_the_sets_home() {
        let d = std::env::temp_dir().join(format!("bfo-data2-samples-{}", std::process::id()));
        let (own, home) = (d.join("work").join("navsample"), d.join("home"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&home).unwrap();
        let (o, h) = (own.clone(), Some(home.clone()));
        assert_eq!(
            pick_samples(o.clone(), h.clone(), "x"),
            home,
            "no folder of its own: the home"
        );
        assert_eq!(pick_samples(o.clone(), None, "x"), own);
        std::fs::create_dir_all(&own).unwrap();
        assert_eq!(
            pick_samples(o.clone(), h.clone(), "x"),
            own,
            "neither has it: its own folder"
        );
        std::fs::write(home.join("x_navkit.bin"), b"h").unwrap();
        assert_eq!(pick_samples(o.clone(), h.clone(), "x"), home, "only the home has it");
        std::fs::write(own.join("x_navkit.bin"), b"o").unwrap();
        assert_eq!(pick_samples(o, h, "x"), own, "its own recording wins");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Round BFO-DATA2, on this machine's data root (skipped without one): battlefield-opfor has no `work/navsample`,
    /// and its readers find the recordings in the registered set's home.
    #[test]
    fn bfo_finds_the_navsample_recordings_in_the_data_root() {
        let Ok(home) = crate::data::registry::data_path("sources", "opfor-navsample") else {
            return;
        };
        let Ok(given) = std::env::var("BFBC2_BFO_ROOT") else {
            return;
        };
        let bfo = PathBuf::from(given);
        if !home.is_dir() {
            return;
        }
        assert!(is_bfo_layout(&bfo), "BFBC2_BFO_ROOT is not a battlefield-opfor layout");
        assert_eq!(
            samples_dir(&bfo, "mp_001"),
            home,
            "mp_001's recording is only in the set's home"
        );
        assert!(samples_dir(&bfo, "mp_001").join("mp_001_navkit.bin").is_file());
    }

    #[test]
    fn opfor_is_looked_for_in_order() {
        let c = walk_up(Path::new(r"C:\a\b"), BFO_DIR);
        assert_eq!(c.first().unwrap(), Path::new(r"C:\a\b\battlefield-opfor"));
        assert_eq!(c.last().unwrap(), Path::new(r"C:\battlefield-opfor"));
        let only = opfor_candidates(Some(r"X:\given"), false, Beside::Only(Path::new(r"C:\a\suite")));
        assert_eq!(
            only,
            vec![PathBuf::from(r"X:\given"), PathBuf::from(r"C:\a\battlefield-opfor")]
        );
        let a = [Path::new(r"C:\a\b"), Path::new(r"C:\a\c")];
        let above = opfor_candidates(Some(""), false, Beside::Above(&a));
        assert_eq!(above.len(), 4, "{above:?}");
        assert_eq!(above[3], PathBuf::from(r"C:\a\c\battlefield-opfor"));
        let none = find_opfor(
            Some(r"Z:\nowhere\x"),
            false,
            Beside::Only(Path::new(r"Z:\nowhere\suite")),
        )
        .unwrap_err();
        assert!(
            none.to_string()
                .ends_with(r"in: Z:\nowhere\x, Z:\nowhere\battlefield-opfor)"),
            "{none}"
        );
    }

    /// Round BFO-DATA1: a legacy `project-opfor-bfbc2` beside the suite (with its `game\` and `work\`) is never
    /// discovered - not beside, not above, and not when no battlefield-opfor is there either. Only `--root` names a
    /// legacy `game\` layout (round REPO-05: the `OPFOR_ROOT` override is gone).
    #[test]
    fn the_legacy_opfor_folder_is_never_discovered() {
        let root = std::env::temp_dir().join(format!("bc2-gamefs-noopfor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let suite = root.join("bfbc2-tool-suite");
        let legacy_dir = "project-opfor-bfbc2";
        let legacy = root.join(legacy_dir);
        std::fs::create_dir_all(legacy.join("game")).unwrap();
        std::fs::create_dir_all(legacy.join("work").join("levels")).unwrap();
        std::fs::create_dir_all(suite.join("rust")).unwrap();
        let deep = suite.join("rust");
        for beside in [Beside::Only(&suite), Beside::Above(&[deep.as_path()])] {
            let got = find_opfor(None, false, beside);
            assert!(got.is_err(), "{got:?}");
            let looked = got.unwrap_err().looked;
            assert!(
                looked
                    .iter()
                    .all(|p| !p.to_string_lossy().to_lowercase().contains(legacy_dir)),
                "{looked:?}"
            );
        }
        // with battlefield-opfor beside it, that one is found, never the legacy folder
        let bfo = root.join(BFO_DIR);
        std::fs::create_dir_all(bfo.join("engine")).unwrap();
        std::fs::create_dir_all(bfo.join("modules")).unwrap();
        assert_eq!(find_opfor(None, false, Beside::Only(&suite)).unwrap(), bfo);
        // given explicitly (--root), a legacy game\ layout is still read
        let named = find_opfor(Some(&legacy.to_string_lossy()), false, Beside::Only(&suite)).unwrap();
        assert_eq!(named, legacy);
        assert_eq!(work_dir(&legacy), legacy.join("work"));
        // a battlefield-opfor tree that is not the registered install keeps its own work folder
        assert_eq!(work_dir(&bfo), bfo.join("work"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Round BFO-DATA1: a game install is a root (its own game folder), and its prepared levels never go inside it.
    #[test]
    fn a_game_install_is_a_root_and_is_never_written() {
        let root = std::env::temp_dir().join(format!("bc2-gamefs-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let install = root.join("Battlefield Bad Company 2");
        std::fs::create_dir_all(install.join("Dist")).unwrap();
        std::fs::write(install.join("BFBC2Game.exe"), b"").unwrap();
        assert!(is_root(&install));
        assert_eq!(game_dir(&install), install);
        let w = work_dir(&install);
        assert!(!w.starts_with(&install), "{}", w.display());
        assert!(w.ends_with("bfbc2"), "{}", w.display());
        assert_eq!(prepared_source_name(&install), "bfbc2");
        assert_eq!(prepared_source_name(&root.join("Some Folder")), "some-folder");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_copy_is_found_by_its_executable_and_its_ledger() {
        let dir = std::env::temp_dir().join(format!("bc2-gamefs-game-{}", std::process::id()));
        let level = dir.join("Levels").join("MP_005");
        std::fs::create_dir_all(&level).unwrap();
        assert_eq!(Game::of_copy(&dir), None);
        std::fs::write(dir.join("BFBC2Game.exe"), b"").unwrap();
        assert_eq!(Game::of_copy(&dir), Some(Game::Bfbc2));
        assert_eq!(find_game(&level.join("x.fbrb")), None);
        std::fs::create_dir_all(ledger::default_root(&dir)).unwrap();
        assert_eq!(find_game(&level.join("x.fbrb")), Some(dir.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bfo_option_b_layout_resolves_engine_modules_and_cache_mft() {
        let root = std::env::temp_dir().join(format!("bc2-gamefs-bfo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let engine = root.join("engine");
        let bc1_lv = root
            .join("modules")
            .join("bfbc1")
            .join("levels")
            .join("mp_beachhead_day1");
        let cache = root.join("cache");
        std::fs::create_dir_all(engine.join("Dist").join("win32").join("levels")).unwrap();
        std::fs::create_dir_all(&bc1_lv).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(bc1_lv.join("level-00.fbrb"), b"bc1").unwrap();
        std::fs::write(cache.join("package.mft"), b"Name package\n").unwrap();

        assert!(is_bfo_layout(&root));
        assert_eq!(game_dir(&root), engine);
        assert_eq!(package_mft(&root), cache.join("package.mft"));
        assert_eq!(
            resolve_bundle_ref(&root, "package:levels/mp_beachhead_day1/level-00.fbrb"),
            Some(bc1_lv.join("level-00.fbrb"))
        );
        // round BFO-DATA1: a module's Dist layer serves `game:` before engine\Dist\win32
        let ons = root
            .join("modules")
            .join("onslaught")
            .join("dist")
            .join("levels")
            .join("ons_x");
        std::fs::create_dir_all(&ons).unwrap();
        std::fs::write(ons.join("level-00.fbrb"), b"ons").unwrap();
        assert_eq!(
            resolve_bundle_ref(&root, "game:levels/ons_x/level-00.fbrb"),
            Some(ons.join("level-00.fbrb"))
        );
        assert_eq!(
            resolve_bundle_ref(&root, "game:levels/mp_common/level-00.fbrb"),
            Some(
                engine
                    .join("Dist")
                    .join("win32")
                    .join("levels")
                    .join("mp_common")
                    .join("level-00.fbrb")
            )
        );
        let found = find_opfor(
            Some(root.to_str().unwrap()),
            false,
            Beside::Only(Path::new(r"Z:\nowhere\suite")),
        )
        .unwrap();
        assert_eq!(found, std::path::absolute(&root).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }
}
