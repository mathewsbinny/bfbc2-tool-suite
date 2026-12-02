//! Round NAV-FEAT: OPFOR's optional navigation features on top of the DICE-parity build - ladder links, the floors of
//! buildings and towers and whether each is reached, building interiors, doorways and destructible openings - and the
//! report that measures them (`spec/transforms/navkit.md`, XNAV-LAD-*, XNAV-FLOOR-*, XNAV-DOOR-*).
//!
//! All of it is off by default ([`Features::default`]): a DICE-parity (campaign) build writes no ladder edges and no
//! side file, and the rules' answer never depends on the report (it only reads what walkability recorded).
//!
//! Two phases. [`survey`] runs on each stage's ground while its arrays are alive (the floors found there, the rules
//! that turned their surfaces down, the ground they touch, the doors' ground); [`finish`] runs on the merged route
//! graphs: route islands per ground component, the main network, and from them each floor's reachability and cause,
//! the interior coverage, the doorway and breach links, and the side file (`bfbc2-traversal`, version 2).
//!
//! Ported from BF1943's NavKit (the same author's `navwalk.ladder_end_options`, `ladders.py`, the enclosure probe's
//! blocker attribution); the representation is the suite's (`.hpd` edges and the traversal side file, not RSNV).

#![allow(
    clippy::indexing_slicing,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::many_single_char_names,
    clippy::cast_precision_loss,
    clippy::struct_excessive_bools,
    reason = "grid arithmetic on indexes made beside the arrays they index; the report's fields one flag each"
)]

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::Level;
use crate::pyjson::Value;
use crate::stage::{GridInfo, StageGraph};
use crate::walk::Ladder;

/// A surface the capsule test refused (no room for a standing soldier: a wall, a low ceiling) or a soldier stood on.
pub const WHY_CAPSULE: u8 = 1;
/// Steeper than the slope rule.
pub const WHY_SLOPE: u8 = 2;
/// On an object with `ForbidPathfinding`.
pub const WHY_FORBID: u8 = 4;
/// On a dynamic object.
pub const WHY_DYNAMIC: u8 = 8;
/// Under a ceiling in the headroom band (0.5 - 2 m).
pub const WHY_HEADROOM: u8 = 16;
/// On an excluded object or its footprint.
pub const WHY_EXCLUDE: u8 = 32;
/// Forced out: a hand edit, deep water or outside DICE's extent.
pub const WHY_EDIT: u8 = 64;

const WHY_NAMES: [(u8, &str); 7] = [
    (WHY_HEADROOM, "headroom"),
    (WHY_CAPSULE, "no room (capsule)"),
    (WHY_FORBID, "forbidden object"),
    (WHY_DYNAMIC, "dynamic object"),
    (WHY_EXCLUDE, "excluded object"),
    (WHY_SLOPE, "slope"),
    (WHY_EDIT, "water, extent or hand edit"),
];

/// Where ladder links go (XNAV-LAD-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LadderLinks {
    /// None: DICE's campaign files have none, ladder-only floors are islands (`--features dice`).
    Off,
    /// NavKit's ladder edges as before this round: the nearest kept foot and top of each ladder joined in the route
    /// graph, no side file. The default, so a DICE-parity build is the regression's (XNAV-LAD-1).
    #[default]
    Legacy,
    /// The side file only: OPFOR's planner adds them; DICE's go-to never plans through a ladder.
    Side,
    /// The side file and the `.hpd`'s route graph (a foot-top edge in the ladder's sector).
    Graph,
}

impl LadderLinks {
    /// The setting's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            LadderLinks::Off => "off",
            LadderLinks::Legacy => "legacy",
            LadderLinks::Side => "side",
            LadderLinks::Graph => "graph",
        }
    }
}

/// The optional features of a build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Features {
    /// Ladder links.
    pub ladder_links: LadderLinks,
    /// A ladder end on every piece of ground beside it (BF1943's `LADDER_ALL_GROUND`), not only the nearest surface.
    pub ladder_all_ground: bool,
    /// Doorway links in the side file where a door's two sides are on different route islands.
    pub doorways: bool,
    /// Conditional breach links in the side file from closed interiors of destructible buildings.
    pub breaches: bool,
    /// The floors / interiors / doors report (`<level>.navfeat.json`).
    pub report: bool,
}

impl Features {
    /// OPFOR's multiplayer profile: everything on, ladder links in the `.hpd` and the side file.
    #[must_use]
    pub fn opfor() -> Features {
        Features {
            ladder_links: LadderLinks::Graph,
            ladder_all_ground: true,
            doorways: true,
            breaches: true,
            report: true,
        }
    }

    /// The report only (a DICE-parity build measured; its file unchanged).
    #[must_use]
    pub fn report_only() -> Features {
        Features {
            report: true,
            ..Features::default()
        }
    }

    /// A setting by name: `off` (the default), `dice` (no ladder edges), `report`, `opfor`, or a comma list of
    /// `ladders=off|legacy|side|graph`, `all-ground`, `doors`, `breaches`, `report`.
    #[must_use]
    pub fn from_name(s: &str) -> Option<Features> {
        match s {
            "off" | "" => return Some(Features::default()),
            "dice" => {
                return Some(Features {
                    ladder_links: LadderLinks::Off,
                    ..Features::default()
                });
            }
            "report" => return Some(Features::report_only()),
            "opfor" => return Some(Features::opfor()),
            _ => {}
        }
        let mut f = Features::default();
        for part in s.split(',').map(str::trim) {
            match part {
                "ladders=off" => f.ladder_links = LadderLinks::Off,
                "ladders=legacy" => f.ladder_links = LadderLinks::Legacy,
                "ladders=side" => f.ladder_links = LadderLinks::Side,
                "ladders=graph" | "ladders" => f.ladder_links = LadderLinks::Graph,
                "all-ground" => f.ladder_all_ground = true,
                "doors" => f.doorways = true,
                "breaches" => f.breaches = true,
                "report" => f.report = true,
                _ => return None,
            }
        }
        Some(f)
    }

    /// Walkability records the rules' reasons (the survey runs).
    #[must_use]
    pub fn surveys(&self) -> bool {
        self.report || self.side_file()
    }

    /// The side file's ladder links and, with `ladder_all_ground`, every pair of ground pieces (`Side`, `Graph`).
    #[must_use]
    pub fn ladder_side(&self) -> bool {
        matches!(self.ladder_links, LadderLinks::Side | LadderLinks::Graph)
    }

    /// Ladder edges in the route graph (`Legacy`, `Graph`).
    #[must_use]
    pub fn ladder_edges(&self) -> bool {
        matches!(self.ladder_links, LadderLinks::Legacy | LadderLinks::Graph)
    }

    /// A side file is written.
    #[must_use]
    pub fn side_file(&self) -> bool {
        self.ladder_side() || self.doorways || self.breaches
    }

    /// As the report and the log name them.
    #[must_use]
    pub fn describe(&self) -> String {
        format!(
            "ladders {}{}, doorways {}, breaches {}, report {}",
            self.ladder_links.name(),
            if self.ladder_all_ground { " (all ground)" } else { "" },
            on(self.doorways),
            on(self.breaches),
            on(self.report)
        )
    }
}

fn on(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

/// A placed object the features read (`objects.json`): its short name, pathfinding flag and position.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// The blueprint's last path part, lower case.
    pub name: String,
    /// `DisablePathfinding` (`PdtNever`, `PdtWhenAlive`, `PdtWhenDestroyed`, `PdtWhenPartDestroyed`, or empty).
    pub pdt: String,
    /// The placement's translation.
    pub pos: [f64; 3],
    /// Its index in `objects.json`.
    pub index: usize,
}

impl Placed {
    fn is_door(&self) -> bool {
        self.pdt == "PdtWhenAlive" && (self.name.contains("door") || self.name.contains("gate"))
    }

    fn is_window(&self) -> bool {
        self.name.contains("window")
    }

    fn destructible(&self) -> bool {
        self.pdt == "PdtWhenDestroyed" || self.pdt == "PdtWhenPartDestroyed"
    }
}

/// One stage's walkability as the survey reads it.
pub struct SurveyIn<'a> {
    /// The stage's ground: kept surfaces, heights, gradients, stair and terrain flags.
    pub level: &'a Level,
    /// The rules' walkable surfaces (before the seeds and floods).
    pub ok: &'a [bool],
    /// Per surface the `WHY_*` bits.
    pub reasons: &'a [u8],
    /// The kept surfaces before the roof rule.
    pub before_roof: &'a [bool],
    /// The grid.
    pub grid: GridInfo,
    /// The level's ladders.
    pub ladders: &'a [Ladder],
    /// The ladder links found on this stage: (ladder, foot surface, top surface).
    pub ladder_ends: &'a [(usize, usize, usize)],
    /// The placed objects.
    pub objects: &'a [Placed],
    /// The sectors this stage's report covers: `Some(set)` only those, `None` all but `skip`.
    pub only: Option<&'a BTreeSet<(i64, i64)>>,
    /// The sectors left to the other stage.
    pub skip: Option<&'a BTreeSet<(i64, i64)>>,
    /// The level's sector offsets.
    pub off: (i64, i64),
    /// The stage is the detailed (0.2 m) pass.
    pub detailed: bool,
}

/// A floor found on a stage (a piece of standable surfaces over other ground or under a roof).
#[derive(Debug, Clone, Default)]
pub struct Floor {
    /// Its stage is the detailed pass.
    pub detailed: bool,
    /// Box (x0, z0, x1, z1).
    pub bbox: [f64; 4],
    /// The median height.
    pub y: f64,
    /// Area (m2).
    pub area: f64,
    /// Share of its columns with ground 1.8 m or more below.
    pub elevated: f64,
    /// Share of its columns under a roof (1.9 - 15 m above).
    pub roofed: f64,
    /// Surfaces, the rules' walkable ones, the kept ones, the kept ones before the roof rule.
    pub cells: usize,
    /// See `cells`.
    pub ok: usize,
    /// See `cells`.
    pub kept: usize,
    /// See `cells`.
    pub kept_before_roof: usize,
    /// Its kept surfaces by ground component.
    pub comps: BTreeMap<u32, u32>,
    /// Per refusing rule, its surfaces the rules turned down.
    pub why: BTreeMap<&'static str, u32>,
    /// Kept ground beside it that the step rule does not join: component -> the smallest height difference.
    pub steps: BTreeMap<u32, f64>,
    /// Kept ground beyond a column without any surface near the floor's height: component -> columns across.
    pub gaps: BTreeMap<u32, usize>,
    /// Kept ground across a wall or a refused opening (no standable surface between, at the floor's height):
    /// component -> (distance, from, to, an opening: floor at the floor's height all the way across).
    pub walls: BTreeMap<u32, (f64, [f64; 3], [f64; 3], bool)>,
    /// Ladders with an end at it.
    pub ladders: Vec<usize>,
    /// A stair surface beside it.
    pub stair: bool,
    /// The structure it belongs to (floors stacked over one footprint), filled by [`finish`].
    pub structure: usize,
    /// The nearest placed object's name.
    pub name: String,
    /// The nearest destructible object (its index in the objects list).
    pub destructible: Option<usize>,
    /// Sample columns it covers (global column, height), for the structures.
    pub columns: Vec<(usize, f32)>,
    /// Its surfaces (the route nodes standing on it).
    pub members: Vec<u32>,
}

/// A door's ground: the kept surfaces near it by component.
#[derive(Debug, Clone, Default)]
pub struct DoorProbe {
    /// The object's index in the objects list.
    pub object: usize,
    /// Per component its kept surface nearest the door: (distance, position).
    pub comps: BTreeMap<u32, (f64, [f64; 3])>,
    /// Standable surfaces near it the rules turned down, by rule.
    pub blocked: BTreeMap<&'static str, u32>,
}

/// A ladder link a stage found: (ladder, foot position, foot's ground component, top position, top's component).
pub type LadderEnds = (usize, [f64; 3], u32, [f64; 3], u32);

/// One stage's survey.
#[derive(Debug, Clone, Default)]
pub struct StageSurvey {
    /// The detailed pass.
    pub detailed: bool,
    /// Per surface its ground component (`u32::MAX`: not kept).
    pub comp: Vec<u32>,
    /// The floors.
    pub floors: Vec<Floor>,
    /// The doors.
    pub doors: Vec<DoorProbe>,
    /// Windows seen (counted, not linked: BFBC2 has no vault).
    pub windows: usize,
    /// Interior standable surfaces, all and by component (kept ones).
    pub interior_cells: usize,
    /// See `interior_cells`.
    pub interior_by_comp: BTreeMap<u32, u32>,
    /// The cell area (m2).
    pub cell_area: f64,
    /// The ladder links: (ladder, foot surface, its position, foot component, top surface, position, component).
    pub ladders: Vec<LadderEnds>,
}

fn standable(reasons: &[u8], k: usize) -> bool {
    reasons
        .get(k)
        .is_some_and(|&r| r & (WHY_CAPSULE | WHY_SLOPE | WHY_EDIT) == 0)
}

/// Phase one on a stage: its floors, doors, interiors and ladder ends.
#[must_use]
pub fn survey(inp: &SurveyIn<'_>) -> StageSurvey {
    let lv = inp.level;
    let g = inp.grid;
    let n = lv.len();
    let (nx, nz) = (g.nx, g.nz);
    let keep = lv.keep();
    let stair = lv.gradients().2;
    let kept = |k: usize| keep.get(k).copied().unwrap_or(false);
    let pos = |k: usize| -> [f64; 3] {
        let c = lv.column_of(k);
        [
            g.min_x + (c % nx.max(1)) as f64 * g.pitch,
            lv.y(k),
            g.min_z + (c / nx.max(1)) as f64 * g.pitch,
        ]
    };
    let sector_of = |x: f64, z: f64| {
        (
            (x / 100.0).floor() as i64 - inp.off.0,
            (z / 100.0).floor() as i64 - inp.off.1,
        )
    };
    let owned = |x: f64, z: f64| {
        let s = sector_of(x, z);
        inp.only.is_none_or(|o| o.contains(&s)) && inp.skip.is_none_or(|o| !o.contains(&s))
    };
    // ground components of the kept surfaces
    let (comp_i, _) = lv.islands();
    let comp: Vec<u32> = comp_i.iter().map(|&c| u32::try_from(c).unwrap_or(u32::MAX)).collect();
    let mut out = StageSurvey {
        detailed: inp.detailed,
        cell_area: g.pitch * g.pitch,
        ..StageSurvey::default()
    };
    // candidate floor surfaces: standable, owned, over other ground or under a roof
    let mut elevated = vec![false; n];
    let mut roofed = vec![false; n];
    let mut cand = vec![false; n];
    for c in 0..nx * nz {
        let (i, j) = ((c % nx) as i64, (c / nx) as i64);
        let (x, z) = (g.min_x + i as f64 * g.pitch, g.min_z + j as f64 * g.pitch);
        let r = lv.column_surfaces(i, j);
        if r.is_empty() || !owned(x, z) {
            continue;
        }
        for k in r.clone() {
            if !standable(inp.reasons, k) {
                continue;
            }
            let yk = lv.y(k);
            let below = r.clone().any(|m| yk - lv.y(m) >= 1.8);
            let above = r.clone().any(|m| {
                let d = lv.y(m) - yk;
                (1.9..=15.0).contains(&d)
            });
            elevated[k] = below;
            roofed[k] = above;
            cand[k] = below || above;
            if above {
                out.interior_cells += 1;
                if kept(k)
                    && let Some(&cc) = comp.get(k)
                {
                    *out.interior_by_comp.entry(cc).or_insert(0) += 1;
                }
            }
        }
    }
    // the floors: 8-connected pieces of candidates by the step rule
    let mut piece = vec![u32::MAX; n];
    let min_cells = (2.0 / (g.pitch * g.pitch)).ceil() as usize;
    for k0 in 0..n {
        if !cand[k0] || piece[k0] != u32::MAX {
            continue;
        }
        let id = out.floors.len() as u32;
        piece[k0] = id;
        let mut members = vec![k0];
        let mut q = 0;
        while q < members.len() {
            let k = members[q];
            q += 1;
            let c = lv.column_of(k);
            let (i, j) = ((c % nx) as i64, (c / nx) as i64);
            for dj in -1..=1i64 {
                for di in -1..=1i64 {
                    if di == 0 && dj == 0 {
                        continue;
                    }
                    for m in lv.column_surfaces(i + di, j + dj) {
                        if cand[m] && piece[m] == u32::MAX && lv.connected(k, m, di, dj, crate::Rule::Slope) {
                            piece[m] = id;
                            members.push(m);
                        }
                    }
                }
            }
        }
        if members.len() < min_cells {
            for &m in &members {
                piece[m] = u32::MAX - 1;
            }
            continue;
        }
        let mut f = Floor {
            detailed: inp.detailed,
            cells: members.len(),
            area: members.len() as f64 * g.pitch * g.pitch,
            bbox: [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY],
            ..Floor::default()
        };
        let mut ys: Vec<f64> = Vec::with_capacity(members.len());
        let (mut ne, mut nr) = (0usize, 0usize);
        for &k in &members {
            let p = pos(k);
            f.bbox = [
                f.bbox[0].min(p[0]),
                f.bbox[1].min(p[2]),
                f.bbox[2].max(p[0]),
                f.bbox[3].max(p[2]),
            ];
            ys.push(p[1]);
            ne += usize::from(elevated[k]);
            nr += usize::from(roofed[k]);
            f.columns.push((lv.column_of(k), p[1] as f32));
            f.members.push(k as u32);
            if inp.ok.get(k).copied().unwrap_or(false) {
                f.ok += 1;
            } else {
                let r = inp.reasons.get(k).copied().unwrap_or(0);
                if let Some((_, name)) = WHY_NAMES.iter().find(|(b, _)| r & b != 0) {
                    *f.why.entry(name).or_insert(0) += 1;
                }
            }
            if kept(k) {
                f.kept += 1;
                *f.comps.entry(comp[k]).or_insert(0) += 1;
            }
            if inp.before_roof.get(k).copied().unwrap_or(false) {
                f.kept_before_roof += 1;
            }
        }
        ys.sort_by(f64::total_cmp);
        // a floor is level (XNAV-FLOOR-1): its heights' 10 - 90 % spread within 0.35 m, or 5 % of its extent - rock
        // and cliff tops, pitched roofs and ramps are not floors
        let extent = (f.bbox[2] - f.bbox[0]).hypot(f.bbox[3] - f.bbox[1]);
        let spread = ys[ys.len() * 9 / 10] - ys[ys.len() / 10];
        if spread > FLOOR_SPREAD.max(0.05 * extent) {
            for &m in &members {
                piece[m] = u32::MAX - 1;
            }
            continue;
        }
        f.y = ys[ys.len() / 2];
        f.elevated = ne as f64 / members.len() as f64;
        f.roofed = nr as f64 / members.len() as f64;
        // the edge of the piece: steps, gaps, walls and stairs beside it
        let fy = f.y;
        for &k in &members {
            let c = lv.column_of(k);
            let (i, j) = ((c % nx) as i64, (c / nx) as i64);
            let yk = lv.y(k);
            for (di, dj) in DIRS8 {
                let nb = lv.column_surfaces(i + di, j + dj);
                if nb.clone().any(|m| piece[m] == id) {
                    continue;
                }
                for m in nb.clone() {
                    let dy = lv.y(m) - yk;
                    if stair.get(m).copied().unwrap_or(false) && (-3.0..=0.5).contains(&dy) {
                        f.stair = true;
                    }
                    if kept(m) && dy.abs() <= 2.5 && !lv.connected(k, m, di, dj, crate::Rule::Slope) {
                        let e = f.steps.entry(comp[m]).or_insert(f64::INFINITY);
                        *e = e.min(dy.abs());
                    }
                }
                let near_height = nb.clone().any(|m| (lv.y(m) - yk).abs() <= 1.0);
                let stand_height = nb
                    .clone()
                    .any(|m| (lv.y(m) - yk).abs() <= 0.6 && standable(inp.reasons, m));
                if !near_height || !stand_height {
                    // beyond: kept ground at the floor's height within 2.5 m across
                    let steps = (2.5 / g.pitch).ceil() as i64;
                    for t in 2..=steps.max(2) {
                        let (ti, tj) = (i + di * t, j + dj * t);
                        let hit = lv
                            .column_surfaces(ti, tj)
                            .find(|&m| kept(m) && piece[m] != id && (lv.y(m) - yk).abs() <= 0.6);
                        if let Some(m) = hit {
                            let cm = comp[m];
                            if near_height {
                                let d = (t as f64) * g.pitch * ((di * di + dj * dj) as f64).sqrt();
                                // an opening the rules refused (XNAV-DOOR-2): floor within 0.3 m of the floor's
                                // height in every column between (a threshold under a narrow frame, a sill, a
                                // slope), not a wall's body
                                let opening = (1..t).all(|s| {
                                    lv.column_surfaces(i + di * s, j + dj * s)
                                        .any(|m| (lv.y(m) - yk).abs() <= 0.3)
                                });
                                let e = f.walls.entry(cm).or_insert((f64::INFINITY, [0.0; 3], [0.0; 3], false));
                                if (opening, -d) > (e.3, -e.0) {
                                    *e = (d, pos(k), pos(m), opening);
                                }
                            } else {
                                let e = f.gaps.entry(cm).or_insert(usize::MAX);
                                *e = (*e).min(t as usize - 1);
                            }
                            break;
                        }
                        if lv
                            .column_surfaces(ti, tj)
                            .any(|m| (lv.y(m) - yk).abs() <= 0.6 && standable(inp.reasons, m))
                        {
                            break;
                        }
                    }
                }
            }
        }
        // ladders with an end at it
        for (li, lad) in inp.ladders.iter().enumerate() {
            let dx = (lad.lo[0] - f.bbox[2]).max(f.bbox[0] - lad.hi[0]).max(0.0);
            let dz = (lad.lo[2] - f.bbox[3]).max(f.bbox[1] - lad.hi[2]).max(0.0);
            if dx.hypot(dz) > 1.5 {
                continue;
            }
            let top = (-0.5..=1.5).contains(&(lad.hi[1] - fy));
            let foot = (-1.0..=1.0).contains(&(lad.lo[1] - fy));
            if top || foot {
                f.ladders.push(li);
            }
        }
        // the nearest placed object, and a destructible one within 20 m
        let (cx, cz) = (f64::midpoint(f.bbox[0], f.bbox[2]), f64::midpoint(f.bbox[1], f.bbox[3]));
        let mut best: Option<(f64, &Placed)> = None;
        let mut best_d: Option<(f64, usize)> = None;
        for (oi, o) in inp.objects.iter().enumerate() {
            let inside = o.pos[0] >= f.bbox[0] - 2.0
                && o.pos[0] <= f.bbox[2] + 2.0
                && o.pos[2] >= f.bbox[1] - 2.0
                && o.pos[2] <= f.bbox[3] + 2.0;
            let d = (o.pos[0] - cx).hypot(o.pos[2] - cz);
            if inside && best.is_none_or(|b| d < b.0) {
                best = Some((d, o));
            }
            if o.destructible() && d <= 20.0 && best_d.is_none_or(|b| d < b.0) {
                best_d = Some((d, oi));
            }
        }
        f.name = best.map_or_else(String::new, |b| b.1.name.clone());
        f.destructible = best_d.map(|b| b.1);
        out.floors.push(f);
    }
    // doors and windows
    for (oi, o) in inp.objects.iter().enumerate() {
        if !owned(o.pos[0], o.pos[2]) {
            continue;
        }
        if o.is_window() {
            out.windows += 1;
        }
        if !o.is_door() {
            continue;
        }
        let mut probe = DoorProbe {
            object: oi,
            ..DoorProbe::default()
        };
        let r = 2.0;
        let i0 = ((o.pos[0] - r - g.min_x) / g.pitch).floor() as i64;
        let i1 = ((o.pos[0] + r - g.min_x) / g.pitch).ceil() as i64;
        let j0 = ((o.pos[2] - r - g.min_z) / g.pitch).floor() as i64;
        let j1 = ((o.pos[2] + r - g.min_z) / g.pitch).ceil() as i64;
        for j in j0..=j1 {
            for i in i0..=i1 {
                let (x, z) = (g.min_x + i as f64 * g.pitch, g.min_z + j as f64 * g.pitch);
                let d = (x - o.pos[0]).hypot(z - o.pos[2]);
                if d > r {
                    continue;
                }
                for k in lv.column_surfaces(i, j) {
                    let dy = lv.y(k) - o.pos[1];
                    if !(-1.0..=1.2).contains(&dy) {
                        continue;
                    }
                    if kept(k) {
                        let e = probe.comps.entry(comp[k]).or_insert((f64::INFINITY, [0.0; 3]));
                        if d < e.0 {
                            *e = (d, pos(k));
                        }
                    } else if standable(inp.reasons, k) && !inp.ok.get(k).copied().unwrap_or(false) {
                        let rr = inp.reasons.get(k).copied().unwrap_or(0);
                        if let Some((_, name)) = WHY_NAMES.iter().find(|(b, _)| rr & b != 0) {
                            *probe.blocked.entry(name).or_insert(0) += 1;
                        }
                    }
                }
            }
        }
        out.doors.push(probe);
    }
    // the ladder links this stage found
    for &(li, foot, top) in inp.ladder_ends {
        let (pf, pt) = (pos(foot), pos(top));
        if !owned(pf[0], pf[2]) && !owned(pt[0], pt[2]) {
            continue;
        }
        out.ladders.push((li, pf, comp[foot], pt, comp[top]));
    }
    out.comp = comp;
    out
}

/// A floor's largest height spread (m) between its 10th and 90th percentile surfaces (XNAV-FLOOR-1).
pub const FLOOR_SPREAD: f64 = 0.35;

const DIRS8: [(i64, i64); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

/// A small union-find.
#[derive(Clone)]
struct Union(Vec<usize>);

impl Union {
    fn new(n: usize) -> Union {
        Union((0..n).collect())
    }

    fn find(&mut self, mut a: usize) -> usize {
        while self.0[a] != a {
            self.0[a] = self.0[self.0[a]];
            a = self.0[a];
        }
        a
    }

    fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.0[hi] = lo;
        }
    }
}

/// The route islands of the merged graphs, with each stage's ground components mapped onto them.
struct Islands {
    /// Node id -> island (dense ids), positions per node index.
    ids: Vec<u32>,
    pos: Vec<[f64; 3]>,
    island: Vec<usize>,
    /// The main (largest) island.
    main: usize,
    /// Per stage (0 normal, 1 detailed), ground component -> islands.
    by_comp: [BTreeMap<u32, BTreeSet<usize>>; 2],
    /// Per stage, a node's surface -> its island.
    node_at: [HashMap<usize, usize>; 2],
    sizes: Vec<usize>,
}

fn islands(graphs: &[StageGraph], surveys: &[&StageSurvey], dset: &BTreeSet<(i64, i64)>, off: (i64, i64)) -> Islands {
    let mut index: HashMap<u32, usize> = HashMap::new();
    let (mut ids, mut pos) = (Vec::new(), Vec::new());
    let mut edges = Vec::new();
    let mut at_comp: Vec<(usize, usize, u32, usize)> = Vec::new();
    for gr in graphs {
        let key = (
            (gr.origin.0 / 100.0).round() as i64 - off.0,
            (gr.origin.1 / 100.0).round() as i64 - off.1,
        );
        let st = usize::from(dset.contains(&key));
        let mut local = Vec::with_capacity(gr.nodes.len());
        for &(id, p, k, _, _) in &gr.nodes {
            let q = *index.entry(id).or_insert_with(|| {
                ids.push(id);
                pos.push([p.0, p.1, p.2]);
                ids.len() - 1
            });
            local.push(q);
            if let Some(sv) = surveys.iter().find(|s| usize::from(s.detailed) == st)
                && let Some(&c) = sv.comp.get(k)
                && c != u32::MAX
            {
                at_comp.push((q, st, c, k));
            }
        }
        for &(a, b, _) in &gr.pairs {
            if let (Some(&x), Some(&y)) = (local.get(a), local.get(b)) {
                edges.push((x, y));
            }
        }
    }
    let mut u = Union::new(ids.len());
    for (a, b) in edges {
        u.join(a, b);
    }
    let roots: Vec<usize> = (0..ids.len()).map(|k| u.find(k)).collect();
    let mut dense: BTreeMap<usize, usize> = BTreeMap::new();
    let mut island = Vec::with_capacity(roots.len());
    let mut sizes: Vec<usize> = Vec::new();
    for &r in &roots {
        let next = dense.len();
        let d = *dense.entry(r).or_insert(next);
        if d == sizes.len() {
            sizes.push(0);
        }
        sizes[d] += 1;
        island.push(d);
    }
    let main = sizes
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
        .map_or(0, |m| m.0);
    let mut by_comp: [BTreeMap<u32, BTreeSet<usize>>; 2] = [BTreeMap::new(), BTreeMap::new()];
    let mut node_at: [HashMap<usize, usize>; 2] = [HashMap::new(), HashMap::new()];
    for (q, st, c, k) in at_comp {
        by_comp[st].entry(c).or_default().insert(island[q]);
        node_at[st].entry(k).or_insert(island[q]);
    }
    Islands {
        ids,
        pos,
        island,
        main,
        by_comp,
        node_at,
        sizes,
    }
}

impl Islands {
    /// The route island of a ground component: the main island when the component holds any of its nodes, else
    /// the largest island it holds (a component holds the nodes of many small route islands beside a large one).
    fn of(&self, detailed: bool, c: u32) -> BTreeSet<usize> {
        let Some(all) = self.by_comp[usize::from(detailed)].get(&c) else {
            return BTreeSet::new();
        };
        if all.contains(&self.main) {
            return [self.main].into();
        }
        all.iter()
            .copied()
            .max_by(|&a, &b| self.sizes[a].cmp(&self.sizes[b]).then(b.cmp(&a)))
            .into_iter()
            .collect()
    }

    /// A floor's route islands: those of the route nodes standing on it, else its ground components' ([`Islands::of`]).
    fn floor(&self, f: &Floor) -> BTreeSet<usize> {
        let at = &self.node_at[usize::from(f.detailed)];
        let own: BTreeSet<usize> = f
            .members
            .iter()
            .filter_map(|&k| at.get(&(k as usize)).copied())
            .collect();
        if !own.is_empty() {
            return own;
        }
        f.comps.keys().flat_map(|&c| self.of(f.detailed, c)).collect()
    }

    /// The ground holds main-island nodes in one of the floor's components (the mesh joins it).
    fn ground_joined(&self, f: &Floor) -> bool {
        f.comps.keys().any(|c| {
            self.by_comp[usize::from(f.detailed)]
                .get(c)
                .is_some_and(|s| s.contains(&self.main))
        })
    }

    /// The route node nearest `p` within 3 m across and 2 m up or down on one of `isl` (any island when empty).
    fn nearest(&self, p: [f64; 3], isl: &BTreeSet<usize>) -> Option<usize> {
        let mut best: Option<(f64, usize)> = None;
        for (k, q) in self.pos.iter().enumerate() {
            let (dx, dz, dy) = (q[0] - p[0], q[2] - p[2], q[1] - p[1]);
            if dx.abs() > 3.0 || dz.abs() > 3.0 || !(-1.5..=3.0).contains(&dy) {
                continue;
            }
            if !isl.is_empty() && !isl.contains(&self.island[k]) {
                continue;
            }
            let d = dx.hypot(dz) + (dy - 0.95).abs();
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, k));
            }
        }
        best.map(|b| b.1)
    }

    fn node_value(&self, k: Option<usize>, p: [f64; 3]) -> Value {
        let Some(k) = k else { return Value::Null };
        let q = self.pos[k];
        Value::dict([
            ("id", Value::Int(i128::from(self.ids[k]))),
            ("pos", Value::floats(&q.map(r3))),
            ("island", Value::Int(self.island[k] as i128)),
            (
                "distance",
                Value::Float(r2((q[0] - p[0]).hypot(q[2] - p[2]).hypot(q[1] - 0.95 - p[1]))),
            ),
        ])
    }
}

fn r3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// What [`finish`] made.
#[derive(Debug, Clone, Default)]
pub struct Finished {
    /// The report (`bfbc2-navfeat`).
    pub report: Option<Value>,
    /// The side file's links.
    pub links: Vec<Value>,
    /// The log lines.
    pub lines: Vec<String>,
}

/// The floor's verdict: (reached on foot, reached with the ladder links, cause).
fn verdict(f: &Floor, isl: &Islands, ladder_join: &mut Union) -> (bool, bool, String) {
    let on_main = |c: u32, u: &mut Union| -> (bool, bool) {
        let set = isl.of(f.detailed, c);
        let walk = set.contains(&isl.main);
        let lad = set.iter().any(|&s| u.find(s) == u.find(isl.main));
        (walk, lad)
    };
    let own = isl.floor(f);
    let root = ladder_join.find(isl.main);
    let walk = own.contains(&isl.main);
    let lad = own.iter().any(|&s| ladder_join.find(s) == root);
    if walk {
        return (true, true, String::new());
    }
    if lad {
        return (false, true, "ladder only".into());
    }
    if f.kept > 0 && isl.ground_joined(f) {
        return (
            false,
            false,
            "no route join (the mesh joins it, the route graph does not)".into(),
        );
    }
    // why: what joins it to the main network's ground, or what turned its surfaces down
    let main_comp = |c: &u32, u: &mut Union| on_main(*c, u).0;
    let step = f
        .steps
        .iter()
        .filter(|(c, _)| main_comp(c, ladder_join))
        .map(|(_, &d)| d)
        .fold(f64::INFINITY, f64::min);
    let gap = f
        .gaps
        .iter()
        .filter(|(c, _)| main_comp(c, ladder_join))
        .map(|(_, &d)| d)
        .min();
    if f.kept == 0 && f.ok == 0 {
        let top = f.why.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)));
        return (false, false, format!("rules: {}", top.map_or("unknown", |t| *t.0)));
    }
    if f.kept == 0 && f.kept_before_roof > 0 {
        return (false, false, "roof rule (no anchor on it)".into());
    }
    if step.is_finite() {
        return (false, false, format!("step height ({step:.2} m)"));
    }
    if let Some(g) = gap {
        return (false, false, format!("sampling gap ({g} column(s))"));
    }
    if !f.ladders.is_empty() {
        return (false, false, "ladder only (no ladder link)".into());
    }
    if f.stair {
        return (false, false, "missing stair link".into());
    }
    if f.walls.iter().any(|(c, w)| w.3 && main_comp(c, ladder_join)) {
        return (
            false,
            false,
            "closed (a refused opening: capsule, slope or sill)".into(),
        );
    }
    if f.walls.keys().any(|c| main_comp(c, ladder_join)) {
        return (false, false, "closed (a wall between it and the network)".into());
    }
    if !f.why.is_empty() && f.ok * 2 < f.cells {
        let top = f.why.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)));
        return (false, false, format!("rules: {}", top.map_or("unknown", |t| *t.0)));
    }
    (false, false, "no access (no step, stair or ladder joins it)".into())
}

/// Phase two: the islands, each floor's verdict, the interiors, doorways, breaches and ladder links; the report and
/// the side file's links.
#[must_use]
pub fn finish(
    feat: &Features,
    graphs: &[StageGraph],
    surveys: &[&StageSurvey],
    dset: &BTreeSet<(i64, i64)>,
    off: (i64, i64),
    ladders: &[Ladder],
    objects: &[Placed],
    graph_ladders: usize,
) -> Finished {
    let isl = islands(graphs, surveys, dset, off);
    let mut out = Finished::default();
    // the ladder links: one per (ladder, foot island, top island), the stage's own
    let mut ladder_join = Union::new(isl.sizes.len().max(1));
    let mut seen: BTreeSet<(usize, Vec<usize>, Vec<usize>)> = BTreeSet::new();
    let (mut n_links, mut n_join) = (0usize, 0usize);
    let mut ladder_links: Vec<Value> = Vec::new();
    for sv in surveys {
        for &(li, pf, cf, pt, ct) in &sv.ladders {
            let (fi, ti) = (isl.of(sv.detailed, cf), isl.of(sv.detailed, ct));
            let key = (li, fi.iter().copied().collect(), ti.iter().copied().collect());
            if !seen.insert(key) {
                continue;
            }
            let joins = !fi.is_empty() && !ti.is_empty() && fi.is_disjoint(&ti);
            if let (Some(&a), Some(&b)) = (fi.iter().next(), ti.iter().next()) {
                ladder_join.join(a, b);
            }
            n_links += 1;
            n_join += usize::from(joins);
            let lad = ladders.get(li).copied().unwrap_or(Ladder { lo: pf, hi: pt });
            let centre = [f64::midpoint(lad.lo[0], lad.hi[0]), f64::midpoint(lad.lo[2], lad.hi[2])];
            let (fx, fz) = (centre[0] - pf[0], centre[1] - pf[2]);
            let len = fx.hypot(fz).max(1e-6);
            let nf = isl.nearest(pf, &fi);
            let nt = isl.nearest(pt, &ti);
            ladder_links.push(Value::dict([
                ("kind", Value::Str("ladder".into())),
                ("two-way", Value::Bool(true)),
                ("bottom", Value::floats(&pf.map(r3))),
                ("top", Value::floats(&pt.map(r3))),
                ("rise", Value::Float(r2(pt[1] - pf[1]))),
                (
                    "length",
                    Value::Float(r2((pt[0] - pf[0]).hypot(pt[2] - pf[2]).hypot(pt[1] - pf[1]))),
                ),
                ("bottom_node", isl.node_value(nf, pf)),
                ("top_node", isl.node_value(nt, pt)),
                ("joins_islands", Value::Bool(joins)),
                ("in_graph", Value::Bool(feat.ladder_links == LadderLinks::Graph)),
                ("face", Value::floats(&[r3(fx / len), r3(fz / len)])),
                (
                    "ladder",
                    Value::dict([
                        ("index", Value::Int(li as i128)),
                        ("lo", Value::floats(&lad.lo.map(r3))),
                        ("hi", Value::floats(&lad.hi.map(r3))),
                    ]),
                ),
                ("by", Value::Str("navkit".into())),
                ("when", Value::Null),
            ]));
        }
    }
    if feat.ladder_side() {
        out.links.extend(ladder_links);
        out.lines.push(format!(
            "ladder links: {n_links} for {} ladders ({n_join} join two route islands; {graph_ladders} in the route \
             graph)",
            ladders.len()
        ));
    }
    // floors and structures
    let mut floors: Vec<&Floor> = surveys.iter().flat_map(|s| s.floors.iter()).collect();
    floors.sort_by(|a, b| {
        a.bbox[0]
            .total_cmp(&b.bbox[0])
            .then(a.bbox[1].total_cmp(&b.bbox[1]))
            .then(a.y.total_cmp(&b.y))
    });
    let mut su = Union::new(floors.len());
    {
        let mut by_col: BTreeMap<(bool, usize), usize> = BTreeMap::new();
        for (fi, f) in floors.iter().enumerate() {
            for &(c, _) in &f.columns {
                match by_col.get(&(f.detailed, c)) {
                    Some(&o) => su.join(o, fi),
                    None => {
                        by_col.insert((f.detailed, c), fi);
                    }
                }
            }
        }
    }
    let mut verdicts = Vec::with_capacity(floors.len());
    let mut causes: BTreeMap<String, usize> = BTreeMap::new();
    for f in &floors {
        verdicts.push(verdict(f, &isl, &mut ladder_join));
    }
    let mut structures: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for fi in 0..floors.len() {
        let r = su.find(fi);
        structures.entry(r).or_default().push(fi);
    }
    // accessible (XNAV-FLOOR-1): reached, a ladder ends at it, or under a roof (an interior) and not mostly
    // on forbidden objects (vehicles and props DICE keeps bots off); kept ground is no evidence (the sector-edge seeds
    // keep roofs as islands), nor a stair surface beside it (object edges and eaves read as stairs)
    let accessible = |f: &Floor, v: &(bool, bool, String)| {
        let forbidden = f.why.get("forbidden object").copied().unwrap_or(0) as usize * 2 > f.cells;
        v.0 || v.1 || !f.ladders.is_empty() || (f.roofed >= 0.5 && !forbidden)
    };
    for (f, v) in floors.iter().zip(&verdicts) {
        if !v.0 && accessible(f, v) {
            *causes
                .entry(v.2.split(" (").next().unwrap_or("").to_owned())
                .or_insert(0) += 1;
        }
    }
    // multi-floor structures: two or more accessible floors 1.8 m or more apart over one footprint
    let multi: Vec<Vec<usize>> = structures
        .values()
        .map(|m| {
            m.iter()
                .copied()
                .filter(|&i| accessible(floors[i], &verdicts[i]))
                .collect::<Vec<_>>()
        })
        .filter(|m| {
            let mut ys: Vec<f64> = m.iter().map(|&i| floors[i].y).collect();
            ys.sort_by(f64::total_cmp);
            ys.windows(2).any(|w| w[1] - w[0] >= 1.8)
        })
        .collect();
    let multi_ok = multi.iter().filter(|m| m.iter().all(|&i| verdicts[i].0)).count();
    let multi_ok_lad = multi.iter().filter(|m| m.iter().all(|&i| verdicts[i].1)).count();
    let n_floors = floors.len();
    let n_access = floors.iter().zip(&verdicts).filter(|(f, v)| accessible(f, v)).count();
    let n_reach = verdicts.iter().filter(|v| v.0).count();
    let n_reach_lad = verdicts.iter().filter(|v| v.1).count();
    let upper: Vec<usize> = (0..n_floors).filter(|&i| floors[i].elevated >= 0.5).collect();
    let upper_access: Vec<usize> = upper
        .iter()
        .copied()
        .filter(|&i| accessible(floors[i], &verdicts[i]))
        .collect();
    // interiors
    let (mut int_all, mut int_main) = (0.0f64, 0.0f64);
    for sv in surveys {
        int_all += sv.interior_cells as f64 * sv.cell_area;
        for (&c, &cnt) in &sv.interior_by_comp {
            if isl.of(sv.detailed, c).contains(&isl.main) {
                int_main += f64::from(cnt) * sv.cell_area;
            }
        }
    }
    let interiors: Vec<usize> = (0..n_floors).filter(|&i| floors[i].roofed >= 0.5).collect();
    let closed: Vec<usize> = interiors.iter().copied().filter(|&i| !verdicts[i].0).collect();
    // doorways (the side file's joins, for the "with links" measures)
    let mut side_joins: Vec<(usize, usize)> = Vec::new();
    let (mut doors, mut doors_open, mut door_links, mut doors_none, mut doors_off) = (0, 0, 0, 0, 0);
    let mut door_rows = Vec::new();
    let mut windows = 0;
    for sv in surveys {
        windows += sv.windows;
        for d in &sv.doors {
            doors += 1;
            let o = &objects[d.object];
            let mut by_island: BTreeMap<usize, (f64, [f64; 3])> = BTreeMap::new();
            for (&c, &(dist, p)) in &d.comps {
                for s in isl.of(sv.detailed, c) {
                    let e = by_island.entry(s).or_insert((f64::INFINITY, p));
                    if dist < e.0 {
                        *e = (dist, p);
                    }
                }
            }
            let state = if by_island.is_empty() {
                doors_none += 1;
                "no ground"
            } else if by_island.len() == 1 {
                if by_island.contains_key(&isl.main) {
                    doors_open += 1;
                    "open"
                } else {
                    doors_off += 1;
                    "open, off the network"
                }
            } else {
                "two islands"
            };
            if by_island.len() >= 2 {
                // a doorway link from the main island's side (or the largest) to each other side
                let first = if by_island.contains_key(&isl.main) {
                    isl.main
                } else {
                    *by_island.keys().max_by_key(|&&s| isl.sizes[s]).unwrap_or(&0)
                };
                let a = by_island[&first].1;
                for (&s, &(_, b)) in &by_island {
                    if s == first {
                        continue;
                    }
                    door_links += 1;
                    side_joins.push((first, s));
                    if feat.doorways
                        && let (Some(bn), Some(tn)) = (
                            isl.nearest(a, &[first].into()),
                            isl.nearest(b, &[s].into()),
                        )
                        && isl.island[bn] != isl.island[tn]
                    {
                        out.links.push(Value::dict([
                            ("kind", Value::Str("door".into())),
                            ("two-way", Value::Bool(true)),
                            ("bottom", Value::floats(&a.map(r3))),
                            ("top", Value::floats(&b.map(r3))),
                            ("rise", Value::Float(r2(b[1] - a[1]))),
                            ("length", Value::Float(r2((b[0] - a[0]).hypot(b[2] - a[2])))),
                            ("bottom_node", isl.node_value(Some(bn), a)),
                            ("top_node", isl.node_value(Some(tn), b)),
                            ("joins_islands", Value::Bool(true)),
                            ("in_graph", Value::Bool(false)),
                            (
                                "object",
                                Value::dict([
                                    ("name", Value::Str(o.name.clone())),
                                    ("index", Value::Int(o.index as i128)),
                                    ("pdt", Value::Str(o.pdt.clone())),
                                ]),
                            ),
                            ("by", Value::Str("navkit".into())),
                            ("when", Value::Null),
                        ]));
                    }
                }
            }
            door_rows.push(Value::dict([
                ("name", Value::Str(o.name.clone())),
                ("index", Value::Int(o.index as i128)),
                ("pos", Value::floats(&o.pos.map(r2))),
                ("state", Value::Str(state.into())),
                ("islands", Value::Int(by_island.len() as i128)),
                (
                    "blocked",
                    Value::dict(d.blocked.iter().map(|(k, v)| (*k, Value::Int(i128::from(*v))))),
                ),
            ]));
        }
    }
    if feat.doorways {
        out.lines.push(format!(
            "doorways: {doors} doors - {doors_open} open on the network, {door_links} doorway link(s), {doors_off} \
             off it, {doors_none} without ground; {windows} windows (not linked)"
        ));
    }
    // entries (XNAV-DOOR-2): an unreached accessible floor beside main-network ground across an opening the rules
    // refused (a frame narrower than the capsule, a sill, a slope), linked through it
    let mut entries = 0;
    let mut entered: BTreeSet<usize> = BTreeSet::new();
    for (i, (f, v)) in floors.iter().zip(&verdicts).enumerate() {
        // a floor with ground in the mesh (kept): a link from refused ground would lead nowhere
        if v.0 || f.kept == 0 || !accessible(f, v) {
            continue;
        }
        let best = f
            .walls
            .iter()
            .filter(|(c, w)| w.3 && isl.of(f.detailed, **c).contains(&isl.main))
            .min_by(|a, b| a.1.0.total_cmp(&b.1.0));
        let Some((_, &(d, a, b, _))) = best else { continue };
        entries += 1;
        entered.insert(i);
        for s in isl.floor(f) {
            side_joins.push((s, isl.main));
        }
        if feat.doorways {
            let own = isl.floor(f);
            if !own.is_empty()
                && let (Some(bn), Some(tn)) = (isl.nearest(a, &own), isl.nearest(b, &[isl.main].into()))
                && isl.island[bn] != isl.island[tn]
            {
                out.links.push(Value::dict([
                    ("kind", Value::Str("entry".into())),
                    ("two-way", Value::Bool(true)),
                    ("bottom", Value::floats(&a.map(r3))),
                    ("top", Value::floats(&b.map(r3))),
                    ("rise", Value::Float(r2(b[1] - a[1]))),
                    ("length", Value::Float(r2(d))),
                    ("bottom_node", isl.node_value(Some(bn), a)),
                    ("top_node", isl.node_value(Some(tn), b)),
                    ("joins_islands", Value::Bool(true)),
                    ("in_graph", Value::Bool(false)),
                    ("refused_by", Value::Str(v.2.clone())),
                    ("by", Value::Str("navkit".into())),
                    ("when", Value::Null),
                ]));
            }
        }
    }
    if feat.doorways {
        out.lines.push(format!(
            "entries: {entries} link(s) through openings the rules refused, from unreached floors to the network"
        ));
    }
    // breaches: a closed interior of a destructible building, across its wall to the main network
    let mut breach = 0;
    for &i in &closed {
        if entered.contains(&i) {
            continue;
        }
        let f = floors[i];
        let Some(di) = f.destructible else { continue };
        let best = f
            .walls
            .iter()
            .filter(|(c, _)| isl.of(f.detailed, **c).contains(&isl.main))
            .min_by(|a, b| a.1.0.total_cmp(&b.1.0));
        let Some((_, &(d, a, b, _))) = best else { continue };
        breach += 1;
        if feat.breaches {
            let o = &objects[di];
            let own = isl.floor(f);
            if !own.is_empty()
                && let (Some(bn), Some(tn)) = (isl.nearest(a, &own), isl.nearest(b, &[isl.main].into()))
                && isl.island[bn] != isl.island[tn]
            {
                out.links.push(Value::dict([
                    ("kind", Value::Str("breach".into())),
                    ("two-way", Value::Bool(true)),
                    ("bottom", Value::floats(&a.map(r3))),
                    ("top", Value::floats(&b.map(r3))),
                    ("rise", Value::Float(r2(b[1] - a[1]))),
                    ("length", Value::Float(r2(d))),
                    ("bottom_node", isl.node_value(Some(bn), a)),
                    ("top_node", isl.node_value(Some(tn), b)),
                    ("joins_islands", Value::Bool(true)),
                    ("in_graph", Value::Bool(false)),
                    (
                        "condition",
                        Value::dict([
                            ("object", Value::Str(o.name.clone())),
                            ("index", Value::Int(o.index as i128)),
                            ("pdt", Value::Str(o.pdt.clone())),
                            ("event", Value::Str("destroyed".into())),
                        ]),
                    ),
                    ("by", Value::Str("navkit".into())),
                    ("when", Value::Null),
                ]));
            }
        }
    }
    if feat.breaches {
        out.lines.push(format!(
            "breaches: {breach} conditional link(s) from {} closed interiors (of {} interior floors)",
            closed.len(),
            interiors.len()
        ));
    }
    // reached with every side-file link (ladders, doorways, entries; not the conditional breaches)
    let mut all_join = ladder_join.clone();
    for &(a, b) in &side_joins {
        all_join.join(a, b);
    }
    let main_root = all_join.find(isl.main);
    let reached_links: Vec<bool> = floors
        .iter()
        .map(|f| isl.floor(f).into_iter().any(|s| all_join.find(s) == main_root))
        .collect();
    let acc_links = floors
        .iter()
        .zip(&verdicts)
        .zip(&reached_links)
        .filter(|((f, v), r)| accessible(f, v) && (v.0 || **r))
        .count();
    let closed_links = closed.iter().filter(|&&i| !reached_links[i]).count();
    let multi_ok_links = multi
        .iter()
        .filter(|m| m.iter().all(|&i| verdicts[i].0 || reached_links[i]))
        .count();
    let cov = if int_all > 0.0 { 100.0 * int_main / int_all } else { 0.0 };
    out.lines.push(format!(
        "floors: {n_floors} found ({} accessible), {n_reach} reached on foot, {n_reach_lad} with ladder links; \
         {} of {} multi-floor structures fully connected; interiors {:.0} of {:.0} m2 on the network ({cov:.1} %), \
         {} closed",
        n_access,
        multi_ok,
        multi.len(),
        int_main,
        int_all,
        closed.len()
    ));
    if feat.report {
        let int = |v: usize| Value::Int(v as i128);
        let summary = Value::dict([
            ("route_islands", int(isl.sizes.len())),
            ("main_island_nodes", int(isl.sizes.get(isl.main).copied().unwrap_or(0))),
            ("ladders", int(ladders.len())),
            ("ladder_links", int(n_links)),
            ("ladder_links_joining_islands", int(n_join)),
            ("ladder_links_in_graph", int(graph_ladders)),
            ("floors", int(n_floors)),
            ("floors_accessible", int(n_access)),
            ("floors_reached", int(n_reach)),
            ("floors_reached_with_ladders", int(n_reach_lad)),
            (
                "accessible_reached",
                int(floors
                    .iter()
                    .zip(&verdicts)
                    .filter(|(f, v)| accessible(f, v) && v.0)
                    .count()),
            ),
            (
                "accessible_reached_with_ladders",
                int(floors
                    .iter()
                    .zip(&verdicts)
                    .filter(|(f, v)| accessible(f, v) && v.1)
                    .count()),
            ),
            ("upper_floors", int(upper.len())),
            ("upper_floors_accessible", int(upper_access.len())),
            (
                "upper_floors_reached",
                int(upper.iter().filter(|&&i| verdicts[i].0).count()),
            ),
            (
                "upper_floors_reached_with_ladders",
                int(upper.iter().filter(|&&i| verdicts[i].1).count()),
            ),
            ("multi_floor_structures", int(multi.len())),
            ("multi_floor_connected", int(multi_ok)),
            ("multi_floor_connected_with_ladders", int(multi_ok_lad)),
            ("interior_m2", Value::Float(r1(int_all))),
            ("interior_on_network_m2", Value::Float(r1(int_main))),
            ("interior_coverage", Value::Float(r2(cov))),
            ("interior_floors", int(interiors.len())),
            ("closed_interiors", int(closed.len())),
            ("doors", int(doors)),
            ("doors_open", int(doors_open)),
            ("doorway_links", int(door_links)),
            ("entry_links", int(entries)),
            ("accessible_reached_with_links", int(acc_links)),
            ("multi_floor_connected_with_links", int(multi_ok_links)),
            ("closed_interiors_with_links", int(closed_links)),
            ("doors_off_network", int(doors_off)),
            ("doors_without_ground", int(doors_none)),
            ("windows", int(windows)),
            ("breach_links", int(breach)),
            ("causes", Value::dict(causes.iter().map(|(k, v)| (k.clone(), int(*v))))),
        ]);
        let roots: Vec<usize> = (0..n_floors).map(|i| su.find(i)).collect();
        let rows: Vec<Value> = floors
            .iter()
            .zip(&verdicts)
            .enumerate()
            .filter(|(_, (f, v))| !v.0 && accessible(f, v))
            .map(|(i, (f, v))| {
                Value::dict([
                    ("structure", int(roots[i])),
                    (
                        "kind",
                        Value::Str(
                            match (f.elevated >= 0.5, f.roofed >= 0.5) {
                                (true, true) => "upper floor",
                                (true, false) => "roof or platform",
                                (false, true) => "interior",
                                (false, false) => "floor",
                            }
                            .into(),
                        ),
                    ),
                    ("name", Value::Str(f.name.clone())),
                    ("y", Value::Float(r2(f.y))),
                    ("area_m2", Value::Float(r1(f.area))),
                    ("bbox", Value::floats(&f.bbox.map(r1))),
                    ("pitch", Value::Float(if f.detailed { 0.2 } else { 0.8 })),
                    ("kept", Value::Float(r1(100.0 * f.kept as f64 / f.cells.max(1) as f64))),
                    ("reached_with_ladders", Value::Bool(v.1)),
                    ("cause", Value::Str(v.2.clone())),
                ])
            })
            .collect();
        out.report = Some(Value::dict([
            ("format", Value::Str("bfbc2-navfeat".into())),
            ("version", Value::Int(1)),
            ("features", Value::Str(feat.describe())),
            ("summary", summary),
            ("unreached_floors", Value::List(rows)),
            ("doors", Value::List(door_rows)),
        ]));
    }
    out
}

/// The side file (`<level>.traversal.json`, format `bfbc2-traversal` version 2: version 1's link fields, plus
/// `in_graph`, a ladder's `face` and box, a door's `object`, a breach's `condition`) for the path data `data`.
#[must_use]
pub fn side_file(level: &str, pathdata_name: &str, pathdata_sha1: &str, links: Vec<Value>) -> String {
    let doc = Value::dict([
        ("format", Value::Str("bfbc2-traversal".into())),
        ("version", Value::Int(2)),
        ("level", Value::Str(level.into())),
        ("pathdata", Value::Str(pathdata_name.into())),
        ("pathdata_sha1", Value::Str(pathdata_sha1.into())),
        ("links", Value::List(links)),
    ]);
    let mut text = crate::pyjson::dumps(&doc, Some(1));
    text.push('\n');
    text
}

#[cfg(test)]
#[path = "navfeat_tests.rs"]
mod tests;
