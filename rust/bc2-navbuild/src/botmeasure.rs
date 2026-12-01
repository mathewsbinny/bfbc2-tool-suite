//! The bot navigation measurement gate (round BOT-MEAS1, `spec/transforms/botmeasure.md`, BOTM-*): how well bots
//! can walk a level on a path-data file, measured offline, and a stored baseline the numbers must not fall below.
//!
//! - [`Points`]: a level's spawn points and objectives - from its prepared level XML ([`points_from_level_xml`]:
//!   the `AlternateSpawnEntityData` spawns; the M-COMs on Rush, else the capturable points) or from a stock-MP
//!   configuration ([`points_from_config`]: its spawners and orders, with their Rush stages).
//! - [`measure`]: per file the graph's figures (islands, the main network's share, walkable and main area, one-way
//!   traps) and the routes: every spawn to every objective of its stage, and on Rush every stage's objectives to the
//!   next stage's - found, median length and detour, the time to walk and to sprint them.
//! - [`parity`]: the same figures against a reference file of the same world (DICE's), as a column.
//! - [`gate`]: a measured [`Results`] against a stored baseline; every loss beyond the [`Tolerance`] is named.
//!
//! The method is round BOT0's (`_rounds/bot0/measurements/gridnav.py`'s `mesh_measure` and `points_from_xml.py`,
//! scratch references, not called): the files read as the editor's AI workspace reads them ([`crate::navdata`]),
//! points joined to the route graph as the path test joins them (15 m across, 4 m up), routes by its A*
//! ([`crate::astar`]), and the figures rounded as BOT0's report rounded them (Python's `round`, [`pymath::round_to`]),
//! so BOT0's numbers come out again (rust/BENCHMARKS.md, "BOT-MEAS1").

#![allow(
    clippy::many_single_char_names,
    reason = "coordinates (x, y, z), points (p, q) and the reference's own names"
)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::astar::Norm;
use crate::navdata::{self, NavData, SMALL_ISLAND};
use crate::pymath;

/// The walking speed the times are given for (m/s).
pub const RUN_SPEED: f64 = 3.5;
/// The sprinting speed (m/s).
pub const SPRINT_SPEED: f64 = 6.3;
/// One walkable cell's area (m²): the 0.8 m grid's.
pub const CELL_AREA: f64 = 0.64;
/// The results' format name.
pub const FORMAT: &str = "bfbc2-botmeasure";
/// The results' format version.
pub const VERSION: u32 = 1;

/// A spawn point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spawn {
    /// Its id (the guid's first 8 characters, or the configuration's id).
    pub id: String,
    /// Its team (`TeamX` when the level XML does not say).
    pub team: String,
    /// Its position.
    pub pos: [f64; 3],
    /// Its Rush stage, if any.
    pub stage: Option<i64>,
}

/// An objective: an M-COM or a capturable point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Objective {
    /// What it is: the capture point's name, `MCOM_<guid>`, or the configuration's objective.
    pub key: String,
    /// Its Rush stage, if any.
    pub stage: Option<i64>,
    /// Its position.
    pub pos: [f64; 3],
}

/// A level's points: the spawns and the objectives (one per objective and stage).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Points {
    /// Where they were read from (a file name, no folder).
    pub source: String,
    /// The spawns.
    pub spawns: Vec<Spawn>,
    /// The objectives, in their first order, one per (objective, stage).
    pub objectives: Vec<Objective>,
}

impl Points {
    /// BOTM-PTS-3: the routes measured - every spawn to every objective of its stage (a point without a stage goes
    /// with every stage), spawn after spawn.
    #[must_use]
    pub fn pairs(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (si, s) in self.spawns.iter().enumerate() {
            for (oi, o) in self.objectives.iter().enumerate() {
                if s.stage.is_none() || o.stage.is_none() || s.stage == o.stage {
                    out.push((si, oi));
                }
            }
        }
        out
    }

    /// BOTM-PTS-3: the Rush advances - each staged objective to every objective of the next stage.
    #[must_use]
    pub fn advances(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (a, oa) in self.objectives.iter().enumerate() {
            let Some(sa) = oa.stage else { continue };
            for (b, ob) in self.objectives.iter().enumerate() {
                if ob.stage == Some(sa + 1) {
                    out.push((a, b));
                }
            }
        }
        out
    }

    /// One objective per (objective, stage), the first kept (BOTM-PTS-3).
    fn dedup(raw: Vec<Objective>) -> Vec<Objective> {
        let mut seen = std::collections::HashSet::new();
        raw.into_iter()
            .filter(|o| seen.insert((o.key.clone(), o.stage)))
            .collect()
    }
}

/// The first `n` characters of `s`.
fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// The level partition's XML patterns (`DbxEdit xml`'s text): instances, a transform, a base's lock, a name, the
/// M-COM blueprints (any case) and one event connection (source, target, their events' names).
fn xml_patterns() -> Option<&'static [Regex; 6]> {
    static RES: std::sync::OnceLock<Option<[Regex; 6]>> = std::sync::OnceLock::new();
    RES.get_or_init(|| {
        Some([
            Regex::new(r#"(?s)<instance guid="([^"]+)" type="([^"]+)">(.*?)</instance>"#).ok()?,
            Regex::new(r#"<complex name="Transform">([^<]+)</complex>"#).ok()?,
            Regex::new(r#"<field name="UnableToChangeTeam">true"#).ok()?,
            Regex::new(r#"<field name="Name">([^<]*)</field>"#).ok()?,
            Regex::new(r"(?i)mpobjective/mpobjective|mp_objective_vietnam/").ok()?,
            Regex::new(concat!(
                r#"(?s)<field ref="([^"]*)" name="Source"\s*/>\s*<field ref="([^"]*)" name="Target"\s*/>\s*"#,
                r#"<complex name="SourceEvent">\s*<field name="Name">([^<]*)</field>.*?</complex>\s*"#,
                r#"<complex name="TargetEvent">\s*<field name="Name">([^<]*)</field>"#
            ))
            .ok()?,
        ])
    })
    .as_ref()
}

/// One event connection of the level partition: source and target (upper-case guids, the reference's last part),
/// the source's and the target's event names.
type Event<'a> = (String, String, &'a str, &'a str);

/// BOTM-PTS-4: the Rush stage (0, 1, ...) of each M-COM, from the level's own stage logic (GAME-RUSH-1, GAME-RUSH-2):
/// an M-COM's `onDestroyed` triggers its stage counters (`MultipleTriggerEntityData`, `Trigger`); a counter's
/// `OnTrigger` enables the next stage's counter (`Enable`). The longest enable chain of fed counters is the stage
/// order (the per-team relay counters stand alone), the first chain of that length in the events' order; an M-COM's
/// stage is the first chain counter it feeds. An M-COM that feeds none has no stage.
fn rush_stages(
    events: &[Event<'_>],
    ty: &std::collections::HashMap<String, &str>,
    mcoms: &std::collections::HashSet<String>,
) -> (std::collections::HashMap<String, i64>, Vec<String>) {
    const MT: &str = "MultipleTriggerEntityData";
    let is_mt = |g: &str| ty.get(g).is_some_and(|t| *t == MT);
    let mut feeds: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    let mut fed_order: Vec<&str> = Vec::new();
    for (s, d, se, te) in events {
        if mcoms.contains(s) && *se == "onDestroyed" && *te == "Trigger" && is_mt(d) {
            if !fed_order.contains(&d.as_str()) {
                fed_order.push(d);
            }
            feeds.entry(s.as_str()).or_default().push(d);
        }
    }
    let mut enabled_by: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    let mut next: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for (s, d, se, te) in events {
        if *se == "OnTrigger"
            && *te == "Enable"
            && s != d
            && fed_order.contains(&s.as_str())
            && fed_order.contains(&d.as_str())
            && !enabled_by.contains_key(d.as_str())
            && !next.contains_key(s.as_str())
        {
            enabled_by.insert(d, s);
            next.insert(s, d);
        }
    }
    let mut chain: Vec<&str> = Vec::new();
    for &h in fed_order.iter().filter(|t| !enabled_by.contains_key(*t)) {
        let mut c = vec![h];
        while let Some(&n) = c.last().and_then(|l| next.get(l)) {
            if c.contains(&n) {
                break;
            }
            c.push(n);
        }
        if c.len() > chain.len() {
            chain = c;
        }
    }
    let mut out = std::collections::HashMap::new();
    #[allow(
        clippy::iter_over_hash_type,
        reason = "each M-COM's own stage, the same in any order"
    )]
    for (m, fs) in &feeds {
        if let Some(i) = chain.iter().position(|c| fs.contains(c)) {
            out.insert((*m).to_owned(), i64::try_from(i).unwrap_or(i64::MAX));
        }
    }
    (out, chain.into_iter().map(str::to_owned).collect())
}

/// The guids an instance's array `name` lists (`<item ref=...>`, each reference's last part in upper case).
fn array_refs(body: &str, name: &str) -> Vec<String> {
    let open = format!("<array name=\"{name}\">");
    let Some((_, rest)) = body.split_once(&open) else {
        return Vec::new();
    };
    let inner = rest.split_once("</array>").map_or(rest, |(a, _)| a);
    inner
        .split("<item ref=\"")
        .skip(1)
        .filter_map(|s| s.split_once('"').map(|(r, _)| r))
        .filter(|r| *r != "null")
        .map(|r| r.rsplit('/').next().unwrap_or(r).to_ascii_uppercase())
        .collect()
}

/// A field's first value in an instance's text (`<field name="...">value</field>`).
fn field<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<field name=\"{name}\">");
    let (_, rest) = body.split_once(&open)?;
    rest.split_once("</field>").map(|(v, _)| v)
}

/// BOTM-PTS-4: each alternate spawn's Rush stages and team, from the same stage logic as the M-COMs': the spawn
/// bases (`CapturePointEntityData`) and soldier spawns (`SoldierSpawnEntityData`) start as their `Enabled` field
/// says; stage k (k > 0) begins with stage k - 1's counter's `OnTrigger` events and then stage k's counter's
/// `OnEnabled` events (stage 0 with its counter's `OnEnabled`), each `Enable` / `Disable` aimed at a base or a
/// soldier spawn applied in the events' order. In a stage, a soldier spawn a base lists is in use while one of its
/// bases is enabled and no event has disabled the spawn itself since it was last enabled; a soldier spawn no base
/// lists is in use while it is enabled. An alternate spawn is in a stage when a soldier spawn in use lists it
/// (`AlternativeSpawnPoints`), with that soldier spawn's `Team`. Empty when there is no stage chain.
fn spawn_stages(
    events: &[Event<'_>],
    all: &[(String, &str, &str)],
    ty: &std::collections::HashMap<String, &str>,
    chain: &[String],
) -> std::collections::HashMap<String, Vec<(i64, String)>> {
    use std::collections::HashMap;
    let mut out: HashMap<String, Vec<(i64, String)>> = HashMap::new();
    if chain.is_empty() {
        return out;
    }
    let body: HashMap<&str, &str> = all.iter().map(|(g, _, b)| (g.as_str(), *b)).collect();
    let is = |g: &str, t: &str| ty.get(g).is_some_and(|x| *x == t);
    let (cp, ss) = ("CapturePointEntityData", "SoldierSpawnEntityData");
    let enabled = |g: &str| body.get(g).and_then(|b| field(b, "Enabled")) == Some("true");
    // the bases and their soldier spawns, in the partition's order
    let bases: Vec<&str> = all
        .iter()
        .filter(|(g, _, _)| is(g, cp))
        .map(|(g, _, _)| g.as_str())
        .collect();
    let spawners: Vec<&str> = all
        .iter()
        .filter(|(g, _, _)| is(g, ss))
        .map(|(g, _, _)| g.as_str())
        .collect();
    let mut listed_by: HashMap<String, Vec<&str>> = HashMap::new();
    for &b in &bases {
        for s in array_refs(body.get(b).copied().unwrap_or_default(), "Spawners") {
            listed_by.entry(s).or_default().push(b);
        }
    }
    let mut base_on: HashMap<&str, bool> = bases.iter().map(|&b| (b, enabled(b))).collect();
    // a listed spawn's own state counts only once an event set it; an unlisted one's starts as its field
    let mut own: HashMap<&str, Option<bool>> = spawners
        .iter()
        .map(|&s| (s, (!listed_by.contains_key(s)).then(|| enabled(s))))
        .collect();
    let apply = |src: &str, sev: &str, base_on: &mut HashMap<&str, bool>, own: &mut HashMap<&str, Option<bool>>| {
        for (s, d, se, te) in events {
            if s != src || *se != sev || !(*te == "Enable" || *te == "Disable") {
                continue;
            }
            let on = *te == "Enable";
            if let Some(v) = base_on.get_mut(d.as_str()) {
                *v = on;
            } else if let Some(v) = own.get_mut(d.as_str()) {
                *v = Some(on);
            }
        }
    };
    for (k, counter) in chain.iter().enumerate() {
        if let Some(prev) = k.checked_sub(1).and_then(|p| chain.get(p)) {
            apply(prev, "OnTrigger", &mut base_on, &mut own);
        }
        apply(counter, "OnEnabled", &mut base_on, &mut own);
        let stage = i64::try_from(k).unwrap_or(i64::MAX);
        for &s in &spawners {
            let own_state = own.get(s).copied().flatten();
            let in_use = match listed_by.get(s) {
                Some(bs) => bs.iter().any(|b| base_on.get(b).copied().unwrap_or(false)) && own_state != Some(false),
                None => own_state == Some(true),
            };
            if !in_use {
                continue;
            }
            let b = body.get(s).copied().unwrap_or_default();
            let team = field(b, "Team").unwrap_or("TeamX").to_owned();
            for a in array_refs(b, "AlternativeSpawnPoints") {
                let e = out.entry(a).or_default();
                if !e.iter().any(|(st, t)| *st == stage && *t == team) {
                    e.push((stage, team.clone()));
                }
            }
        }
    }
    out
}

/// The partition's event connections in order (BOTM-PTS-4), each reference's last part in upper case.
fn level_events<'a>(event: &Regex, text: &'a str) -> Vec<Event<'a>> {
    let last_upper = |r: &str| r.rsplit('/').next().unwrap_or(r).to_ascii_uppercase();
    event
        .captures_iter(text)
        .filter_map(|c| {
            Some((
                last_upper(c.get(1)?.as_str()),
                last_upper(c.get(2)?.as_str()),
                c.get(3)?.as_str(),
                c.get(4)?.as_str(),
            ))
        })
        .collect()
}

/// BOTM-PTS-1: the points of a prepared level partition's XML (`DbxEdit xml`'s text): each instance with a
/// `Transform` away from the origin - an `AlternateSpawnEntityData` is a spawn; a `CapturePointEntityData` that can
/// change team is an objective by its `Name`; an M-COM (BOTM-PTS-4: a `ReferenceObjectData` whose events reach an
/// arm / defuse `GameInteractionEntityData`, or of the M-COM blueprints `mpobjective/mpobjective`, any case, and
/// Vietnam's `mp_objective_vietnam`) is an objective with its Rush stage. When the level has M-COMs (Rush), they are
/// its objectives and the capture points (its bases) are not.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "level XML extraction keeps all entity filters together"
)]
pub fn points_from_level_xml(text: &str, source: &str) -> Points {
    let Some([inst, transform, locked, name, mcom_bp, event]) = xml_patterns() else {
        return Points::default();
    };
    let events = level_events(event, text);
    let all: Vec<(String, &str, &str)> = inst
        .captures_iter(text)
        .filter_map(|c| {
            Some((
                c.get(1)?.as_str().to_ascii_uppercase(),
                c.get(2)?.as_str(),
                c.get(3)?.as_str(),
            ))
        })
        .collect();
    let ty: std::collections::HashMap<String, &str> = all
        .iter()
        .map(|(g, t, _)| (g.clone(), t.rsplit('.').next().unwrap_or(t)))
        .collect();
    let interacts: std::collections::HashSet<&str> = events
        .iter()
        .filter(|(_, d, _, _)| ty.get(d).is_some_and(|t| *t == "GameInteractionEntityData"))
        .map(|(s, _, _, _)| s.as_str())
        .collect();
    let mut spawns = Vec::new();
    let mut orders: Vec<Objective> = Vec::new();
    let mut mcoms: Vec<(String, usize)> = Vec::new();
    for (guid, typ, body) in &all {
        let (typ, body) = (*typ, *body);
        let Some(t) = transform.captures(body).and_then(|t| t.get(1)) else {
            continue;
        };
        let v: Option<Vec<f64>> = t.as_str().split('/').map(|x| x.trim().parse().ok()).collect();
        let Some(&[x, y, z]) = v.as_deref().and_then(|v| v.get(12..15)) else {
            continue;
        };
        let pos = [x, y, z];
        if !pos.iter().any(|c| c.abs() > 1e-3) {
            continue;
        }
        let id = head(guid, 8);
        if typ.ends_with(".AlternateSpawnEntityData") {
            spawns.push((
                guid.clone(),
                Spawn {
                    id,
                    team: "TeamX".into(),
                    pos,
                    stage: None,
                },
            ));
        } else if typ.ends_with(".CapturePointEntityData") {
            if locked.is_match(body) {
                continue;
            }
            let n = name
                .captures(body)
                .and_then(|m| m.get(1))
                .map(|m| m.as_str().to_owned())
                .filter(|n| !n.is_empty());
            orders.push(Objective {
                key: n.unwrap_or(id),
                stage: None,
                pos,
            });
        } else if typ.ends_with(".ReferenceObjectData") && (interacts.contains(guid.as_str()) || mcom_bp.is_match(body))
        {
            mcoms.push((guid.clone(), orders.len()));
            orders.push(Objective {
                key: format!("MCOM_{id}"),
                stage: None,
                pos,
            });
        }
    }
    // BOTM-AIR-1 & BOTM-AIR-2: classify air-drop (EnableParachute chain) and orphan alternate spawns.
    let (air_alts, used_alts) = classify_alternate_spawns(&events, &all);
    if !air_alts.is_empty() {
        spawns.retain(|(g, _)| !air_alts.contains(g));
    }
    if !used_alts.is_empty() {
        spawns.retain(|(g, _)| used_alts.contains(g));
    }
    if !mcoms.is_empty() {
        let set: std::collections::HashSet<String> = mcoms.iter().map(|(g, _)| g.clone()).collect();
        let (stage, chain) = rush_stages(&events, &ty, &set);
        spawns = staged_spawns(spawns, &spawn_stages(&events, &all, &ty, &chain));
        let mut staged = Vec::with_capacity(mcoms.len());
        for (g, i) in &mcoms {
            if let Some(o) = orders.get(*i) {
                staged.push(Objective {
                    stage: stage.get(g).copied(),
                    ..o.clone()
                });
            }
        }
        orders = staged;
    } else if is_sdm_source(source) {
        // BOTM-AIR-3: SDM capture points are invisible team/vehicle markers (CaptureRadius 0), not objectives.
        orders.clear();
    }
    Points {
        source: source.to_owned(),
        spawns: spawns.into_iter().map(|(_, s)| s).collect(),
        objectives: Points::dedup(orders),
    }
}

/// BOTM-AIR-1 & BOTM-AIR-2: returns `(air_drop_guids, referenced_alt_guids)`.
///
/// An `AlternateSpawnEntityData` is an air-drop spawn when a `SoldierSpawnEntityData` lists it in
/// `AlternativeSpawnPoints` and that spawner's `OnSpawn` event reaches a target event named
/// `EnableParachute` through `EventConnections` at any depth.
fn classify_alternate_spawns(
    events: &[Event<'_>],
    all: &[(String, &str, &str)],
) -> (std::collections::HashSet<String>, std::collections::HashSet<String>) {
    let mut adj: std::collections::HashMap<&str, Vec<(&str, &str, &str)>> = std::collections::HashMap::new();
    for (s, d, se, te) in events {
        adj.entry(s.as_str()).or_default().push((d.as_str(), *se, *te));
    }
    let mut air = std::collections::HashSet::new();
    let mut used = std::collections::HashSet::new();
    for (guid, typ, body) in all {
        if !typ.ends_with(".SoldierSpawnEntityData") {
            continue;
        }
        let alts = array_refs(body, "AlternativeSpawnPoints");
        if alts.is_empty() {
            continue;
        }
        for a in &alts {
            used.insert(a.clone());
        }
        // BFS from (guid, OnSpawn) to see if EnableParachute is reached
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        let mut q = std::collections::VecDeque::new();
        let mut reaches_parachute = false;
        if let Some(edges) = adj.get(guid.as_str()) {
            for &(d, se, te) in edges {
                if !se.eq_ignore_ascii_case("OnSpawn") {
                    continue;
                }
                if te.eq_ignore_ascii_case("EnableParachute") {
                    reaches_parachute = true;
                    break;
                }
                if seen.insert(d) {
                    q.push_back(d);
                }
            }
        }
        while !reaches_parachute && let Some(cur) = q.pop_front() {
            if let Some(edges) = adj.get(cur) {
                for &(d, _, te) in edges {
                    if te.eq_ignore_ascii_case("EnableParachute") {
                        reaches_parachute = true;
                        break;
                    }
                    if seen.insert(d) {
                        q.push_back(d);
                    }
                }
            }
        }
        if reaches_parachute {
            air.extend(alts);
        }
    }
    (air, used)
}

/// BOTM-AIR-3: true when the level source name (file stem) ends in `sdm` (case-insensitive).
fn is_sdm_source(source: &str) -> bool {
    Path::new(source)
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.to_ascii_lowercase().ends_with("sdm"))
}

/// BOTM-PTS-4: with a level's spawn stages, each alternate spawn once per (stage, team) it is in use for, in the
/// partition's order; a spawn no stage uses is left out (no player spawns there in the mode). Without spawn stages the
/// spawns as they are (no stage: BOTM-PTS-3 sends them to every objective).
fn staged_spawns(
    spawns: Vec<(String, Spawn)>,
    stages: &std::collections::HashMap<String, Vec<(i64, String)>>,
) -> Vec<(String, Spawn)> {
    if stages.is_empty() {
        return spawns;
    }
    let mut out = Vec::new();
    for (g, s) in spawns {
        for (stage, team) in stages.get(&g).map_or(&[][..], Vec::as_slice) {
            out.push((
                g.clone(),
                Spawn {
                    team: team.clone(),
                    stage: Some(*stage),
                    ..s.clone()
                },
            ));
        }
    }
    out
}

fn pos_of(v: &serde_json::Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    match a.as_slice() {
        [x, y, z] => Some([x.as_f64()?, y.as_f64()?, z.as_f64()?]),
        _ => None,
    }
}

/// BOTM-PTS-2: the points of a stock-MP configuration (`work\stockmp\<lv>\config.json`): its `spawners` (team,
/// position, stage) and its `orders` (objective, position, stage), one objective per (objective, stage).
///
/// # Errors
/// A spawner or order without a position of three numbers, or no `spawners` / `orders` lists.
pub fn points_from_config(cfg: &serde_json::Value, source: &str) -> Result<Points, String> {
    let list = |k: &str| {
        cfg.get(k)
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| format!("{source}: no {k:?} list"))
    };
    let stage = |v: &serde_json::Value| v.get("stage").and_then(serde_json::Value::as_i64);
    let text = |v: &serde_json::Value, k: &str| -> String {
        match v.get(k) {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        }
    };
    let mut spawns = Vec::new();
    for (k, s) in list("spawners")?.iter().enumerate() {
        spawns.push(Spawn {
            id: text(s, "id"),
            team: text(s, "team"),
            pos: s
                .get("pos")
                .and_then(pos_of)
                .ok_or_else(|| format!("{source}: spawner {k} has no position"))?,
            stage: stage(s),
        });
    }
    let mut orders = Vec::new();
    for (k, o) in list("orders")?.iter().enumerate() {
        orders.push(Objective {
            key: text(o, "objective"),
            stage: stage(o),
            pos: o
                .get("pos")
                .and_then(pos_of)
                .ok_or_else(|| format!("{source}: order {k} has no position"))?,
        });
    }
    Ok(Points {
        source: source.to_owned(),
        spawns,
        objectives: Points::dedup(orders),
    })
}

/// BOTM-PTS-1: a prepared level's XML in its work folder (`work\levels\<lv>`): the first `<lv>.xml` (any case)
/// under `pkg\levels\`, else under `dist\levels\`, each folder's files before its subfolders' (names in order).
#[must_use]
pub fn level_xml(level_dir: &Path) -> Option<PathBuf> {
    let lv = level_dir.file_name()?.to_string_lossy().to_lowercase();
    ["pkg", "dist"]
        .iter()
        .find_map(|b| find_xml(&level_dir.join(b).join("levels"), &lv))
}

fn find_xml(dir: &Path, lv: &str) -> Option<PathBuf> {
    let mut entries: Vec<(String, PathBuf, bool)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| {
            let p = e.path();
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            (e.file_name().to_string_lossy().to_uppercase(), p, is_dir)
        })
        .collect();
    entries.sort();
    let hit = entries.iter().find(|(_, p, is_dir)| {
        !is_dir
            && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("xml"))
            && p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase() == lv)
    });
    if let Some((_, p, _)) = hit {
        return Some(p.clone());
    }
    entries.iter().filter(|e| e.2).find_map(|(_, p, _)| find_xml(p, lv))
}

/// A set of routes measured (BOTM-RTE-2): how many, how many found, and of the found the median length, the
/// median detour (length over the straight distance, at least 1 m) and the times to walk them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Routes {
    /// Routes asked for.
    pub pairs: usize,
    /// Routes found.
    pub found: usize,
    /// Found, per cent (two decimals); none without routes.
    pub found_pct: Option<f64>,
    /// The median route length (m, one decimal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub len_median_m: Option<f64>,
    /// The median detour (three decimals).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detour_median: Option<f64>,
    /// The median length at [`RUN_SPEED`] (s, one decimal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_s_median: Option<f64>,
    /// The median length at [`SPRINT_SPEED`] (s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprint_s_median: Option<f64>,
    /// The longest route at [`RUN_SPEED`] (s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_s_max: Option<f64>,
    /// Why the others were not found, counted (BOTM-RTE-3).
    #[serde(default)]
    pub fail_reasons: BTreeMap<String, usize>,
}

/// One path-data file's figures (BOTM-GRF-1) and routes (BOTM-RTE-1, -2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MeshMeasures {
    /// Route nodes (each sector's border nodes once).
    pub nodes: usize,
    /// Route edges.
    pub edges: usize,
    /// Islands: the route graph's connected parts.
    pub islands: usize,
    /// Islands of 25 nodes or more.
    pub islands_ge25: usize,
    /// The largest island's share of the nodes, per cent.
    pub main_nodes_pct: f64,
    /// Walkable cells on the 0.8 m grid.
    pub cells_0p8: usize,
    /// Their area (m², whole).
    pub walkable_area_m2: i64,
    /// The area of the cells whose area belongs to the largest island (m²).
    pub main_area_m2: i64,
    /// Spawn to objective.
    pub spawn_to_objective: Routes,
    /// Rush: each stage's objectives to the next stage's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objective_to_next_stage: Option<Routes>,
    /// One-way traps: nodes the first objective's node reaches that cannot get back to it (BOTM-GRF-2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_way_trap_nodes: Option<usize>,
    /// The nodes the first objective's node reaches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach_from_main_nodes: Option<usize>,
    /// The file: its folder's name and its own.
    #[serde(default)]
    pub file: String,
    /// The file's SHA-1, its first 16 hex digits.
    #[serde(default)]
    pub sha1: String,
    /// How the file was built, when its builder recorded it (BOTM-GATE-3: NavKit's baseline builds write it; a
    /// measure alone leaves it out). Kept and shown, not gated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<BuildStats>,
}

/// BOTM-GATE-3: a path-data file's build record, beside its measures in a baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct BuildStats {
    /// The generator and its version (NavKit's, e.g. `navkit <suite version> <rules id>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    /// The build's wall-clock time (s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_seconds: Option<f64>,
    /// The build's peak memory (MB).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak_ram_mb: Option<f64>,
    /// The written file's size (bytes).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_bytes: Option<u64>,
    /// The builder's own counts by name (sectors, areas, detailed sectors, ...).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub counts: BTreeMap<String, u64>,
}

/// One file against the reference file of the same world (BOTM-PAR-1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Parity {
    /// The reference's label.
    pub reference: String,
    /// Spawn-to-objective routes found, this file less the reference.
    pub found_delta: i64,
    /// The median spawn-to-objective length against the reference's, per cent (one decimal; + longer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub len_median_pct: Option<f64>,
    /// Rush advances found, this file less the reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advance_found_delta: Option<i64>,
    /// The median advance length against the reference's, per cent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advance_len_median_pct: Option<f64>,
    /// Walkable area against the reference's, per cent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walkable_area_pct: Option<f64>,
    /// Main-island area against the reference's, per cent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_area_pct: Option<f64>,
    /// Large islands, this file less the reference.
    pub islands_ge25_delta: i64,
}

/// The point counts a level was measured with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PointCounts {
    /// The points' source file (no folder).
    pub source: String,
    /// Spawns.
    pub spawns: usize,
    /// Objectives.
    pub objectives: usize,
    /// Spawn-to-objective routes.
    pub pairs: usize,
    /// Rush advances.
    pub advance_pairs: usize,
}

/// One level measured: its points and each file's measures, with the parity column when a reference was named.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LevelReport {
    /// The points.
    pub points: PointCounts,
    /// Per file label its measures.
    pub mesh: BTreeMap<String, MeshMeasures>,
    /// Per file label (not the reference's) its parity.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parity: BTreeMap<String, Parity>,
}

/// How much worse than the baseline a figure may be before the gate fails (BOTM-GATE-1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tolerance {
    /// Routes found, percentage points.
    pub found_pct: f64,
    /// Median route length, per cent longer.
    pub len_median_pct: f64,
    /// Median detour, more.
    pub detour_median: f64,
    /// Large islands, more.
    pub islands_ge25: i64,
    /// The main island's share of the nodes, percentage points less.
    pub main_nodes_pct: f64,
    /// Walkable area, per cent less.
    pub walkable_area_pct: f64,
    /// One-way trap nodes, more.
    pub one_way_trap_nodes: i64,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self {
            found_pct: 0.0,
            len_median_pct: 2.0,
            detour_median: 0.02,
            islands_ge25: 0,
            main_nodes_pct: 1.0,
            walkable_area_pct: 2.0,
            one_way_trap_nodes: 0,
        }
    }
}

/// The constants the measures were taken with (BOTM-RTE-1, BOTM-RTE-2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    /// The join's horizontal reach (m).
    pub join_xz: f64,
    /// The join's height reach (m).
    pub join_y: f64,
    /// The walking speed (m/s).
    pub run_speed: f64,
    /// The sprinting speed (m/s).
    pub sprint_speed: f64,
    /// A cell's area (m²).
    pub cell_area_m2: f64,
    /// A large island's nodes.
    pub large_island_nodes: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            join_xz: navdata::JOIN_XZ,
            join_y: navdata::JOIN_Y,
            run_speed: RUN_SPEED,
            sprint_speed: SPRINT_SPEED,
            cell_area_m2: CELL_AREA,
            large_island_nodes: SMALL_ISLAND,
        }
    }
}

/// A run's results, and a stored baseline (with its tolerance).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Results {
    /// [`FORMAT`].
    pub format: String,
    /// [`VERSION`].
    pub version: u32,
    /// The constants.
    pub rules: Rules,
    /// A baseline's tolerance (none in a run's results: the gate then uses the default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tolerance: Option<Tolerance>,
    /// BOTM-GATE-3: the generator (and version) that built the baseline's files, when one did them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    /// Free words on where the baseline comes from (a round, a date).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// Per level its report.
    pub levels: BTreeMap<String, LevelReport>,
}

impl Default for Results {
    fn default() -> Self {
        Self {
            format: FORMAT.into(),
            version: VERSION,
            rules: Rules::default(),
            tolerance: None,
            generator: None,
            about: None,
            levels: BTreeMap::new(),
        }
    }
}

/// numpy's `median`: the middle value, or the mean of the two middle ones.
fn median(v: &[f64]) -> Option<f64> {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => s.get(n / 2).copied(),
        _ => Some((s.get(n / 2 - 1)? + s.get(n / 2)?) / 2.0),
    }
}

/// One route's outcome: its length, or why there is none (BOTM-RTE-3).
#[derive(Debug, Clone, PartialEq)]
enum Outcome {
    Found(f64),
    Failed(&'static str),
}

/// BOTM-RTE-1: from `a` to `b` (their joined nodes) over the graph: on different islands there is none (the
/// islands are the graph's connected parts), else the A* of the path test; its length the node chain's.
fn route(nav: &NavData, graph: &crate::astar::Graph, a: Option<usize>, b: Option<usize>) -> Outcome {
    let Some(a) = a else {
        return Outcome::Failed("no route node within 15 m of the start point");
    };
    let Some(b) = b else {
        return Outcome::Failed("no route node within 15 m of the end point");
    };
    if nav.node_island.get(a) != nav.node_island.get(b) {
        return Outcome::Failed("the points are on different islands");
    }
    let f = graph.search(Norm::Fma, a, b);
    if f.nodes.is_empty() {
        return Outcome::Failed("same island, but no route along the edges' directions");
    }
    Outcome::Found(navdata::chain_length(nav, &f.nodes))
}

/// BOTM-RTE-2: the routes' summary; `straight` each pair's straight distance.
fn summarise(outcomes: &[Outcome], straight: &[f64]) -> Routes {
    let found: Vec<(f64, f64)> = outcomes
        .iter()
        .zip(straight)
        .filter_map(|(o, &s)| match o {
            Outcome::Found(l) => Some((*l, s)),
            Outcome::Failed(_) => None,
        })
        .collect();
    let mut fail_reasons = BTreeMap::new();
    for o in outcomes {
        if let Outcome::Failed(r) = o {
            *fail_reasons.entry((*r).to_owned()).or_insert(0) += 1;
        }
    }
    let n = outcomes.len();
    let lens: Vec<f64> = found.iter().map(|f| f.0).collect();
    let detours: Vec<f64> = found.iter().map(|&(l, s)| l / s.max(1.0)).collect();
    let med = median(&lens);
    let max = lens.iter().copied().reduce(f64::max);
    Routes {
        pairs: n,
        found: found.len(),
        found_pct: (n > 0).then(|| pymath::round_to(100.0 * (found.len() as f64 / n as f64), 2)),
        len_median_m: med.map(|m| pymath::round_to(m, 1)),
        detour_median: median(&detours).map(|d| pymath::round_to(d, 3)),
        run_s_median: med.map(|m| pymath::round_to(m / RUN_SPEED, 1)),
        sprint_s_median: med.map(|m| pymath::round_to(m / SPRINT_SPEED, 1)),
        run_s_max: max.map(|m| pymath::round_to(m / RUN_SPEED, 1)),
        fail_reasons,
    }
}

/// The nodes reached from `start` along the edges (`forward`) or against them.
fn reach(nav: &NavData, start: usize, forward: bool) -> Vec<bool> {
    let n = nav.node_pos.len();
    let mut out_edges: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &[a, b] in &nav.edges {
        let (from, to) = if forward { (a, b) } else { (b, a) };
        if let Some(l) = out_edges.get_mut(from) {
            l.push(to);
        }
    }
    let mut seen = vec![false; n];
    let mut stack = vec![start];
    if let Some(s) = seen.get_mut(start) {
        *s = true;
    }
    while let Some(v) = stack.pop() {
        for &m in out_edges.get(v).map_or(&[][..], Vec::as_slice) {
            if let Some(s) = seen.get_mut(m)
                && !*s
            {
                *s = true;
                stack.push(m);
            }
        }
    }
    seen
}

/// The pairs' routes, in their order (in parallel).
fn routes_of(
    nav: &NavData,
    graph: &crate::astar::Graph,
    pairs: &[(usize, usize)],
    from: &[([f64; 3], Option<usize>)],
    to: &[([f64; 3], Option<usize>)],
) -> Routes {
    let outcomes: Vec<Outcome> = pairs
        .par_iter()
        .map(|&(a, b)| route(nav, graph, from.get(a).and_then(|x| x.1), to.get(b).and_then(|x| x.1)))
        .collect();
    let straight: Vec<f64> = pairs
        .iter()
        .map(|&(a, b)| match (from.get(a), to.get(b)) {
            (Some(p), Some(q)) => pymath::dist3((p.0[0], p.0[1], p.0[2]), (q.0[0], q.0[1], q.0[2])),
            _ => 0.0,
        })
        .collect();
    summarise(&outcomes, &straight)
}

/// BOTM-GRF-1, BOTM-GRF-2, BOTM-RTE-1, BOTM-RTE-2: one file's measures for a level's points.
#[must_use]
pub fn measure(nav: &NavData, points: &Points) -> MeshMeasures {
    let n = nav.node_pos.len();
    let sizes: Vec<usize> = nav.islands.iter().map(|i| i.nodes).collect();
    // np.argmax: the first of the largest
    let (main, biggest) = sizes
        .iter()
        .enumerate()
        .fold((0usize, 0usize), |b, (k, &s)| if s > b.1 { (k, s) } else { b });
    let main_cells = nav
        .cell_area
        .iter()
        .filter(|&&a| nav.areas.get(a as usize).is_some_and(|x| x.island == main as i64))
        .count();
    let graph = navdata::graph(nav);
    let mesh_join = navdata::MeshJoinIndex::new(nav);
    let joined = |p: [f64; 3]| (p, mesh_join.join(nav, p).0);
    let sp: Vec<_> = points.spawns.iter().map(|s| joined(s.pos)).collect();
    let ob: Vec<_> = points.objectives.iter().map(|o| joined(o.pos)).collect();
    let advances = points.advances();
    let mut m = MeshMeasures {
        nodes: n,
        edges: nav.edges.len(),
        islands: sizes.len(),
        islands_ge25: sizes.iter().filter(|&&s| s >= SMALL_ISLAND).count(),
        main_nodes_pct: if n == 0 {
            0.0
        } else {
            pymath::round_to(100.0 * biggest as f64 / n as f64, 2)
        },
        cells_0p8: nav.cell_ij.len(),
        walkable_area_m2: (nav.cell_ij.len() as f64 * CELL_AREA) as i64,
        main_area_m2: (main_cells as f64 * CELL_AREA) as i64,
        spawn_to_objective: routes_of(nav, &graph, &points.pairs(), &sp, &ob),
        objective_to_next_stage: (!advances.is_empty()).then(|| routes_of(nav, &graph, &advances, &ob, &ob)),
        ..MeshMeasures::default()
    };
    if let Some(&(_, Some(j))) = ob.first() {
        let fwd = reach(nav, j, true);
        let back = reach(nav, j, false);
        m.one_way_trap_nodes = Some(fwd.iter().zip(&back).filter(|(f, b)| **f && !**b).count());
        m.reach_from_main_nodes = Some(fwd.iter().filter(|f| **f).count());
    }
    m
}

/// BOTM-GRF-1: a file label for a report: the file's folder's name and its own (no other folders).
#[must_use]
pub fn file_label(path: &Path) -> String {
    let name = path
        .file_name()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    match path.parent().and_then(Path::file_name) {
        Some(d) => format!("{}/{name}", d.to_string_lossy()),
        None => name,
    }
}

/// The first 16 hex digits of the bytes' SHA-1.
#[must_use]
pub fn sha1_16(data: &[u8]) -> String {
    let d = sha1_smol::Sha1::from(data).digest().to_string();
    head(&d, 16)
}

/// `round(100 * (a / b - 1), 1)`, none when `b` is not above 0.
fn pct(a: f64, b: f64) -> Option<f64> {
    (b > 0.0).then(|| pymath::round_to(100.0 * (a / b - 1.0), 1))
}

/// BOTM-PAR-1: `m` against `reference` (the reference file's measures for the same points), from the reported
/// (rounded) figures.
#[must_use]
pub fn parity(m: &MeshMeasures, reference: &MeshMeasures, label: &str) -> Parity {
    let lens = |a: &Routes, b: &Routes| match (a.len_median_m, b.len_median_m) {
        (Some(x), Some(y)) => pct(x, y),
        _ => None,
    };
    let (adv_found, adv_len) = match (&m.objective_to_next_stage, &reference.objective_to_next_stage) {
        (Some(a), Some(b)) => (Some(a.found as i64 - b.found as i64), lens(a, b)),
        _ => (None, None),
    };
    Parity {
        reference: label.to_owned(),
        found_delta: m.spawn_to_objective.found as i64 - reference.spawn_to_objective.found as i64,
        len_median_pct: lens(&m.spawn_to_objective, &reference.spawn_to_objective),
        advance_found_delta: adv_found,
        advance_len_median_pct: adv_len,
        walkable_area_pct: pct(m.walkable_area_m2 as f64, reference.walkable_area_m2 as f64),
        main_area_pct: pct(m.main_area_m2 as f64, reference.main_area_m2 as f64),
        islands_ge25_delta: m.islands_ge25 as i64 - reference.islands_ge25 as i64,
    }
}

/// BOTM-PAR-1: a level's report from its points and each file's measures (label, measures), with the parity column
/// against `reference` when it names one of them.
#[must_use]
pub fn level_report(points: &Points, meshes: Vec<(String, MeshMeasures)>, reference: Option<&str>) -> LevelReport {
    let mesh: BTreeMap<String, MeshMeasures> = meshes.into_iter().collect();
    let mut parity_col = BTreeMap::new();
    if let Some(r) = reference
        && let Some(rm) = mesh.get(r)
    {
        for (label, m) in &mesh {
            if label != r {
                parity_col.insert(label.clone(), parity(m, rm, r));
            }
        }
    }
    LevelReport {
        points: PointCounts {
            source: points.source.clone(),
            spawns: points.spawns.len(),
            objectives: points.objectives.len(),
            pairs: points.pairs().len(),
            advance_pairs: points.advances().len(),
        },
        mesh,
        parity: parity_col,
    }
}

/// One loss the gate found.
#[derive(Debug, Clone, PartialEq)]
pub struct Loss {
    /// The level.
    pub level: String,
    /// The file label.
    pub mesh: String,
    /// The figure.
    pub metric: String,
    /// What it was, what it is, and what was allowed.
    pub detail: String,
}

impl std::fmt::Display for Loss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}: {} {}", self.level, self.mesh, self.metric, self.detail)
    }
}

/// The gate's answer: the losses, and what was compared.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GateReport {
    /// Every loss beyond the tolerance.
    pub losses: Vec<Loss>,
    /// (level, file) pairs compared.
    pub compared: usize,
    /// Baseline (level, file) pairs the results do not have.
    pub missing: Vec<String>,
}

fn routes_losses(prefix: &str, base: &Routes, cur: &Routes, tol: &Tolerance, out: &mut Vec<(String, String)>) {
    if let (Some(b), Some(c)) = (base.found_pct, cur.found_pct)
        && c < b - tol.found_pct - 1e-9
    {
        out.push((
            format!("{prefix}.found_pct"),
            format!("{b} -> {c} (at most {} points less)", tol.found_pct),
        ));
    }
    // more routes found: the median length and detour are of a larger set (routes now found that were not), no loss
    if cur.found > base.found {
        return;
    }
    match (base.len_median_m, cur.len_median_m) {
        (Some(b), Some(c)) if c > b * (1.0 + tol.len_median_pct / 100.0) + 1e-9 => out.push((
            format!("{prefix}.len_median_m"),
            format!("{b} -> {c} m (at most {} % longer)", tol.len_median_pct),
        )),
        (Some(b), None) => out.push((format!("{prefix}.len_median_m"), format!("{b} m -> no route found"))),
        _ => {}
    }
    if let (Some(b), Some(c)) = (base.detour_median, cur.detour_median)
        && c > b + tol.detour_median + 1e-9
    {
        out.push((
            format!("{prefix}.detour_median"),
            format!("{b} -> {c} (at most {} more)", tol.detour_median),
        ));
    }
}

/// BOTM-GATE-1: `current` against `baseline`, each (level, file) of the baseline: a loss when routes found fall,
/// the median length or detour grows, large islands or one-way traps grow, or the main island's share or the
/// walkable area shrinks - beyond `tol`. A (level, file) the results do not have is listed as missing.
#[must_use]
pub fn gate(baseline: &Results, current: &Results, tol: &Tolerance) -> GateReport {
    let mut r = GateReport::default();
    for (lv, bl) in &baseline.levels {
        for (label, bm) in &bl.mesh {
            let Some(cm) = current.levels.get(lv).and_then(|c| c.mesh.get(label)) else {
                r.missing.push(format!("{lv} {label}"));
                continue;
            };
            r.compared += 1;
            let mut l: Vec<(String, String)> = Vec::new();
            routes_losses(
                "spawn_to_objective",
                &bm.spawn_to_objective,
                &cm.spawn_to_objective,
                tol,
                &mut l,
            );
            match (&bm.objective_to_next_stage, &cm.objective_to_next_stage) {
                (Some(b), Some(c)) => routes_losses("objective_to_next_stage", b, c, tol, &mut l),
                (Some(_), None) => l.push(("objective_to_next_stage".into(), "measured -> not measured".into())),
                _ => {}
            }
            if cm.islands_ge25 as i64 > bm.islands_ge25 as i64 + tol.islands_ge25 {
                l.push((
                    "islands_ge25".into(),
                    format!(
                        "{} -> {} (at most {} more)",
                        bm.islands_ge25, cm.islands_ge25, tol.islands_ge25
                    ),
                ));
            }
            if cm.main_nodes_pct < bm.main_nodes_pct - tol.main_nodes_pct - 1e-9 {
                l.push((
                    "main_nodes_pct".into(),
                    format!(
                        "{} -> {} (at most {} points less)",
                        bm.main_nodes_pct, cm.main_nodes_pct, tol.main_nodes_pct
                    ),
                ));
            }
            if (cm.walkable_area_m2 as f64) < bm.walkable_area_m2 as f64 * (1.0 - tol.walkable_area_pct / 100.0) - 1e-9
            {
                l.push((
                    "walkable_area_m2".into(),
                    format!(
                        "{} -> {} m² (at most {} % less)",
                        bm.walkable_area_m2, cm.walkable_area_m2, tol.walkable_area_pct
                    ),
                ));
            }
            if let (Some(b), Some(c)) = (bm.one_way_trap_nodes, cm.one_way_trap_nodes)
                && c as i64 > b as i64 + tol.one_way_trap_nodes
            {
                l.push((
                    "one_way_trap_nodes".into(),
                    format!("{b} -> {c} (at most {} more)", tol.one_way_trap_nodes),
                ));
            }
            r.losses.extend(l.into_iter().map(|(metric, detail)| Loss {
                level: lv.clone(),
                mesh: label.clone(),
                metric,
                detail,
            }));
        }
    }
    r
}

/// A short table of a level's measures, one line per file (the command line's output).
#[must_use]
pub fn summary_lines(name: &str, rep: &LevelReport) -> Vec<String> {
    let mut out = vec![format!(
        "{name}: {} spawns, {} objectives, {} routes, {} advances ({})",
        rep.points.spawns, rep.points.objectives, rep.points.pairs, rep.points.advance_pairs, rep.points.source
    )];
    let opt = |v: Option<f64>| v.map_or_else(|| "-".to_owned(), |x| x.to_string());
    for (label, m) in &rep.mesh {
        let s = &m.spawn_to_objective;
        let mut line = format!(
            "  {label}: routes {}/{} median {} m detour {} run {} s sprint {} s",
            s.found,
            s.pairs,
            opt(s.len_median_m),
            opt(s.detour_median),
            opt(s.run_s_median),
            opt(s.sprint_s_median)
        );
        if let Some(a) = &m.objective_to_next_stage {
            let _ = write!(
                line,
                "; advances {}/{} median {} m",
                a.found,
                a.pairs,
                opt(a.len_median_m)
            );
        }
        let _ = write!(
            line,
            "; islands {} (25+: {}) main {} %, walkable {} m², traps {}",
            m.islands,
            m.islands_ge25,
            m.main_nodes_pct,
            m.walkable_area_m2,
            m.one_way_trap_nodes.map_or_else(|| "-".to_owned(), |t| t.to_string())
        );
        out.push(line);
        if let Some(p) = rep.parity.get(label) {
            let signed = |v: Option<f64>| v.map_or_else(|| "-".to_owned(), |x| format!("{x:+} %"));
            out.push(format!(
                "    against {}: routes {:+}, length {}, advances {}, walkable {}, main area {}, large islands {:+}",
                p.reference,
                p.found_delta,
                signed(p.len_median_pct),
                p.advance_found_delta.map_or_else(
                    || "-".to_owned(),
                    |d| format!("{d:+} (length {})", signed(p.advance_len_median_pct))
                ),
                signed(p.walkable_area_pct),
                signed(p.main_area_pct),
                p.islands_ge25_delta
            ));
        }
    }
    out
}

/// BOTM-GATE-2: the synthetic level the quick tier measures (no game data): one sector of three square areas
/// (two joined, 40 m each, and a 10 m one apart), a route graph over them with a one-way leg, and a stock-MP style
/// configuration with two Rush stages.
pub mod synthetic {
    use bc2_formats::hpd::{self, Edge, HpdFile, Node, Sector};
    use bc2_formats::kymesh::{self, Area, Mesh, TileItem};

    /// The sector's id.
    pub const SECTOR: u32 = 0x0101;

    /// A square area at height 0: `(x0, z0)` to `(x1, z1)`, its outline stored 0.95 m up.
    fn square(x0: f32, z0: f32, x1: f32, z1: f32) -> Area {
        let y = 0.95;
        Area {
            ids: [SECTOR, 0, 0, 0],
            values: [0.4, 0.8, y, y],
            portals: Vec::new(),
            border_portals: Vec::new(),
            d_lines: Vec::new(),
            outline: vec![vec![[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1], [x0, y, z0]]],
            cells: Vec::new(),
            end_row: [0.0; 3],
            null_offsets: Vec::new(),
        }
    }

    /// The nodes: A (20, 20), M (40, 20), B (60, 20), T (20, 60) and C (205, 5), stored 0.95 m up.
    const NODES: [[f32; 3]; 5] = [
        [20.0, 0.95, 20.0],
        [40.0, 0.95, 20.0],
        [60.0, 0.95, 20.0],
        [20.0, 0.95, 60.0],
        [205.0, 0.95, 5.0],
    ];

    /// The path-data file. `cut`: without the A-M legs (B's side becomes an island of its own: the gate's loss).
    ///
    /// # Errors
    /// The mesh or the file does not write (never for these values).
    pub fn pathdata(cut: bool) -> Result<Vec<u8>, String> {
        let areas = vec![
            square(0.0, 0.0, 40.0, 40.0),
            square(40.0, 0.0, 80.0, 40.0),
            square(200.0, 0.0, 210.0, 10.0),
        ];
        let mesh = Mesh {
            version: 1,
            flags: 0,
            loaded: 0,
            sector_id: SECTOR,
            resolution: 0.2,
            pitch: 0.8,
            rect: [0.0, 256.0, 0.0, 256.0],
            tiles_x: 1,
            tiles_z: 1,
            radius: 0.4,
            tiles: vec![(0..areas.len()).map(|area| TileItem { area, a: 0.0, b: 0.0 }).collect()],
            areas,
            links: Vec::new(),
            end_slot: vec![0; 4],
            links_null_offset: None,
        };
        let mesh = kymesh::write(&mesh).map_err(|e| format!("the synthetic mesh: {e:?}"))?;
        let nodes = NODES
            .iter()
            .enumerate()
            .map(|(k, &pos)| Node {
                id: k as u32 + 1,
                pos,
                flags: 0x8000_0000,
                value: 0.0,
                a: 0,
                b: 0,
                c: 0,
            })
            .collect();
        let tag = |d: f32| 0x8000_0000 | ((d * 16.0).floor() as u32);
        // A <-> M, M <-> B, A -> T (one way: T cannot get back)
        let mut legs: Vec<(u32, u32, f32)> = vec![(1, 2, 20.0), (2, 1, 20.0), (0, 3, 40.0)];
        if !cut {
            legs.extend([(0, 1, 20.0), (1, 0, 20.0)]);
        }
        let edges = legs
            .into_iter()
            .map(|(src, dst, d)| Edge { tag: tag(d), src, dst })
            .collect();
        let file = HpdFile {
            header: [0; hpd::HEADER_WORDS],
            sectors: vec![Sector {
                id: SECTOR,
                bounds: [0.0, 256.0, 0.0, 10.0, 0.0, 256.0],
                reserved: 0,
                date: 260_028,
                time: 0,
                nodes,
                edges,
                mesh: &mesh,
            }],
        };
        hpd::write(&file).map_err(|e| format!("the synthetic file: {e}"))
    }

    /// The stock-MP style configuration: spawns by M (stage 0), by B and by T (no stage); M-COMs at A (stage 0), B
    /// and C (stage 1).
    #[must_use]
    pub fn config() -> serde_json::Value {
        serde_json::json!({
            "format": "synthetic",
            "lv": "synthetic",
            "spawners": [
                {"id": "s0", "team": "Team1", "pos": [40.0, 0.0, 25.0], "stage": 0},
                {"id": "s1", "team": "Team1", "pos": [70.0, 0.0, 30.0], "stage": null},
                {"id": "s2", "team": "Team2", "pos": [21.0, 0.0, 61.0], "stage": null},
            ],
            "orders": [
                {"id": "o0", "team": "Team1", "objective": "mcom_a", "pos": [20.0, 0.0, 20.0], "stage": 0},
                {"id": "o0d", "team": "Team2", "objective": "mcom_a", "pos": [20.0, 0.0, 20.0], "stage": 0},
                {"id": "o1", "team": "Team1", "objective": "mcom_b", "pos": [60.0, 0.0, 20.0], "stage": 1},
                {"id": "o2", "team": "Team1", "objective": "mcom_c", "pos": [205.0, 0.0, 5.0], "stage": 1},
            ],
        })
    }
}

#[cfg(test)]
#[path = "botmeasure_tests.rs"]
mod tests;
