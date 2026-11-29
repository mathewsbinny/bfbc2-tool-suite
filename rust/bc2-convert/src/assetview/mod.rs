//! The asset viewer's core (round AV-CORE, task ASSET-VIEWER): one viewer for every kind of asset, used by the map
//! editor's asset browser (its Asset preview's panels) and by `bfbc2 assetview` (the same panels' checks as JSON, for
//! AUD-CV2's batch audit).
//!
//! An asset is read from the game copy (by name, through the mesh viewer's index: [`load::from_index`]) or from a
//! file (a modder's own or a converted one: [`load::from_file`]); [`identify`] tells its kind from its bytes, and
//! [`panels_for`] the panels that kind has. Each panel ([`PanelId`], AUD-CV1's P1-P16) builds a [`Report`]: plain
//! facts, tables and the checks it makes visible, each check naming AUD-CV1's audit check (`MESH-1`, `TEX-2` ...)
//! and the spec rule it holds the asset to. A second source (the DICE PC twin, the decoded Xbox source, the stock
//! asset a mod replaces, or any other file) turns on the panels' compare checks; [`compare::summary`] is the
//! compare mode's side-by-side summary (P13's skeleton).
//!
//! Built in this round: P1 Geometry & LODs ([`geometry`]), P2 Textures by channel ([`texture`]) and P13's skeleton;
//! the other panels answer [`Report::planned`] (their registry task) until their rounds.

pub mod compare;
pub mod geometry;
pub mod load;
pub mod texture;

use serde_json::{Value, json};

/// The byte order an asset was written in: the platform it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// PC (little-endian).
    Pc,
    /// Xbox 360 or Battlefield 1943 (big-endian).
    Xbox,
}

impl Platform {
    /// The label shown.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pc => "PC (little-endian)",
            Self::Xbox => "Xbox 360 (big-endian)",
        }
    }

    /// The JSON key.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Pc => "pc",
            Self::Xbox => "xbox",
        }
    }
}

/// What an asset is (its resource type, told from its bytes and name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    /// One level of detail of a mesh (`<mesh>_lod<N>_data.res`, `MeshData`).
    Mesh,
    /// A mesh set (`<mesh>.res`: Rigid / Composite / Skinned / Tree): the LOD chain.
    MeshSet,
    /// A texture (`ITexture`).
    Texture,
    /// A DBX partition (`.dbx`): blueprints, sky, effects, water and every other asset's fields.
    Dbx,
    /// A sound (`Wave`).
    Sound,
    /// A Granny file: an animation or a skinned model's skeleton.
    Granny,
    /// A menu movie (APT / BIGF: `SwfMovie`).
    Movie,
    /// A level's bundle (`.fbrb`).
    Level,
    /// Anything the viewer does not tell yet.
    Unknown,
}

impl AssetKind {
    /// Every kind.
    pub const ALL: [Self; 9] = [
        Self::Mesh,
        Self::MeshSet,
        Self::Texture,
        Self::Dbx,
        Self::Sound,
        Self::Granny,
        Self::Movie,
        Self::Level,
        Self::Unknown,
    ];

    /// The label shown.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mesh => "Mesh (one level of detail)",
            Self::MeshSet => "Mesh set (the levels of detail)",
            Self::Texture => "Texture",
            Self::Dbx => "DBX asset (fields)",
            Self::Sound => "Sound",
            Self::Granny => "Animation or skeleton (Granny)",
            Self::Movie => "Menu movie (APT)",
            Self::Level => "Level bundle",
            Self::Unknown => "Unrecognised asset",
        }
    }

    /// The JSON key.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Mesh => "mesh",
            Self::MeshSet => "meshset",
            Self::Texture => "texture",
            Self::Dbx => "dbx",
            Self::Sound => "sound",
            Self::Granny => "granny",
            Self::Movie => "movie",
            Self::Level => "level",
            Self::Unknown => "unknown",
        }
    }
}

/// The viewer's panels: AUD-CV1's P1-P16 (`_rounds/aud-cv1/audit.json`, `missing_tools_as_viewer_panels`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelId {
    /// P1.
    Geometry,
    /// P2.
    Textures,
    /// P3.
    Materials,
    /// P4.
    Skeleton,
    /// P5.
    Collision,
    /// P6.
    Destruction,
    /// P7.
    Render,
    /// P8.
    Animation,
    /// P9.
    Sound,
    /// P10.
    Sky,
    /// P11.
    Vegetation,
    /// P12.
    Terrain,
    /// P13.
    Compare,
    /// P14.
    Effects,
    /// P15.
    Water,
    /// P16.
    Ui3d,
}

impl PanelId {
    /// Every panel, P1 to P16.
    pub const ALL: [Self; 16] = [
        Self::Geometry,
        Self::Textures,
        Self::Materials,
        Self::Skeleton,
        Self::Collision,
        Self::Destruction,
        Self::Render,
        Self::Animation,
        Self::Sound,
        Self::Sky,
        Self::Vegetation,
        Self::Terrain,
        Self::Compare,
        Self::Effects,
        Self::Water,
        Self::Ui3d,
    ];

    /// Its number, 1-16 (P1 ...).
    #[must_use]
    pub fn number(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).map_or(0, |i| i + 1)
    }

    /// `P1` ...
    #[must_use]
    pub fn code(self) -> String {
        format!("P{}", self.number())
    }

    /// The registry task that builds it (`AV-P1` ...).
    #[must_use]
    pub fn task(self) -> String {
        format!("AV-P{}", self.number())
    }

    /// The command line's name.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Geometry => "geometry",
            Self::Textures => "textures",
            Self::Materials => "materials",
            Self::Skeleton => "skeleton",
            Self::Collision => "collision",
            Self::Destruction => "destruction",
            Self::Render => "render",
            Self::Animation => "animation",
            Self::Sound => "sound",
            Self::Sky => "sky",
            Self::Vegetation => "vegetation",
            Self::Terrain => "terrain",
            Self::Compare => "compare",
            Self::Effects => "effects",
            Self::Water => "water",
            Self::Ui3d => "ui3d",
        }
    }

    /// The tab's title.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Geometry => "Geometry & LODs",
            Self::Textures => "Textures by channel",
            Self::Materials => "Materials",
            Self::Skeleton => "Skeleton & skin weights",
            Self::Collision => "Collision",
            Self::Destruction => "Destruction states",
            Self::Render => "Shader render Dx9 / 10 / 11",
            Self::Animation => "Animation",
            Self::Sound => "Sound",
            Self::Sky => "Sky / weather fields",
            Self::Vegetation => "Vegetation",
            Self::Terrain => "Terrain",
            Self::Compare => "Compare",
            Self::Effects => "Effects",
            Self::Water => "Water",
            Self::Ui3d => "UI 3D scenes",
        }
    }

    /// What the panel shows, in a sentence (its help).
    #[must_use]
    pub const fn about(self) -> &'static str {
        match self {
            Self::Geometry => {
                "The mesh's parts, triangle and vertex counts, each part's vertex layout and stride, the index \
                 buffer, the bounds and the chain of levels of detail - and whether they follow the game's rules."
            }
            Self::Textures => {
                "The texture's format (as the game uses it), size, mip levels and each colour channel on its own; \
                 normal maps as the game reads them."
            }
            Self::Materials => "Per part and per face: the damage material, the hit material and the shader per API.",
            Self::Skeleton => "Bones, bind pose, skin weights and each part's bone palette.",
            Self::Collision => "Havok collision shapes and their materials.",
            Self::Destruction => "Health states, composite parts and destroyed meshes.",
            Self::Render => "The asset drawn by the game's Dx9 / 10 / 11 shaders.",
            Self::Animation => "Clips, frames and tracks played on the skeleton; animation trees.",
            Self::Sound => "The sound decoded and played, its waveform and length.",
            Self::Sky => "Sky and weather fields side by side, colour swatches.",
            Self::Vegetation => "Tree mesh sets, billboards, undergrowth and instance counts per level.",
            Self::Terrain => "Height field, masks and decals.",
            Self::Compare => {
                "This asset beside its ground truth: DICE's PC copy, the Xbox source it was converted from, the \
                 stock asset a mod replaces, or any other file - with what differs."
            }
            Self::Effects => "Emitter fields and the emitter atlas.",
            Self::Water => "The water mesh and its fields.",
            Self::Ui3d => "The 3D scenes of the menus (Gunrack, the BFBC1 3D minimap).",
        }
    }

    /// Built in this round (the others answer [`Report::planned`]).
    #[must_use]
    pub const fn built(self) -> bool {
        matches!(self, Self::Geometry | Self::Textures | Self::Compare)
    }

    /// The panel a name names: `geometry`, `p1`, `P1`, `av-p1` ...
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let low = s.trim().to_lowercase();
        let num = low.strip_prefix("av-").unwrap_or(&low);
        if let Some(n) = num.strip_prefix('p').and_then(|n| n.parse::<usize>().ok()) {
            return Self::ALL.get(n.checked_sub(1)?).copied();
        }
        Self::ALL.iter().copied().find(|p| p.key() == low)
    }
}

/// The panels an asset of a kind has, in the tabs' order.
#[must_use]
pub fn panels_for(kind: AssetKind) -> Vec<PanelId> {
    use PanelId as P;
    match kind {
        AssetKind::Mesh | AssetKind::MeshSet => vec![
            P::Geometry,
            P::Materials,
            P::Skeleton,
            P::Collision,
            P::Destruction,
            P::Render,
            P::Compare,
        ],
        AssetKind::Texture => vec![P::Textures, P::Compare],
        AssetKind::Dbx => vec![P::Sky, P::Effects, P::Water, P::Destruction, P::Ui3d, P::Compare],
        AssetKind::Sound => vec![P::Sound, P::Compare],
        AssetKind::Granny => vec![P::Animation, P::Skeleton, P::Compare],
        AssetKind::Movie => vec![P::Ui3d, P::Compare],
        AssetKind::Level => vec![P::Terrain, P::Vegetation, P::Water, P::Sky, P::Compare],
        AssetKind::Unknown => vec![P::Compare],
    }
}

/// A RES-wrapped resource's payload (TEX-WRAP-1: the 64-byte `RES\x02` header of the async bundles).
#[must_use]
pub fn unwrap_res(b: &[u8]) -> &[u8] {
    crate::texqa::unwrap(b)
}

/// The kind and byte order of an asset, from its bytes (and its name for the ones its bytes do not tell).
#[must_use]
pub fn identify(name: &str, bytes: &[u8]) -> (AssetKind, Platform) {
    use bc2_formats::wave::{Source, read_wave};
    let ext = |e: &str| {
        std::path::Path::new(name)
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case(e))
    };
    if ext("fbrb") {
        return (AssetKind::Level, Platform::Pc);
    }
    if bc2_formats::dbx::is_binary(bytes) {
        return (AssetKind::Dbx, Platform::Pc);
    }
    if ext("dbx") || bytes.starts_with(b"<?xml") || bytes.starts_with(b"<partition") {
        return (AssetKind::Dbx, Platform::Pc);
    }
    let b = unwrap_res(bytes);
    if texture::is_pc_texture(b) {
        return (AssetKind::Texture, Platform::Pc);
    }
    if texture::is_xbox_texture(b) {
        return (AssetKind::Texture, Platform::Xbox);
    }
    if bc2_formats::meshdata::parse_mesh(b, false).is_ok() {
        return (AssetKind::Mesh, Platform::Pc);
    }
    if bc2_formats::meshdata::parse_mesh(b, true).is_ok() {
        return (AssetKind::Mesh, Platform::Xbox);
    }
    if b.get(..16) == Some(&bc2_formats::granny::MAGIC[..]) {
        return (AssetKind::Granny, Platform::Pc);
    }
    if b.get(..16) == Some(&bc2_formats::granny::MAGIC_BE[..]) {
        return (AssetKind::Granny, Platform::Xbox);
    }
    if b.starts_with(b"BIGF") || b.starts_with(b"Apt Data") || b.starts_with(b"Apt constant") {
        return (AssetKind::Movie, Platform::Pc);
    }
    if geometry::mesh_set_kind(b, false).is_some() {
        return (AssetKind::MeshSet, Platform::Pc);
    }
    if geometry::mesh_set_kind(b, true).is_some() {
        return (AssetKind::MeshSet, Platform::Xbox);
    }
    if read_wave(b, Source::Bfbc2Pc).is_ok() {
        return (AssetKind::Sound, Platform::Pc);
    }
    if read_wave(b, Source::Bfbc2Xbox).is_ok() {
        return (AssetKind::Sound, Platform::Xbox);
    }
    (AssetKind::Unknown, Platform::Pc)
}

/// A check's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Holds.
    Pass,
    /// Does not hold: the asset breaks the rule.
    Fail,
    /// Holds loosely, or something to look at.
    Warn,
    /// A measurement, not a pass / fail.
    Info,
    /// Could not be checked (what it needs is missing: said in the detail).
    NotRun,
}

impl State {
    /// The JSON key (and the label's word).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::NotRun => "not-run",
        }
    }

    /// Pass when `ok`, else fail.
    #[must_use]
    pub const fn of(ok: bool) -> Self {
        if ok { Self::Pass } else { Self::Fail }
    }
}

/// One check a panel makes visible.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// The viewer's id for it (`P1-STRIDE-DICE` ...): stable, what a batch audit keys on.
    pub id: &'static str,
    /// AUD-CV1's audit checks it answers (`MESH-3` ...).
    pub audit: &'static [&'static str],
    /// The spec rule it holds the asset to.
    pub rule: &'static str,
    /// What is checked, in plain words.
    pub label: &'static str,
    /// The answer.
    pub state: State,
    /// What was found (numbers, the first offenders, or why it did not run).
    pub detail: String,
    /// What it means and what to do about a failure.
    pub help: &'static str,
}

impl Check {
    /// Its JSON object.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "audit": self.audit,
            "rule": self.rule,
            "label": self.label,
            "state": self.state.key(),
            "detail": self.detail,
        })
    }
}

/// One fact a panel shows (label, value, help).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    /// The label.
    pub label: &'static str,
    /// The value, as shown.
    pub value: String,
    /// What it is.
    pub help: &'static str,
}

/// A table a panel shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Table {
    /// Its title.
    pub title: &'static str,
    /// The column headers.
    pub columns: Vec<&'static str>,
    /// The rows, each as many cells as columns.
    pub rows: Vec<Vec<String>>,
    /// What it shows.
    pub help: &'static str,
}

impl Table {
    /// Its JSON object.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({ "title": self.title, "columns": self.columns, "rows": self.rows })
    }
}

/// What one panel answers for an asset.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The panel.
    pub panel: PanelId,
    /// The asset's name (as the game copy spells it, or the file's path).
    pub asset: String,
    /// Its kind.
    pub kind: AssetKind,
    /// Its byte order.
    pub platform: Platform,
    /// The second source compared with, when there is one.
    pub against: Option<String>,
    /// The facts.
    pub facts: Vec<Fact>,
    /// The tables.
    pub tables: Vec<Table>,
    /// The checks.
    pub checks: Vec<Check>,
    /// Why the panel could not read the asset (then it has no facts).
    pub error: Option<String>,
}

impl Report {
    /// An empty report of a panel for an asset.
    #[must_use]
    pub fn new(panel: PanelId, src: &Source) -> Self {
        Self {
            panel,
            asset: src.name.clone(),
            kind: src.kind,
            platform: src.platform,
            against: None,
            facts: Vec::new(),
            tables: Vec::new(),
            checks: Vec::new(),
            error: None,
        }
    }

    /// A panel not built yet: one not-run check naming its registry task.
    #[must_use]
    pub fn planned(panel: PanelId, src: &Source) -> Self {
        let mut r = Self::new(panel, src);
        r.checks.push(Check {
            id: "PANEL-PLANNED",
            audit: &[],
            rule: "",
            label: "This panel is planned",
            state: State::NotRun,
            detail: format!(
                "{} ({}) comes in a later round: {}",
                panel.title(),
                panel.task(),
                panel.about()
            ),
            help: "The asset viewer's panels are built one round at a time (tasks AV-P1 .. AV-P16).",
        });
        r
    }

    /// A fact.
    pub fn fact(&mut self, label: &'static str, value: impl Into<String>, help: &'static str) {
        self.facts.push(Fact {
            label,
            value: value.into(),
            help,
        });
    }

    /// The value of a fact by its label.
    #[must_use]
    pub fn fact_value(&self, label: &str) -> Option<&str> {
        self.facts.iter().find(|f| f.label == label).map(|f| f.value.as_str())
    }

    /// The check of an id.
    #[must_use]
    pub fn check(&self, id: &str) -> Option<&Check> {
        self.checks.iter().find(|c| c.id == id)
    }

    /// Checks by answer: (pass, fail, warn, info, not run).
    #[must_use]
    pub fn counts(&self) -> [usize; 5] {
        let mut n = [0; 5];
        for c in &self.checks {
            let k = match c.state {
                State::Pass => 0,
                State::Fail => 1,
                State::Warn => 2,
                State::Info => 3,
                State::NotRun => 4,
            };
            if let Some(v) = n.get_mut(k) {
                *v += 1;
            }
        }
        n
    }

    /// No check failed and the asset read.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.error.is_none() && self.checks.iter().all(|c| c.state != State::Fail)
    }

    /// Its JSON object (`bfbc2 assetview --json`).
    #[must_use]
    pub fn to_json(&self) -> Value {
        let [pass, fail, warn, info, not_run] = self.counts();
        json!({
            "panel": self.panel.key(),
            "code": self.panel.code(),
            "title": self.panel.title(),
            "built": self.panel.built(),
            "asset": self.asset,
            "kind": self.kind.key(),
            "platform": self.platform.key(),
            "against": self.against,
            "error": self.error,
            "counts": { "pass": pass, "fail": fail, "warn": warn, "info": info, "not_run": not_run },
            "facts": self.facts.iter().map(|f| json!({ "label": f.label, "value": f.value })).collect::<Vec<_>>(),
            "tables": self.tables.iter().map(Table::to_json).collect::<Vec<_>>(),
            "checks": self.checks.iter().map(Check::to_json).collect::<Vec<_>>(),
        })
    }
}

/// Where a source came from (what it is as ground truth).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// The game copy's bundles, by name.
    GameCopy,
    /// A file on disk.
    File(std::path::PathBuf),
}

/// One asset read for the viewer: its bytes and what its panels need beside them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Its name (the game copy's, or the file's path).
    pub name: String,
    /// Where it came from.
    pub origin: Origin,
    /// Its bytes (a RES wrapper removed).
    pub bytes: Vec<u8>,
    /// Its kind.
    pub kind: AssetKind,
    /// Its byte order.
    pub platform: Platform,
    /// A mesh's vertex layouts: (mesh part name lower case, its layout record body: SHDB-LAY-1), from the shader
    /// database (the game copy's index, or a database file given).
    pub layouts: Vec<(String, Vec<u8>)>,
    /// A mesh's mesh set (`<mesh>.res`) when found; a mesh set's LOD-0 `MeshData` (its kind's word).
    pub companion: Option<Vec<u8>>,
    /// Notes from loading (what was not found).
    pub notes: Vec<String>,
}

impl Source {
    /// A source from bytes (its kind told by [`identify`]).
    #[must_use]
    pub fn from_bytes(name: &str, origin: Origin, bytes: Vec<u8>) -> Self {
        let bytes = if unwrap_res(&bytes).len() == bytes.len() {
            bytes
        } else {
            unwrap_res(&bytes).to_vec()
        };
        let (kind, platform) = identify(name, &bytes);
        Self {
            name: name.to_owned(),
            origin,
            bytes,
            kind,
            platform,
            layouts: Vec::new(),
            companion: None,
            notes: Vec::new(),
        }
    }

    /// The vertex layout of a mesh part (by its name, any case).
    #[must_use]
    pub fn layout(&self, part: &str) -> Option<&[u8]> {
        let low = part.to_lowercase();
        self.layouts.iter().find(|(k, _)| *k == low).map(|(_, v)| v.as_slice())
    }
}

/// One panel's report for a source, compared with `against` where the panel compares.
#[must_use]
pub fn report(panel: PanelId, src: &Source, against: Option<&Source>) -> Report {
    match panel {
        PanelId::Geometry if matches!(src.kind, AssetKind::Mesh | AssetKind::MeshSet) => geometry::report(src, against),
        PanelId::Textures if src.kind == AssetKind::Texture => texture::report(src, against),
        PanelId::Compare => compare::report(src, against),
        p if p.built() => {
            let mut r = Report::new(p, src);
            r.error = Some(format!(
                "{} reads {}; this asset is a {} - open it in its own panels",
                p.title(),
                match p {
                    PanelId::Geometry => "meshes and mesh sets",
                    _ => "textures",
                },
                src.kind.label().to_lowercase()
            ));
            r
        }
        p => Report::planned(p, src),
    }
}

/// Every panel of the source's kind.
#[must_use]
pub fn reports(src: &Source, against: Option<&Source>) -> Vec<Report> {
    panels_for(src.kind)
        .into_iter()
        .map(|p| report(p, src, against))
        .collect()
}

/// `bfbc2 assetview --json`'s document: the asset, the second source and each panel's report.
#[must_use]
pub fn document(src: &Source, against: Option<&Source>, reports: &[Report]) -> Value {
    let side = |s: &Source| {
        json!({
            "name": s.name,
            "kind": s.kind.key(),
            "kind_label": s.kind.label(),
            "platform": s.platform.key(),
            "bytes": s.bytes.len(),
            "notes": s.notes,
        })
    };
    json!({
        "tool": "bfbc2 assetview",
        "asset": side(src),
        "against": against.map(side),
        "panels": reports.iter().map(Report::to_json).collect::<Vec<_>>(),
        "ok": reports.iter().all(Report::ok),
    })
}

/// A count with thousands separated (`12,345`).
#[must_use]
pub fn digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn panels_parse_by_key_code_and_task() {
        assert_eq!(PanelId::parse("geometry"), Some(PanelId::Geometry));
        assert_eq!(PanelId::parse("P2"), Some(PanelId::Textures));
        assert_eq!(PanelId::parse("av-p13"), Some(PanelId::Compare));
        assert_eq!(PanelId::parse("p16"), Some(PanelId::Ui3d));
        assert_eq!(PanelId::parse("p17"), None);
        assert_eq!(PanelId::parse("p0"), None);
        for p in PanelId::ALL {
            assert_eq!(PanelId::parse(p.key()), Some(p));
            assert_eq!(PanelId::parse(&p.code()), Some(p));
        }
        assert_eq!(PanelId::Ui3d.task(), "AV-P16");
    }

    #[test]
    fn every_kind_has_the_compare_panel() {
        for k in AssetKind::ALL {
            assert!(panels_for(k).contains(&PanelId::Compare), "{k:?}");
        }
    }

    #[test]
    fn unknown_bytes_are_unknown_and_planned_panels_say_their_task() {
        let s = Source::from_bytes("x.res", Origin::GameCopy, vec![1, 2, 3]);
        assert_eq!(s.kind, AssetKind::Unknown);
        let r = report(PanelId::Sound, &s, None);
        assert_eq!(r.checks.len(), 1);
        assert_eq!(r.checks[0].state, State::NotRun);
        assert!(r.checks[0].detail.contains("AV-P9"));
        let r = report(PanelId::Geometry, &s, None);
        assert!(r.error.is_some());
        assert!(!r.ok());
    }

    #[test]
    fn digits_group_by_thousands() {
        assert_eq!(digits(0), "0");
        assert_eq!(digits(999), "999");
        assert_eq!(digits(1000), "1,000");
        assert_eq!(digits(1_234_567), "1,234,567");
    }
}
