//! The game copy as the inspector reads it (round AV-P18): its files, with an optional overlay of a built level that
//! is not installed yet (a map export's plan folder: `stage\` and `shared\`, or a stage folder with its
//! `stage.json`), its bundle registry (`package.mft`, `bundleManifest`), and the live entries of a stack of bundles.
//!
//! Read only: nothing here writes, and the overlay never touches the game copy.

#![allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "the names are made lower case first"
)]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use bc2_formats::fbrb::{self, Entry};

use crate::export::parse_mft;

/// A live entry of a stack of bundles: (the bundle file, the entry).
pub type Live = HashMap<String, (PathBuf, Entry)>;

/// A game copy (and an overlay over it) read by the inspector.
#[derive(Debug, Clone)]
pub struct Install {
    /// The game folder (the one holding `BFBC2Game.exe`, `Dist\win32` and `Package`).
    pub root: PathBuf,
    /// What the copy is called in the findings and the compare view ("the game copy", "the stage", "the server").
    pub label: String,
    /// Game-relative files (lower case, `/`) answered from somewhere else (the overlay).
    overlay: BTreeMap<String, PathBuf>,
    /// `package.mft` blocks a stage record adds (replacing a block of the same source).
    extra_blocks: Vec<(String, Vec<String>)>,
    /// `bundleManifest` lines a stage record adds.
    extra_lines: Vec<String>,
    /// The era every level read through it is (a battlefield-opfor module's), `None`: told by each level.
    pub era: Option<String>,
}

/// The game-relative key of a path: lower case, `/` separators, no leading `/`.
#[must_use]
pub fn key(rel: &str) -> String {
    rel.replace('\\', "/").trim_matches('/').to_ascii_lowercase()
}

impl Install {
    /// The game copy at `root`, as it is.
    #[must_use]
    pub fn open(root: &Path, label: &str) -> Self {
        Self {
            root: root.to_path_buf(),
            label: label.to_owned(),
            overlay: BTreeMap::new(),
            extra_blocks: Vec::new(),
            extra_lines: Vec::new(),
            era: None,
        }
    }

    /// The copy with a built level `lv` laid over it, as an install would leave it: `dir` is a map export's plan
    /// folder (its `stage\` bundles go to `Package\levels\<lv>\`, its `shared\` files to their places) or a stage
    /// folder (its bundles; its `stage.json`'s `mft_blocks` and `bundle_manifest` added to the registry).
    ///
    /// # Errors
    /// The folder does not read, or its `stage.json` is not JSON.
    pub fn with_stage(mut self, dir: &Path, lv: &str) -> std::io::Result<Self> {
        let low = lv.to_ascii_lowercase();
        let stage = if dir.join("stage").is_dir() {
            dir.join("stage")
        } else {
            dir.to_path_buf()
        };
        for e in std::fs::read_dir(&stage)?.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_ascii_lowercase();
            if p.is_file() && name.ends_with(".fbrb") {
                self.overlay.insert(format!("package/levels/{low}/{name}"), p);
            }
        }
        let vo = stage.join("vo");
        if vo.is_dir() {
            for e in std::fs::read_dir(&vo)?.flatten() {
                let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                if name.ends_with(".fbrb") {
                    self.overlay.insert(format!("package/levels/{low}/vo/{name}"), e.path());
                }
            }
        }
        let shared = dir.join("shared");
        for (file, rel) in [
            ("package.mft", "dist/win32/package.mft"),
            ("bundleManifest", "dist/win32/bundlemanifest"),
            ("startup-00.fbrb", "package/async/startup-00.fbrb"),
            ("ondemand_awards-00.fbrb", "package/async/ondemand_awards-00.fbrb"),
            ("overlay-00.fbrb", "dist/win32/overlay-00.fbrb"),
            ("maps.ini", "maps.ini"),
        ] {
            let p = shared.join(file);
            if p.is_file() {
                self.overlay.insert(rel.to_owned(), p);
            }
        }
        let rec = stage.join("stage.json");
        if rec.is_file() {
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&rec)?)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            for b in v.get("mft_blocks").and_then(|b| b.as_array()).into_iter().flatten() {
                let lines: Vec<&str> = b.as_array().into_iter().flatten().filter_map(|l| l.as_str()).collect();
                let text = lines.join("\n");
                self.extra_blocks.extend(parse_mft(&text));
            }
            for l in v
                .get("bundle_manifest")
                .and_then(|b| b.as_array())
                .into_iter()
                .flatten()
            {
                if let Some(s) = l.as_str() {
                    self.extra_lines.push(s.to_owned());
                }
            }
        }
        self.label = format!("{} with the stage", self.label);
        Ok(self)
    }

    /// battlefield-opfor's view of one era (`bfbc1`, `bfbc2`, `vietnam`, `bf1943`): its staged engine (`engine\`) with
    /// the era's merged registry (`cache\package-<era>.mft`, `cache\bundleManifest`, `cache\startup-00.fbrb`) and
    /// its module's folders routed over the engine's as the host's path router does (`modules\<era>\levels\<x>\`
    /// for `Package` and `Dist\win32` `levels\<x>\`, `modules\<era>\ai\` for `Output\win32\ai\`).
    #[must_use]
    pub fn routed(bfo: &Path, era: &str) -> Self {
        let mut me = Self::open(&bfo.join("engine"), &format!("battlefield-opfor's {era} module"));
        me.era = Some(era.to_owned());
        let module = bfo.join("modules").join(era);
        let mut files = Vec::new();
        let mut dirs = vec![module.join("levels"), module.join("ai")];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else {
                    files.push(p);
                }
            }
        }
        for p in files {
            let Ok(rel) = p.strip_prefix(&module) else { continue };
            let k = key(&rel.to_string_lossy());
            if let Some(rest) = k.strip_prefix("levels/") {
                me.overlay.insert(format!("package/levels/{rest}"), p.clone());
                me.overlay.insert(format!("dist/win32/levels/{rest}"), p);
            } else if let Some(rest) = k.strip_prefix("ai/") {
                me.overlay.insert(format!("output/win32/ai/{rest}"), p);
            }
        }
        let cache = bfo.join("cache");
        for (file, rel) in [
            (format!("package-{era}.mft"), "dist/win32/package.mft"),
            ("bundleManifest".to_owned(), "dist/win32/bundlemanifest"),
            ("startup-00.fbrb".to_owned(), "package/async/startup-00.fbrb"),
            ("overlay-00.fbrb".to_owned(), "dist/win32/overlay-00.fbrb"),
        ] {
            let p = cache.join(file);
            if p.is_file() {
                me.overlay.insert(rel.to_owned(), p);
            }
        }
        me
    }

    /// Whether anything is laid over the copy.
    #[must_use]
    pub fn has_overlay(&self) -> bool {
        !self.overlay.is_empty() || !self.extra_blocks.is_empty()
    }

    /// A game-relative file (`Dist/win32/package.mft`), from the overlay when it has it.
    #[must_use]
    pub fn file(&self, rel: &str) -> PathBuf {
        let k = key(rel);
        if let Some(p) = self.overlay.get(&k) {
            return p.clone();
        }
        rel.replace('\\', "/")
            .trim_matches('/')
            .split('/')
            .fold(self.root.clone(), |p, s| p.join(s))
    }

    /// A game-relative path shown in findings (`Package\levels\mp_001\level-00.fbrb`, or the stage's file).
    #[must_use]
    pub fn shown(&self, rel: &str) -> String {
        match self.overlay.get(&key(rel)) {
            Some(p) => format!("{} (the stage's {})", rel.replace('/', "\\"), file_name(p)),
            None => rel.replace('/', "\\"),
        }
    }

    /// A bundle as `package.mft` names it: `package:levels/x/level-00.fbrb` is `Package\...`, `game:...` (or no
    /// prefix) `Dist\win32\...`. Its game-relative path.
    #[must_use]
    pub fn bundle_rel(name: &str) -> String {
        match name.split_once(':') {
            Some(("package", r)) => format!("Package/{r}"),
            Some((_, r)) => format!("Dist/win32/{r}"),
            None => format!("Dist/win32/{name}"),
        }
    }

    /// A bundle as `package.mft` names it, as a file.
    #[must_use]
    pub fn bundle(&self, name: &str) -> PathBuf {
        self.file(&Self::bundle_rel(name))
    }

    /// `package.mft`'s blocks (`None`: the copy has none), with what an overlaid stage record adds.
    #[must_use]
    pub fn mft(&self) -> Option<Vec<(String, Vec<String>)>> {
        let text = std::fs::read(self.file("Dist/win32/package.mft")).ok();
        if text.is_none() && self.extra_blocks.is_empty() {
            return None;
        }
        let mut out = text.map_or_else(Vec::new, |t| parse_mft(&String::from_utf8_lossy(&t)));
        for (s, t) in &self.extra_blocks {
            out.retain(|(x, _)| !x.eq_ignore_ascii_case(s));
            out.push((s.clone(), t.clone()));
        }
        Some(out)
    }

    /// `bundleManifest`'s lines (`None`: the copy has none), with what an overlaid stage record adds.
    #[must_use]
    pub fn manifest(&self) -> Option<Vec<String>> {
        let text = std::fs::read(self.file("Dist/win32/bundleManifest")).ok();
        if text.is_none() && self.extra_lines.is_empty() {
            return None;
        }
        let mut out: Vec<String> = text.map_or_else(Vec::new, |t| {
            String::from_utf8_lossy(&t)
                .lines()
                .map(str::to_owned)
                .filter(|l| !l.trim().is_empty())
                .collect()
        });
        for l in &self.extra_lines {
            if !out.contains(l) {
                out.push(l.clone());
            }
        }
        Some(out)
    }

    /// DICE's own registry, when Project OPFOR backed it up before its first change (`package.mft.opfor-orig`):
    /// its sources, lower case.
    #[must_use]
    pub fn stock_sources(&self) -> Option<HashSet<String>> {
        let t = std::fs::read(self.root.join("Dist").join("win32").join("package.mft.opfor-orig")).ok()?;
        Some(
            parse_mft(&String::from_utf8_lossy(&t))
                .into_iter()
                .map(|(s, _)| s.to_ascii_lowercase())
                .collect(),
        )
    }

    /// The startup bundles (`Package\async`, then `Dist\win32\async`) that exist.
    #[must_use]
    pub fn startup(&self) -> Vec<PathBuf> {
        self.existing(&["package:async/startup-00.fbrb", "game:async/startup-00.fbrb"])
    }

    /// The on-demand awards bundles (the loading screens, the map-list pictures) that exist.
    #[must_use]
    pub fn awards(&self) -> Vec<PathBuf> {
        self.existing(&[
            "package:async/ondemand_awards-00.fbrb",
            "game:async/ondemand_awards-00.fbrb",
        ])
    }

    fn existing(&self, names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(|n| self.bundle(n)).filter(|p| p.is_file()).collect()
    }

    /// Every level of the copy (a folder of `Package\levels` or `Dist\win32\levels` with a `level-00.fbrb`; the
    /// shared `_common` folders left out), lower case, sorted; with the overlaid level.
    #[must_use]
    pub fn levels(&self) -> Vec<String> {
        let mut out = BTreeSet::new();
        for top in [
            self.root.join("Package").join("levels"),
            self.root.join("Dist").join("win32").join("levels"),
        ] {
            for e in std::fs::read_dir(&top).into_iter().flatten().flatten() {
                let n = e.file_name().to_string_lossy().to_ascii_lowercase();
                if e.path().join("level-00.fbrb").is_file() && !n.ends_with("_common") {
                    out.insert(n);
                }
            }
        }
        for k in self.overlay.keys() {
            if let Some(rest) = k.strip_prefix("package/levels/")
                && let Some((lv, f)) = rest.split_once('/')
                && f == "level-00.fbrb"
                && !lv.ends_with("_common")
            {
                out.insert(lv.to_owned());
            }
        }
        out.into_iter().collect()
    }

    /// The live entries of bundles in priority order (the first bundle's entry of a name wins; a deleted marker hides
    /// the name in the bundles after it), by lower-case name. Bundles that are missing are skipped; one that does not
    /// read is returned in the second list with why.
    #[must_use]
    pub fn live(&self, bundles: &[PathBuf]) -> (Live, Vec<(PathBuf, String)>) {
        let mut out = Live::new();
        let mut hidden = HashSet::new();
        let mut bad = Vec::new();
        for b in bundles.iter().filter(|b| b.is_file()) {
            let h = match fbrb::entries_path(b) {
                Ok(h) => h,
                Err(e) => {
                    bad.push((b.clone(), e.to_string()));
                    continue;
                }
            };
            for e in h.entries {
                let low = e.name.to_ascii_lowercase();
                if out.contains_key(&low) || hidden.contains(&low) {
                    continue;
                }
                if e.is_deleted() {
                    hidden.insert(low);
                } else {
                    out.insert(low, (b.clone(), e));
                }
            }
        }
        (out, bad)
    }
}

/// Reads entries of a live set, one pass per bundle: each name's bytes (`None`: not live, or its bundle did not
/// read), in the order asked.
#[must_use]
pub fn read_live(live: &Live, names: &[String]) -> Vec<Option<Vec<u8>>> {
    let mut by_bundle: BTreeMap<&PathBuf, Vec<(usize, &str)>> = BTreeMap::new();
    for (i, n) in names.iter().enumerate() {
        if let Some((b, e)) = live.get(n) {
            by_bundle.entry(b).or_default().push((i, e.name.as_str()));
        }
    }
    let mut out = vec![None; names.len()];
    for (b, items) in by_bundle {
        let want: Vec<&str> = items.iter().map(|x| x.1).collect();
        let Ok(data) = fbrb::read_path_uncached(b, &want) else {
            continue;
        };
        for ((i, _), d) in items.into_iter().zip(data) {
            if let Some(slot) = out.get_mut(i) {
                *slot = Some(d);
            }
        }
    }
    out
}

/// A path's file name, for the words.
#[must_use]
pub fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}
