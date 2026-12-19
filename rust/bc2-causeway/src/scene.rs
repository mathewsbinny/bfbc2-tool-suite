//! A read BFBC2 level ([`crate::level::Level`]) as causeway's source scene (`.cwscene`, causeway docs/06-format.md
//! 6.2): Frostbite's Y-up frame turned Z-up once, here (`(x, y, z)` -> `(x, z, y)`, which also turns DICE's
//! left-handed frame right-handed).
//!
//! What goes where:
//!
//! - **Solids** (`PIEC`): the 'h' and 'c' collision bodies (the ones the AI queries see) of every placed object and
//!   static-group member; a piece shown by a destructible part's health state is `destructible(part, state)` (state
//!   0 the healthiest: DSTR-STATE-3), its object in `PART`. A blueprint flagged `ForbidPathfinding` or
//!   `ExcludeFromPathfinding` gives `no_nav` pieces (KYG-IN-1's exclusion predicates; its destructible parts stay
//!   destructible), a ladder blueprint `ladder` pieces, a dynamic (physics) object no solid at all (the run time's
//!   dynamic blockers). Each piece's `body` is its body letter.
//! - **Terrain** (`HFLD`): the height field kept as a grid (its 16-bit samples as stored, the top value 65535 taken
//!   down one step because causeway reads it as a hole).
//! - **Water** (`WATR`): the water mesh split into its connected surfaces; the largest is the sea, the rest ponds.
//! - **Links** (`LINK`): ladders, bottom to top, both ways.
//! - **Sites** (`XSIT`): vehicle spawners with each seat's entry point, radius and nearest exit point (BFBC2's exit
//!   points belong to the vehicle, not a seat); helipads, docks, airstrips and carrier decks from the placed
//!   objects' blueprints, as their collision footprint.
//! - **Seeds** (`SEED`): soldier spawns, vehicle spawns, objectives.
//! - **Agent classes** (`CLAS`): infantry, light and heavy ground vehicles, boats, helicopters (and aeroplanes when
//!   the level has a fixed-wing spawner).
//!
//! **Object references** (`DestObject.object_ref`, docs/07 7.1): a placed object's `Enumeration`; a static-group
//! member's `Enums` entry with bit 30 set ([`crate::level::REF_GROUP_MEMBER`]); a placed object with `Enumeration`
//! 0 its ordinal among the partition's placements with bit 31 set ([`crate::level::REF_BY_ORDINAL`]). A part's
//! `part_number` is its `PartComponentData` ordinal in the object.

use std::collections::BTreeMap;

use causeway_format::common::{AgentClass, DestObject, DestPart, DestState, Domain, NONE_U16, NONE_U32};
use causeway_format::conc::{COVER_NONE, CoverLayer, CoverRegion, cover_cell};
use causeway_format::hash::{Hash128, hex};
use causeway_format::nav::{LINK_BIDIR, LinkKind};
use causeway_format::scene::{
    HF_HOLE, Heightfield, Piece, PieceKind, SEAT_PARACHUTE, Scene, SceneLink, Seat, Seed, SeedKind, Site, SiteKind,
    WaterBody, WaterKind,
};

use crate::level::{BODIES, Blueprint, Level, Placed, Tri};

/// The adapter's identity, in every scene's `META` and source hash (scene-2, round CW7: quays and harbour pieces are
/// dock sites; scene-3, round CW14: `DisablePathfinding = PdtWhenAlive` objects' intact pieces are no solid).
pub const ADAPTER: &str = concat!("bc2-causeway ", env!("CARGO_PKG_VERSION"), " scene-3");

/// Which part of the level the scene covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    /// CW0's core box: the soldier spawns and objective areas plus a margin, clipped to NavKit's box.
    Core,
    /// NavKit's whole sampling box (the level's objects + 50 m), else the terrain.
    Full,
}

/// Scene options.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// The extent.
    pub extent: Extent,
    /// The core box's margin around its points, metres.
    pub margin: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            extent: Extent::Core,
            margin: 250.0,
        }
    }
}

/// Counts of a scene (all deterministic).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    /// Pieces.
    pub pieces: usize,
    /// Solid triangles (pieces).
    pub solid_tris: usize,
    /// Of them static.
    pub static_tris: usize,
    /// Of them destructible, intact state.
    pub destructible_intact_tris: usize,
    /// Of them destructible, later states.
    pub destructible_later_tris: usize,
    /// Of them no-nav (forbid / exclude).
    pub no_nav_tris: usize,
    /// Of them ladder geometry.
    pub ladder_tris: usize,
    /// Objects placed in the extent (placed + group members).
    pub objects_in_extent: usize,
    /// Dynamic objects left out of the solids.
    pub dynamic_objects: usize,
    /// Objects whose blueprint says `DisablePathfinding = PdtWhenAlive` (doors, gates): their intact pieces left out
    /// of the solids (round CW14).
    pub pass_when_alive: usize,
    /// Destructible objects, parts, states.
    pub dest_objects: usize,
    /// Parts.
    pub dest_parts: usize,
    /// States.
    pub dest_states: usize,
    /// Destructible objects with a ruin part.
    pub ruin_objects: usize,
    /// Height-field samples.
    pub hf_samples: usize,
    /// Height-field size (width, height).
    pub hf_size: (u32, u32),
    /// Samples at 65535 taken down one step.
    pub hf_clamped: usize,
    /// Water bodies.
    pub water_bodies: usize,
    /// Water triangles.
    pub water_tris: usize,
    /// Water bodies' surface heights (decimetres) and areas (m2), largest first.
    pub water: Vec<(i64, u64)>,
    /// Ladder links.
    pub ladders: usize,
    /// Vehicle spawner sites.
    pub spawners: usize,
    /// Seats over all spawners.
    pub seats: usize,
    /// Spawners whose vehicle blueprint was not found.
    pub spawners_unresolved: usize,
    /// Scripted vehicles (BFBC2's `vehicles/static`: fly-bys, air strikes) left out.
    pub scripted_vehicles: usize,
    /// Helipads, docks, airstrips, decks.
    pub object_sites: [usize; 4],
    /// Soldier spawn, vehicle spawn and objective seeds.
    pub seeds: [usize; 3],
    /// Agent classes.
    pub classes: usize,
    /// Pieces whose signed volume in Frostbite's frame is positive / negative (see [`FLIP_WINDING`]).
    pub winding: (usize, usize),
    /// Ground cover (round BOT-18a; not in [`Counts::line`], so scenes without it keep their bytes): `GCOV` layers.
    pub ground_types: usize,
    /// `GCOV` raster cells with ground cover.
    pub ground_cells: usize,
    /// Of them with a type at least 0.3 m tall.
    pub ground_tall_cells: usize,
    /// Why the scene has no ground cover (round CONC-ALL; empty when it has some): the `ground_cover` META line
    /// says it too, and causeway's empty `CONC` carries it into the `.cwnav`.
    pub ground_none: String,
    /// Where the ground cover was read from (round CONC-ALL, `GroundSource::sources`).
    pub ground_sources: String,
}

impl Counts {
    /// One line of `key=value` pairs.
    #[must_use]
    pub fn line(&self) -> String {
        format!(
            "pieces={} solid_tris={} static={} dest_intact={} dest_later={} no_nav={} ladder_tris={} objects={} \
             dynamic_skipped={} pass_when_alive={} dest_objects={} parts={} states={} ruins={} hf={}x{} hf_clamped={} water_bodies={} \
             water_tris={} ladders={} spawners={} seats={} spawners_unresolved={} scripted={} helipads={} docks={} \
             airstrips={} decks={} soldier_spawns={} vehicle_spawns={} objectives={} classes={}",
            self.pieces,
            self.solid_tris,
            self.static_tris,
            self.destructible_intact_tris,
            self.destructible_later_tris,
            self.no_nav_tris,
            self.ladder_tris,
            self.objects_in_extent,
            self.dynamic_objects,
            self.pass_when_alive,
            self.dest_objects,
            self.dest_parts,
            self.dest_states,
            self.ruin_objects,
            self.hf_size.0,
            self.hf_size.1,
            self.hf_clamped,
            self.water_bodies,
            self.water_tris,
            self.ladders,
            self.spawners,
            self.seats,
            self.spawners_unresolved,
            self.scripted_vehicles,
            self.object_sites[0],
            self.object_sites[1],
            self.object_sites[2],
            self.object_sites[3],
            self.seeds[0],
            self.seeds[1],
            self.seeds[2],
            self.classes
        )
    }
}

/// Frostbite -> causeway: `(x, y, z)` -> `(x, z, y)`.
#[must_use]
pub fn zup(p: [f64; 3]) -> [f32; 3] {
    [p[0] as f32, p[2] as f32, p[1] as f32]
}

/// Whether triangle corners are reordered (a, c, b) on the way to Z up. The axis swap mirrors the frame, so a normal
/// by the right-hand rule, `(b - a) x (c - a)`, turns from outward to inward. DICE's collision pieces are wound
/// outward in Frostbite's frame (their signed volumes are positive: 10,504 of 10,938 pieces on `MP_005`, 13,899
/// of 14,228 on `MP_002`, 12,403 of 12,973 on `MP_006`, [`Counts::winding`]), so the corners are reordered and the pieces
/// stay outward-wound (upward faces up) in causeway's frame, as its rasteriser expects.
pub const FLIP_WINDING: bool = true;

/// The box (minX, minZ, maxX, maxZ) and the height range a scene covers, Frostbite axes.
#[must_use]
pub fn bounds(lv: &Level, opts: &Options) -> ([f64; 4], [f64; 2]) {
    let terrain_box = lv.terrain.as_ref().map(|h| {
        [
            f64::from(h.min[0]),
            f64::from(h.min[2]),
            f64::from(h.max[0]),
            f64::from(h.max[2]),
        ]
    });
    let full = lv.settings.map(|s| s.bx).or(terrain_box).unwrap_or_else(|| {
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for o in &lv.objects {
            b = [
                b[0].min(o.m[12]),
                b[1].min(o.m[14]),
                b[2].max(o.m[12]),
                b[3].max(o.m[14]),
            ];
        }
        if b[0].is_finite() { b } else { [-1.0, -1.0, 1.0, 1.0] }
    });
    let y = lv.settings.map_or_else(
        || {
            lv.terrain.as_ref().map_or([-50.0, 450.0], |h| {
                [f64::from(h.min[1]) - 30.0, f64::from(h.max[1]) + 150.0]
            })
        },
        |s| s.y,
    );
    let bx = match opts.extent {
        Extent::Full => full,
        Extent::Core if lv.extent_points.is_empty() => full,
        Extent::Core => {
            let m = opts.margin;
            let mut c = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            for p in &lv.extent_points {
                c = [
                    c[0].min(p[0] - m),
                    c[1].min(p[2] - m),
                    c[2].max(p[0] + m),
                    c[3].max(p[2] + m),
                ];
            }
            let c = [
                c[0].max(full[0]),
                c[1].max(full[1]),
                c[2].min(full[2]),
                c[3].min(full[3]),
            ];
            if c[0] < c[2] && c[1] < c[3] { c } else { full }
        }
    };
    (bx, y)
}

fn in_box(b: &[f64; 4], x: f64, z: f64, grow: f64) -> bool {
    b[0] - grow <= x && x <= b[2] + grow && b[1] - grow <= z && z <= b[3] + grow
}

fn tri_in_box(b: &[f64; 4], t: &Tri) -> bool {
    let (x0, x1) = (t[0][0].min(t[1][0]).min(t[2][0]), t[0][0].max(t[1][0]).max(t[2][0]));
    let (z0, z1) = (t[0][2].min(t[1][2]).min(t[2][2]), t[0][2].max(t[1][2]).max(t[2][2]));
    x1 >= b[0] - 2.0 && x0 <= b[2] + 2.0 && z1 >= b[1] - 2.0 && z0 <= b[3] + 2.0
}

/// Heading of a Frostbite matrix in causeway's frame: the angle of its right axis from +x towards +y.
#[must_use]
pub fn yaw(m: &[f64; 16]) -> f32 {
    libm::atan2(m[2], m[0]) as f32
}

/// The vehicle kinds BFBC2's spawners place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleKind {
    /// Quads, jeeps, trucks.
    Light,
    /// Tanks, APCs, mobile AA.
    Heavy,
    /// Boats.
    Boat,
    /// Helicopters and the UAV.
    Heli,
    /// Aeroplanes (the converted Pacific levels).
    Plane,
    /// Stationary weapons and UAV stations (boarded, not driven).
    Emplacement,
    /// Scripted vehicles (`vehicles/static`: fly-bys, air strikes).
    Scripted,
}

/// A vehicle blueprint's kind, by its folder and name.
#[must_use]
pub fn vehicle_kind(bp: &str) -> VehicleKind {
    let bp = bp.to_lowercase();
    let last = bp.rsplit('/').next().unwrap_or("");
    let any = |ks: &[&str]| ks.iter().any(|k| last.contains(k));
    if bp.contains("/static/") {
        VehicleKind::Scripted
    } else if bp.contains("stationary")
        || last.contains("uav_station")
        || any(&["30cal", "bofors", "kord", "tow"]) && !bp.contains("/land/")
    {
        VehicleKind::Emplacement
    } else if bp.contains("/sea/") {
        VehicleKind::Boat
    } else if bp.contains("/air/") {
        VehicleKind::Heli
    } else if any(&["zero_fighter", "corsair", "b25", "b-25"]) {
        VehicleKind::Plane
    } else if any(&[
        "m1a2", "t90", "m3a3", "bmd3", "bmp", "aa-bmd3", "type97", "chiha", "sherman", "m60", "t62",
    ]) {
        VehicleKind::Heavy
    } else {
        VehicleKind::Light
    }
}

/// The agent class ids.
pub mod class {
    /// Infantry.
    pub const INFANTRY: u16 = 0;
    /// Light ground vehicles.
    pub const LIGHT: u16 = 1;
    /// Heavy ground vehicles.
    pub const HEAVY: u16 = 2;
    /// Boats.
    pub const BOAT: u16 = 3;
    /// Helicopters.
    pub const HELI: u16 = 4;
    /// Aeroplanes.
    pub const PLANE: u16 = 5;
    /// `Site.class` of an emplacement (no mobile class).
    pub const NONE: u16 = 0xFFFF;
}

fn kind_class(k: VehicleKind) -> u16 {
    match k {
        VehicleKind::Light => class::LIGHT,
        VehicleKind::Heavy => class::HEAVY,
        VehicleKind::Boat => class::BOAT,
        VehicleKind::Heli => class::HELI,
        VehicleKind::Plane => class::PLANE,
        VehicleKind::Emplacement | VehicleKind::Scripted => class::NONE,
    }
}

/// How high a BFBC2 soldier's jump lifts the feet, mm: the soldier's `JumpStateData.JumpHeight`, 0.95 m (round
/// BOT-PERF-2; `MP_012GR`'s ~0.9 m low walls at objectives 0 and 3).
pub const INFANTRY_JUMP_MM: u32 = 950;

/// The agent classes and their bake settings. Infantry's radius, height, step and slope and the heavy vehicles'
/// radius and height are DICE's `PathfindingSettings` (KYG-PAR-2: 0.4 / 1.9 / 0.28 / 40 and 2.5 / 4); the rest are
/// estimates until causeway's vehicle rounds measure them in game. Cell sizes follow CW0's decisions (infantry 0.2 m,
/// ground vehicles 0.6 m). `origin` is the scene box's corner, millimetres, Z up.
///
/// Infantry jumps [`INFANTRY_JUMP_MM`] (the bake places jump links over low walls). No class sets
/// `causeway_format::common::CLASS_PRONE`: BFBC2 soldiers cannot lie prone, so floors with prone-only clearance are
/// not walkable (round BOT-PERF-2, `MP_012GR` objective 0's crawlspace).
#[must_use]
pub fn agent_classes(origin: [i32; 3], with_planes: bool) -> Vec<AgentClass> {
    let c = |name: &str, id: u16, domain: Domain, v: [u32; 10], tile: u16| {
        AgentClass {
            id,
            domain: domain as u8,
            radius_mm: v[0],
            height_mm: v[1],
            crouch_height_mm: v[2],
            step_mm: v[3],
            slope_cdeg: v[4],
            water_mm: v[5],
            turn_radius_mm: v[6],
            speed_mmps: v[7],
            cell_mm: v[8],
            cell_h_mm: v[9],
            tile_cells: tile,
            layer: id,
            origin_mm: origin,
            // CLASS_PRONE clear for every class: the Bad Company games have no prone.
            flags: 0,
            jump_mm: if domain == Domain::Foot { INFANTRY_JUMP_MM } else { 0 },
            ..AgentClass::default()
        }
        .with_name(name)
    };
    let mut out = vec![
        //                                        radius height crouch step slope water turn speed cell cell_h
        c(
            "infantry",
            class::INFANTRY,
            Domain::Foot,
            [400, 1900, 1200, 280, 4000, 1000, 0, 5000, 200, 100],
            128,
        ),
        c(
            "light_vehicle",
            class::LIGHT,
            Domain::GroundVehicle,
            [1500, 2500, 0, 400, 4000, 800, 6000, 20000, 600, 200],
            128,
        ),
        c(
            "heavy_vehicle",
            class::HEAVY,
            Domain::GroundVehicle,
            [2500, 4000, 0, 400, 2500, 1200, 0, 12000, 600, 200],
            128,
        ),
        c(
            "boat",
            class::BOAT,
            Domain::Boat,
            [2500, 2000, 0, 0, 0, 800, 8000, 15000, 1000, 200],
            64,
        ),
        c(
            "helicopter",
            class::HELI,
            Domain::RotaryWing,
            [8000, 4000, 0, 0, 0, 0, 0, 40000, 2000, 500],
            64,
        ),
    ];
    if with_planes {
        out.push(c(
            "aeroplane",
            class::PLANE,
            Domain::FixedWing,
            [6000, 3000, 0, 0, 0, 0, 150_000, 90000, 4000, 1000],
            32,
        ));
    }
    out
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

struct Builder {
    s: Scene,
    c: Counts,
}

impl Builder {
    fn push_tri(&mut self, t: &Tri) {
        let base = self.s.verts.len() as u32;
        for p in t {
            self.s.verts.push(zup(*p));
        }
        self.s.tris.push(if FLIP_WINDING {
            [base, base + 2, base + 1]
        } else {
            [base, base + 1, base + 2]
        });
    }

    fn piece(&mut self, kind: PieceKind, body: u8, part: u32, state: u8, tris: &[Tri]) {
        if tris.is_empty() {
            return;
        }
        let first = self.s.tris.len() as u32;
        let o = tris[0][0];
        let mut vol = 0.0;
        for t in tris {
            self.push_tri(t);
            let (a, b2, c) = (sub(t[0], o), sub(t[1], o), sub(t[2], o));
            vol += a[0] * (b2[1] * c[2] - b2[2] * c[1]) - a[1] * (b2[0] * c[2] - b2[2] * c[0])
                + a[2] * (b2[0] * c[1] - b2[1] * c[0]);
        }
        if vol > 1e-6 {
            self.c.winding.0 += 1;
        } else if vol < -1e-6 {
            self.c.winding.1 += 1;
        }
        let n = tris.len();
        self.c.solid_tris += n;
        match kind {
            PieceKind::Destructible if state == 0 => self.c.destructible_intact_tris += n,
            PieceKind::Destructible => self.c.destructible_later_tris += n,
            PieceKind::NoNav => self.c.no_nav_tris += n,
            PieceKind::Ladder => self.c.ladder_tris += n,
            _ => self.c.static_tris += n,
        }
        self.s.pieces.push(Piece {
            tri_first: first,
            tri_count: n as u32,
            kind: kind as u8,
            body,
            part,
            ..Piece::default()
        });
        if let Some(p) = self.s.pieces.last_mut() {
            p.state = state;
        }
        self.c.pieces += 1;
    }
}

/// The site kind a placed object's blueprint gives, if any.
#[must_use]
pub fn object_site(bp: &str) -> Option<SiteKind> {
    let last = bp.rsplit('/').next().unwrap_or("").to_lowercase();
    if last.contains("helipad") {
        Some(SiteKind::Helipad)
    } else if last.contains("carrier") || last.contains("flightdeck") {
        Some(SiteKind::Deck)
    } else if last.contains("airstrip") || last.contains("runway") {
        Some(SiteKind::Airstrip)
    } else if last.contains("jetty")
        || last.contains("pier")
        || last.contains("dock")
        || last.contains("quay")
        || last.contains("wharf")
        // Arica Harbor's (MP_006) quay pieces, `harbour_02` / `_04` / `_07_45angle_01` (round CW7); not its fences
        || (last.starts_with("harbour") && !last.contains("fence"))
    {
        Some(SiteKind::Dock)
    } else {
        None
    }
}

fn world_tris(o: &Placed, bp: &Blueprint, letters: &[u8], later: bool) -> Vec<Tri> {
    let mut out = Vec::new();
    for p in &bp.pieces {
        if !letters.contains(&p.body) || (!later && p.part.is_some_and(|(_, s)| s > 0)) {
            continue;
        }
        out.extend(p.tris.iter().map(|t| t.map(|v| crate::level::place(&o.m, v))));
    }
    out
}

/// Union-find's root of `x`, halving the path.
fn uf_find(p: &mut [usize], mut x: usize) -> usize {
    while p[x] != x {
        p[x] = p[p[x]];
        x = p[x];
    }
    x
}

/// Water bodies by surface height (decimetres): (area, lowest component root, triangles).
type Bodies = Vec<(i64, (f64, usize, Vec<Tri>))>;

/// Build the scene.
#[must_use]
pub fn build_scene(lv: &Level, opts: &Options) -> (Scene, Counts) {
    let (bx, yr) = bounds(lv, opts);
    let mut b = Builder {
        s: Scene::default(),
        c: Counts::default(),
    };
    let ladder_bps: std::collections::BTreeSet<&str> = lv.ladders.iter().map(|l| l.bp.as_str()).collect();

    // solids and the destruction graph, object by object (level_geometry's 300 m object rule, 2 m triangle rule)
    let mut sites: Vec<(SiteKind, &Placed)> = Vec::new();
    for o in &lv.objects {
        let Some(bp) = lv.blueprints.get(&o.bp) else { continue };
        if !in_box(&bx, o.m[12], o.m[14], 300.0) {
            continue;
        }
        b.c.objects_in_extent += 1;
        let dynamic = o.flags.as_ref().is_some_and(|f| f.dynamic);
        // the object's parts in PART
        let part_first = b.s.parts.parts.len() as u32;
        if bp.destructible() {
            let oi = b.s.parts.objects.len() as u32;
            b.s.parts.objects.push(DestObject {
                object_ref: o.object_ref,
                part_first,
                part_count: bp.parts.len() as u32,
                ruin_part: bp.ruin.unwrap_or(NONE_U16),
                collapse_pct: bp.collapse_pct,
                reserved: 0,
            });
            if bp.ruin.is_some() {
                b.c.ruin_objects += 1;
            }
            for (k, p) in bp.parts.iter().enumerate() {
                let pi = b.s.parts.parts.len() as u32;
                let full = p.states.first().map_or(0.0, |s| s.0).max(0.0);
                b.s.parts.parts.push(DestPart {
                    object: oi,
                    state_first: b.s.parts.states.len() as u32,
                    state_count: p.states.len() as u16,
                    part_number: k as u16,
                    flags: 0,
                });
                for (si, (h, _)) in p.states.iter().enumerate() {
                    let pm = if full > 0.0 {
                        (f64::from(*h) / f64::from(full) * 1000.0).round().clamp(0.0, 1000.0)
                    } else {
                        0.0
                    };
                    b.s.parts.states.push(DestState {
                        part: pi,
                        health_permille: pm as u16,
                        state: si as u8,
                        ..DestState::default()
                    });
                }
            }
        }
        if dynamic {
            b.c.dynamic_objects += 1;
            continue;
        }
        if let Some(k) = object_site(&o.bp)
            && !bp.pieces.is_empty()
        {
            sites.push((k, o));
        }
        let no_nav = o.flags.as_ref().is_some_and(|f| f.forbid || f.exclude);
        // DICE's DisablePathfinding = PdtWhenAlive (every door and gate of the stock levels): the object does not
        // exist for pathfinding while it is alive, so its intact pieces are no solid; its later (damaged,
        // destroyed) states' pieces stay, tagged as usual. NavKit's levelobjects drops the same objects
        // (dynamic_tris.npy: "path data treats them as absent"). Round CW14: without this every door closed a
        // house, and M-COMs inside houses joined 40-70 m2 islands.
        let pass_alive = o.flags.as_ref().is_some_and(|f| f.disable == "PdtWhenAlive");
        if pass_alive {
            b.c.pass_when_alive += 1;
        }
        let ladder = ladder_bps.contains(o.bp.as_str());
        for p in &bp.pieces {
            if !BODIES.contains(&p.body) || (pass_alive && p.part.is_none_or(|(_, st)| st == 0)) {
                continue;
            }
            let tris: Vec<Tri> = p
                .tris
                .iter()
                .map(|t| t.map(|v| crate::level::place(&o.m, v)))
                .filter(|t| tri_in_box(&bx, t))
                .collect();
            let (kind, part, state) = match p.part {
                Some((ordinal, state)) => (PieceKind::Destructible, part_first + u32::from(ordinal), state),
                None if ladder => (PieceKind::Ladder, NONE_U32, 0),
                None if no_nav => (PieceKind::NoNav, NONE_U32, 0),
                None => (PieceKind::Static, NONE_U32, 0),
            };
            b.piece(kind, p.body, part, state, &tris);
        }
    }
    b.c.dest_objects = b.s.parts.objects.len();
    b.c.dest_parts = b.s.parts.parts.len();
    b.c.dest_states = b.s.parts.states.len();

    // terrain, cropped to the box
    if let Some(h) = &lv.terrain {
        let n = h.size as usize;
        let (cx, cz) = h.cell();
        let lo_i =
            |v: f64, o: f32, c: f64| (((v - f64::from(o)) / c).floor().max(0.0) as usize).min(n.saturating_sub(2));
        let hi_i = |v: f64, o: f32, c: f64| ((((v - f64::from(o)) / c).ceil() as i64 + 1).max(1) as usize).min(n - 1);
        let (i0, i1) = (lo_i(bx[0], h.min[0], cx), hi_i(bx[2], h.min[0], cx));
        let (j0, j1) = (lo_i(bx[1], h.min[2], cz), hi_i(bx[3], h.min[2], cz));
        if n >= 2 && i1 > i0 && j1 > j0 {
            let (w, hh) = (i1 - i0 + 1, j1 - j0 + 1);
            let first = b.s.samples.len() as u32;
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let r = h.raw.get(j * n + i).copied().unwrap_or(0);
                    if r == HF_HOLE {
                        b.c.hf_clamped += 1;
                    }
                    b.s.samples.push(r.min(HF_HOLE - 1));
                }
            }
            b.s.heightfields.push(Heightfield {
                origin: [
                    (f64::from(h.min[0]) + i0 as f64 * cx) as f32,
                    (f64::from(h.min[2]) + j0 as f64 * cz) as f32,
                    h.min[1],
                ],
                cell: cx as f32,
                scale: ((f64::from(h.max[1]) - f64::from(h.min[1])) / 65535.0) as f32,
                width: w as u32,
                height: hh as u32,
                sample_first: first,
                ..Heightfield::default()
            });
            b.c.hf_samples = w * hh;
            b.c.hf_size = (w as u32, hh as u32);
        }
    }

    // ground cover (round BOT-18a): the terrain's undergrowth as the game draws it, `GCOV`, written only when there
    // is any; the META `ground_cover` line is always written (round CONC-ALL), starting `none: <why>` when the scene
    // has none, so causeway's empty `CONC` says why and missing input is never mistaken for bare ground
    let ground_meta: String;
    if let Some(g) = &lv.ground {
        let mesh = |m: &str| g.meshes.get(&m.to_ascii_lowercase()).copied();
        b.c.ground_sources.clone_from(&g.sources);
        let (types, rasters, rep) = crate::ground::ground_cover(
            &g.visual,
            g.atlas.as_deref(),
            &mesh,
            bx,
            g.ug.as_ref().ok().zip(lv.terrain.as_ref()),
        );
        let line = format!(
            "BFBC2 undergrowth (VisualTerrain types, UgMaskShaders layer weights, MinMask/MaxMask keep share; \
             1 m cells): types={} cells={} tall_cells={} blocks={} unresolved_shaders={} no_atlas={} \
             missing_meshes=[{}] rule_layer_types=[{}] run_shaders={} unrun_shaders=[{}] {}",
            rep.types,
            rep.cells,
            rep.tall_cells,
            rep.blocks,
            rep.unresolved_shaders,
            rep.no_atlas,
            rep.missing_meshes.join(" "),
            rep.rule_layer_types.join(" "),
            rep.run_shaders,
            rep.unrun_shaders.join("; "),
            g.sources
        );
        if rasters.is_empty() {
            b.c.ground_none = rep.empty_reason(&g.visual);
            ground_meta = format!("none: {}; {line}", b.c.ground_none);
        } else {
            let gc = &mut b.s.ground_cover;
            gc.layers = types
                .iter()
                .map(|t| CoverLayer {
                    height: t.height,
                    density: t.coverage,
                    view_distance: t.view_distance,
                    reserved: 0,
                })
                .collect();
            for r in &rasters {
                gc.regions.push(CoverRegion {
                    origin: [r.origin[0] as f32, r.origin[1] as f32],
                    cell: crate::ground::CELL_M as f32,
                    width: r.width as u32,
                    height: r.height as u32,
                    cell_first: gc.cells.len() as u32,
                    reserved: [0; 2],
                });
                gc.cells.extend(r.cells.iter().map(|&(k, w)| {
                    if k == crate::ground::NONE {
                        cover_cell(COVER_NONE, 0)
                    } else {
                        cover_cell(k, w)
                    }
                }));
            }
            b.c.ground_types = types.len();
            b.c.ground_cells = rep.cells;
            b.c.ground_tall_cells = rep.tall_cells;
            ground_meta = line;
        }
    } else {
        b.c.ground_none = lv
            .ground_missing
            .clone()
            .unwrap_or_else(|| "no ground-cover source".into());
        ground_meta = format!("none: {}", b.c.ground_none);
    }

    // water: connected surfaces of the mesh, in the box
    if let Some(wm) = &lv.water {
        let nv = wm.vertices.len();
        let mut parent: Vec<usize> = (0..nv).collect();
        let ok = |t: &[u32; 3]| t.iter().all(|&i| (i as usize) < nv);
        for t in wm.triangles.iter().filter(|t| ok(t)) {
            let a = uf_find(&mut parent, t[0] as usize);
            for &v in &t[1..] {
                let r = uf_find(&mut parent, v as usize);
                if r != a {
                    let (lo, hi) = (a.min(r), a.max(r));
                    parent[hi] = lo;
                }
            }
        }
        // connected components (area, area x height, triangles), then one body per surface height to 0.1 m: the
        // sea plane is stored as many disconnected pieces (CW0: one sea plane, at most one small second surface)
        let mut comps: BTreeMap<usize, (f64, f64, Vec<Tri>)> = BTreeMap::new();
        for t in wm.triangles.iter().filter(|t| ok(t)) {
            let tri: Tri = t.map(|i| wm.vertices[i as usize].map(f64::from));
            if !tri_in_box(&bx, &tri) {
                continue;
            }
            let root = uf_find(&mut parent, t[0] as usize);
            let e = comps.entry(root).or_insert((0.0, 0.0, Vec::new()));
            let (u, v) = (sub(tri[1], tri[0]), sub(tri[2], tri[0]));
            let area = 0.5 * (u[0] * v[2] - u[2] * v[0]).abs();
            e.0 += area;
            e.1 += area * (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0;
            e.2.push(tri);
        }
        let mut bodies: BTreeMap<i64, (f64, usize, Vec<Tri>)> = BTreeMap::new();
        for (root, (area, ah, tris)) in comps {
            let h = if area > 0.0 {
                ah / area
            } else {
                tris.first().map_or(0.0, |t| t[0][1])
            };
            let e = bodies
                .entry((h * 10.0).round() as i64)
                .or_insert((0.0, root, Vec::new()));
            e.0 += area;
            e.1 = e.1.min(root);
            e.2.extend(tris);
        }
        let mut list: Bodies = bodies.into_iter().collect();
        // largest first (ties: the lower root, i.e. mesh order)
        list.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then(a.1.1.cmp(&b.1.1)));
        for (k, (dm, (area, _, tris))) in list.iter().enumerate() {
            let first = b.s.tris.len() as u32;
            for t in tris {
                b.push_tri(t);
            }
            b.c.water_tris += tris.len();
            b.c.water.push((*dm, area.round() as u64));
            b.s.water.push(WaterBody {
                id: k as u32,
                kind: if k == 0 { WaterKind::Sea } else { WaterKind::Pond } as u8,
                tri_first: first,
                tri_count: tris.len() as u32,
                ..WaterBody::default()
            });
        }
        b.c.water_bodies = b.s.water.len();
    }

    // ladders
    for l in &lv.ladders {
        let (cx, cz) = (f64::midpoint(l.lo[0], l.hi[0]), f64::midpoint(l.lo[2], l.hi[2]));
        if !in_box(&bx, cx, cz, 0.0) {
            continue;
        }
        b.s.links.push(SceneLink {
            kind: LinkKind::Ladder as u8,
            flags: LINK_BIDIR,
            id: b.s.links.len() as u32,
            a: zup([cx, l.lo[1], cz]),
            b: zup([cx, l.hi[1], cz]),
            width: (l.hi[0] - l.lo[0]).abs().max((l.hi[2] - l.lo[2]).abs()) as f32,
            part: NONE_U32,
            ..SceneLink::default()
        });
    }
    b.c.ladders = b.s.links.len();

    // vehicle spawners
    let mut with_planes = false;
    let mut vehicle_seeds = Vec::new();
    for sp in &lv.spawners {
        let (x, z) = (sp.m[12], sp.m[14]);
        if !in_box(&bx, x, z, 0.0) {
            continue;
        }
        let kind = vehicle_kind(&sp.vehicle);
        if kind == VehicleKind::Scripted {
            b.c.scripted_vehicles += 1;
            continue;
        }
        with_planes |= kind == VehicleKind::Plane;
        let def = lv.vehicles.get(&sp.vehicle);
        if !def.is_some_and(|d| d.found) {
            b.c.spawners_unresolved += 1;
        }
        let seat_first = b.s.seats.len() as u32;
        if let Some(d) = def {
            let mut seats = d.seats.clone();
            seats.sort_by_key(|s| s.order);
            for s in &seats {
                let exit = d
                    .exits
                    .iter()
                    .min_by(|a, c| {
                        let da = sub(**a, s.entry);
                        let dc = sub(**c, s.entry);
                        (da[0] * da[0] + da[1] * da[1] + da[2] * da[2])
                            .total_cmp(&(dc[0] * dc[0] + dc[1] * dc[1] + dc[2] * dc[2]))
                    })
                    .copied()
                    .unwrap_or(s.entry);
                let air = matches!(kind, VehicleKind::Heli | VehicleKind::Plane);
                b.s.seats.push(Seat {
                    seat: s.order,
                    flags: if air && s.exit_in_air { SEAT_PARACHUTE } else { 0 },
                    entry: zup(s.entry),
                    radius: s.radius as f32,
                    exit: zup(exit),
                    ..Seat::default()
                });
            }
        }
        let seat_count = b.s.seats.len() as u32 - seat_first;
        b.c.seats += seat_count as usize;
        let id = b.s.sites.len() as u32;
        b.s.sites.push(Site {
            kind: SiteKind::VehicleSpawner as u8,
            team: sp.team,
            class: kind_class(kind),
            id,
            pos: zup([x, sp.m[13], z]),
            yaw: yaw(&sp.m),
            seat_first,
            seat_count,
            ..Site::default()
        });
        b.c.spawners += 1;
        vehicle_seeds.push(Seed {
            kind: SeedKind::VehicleSpawn as u8,
            team: sp.team,
            id: vehicle_seeds.len() as u32,
            pos: zup([x, sp.m[13], z]),
            yaw: yaw(&sp.m),
            ..Seed::default()
        });
    }

    // helipads, docks, airstrips, decks: their collision footprint
    for (k, o) in sites {
        let Some(bp) = lv.blueprints.get(&o.bp) else { continue };
        let tris = world_tris(o, bp, BODIES, false);
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in tris.iter().flatten() {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
        if !lo[0].is_finite() {
            continue;
        }
        let first = b.s.site_points.len() as u32;
        for (x, z) in [(lo[0], lo[2]), (hi[0], lo[2]), (hi[0], hi[2]), (lo[0], hi[2])] {
            b.s.site_points.push(zup([x, hi[1], z]));
        }
        let id = b.s.sites.len() as u32;
        b.s.sites.push(Site {
            kind: k as u8,
            id,
            pos: zup([o.m[12], o.m[13], o.m[14]]),
            yaw: yaw(&o.m),
            point_first: first,
            point_count: 4,
            seat_first: b.s.seats.len() as u32,
            ..Site::default()
        });
        let slot = match k {
            SiteKind::Helipad => 0,
            SiteKind::Dock => 1,
            SiteKind::Airstrip => 2,
            _ => 3,
        };
        b.c.object_sites[slot] += 1;
    }

    // seeds
    for (i, p) in lv
        .soldier_spawns
        .iter()
        .filter(|p| in_box(&bx, p.pos[0], p.pos[2], 0.0))
        .enumerate()
    {
        b.s.seeds.push(Seed {
            kind: SeedKind::SoldierSpawn as u8,
            team: p.team,
            id: i as u32,
            pos: zup(p.pos),
            yaw: p.m.as_ref().map_or(0.0, yaw),
            ..Seed::default()
        });
        b.c.seeds[0] += 1;
    }
    b.c.seeds[1] = vehicle_seeds.len();
    b.s.seeds.extend(vehicle_seeds);
    for (i, p) in lv
        .objectives
        .iter()
        .filter(|p| in_box(&bx, p.pos[0], p.pos[2], 0.0))
        .enumerate()
    {
        b.s.seeds.push(Seed {
            kind: SeedKind::Objective as u8,
            id: i as u32,
            pos: zup(p.pos),
            ..Seed::default()
        });
        b.c.seeds[2] += 1;
    }

    // agent classes: the grid origin at the box's corner, whole metres
    let origin = [
        (bx[0].floor() * 1000.0) as i32,
        (bx[1].floor() * 1000.0) as i32,
        (yr[0].floor() * 1000.0) as i32,
    ];
    b.s.classes = agent_classes(origin, with_planes);
    b.c.classes = b.s.classes.len();

    // provenance, then the source hash over the adapter and the scene's own bytes
    b.s.meta = vec![
        ("producer".into(), ADAPTER.into()),
        ("scene".into(), format!("bfbc2/{}", lv.name)),
        ("partition".into(), lv.partition.clone()),
        ("extent".into(), format!("{:?}", opts.extent).to_lowercase()),
        ("box_frostbite".into(), format!("{} {} {} {}", bx[0], bx[1], bx[2], bx[3])),
        ("y_range".into(), format!("{} {}", yr[0], yr[1])),
        ("axes".into(), "frostbite (x, y up, z) -> (x, z, y): z up, right-handed".into()),
        ("bodies".into(), "h c".into()),
        (
            "object_ref".into(),
            "placed Enumeration | 0x40000000 + group member Enums entry | 0x80000000 + placement ordinal when Enumeration is 0"
                .into(),
        ),
        ("object_refs_from_partition".into(), lv.refs_from_partition.to_string()),
        ("part_number".into(), "PartComponentData ordinal in the object's Components, depth first".into()),
        ("state".into(), "health state rank, 0 the healthiest (DSTR-STATE-3)".into()),
        ("seat_exit".into(), "the vehicle's exit point nearest the seat's entry".into()),
        ("class_source".into(), "infantry and heavy_vehicle size: DICE PathfindingSettings (KYG-PAR-2); others estimates".into()),
        ("counts".into(), b.c.line()),
    ];
    b.s.meta.push(("ground_cover".into(), ground_meta));
    for (k, n) in lv.notes.iter().enumerate() {
        b.s.meta.push((format!("note{k}"), n.replace('\n', " ")));
    }
    let mut hasher = Hash128::new();
    hasher
        .update(b"bc2-causeway\0")
        .update_framed(ADAPTER.as_bytes())
        .update_framed(&b.s.to_bytes());
    b.s.source_hash = hasher.finish();
    b.s.meta.push(("source_hash".into(), hex(&b.s.source_hash)));
    (b.s, b.c)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::many_single_char_names
)]
mod tests {
    use super::*;
    use crate::level::{
        BpPiece, Flags, IDENTITY, Ladder, PartDef, Point, SeatDef, Settings, VehicleDef, VehicleSpawner,
    };
    use causeway_format::SceneView;

    fn quad(x0: f64, z0: f64, s: f64, y: f64) -> Vec<Tri> {
        // two triangles of a horizontal square, DICE's winding (outward: the normal up in Frostbite's frame)
        let a = [x0, y, z0];
        let b2 = [x0 + s, y, z0];
        let c = [x0 + s, y, z0 + s];
        let d = [x0, y, z0 + s];
        vec![[a, c, b2], [a, d, c]]
    }

    fn at(x: f64, y: f64, z: f64) -> [f64; 16] {
        let mut m = IDENTITY;
        m[12] = x;
        m[13] = y;
        m[14] = z;
        m
    }

    fn synthetic() -> Level {
        let mut lv = Level {
            name: "synthetic".into(),
            partition: "SYNTHETIC".into(),
            ..Level::default()
        };
        lv.settings = Some(Settings {
            bx: [-100.0, -100.0, 100.0, 100.0],
            y: [-10.0, 50.0],
        });
        // a wall with one destructible part (2 states) and a ruin, a floor, a ladder, a forbidden roof, a helipad
        lv.blueprints.insert(
            "objects/wall".into(),
            Blueprint {
                pieces: vec![
                    BpPiece {
                        body: b'h',
                        convex: false,
                        part: None,
                        tris: quad(0.0, 0.0, 4.0, 0.0),
                    },
                    BpPiece {
                        body: b'h',
                        convex: false,
                        part: Some((1, 0)),
                        tris: quad(0.0, 0.0, 1.0, 2.0),
                    },
                    BpPiece {
                        body: b'h',
                        convex: false,
                        part: Some((0, 1)),
                        tris: quad(0.0, 0.0, 1.0, 0.5),
                    },
                    BpPiece {
                        body: b'e',
                        convex: false,
                        part: None,
                        tris: quad(0.0, 0.0, 1.0, 3.0),
                    },
                ],
                parts: vec![
                    PartDef {
                        name: "ruin".into(),
                        states: vec![(100_000.0, "ruin".into()), (0.0, "ruin_downed".into())],
                    },
                    PartDef {
                        name: "part_01".into(),
                        states: vec![(100.0, "part_01".into()), (0.0, String::new())],
                    },
                ],
                ruin: Some(0),
                collapse_pct: 75,
                ..Blueprint::default()
            },
        );
        lv.blueprints.insert(
            "objects/roof".into(),
            Blueprint {
                pieces: vec![BpPiece {
                    body: b'c',
                    convex: true,
                    part: None,
                    tris: quad(0.0, 0.0, 2.0, 5.0),
                }],
                ..Blueprint::default()
            },
        );
        lv.blueprints.insert(
            "objects/objects/helipad/helipad".into(),
            Blueprint {
                pieces: vec![BpPiece {
                    body: b'h',
                    convex: false,
                    part: None,
                    tris: quad(-5.0, -5.0, 10.0, 0.2),
                }],
                ..Blueprint::default()
            },
        );
        lv.blueprints.insert(
            "objects/ladder".into(),
            Blueprint {
                pieces: vec![BpPiece {
                    body: b'h',
                    convex: true,
                    part: None,
                    tris: quad(0.0, 0.0, 0.5, 1.0),
                }],
                ..Blueprint::default()
            },
        );
        lv.blueprints.insert(
            "objects/barrel".into(),
            Blueprint {
                pieces: vec![BpPiece {
                    body: b'h',
                    convex: true,
                    part: None,
                    tris: quad(0.0, 0.0, 0.5, 1.0),
                }],
                ..Blueprint::default()
            },
        );
        let placed = |bp: &str, m, r, flags| Placed {
            bp: bp.into(),
            m,
            object_ref: r,
            flags,
        };
        lv.objects = vec![
            placed("objects/wall", at(10.0, 0.0, 10.0), 7, None),
            placed(
                "objects/roof",
                at(20.0, 0.0, 20.0),
                8,
                Some(Flags {
                    forbid: true,
                    ..Flags::default()
                }),
            ),
            placed("objects/objects/helipad/helipad", at(-30.0, 0.0, -30.0), 9, None),
            placed("objects/ladder", at(5.0, 0.0, 5.0), 10, None),
            placed(
                "objects/barrel",
                at(1.0, 0.0, 1.0),
                11,
                Some(Flags {
                    dynamic: true,
                    ..Flags::default()
                }),
            ),
            placed("objects/wall", at(5000.0, 0.0, 0.0), 12, None),
        ];
        lv.placed_count = lv.objects.len();
        lv.ladders = vec![Ladder {
            bp: "objects/ladder".into(),
            lo: [5.0, 0.0, 5.0],
            hi: [5.5, 4.0, 5.1],
        }];
        lv.spawners = vec![VehicleSpawner {
            name: "quad".into(),
            m: at(30.0, 1.0, -20.0),
            team: 1,
            vehicle: "objects/vehicles/land/quadbike/quadbike".into(),
            vehicles_listed: 1,
        }];
        lv.vehicles.insert(
            "objects/vehicles/land/quadbike/quadbike".into(),
            VehicleDef {
                seats: vec![
                    SeatDef {
                        order: 1,
                        entry: [0.0, 1.0, -0.8],
                        radius: 4.0,
                        exit_in_air: true,
                    },
                    SeatDef {
                        order: 0,
                        entry: [0.0, 0.9, 0.0],
                        radius: 4.0,
                        exit_in_air: true,
                    },
                ],
                exits: vec![[-1.6, 0.4, 0.0], [0.0, 0.4, -2.0]],
                found: true,
            },
        );
        lv.soldier_spawns = vec![Point {
            team: 1,
            pos: [0.0, 1.0, 0.0],
            m: None,
        }];
        lv.objectives = vec![Point {
            team: 0,
            pos: [50.0, 0.0, 50.0],
            m: None,
        }];
        lv.extent_points = vec![[0.0, 0.0, 0.0]];
        let mut raw = vec![1000u16; 8 * 8];
        raw[9] = u16::MAX;
        lv.terrain = Some(bc2_formats::terrain::Heightfield {
            min: [-100.0, 0.0, -100.0],
            max: [100.0, 65.535, 100.0],
            size: 8,
            header: bc2_formats::terrain::HeaderWords::default(),
            raw,
            tail: bc2_formats::terrain::Tail::Unknown(Vec::new()),
        });
        lv.water = Some(bc2_formats::water::WaterMesh {
            vertices: vec![
                [-90.0, 1.0, -90.0],
                [90.0, 1.0, -90.0],
                [90.0, 1.0, 90.0],
                [0.0, 2.0, 0.0],
                [1.0, 2.0, 0.0],
                [1.0, 2.0, 1.0],
                [-90.0, 1.0, 80.0],
                [-80.0, 1.0, 80.0],
                [-80.0, 1.0, 90.0],
            ],
            // the sea in two disconnected pieces at one height, a pond above it
            triangles: vec![[0, 1, 2], [3, 4, 5], [6, 7, 8]],
        });
        lv
    }

    #[test]
    fn synthetic_level_round_trips_through_the_format() {
        let lv = synthetic();
        let (s, c) = build_scene(
            &lv,
            &Options {
                extent: Extent::Full,
                margin: 250.0,
            },
        );
        let bytes = s.to_bytes();
        let v = SceneView::open(&bytes).unwrap();
        assert_eq!(v.to_owned_scene(), s);
        // deterministic
        assert_eq!(
            build_scene(
                &lv,
                &Options {
                    extent: Extent::Full,
                    margin: 250.0
                }
            )
            .0
            .to_bytes(),
            bytes
        );

        // solids: the far wall is out; the barrel is dynamic; the 'e' body is not the AI's
        assert_eq!(c.objects_in_extent, 5);
        assert_eq!(c.dynamic_objects, 1);
        let kinds: Vec<(u8, u8, u32, u8)> = s.pieces.iter().map(|p| (p.kind, p.body, p.part, p.state)).collect();
        assert_eq!(
            kinds,
            vec![
                (PieceKind::Static as u8, b'h', NONE_U32, 0),
                (PieceKind::Destructible as u8, b'h', 1, 0),
                (PieceKind::Destructible as u8, b'h', 0, 1),
                (PieceKind::NoNav as u8, b'c', NONE_U32, 0),
                (PieceKind::Static as u8, b'h', NONE_U32, 0),
                (PieceKind::Ladder as u8, b'h', NONE_U32, 0),
            ]
        );
        // destruction graph: the near wall only; part numbers are ordinals, states healthiest first
        assert_eq!(s.parts.objects.len(), 1);
        let o = s.parts.objects[0];
        assert_eq!((o.object_ref, o.part_count, o.ruin_part, o.collapse_pct), (7, 2, 0, 75));
        assert_eq!(s.parts.parts.iter().map(|p| p.part_number).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(
            s.parts
                .states
                .iter()
                .map(|x| (x.state, x.health_permille))
                .collect::<Vec<_>>(),
            [(0, 1000), (1, 0), (0, 1000), (1, 0)]
        );

        // Z up: the wall's floor quad at Frostbite y 0 -> z 0, x / z -> x / y; DICE's winding faces up after the swap
        let t = s.tris[s.pieces[0].tri_first as usize];
        let p = t.map(|i| s.verts[i as usize]);
        assert_eq!(p[0], [10.0, 10.0, 0.0]);
        let e1 = [p[1][0] - p[0][0], p[1][1] - p[0][1]];
        let e2 = [p[2][0] - p[0][0], p[2][1] - p[0][1]];
        assert!(e1[0] * e2[1] - e1[1] * e2[0] > 0.0, "upward face after the axis swap");

        // terrain: the whole 8 x 8 grid, its 65535 sample taken down one step
        assert_eq!(c.hf_size, (8, 8));
        assert_eq!(c.hf_clamped, 1);
        let h = s.heightfields[0];
        assert_eq!((h.origin, h.cell), ([-100.0, -100.0, 0.0], 25.0));
        assert!((h.scale - 0.001).abs() < 1e-9);
        assert_eq!(s.samples[9], HF_HOLE - 1);

        // water: two surfaces (the sea's pieces joined by height), the larger the sea
        assert_eq!(s.water.len(), 2);
        assert_eq!((s.water[0].kind, s.water[0].tri_count), (WaterKind::Sea as u8, 2));
        assert_eq!(c.water, vec![(10, 16_250), (20, 1)]);
        assert_eq!(s.water[1].kind, WaterKind::Pond as u8);
        assert!(
            s.pieces
                .iter()
                .all(|p| p.tri_first + p.tri_count <= s.water[0].tri_first)
        );

        // ladder bottom -> top
        assert_eq!(s.links.len(), 1);
        assert_eq!((s.links[0].a, s.links[0].b), ([5.25, 5.05, 0.0], [5.25, 5.05, 4.0]));

        // the spawner: seats in seat order, nearest exits, no parachute on a quad; the helipad's footprint
        assert_eq!(s.sites.len(), 2);
        let sp = s.sites[0];
        assert_eq!(
            (sp.kind, sp.team, sp.class, sp.seat_count),
            (SiteKind::VehicleSpawner as u8, 1, class::LIGHT, 2)
        );
        assert_eq!(sp.pos, [30.0, -20.0, 1.0]);
        let seats = &s.seats[sp.seat_first as usize..][..2];
        assert_eq!(
            (seats[0].seat, seats[0].entry, seats[0].exit, seats[0].flags),
            (0, [0.0, 0.0, 0.9], [-1.6, 0.0, 0.4], 0)
        );
        assert_eq!((seats[1].seat, seats[1].exit), (1, [0.0, -2.0, 0.4]));
        let hp = s.sites[1];
        assert_eq!((hp.kind, hp.point_count), (SiteKind::Helipad as u8, 4));
        assert_eq!(s.site_points[hp.point_first as usize], [-35.0, -35.0, 0.2]);

        // seeds: soldier spawn, vehicle spawn, objective
        assert_eq!(s.seeds.iter().map(|x| x.kind).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(s.seeds[0].pos, [0.0, 0.0, 1.0]);

        // classes: five, no aeroplanes here; the origin at the box corner
        assert_eq!(s.classes.len(), 5);
        assert_eq!(s.classes[0].name_str(), "infantry");
        assert_eq!(s.classes[0].origin_mm, [-100_000, -100_000, -10_000]);
        assert!(s.meta.iter().any(|(k, v)| k == "scene" && v == "bfbc2/synthetic"));
    }

    #[test]
    fn core_extent_clips_to_the_points() {
        let lv = synthetic();
        let (s, c) = build_scene(
            &lv,
            &Options {
                extent: Extent::Core,
                margin: 20.0,
            },
        );
        let (bx, _) = bounds(
            &lv,
            &Options {
                extent: Extent::Core,
                margin: 20.0,
            },
        );
        assert_eq!(bx, [-20.0, -20.0, 20.0, 20.0]);
        // the objective, spawner and helipad lie outside
        assert_eq!(c.seeds, [1, 0, 0]);
        assert_eq!(c.spawners, 0);
        // the terrain crop covers the box
        let h = s.heightfields[0];
        assert!(h.origin[0] <= -20.0 && h.origin[0] + h.cell * (h.width - 1) as f32 >= 20.0);
        SceneView::open(&s.to_bytes()).unwrap();
    }

    #[test]
    fn vehicle_kinds() {
        assert_eq!(vehicle_kind("objects/vehicles/land/m1a2/m1a2"), VehicleKind::Heavy);
        assert_eq!(
            vehicle_kind("objects/vehicles/land/truck/truck_tank"),
            VehicleKind::Light
        );
        assert_eq!(
            vehicle_kind("objects/vehicles/land/quadbike/quadbike"),
            VehicleKind::Light
        );
        assert_eq!(
            vehicle_kind("objects/vehicles/air/uav/uav_station"),
            VehicleKind::Emplacement
        );
        assert_eq!(vehicle_kind("objects/vehicles/air/uav/uav_sp"), VehicleKind::Heli);
        assert_eq!(vehicle_kind("objects/vehicles/air/mi24/mi24_adv"), VehicleKind::Heli);
        assert_eq!(vehicle_kind("objects/vehicles/sea/pbl/pbl"), VehicleKind::Boat);
        assert_eq!(vehicle_kind("objects/vehicles/static/f18/f18"), VehicleKind::Scripted);
        assert_eq!(
            vehicle_kind("objects/vehicles/beach/us_corsair/corsair"),
            VehicleKind::Plane
        );
        assert_eq!(
            vehicle_kind("objects/vehicles/beach/type97-chiha/type97-chiha"),
            VehicleKind::Heavy
        );
        assert_eq!(
            vehicle_kind("objects/vehicles/beach/stationary_aa_bofors/aa_bofors"),
            VehicleKind::Emplacement
        );
        assert_eq!(
            object_site("objects/objects/jettysmall_2/jettysmall_2"),
            Some(SiteKind::Dock)
        );
        assert_eq!(
            object_site("objects/objects/harbour_04/harbour_04"),
            Some(SiteKind::Dock)
        );
        assert_eq!(object_site("objects/objects/harbour_fence_1/harbour_fence_1"), None);
        assert_eq!(
            object_site("terrains/sp_008/props/airstrip/sp08_airstrip"),
            Some(SiteKind::Airstrip)
        );
        assert_eq!(object_site("objects/buildings/house"), None);
    }

    #[test]
    fn yaw_of_a_turned_matrix() {
        // right axis along Frostbite +z (causeway +y): a quarter turn
        let m = [
            0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        assert!((yaw(&m) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(yaw(&IDENTITY), 0.0);
    }

    #[test]
    fn infantry_jumps_and_no_class_goes_prone() {
        let classes = agent_classes([0, 0, 0], true);
        let inf = classes.iter().find(|c| c.id == class::INFANTRY).unwrap();
        assert_eq!(inf.jump_mm, 950);
        assert_eq!(INFANTRY_JUMP_MM, 950);
        for c in &classes {
            assert_eq!(c.flags & causeway_format::common::CLASS_PRONE, 0, "{}", c.name_str());
            if c.domain != Domain::Foot as u8 {
                assert_eq!(c.jump_mm, 0, "{}", c.name_str());
            }
        }
    }
}
