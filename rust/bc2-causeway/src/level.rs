//! A prepared BFBC2 level read for causeway, in Frostbite's own frame (Y up, metres), with no causeway types: the
//! placed objects and static-group members with their causeway object references, every blueprint's collision
//! pieces tagged with the destructible part and health state that shows them, the terrain height field, the water
//! mesh, ladders, vehicle spawners with their seats, spawns and objectives.
//!
//! Inputs, all read only, from a level NavKit's prepare unpacked (`work\levels\<lv>` of Project OPFOR, the shared
//! bundles in `work\navkit\common`):
//!
//! | what | where | reader |
//! |---|---|---|
//! | placed objects, group members, flags | `objects.json`, `group_instances.json` | NavKit's `levelobjects` output |
//! | object references | the level partition's `ReferenceObjectData.Enumeration`, the group assets' `Enums` | here |
//! | collision | each blueprint's `*_Havok.res` | `bc2_scene::collision`, `bc2_navbuild::hulls` |
//! | parts and states | the blueprint's `PartComponentData` / `HealthStateData` (DSTR-STATE-1..3) | here |
//! | terrain, water | `terrain\...\<name>.Heightfield-000.res`, `<name>.Water.Mesh.res` | `bc2_formats` |
//! | ladders | `ladders.json` | NavKit's `ladders` output |
//! | vehicle spawners, seats, exits | the level partition's `VehicleSpawnEntityData`, the vehicle blueprints' entry and exit components | here |
//! | spawns, objectives | the level partition (BOTM-PTS-1) | `bc2_navbuild::botmeasure` |
//!
//! Nothing is written: unlike `bc2_navbuild::inputs::level_terrain`, a missing terrain unpack is reported, not made.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use bc2_navbuild::hulls::{self, KIND_CONVEX};
use bc2_navbuild::pyjson::{self, Value};
use rayon::prelude::*;
use regex::Regex;

/// A triangle, world or asset space, Frostbite axes.
pub type Tri = [[f64; 3]; 3];

/// A reading error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// A result of this module.
pub type Result<T> = std::result::Result<T, Error>;

fn err(s: impl Into<String>) -> Error {
    Error(s.into())
}

/// The rigid-body names the AI sees (`bc2_navbuild::sampler::level::BODIES`).
pub const BODIES: &[u8] = b"hc";

/// Object reference flag: a static-group member (its `Enums` entry); the run time sets it for channel 0x23 type
/// 0x13 messages (docs/07, 7.1).
pub const REF_GROUP_MEMBER: u32 = 0x4000_0000;
/// Object reference flag: a placed object whose `Enumeration` is 0 (no static cull slot), referenced by its ordinal
/// among the level's `ReferenceObjectData` placements instead.
pub const REF_BY_ORDINAL: u32 = 0x8000_0000;

/// `ReferenceObjectData` flags as NavKit's `levelobjects` writes them: (`ForbidPathfinding`,
/// `ExcludeFromPathfinding`, `AllowPathdataSeeds`, dynamic, `DisablePathfinding`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "the blueprint's own flags")]
pub struct Flags {
    /// `ForbidPathfinding`.
    pub forbid: bool,
    /// `ExcludeFromPathfinding`.
    pub exclude: bool,
    /// `AllowPathdataSeeds`.
    pub allow_seeds: bool,
    /// A dynamic (physics) object.
    pub dynamic: bool,
    /// `DisablePathfinding` (`PdtNever`, `PdtWhenAlive`, ...).
    pub disable: String,
}

/// A placed object or a static-group member.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// Blueprint, lower case (`objects/buildings/house_01_10x8/house_01_10x8`).
    pub bp: String,
    /// Its matrix, Frostbite rows (right, up, forward, translation).
    pub m: [f64; 16],
    /// causeway's object reference: `Enumeration`, or with [`REF_GROUP_MEMBER`] / [`REF_BY_ORDINAL`].
    pub object_ref: u32,
    /// Its blueprint's flags (`None` when the blueprint has none).
    pub flags: Option<Flags>,
}

/// A destructible part: a `PartComponentData` (its ordinal is its index in [`Blueprint::parts`]).
#[derive(Debug, Clone, PartialEq)]
pub struct PartDef {
    /// Its `Name`, lower case.
    pub name: String,
    /// Its health states, healthiest first (DSTR-STATE-3): (`Health`, `MeshName` lower case).
    pub states: Vec<(f32, String)>,
}

/// One collision piece of a blueprint, in the asset's space.
#[derive(Debug, Clone, PartialEq)]
pub struct BpPiece {
    /// Body letter (`h`, `c`, `e`, ...).
    pub body: u8,
    /// A convex piece (its part is unknown: always static).
    pub convex: bool,
    /// The (part ordinal, state rank) whose state shows it; `None` for a piece no state names.
    pub part: Option<(u16, u8)>,
    /// Its triangles.
    pub tris: Vec<Tri>,
}

/// What causeway needs of a blueprint.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Blueprint {
    /// Collision pieces (every body letter).
    pub pieces: Vec<BpPiece>,
    /// Destructible parts, in the object's `Components` order (depth first): the part index the game numbers
    /// (docs/07, 7.1: 0x71EB50).
    pub parts: Vec<PartDef>,
    /// The ruin part (named `ruin*`), if any.
    pub ruin: Option<u16>,
    /// `DestroyRuinPartPercentage`.
    pub collapse_pct: u8,
    /// No collision asset was found.
    pub no_collision: bool,
    /// The collision packfile was refused by the Rust reader (`hulls::asset_bodies`).
    pub refused: bool,
}

impl Blueprint {
    /// Whether the blueprint has destructible parts.
    #[must_use]
    pub fn destructible(&self) -> bool {
        !self.parts.is_empty()
    }
}

/// A ladder (`ladders.json`): its blueprint and box.
#[derive(Debug, Clone, PartialEq)]
pub struct Ladder {
    /// Blueprint.
    pub bp: String,
    /// Box minimum.
    pub lo: [f64; 3],
    /// Box maximum.
    pub hi: [f64; 3],
}

/// A seat of a vehicle blueprint, in the vehicle's frame.
#[derive(Debug, Clone, PartialEq)]
pub struct SeatDef {
    /// `EntryOrderNumber`.
    pub order: u8,
    /// The entry component's position.
    pub entry: [f64; 3],
    /// `EntryRadius`.
    pub radius: f64,
    /// `IsAllowedToExitInAir`.
    pub exit_in_air: bool,
}

/// A vehicle blueprint's seats and exit points.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct VehicleDef {
    /// Seats in component order.
    pub seats: Vec<SeatDef>,
    /// `VehicleExitPointComponentData` positions.
    pub exits: Vec<[f64; 3]>,
    /// The blueprint's partition was found.
    pub found: bool,
}

/// A `VehicleSpawnEntityData`.
#[derive(Debug, Clone, PartialEq)]
pub struct VehicleSpawner {
    /// Its `Name`.
    pub name: String,
    /// Its matrix.
    pub m: [f64; 16],
    /// Team (0 neutral, 1, 2).
    pub team: u8,
    /// The vehicle blueprint (lower case), the first of `Vehicles` or `Vehicle`.
    pub vehicle: String,
    /// How many vehicle entries it lists.
    pub vehicles_listed: usize,
}

/// A spawn or objective point.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// Team (0 neutral or unknown, 1, 2).
    pub team: u8,
    /// Position.
    pub pos: [f64; 3],
    /// Heading matrix, when known.
    pub m: Option<[f64; 16]>,
}

/// NavKit's `navkit.json`: the sampling box and height range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// (minX, minZ, maxX, maxZ).
    pub bx: [f64; 4],
    /// (bottom, top).
    pub y: [f64; 2],
}

/// A prepared level, read.
#[derive(Debug, Clone, Default)]
pub struct Level {
    /// Level name, lower case.
    pub name: String,
    /// The level partition's name as the bundle spells it (`MP_005`).
    pub partition: String,
    /// Placed objects then static-group members.
    pub objects: Vec<Placed>,
    /// How many of [`Level::objects`] are placed objects (the rest are group members).
    pub placed_count: usize,
    /// Blueprints by name.
    pub blueprints: BTreeMap<String, Blueprint>,
    /// Terrain.
    pub terrain: Option<bc2_formats::terrain::Heightfield>,
    /// Water.
    pub water: Option<bc2_formats::water::WaterMesh>,
    /// The terrain's ground cover sources (round BOT-18a): its visual terrain, mask-tile atlas and undergrowth meshes.
    pub ground: Option<GroundSource>,
    /// Why [`Level::ground`] is `None` (round CONC-ALL: a level without ground cover says why, so missing input is
    /// never mistaken for a level without undergrowth).
    pub ground_missing: Option<String>,
    /// Ladders.
    pub ladders: Vec<Ladder>,
    /// Vehicle spawners.
    pub spawners: Vec<VehicleSpawner>,
    /// Vehicle blueprints.
    pub vehicles: BTreeMap<String, VehicleDef>,
    /// Soldier spawns: `AlternateSpawnEntityData` (BOTM-PTS-1) then `SoldierSpawnEntityData`.
    pub soldier_spawns: Vec<Point>,
    /// Objectives (BOTM-PTS-1).
    pub objectives: Vec<Point>,
    /// `soldier_spawns.json` + `order_points.json` (CW0's core box).
    pub extent_points: Vec<[f64; 3]>,
    /// NavKit's settings.
    pub settings: Option<Settings>,
    /// Notes on what could not be read.
    pub notes: Vec<String>,
    /// Object references taken from the partition (false: by ordinal, the partition and `objects.json` disagree).
    pub refs_from_partition: bool,
}

/// What the ground cover is read from (round BOT-18a, [`crate::ground`]).
#[derive(Debug, Clone)]
pub struct GroundSource {
    /// The terrain's `VisualTerrain` (`<T>.Visual.res`).
    pub visual: bc2_formats::visual_terrain::VisualTerrain,
    /// The mask-tile atlas resource (`<T>.MaskTileAtlas.res`), when found.
    pub atlas: Option<Vec<u8>>,
    /// Undergrowth meshes' LOD0 bounds, by mesh name lower case (the ones found and read).
    pub meshes: BTreeMap<String, [f32; 6]>,
    /// Where they came from (round CONC-ALL): the bundles of the visual terrain and the atlas, the meshes found.
    pub sources: String,
    /// The level's `UgMaskShaders` pixel shaders (round CONC-ALL: run for the layers whose mask is a rule), or why
    /// they were not read.
    pub ug: std::result::Result<crate::ugmask::UgPrograms, String>,
}

/// Where a prepared level lives.
#[derive(Debug, Clone)]
pub struct Source {
    /// Level name, lower case.
    pub level: String,
    /// The root it was prepared from (battlefield-opfor or a game install; round CONC-ALL: its bundle registry).
    pub root: PathBuf,
    /// `work\levels\<lv>`.
    pub dir: PathBuf,
    /// The shared bundles' unpacks (`work\navkit\common\...`).
    pub common: Vec<PathBuf>,
    /// `work\navkit\<lv>\navkit.json`, when there.
    pub settings: Option<PathBuf>,
}

impl Source {
    /// A prepared level of a root (its work folder, [`bc2_gamefs::game::work_dir`]: the data root's prepared levels for
    /// battlefield-opfor and a game install, `<root>\work` of a legacy root; round BFO-DATA1).
    ///
    /// # Errors
    /// The level is not prepared (`objects.json` missing).
    pub fn open(opfor: &Path, level: &str) -> Result<Self> {
        let level = level.to_lowercase();
        let work = bc2_gamefs::game::work_dir(opfor);
        let dir = work.join("levels").join(&level);
        if !dir.join("objects.json").is_file() {
            return Err(err(format!(
                "{level}: not prepared (no {}) - run bfbc2 prepare_level {level}",
                dir.join("objects.json").display()
            )));
        }
        // round NAV-BAKE: a module level's own era commons (BF1943's ww2_common, BFBC1's mp_common, ...) first
        let common =
            bc2_navbuild::inputs::level_common_dirs(&work.to_string_lossy(), &level, &["sp_common", "mp_common"])
                .map_err(|_| err("the shared bundles' folders"))?
                .into_iter()
                .map(PathBuf::from)
                .collect();
        let s = work.join("navkit").join(&level).join("navkit.json");
        Ok(Self {
            level,
            root: opfor.to_path_buf(),
            dir,
            common,
            settings: s.is_file().then_some(s),
        })
    }

    /// The search bases: the level's `pkg`, `dist`, then the shared ones (`level_geometry`'s order).
    #[must_use]
    pub fn bases(&self) -> Vec<PathBuf> {
        let mut b = vec![self.dir.join("pkg"), self.dir.join("dist")];
        b.extend(self.common.iter().cloned());
        b
    }
}

/// The prepared levels of a root (`<work>\levels\*` with an `objects.json`, [`bc2_gamefs::game::work_dir`]), sorted.
#[must_use]
pub fn prepared_levels(opfor: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(bc2_gamefs::game::work_dir(opfor).join("levels"))
        .into_iter()
        .flatten()
        .filter_map(std::result::Result::ok)
        .filter(|e| e.path().join("objects.json").is_file())
        .map(|e| e.file_name().to_string_lossy().to_lowercase())
        .collect();
    out.sort();
    out
}

// ------------------------------------------------------------------------------------------------ small readers

fn read(p: &Path) -> Result<Vec<u8>> {
    std::fs::read(p).map_err(|e| err(format!("{}: {e}", p.display())))
}

fn text(p: &Path) -> Result<String> {
    Ok(String::from_utf8_lossy(&read(p)?).into_owned())
}

fn json_list(p: &Path) -> Result<Vec<Value>> {
    match pyjson::loads_utf8(&read(p)?) {
        Some(Value::List(l)) => Ok(l),
        _ => Err(err(format!("{}: not a JSON list", p.display()))),
    }
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

fn vec3(v: Option<&Value>) -> Option<[f64; 3]> {
    match v?.as_list()? {
        [a, b, c, ..] => Some([num(a)?, num(b)?, num(c)?]),
        _ => None,
    }
}

fn matrix16(v: &[f64]) -> Option<[f64; 16]> {
    v.get(..16)?.try_into().ok()
}

fn flags_of(v: Option<&Value>) -> Option<Flags> {
    let l = v?.as_list()?;
    let b = |k: usize| l.get(k).is_some_and(Value::truthy);
    Some(Flags {
        forbid: b(0),
        exclude: b(1),
        allow_seeds: b(2),
        dynamic: b(3),
        disable: l.get(4).and_then(Value::as_str).unwrap_or("").to_owned(),
    })
}

/// A file `<base>\<rel>` with `rel`'s `/` as `\`, in the first base that has it (Windows paths: any case).
fn in_bases(bases: &[PathBuf], rel: &str) -> Option<PathBuf> {
    bases
        .iter()
        .map(|b| b.join(rel.replace('/', "\\")))
        .find(|p| p.is_file())
}

/// The value of `<field name="NAME">value</field>` in an instance body.
fn field<'t>(body: &'t str, name: &str) -> Option<&'t str> {
    let open = format!("<field name=\"{name}\">");
    let at = body.find(&open)? + open.len();
    let rest = body.get(at..)?;
    rest.get(..rest.find('<')?)
}

/// The `ref` of `<field ref="..." name="NAME" />`.
fn field_ref<'t>(body: &'t str, name: &str) -> Option<&'t str> {
    bc2_formats::xmlinst::field_ref(body, name).flatten()
}

/// The `ref`s of an `<array name="NAME">`'s items.
fn array_refs<'t>(body: &'t str, name: &str) -> Vec<&'t str> {
    let open = format!("<array name=\"{name}\">");
    let Some(at) = body.find(&open) else { return Vec::new() };
    let rest = body.get(at + open.len()..).unwrap_or("");
    let inner = rest.get(..rest.find("</array>").unwrap_or(rest.len())).unwrap_or("");
    inner
        .split("<item ref=\"")
        .skip(1)
        .filter_map(|s| s.get(..s.find('"')?))
        .collect()
}

/// The 16 numbers of a `<complex name="Transform">` in XML text.
fn xml_transform(body: &str) -> Option<[f64; 16]> {
    let t = field_complex(body, "Transform")?;
    let v: Option<Vec<f64>> = t.split('/').map(|x| x.trim().parse::<f64>().ok()).collect();
    matrix16(&v?)
}

fn field_complex<'t>(body: &'t str, name: &str) -> Option<&'t str> {
    let open = format!("<complex name=\"{name}\">");
    let at = body.find(&open)? + open.len();
    let rest = body.get(at..)?;
    rest.get(..rest.find('<')?)
}

/// Every instance's `Transform` (by lower-case guid) read from the partition's binary `.dbx` beside its XML text:
/// the DBX XML denormal trap (NAV-ROWGAP) misprints tiny floats in the text.
fn dbx_transforms(xml_path: &Path) -> HashMap<String, [f64; 16]> {
    let mut out = HashMap::new();
    let dbx = xml_path.with_extension("dbx");
    let Ok(bytes) = std::fs::read(&dbx) else { return out };
    let Ok(tree) = bc2_formats::dbx::parse_tree(&bytes) else {
        return out;
    };
    for root in tree.roots() {
        for inst in root.children() {
            if inst.tag() != "instance" {
                continue;
            }
            let Some(guid) = inst.attr("guid") else { continue };
            for ch in inst.children() {
                if ch.kind() == bc2_formats::dbx::NUMBERS && ch.attr("name") == Some("Transform") {
                    if let Some(m) = dbx_f32s(ch.raw()).as_deref().and_then(matrix16) {
                        out.insert(guid.to_ascii_lowercase(), m);
                    }
                    break;
                }
            }
        }
    }
    out
}

fn dbx_f32s(raw: &[u8]) -> Option<Vec<f64>> {
    let (size, vals) = bc2_formats::dbx::numbers(raw).ok()?;
    if size != 4 {
        return None;
    }
    vals.into_iter()
        .map(|c| <[u8; 4]>::try_from(c).ok().map(|b| f64::from(f32::from_be_bytes(b))))
        .collect()
}

/// An instance's transform: the binary partition's, else the XML text's.
fn transform_of<S: std::hash::BuildHasher>(
    dbx: &HashMap<String, [f64; 16], S>,
    guid: &str,
    body: &str,
) -> Option<[f64; 16]> {
    dbx.get(&guid.to_ascii_lowercase())
        .copied()
        .or_else(|| xml_transform(body))
}

fn team_of(s: &str) -> u8 {
    match s.trim().to_ascii_lowercase().as_str() {
        "team1" => 1,
        "team2" => 2,
        _ => 0,
    }
}

/// The level partition's XML text in a prepared level: `<sub>\levels\<lv>.xml` (any case), `subs` in order.
fn level_xml(dir: &Path, lv: &str, subs: &[&str]) -> Option<PathBuf> {
    for sub in subs {
        let d = dir.join(sub).join("levels");
        let mut hits: Vec<PathBuf> = std::fs::read_dir(&d)
            .into_iter()
            .flatten()
            .filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml"))
                    && p.file_stem()
                        .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(lv))
            })
            .collect();
        hits.sort();
        if let Some(h) = hits.into_iter().next() {
            return Some(h);
        }
    }
    None
}

// ------------------------------------------------------------------------------------------------ blueprints

/// A blueprint partition's destructible parts (DSTR-STATE-1..3): the object's `PartComponentData`s in its
/// `Components` order, depth first, each with its health states healthiest first; the ruin part; the collapse
/// percentage. A partition whose object cannot be found falls back to the parts in partition order.
#[must_use]
pub fn parse_destruction(xml: &str) -> (Vec<PartDef>, Option<u16>, u8) {
    let Some(all) = bc2_formats::xmlinst::instances(xml, None) else {
        return (Vec::new(), None, 0);
    };
    let by_guid: HashMap<String, (&str, &str)> =
        all.iter().map(|(t, g, b)| (g.to_ascii_lowercase(), (*t, *b))).collect();
    let part_of = |body: &str| -> PartDef {
        let name = field(body, "Name").unwrap_or("").to_lowercase();
        let mut states: Vec<(f32, String)> = array_refs(body, "HealthStates")
            .iter()
            .filter_map(|r| by_guid.get(&r.to_ascii_lowercase()))
            .map(|(_, sb)| {
                let h = field(sb, "Health")
                    .and_then(|v| v.trim().parse::<f32>().ok())
                    .unwrap_or(0.0);
                (h, field(sb, "MeshName").unwrap_or("").to_lowercase())
            })
            .collect();
        // DSTR-STATE-3: healthiest first (stable: equal healths keep their order)
        states.sort_by(|a, b| b.0.total_cmp(&a.0));
        PartDef { name, states }
    };
    let primary = xml
        .split_once("primaryInstance=\"")
        .and_then(|(_, r)| r.get(..r.find('"')?))
        .map(str::to_ascii_lowercase);
    let object = primary.and_then(|p| {
        let (t, b) = by_guid.get(&p)?;
        if t.ends_with("ObjectBlueprint") {
            let o = field_ref(b, "Object")?.to_ascii_lowercase();
            by_guid.get(&o).map(|x| x.1)
        } else {
            Some(*b)
        }
    });
    let mut parts = Vec::new();
    let mut collapse = 0u8;
    if let Some(obj) = object {
        collapse = field(obj, "DestroyRuinPartPercentage")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .map_or(0, |v| v.clamp(0.0, 255.0) as u8);
        // depth-first over Components (a part's own components can hold parts: vehicles)
        let mut stack: Vec<String> = array_refs(obj, "Components")
            .iter()
            .rev()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        let mut seen = BTreeSet::new();
        while let Some(g) = stack.pop() {
            if !seen.insert(g.clone()) {
                continue;
            }
            let Some((t, b)) = by_guid.get(&g) else { continue };
            if t.ends_with(".PartComponentData") {
                parts.push(part_of(b));
            }
            stack.extend(array_refs(b, "Components").iter().rev().map(|s| s.to_ascii_lowercase()));
        }
    } else {
        parts = all
            .iter()
            .filter(|(t, _, _)| t.ends_with(".PartComponentData"))
            .map(|(_, _, b)| part_of(b))
            .collect();
    }
    for p in &mut parts {
        if p.states.is_empty() {
            // DSTR-STATE-2: 43 parts in the game have none; one empty intact state keeps the graph whole
            p.states.push((0.0, String::new()));
        }
    }
    let ruin = parts.iter().position(|p| p.name.starts_with("ruin")).map(|i| i as u16);
    (parts, ruin, if ruin.is_some() { collapse } else { 0 })
}

/// The (part ordinal, state rank) of the state whose `MeshName` is `mesh`: the healthiest such state of the first
/// part naming it.
#[must_use]
pub fn state_of(parts: &[PartDef], mesh: &str) -> Option<(u16, u8)> {
    if mesh.is_empty() {
        return None;
    }
    parts.iter().enumerate().find_map(|(pi, p)| {
        p.states
            .iter()
            .position(|(_, m)| m == mesh)
            .map(|k| (pi as u16, k.min(255) as u8))
    })
}

fn load_blueprint(bp: &str, havok: Option<&Path>, bases: &[PathBuf]) -> Blueprint {
    let (parts, ruin, collapse_pct) = in_bases(bases, &format!("{bp}.xml"))
        .and_then(|p| std::fs::read(p).ok())
        .map_or((Vec::new(), None, 0), |d| {
            parse_destruction(&String::from_utf8_lossy(&d))
        });
    let mut out = Blueprint {
        parts,
        ruin,
        collapse_pct,
        ..Blueprint::default()
    };
    let Some(path) = havok else {
        out.no_collision = true;
        return out;
    };
    let Ok(data) = std::fs::read(path) else {
        out.no_collision = true;
        return out;
    };
    let Some(pieces) = hulls::asset_bodies(&data) else {
        out.refused = true;
        return out;
    };
    let names = if out.parts.is_empty() || pieces.is_empty() {
        Vec::new()
    } else {
        bc2_navbuild::sampler::level::part_names(&path.to_string_lossy())
    };
    out.pieces = pieces
        .into_iter()
        .map(|p| {
            let part = usize::try_from(p.part)
                .ok()
                .and_then(|k| names.get(k))
                .and_then(|n| state_of(&out.parts, n));
            BpPiece {
                body: p.name.bytes().next().unwrap_or(b'?'),
                convex: p.kind == KIND_CONVEX,
                part,
                tris: p.tris,
            }
        })
        .collect();
    out
}

// ------------------------------------------------------------------------------------------------ vehicles

/// A vehicle blueprint partition's seats and exit points, in the vehicle's frame: the `VehicleEntityData`'s
/// component tree walked depth first, each component's `Transform` (rows: right, up, forward, translation) applied
/// below its parent's. Entries are the `*EntryComponentData` with an `EntryOrderNumber`.
#[must_use]
pub fn parse_vehicle<S: std::hash::BuildHasher>(xml: &str, dbx: &HashMap<String, [f64; 16], S>) -> VehicleDef {
    let Some(all) = bc2_formats::xmlinst::instances(xml, None) else {
        return VehicleDef::default();
    };
    let by_guid: HashMap<String, (&str, &str)> =
        all.iter().map(|(t, g, b)| (g.to_ascii_lowercase(), (*t, *b))).collect();
    let mut out = VehicleDef {
        found: true,
        ..VehicleDef::default()
    };
    let Some((root_guid, _, _)) = all
        .iter()
        .find(|(t, _, _)| t.ends_with(".VehicleEntityData"))
        .map(|(t, g, b)| (g, t, b))
    else {
        return out;
    };
    let mut stack: Vec<(String, [f64; 16])> = vec![(root_guid.to_ascii_lowercase(), IDENTITY)];
    let mut seen = BTreeSet::new();
    while let Some((g, parent)) = stack.pop() {
        if !seen.insert(g.clone()) {
            continue;
        }
        let Some((t, b)) = by_guid.get(&g) else { continue };
        let local = transform_of(dbx, &g, b).unwrap_or(IDENTITY);
        let world = mul(&local, &parent);
        let pos = [world[12], world[13], world[14]];
        if t.ends_with("EntryComponentData")
            && let Some(order) = field(b, "EntryOrderNumber").and_then(|v| v.trim().parse::<i64>().ok())
        {
            out.seats.push(SeatDef {
                order: order.clamp(0, 255) as u8,
                entry: pos,
                radius: field(b, "EntryRadius")
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0.0),
                exit_in_air: field(b, "IsAllowedToExitInAir").is_some_and(|v| v.trim() == "true"),
            });
        } else if t.ends_with(".VehicleExitPointComponentData") {
            out.exits.push(pos);
        }
        for c in array_refs(b, "Components").iter().rev() {
            stack.push((c.to_ascii_lowercase(), world));
        }
    }
    out
}

/// The identity matrix.
pub const IDENTITY: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// `a` then `b` in Frostbite's row-vector convention (`p * a * b`), the 3 x 3 part and the translation row only (the
/// fourth column of DICE's matrices holds uninitialised values).
#[must_use]
pub fn mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    let mut o = [0.0; 16];
    for r in 0..4 {
        for c in 0..3 {
            let mut s = if r == 3 { b[12 + c] } else { 0.0 };
            for k in 0..3 {
                s += a[r * 4 + k] * b[k * 4 + c];
            }
            o[r * 4 + c] = s;
        }
    }
    o[15] = 1.0;
    o
}

/// A point of an asset placed by `m` (`level_geometry`'s fused arithmetic, the same bits on every machine).
#[must_use]
pub fn place(m: &[f64; 16], p: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|j| (libm::fma(p[2], m[8 + j], libm::fma(p[1], m[4 + j], p[0] * m[j])) + 0.0) + m[12 + j])
}

// ------------------------------------------------------------------------------------------------ the level

#[allow(clippy::unwrap_used, reason = "fixed patterns")]
fn enumeration_re() -> Regex {
    Regex::new(r"<field name=\x22Enumeration\x22>\s*(-?\d+)\s*</field>").unwrap()
}

/// Read a prepared level.
///
/// # Errors
/// `objects.json` / `group_instances.json` missing or damaged.
pub fn read_level(src: &Source) -> Result<Level> {
    let dir = &src.dir;
    let bases = src.bases();
    let mut lv = Level {
        name: src.level.clone(),
        ..Level::default()
    };

    // the level partition (levelobjects' choice: dist first)
    let part_xml = level_xml(dir, &src.level, &["dist", "pkg"]);
    lv.partition = part_xml
        .as_ref()
        .and_then(|p| p.file_stem())
        .map_or_else(|| src.level.to_uppercase(), |s| s.to_string_lossy().into_owned());
    let part_text = if let Some(p) = &part_xml {
        text(p)?
    } else {
        lv.notes.push("no level partition XML".into());
        String::new()
    };
    let part_dbx = part_xml.as_deref().map_or_else(HashMap::new, dbx_transforms);
    let instances = bc2_formats::xmlinst::instances(&part_text, None).unwrap_or_default();

    // placed objects and their Enumerations (levelobjects' filter: a transform and a ReferencedObject ref)
    let objs = json_list(&dir.join("objects.json"))?;
    let groups = json_list(&dir.join("group_instances.json"))?;
    let en = enumeration_re();
    let mut enums: Vec<u32> = Vec::new();
    for (t, g, body) in &instances {
        if !t.ends_with("Entity.ReferenceObjectData") {
            continue;
        }
        if transform_of(&part_dbx, g, body).is_none()
            || bc2_formats::xmlinst::field_ref(body, "ReferencedObject")
                .flatten()
                .is_none()
        {
            continue;
        }
        enums.push(en.captures(body).and_then(|c| c[1].parse::<u32>().ok()).unwrap_or(0));
    }
    lv.refs_from_partition = enums.len() == objs.len();
    if !lv.refs_from_partition {
        lv.notes.push(format!(
            "objects.json has {} placements, the partition {}: object references by ordinal",
            objs.len(),
            enums.len()
        ));
    }
    let mut skipped = 0usize;
    for (k, v) in objs.iter().enumerate() {
        let (Some(bp), Some(m)) = (
            v.get("bp").and_then(Value::as_str),
            v.get("m")
                .and_then(Value::as_list)
                .and_then(|l| matrix16(&l.iter().filter_map(num).collect::<Vec<_>>())),
        ) else {
            skipped += 1;
            continue;
        };
        let e = if lv.refs_from_partition {
            enums.get(k).copied().unwrap_or(0)
        } else {
            0
        };
        let object_ref = if e == 0 || e >= REF_GROUP_MEMBER {
            REF_BY_ORDINAL | k as u32
        } else {
            e
        };
        lv.objects.push(Placed {
            bp: bp.to_lowercase(),
            m,
            object_ref,
            flags: flags_of(v.get("flags")),
        });
    }
    lv.placed_count = lv.objects.len();
    // group members: each group asset's Enums, by the member's index in its group
    let mut group_enums: HashMap<String, Vec<u32>> = HashMap::new();
    let mut member_at: HashMap<String, usize> = HashMap::new();
    for v in &groups {
        let g = v.get("group").and_then(Value::as_str).unwrap_or("").to_owned();
        if !group_enums.contains_key(&g) {
            let list = ["dist", "pkg"]
                .iter()
                .map(|s| dir.join(s).join("levels").join(&lv.partition).join(&g))
                .find(|p| p.is_file())
                .and_then(|p| std::fs::read(p).ok())
                .map_or_else(Vec::new, |d| {
                    let t = String::from_utf8_lossy(&d).into_owned();
                    field_array_text(&t, "Enums").map_or_else(Vec::new, |s| {
                        s.split('/').filter_map(|x| x.trim().parse::<u32>().ok()).collect()
                    })
                });
            group_enums.insert(g.clone(), list);
        }
        let i = member_at.entry(g.clone()).or_insert(0);
        let idx = *i;
        *i += 1;
        let Some(m) = v
            .get("m")
            .and_then(Value::as_list)
            .and_then(|l| matrix16(&l.iter().filter_map(num).collect::<Vec<_>>()))
        else {
            skipped += 1;
            continue;
        };
        let Some(bp) = v.get("bp").and_then(Value::as_str) else {
            skipped += 1;
            continue;
        };
        let e = group_enums.get(&g).and_then(|l| l.get(idx)).copied();
        let object_ref = match e {
            Some(e) if e < REF_GROUP_MEMBER => REF_GROUP_MEMBER | e,
            _ => REF_GROUP_MEMBER | REF_BY_ORDINAL | (lv.objects.len() - lv.placed_count) as u32,
        };
        lv.objects.push(Placed {
            bp: bp.to_lowercase(),
            m,
            object_ref,
            flags: flags_of(v.get("flags")),
        });
    }
    if skipped > 0 {
        lv.notes
            .push(format!("{skipped} placements without a blueprint or a 16-value matrix"));
    }

    // blueprints: collision pieces and parts, once each, on all cores
    let index = bc2_scene::collision::index(&bases);
    let havok = index.resolved().unwrap_or_else(|_| index.havok.clone());
    let mut wanted: Vec<&str> = lv.objects.iter().map(|o| o.bp.as_str()).collect();
    wanted.sort_unstable();
    wanted.dedup();
    let loaded: Vec<(String, Blueprint)> = wanted
        .par_iter()
        .map(|&bp| {
            (
                bp.to_owned(),
                load_blueprint(bp, havok.get(bp).map(PathBuf::as_path), &bases),
            )
        })
        .collect();
    lv.blueprints = loaded.into_iter().collect();

    // terrain and water (read only: the prepare's unpack)
    let (terrain, water, tnote) = terrain_and_water(dir, &src.level);
    lv.terrain = terrain;
    lv.water = water;
    lv.notes.extend(tnote);
    match ground_source(&src.root, dir, &src.level, &bases, GroundFrom::from_env()) {
        Ok(g) => lv.ground = Some(g),
        Err(e) => lv.ground_missing = Some(e),
    }

    // ladders
    if let Ok(l) = json_list(&dir.join("ladders.json")) {
        lv.ladders = l
            .iter()
            .filter_map(|v| {
                Some(Ladder {
                    bp: v.get("bp")?.as_str()?.to_lowercase(),
                    lo: vec3(v.get("lo"))?,
                    hi: vec3(v.get("hi"))?,
                })
            })
            .collect();
    }

    // vehicle spawners and soldier spawners
    let mut soldier_spawners = Vec::new();
    for (t, g, body) in &instances {
        if t.ends_with(".VehicleSpawnEntityData") {
            let Some(m) = transform_of(&part_dbx, g, body) else {
                continue;
            };
            let listed: Vec<&str> = {
                let open = "<array name=\"Vehicles\">";
                body.find(open)
                    .and_then(|a| {
                        let r = body.get(a..)?;
                        r.get(..r.find("</array>")?)
                    })
                    .map_or_else(Vec::new, |inner| {
                        inner
                            .split("<field ref=\"")
                            .skip(1)
                            .filter_map(|s| {
                                let (r, rest) = s.split_once('"')?;
                                rest.trim_start().starts_with("name=\"Vehicle\"").then_some(r)
                            })
                            .filter(|r| *r != "null")
                            .collect()
                    })
            };
            let single = field_ref(body, "Vehicle").filter(|r| *r != "null");
            let Some(first) = listed.first().copied().or(single) else {
                continue;
            };
            lv.spawners.push(VehicleSpawner {
                name: field(body, "Name").unwrap_or("").to_owned(),
                m,
                team: team_of(field(body, "Team").unwrap_or("")),
                vehicle: first.rsplit_once('/').map_or(first, |x| x.0).to_lowercase(),
                vehicles_listed: listed.len().max(usize::from(single.is_some())),
            });
        } else if t.ends_with(".SoldierSpawnEntityData")
            && let Some(m) = transform_of(&part_dbx, g, body)
            && [m[12], m[13], m[14]].iter().any(|c| c.abs() > 1e-3)
        {
            soldier_spawners.push(Point {
                team: team_of(field(body, "Team").unwrap_or("")),
                pos: [m[12], m[13], m[14]],
                m: Some(m),
            });
        }
    }
    let mut vbps: Vec<&str> = lv.spawners.iter().map(|s| s.vehicle.as_str()).collect();
    vbps.sort_unstable();
    vbps.dedup();
    for bp in vbps {
        let def = in_bases(&bases, &format!("{bp}.xml"))
            .and_then(|p| Some((std::fs::read(&p).ok()?, dbx_transforms(&p))))
            .map_or_else(VehicleDef::default, |(d, dbx)| {
                parse_vehicle(&String::from_utf8_lossy(&d), &dbx)
            });
        lv.vehicles.insert(bp.to_owned(), def);
    }

    // spawns and objectives (BOTM-PTS-1, the partition botmeasure reads)
    if let Some(px) = bc2_navbuild::botmeasure::level_xml(dir) {
        let t = text(&px)?;
        let name = px
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let pts = bc2_navbuild::botmeasure::points_from_level_xml(&t, &name);
        let mut seen = BTreeSet::new();
        for s in &pts.spawns {
            if seen.insert(s.pos.map(f64::to_bits)) {
                lv.soldier_spawns.push(Point {
                    team: team_of(&s.team),
                    pos: s.pos,
                    m: None,
                });
            }
        }
        let mut seen = BTreeSet::new();
        for o in &pts.objectives {
            if seen.insert(o.pos.map(f64::to_bits)) {
                lv.objectives.push(Point {
                    team: 0,
                    pos: o.pos,
                    m: None,
                });
            }
        }
    }
    lv.soldier_spawns.extend(soldier_spawners);

    // CW0's core box points
    for f in ["soldier_spawns.json", "order_points.json"] {
        if let Ok(l) = json_list(&dir.join(f)) {
            lv.extent_points.extend(l.iter().filter_map(|v| vec3(Some(v))));
        }
    }
    lv.settings = src.settings.as_deref().and_then(|p| {
        let v = pyjson::loads_utf8(&std::fs::read(p).ok()?)?;
        let b: Vec<f64> = v.get("box")?.as_list()?.iter().filter_map(num).collect();
        let y: Vec<f64> = v.get("y")?.as_list()?.iter().filter_map(num).collect();
        Some(Settings {
            bx: b.get(..4)?.try_into().ok()?,
            y: y.get(..2)?.try_into().ok()?,
        })
    });
    Ok(lv)
}

fn field_array_text<'t>(t: &'t str, name: &str) -> Option<&'t str> {
    let open = format!("<array name=\"{name}\">");
    let at = t.find(&open)? + open.len();
    let rest = t.get(at..)?;
    rest.get(..rest.find('<')?)
}

/// The terrain's name: the level partition's `TerrainEntityData.TerrainAsset` (`terrains/<name>/...`), else the
/// level's.
fn terrain_name(dir: &Path, lv: &str) -> String {
    for sub in ["pkg", "dist"] {
        let d = dir.join(sub).join("levels");
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut hits: Vec<PathBuf> = rd
            .filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dbx"))
                    && p.file_stem()
                        .is_some_and(|s| s.to_string_lossy().eq_ignore_ascii_case(lv))
            })
            .collect();
        hits.sort();
        if let Some(p) = hits.first()
            && let Ok(Some(n)) = bc2_scene::scene::terrain_name(p)
            && !n.is_empty()
        {
            return n.to_lowercase();
        }
    }
    lv.to_owned()
}

fn find_file(dir: &Path, want_lower: &str) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    let mut hits = Vec::new();
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.filter_map(std::result::Result::ok) {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if e.file_name().to_string_lossy().to_lowercase() == want_lower {
                hits.push(p);
            }
        }
    }
    hits.sort();
    hits.into_iter().next()
}

fn terrain_and_water(
    dir: &Path,
    lv: &str,
) -> (
    Option<bc2_formats::terrain::Heightfield>,
    Option<bc2_formats::water::WaterMesh>,
    Vec<String>,
) {
    let mut notes = Vec::new();
    let tdir = dir.join("terrain");
    if !tdir.is_dir() {
        notes.push("no terrain unpack (work\\levels\\<lv>\\terrain): run NavKit's prepare".into());
        return (None, None, notes);
    }
    let name = terrain_name(dir, lv);
    let hf = find_file(&tdir, &format!("{name}.heightfield-000.res")).and_then(|p| {
        let d = std::fs::read(&p).ok()?;
        match bc2_formats::terrain::parse(&d) {
            Ok(h) => Some(h),
            Err(e) => {
                notes.push(format!("terrain {name}: {e}"));
                None
            }
        }
    });
    if hf.is_none() {
        notes.push(format!("no height field {name}"));
    }
    let water = find_file(&tdir, &format!("{name}.water.mesh.res"))
        .and_then(|p| bc2_formats::water::parse_mesh(&std::fs::read(&p).ok()?).ok())
        .filter(|w| !w.triangles.is_empty());
    (hf, water, notes)
}

/// `rel` (a `/`-separated resource path) under `base`, each component matched in any case.
fn find_ci(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = base.to_path_buf();
    for comp in rel.split('/').filter(|c| !c.is_empty()) {
        let exact = cur.join(comp);
        if exact.exists() {
            cur = exact;
            continue;
        }
        let mut hits: Vec<PathBuf> = std::fs::read_dir(&cur)
            .ok()?
            .filter_map(std::result::Result::ok)
            .filter(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(comp))
            .map(|e| e.path())
            .collect();
        hits.sort();
        cur = hits.into_iter().next()?;
    }
    Some(cur)
}

/// Where the ground cover is read from: the game's bundle stacks (the default) or the prepare's unpacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroundFrom {
    /// The level's registry stacks (`cache\package.mft`), as the game resolves names (round CONC-ALL).
    Stacks,
    /// The prepare's terrain unpack and the search bases only (before CONC-ALL; `BC2_CAUSEWAY_GROUND_FROM=unpack`,
    /// for comparisons).
    Unpack,
}

impl GroundFrom {
    /// `BC2_CAUSEWAY_GROUND_FROM` (`unpack`), else [`GroundFrom::Stacks`].
    #[must_use]
    pub fn from_env() -> Self {
        match std::env::var("BC2_CAUSEWAY_GROUND_FROM") {
            Ok(v) if v.eq_ignore_ascii_case("unpack") => Self::Unpack,
            _ => Self::Stacks,
        }
    }
}

/// The terrain's visual terrain, its mask-tile atlas and its undergrowth meshes' bounds, as the game finds them
/// (round CONC-ALL): the visual terrain and the atlas through the level's terrain stack and the meshes through its
/// level stack (`cache\package.mft`: a Package level's bundles are deltas over their targets, so `mp_005gr`'s
/// terrain bundle holds only its patched `MP_005.Visual.res` and height field and the atlas is `mp_005`'s, and its
/// undergrowth meshes are in `mp_005`'s level bundle); without a registry stack, the prepare's terrain unpack. A mesh
/// the level stack lacks is then looked up in the level's `pkg`, `dist` and the shared unpacks (an era's commons:
/// BF1943's stand-in meshes). Read only. Without a readable visual terrain, why (the reason lands in the scene's
/// `ground_cover` META line and the `.cwnav`'s empty `CONC`).
fn ground_source(
    root: &Path,
    dir: &Path,
    lv: &str,
    bases: &[PathBuf],
    from: GroundFrom,
) -> std::result::Result<GroundSource, String> {
    use bc2_scene::levelprep::Stack;
    let name = terrain_name(dir, lv);
    let stack = |kind: &str| match from {
        GroundFrom::Stacks => Stack::open(root, lv, kind).map_err(|e| format!("the {kind} stack: {e}")),
        GroundFrom::Unpack => Ok(None),
    };
    let tstack = stack("terrain")?;
    let (data, atlas, visual_from, atlas_from) = if let Some(ts) = &tstack {
        let labels = || {
            ts.bundles()
                .map(bc2_scene::levelprep::Bundle::label)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let v = ts
            .find_suffix(&format!("{name}.visual.res"))
            .ok_or_else(|| format!("no {name}.Visual.res in the terrain stack ({})", labels()))?;
        let a = ts.find_suffix(&format!("{name}.masktileatlas.res"));
        let names: Vec<String> = std::iter::once(v.clone()).chain(a.clone()).collect();
        let mut got = ts.read(&names).map_err(|e| e.to_string())?;
        let data = got.remove(&v).ok_or_else(|| format!("{v}: not read"))?;
        let label = |n: &str| {
            ts.locate(n)
                .map_or_else(|| "-".to_owned(), bc2_scene::levelprep::Bundle::label)
        };
        let (vf, af) = (label(&v), a.as_deref().map_or_else(|| "none".to_owned(), label));
        (data, a.and_then(|a| got.remove(&a)), vf, af)
    } else {
        let tdir = dir.join("terrain");
        if !tdir.is_dir() {
            return Err("no terrain unpack (work/levels/<lv>/terrain) and no terrain stack".into());
        }
        let path = find_file(&tdir, &format!("{name}.visual.res"))
            .ok_or_else(|| format!("no {name}.Visual.res in the terrain unpack"))?;
        let data = std::fs::read(&path).map_err(|e| format!("{name}.Visual.res: {e}"))?;
        let atlas = find_file(&tdir, &format!("{name}.masktileatlas.res")).and_then(|p| std::fs::read(p).ok());
        let af = if atlas.is_some() { "terrain unpack" } else { "none" };
        (data, atlas, "terrain unpack".to_owned(), af.to_owned())
    };
    let visual = bc2_formats::visual_terrain::VisualTerrain::decode(&data)
        .map_err(|e| format!("{name}.Visual.res does not decode: {e}"))?;
    let wanted: BTreeSet<String> = visual
        .shaders
        .iter()
        .flat_map(|s| s.groups.iter().flatten())
        .map(|m| m.mesh.clone())
        .collect();
    let mut meshes = BTreeMap::new();
    let mut from_stack = 0usize;
    let lstack = stack("level")?;
    if let Some(ls) = &lstack {
        let names: Vec<String> = wanted.iter().map(|m| format!("{m}.res")).collect();
        let got = ls.read(&names).map_err(|e| e.to_string())?;
        for m in &wanted {
            if let Some(b) = got.get(&format!("{m}.res")).and_then(|d| crate::ground::mesh_bounds(d)) {
                meshes.insert(m.to_ascii_lowercase(), b);
                from_stack += 1;
            }
        }
    }
    let rest: Vec<&String> = wanted
        .iter()
        .filter(|m| !meshes.contains_key(&m.to_ascii_lowercase()))
        .collect();
    for m in rest {
        let found = bases
            .iter()
            .find_map(|b| find_ci(b, &format!("{m}.res")))
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|d| crate::ground::mesh_bounds(&d));
        if let Some(b) = found {
            meshes.insert(m.to_ascii_lowercase(), b);
        }
    }
    // the shader database: the level's own `Shaders/Dx9_Single.res` (through the level stack, else the unpacks)
    let (db, db_from) = if let Some(ls) = &lstack {
        let n = ls
            .find_suffix(&format!("levels/{lv}/shaders/dx9_single.res"))
            .or_else(|| ls.find_suffix("shaders/dx9_single.res"));
        let label = n
            .as_deref()
            .and_then(|n| ls.locate(n))
            .map_or_else(|| "none".to_owned(), bc2_scene::levelprep::Bundle::label);
        let got = n.and_then(|n| ls.read(std::slice::from_ref(&n)).ok().and_then(|mut g| g.remove(&n)));
        (got, label)
    } else {
        let got = ["pkg", "dist"]
            .iter()
            .find_map(|k| find_file(&dir.join(k), "dx9_single.res"))
            .and_then(|p| std::fs::read(p).ok());
        (got, "unpack".to_owned())
    };
    let ug = match db {
        Some(d) => crate::ugmask::UgPrograms::of(&d).map_err(|e| format!("Dx9_Single.res does not parse: {e}")),
        None => Err("no Shaders/Dx9_Single.res".to_owned()),
    };
    let sources = format!(
        "visual={visual_from} atlas={atlas_from} meshes={}/{} (level stack {from_stack}) shaders={db_from} ({})",
        meshes.len(),
        wanted.len(),
        ug.as_ref().map_or_else(Clone::clone, |u| format!(
            "{} UgMaskShaders, {} not runnable",
            u.programs.len(),
            u.unsupported.len()
        ))
    );
    Ok(GroundSource {
        visual,
        atlas,
        meshes,
        sources,
        ug,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::float_cmp)]
mod tests {
    use super::*;

    const HOUSE: &str = r#"<?xml version="1.0"?>
<partition guid="P" primaryInstance="BP" exportMode="All">
	<instance guid="BP" type="Entity.ObjectBlueprint" id="h">
		<field ref="OBJ" name="Object" />
	</instance>
	<instance guid="S1" type="GameSharedResources.HealthStateData">
		<field name="Health">0</field>
		<field name="MeshName" />
	</instance>
	<instance guid="S2" type="GameSharedResources.HealthStateData">
		<field name="Health">100</field>
		<field name="MeshName">part_01</field>
	</instance>
	<instance guid="R1" type="GameSharedResources.HealthStateData">
		<field name="Health">0</field>
		<field name="MeshName">ruin_downed</field>
	</instance>
	<instance guid="R2" type="GameSharedResources.HealthStateData">
		<field name="Health">100000</field>
		<field name="MeshName">ruin</field>
	</instance>
	<instance guid="PA" type="GameSharedResources.PartComponentData">
		<array name="Components" />
		<field name="Name">part_01</field>
		<array name="HealthStates">
			<item ref="s1" />
			<item ref="s2" />
		</array>
	</instance>
	<instance guid="PR" type="GameSharedResources.PartComponentData">
		<array name="Components">
			<item ref="PN" />
		</array>
		<field name="Name">Ruin</field>
		<array name="HealthStates">
			<item ref="R1" />
			<item ref="R2" />
		</array>
	</instance>
	<instance guid="PN" type="GameSharedResources.PartComponentData">
		<array name="Components" />
		<field name="Name">nested</field>
		<array name="HealthStates" />
	</instance>
	<instance guid="PX" type="GameSharedResources.PartComponentData">
		<array name="Components" />
		<field name="Name">unused</field>
		<array name="HealthStates" />
	</instance>
	<instance guid="OBJ" type="GameSharedResources.StaticModelEntityData">
		<array name="Components">
			<item ref="pr" />
			<item ref="pa" />
		</array>
		<field name="DestroyRuinPartPercentage">75</field>
	</instance>
</partition>
"#;

    #[test]
    fn parts_in_components_order_depth_first_states_healthiest_first() {
        let (parts, ruin, pct) = parse_destruction(HOUSE);
        let names: Vec<&str> = parts.iter().map(|p| p.name.as_str()).collect();
        // the object's Components order (ruin, its nested part, then part_01); the unreferenced part is not the
        // object's
        assert_eq!(names, ["ruin", "nested", "part_01"]);
        assert_eq!(
            parts[0].states,
            vec![(100_000.0, "ruin".to_owned()), (0.0, "ruin_downed".to_owned())]
        );
        assert_eq!(
            parts[2].states,
            vec![(100.0, "part_01".to_owned()), (0.0, String::new())]
        );
        // a part without states gets one empty intact state
        assert_eq!(parts[1].states, vec![(0.0, String::new())]);
        assert_eq!((ruin, pct), (Some(0), 75));
        assert_eq!(state_of(&parts, "ruin_downed"), Some((0, 1)));
        assert_eq!(state_of(&parts, "part_01"), Some((2, 0)));
        assert_eq!(state_of(&parts, "roof"), None);
        assert_eq!(state_of(&parts, ""), None);
    }

    #[test]
    fn no_ruin_means_no_collapse() {
        let x = HOUSE.replace("<field name=\"Name\">Ruin</field>", "<field name=\"Name\">wall</field>");
        let (_, ruin, pct) = parse_destruction(&x);
        assert_eq!((ruin, pct), (None, 0));
    }

    const QUAD: &str = r#"<?xml version="1.0"?>
<partition guid="P" primaryInstance="BP" exportMode="All">
	<instance guid="V" type="GameSharedResources.VehicleEntityData" id="Q">
		<array name="Components">
			<item ref="C" />
		</array>
		<complex name="Transform">1/0/0/0/0/1/0/0/0/0/1/0/0/0/0/0</complex>
	</instance>
	<instance guid="C" type="GameSharedResources.VehicleComponentData">
		<array name="Components">
			<item ref="E0" />
			<item ref="P" />
			<item ref="X" />
		</array>
		<complex name="Transform">1/0/0/0/0/1/0/0/0/0/1/0/0/0/0/0</complex>
	</instance>
	<instance guid="E0" type="GameSharedResources.PlayerEntryComponentData">
		<array name="Components" />
		<complex name="Transform">1/0/0/0/0/1/0/0/0/0/1/0/0/0.9/0/0</complex>
		<field name="EntryOrderNumber">0</field>
		<field name="EntryRadius">4</field>
		<field name="IsAllowedToExitInAir">true</field>
	</instance>
	<instance guid="P" type="GameSharedResources.PartComponentData">
		<array name="Components">
			<item ref="E1" />
		</array>
		<complex name="Transform">0/0/-1/0/0/1/0/0/1/0/0/0/0/1/-1/0</complex>
	</instance>
	<instance guid="E1" type="GameSharedResources.SoldierEntryComponentData">
		<array name="Components" />
		<complex name="Transform">1/0/0/0/0/1/0/0/0/0/1/0/0/0/2/0</complex>
		<field name="EntryOrderNumber">1</field>
		<field name="EntryRadius">3</field>
		<field name="IsAllowedToExitInAir">false</field>
	</instance>
	<instance guid="X" type="GameSharedResources.VehicleExitPointComponentData">
		<array name="Components" />
		<complex name="Transform">1/0/0/-431602080/0/1/0/-431602080/0/0/1/-431602080/-1.6/0.4/0/-431602080</complex>
	</instance>
</partition>
"#;

    #[test]
    fn seats_and_exits_compose_their_parents() {
        let v = parse_vehicle(QUAD, &HashMap::new());
        assert!(v.found);
        assert_eq!(v.seats.len(), 2);
        assert_eq!(v.seats[0].order, 0);
        assert_eq!(v.seats[0].entry, [0.0, 0.9, 0.0]);
        assert_eq!(v.seats[0].radius, 4.0);
        assert!(v.seats[0].exit_in_air);
        // E1 at local (0, 0, 2) under P (rotated 90 degrees about y, at (0, 1, -1)): (2, 1, -1)
        assert_eq!(v.seats[1].order, 1);
        assert_eq!(v.seats[1].entry, [2.0, 1.0, -1.0]);
        assert!(!v.seats[1].exit_in_air);
        assert_eq!(v.exits, vec![[-1.6, 0.4, 0.0]]);
    }

    #[test]
    fn dbx_transforms_win_over_the_text() {
        let mut dbx = HashMap::new();
        let mut m = IDENTITY;
        m[12] = 5.0;
        dbx.insert("x".to_owned(), m);
        let v = parse_vehicle(QUAD, &dbx);
        assert_eq!(v.exits, vec![[5.0, 0.0, 0.0]]);
    }

    #[test]
    fn matrices_compose_row_vector_style() {
        let mut a = IDENTITY;
        a[12] = 1.0;
        // b: 90 degrees about y (x -> -z), then (10, 0, 0)
        let b = [
            0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 1.0,
        ];
        let c = mul(&a, &b);
        assert_eq!([c[12], c[13], c[14]], [10.0, 0.0, -1.0]);
        assert_eq!(place(&b, [1.0, 0.0, 0.0]), [10.0, 0.0, -1.0]);
    }

    #[test]
    fn small_readers() {
        let b =
            r#"<field name="Name">Quad</field><field ref="a/b/1-2" name="Vehicle" /><array name="Enums">1/2/3</array>"#;
        assert_eq!(field(b, "Name"), Some("Quad"));
        assert_eq!(field(b, "Team"), None);
        assert_eq!(field_array_text(b, "Enums"), Some("1/2/3"));
        assert_eq!(team_of("Team2"), 2);
        assert_eq!(team_of("TeamNeutral"), 0);
    }
}
