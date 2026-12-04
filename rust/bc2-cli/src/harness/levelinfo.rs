//! `testharness.levelinfo` and `testharness.classify` (round PX1): what the harness reads about a level, from files only
//! (the game copy's bundles for the AI layer, the load set and the `SectorOffsets` assets; the level as NavKit prepared it
//! for the points), and which points are infantry points. Never written: the game copy and the work folder are read
//! (the terrain unpack `level.heightfield_of` makes once is NavKit's own, as the Python's).
//!
//! The Python's bundle-name and entry caches (`work\harness\cache\bundles`) are not kept: the bundle cache of
//! `bc2_gamefs` serves the reads. Anything the Python would turn into a level's error or a note with an exception's
//! text (a damaged bundle or partition, an asset value `int()` refuses, a level the loader refuses) hands the run to the
//! Python.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    reason = "a port of Python: NumPy's float arithmetic and comparisons, indexes inside lengths just checked"
)]

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bc2_formats::dbx::{Node, parse_tree};

use crate::navshared::parityrow;
use crate::pyos;
use crate::pyproc::{Fail, PyResult};

/// `levelinfo.PLACEHOLDER`: the "FAIL No Template" soldier template.
pub const PLACEHOLDER: &str = "objects/soldiers/templates/defaultsoldier";
/// `classify.INFANTRY`.
pub const INFANTRY: &str = "infantry";
const OTHER_MAP_UNSURE: &str = "other map?";
const AIR_DY: f64 = 10.0;
const WATER_DEPTH: f64 = 1.0;
const WATER_DY: f64 = 5.0;
const COLUMN_XZ: f64 = 2.0;

/// `checks.Point`.
#[derive(Debug, Clone)]
pub struct Point {
    pub kind: String,
    pub name: String,
    pub pos: [f64; 3],
    pub team: Option<i64>,
    pub cls: String,
    pub why: String,
}

impl Point {
    fn new(kind: &str, name: &str, pos: [f64; 3], team: Option<i64>, cls: (&str, &str)) -> Self {
        Self {
            kind: kind.to_owned(),
            name: name.to_owned(),
            pos,
            team,
            cls: cls.0.to_owned(),
            why: cls.1.to_owned(),
        }
    }

    /// `Point.label()`.
    pub fn label(&self) -> String {
        let t = self.team.map_or_else(String::new, |t| format!(" team {t}"));
        let c = if self.cls == INFANTRY {
            String::new()
        } else {
            format!(" [{}: {}]", self.cls, self.why)
        };
        let name = if self.name.is_empty() { "?" } else { &self.name };
        format!(
            "{}{t} \"{name}\" at ({:.0}, {:.0}, {:.0}){c}",
            self.kind, self.pos[0], self.pos[1], self.pos[2]
        )
    }
}

/// `levelinfo.Spawner`.
#[derive(Debug, Clone)]
pub struct Spawner {
    pub guid: String,
    pub name: String,
    pub team: Option<i64>,
    pub ai: bool,
    pub enabled: bool,
    pub template: Option<String>,
    pub kit: Option<String>,
}

/// A `SectorOffsets` asset: (x, z), or absent.
pub type Asset = Option<(i64, i64)>;

/// `levelinfo.LevelInfo` (an asset the Python could not read hands off, so there is no `'unread'` here).
#[derive(Default)]
pub struct LevelInfo {
    pub name: String,
    pub sources: Vec<Point>,
    pub targets: Vec<Point>,
    pub orders: Vec<Point>,
    pub has_ai: Option<bool>,
    pub spawners: Vec<Spawner>,
    pub area_orders: usize,
    pub load_set: Vec<(String, String, bool)>,
    pub entries: HashMap<String, BTreeSet<String>>,
    pub assets: Vec<(&'static str, Asset)>,
    pub template_refs: BTreeMap<String, Option<Vec<String>>>,
    pub installed: Option<String>,
    pub notes: Vec<String>,
    pub level_partition_sha1: Option<String>,
    pub heightfield: Option<bc2_formats::terrain::Heightfield>,
    pub water: Option<bc2_navbuild::walk::WaterMesh>,
}

impl LevelInfo {
    /// `in_load_set(partition)`: the first load-set bundle holding `<partition>.dbx`.
    pub fn in_load_set(&self, partition: &str) -> Option<&str> {
        let name = format!("{}.dbx", partition.to_lowercase());
        self.load_set
            .iter()
            .find(|(_, p, ok)| *ok && self.entries.get(p).is_some_and(|e| e.contains(&name)))
            .map(|(_, p, _)| p.as_str())
    }

    /// `info.assets.get(kind)`.
    pub fn asset(&self, kind: &str) -> Asset {
        self.assets.iter().find(|(k, _)| *k == kind).and_then(|(_, a)| *a)
    }
}

/// Python's `str.splitlines()` of a text whose line breaks are `\r`, `\n` or `\r\n` only (anything else hands off).
fn splitlines(t: &str) -> PyResult<Vec<&str>> {
    if t.chars().any(|c| {
        matches!(
            c,
            '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    }) {
        return Err(Fail::Python);
    }
    let mut out = Vec::new();
    let mut rest = t;
    while !rest.is_empty() {
        match rest.find(['\r', '\n']) {
            None => {
                out.push(rest);
                break;
            }
            Some(i) => {
                out.push(&rest[..i]);
                let skip = if rest[i..].starts_with("\r\n") { 2 } else { 1 };
                rest = &rest[i + skip..];
            }
        }
    }
    Ok(out)
}

/// `bundle_path(root, target)`; round BFO-DATA4: on battlefield-opfor where its bundle registry resolves the target
/// (a module's layer before `engine\`, [`bc2_gamefs::game::resolve_bundle_ref`]).
fn bundle_path(root: &str, target: &str) -> PyResult<String> {
    let (where_, rel) = target.split_once(':').unwrap_or((target, ""));
    let package = where_.to_lowercase() == "package";
    let key = format!("{}:{rel}", if package { "package" } else { "game" });
    if let Some(p) = bc2_gamefs::game::resolve_bundle_ref(std::path::Path::new(root), &key) {
        return Ok(p.to_string_lossy().into_owned());
    }
    let game = bc2_navbuild::inputs::game_of(root);
    let base = if package {
        pyos::join(&game, &["Package"])?
    } else {
        pyos::join(&game, &["Dist", "win32"])?
    };
    let parts: Vec<&str> = rel.split('/').collect();
    pyos::join(&base, &parts)
}

/// `load_set(root, lv)`; round BFO-DATA4: the root's bundle registry ([`bc2_gamefs::game::package_mft`]:
/// battlefield-opfor's `cache\package.mft`).
pub fn load_set(root: &str, lv: &str) -> PyResult<Vec<(String, String, bool)>> {
    let mft = bc2_gamefs::game::package_mft(std::path::Path::new(root))
        .to_string_lossy()
        .into_owned();
    let data = pyos::read(&mft)?;
    let text = String::from_utf8_lossy(&data);
    let lines = splitlines(&text)?;
    let src = format!("BundleSource game:levels/{lv}/level-00.fbrb").to_lowercase();
    for (i, line) in lines.iter().enumerate() {
        if line.trim().to_lowercase() == src {
            let mut out = Vec::new();
            for x in &lines[i + 1..] {
                if !x.starts_with("BundleTarget ") {
                    break;
                }
                let t = x.split_once(' ').map_or("", |(_, r)| r).trim().to_owned();
                let p = bundle_path(root, &t)?;
                let ok = pyos::isfile(&p);
                out.push((t, p, ok));
            }
            return Ok(out);
        }
    }
    Ok(Vec::new())
}

/// The bundle's entry names in archive order, case kept, *deleted* markers left out (`_real_names`).
fn real_names(path: &str) -> PyResult<Vec<String>> {
    let h = bc2_formats::fbrb::entries_path(path).map_err(|_| Fail::Python)?;
    Ok(h.entries
        .into_iter()
        .filter(|e| !e.is_deleted())
        .map(|e| e.name)
        .collect())
}

/// One entry's bytes (`bundle_read(path, [name])[name]`).
fn bundle_entry(path: &str, name: &str) -> PyResult<Vec<u8>> {
    let mut got = bc2_gamefs::bundles::read_path(path, &[name.to_lowercase()]).map_err(|_| Fail::Python)?;
    got.pop().ok_or(Fail::Python)
}

/// `dbx.value(c)` (a value the core does not give hands off).
fn value(c: &Node<'_, '_>) -> PyResult<String> {
    c.value().map_err(|_| Fail::Python)
}

/// `_ref_partition(el, name)`.
fn ref_partition(el: &Node<'_, '_>, name: &str) -> Option<String> {
    let r = el.child(name)?.attr("ref")?;
    (r != "null" && r.contains('/')).then(|| r.rsplit_once('/').map_or(r, |(a, _)| a).to_lowercase())
}

/// `_refs(el, out)`.
fn refs(el: &Node<'_, '_>, out: &mut BTreeSet<String>) {
    for c in el.children() {
        if let Some(r) = c.attr("ref")
            && r != "null"
            && r.contains('/')
        {
            out.insert(r.rsplit_once('/').map_or(r, |(a, _)| a).to_lowercase());
        }
        if c.is_container() {
            refs(&c, out);
        }
    }
}

/// `ai_layer(info, data)`.
fn ai_layer(info: &mut LevelInfo, data: &[u8]) -> PyResult<()> {
    let f = parse_tree(data).map_err(|_| Fail::Python)?;
    for el in f.instances() {
        let t = el.attr("type").unwrap_or("").rsplit('.').next().unwrap_or("");
        match t {
            "LevelData" => {
                info.has_ai = match el.child("HasAI") {
                    Some(c) => Some(value(&c)? == "true"),
                    None => None,
                };
            }
            "SoldierSpawnEntityData" => {
                let v = |n: &str| -> PyResult<Option<String>> {
                    match el.child(n) {
                        Some(c) => Ok(Some(value(&c)?)),
                        None => Ok(None),
                    }
                };
                let team = match v("Team")?.as_deref() {
                    Some("Team1") => Some(1),
                    Some("Team2") => Some(2),
                    Some("TeamNeutral") => Some(0),
                    _ => None,
                };
                info.spawners.push(Spawner {
                    guid: el.attr("guid").unwrap_or("").to_owned(),
                    name: v("Name")?.unwrap_or_default(),
                    team,
                    ai: v("PlayerType")?.as_deref() == Some("SSAiPlayer"),
                    enabled: v("Enabled")?.as_deref() == Some("true"),
                    template: ref_partition(&el, "Template"),
                    kit: ref_partition(&el, "SoldierKit"),
                });
            }
            "AreaOrderEntityData" => info.area_orders += 1,
            _ => {}
        }
    }
    Ok(())
}

/// `game_level(root, lv, info)`: the AI layer, assets and load set from the game copy's bundles.
fn game_level(root: &str, lv: &str, info: &mut LevelInfo) -> PyResult<()> {
    info.load_set = load_set(root, lv)?;
    if info.load_set.is_empty() {
        info.notes.push(format!(
            "no BundleSource block for levels/{lv}/level-00.fbrb in package.mft"
        ));
    }
    let mut reals: HashMap<String, Vec<String>> = HashMap::new();
    for (t, p, ok) in info.load_set.clone() {
        if ok {
            let names = real_names(&p)?;
            info.entries
                .insert(p.clone(), names.iter().map(|n| n.to_lowercase()).collect());
            reals.insert(p, names);
        } else {
            info.notes.push(format!("load-set bundle not on disk: {t}"));
        }
    }
    let own: Vec<String> = info
        .load_set
        .iter()
        .filter(|(t, _, ok)| *ok && t.to_lowercase().contains(&format!("levels/{lv}/level-00.fbrb")))
        .map(|(_, p, _)| p.clone())
        .collect();
    let part = format!("levels/{lv}.dbx");
    let mut found = false;
    for p in &own {
        if info.entries[p].contains(&part) {
            let real = reals[p]
                .iter()
                .find(|n| n.to_lowercase() == part)
                .ok_or(Fail::Python)?
                .clone();
            let data = bundle_entry(p, &real)?;
            ai_layer(info, &data)?;
            let base = real.rsplit(['/', '\\']).next().unwrap_or(&real);
            base.get(..base.len().saturating_sub(4))
                .unwrap_or("")
                .clone_into(&mut info.name);
            info.level_partition_sha1 = Some(pyos::sha1_hex(&data));
            found = true;
            break;
        }
    }
    if !found {
        info.notes
            .push("the level partition was not found in its own bundles".to_owned());
    }
    for kind in ["Infantry", "Vehicle"] {
        let name = format!("levels/{lv}/precomputed/{}/sectoroffsets.dbx", kind.to_lowercase());
        let Some(holder) = own.iter().find(|p| info.entries[*p].contains(&name)) else {
            info.assets.push((kind, None));
            continue;
        };
        let real = reals[holder]
            .iter()
            .find(|n| n.to_lowercase() == name)
            .ok_or(Fail::Python)?
            .clone();
        let data = bundle_entry(holder, &real)?;
        let f = parse_tree(&data).map_err(|_| Fail::Python)?;
        let el = f.instances().next().ok_or(Fail::Python)?;
        let (Some(x), Some(z)) = (el.child("XOffset"), el.child("ZOffset")) else {
            return Err(Fail::Python); // 'unread' with the Python's message
        };
        let int = |s: String| -> PyResult<i64> {
            let t = s.trim();
            if t.is_empty() || !t.trim_start_matches(['-', '+']).bytes().all(|b| b.is_ascii_digit()) {
                return Err(Fail::Python);
            }
            t.parse().map_err(|_| Fail::Python)
        };
        info.assets.push((kind, Some((int(value(&x)?)?, int(value(&z)?)?))));
    }
    let tpls: BTreeSet<String> = info
        .spawners
        .iter()
        .filter(|s| s.ai)
        .filter_map(|s| s.template.clone())
        .collect();
    for tpl in tpls {
        let Some(holder) = info.in_load_set(&tpl).map(str::to_owned) else {
            info.template_refs.insert(tpl, None);
            continue;
        };
        let want = format!("{tpl}.dbx");
        let real = reals[&holder]
            .iter()
            .find(|n| n.to_lowercase() == want)
            .ok_or(Fail::Python)?
            .clone();
        let data = bundle_entry(&holder, &real)?;
        let f = parse_tree(&data).map_err(|_| Fail::Python)?;
        let mut out = BTreeSet::new();
        for el in f.instances() {
            refs(&el, &mut out);
        }
        out.remove(&tpl);
        info.template_refs.insert(tpl, Some(out.into_iter().collect()));
    }
    let inst = parityrow::pathdata_of(root, lv)?;
    info.installed = pyos::isfile(&inst).then_some(inst);
    Ok(())
}

/// `levelinfo.level_xml(root, lv)`: the converted partition, Package copy first.
fn level_xml(root: &str, lv: &str) -> PyResult<Option<String>> {
    for b in ["pkg", "dist"] {
        for f in pyos::glob(&pyos::join(
            &bc2_navbuild::inputs::work_of(root),
            &["levels", lv, b, "levels", "*.xml"],
        )?)? {
            if pyos::splitext(&pyos::basename(&f)?).0.to_lowercase() == lv {
                return Ok(Some(f));
            }
        }
    }
    Ok(None)
}

/// `classify.world(name)`: `mp_005` for `ONS_MP_005GR`, `MP_005SR`, `levels/ons_mp_005gr_3`; None.
fn world(name: &str) -> Option<String> {
    let s = name.to_lowercase();
    let mut r = s.strip_prefix("levels/").unwrap_or(&s);
    r = r.strip_prefix("ons_").or_else(|| r.strip_prefix("nam_")).unwrap_or(r);
    let head = r.get(..3)?;
    if head != "mp_" && head != "sp_" {
        return None;
    }
    let digits = r[3..].bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let mut end = 3 + digits;
    if r[end..].starts_with("_b") {
        end += 2;
    }
    Some(r[..end].to_owned())
}

/// `classify.vehicle_kind(blueprint)`.
fn vehicle_kind(bp: &str) -> &'static str {
    let b = bp.to_lowercase();
    for (key, kind) in [
        ("objects/vehicles/sea/", "sea"),
        ("objects/vehicles/air/", "air"),
        ("objects/vehicles/land/", "land"),
        ("objects/weapons/stationary/", "stationary weapon"),
    ] {
        if b.starts_with(key) {
            return kind;
        }
    }
    "other"
}

/// One loaded entity as classify reads it.
struct Ent<'n, 't, 'a> {
    e: &'n bc2_scene::scene::Entity,
    el: Option<Node<'t, 'a>>,
}

/// `_refs(e, name)`: the refs of a container field's items.
fn field_refs(el: Option<&Node<'_, '_>>, name: &str) -> Vec<String> {
    let Some(c) = el.and_then(|e| e.child(name)) else {
        return Vec::new();
    };
    c.children()
        .filter_map(|i| {
            i.attr("ref")
                .filter(|r| !r.is_empty() && *r != "null")
                .map(str::to_owned)
        })
        .collect()
}

/// `_value(e, name)`.
fn field_value(el: Option<&Node<'_, '_>>, name: &str) -> PyResult<Option<String>> {
    match el.and_then(|e| e.child(name)) {
        Some(c) if !c.is_container() => Ok(Some(value(&c)?)),
        _ => Ok(None),
    }
}

/// `classify.spawn_classes(entities, lv)`: {entity index: (class, reason)} of the soldier spawns.
fn spawn_classes(ents: &[Ent<'_, '_, '_>], lv: &str) -> PyResult<HashMap<usize, (String, String)>> {
    let mut by_guid: HashMap<String, usize> = HashMap::new();
    for (k, e) in ents.iter().enumerate() {
        by_guid.insert(e.e.guid.to_lowercase(), k);
    }
    let here = world(lv);
    let mut parent: HashMap<usize, usize> = HashMap::new();
    for (k, e) in ents.iter().enumerate() {
        for r in field_refs(e.el.as_ref(), "AlternativeSpawnPoints") {
            if let Some(&c) = by_guid.get(&r.to_lowercase()) {
                parent.insert(ents[c].e.index, k);
            }
        }
    }
    let own = |e: &Ent<'_, '_, '_>| -> PyResult<Option<(String, String)>> {
        let veh = field_refs(e.el.as_ref(), "Vehicle");
        if let Some(v0) = veh.first() {
            let v = by_guid.get(&v0.to_lowercase()).map(|&k| &ents[k]);
            let c = v.and_then(|v| v.el.as_ref()).and_then(|el| el.child("Vehicle"));
            let bp = match c.and_then(|c| c.attr("ref")).filter(|r| !r.is_empty()) {
                Some(r) => r.rsplit_once('/').map_or(r, |(a, _)| a).to_owned(),
                None => String::new(),
            };
            let what = if bp.is_empty() {
                "a vehicle".to_owned()
            } else {
                bp.clone()
            };
            return Ok(Some((
                format!("vehicle: {}", vehicle_kind(&bp)),
                format!("starts in {what}"),
            )));
        }
        let sid = field_value(e.el.as_ref(), "LocationNameSid")?;
        let w = sid.as_deref().and_then(world);
        if let (Some(h), Some(w)) = (&here, &w)
            && w != h
        {
            return Ok(Some((
                OTHER_MAP_UNSURE.to_owned(),
                format!("LocationNameSid {}", sid.unwrap_or_default()),
            )));
        }
        Ok(None)
    };
    let mut out = HashMap::new();
    for e in ents {
        if e.e.category != "soldier spawn" {
            continue;
        }
        let mut cls = own(e)?;
        if cls.is_none()
            && let Some(&pk) = parent.get(&e.e.index)
        {
            let pe = &ents[pk];
            if let Some(p) = own(pe)? {
                cls = Some((
                    p.0,
                    format!(
                        "alternate point of \"{}\": {}",
                        pe.e.name.as_deref().unwrap_or("None"),
                        p.1
                    ),
                ));
            }
        }
        let alts = field_refs(e.el.as_ref(), "AlternativeSpawnPoints");
        if cls.is_none() && !alts.is_empty() {
            cls = Some((
                "spawner marker".to_owned(),
                format!("its {} alternate points are tested instead", alts.len()),
            ));
        }
        out.insert(e.e.index, cls.unwrap_or_else(|| (INFANTRY.to_owned(), String::new())));
    }
    Ok(out)
}

/// `classify.target_class(e, rush_like)`.
fn target_class(e: &bc2_scene::scene::Entity, rush_like: bool) -> (&'static str, &'static str) {
    if e.short_type == "MissionObjectiveEntityData" {
        return ("objective marker", "a HUD marker");
    }
    if e.short_type == "CapturePointEntityData" && rush_like {
        return ("base", "a deployment base on a level with M-COM stations");
    }
    (INFANTRY, "")
}

/// `points(root, lv, info)`: spawns, AI targets and orders from the prepared level (`level.load`, geometry off).
fn points(root: &str, lv: &str, info: &mut LevelInfo) -> PyResult<()> {
    let base = pyos::join(&bc2_navbuild::inputs::work_of(root), &["levels", lv])?;
    if !pyos::isdir(&pyos::join2(&base, "dist")?) {
        return Err(Fail::Python); // level.load prepares the level first (NavKit's prepare)
    }
    let mut bases = vec![pyos::join2(&base, "pkg")?, pyos::join2(&base, "dist")?];
    for d in pyos::glob(&pyos::join(
        &bc2_navbuild::inputs::work_of(root),
        &["navkit", "common", "*"],
    )?)? {
        if pyos::isdir(&d) {
            bases.push(d);
        }
    }
    let mut part = None;
    for b in &bases[..2] {
        for pf in pyos::glob(&pyos::join(b, &["levels", "*.dbx"])?)? {
            if pyos::splitext(&pyos::basename(&pf)?).0.to_lowercase() == lv && part.is_none() {
                part = Some(pf);
            }
        }
    }
    let part = part.ok_or(Fail::Python)?;
    let level_name = pyos::splitext(&pyos::basename(&part)?).0;
    let opts = bc2_scene::scene::LoadOptions::new(
        level_name.clone(),
        std::path::PathBuf::from(&part),
        bases.iter().map(std::path::PathBuf::from).collect(),
    );
    let sc = bc2_scene::scene::load(&opts).map_err(|_| Fail::Python)?;
    let data = pyos::read(&part)?;
    let tree = parse_tree(&data).map_err(|_| Fail::Python)?;
    let instances: Vec<Node<'_, '_>> = tree.instances().collect();
    let mut ents = Vec::with_capacity(sc.entities.len());
    for e in &sc.entities {
        let el = match e.source {
            bc2_scene::scene::Source::Instance { instance } => Some(*instances.get(instance).ok_or(Fail::Python)?),
            bc2_scene::scene::Source::GroupMember { .. } => return Err(Fail::Python),
        };
        ents.push(Ent { e, el });
    }
    if info.name.is_empty() {
        info.name.clone_from(&level_name);
    }
    let spawn_cls = spawn_classes(&ents, lv)?;
    let is_mcom = |e: &bc2_scene::scene::Entity| {
        e.category == "objective"
            && e.blueprint
                .as_deref()
                .unwrap_or("")
                .starts_with("objects/objects/mpobjective")
    };
    let rush_like = sc.entities.iter().any(is_mcom);
    let mut seen: BTreeSet<(String, i64, i64, i64)> = BTreeSet::new();
    let mut add = |list: &mut Vec<Point>, kind: &str, e: &bc2_scene::scene::Entity, cls: (&str, &str)| {
        let Some(p) = e.position() else { return };
        if !p.iter().any(|c| c.abs() > 1e-3) {
            return;
        }
        let r = |v: f64| v.round_ties_even() as i64;
        let key = (kind.to_owned(), r(p[0]), r(p[1]), r(p[2]));
        if !seen.insert(key) {
            return;
        }
        list.push(Point::new(
            kind,
            e.name.as_deref().unwrap_or(""),
            p,
            e.team.map(i64::from),
            cls,
        ));
    };
    let (mut sources, mut targets) = (Vec::new(), Vec::new());
    for e in &sc.entities {
        if e.category == "soldier spawn" {
            let c = spawn_cls.get(&e.index);
            let cls = c.map_or((INFANTRY, ""), |(a, b)| (a.as_str(), b.as_str()));
            add(&mut sources, "spawn", e, cls);
            continue;
        }
        let cls = target_class(e, rush_like);
        if e.short_type == "AreaOrderEntityData" {
            add(&mut targets, "AreaOrder", e, cls);
        } else if is_mcom(e) {
            add(&mut targets, "M-COM", e, cls);
        } else if e.short_type == "CapturePointEntityData" {
            add(&mut targets, "capture point", e, cls);
        } else if e.short_type == "MissionObjectiveEntityData" {
            add(&mut targets, "objective", e, cls);
        }
    }
    info.sources = sources;
    info.targets = targets;
    if let Some(x) = level_xml(root, lv)? {
        let text = bc2_navbuild::navparity::universal_text(&pyos::read(&x)?);
        for (kind, name, p) in bc2_navbuild::navparity::order_points_named(&text).ok_or(Fail::Python)? {
            info.orders.push(Point::new(&kind, &name, p, None, (INFANTRY, "")));
        }
        let dbxp = format!("{}.dbx", &x[..x.len() - 4]);
        if let Some(sha) = &info.level_partition_sha1
            && pyos::isfile(&dbxp)
            && &pyos::sha1_hex(&pyos::read(&dbxp)?) != sha
        {
            info.notes.push(format!(
                "the prepared level ({}) differs from the game copy's level partition - points are from the prepared \
                 copy; re-prepare it (navkit.py prepare {lv}) if the game copy was changed on purpose",
                pyos::relpath(&dbxp, root)?
            ));
        }
    } else {
        info.notes
            .push("no converted level XML (navkit.py prepare): orders not read".to_owned());
    }
    // the Python notes an error here ("terrain not read: ..."): its message is the Python's, so it decides
    info.heightfield = bc2_navbuild::inputs::level_terrain(root, lv, &fbrbtool).map_err(|_| Fail::Python)?;
    info.water = bc2_navbuild::inputs::level_water(root, lv, &fbrbtool).map_err(|_| Fail::Python)?;
    Ok(())
}

/// An in-process `FbrbTool` run (the terrain's unpack), logged as the Python's tool runs are.
fn fbrbtool(args: &[String]) -> i32 {
    let logp = crate::pylog::log_path("fbrbtool");
    let o = bc2_tools::fbrbtool::run(args, logp.as_deref());
    crate::pylog::append(logp.as_deref(), "fbrbtool", args, &o.log);
    o.code
}

/// `gather(root, lv)`.
pub fn gather(root: &str, lv: &str) -> PyResult<LevelInfo> {
    let mut info = LevelInfo::default();
    game_level(root, lv, &mut info)?;
    points(root, lv, &mut info)?;
    Ok(info)
}

/// `_is_dice(path)`: DICE's file (its first sectors built 2009-2010), not a NavKit build.
fn is_dice(path: &str) -> bool {
    let Ok(data) = pyos::read(path) else { return false };
    let Ok(f) = bc2_formats::hpd::parse(&data) else {
        return false;
    };
    !f.sectors.is_empty() && f.sectors.iter().take(5).all(|s| s.date < 200_000)
}

/// `pathdata_files(root, lv, which, navkit_source)`: [(key, path)] of the files that exist.
pub fn pathdata_files(root: &str, lv: &str, which: &[String], navkit: &str) -> PyResult<Vec<(String, String)>> {
    let mut out = Vec::new();
    let dice = parityrow::reference_of(root, lv)?;
    let inst = parityrow::pathdata_of(root, lv)?;
    for key in which {
        if key == "dice" {
            if let Some(d) = &dice
                && pyos::isfile(d)
                && is_dice(d)
            {
                out.push(("dice".to_owned(), d.clone()));
            }
        } else if key == "installed" {
            let differs = match &dice {
                None => true,
                Some(d) => pyos::abspath(&inst)? != pyos::abspath(d)?,
            };
            if pyos::isfile(&inst) && differs {
                out.push(("installed".to_owned(), inst.clone()));
            }
        } else if key == "navkit" {
            let regress = pyos::join(
                &bc2_navbuild::inputs::work_of(root),
                &["navkit", "regress", &format!("{lv}.hpd")],
            )?;
            let build = pyos::join(&bc2_navbuild::inputs::work_of(root), &["navkit", lv, "pathdata.hpd"])?;
            let cands = match navkit {
                "regress" => vec![regress],
                "build" => vec![build],
                "auto" => vec![regress, build],
                other => vec![other.replace("{lv}", lv)],
            };
            if let Some(p) = cands.into_iter().find(|p| pyos::isfile(p)) {
                out.push(("navkit".to_owned(), p));
            }
        }
    }
    Ok(out)
}

/// `levelinfo.sha1(path)`.
pub fn sha1(path: &str) -> PyResult<String> {
    Ok(pyos::sha1_hex(&pyos::read(path)?))
}

// ------------------------------------------------------------------------------------------------ classify.Ground

/// `classify.Ground`: terrain, water and the reference's walkable cells under a point.
pub struct Ground<'a> {
    hf: Option<&'a bc2_formats::terrain::Heightfield>,
    tri: Vec<[[f64; 3]; 3]>,
    lo: Vec<[f64; 2]>,
    hi: Vec<[f64; 2]>,
    cells: Option<bc2_harness::graph::CellIndex>,
}

impl<'a> Ground<'a> {
    /// `Ground(nav, heightfield, water)`.
    pub fn new(nav: Option<&bc2_navbuild::navdata::NavData>, info: &'a LevelInfo) -> PyResult<Self> {
        let mut g = Self {
            hf: info.heightfield.as_ref(),
            tri: Vec::new(),
            lo: Vec::new(),
            hi: Vec::new(),
            cells: None,
        };
        if let Some((v, t)) = &info.water {
            for tr in t {
                let mut abc = [[0.0; 3]; 3];
                for (k, &i) in tr.iter().enumerate() {
                    abc[k] = *usize::try_from(i).ok().and_then(|i| v.get(i)).ok_or(Fail::Python)?;
                }
                let lo = [
                    abc[0][0].min(abc[1][0]).min(abc[2][0]),
                    abc[0][2].min(abc[1][2]).min(abc[2][2]),
                ];
                let hi = [
                    abc[0][0].max(abc[1][0]).max(abc[2][0]),
                    abc[0][2].max(abc[1][2]).max(abc[2][2]),
                ];
                if abc.iter().flatten().any(|c| c.is_nan()) {
                    return Err(Fail::Python);
                }
                g.tri.push(abc);
                g.lo.push(lo);
                g.hi.push(hi);
            }
        }
        if let Some(n) = nav
            && !n.cell_ij.is_empty()
        {
            let xz: Vec<[f64; 2]> = (0..n.cell_ij.len()).map(|k| n.cell_xz(k)).collect();
            g.cells = Some(bc2_harness::graph::CellIndex::new(xz, n.cell_y.clone(), 4.0));
        }
        Ok(g)
    }

    fn terrain(&self, x: f64, z: f64) -> Option<f64> {
        let hf = self.hf?;
        let (mn, mx) = (hf.min.map(f64::from), hf.max.map(f64::from));
        if !(mn[0] <= x && x <= mx[0] && mn[2] <= z && z <= mx[2]) {
            return None;
        }
        Some(hf.height(x, z))
    }

    fn water_surface(&self, x: f64, z: f64) -> Option<f64> {
        let mut best: Option<f64> = None;
        for (k, t) in self.tri.iter().enumerate() {
            let (lo, hi) = (self.lo[k], self.hi[k]);
            if !(lo[0] <= x && x <= hi[0] && lo[1] <= z && z <= hi[1]) {
                continue;
            }
            let [[ax, ay, az], [bx, by, bz], [cx, cy, cz]] = *t;
            let d = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
            if d.abs() < 1e-9 {
                continue;
            }
            let l1 = ((bz - cz) * (x - cx) + (cx - bx) * (z - cz)) / d;
            let l2 = ((cz - az) * (x - cx) + (ax - cx) * (z - cz)) / d;
            let l3 = 1.0 - l1 - l2;
            if l1.min(l2).min(l3) >= -1e-6 {
                let y = l1 * ay + l2 * by + l3 * cy;
                best = Some(best.map_or(y, |b: f64| b.max(y)));
            }
        }
        best
    }

    fn cells(&self, x: f64, z: f64) -> PyResult<Vec<f64>> {
        match &self.cells {
            None => Ok(Vec::new()),
            Some(ix) => ix.cells(x, z, COLUMN_XZ).ok_or(Fail::Python),
        }
    }

    fn stands(&self, p: [f64; 3]) -> PyResult<bool> {
        let c = self.cells(p[0], p[2])?;
        Ok(!c.is_empty() && c.iter().map(|h| (h - p[1]).abs()).fold(f64::INFINITY, f64::min) <= 2.5)
    }

    #[allow(clippy::many_single_char_names, reason = "3D coordinates x, y, z and heights t, w")]
    fn classify(&self, p: [f64; 3]) -> PyResult<(String, String)> {
        let [x, y, z] = p;
        let cells = self.cells(x, z)?;
        let standing = cells.iter().any(|h| (h - y).abs() <= 2.5);
        let t = self.terrain(x, z);
        let w = self.water_surface(x, z);
        if let Some(w) = w
            && !standing
            && t.is_none_or(|t| w - t >= WATER_DEPTH)
            && (y - w).abs() <= WATER_DY
        {
            let deep = t.map_or_else(String::new, |t| format!(", {:.0} m deep", w - t));
            return Ok(("water".to_owned(), format!("water surface {w:.0} m{deep}")));
        }
        let mut under: Vec<f64> = t.into_iter().chain(w).collect();
        under.extend(cells.iter().copied().filter(|h| *h <= y + 2.5));
        if !under.is_empty() {
            let top = under.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if y - top > AIR_DY {
                return Ok((
                    "airborne".to_owned(),
                    format!("{:.0} m above the ground, water or path data beneath", y - top),
                ));
            }
        }
        Ok((INFANTRY.to_owned(), String::new()))
    }
}

/// `classify.by_ground(points, ground)`.
pub fn by_ground(points: &mut [Point], ground: &Ground<'_>) -> PyResult<()> {
    for p in points {
        if p.cls == OTHER_MAP_UNSURE {
            if ground.stands(p.pos)? {
                INFANTRY.clone_into(&mut p.cls);
                p.why = String::new();
            } else {
                "other map".clone_into(&mut p.cls);
                continue;
            }
        }
        if p.cls == INFANTRY {
            let (c, w) = ground.classify(p.pos)?;
            p.cls = c;
            p.why = w;
        }
    }
    Ok(())
}

/// `classify.split(points)`: (infantry points, [(class, count)] of the others in first-seen order).
pub fn split(points: &[Point]) -> (Vec<Point>, Vec<(String, i128)>) {
    let keep = points.iter().filter(|p| p.cls == INFANTRY).cloned().collect();
    let mut counts: Vec<(String, i128)> = Vec::new();
    for p in points.iter().filter(|p| p.cls != INFANTRY) {
        match counts.iter_mut().find(|(k, _)| *k == p.cls) {
            Some(c) => c.1 += 1,
            None => counts.push((p.cls.clone(), 1)),
        }
    }
    (keep, counts)
}

/// `classify.excluded_text(counts)`.
pub fn excluded_text(counts: &[(String, i128)]) -> String {
    let mut v: Vec<&(String, i128)> = counts.iter().collect();
    v.sort_by_key(|(_, n)| -n);
    v.iter().map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worlds_as_the_regex() {
        assert_eq!(world("ONS_MP_005GR").as_deref(), Some("mp_005"));
        assert_eq!(world("MP_005SR").as_deref(), Some("mp_005"));
        assert_eq!(world("levels/ons_mp_005gr_3").as_deref(), Some("mp_005"));
        assert_eq!(world("sp_004_b").as_deref(), Some("sp_004_b"));
        assert_eq!(world("nam_mp_002").as_deref(), Some("mp_002"));
        assert_eq!(world("mp_x"), None);
        assert_eq!(world(""), None);
    }

    #[test]
    fn lines_as_splitlines() {
        assert_eq!(splitlines("a\r\nb\rc\n\nd").ok(), Some(vec!["a", "b", "c", "", "d"]));
        assert_eq!(splitlines("a\n").ok(), Some(vec!["a"]));
        assert!(splitlines("a\x0cb").is_err());
    }
}
