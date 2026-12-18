//! The Level & bundle inspector (round AV-P18; `spec/transforms/levelcheck.md`): whether a **built or installed**
//! level - ours or DICE's, of any era - is wired into the game copy as the game needs it. The map editor's Problems
//! panel checks a project while it is edited ([`crate::validate`]) and `mapexport check` proves a stage against its
//! own record ([`crate::export::check`]); this reads what is in the game copy (or a stage laid over it) with no
//! record: the registration (`package.mft`, `bundleManifest`, the server copy, the menus' level list, the launcher's
//! `maps.ini`, the install ledger), every bundle the level loads and every reference across them, the level's own
//! shader databases, path data, AI flags, mode layer, minimap, sound and pictures, and the classes the PC executable
//! lacks. Each [`Finding`] has a severity (crash, broken, warning, info), what, where and how to fix it, in plain
//! words, and the crash sites OPFOR's host guards ([`era::guards`]). [`compare`] sets two reports side by side: our
//! level against DICE's stock one, or two builds.
//!
//! The editor's Asset Viewer shows a [`Report`] (`bc2-editor`'s `levelcheck_view`); `bfbc2 levelcheck --json`
//! prints the same findings for Setup's validate step and CI.

#![allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "entry names are compared lower case"
)]

pub mod era;
pub mod install;
pub mod rules;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use bc2_formats::dbx::edit::{EditDbx, NodeId, numbers_of};
use bc2_formats::fbrb;
use serde::{Deserialize, Serialize};

pub use install::Install;
use install::{Live, read_live};

use crate::export::KINDS;
use crate::write::LevelWriter;

/// The report's format version (the JSON's `version`).
pub const VERSION: u32 = 1;

/// How bad a finding is, for a modder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Worth knowing; nothing is wrong.
    Info,
    /// The level works, but something is missing or unlike DICE's (a black loading screen, no launcher entry).
    Warning,
    /// Part of the level does not work (no menu entry, bots that do not move, a dangling reference).
    Broken,
    /// The game crashes or hangs (at start-up, at the load, or on leaving the level).
    Crash,
}

impl Severity {
    /// The word the panel and the command line show.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Broken => "broken",
            Self::Crash => "crash",
        }
    }

    /// Every severity, worst first.
    pub const WORST_FIRST: [Self; 4] = [Self::Crash, Self::Broken, Self::Warning, Self::Info];
}

/// One rule broken, or one fact noted, on one level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// The rule's code (`LVCHK-REG-1`).
    pub code: String,
    /// How bad it is.
    pub severity: Severity,
    /// The rule's title.
    pub title: String,
    /// What was found, in plain words.
    pub what: String,
    /// Where: the file, bundle or partition.
    #[serde(rename = "where")]
    pub place: String,
    /// How to fix it.
    pub fix: String,
    /// The specification rules it rests on.
    pub spec: Vec<String>,
    /// The address the game stops at, when it crashes (`0x006EFCA4`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crash_at: Option<String>,
    /// The patch sites of OPFOR's host that guard the crash for the level's era (`lf.render.render_param_guard at 0x0098BD66
    /// (bfbc1)`): an unpatched game still crashes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guarded_by: Vec<String>,
}

/// One bundle the level has or loads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleRow {
    /// The level's bundle kind it serves (`level`, `terrain`, `ingame`, `loader`, `vo/en`, `startup`).
    pub kind: String,
    /// The bundle as `package.mft` names it (`package:levels/mp_001/level-00.fbrb`).
    pub name: String,
    /// Whether it is the level's own bundle (else a target it loads: a common or base level's bundle).
    pub own: bool,
    /// Whether the file is there.
    pub present: bool,
    /// The file's size in bytes.
    pub bytes: u64,
    /// Live entries.
    pub entries: usize,
    /// DBX partitions among them.
    pub partitions: usize,
    /// The decompressed payload in bytes.
    pub payload: u64,
    /// Entries and bytes by resource type (own bundles only).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub types: BTreeMap<String, (usize, u64)>,
}

/// What the inspector read about a level and what it found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// `levelcheck`.
    pub tool: String,
    /// [`VERSION`].
    pub version: u32,
    /// The level (`MP_001`).
    pub level: String,
    /// What was read ("the game copy", "the game copy with the stage").
    pub source: String,
    /// The level's era: `bfbc2`, `vietnam`, `bfbc1`, `onslaught`, `bf1943`.
    pub era: String,
    /// Whose level: `dice` (in DICE's own registry), `added` (not in it), `unknown` (no backup of DICE's registry).
    pub origin: String,
    /// The bundles: the level's own and those its blocks load.
    pub bundles: Vec<BundleRow>,
    /// The level's `package.mft` blocks, as lines.
    pub registration: Vec<Vec<String>>,
    /// The level's `bundleManifest` lines.
    pub manifest: Vec<String>,
    /// Facts the compare view sets side by side (`LevelData.HasAI` = `false`).
    pub facts: BTreeMap<String, String>,
    /// The findings, worst first.
    pub findings: Vec<Finding>,
    /// Findings by severity: crash, broken, warning, info.
    pub counts: [usize; 4],
}

impl Report {
    /// Whether the level can be played (no crash, nothing broken).
    #[must_use]
    pub fn ok(&self) -> bool {
        self.counts[0] == 0 && self.counts[1] == 0
    }

    /// The report as JSON (pretty, a line end after it).
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }
}

/// What the inspector is asked to do.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The server's game copy (a dedicated server's, or a second install), checked to register the level as the
    /// client does (`None`: the in-process host reads the client's own files).
    pub server: Option<Install>,
    /// The deep checks: every mesh the level reaches against its shader databases (reads the common bundles'
    /// partitions; a minute or more on a stock level).
    pub deep: bool,
}

// ------------------------------------------------------------------------------------------------ the findings

struct Out {
    era: String,
    findings: Vec<Finding>,
}

impl Out {
    fn add(&mut self, code: &str, what: impl Into<String>, place: impl Into<String>) {
        self.add_at(code, None, what, place);
    }

    fn add_at(&mut self, code: &str, severity: Option<Severity>, what: impl Into<String>, place: impl Into<String>) {
        let Some(r) = rules::rule(code) else { return };
        let severity = severity.unwrap_or(r.severity);
        let guarded_by = if severity == Severity::Crash {
            era::guards(r.spec, r.crash, &self.era)
        } else {
            Vec::new()
        };
        self.findings.push(Finding {
            code: code.to_owned(),
            severity,
            title: r.title.to_owned(),
            what: what.into(),
            place: place.into(),
            fix: r.fix.to_owned(),
            spec: r.spec.iter().map(|s| (*s).to_owned()).collect(),
            crash_at: (severity == Severity::Crash)
                .then_some(r.crash)
                .flatten()
                .map(|a| format!("0x{a:08X}")),
            guarded_by,
        });
    }
}

fn some(v: &[String], n: usize) -> String {
    let mut s = v.iter().take(n).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > n {
        let _ = write!(s, " and {} more", v.len() - n);
    }
    s
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// The level's era from its name and the common bundles its level block loads (BFBC2's own DLC commons `mp1_common`
/// and `mp2_common`, and its remakes `bc1_*`, are BFBC2's; a ported BFBC1 level is read through battlefield-opfor's
/// module, [`Install::routed`]).
#[must_use]
pub fn era_of(lv: &str, level_targets: &[String]) -> &'static str {
    let low = lv.to_ascii_lowercase();
    let t = level_targets.join(" ").to_ascii_lowercase();
    if t.contains("ww2_common") {
        "bf1943"
    } else if low.starts_with("ons_") || low.starts_with("opfor_ons_") {
        "onslaught"
    } else if t.contains("bfbc1") {
        "bfbc1"
    } else if t.contains("nam_common") || low.starts_with("nam_") {
        "vietnam"
    } else {
        "bfbc2"
    }
}

// ------------------------------------------------------------------------------------------------ partitions

/// What the inspector keeps of one parsed partition.
struct Part {
    /// Its entry name, lower case (`levels/mp_001.dbx`).
    name: String,
    /// Its instances' GUIDs, upper case.
    guids: HashSet<String>,
    /// Its instances' types (`Entity.LevelData`), with counts.
    types: BTreeMap<String, usize>,
    /// Its references: (`partition/GUID` or `GUID`, whether it is a placement's blueprint).
    refs: Vec<(String, bool)>,
}

fn part_of(name: &str, d: &EditDbx) -> Part {
    let mut guids = HashSet::new();
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    let mut refs = Vec::new();
    for e in d.instances() {
        guids.insert(lossy(d.attr(e, b"guid").unwrap_or_default()).to_ascii_uppercase());
        let t = lossy(d.attr(e, b"type").unwrap_or_default());
        let placement = t.ends_with("ReferenceObjectData");
        *types.entry(t).or_default() += 1;
        let bp = placement.then(|| d.child(e, b"Blueprint")).flatten();
        for x in d.walk(e) {
            if let Some(v) = d.attr(x, b"ref")
                && v != b"null"
            {
                refs.push((lossy(v), Some(x) == bp));
            }
        }
    }
    Part {
        name: name.to_owned(),
        guids,
        types,
        refs,
    }
}

fn int_field(d: &EditDbx, e: NodeId, f: &[u8]) -> Option<i64> {
    let (_, v) = numbers_of(d.raw(d.child(e, f)?))?;
    Some(i64::from(i32::from_be_bytes((*v.first()?).try_into().ok()?)))
}

fn bool_field(d: &EditDbx, e: NodeId, f: &[u8]) -> Option<bool> {
    d.raw(d.child(e, f)?).get(1).map(|b| *b != 0)
}

fn text_field(d: &EditDbx, e: NodeId, f: &[u8]) -> Option<String> {
    d.text(d.child(e, f)?).map(lossy)
}

fn ref_items(d: &EditDbx, e: NodeId, f: &[u8]) -> Vec<String> {
    let Some(a) = d.child(e, f) else { return Vec::new() };
    d.walk(a)
        .into_iter()
        .skip(1)
        .filter_map(|x| d.attr(x, b"ref").map(lossy))
        .collect()
}

// ------------------------------------------------------------------------------------------------ the inspection

/// Inspects level `lv` (any case) in `inst`.
#[must_use]
#[allow(
    clippy::too_many_lines,
    clippy::single_match_else,
    clippy::map_unwrap_or,
    reason = "the checks in the spec file's order, each named"
)]
pub fn inspect(inst: &Install, lv: &str, opts: &Options) -> Report {
    let low = lv.to_ascii_lowercase();
    let up = lv.to_ascii_uppercase();
    let mft = inst.mft();
    let blocks: Vec<(String, Vec<String>)> = mft.clone().unwrap_or_default();
    let prefix = format!("game:levels/{low}/");
    let mine: Vec<&(String, Vec<String>)> = blocks
        .iter()
        .filter(|(s, _)| s.to_ascii_lowercase().starts_with(&prefix))
        .collect();
    let block_of = |kind: &str| -> Option<&(String, Vec<String>)> {
        let want = format!("{prefix}{kind}-00.fbrb");
        mine.iter().copied().find(|(s, _)| s.eq_ignore_ascii_case(&want))
    };
    let level_targets = block_of("level").map_or_else(Vec::new, |b| b.1.clone());
    let era = inst
        .era
        .clone()
        .unwrap_or_else(|| era_of(&low, &level_targets).to_owned());
    let stock = inst.stock_sources();
    let origin = match &stock {
        Some(s) if s.contains(&format!("{prefix}level-00.fbrb")) => "dice",
        Some(_) => "added",
        None => "unknown",
    }
    .to_owned();
    let mut o = Out {
        era: era.clone(),
        findings: Vec::new(),
    };
    let mut facts: BTreeMap<String, String> = BTreeMap::new();
    facts.insert("era".into(), era.clone());
    facts.insert("origin".into(), origin.clone());
    let mft_place = inst.shown("Dist/win32/package.mft");
    let bm_place = inst.shown("Dist/win32/bundleManifest");

    // ---- registration
    if mft.is_none() {
        o.add(
            "LVCHK-REG-1",
            "The game copy has no package.mft: no level is registered.",
            &mft_place,
        );
    }
    let mut seen_sources: BTreeMap<String, usize> = BTreeMap::new();
    for (s, _) in &blocks {
        *seen_sources.entry(s.to_ascii_lowercase()).or_default() += 1;
    }
    let twice: Vec<String> = seen_sources
        .iter()
        .filter(|(s, n)| **n > 1 && s.starts_with(&prefix))
        .map(|(s, n)| format!("{s} ({n} times)"))
        .collect();
    if !twice.is_empty() {
        o.add(
            "LVCHK-REG-5",
            format!("Registered more than once: {}.", some(&twice, 6)),
            &mft_place,
        );
    }
    // a level folder nothing registers is not loadable (a leftover, or one not installed yet): one finding; a level
    // registered in part is the checksum crash
    let unregistered = mft.is_some() && mine.is_empty();
    if unregistered {
        o.add_at(
            "LVCHK-REG-1",
            Some(Severity::Broken),
            "package.mft registers none of the level's bundles: the game cannot load it (a folder left behind, or a level not installed yet).",
            &mft_place,
        );
    }
    for kind in KINDS {
        if mft.is_some() && !unregistered && block_of(kind).is_none() {
            o.add(
                "LVCHK-REG-1",
                format!("No block registers the level's {kind} bundle (game:levels/{low}/{kind}-00.fbrb)."),
                &mft_place,
            );
        }
    }
    let own_prefix = format!("levels/{low}/");
    let mut missing_targets = Vec::new();
    for (s, targets) in &mine {
        for t in targets {
            let own = t.to_ascii_lowercase().contains(&own_prefix);
            if !own && !inst.bundle(t).is_file() {
                missing_targets.push(format!("{t} (in {s})"));
            }
        }
    }
    if !missing_targets.is_empty() {
        o.add(
            "LVCHK-REG-2",
            format!(
                "{} target bundle(s) the level's blocks name are not in the game copy: {}.",
                missing_targets.len(),
                some(&missing_targets, 5)
            ),
            &mft_place,
        );
    }
    let manifest = inst.manifest();
    let mut manifest_lines = Vec::new();
    if let Some(lines) = &manifest {
        let names: HashSet<String> = lines
            .iter()
            .filter_map(|l| l.split('\t').next())
            .map(|n| n.trim().to_ascii_lowercase())
            .collect();
        manifest_lines = lines
            .iter()
            .filter(|l| l.to_ascii_lowercase().starts_with(&own_prefix))
            .cloned()
            .collect();
        let malformed: Vec<String> = manifest_lines
            .iter()
            .filter(|l| l.split('\t').count() != 3)
            .cloned()
            .collect();
        let absent: Vec<String> = KINDS
            .iter()
            .filter(|k| !names.contains(&format!("{own_prefix}{k}")))
            .map(|k| (*k).to_owned())
            .collect();
        if !absent.is_empty() {
            let (sev, why) = match origin.as_str() {
                "dice" => (
                    Severity::Info,
                    " DICE's own Package-only levels have none and load; a new level needs them (the 2026-11-06 \
                     ruling).",
                ),
                "added" if unregistered => (Severity::Info, " Nor does package.mft register it."),
                "added" => (
                    Severity::Crash,
                    " A new level without them crashes the server's level checksum.",
                ),
                _ => (
                    Severity::Warning,
                    " DICE's own Package-only levels have none; a new level needs them (no backup of DICE's \
                     registry here to tell which this is).",
                ),
            };
            o.add_at(
                "LVCHK-REG-3",
                Some(sev),
                format!("bundleManifest has no line for the level's {}.{why}", absent.join(", ")),
                &bm_place,
            );
        }
        if !malformed.is_empty() {
            o.add_at(
                "LVCHK-REG-3",
                Some(Severity::Broken),
                format!(
                    "bundleManifest lines without their three tab-separated fields: {}.",
                    some(&malformed, 4)
                ),
                &bm_place,
            );
        }
    } else if origin != "dice" {
        o.add_at(
            "LVCHK-REG-3",
            Some(Severity::Warning),
            "The game copy has no Dist\\win32\\bundleManifest.",
            &bm_place,
        );
    }
    match &opts.server {
        None => o.add_at(
            "LVCHK-REG-4",
            Some(Severity::Info),
            "No server copy given: the in-process host reads this copy's registration, so client and server agree. \
             Give the dedicated server's folder to check it too.",
            &mft_place,
        ),
        Some(srv) => {
            let sb = srv.mft().unwrap_or_default();
            let theirs: BTreeSet<(String, Vec<String>)> = sb
                .into_iter()
                .filter(|(s, _)| s.to_ascii_lowercase().starts_with(&prefix))
                .map(|(s, t)| {
                    (
                        s.to_ascii_lowercase(),
                        t.iter().map(|x| x.to_ascii_lowercase()).collect(),
                    )
                })
                .collect();
            let ours: BTreeSet<(String, Vec<String>)> = mine
                .iter()
                .map(|(s, t)| {
                    (
                        s.to_ascii_lowercase(),
                        t.iter().map(|x| x.to_ascii_lowercase()).collect(),
                    )
                })
                .collect();
            let only_client: Vec<String> = ours.difference(&theirs).map(|x| x.0.clone()).collect();
            let only_server: Vec<String> = theirs.difference(&ours).map(|x| x.0.clone()).collect();
            if !only_client.is_empty() || !only_server.is_empty() {
                o.add(
                    "LVCHK-REG-4",
                    format!(
                        "The server's package.mft registers the level differently: blocks only the client has (or \
                         with other targets): [{}]; only the server: [{}].",
                        some(&only_client, 4),
                        some(&only_server, 4)
                    ),
                    srv.shown("Dist/win32/package.mft"),
                );
            }
            let srv_lines: HashSet<String> = srv
                .manifest()
                .unwrap_or_default()
                .iter()
                .filter_map(|l| l.split('\t').next())
                .map(|n| n.trim().to_ascii_lowercase())
                .collect();
            let lacking: Vec<String> = KINDS
                .iter()
                .filter(|k| !srv_lines.contains(&format!("{own_prefix}{k}")))
                .filter(|k| {
                    manifest_lines
                        .iter()
                        .any(|l| l.to_ascii_lowercase().starts_with(&format!("{own_prefix}{k}\t")))
                })
                .map(|k| (*k).to_owned())
                .collect();
            if !lacking.is_empty() {
                o.add(
                    "LVCHK-REG-4",
                    format!(
                        "The server's bundleManifest lacks the client's lines for {}.",
                        lacking.join(", ")
                    ),
                    srv.shown("Dist/win32/bundleManifest"),
                );
            }
            let srv_missing: Vec<String> = KINDS
                .iter()
                .filter(|k| {
                    !["package", "game"]
                        .iter()
                        .any(|p| srv.bundle(&format!("{p}:levels/{low}/{k}-00.fbrb")).is_file())
                })
                .map(|k| (*k).to_owned())
                .collect();
            if !srv_missing.is_empty() && mft.is_some() {
                o.add(
                    "LVCHK-REG-4",
                    format!(
                        "The server copy lacks the level's {} bundle(s).",
                        srv_missing.join(", ")
                    ),
                    srv.root.display().to_string(),
                );
            }
        }
    }

    // ---- the bundles: the level's own, each kind, and every target they load
    let mut rows: Vec<BundleRow> = Vec::new();
    let mut parts: Vec<Part> = Vec::new();
    let mut level_part: Option<LevelWriter> = None;
    let mut databases: Vec<(u32, String, Vec<u8>)> = Vec::new(); // (Dx, file, bytes)
    let mut own_live_names: HashSet<String> = HashSet::new();
    let mut sectors: HashMap<String, Vec<u8>> = HashMap::new();
    let mut loaded: Vec<PathBuf> = Vec::new();
    let mut streamed = Vec::new();
    let mut foreign = Vec::new();
    let level_entry = format!("levels/{low}.dbx");
    for kind in KINDS {
        let own_names = [
            format!("package:levels/{low}/{kind}-00.fbrb"),
            format!("game:levels/{low}/{kind}-00.fbrb"),
        ];
        let targets: Vec<String> = block_of(kind).map_or_else(|| own_names.to_vec(), |b| b.1.clone());
        let mut any_own = false;
        for t in &targets {
            let p = inst.bundle(t);
            let own = t.to_ascii_lowercase().contains(&own_prefix);
            let present = p.is_file();
            any_own |= own && present;
            if present && loaded.contains(&p) {
                // two names of one file (battlefield-opfor routes Package and Dist to the module's): read once
                continue;
            }
            if present {
                loaded.push(p.clone());
            }
            let mut row = BundleRow {
                kind: kind.to_owned(),
                name: t.clone(),
                own,
                present,
                bytes: std::fs::metadata(&p).map_or(0, |m| m.len()),
                ..BundleRow::default()
            };
            if !present {
                rows.push(row);
                continue;
            }
            if !own {
                if let Ok(h) = fbrb::entries_path(&p) {
                    let live: Vec<&fbrb::Entry> = h.entries.iter().filter(|e| !e.is_deleted()).collect();
                    row.entries = live.len();
                    row.partitions = live
                        .iter()
                        .filter(|e| e.name.to_ascii_lowercase().ends_with(".dbx"))
                        .count();
                    row.payload = live.iter().map(|e| u64::from(e.size)).sum();
                }
                rows.push(row);
                continue;
            }
            match fbrb::extract_path_uncached(&p) {
                Err(e) => o.add(
                    "LVCHK-BND-2",
                    format!("The bundle does not open: {e}."),
                    inst.shown(&Install::bundle_rel(t)),
                ),
                Ok((h, data)) => {
                    let mut bad = Vec::new();
                    for (e, d) in h.entries.iter().zip(&data) {
                        if e.is_deleted() {
                            continue;
                        }
                        let name = e.name.to_ascii_lowercase();
                        row.entries += 1;
                        row.payload += d.len() as u64;
                        let ty = row.types.entry(e.type_name.clone()).or_default();
                        ty.0 += 1;
                        ty.1 += d.len() as u64;
                        if crate::export::is_streamed_wave(&name) {
                            streamed.push(e.name.clone());
                        }
                        if !own_live_names.insert(name.clone()) {
                            continue;
                        }
                        // the level's own databases (a level bundle also carries its mode variants' and a minimap's)
                        if let Some(file) = crate::shaders::database_file(&e.name, &e.type_name)
                            && name == format!("levels/{low}/shaders/{file}")
                        {
                            databases.push((dx_of(&e.type_name, &file), file, d.clone()));
                        }
                        if name.ends_with("/sectoroffsets.dbx") {
                            sectors.insert(name.clone(), d.clone());
                        }
                        if name.ends_with(".dbx") {
                            row.partitions += 1;
                            match EditDbx::parse(d) {
                                Ok(x) if x.has_partition() => {
                                    parts.push(part_of(&name, &x));
                                    if name == level_entry {
                                        level_part = LevelWriter::parse(d).ok();
                                    }
                                }
                                _ => bad.push(e.name.clone()),
                            }
                        }
                    }
                    if !bad.is_empty() {
                        o.add(
                            "LVCHK-BND-2",
                            format!("{} partition(s) do not parse: {}.", bad.len(), some(&bad, 5)),
                            inst.shown(&Install::bundle_rel(t)),
                        );
                    }
                    if row.payload >= u64::from(u32::MAX) {
                        o.add_at(
                            "LVCHK-BND-5",
                            Some(Severity::Crash),
                            format!(
                                "The payload is {} bytes: past what the format's offsets hold.",
                                row.payload
                            ),
                            inst.shown(&Install::bundle_rel(t)),
                        );
                    }
                }
            }
            rows.push(row);
        }
        let registered = block_of(kind).is_some();
        if !any_own && (registered || kind == "level") {
            o.add(
                "LVCHK-BND-1",
                format!(
                    "The level's own {kind} bundle is in neither Package\\levels\\{low}\\ nor Dist\\win32\\levels\\{low}\\{}.",
                    if registered { " but package.mft registers it" } else { "" }
                ),
                format!("Package\\levels\\{low}\\{kind}-00.fbrb"),
            );
        }
    }
    if !streamed.is_empty() {
        o.add(
            "LVCHK-BND-3",
            format!(
                "{} streamed wave entries in the level's bundles: {}.",
                streamed.len(),
                some(&streamed, 4)
            ),
            format!("Package\\levels\\{low}\\"),
        );
    }
    // the level partition's own sub-files (material grid, physics) under another level's name that is not one of
    // its mode variants (DICE's variants share their base's bundles and sub-files)
    let related = |other: &str| {
        let theirs = format!("game:levels/{other}/level-00.fbrb");
        level_targets
            .iter()
            .any(|t| t.to_ascii_lowercase().contains(&format!("levels/{other}/")))
            || blocks.iter().any(|(s, t)| {
                s.eq_ignore_ascii_case(&theirs) && t.iter().any(|x| x.to_ascii_lowercase().contains(&own_prefix))
            })
    };
    if let Some(p) = parts.iter().find(|p| p.name == level_entry) {
        let mut seen = BTreeSet::new();
        for (r, _) in &p.refs {
            let low_r = r.to_ascii_lowercase();
            if let Some(rest) = low_r.strip_prefix("levels/")
                && let Some((other, sub)) = rest.split_once('/')
                && other != low
                && !other.ends_with("_common")
                && ["materialgrid", "physics", "havok"].iter().any(|w| sub.contains(w))
                && !related(other)
                && let Some((part, _)) = low_r.rsplit_once('/')
                && seen.insert(part.to_owned())
            {
                foreign.push(part.to_owned());
            }
        }
    }
    if !foreign.is_empty() {
        o.add(
            "LVCHK-BND-4",
            format!(
                "The level partition uses sub-files under another level's name: {}.",
                some(&foreign, 5)
            ),
            format!("Package\\levels\\{low}\\level-00.fbrb"),
        );
    }
    // the voice-over blocks: their sources absent (as DICE's), their targets there (REG-2 above)
    let vo: Vec<String> = mine
        .iter()
        .filter(|(s, _)| s.to_ascii_lowercase().contains("/vo/"))
        .map(|(s, _)| s.clone())
        .collect();
    facts.insert("voice-over blocks".into(), vo.len().to_string());
    // the startup bundle is loaded at start-up, apart from the level's stack: a deleted marker in a level bundle does
    // not hide its partitions
    let startup = inst.startup();
    let (start_live, _) = inst.live(&startup);
    let (live, unread) = inst.live(&loaded);
    for (b, why) in &unread {
        o.add(
            "LVCHK-BND-2",
            format!("A bundle the level loads does not open: {why}."),
            b.display().to_string(),
        );
    }
    let summary: Vec<String> = rows
        .iter()
        .filter(|r| r.own && r.present)
        .map(|r| {
            format!(
                "{} {} ({} entries, {} partitions, {} bytes)",
                r.kind, r.name, r.entries, r.partitions, r.bytes
            )
        })
        .collect();
    o.add(
        "LVCHK-BND-5",
        format!(
            "Own bundles: {}. It loads {} bundle(s) in all, {} live entries.",
            if summary.is_empty() {
                "none".into()
            } else {
                summary.join("; ")
            },
            loaded.len(),
            live.len()
        ),
        format!("Package\\levels\\{low}\\"),
    );

    // ---- the level partition
    let ld = level_part.as_ref().and_then(|w| w.level_data().map(|e| (w, e)));
    match ld {
        None => o.add(
            "LVCHK-REF-1",
            if level_part.is_some() {
                format!("Levels/{up}.dbx has no LevelData.")
            } else {
                format!("The level bundle has no Levels/{up}.dbx partition (or it does not parse).")
            },
            format!("Package\\levels\\{low}\\level-00.fbrb"),
        ),
        Some((w, e)) => {
            let name = text_field(&w.d, e, b"Name").unwrap_or_default();
            facts.insert("LevelData.Name".into(), name.clone());
            if !name.eq_ignore_ascii_case(&format!("Levels/{up}")) {
                o.add_at(
                    "LVCHK-REF-1",
                    Some(Severity::Warning),
                    format!("LevelData.Name is {name:?}, not Levels/{up} as on DICE's levels."),
                    format!("Levels/{up}.dbx"),
                );
            }
        }
    }

    // ---- references
    let own_parts: HashMap<&str, &Part> = parts.iter().map(|p| (p.name.trim_end_matches(".dbx"), p)).collect();
    if let Some((w, e)) = ld {
        let own = w.guids().into_iter().collect::<HashSet<_>>();
        let mut bad = Vec::new();
        if let Some(objs) = w.d.child(e, b"Objects") {
            for (k, x) in w.d.children(objs).unwrap_or_default().iter().enumerate() {
                match w.d.attr(*x, b"ref") {
                    None | Some(b"null") => bad.push(format!("item {k} is null")),
                    Some(r) => {
                        let r = lossy(r).to_ascii_uppercase();
                        if !r.contains('/') && !own.contains(&r) {
                            bad.push(format!("item {k} names {r}, which is not in the partition"));
                        }
                    }
                }
            }
        }
        if !bad.is_empty() {
            o.add(
                "LVCHK-REF-2",
                format!(
                    "{} LevelData.Objects item(s) do not name an instance: {}.",
                    bad.len(),
                    some(&bad, 4)
                ),
                format!("Levels/{up}.dbx"),
            );
        }
    }
    let mut local_bad = Vec::new();
    let mut wanted: BTreeMap<String, Vec<(String, String, bool)>> = BTreeMap::new(); // partition -> (guid, from, bp)
    let mut others = 0usize;
    for p in &parts {
        // another level's partitions in the bundle (DICE ships a base's mode variants together) are that level's
        if owner_level(&p.name).is_some_and(|x| x != low && !x.ends_with("_common")) {
            others += 1;
            continue;
        }
        for (r, bp) in &p.refs {
            match r.rsplit_once('/') {
                Some((part, guid)) => wanted.entry(part.to_ascii_lowercase()).or_default().push((
                    guid.to_ascii_uppercase(),
                    p.name.clone(),
                    *bp,
                )),
                None => {
                    if !p.guids.contains(&r.to_ascii_uppercase()) {
                        local_bad.push(format!("{}: {r}", p.name));
                    }
                }
            }
        }
    }
    facts.insert("other levels' partitions in the bundles".into(), others.to_string());
    if !local_bad.is_empty() {
        o.add(
            "LVCHK-REF-3",
            format!(
                "{} local reference(s) name no instance: {}.",
                local_bad.len(),
                some(&local_bad, 5)
            ),
            format!("Package\\levels\\{low}\\"),
        );
    }
    let mut found_parts: HashMap<String, Part> = HashMap::new();
    let need: Vec<String> = wanted
        .keys()
        .filter(|p| !own_parts.contains_key(p.as_str()))
        .map(|p| format!("{p}.dbx"))
        .filter(|n| live.contains_key(n) || start_live.contains_key(n))
        .collect();
    let (in_stack, in_startup): (Vec<String>, Vec<String>) = need.iter().cloned().partition(|n| live.contains_key(n));
    let read: Vec<(String, Option<Vec<u8>>)> = in_stack
        .iter()
        .cloned()
        .zip(read_live(&live, &in_stack))
        .chain(in_startup.iter().cloned().zip(read_live(&start_live, &in_startup)))
        .collect();
    for (n, d) in read {
        if let Some(d) = d
            && let Ok(x) = EditDbx::parse(&d)
        {
            found_parts.insert(n.trim_end_matches(".dbx").to_owned(), part_of(&n, &x));
        }
    }
    let mut no_partition: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut no_instance = Vec::new();
    let mut blueprint_bad = Vec::new();
    for (part, refs) in &wanted {
        let have = own_parts.get(part.as_str()).copied().or_else(|| found_parts.get(part));
        match have {
            None => {
                let froms: BTreeSet<&String> = refs.iter().map(|r| &r.1).collect();
                no_partition.insert(part.clone(), froms.into_iter().cloned().collect());
                for (g, from, bp) in refs {
                    if *bp {
                        blueprint_bad.push(format!("{from} -> {part}/{g}"));
                    }
                }
            }
            Some(p) => {
                for (g, from, bp) in refs {
                    if !p.guids.contains(g) {
                        no_instance.push(format!("{from} -> {part}/{g}"));
                        if *bp {
                            blueprint_bad.push(format!("{from} -> {part}/{g}"));
                        }
                    }
                }
            }
        }
    }
    let n_refs: usize = wanted.values().map(Vec::len).sum();
    facts.insert("cross-partition references".into(), n_refs.to_string());
    facts.insert("partitions referenced".into(), wanted.len().to_string());
    if !no_partition.is_empty() {
        // where the missing ones are: a bundle the level does not load, or none at all (DICE's editor-only ones)
        let shared = shared_index(inst);
        let mut elsewhere = Vec::new();
        let mut nowhere = Vec::new();
        for (part, froms) in &no_partition {
            match shared.get(&format!("{part}.dbx")) {
                Some(b) => elsewhere.push(format!("{part} (in {b}; named by {})", some(froms, 2))),
                None => nowhere.push(format!("{part} (named by {})", some(froms, 2))),
            }
        }
        if !elsewhere.is_empty() {
            o.add_at(
                "LVCHK-REF-4",
                (origin == "dice").then_some(Severity::Info),
                format!(
                    "{} partition(s) the level names are in bundles it does not load: {}.",
                    elsewhere.len(),
                    some(&elsewhere, 5)
                ),
                format!("game:levels/{low}/level-00.fbrb's block"),
            );
        }
        if !nowhere.is_empty() {
            o.add_at(
                "LVCHK-REF-4",
                Some(if origin == "dice" {
                    Severity::Info
                } else {
                    Severity::Warning
                }),
                format!(
                    "{} partition(s) the level names are in no bundle of the game copy (dangling; DICE's levels \
                     name a few editor-only ones): {}.",
                    nowhere.len(),
                    some(&nowhere, 6)
                ),
                format!("Package\\levels\\{low}\\"),
            );
        }
    }
    if !no_instance.is_empty() {
        o.add(
            "LVCHK-REF-5",
            format!(
                "{} reference(s) name an instance their partition lacks: {}.",
                no_instance.len(),
                some(&no_instance, 5)
            ),
            format!("Package\\levels\\{low}\\"),
        );
    }
    if !blueprint_bad.is_empty() {
        o.add(
            "LVCHK-REF-6",
            format!(
                "{} placed object(s) whose blueprint resolves nowhere: {}.",
                blueprint_bad.len(),
                some(&blueprint_bad, 5)
            ),
            format!("Levels/{up}.dbx"),
        );
    }

    // ---- the classes the PC game knows
    let mut unknown: BTreeMap<String, usize> = BTreeMap::new();
    let mut value_types: BTreeMap<String, usize> = BTreeMap::new();
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    for p in &parts {
        for (t, n) in &p.types {
            *types.entry(t.clone()).or_default() += n;
            match era::class_kind(t) {
                Some(era::ClassKind::DataClass) => {}
                Some(era::ClassKind::ValueType) => *value_types.entry(t.clone()).or_default() += n,
                _ => *unknown.entry(t.clone()).or_default() += n,
            }
        }
    }
    facts.insert("instance classes".into(), types.len().to_string());
    if !value_types.is_empty() {
        let v: Vec<String> = value_types.iter().map(|(t, n)| format!("{t} x{n}")).collect();
        o.add_at(
            "LVCHK-ERA-1",
            Some(Severity::Crash),
            format!(
                "Instances of classes the PC executable has only as value types (XBM34-0's census: the loader's \
                 createInstance fails on them): {}.",
                some(&v, 6)
            ),
            format!("Package\\levels\\{low}\\"),
        );
    }
    if !unknown.is_empty() {
        let v: Vec<String> = unknown.iter().map(|(t, n)| format!("{t} x{n}")).collect();
        o.add(
            "LVCHK-ERA-1",
            format!(
                "Instances of classes BFBC2Game.exe does not register as data classes: {}.",
                some(&v, 6)
            ),
            format!("Package\\levels\\{low}\\"),
        );
    }

    // ---- the description, the level list, the pictures, the launcher, the ledger
    let desc_name = format!("levels/{low}_description.dbx");
    let mut name_key = None;
    let mut mode_key = String::new();
    match start_live.get(&desc_name) {
        None => o.add(
            "LVCHK-MENU-1",
            format!("No Levels/{up}_description.dbx in the startup bundle."),
            inst.shown("Package/async/startup-00.fbrb"),
        ),
        Some(_) => {
            let d = read_live(&start_live, std::slice::from_ref(&desc_name)).pop().flatten();
            if let Some(x) = d.as_deref().and_then(|d| EditDbx::parse(d).ok())
                && let Some(a) = x.of_type(b".LevelDescriptionAsset").first().copied()
                && let Some(c) = x.child(a, b"Description")
            {
                name_key = text_field(&x, c, b"Name");
                let gm = x
                    .child(c, b"GameMode")
                    .and_then(|g| x.attr(g, b"ref"))
                    .map(lossy)
                    .unwrap_or_default();
                facts.insert("description.GameMode".into(), gm.clone());
                facts.insert("description.Name".into(), name_key.clone().unwrap_or_default());
                mode_key = gm.split('/').nth(1).unwrap_or_default().to_ascii_lowercase();
                let resolves = gm.rsplit_once('/').is_some_and(|(p, _)| {
                    let n = format!("{}.dbx", p.to_ascii_lowercase());
                    start_live.contains_key(&n) || live.contains_key(&n)
                });
                if gm.is_empty() || gm == "null" || !resolves {
                    o.add(
                        "LVCHK-MENU-3",
                        format!("The description's GameMode is {gm:?}: no bundle the menus read has that partition."),
                        format!("Levels/{up}_description.dbx"),
                    );
                }
            } else {
                o.add_at(
                    "LVCHK-MENU-1",
                    Some(Severity::Broken),
                    "The description partition does not parse or has no LevelDescriptionAsset.",
                    format!("Levels/{up}_description.dbx"),
                );
            }
        }
    }
    let list = read_live(&start_live, &["levellistquery.dbx".to_owned()])
        .pop()
        .flatten();
    let items: HashSet<String> = list
        .as_deref()
        .and_then(|d| EditDbx::parse(d).ok())
        .map(|x| {
            x.instances()
                .into_iter()
                .filter_map(|i| x.child(i, b"Results"))
                .flat_map(|r| x.children(r).unwrap_or_default().to_vec())
                .filter_map(|c| x.text(c).map(|t| lossy(t).to_ascii_lowercase()))
                .collect()
        })
        .unwrap_or_default();
    let lacking: Vec<String> = [format!("{low}.dbx"), format!("{low}_description.dbx")]
        .into_iter()
        .filter(|i| !items.contains(i))
        .collect();
    let launcher = std::fs::read_to_string(inst.file("maps.ini")).is_ok_and(|t| {
        t.lines().any(|l| {
            l.split_once('=')
                .is_some_and(|(_, v)| v.trim().eq_ignore_ascii_case(&format!("levels/{low}")))
        })
    });
    if !lacking.is_empty() {
        o.add_at(
            "LVCHK-MENU-2",
            (launcher || unregistered).then_some(Severity::Warning),
            format!(
                "LevelListQuery lacks {}{}.",
                lacking.join(" and "),
                if launcher {
                    " (OPFOR's launcher lists it: only the game's own menus do not)"
                } else {
                    ""
                }
            ),
            inst.shown("Package/async/startup-00.fbrb"),
        );
    }
    let (awards, _) = inst.live(&inst.awards());
    let pic_key = name_key
        .as_deref()
        .and_then(|k| k.to_ascii_lowercase().strip_suffix("_name").map(str::to_owned))
        .unwrap_or_else(|| low.clone());
    let pictures = [
        format!("awards/images/loadingscreens/{pic_key}.res"),
        format!("awards/images/levels/{low}.res"),
    ];
    let no_pic: Vec<String> = pictures.iter().filter(|p| !awards.contains_key(*p)).cloned().collect();
    if !no_pic.is_empty() && !inst.awards().is_empty() {
        o.add(
            "LVCHK-MENU-4",
            format!("Not in the on-demand awards bundle: {}.", no_pic.join(", ")),
            inst.shown("Package/async/ondemand_awards-00.fbrb"),
        );
    }
    let maps = inst.file("maps.ini");
    if let Ok(t) = std::fs::read_to_string(&maps)
        && MP_MODES.contains(&mode_key.as_str())
    {
        let want = format!("levels/{low}");
        let listed = t.lines().any(|l| {
            l.split_once('=')
                .is_some_and(|(k, v)| !k.trim().eq_ignore_ascii_case("name") && v.trim().eq_ignore_ascii_case(&want))
        });
        facts.insert("maps.ini".into(), listed.to_string());
        if !listed {
            o.add(
                "LVCHK-MENU-5",
                format!("maps.ini names no mode as Levels/{up}."),
                inst.shown("maps.ini"),
            );
        }
    }
    let ledger_root = bc2_gamefs::ledger::default_root(&inst.root);
    if ledger_root.is_dir() {
        let l = bc2_gamefs::ledger::Ledger::new(&inst.root);
        let mut owners = BTreeSet::new();
        for kind in KINDS {
            for top in ["Package", "Dist/win32"] {
                let rel = format!("{top}/levels/{low}/{kind}-00.fbrb");
                if inst.file(&rel).is_file()
                    && let Ok(h) = l.holders(&rel)
                {
                    owners.extend(h);
                }
            }
        }
        let shown: Vec<String> = owners.into_iter().collect();
        facts.insert("ledger owners".into(), shown.join(", "));
        if shown.is_empty() && origin == "added" {
            o.add_at(
                "LVCHK-MENU-6",
                Some(Severity::Warning),
                "The install ledger records none of the level's bundles.",
                ledger_root.display().to_string(),
            );
        } else if !shown.is_empty() {
            o.add(
                "LVCHK-MENU-6",
                format!("Installed by: {}.", shown.join(", ")),
                ledger_root.display().to_string(),
            );
        }
    }

    // ---- shaders
    let mut db_files: Vec<String> = databases.iter().map(|(dx, f, _)| format!("{f} (Dx{dx})")).collect();
    db_files.sort();
    db_files.dedup();
    facts.insert("shader databases".into(), db_files.join(", "));
    for dx in [9u32, 10, 11] {
        if !databases.iter().any(|(d, _, _)| *d == dx) {
            o.add(
                "LVCHK-SHD-1",
                format!(
                    "The level has no Dx{dx} shader database (levels/{low}/shaders/dx{dx}_single.res): the game on Dx{dx} draws nothing of it."
                ),
                format!("Package\\levels\\{low}\\level-00.fbrb"),
            );
        }
    }
    for (dx, file, data) in &databases {
        let partless = partless_entries(*dx, file, data);
        match partless {
            Err(why) => o.add_at(
                "LVCHK-SHD-2",
                Some(Severity::Crash),
                format!("{file} does not open: {why}."),
                format!("levels/{low}/shaders/{file}"),
            ),
            Ok(v) if !v.is_empty() => o.add(
                "LVCHK-SHD-2",
                format!("{} mesh entries without mesh-part names: {}.", v.len(), some(&v, 4)),
                format!("levels/{low}/shaders/{file}"),
            ),
            Ok(_) => {}
        }
    }
    if opts.deep {
        let start: Vec<String> = parts.iter().map(|p| p.name.clone()).collect();
        let mut get = |names: &[String]| -> crate::export::Result<Vec<Option<Vec<u8>>>> { Ok(read_live(&live, names)) };
        if let Ok(reached) = crate::shaders::reach(start, &mut get, &crate::shaders::Memo::new()) {
            facts.insert("meshes reached".into(), reached.len().to_string());
            for (dx, file, data) in &databases {
                if let Ok(v) = crate::shaders::uncovered(data, &format!("dx{dx}_{file}"), &reached) {
                    facts.insert(format!("meshes without entries in {file}"), v.len().to_string());
                    if !v.is_empty() {
                        o.add_at(
                            "LVCHK-SHD-3",
                            Some(if origin == "dice" {
                                Severity::Info
                            } else {
                                Severity::Warning
                            }),
                            format!(
                                "{} of the {} meshes the level reaches have no entry: {}.",
                                v.len(),
                                reached.len(),
                                some(&v, 5)
                            ),
                            format!("levels/{low}/shaders/{file}"),
                        );
                    }
                }
            }
        }
    }

    // ---- AI, path data, the aerial height map
    let mut spawns: Vec<[f32; 3]> = Vec::new();
    if let Some((w, e)) = ld {
        let has_ai = bool_field(&w.d, e, b"HasAI");
        let flying = bool_field(&w.d, e, b"HasFlyingAI");
        let types = ref_items(&w.d, e, b"PathfindingTypes");
        let shown = |b: Option<bool>| b.map_or_else(|| "absent".to_owned(), |v| v.to_string());
        facts.insert("LevelData.HasAI".into(), shown(has_ai));
        facts.insert("LevelData.HasFlyingAI".into(), shown(flying));
        facts.insert("LevelData.PathfindingTypes".into(), types.len().to_string());
        for t in ["SoldierSpawnEntityData", "AlternateSpawnEntityData"] {
            for s in w.d.of_type(format!(".{t}").as_bytes()) {
                if let Some(rows) = w.transform_at(s) {
                    spawns.push(rows[3]);
                }
            }
        }
        let live_types: Vec<String> = types.iter().filter(|r| r.as_str() != "null").cloned().collect();
        if has_ai == Some(true) && live_types.is_empty() {
            o.add(
                "LVCHK-AI-1",
                "HasAI is set and PathfindingTypes is empty: the game's AI starts with no path data.",
                format!("Levels/{up}.dbx"),
            );
        }
        let mut kinds = Vec::new();
        for r in &live_types {
            let setting = resolve(r, &live).or_else(|| resolve(r, &start_live));
            let out_name = setting.and_then(|(d, i)| text_field(&d, i, b"OutputName"));
            // DICE's settings partitions (`AI/Pathfinding/Infantry`, `.../Vehicles`) write OutputName Infantry and
            // Vehicle (HPD-USE-1): the partition's name tells when it is not in a bundle read here
            let by_name = || {
                let part = r.rsplit_once('/').map_or(r.as_str(), |x| x.0).to_ascii_lowercase();
                match part.rsplit('/').next().unwrap_or_default() {
                    "infantry" => "Infantry".to_owned(),
                    "vehicles" | "vehicle" => "Vehicle".to_owned(),
                    _ => r.clone(),
                }
            };
            kinds.push(out_name.unwrap_or_else(by_name));
        }
        facts.insert("path data types".into(), kinds.join(", "));
        if !live_types.is_empty() && has_ai != Some(true) {
            o.add_at(
                "LVCHK-AI-1",
                Some(Severity::Info),
                format!(
                    "PathfindingTypes names {} but HasAI is not set: only a bot host that ignores HasAI uses it.",
                    kinds.join(", ")
                ),
                format!("Levels/{up}.dbx"),
            );
        }
        let ai_dir = format!("Output/win32/ai/levels/{low}");
        let mut on_disk: Vec<String> = std::fs::read_dir(inst.file(&ai_dir))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().join("pathdata.hpd").is_file())
            .map(|e| e.file_name().to_string_lossy().to_ascii_lowercase())
            .collect();
        on_disk.sort();
        facts.insert("path data files".into(), on_disk.join(", "));
        let mut check: Vec<String> = kinds.iter().map(|k| k.to_ascii_lowercase()).collect();
        for k in &on_disk {
            if !check.contains(k) {
                check.push(k.clone());
            }
        }
        for k in &check {
            let rel = format!("{ai_dir}/{k}/pathdata.hpd");
            let named = kinds.iter().any(|x| x.eq_ignore_ascii_case(k));
            let Ok(bytes) = std::fs::read(inst.file(&rel)) else {
                if named {
                    o.add(
                        "LVCHK-AI-2",
                        format!("No path data for the {k} type."),
                        inst.shown(&rel),
                    );
                }
                continue;
            };
            path_data(&mut o, &mut facts, inst, &rel, &bytes, k, &low, &up, &sectors, &spawns);
        }
        if flying == Some(true) {
            let rel = format!("Output/win32/levels/{low}/AerialHeightmap.res");
            if !inst.file(&rel).is_file() {
                o.add(
                    "LVCHK-AI-6",
                    "HasFlyingAI is set and the level has no aerial height map.",
                    inst.shown(&rel),
                );
            }
        }
        // the minimap
        match w.d.child(e, b"MinimapSettings") {
            None => o.add(
                "LVCHK-MAP-1",
                "LevelData has no MinimapSettings.",
                format!("Levels/{up}.dbx"),
            ),
            Some(m) => {
                let refs: Vec<String> =
                    w.d.walk(m)
                        .into_iter()
                        .filter_map(|x| w.d.attr(x, b"ref").map(lossy))
                        .filter(|r| r != "null")
                        .collect();
                facts.insert("minimap references".into(), refs.len().to_string());
            }
        }
        // sound
        let ambient = ref_items(&w.d, e, b"AmbientSounds")
            .iter()
            .filter(|r| r.as_str() != "null")
            .count();
        let states = ref_items(&w.d, e, b"SoundStates")
            .iter()
            .filter(|r| r.as_str() != "null")
            .count();
        let lines =
            w.d.child(e, b"VoiceOverLines")
                .and_then(|v| w.d.children(v))
                .map_or(0, <[u32]>::len);
        facts.insert(
            "sound".into(),
            format!("{ambient} ambient, {states} states, {lines} voice-over lines"),
        );
        o.add(
            "LVCHK-SND-1",
            format!(
                "{} voice-over block(s) registered; LevelData names {ambient} ambient sound(s), {states} sound \
                 state(s) and {lines} voice-over line(s).",
                vo.len()
            ),
            format!("Levels/{up}.dbx"),
        );
        // the mode layer
        mode_layer(&mut o, &mut facts, w, &mode_key, &up);
    }

    // ---- the guarded crash sites, named
    let guarded: Vec<String> = o
        .findings
        .iter()
        .filter(|f| !f.guarded_by.is_empty())
        .map(|f| format!("{} ({})", f.code, f.guarded_by.join("; ")))
        .collect();
    if !guarded.is_empty() {
        o.add(
            "LVCHK-ERA-2",
            format!(
                "OPFOR's host guards these crashes for the {era} era: {}.",
                some(&guarded, 6)
            ),
            "spec\\engine\\patch_sites".to_owned(),
        );
    }

    let mut findings = o.findings;
    if unregistered {
        // the game never loads a level nothing registers: what would crash it is broken until it is registered
        for f in findings.iter_mut().filter(|f| f.severity == Severity::Crash) {
            f.severity = Severity::Broken;
            f.crash_at = None;
            f.guarded_by.clear();
            f.what
                .push_str(" (the level is not registered, so the game never loads it yet)");
        }
    }
    findings.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| rule_order(&a.code).cmp(&rule_order(&b.code)))
    });
    let mut counts = [0usize; 4];
    for f in &findings {
        let k = match f.severity {
            Severity::Crash => 0,
            Severity::Broken => 1,
            Severity::Warning => 2,
            Severity::Info => 3,
        };
        if let Some(c) = counts.get_mut(k) {
            *c += 1;
        }
    }
    Report {
        tool: "levelcheck".into(),
        version: VERSION,
        level: up,
        source: inst.label.clone(),
        era,
        origin,
        bundles: rows,
        registration: mine
            .iter()
            .map(|(s, t)| {
                let mut v = vec![format!("BundleSource {s}")];
                v.extend(t.iter().map(|x| format!("BundleTarget {x}")));
                v
            })
            .collect(),
        manifest: manifest_lines,
        facts,
        findings,
        counts,
    }
}

/// The level a partition belongs to by its name (`levels/mp_001.dbx`, `levels/mp_001/x.dbx`: `mp_001`).
fn owner_level(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("levels/")?;
    Some(match rest.split_once('/') {
        Some((lv, _)) => lv,
        None => rest.strip_suffix(".dbx").unwrap_or(rest),
    })
}

fn rule_order(code: &str) -> usize {
    rules::RULES.iter().position(|r| r.code == code).unwrap_or(usize::MAX)
}

/// A reference (`partition/GUID`) read: the partition parsed and the instance's node.
fn resolve(r: &str, live: &Live) -> Option<(EditDbx, NodeId)> {
    let (part, guid) = r.rsplit_once('/')?;
    let n = format!("{}.dbx", part.to_ascii_lowercase());
    let d = read_live(live, std::slice::from_ref(&n)).pop().flatten()?;
    let x = EditDbx::parse(&d).ok()?;
    let i = x.instance(guid.as_bytes(), <[u8]>::to_ascii_uppercase)?;
    Some((x, i))
}

/// The partitions of every shared bundle of the copy (the `_common` folders' and the `async` ones): name -> the
/// bundle (`Package\async\x-00.fbrb`), the first found.
fn shared_index(inst: &Install) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut dirs = vec![inst.root.clone()];
    let mut files = Vec::new();
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("fbrb"))
                && let Ok(rel) = p.strip_prefix(&inst.root)
            {
                let rel = rel.display().to_string();
                let l = rel.to_ascii_lowercase().replace('\\', "/");
                if l.contains("_common/") || l.contains("async/") {
                    files.push((rel, p));
                }
            }
        }
    }
    files.sort();
    for (rel, p) in files {
        if let Ok(h) = fbrb::entries_path(&p) {
            for e in h.entries.iter().filter(|x| !x.is_deleted()) {
                out.entry(e.name.to_ascii_lowercase()).or_insert_with(|| rel.clone());
            }
        }
    }
    out
}

/// A database's Direct3D version: its resource type's (`Dx9ShaderDatabase`), else its name's, else 10.
fn dx_of(type_name: &str, file: &str) -> u32 {
    let t = type_name.to_ascii_lowercase();
    if t.starts_with("dx11") {
        11
    } else if t.starts_with("dx10") {
        10
    } else if t.starts_with("dx9") {
        9
    } else {
        bc2_formats::shaderdb::open::dx_in_name(file).unwrap_or(10)
    }
}

/// The mesh entries of a database without mesh-part names for their mesh (SHDB-MRG-2).
fn partless_entries(dx: u32, file: &str, data: &[u8]) -> Result<Vec<String>, String> {
    use bc2_formats::shaderdb::merge::{entry_mesh, named_mesh};
    use bc2_formats::shaderdb::{open, query};
    let o = open::open(data, Some(if dx == 11 { 10 } else { dx }), None, file)?;
    if o.big_endian {
        return Err("it is an Xbox 360 database (big-endian): the PC renderer cannot read it".into());
    }
    let have: HashSet<Vec<u8>> = o.db.parts.iter().filter_map(|p| query::part_mesh(&p.name)).collect();
    let mut out: Vec<String> =
        o.db.entries
            .iter()
            .filter(|e| named_mesh(&e.name).is_some() && entry_mesh(&e.name, &have).is_none())
            .map(|e| lossy(&e.name))
            .collect();
    out.sort();
    Ok(out)
}

#[allow(clippy::too_many_arguments, reason = "the level's facts the path-data checks read")]
fn path_data(
    o: &mut Out,
    facts: &mut BTreeMap<String, String>,
    inst: &Install,
    rel: &str,
    bytes: &[u8],
    kind: &str,
    low: &str,
    up: &str,
    sectors: &HashMap<String, Vec<u8>>,
    spawns: &[[f32; 3]],
) {
    let hpd = match bc2_formats::hpd::parse(bytes) {
        Ok(h) => h,
        Err(e) => {
            o.add(
                "LVCHK-AI-3",
                format!("The {kind} path data does not read as Kynapse data: {e}."),
                inst.shown(rel),
            );
            return;
        }
    };
    let unsorted: Vec<String> = hpd
        .sectors
        .iter()
        .filter(|s| s.nodes.windows(2).any(|w| matches!(w, [a, b] if a.id > b.id)))
        .map(|s| format!("{:04X}", s.id))
        .collect();
    facts.insert(
        format!("path data {kind}"),
        format!(
            "{} sectors, {} nodes",
            hpd.sectors.len(),
            hpd.sectors.iter().map(|s| s.nodes.len()).sum::<usize>()
        ),
    );
    if !unsorted.is_empty() {
        o.add(
            "LVCHK-AI-3",
            format!(
                "{} sector(s) of the {kind} path data have unsorted nodes: {}.",
                unsorted.len(),
                some(&unsorted, 6)
            ),
            inst.shown(rel),
        );
    }
    // the offsets the file was built on: per sector floor(centre / 100) - its grid id, the most common
    let mut votes: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    for s in &hpd.sectors {
        let b = s.bounds.map(f64::from);
        let x = ((b[0] + b[1]) / 200.0).floor() as i64 - i64::from(s.id >> 8);
        let z = ((b[4] + b[5]) / 200.0).floor() as i64 - i64::from(s.id & 0xFF);
        *votes.entry((x, z)).or_default() += 1;
    }
    let built = votes.iter().max_by_key(|(_, n)| **n).map(|(k, _)| *k);
    let name = format!("levels/{low}/precomputed/{kind}/sectoroffsets.dbx");
    let asset = sectors.get(&name).and_then(|d| {
        let x = EditDbx::parse(d).ok()?;
        let i = x.instances().first().copied()?;
        Some((int_field(&x, i, b"XOffset")?, int_field(&x, i, b"ZOffset")?))
    });
    match (asset, built) {
        (None, Some(b)) if b != (0, 0) => o.add(
            "LVCHK-AI-4",
            format!(
                "No Levels/{up}/Precomputed/{kind}/SectorOffsets: the game uses offsets 0, 0 and the {kind} path data was \
                 built on {}, {}.",
                b.0, b.1
            ),
            format!("Package\\levels\\{low}\\level-00.fbrb"),
        ),
        (Some(a), Some(b)) if a != b => o.add(
            "LVCHK-AI-4",
            format!("SectorOffsets says {}, {}; the {kind} path data was built on {}, {}.", a.0, a.1, b.0, b.1),
            format!("Levels/{up}/Precomputed/{kind}/SectorOffsets"),
        ),
        _ => {}
    }
    if let Some(a) = asset {
        facts.insert(format!("SectorOffsets {kind}"), format!("{}, {}", a.0, a.1));
    }
    // the map's: the spawn points inside the file's sectors (in plan, with 50 m to spare); judged on the infantry file, a
    // vehicle file covering the drivable ground only
    if !spawns.is_empty() && !hpd.sectors.is_empty() {
        let inside = spawns
            .iter()
            .filter(|p| {
                hpd.sectors.iter().any(|s| {
                    let b = s.bounds;
                    p[0] >= b[0] - 50.0 && p[0] <= b[1] + 50.0 && p[2] >= b[4] - 50.0 && p[2] <= b[5] + 50.0
                })
            })
            .count();
        facts.insert(
            format!("spawns inside the {kind} path data"),
            format!("{inside} of {}", spawns.len()),
        );
        if inside * 2 < spawns.len() && kind.eq_ignore_ascii_case("infantry") {
            o.add(
                "LVCHK-AI-5",
                format!(
                    "Only {inside} of the level's {} spawn points are inside the {kind} path data's sectors: it looks \
                     like another map's.",
                    spawns.len()
                ),
                inst.shown(rel),
            );
        }
    }
}

/// The modes whose matches need a layer, by the description's `GameMode` folder.
const MP_MODES: [&str; 6] = [
    "conquest",
    "goldrush",
    "rush",
    "squadrush",
    "squaddeathmatch",
    "teamdeathmatch",
];

fn mode_layer(o: &mut Out, facts: &mut BTreeMap<String, String>, w: &LevelWriter, mode_key: &str, up: &str) {
    let sig = crate::modelayer::signature(w);
    let detected = crate::placement::detect_mode(w);
    facts.insert(
        "mode layer".into(),
        detected.map_or_else(|| "none".into(), |m| m.word().to_owned()),
    );
    facts.insert(
        "mode pieces".into(),
        format!(
            "{} spawns, {} flags, bases {}/{}, {} combat areas, {} teams, Rush stages {:?}",
            sig.spawns, sig.flags, sig.bases[0], sig.bases[1], sig.combat_areas, sig.teams, sig.stages
        ),
    );
    if !MP_MODES.contains(&mode_key) {
        return;
    }
    let place = format!("Levels/{up}.dbx");
    let core: Vec<&str> = ["HumanPlayerEntityData", "MissionEntityData", "AutoTeamEntityData"]
        .into_iter()
        .filter(|c| !sig.core.iter().any(|x| x == c))
        .collect();
    if detected.is_none() || !core.is_empty() {
        o.add(
            "LVCHK-MODE-1",
            format!(
                "The description makes it a {mode_key} level, and {}.",
                if detected.is_none() {
                    "the partition has no mode layer (no flags with tickets, M-COM stages or kill counters)".to_owned()
                } else {
                    format!("the layer has no {}", core.join(", "))
                }
            ),
            &place,
        );
    }
    let mut lacks = Vec::new();
    if sig.spawns == 0 {
        lacks.push("soldier spawns");
    }
    if sig.combat_areas == 0 {
        lacks.push("a combat area");
    }
    match mode_key {
        "conquest" if sig.flags == 0 => lacks.push("flags"),
        "goldrush" | "rush" | "squadrush" if sig.stages.is_empty() => lacks.push("M-COM stages"),
        _ => {}
    }
    if !lacks.is_empty() {
        o.add(
            "LVCHK-MODE-2",
            format!("The {mode_key} layer has no {}.", lacks.join(", ")),
            &place,
        );
    }
}

// ------------------------------------------------------------------------------------------------ compare

/// One difference between two levels' wiring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Difference {
    /// What differs (`registration: level block`, `fact: LevelData.HasAI`, `finding: LVCHK-REG-3`).
    pub what: String,
    /// The first level's side.
    pub a: String,
    /// The second level's side.
    pub b: String,
}

/// Two reports set side by side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparison {
    /// `levelcheck-compare`.
    pub tool: String,
    /// [`VERSION`].
    pub version: u32,
    /// The first level (and where it was read).
    pub a: String,
    /// The second level.
    pub b: String,
    /// The differences, registration first.
    pub differences: Vec<Difference>,
}

/// A registry name with the level's own name made `<lv>`, so two levels' blocks compare.
fn generic(s: &str, lv: &str) -> String {
    s.to_ascii_lowercase()
        .replace(&format!("levels/{}", lv.to_ascii_lowercase()), "levels/<lv>")
}

/// What differs between two levels' wiring: their registration (with each level's own name made `<lv>`), their own
/// bundles' entry counts and resource types, the facts, and the rules each breaks that the other does not.
#[must_use]
#[allow(clippy::too_many_lines, reason = "the comparisons in the report's order")]
pub fn compare(a: &Report, b: &Report) -> Comparison {
    let mut d = Vec::new();
    let reg = |r: &Report| -> BTreeMap<String, Vec<String>> {
        r.registration
            .iter()
            .filter_map(|blk| {
                let (head, rest) = blk.split_first()?;
                Some((
                    generic(head, &r.level),
                    rest.iter().map(|t| generic(t, &r.level)).collect(),
                ))
            })
            .collect()
    };
    let (ra, rb) = (reg(a), reg(b));
    let keys: BTreeSet<&String> = ra.keys().chain(rb.keys()).collect();
    for k in keys {
        let (x, y) = (ra.get(k), rb.get(k));
        if x != y {
            let show = |v: Option<&Vec<String>>| {
                v.map_or_else(
                    || "(no block)".into(),
                    |v| {
                        v.iter()
                            .map(|t| t.trim_start_matches("bundletarget "))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    },
                )
            };
            d.push(Difference {
                what: format!("registration: {}", k.trim_start_matches("bundlesource ")),
                a: show(x),
                b: show(y),
            });
        }
    }
    let ml = |r: &Report| -> BTreeSet<String> { r.manifest.iter().map(|l| generic(l, &r.level)).collect() };
    let (ma, mb) = (ml(a), ml(b));
    if ma != mb {
        d.push(Difference {
            what: "bundleManifest lines".into(),
            a: ma.into_iter().collect::<Vec<_>>().join(", "),
            b: mb.into_iter().collect::<Vec<_>>().join(", "),
        });
    }
    #[allow(clippy::items_after_statements, reason = "the compare's own helper, beside its use")]
    fn own(r: &Report) -> BTreeMap<String, &BundleRow> {
        r.bundles
            .iter()
            .filter(|x| x.own && x.present)
            .map(|x| (x.kind.clone(), x))
            .collect()
    }
    let (oa, ob) = (own(a), own(b));
    for kind in KINDS {
        let (x, y) = (oa.get(kind), ob.get(kind));
        let words = |r: Option<&&BundleRow>| {
            r.map_or_else(
                || "(none)".into(),
                |r| format!("{} entries, {} partitions", r.entries, r.partitions),
            )
        };
        if x.map(|r| (r.entries, r.partitions)) != y.map(|r| (r.entries, r.partitions)) {
            d.push(Difference {
                what: format!("{kind} bundle"),
                a: words(x),
                b: words(y),
            });
        }
        let ta: BTreeSet<&String> = x.map_or_default(|r| r.types.keys().collect());
        let tb: BTreeSet<&String> = y.map_or_default(|r| r.types.keys().collect());
        if ta != tb {
            d.push(Difference {
                what: format!("{kind} bundle resource types"),
                a: ta.difference(&tb).map(|s| s.as_str()).collect::<Vec<_>>().join(", "),
                b: tb.difference(&ta).map(|s| s.as_str()).collect::<Vec<_>>().join(", "),
            });
        }
    }
    let keys: BTreeSet<&String> = a.facts.keys().chain(b.facts.keys()).collect();
    for k in keys {
        let x = a.facts.get(k).map(|v| generic(v, &a.level));
        let y = b.facts.get(k).map(|v| generic(v, &b.level));
        if x != y {
            d.push(Difference {
                what: format!("fact: {k}"),
                a: x.unwrap_or_else(|| "(none)".into()),
                b: y.unwrap_or_else(|| "(none)".into()),
            });
        }
    }
    let codes = |r: &Report| -> BTreeMap<String, Severity> {
        let mut m = BTreeMap::new();
        for f in r.findings.iter().filter(|f| f.severity > Severity::Info) {
            let e = m.entry(f.code.clone()).or_insert(f.severity);
            *e = (*e).max(f.severity);
        }
        m
    };
    let (ca, cb) = (codes(a), codes(b));
    let keys: BTreeSet<&String> = ca.keys().chain(cb.keys()).collect();
    for k in keys {
        let (x, y) = (ca.get(k), cb.get(k));
        if x != y {
            let t = rules::rule(k).map_or("", |r| r.title);
            d.push(Difference {
                what: format!("finding: {k} ({t})"),
                a: x.map_or_else(|| "holds".into(), |s| s.word().to_owned()),
                b: y.map_or_else(|| "holds".into(), |s| s.word().to_owned()),
            });
        }
    }
    Comparison {
        tool: "levelcheck-compare".into(),
        version: VERSION,
        a: format!("{} ({})", a.level, a.source),
        b: format!("{} ({})", b.level, b.source),
        differences: d,
    }
}

/// The level a stage folder holds: its `stage\` (or its own) `<LV>_description.dbx`, else its `stage.json`'s
/// `level`.
#[must_use]
pub fn stage_level(dir: &Path) -> Option<String> {
    let stage = if dir.join("stage").is_dir() {
        dir.join("stage")
    } else {
        dir.to_path_buf()
    };
    for e in std::fs::read_dir(&stage).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if let Some(lv) = n.strip_suffix("_description.dbx") {
            return Some(lv.to_ascii_uppercase());
        }
    }
    let rec: serde_json::Value = serde_json::from_slice(&std::fs::read(stage.join("stage.json")).ok()?).ok()?;
    rec.get("level").and_then(|l| l.as_str()).map(str::to_ascii_uppercase)
}

/// The game folder a path names: the folder itself when it holds `BFBC2Game.exe` or `Dist\win32\package.mft`, else
/// its `game\` (Project OPFOR's checkout).
#[must_use]
pub fn game_folder(p: &Path) -> PathBuf {
    if p.join("Dist").join("win32").join("package.mft").is_file() || p.join("BFBC2Game.exe").is_file() {
        p.to_path_buf()
    } else {
        p.join("game")
    }
}

#[cfg(test)]
mod tests;
