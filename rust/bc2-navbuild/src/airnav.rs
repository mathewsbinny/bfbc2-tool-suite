//! Round `WW2-AIR1`: Rust air-world builder & side-file v3 (`bfbc2-traversal` v3 `worlds.air`)
//! ported from `WW2-BOT0`'s `airnav1943` specification:
//! - 16 m altitude floor grid (`max(terrain, object_top) + 25 m` clearance)
//! - 60 m cruise surface above floor, smoothed to `<= 7°` climb slope
//! - 64 m spaced air route nodes with 8-connected directed edges
//! - Checked carrier/runway take-off lanes (`75..150 m`, `start <= 16 m` ahead, climb-out `JUMP 300 m`)
//! - Parachute drop points and repair-pad approach (`DROP 400 m`) landing targets.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::seanav::{TRAVERSAL_V3_FORMAT, TRAVERSAL_V3_VERSION};
use crate::vehicle::VehicleSpawn;
use crate::walk::{Normals, Samples};

/// Air-world builder settings (`WW2-BOT0` / `airnav1943` defaults).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AirSettings {
    /// Altitude floor grid cell spacing (m).
    pub floor_pitch_m: f64,
    /// Minimum vertical clearance above terrain and object tops (m).
    pub clearance_m: f64,
    /// Nominal cruise altitude above the clearance floor (m).
    pub cruise_offset_m: f64,
    /// Maximum climb angle between adjacent cruise cells (degrees).
    pub max_climb_deg: f64,
    /// Cruise route-node grid spacing (m).
    pub node_spacing_m: f64,
    /// Minimum clear runway / deck length for a take-off lane (m).
    pub takeoff_min_m: f64,
    /// Maximum / full checked take-off lane length (m).
    pub takeoff_max_m: f64,
    /// Forward climb-out jump distance from runway end to cruise graph (m).
    pub climb_jump_m: f64,
    /// Approach drop distance from cruise graph to repair pad / runway (m).
    pub approach_drop_m: f64,
}

impl Default for AirSettings {
    fn default() -> Self {
        Self {
            floor_pitch_m: 16.0,
            clearance_m: 25.0,
            cruise_offset_m: 60.0,
            max_climb_deg: 7.0,
            node_spacing_m: 64.0,
            takeoff_min_m: 75.0,
            takeoff_max_m: 150.0,
            climb_jump_m: 300.0,
            approach_drop_m: 400.0,
        }
    }
}

/// Regular 2D altitude grid covering `[x0, x0 + (nx-1)*pitch] x [z0, z0 + (nz-1)*pitch]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AltitudeGrid {
    /// Grid origin X (m).
    pub x0: f64,
    /// Grid origin Z (m).
    pub z0: f64,
    /// Cell spacing (m).
    pub pitch: f64,
    /// Columns along X.
    pub nx: usize,
    /// Rows along Z.
    pub nz: usize,
    /// Row-major (`iz * nx + ix`) heights (m).
    pub y: Vec<f64>,
}

impl AltitudeGrid {
    /// Samples height at world `(x, z)` via nearest cell (clamped to grid bounds).
    #[must_use]
    pub fn sample(&self, x: f64, z: f64) -> f64 {
        if self.nx == 0 || self.nz == 0 || self.y.is_empty() {
            return 0.0;
        }
        let ix = ((x - self.x0) / self.pitch).round() as isize;
        let iz = ((z - self.z0) / self.pitch).round() as isize;
        let ix = ix.clamp(0, (self.nx - 1) as isize) as usize;
        let iz = iz.clamp(0, (self.nz - 1) as isize) as usize;
        self.y.get(iz * self.nx + ix).copied().unwrap_or(0.0)
    }

    /// Maximum obstacle floor height sampled along the horizontal segment from `p0` to `p1`.
    #[must_use]
    pub fn max_along_segment(&self, p0: [f64; 3], p1: [f64; 3], steps: usize) -> f64 {
        let n = steps.max(1);
        let mut best = f64::NEG_INFINITY;
        for i in 0..=n {
            let t = i as f64 / n as f64;
            let x = p0[0] + (p1[0] - p0[0]) * t;
            let z = p0[2] + (p1[2] - p0[2]) * t;
            best = best.max(self.sample(x, z));
        }
        best
    }

    /// Returns `true` iff the straight 3D flight path from `p0` to `p1` stays at least `clearance_m`
    /// above the obstacle floor at every sample step (used for dynamic heli strafing, prop dives,
    /// jet pull-ups, and bomber passes).
    #[must_use]
    pub fn arc_clear(&self, p0: [f64; 3], p1: [f64; 3], clearance_m: f64, steps: usize) -> bool {
        let count = steps.max(2);
        for idx in 0..=count {
            let frac = idx as f64 / count as f64;
            let px = p0[0] + (p1[0] - p0[0]) * frac;
            let py = p0[1] + (p1[1] - p0[1]) * frac;
            let pz = p0[2] + (p1[2] - p0[2]) * frac;
            if py < self.sample(px, pz) + clearance_m {
                return false;
            }
        }
        true
    }
}

/// Free-3D flight profile for each Battlefield aircraft class (`heli`, `prop`, `jet`, `bomber`).
/// Aircraft steer freely in 3D above the baked [`AltitudeGrid`] floor rather than following rigid altitude rails.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AircraftProfile {
    /// Class identifier (`"heli"`, `"prop"`, `"jet"`, `"bomber"`).
    pub class: String,
    /// Minimum safe vertical clearance above `AltitudeGrid` obstacle tops (m).
    pub min_clearance_m: f64,
    /// Nominal horizontal turn radius at Battlefield-scaled speed (m; `0.0` for VTOL helicopters).
    pub turn_radius_m: f64,
    /// Nominal combat speed (m/s).
    pub combat_speed_mps: f64,
    /// Minimum AGL during a strafing / dive-attack run (m).
    pub strafe_min_agl_m: f64,
    /// Typical pull-up / engagement top AGL (m).
    pub strafe_max_agl_m: f64,
    /// Whether the aircraft can hover / VTOL at helipads and LZs.
    pub can_hover: bool,
    /// Whether the aircraft performs dynamic diving/strafing runs against ground targets.
    pub can_strafe: bool,
    /// Minimum runway length for ground take-off (`0.0` = VTOL or air-spawn only).
    pub min_runway_m: f64,
    /// Recommended outer air-box expansion beyond the ground combat zone (m).
    pub air_box_pad_m: f64,
}

impl AircraftProfile {
    /// Returns all four standard Battlefield aircraft profiles (`heli`, `prop`, `jet`, `bomber`).
    #[must_use]
    pub fn all() -> Vec<Self> {
        vec![
            Self {
                class: "heli".to_owned(),
                min_clearance_m: 10.0,
                turn_radius_m: 0.0,
                combat_speed_mps: 35.0,
                strafe_min_agl_m: 15.0,
                strafe_max_agl_m: 85.0,
                can_hover: true,
                can_strafe: true,
                min_runway_m: 0.0,
                air_box_pad_m: 150.0,
            },
            Self {
                class: "prop".to_owned(),
                min_clearance_m: 20.0,
                turn_radius_m: 95.0,
                combat_speed_mps: 60.0,
                strafe_min_agl_m: 25.0,
                strafe_max_agl_m: 160.0,
                can_hover: false,
                can_strafe: true,
                min_runway_m: 75.0,
                air_box_pad_m: 350.0,
            },
            Self {
                class: "jet".to_owned(),
                min_clearance_m: 35.0,
                turn_radius_m: 170.0,
                combat_speed_mps: 85.0,
                strafe_min_agl_m: 45.0,
                strafe_max_agl_m: 260.0,
                can_hover: false,
                can_strafe: true,
                min_runway_m: 180.0,
                air_box_pad_m: 500.0,
            },
            Self {
                class: "bomber".to_owned(),
                min_clearance_m: 60.0,
                turn_radius_m: 320.0,
                combat_speed_mps: 65.0,
                strafe_min_agl_m: 150.0,
                strafe_max_agl_m: 320.0,
                can_hover: false,
                can_strafe: false,
                min_runway_m: 0.0,
                air_box_pad_m: 600.0,
            },
        ]
    }
}

/// Dual ground / expanded air combat bounds for a level (`[min_x, min_z, max_x, max_z]`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AirspaceBounds {
    /// Ground playable bounding box `[min_x, min_z, max_x, max_z]` (m).
    pub ground_box: [f64; 4],
    /// Expanded aircraft combat / turn-around box `[min_x, min_z, max_x, max_z]` (m).
    pub air_box: [f64; 4],
    /// Recommended flight ceiling Y (m).
    pub ceiling_y: f64,
}

/// A helicopter landing zone / helipad (VTOL take-off, repair, or troop insertion clearing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AirLandingZone {
    /// `"helipad"` (from placed air spawn) or `"clearing"` (auto-detected flat ground LZ).
    pub kind: String,
    /// World position `[x, ground_y, z]`.
    pub pos: [f64; 3],
    /// Verified flat clear radius (m).
    pub clear_radius_m: f64,
}

/// An outer air-box entry / loop portal for bombers and air-spawning jets/props.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AirPortal {
    /// Label (`"north"`, `"south"`, `"east"`, `"west"`).
    pub label: String,
    /// World spawn/entry position `[x, y, z]`.
    pub pos: [f64; 3],
    /// Inward unit heading `(hx, hz)`.
    pub heading: [f64; 2],
    /// Recommended entry speed (m/s).
    pub entry_speed_mps: f64,
}

/// Free-3D air navigation envelope (`bfbc2-traversal` v3 `worlds.air` envelope):
/// replaces rigid cruise rails with a baked obstacle floor, dual combat bounds, 4 aircraft profiles,
/// helipads/LZs, checked runways, and outer-perimeter bomber/jet portals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AirEnvelopeV3 {
    /// Format tag (`"bfbc2-traversal"`).
    pub format: String,
    /// Format version (`3`).
    pub version: u32,
    /// Domain (`"air"`).
    pub domain: String,
    /// Level name.
    pub level: String,
    /// Dual ground & expanded air combat bounds.
    pub bounds: AirspaceBounds,
    /// 4 Battlefield aircraft flight profiles (`heli`, `prop`, `jet`, `bomber`).
    pub profiles: Vec<AircraftProfile>,
    /// Baked 3D obstacle floor (`max` solid hit per cell: terrain + buildings + towers + canopies).
    pub floor: AltitudeGrid,
    /// Helipads and clear flat LZs for helicopters.
    pub landing_zones: Vec<AirLandingZone>,
    /// Checked take-off runways / carrier decks.
    pub runways: Vec<TakeoffLane>,
    /// Outer air-box entry / loop portals for bombers and air-spawning jets.
    pub air_portals: Vec<AirPortal>,
}

/// Builds the raw 3D obstacle floor (`max` solid surface height per `pitch_m` cell, with `0 m` extra offset
/// so each [`AircraftProfile`] applies its own `min_clearance_m` dynamically) directly from `Samples`.
#[must_use]
#[expect(clippy::many_single_char_names, reason = "grid coordinates")]
pub fn build_obstacle_floor_from_samples(s: &Samples, pitch_m: f64) -> AltitudeGrid {
    let p = pitch_m.max(1.0);
    let max_x = s.min_x + (s.nx.saturating_sub(1)) as f64 * s.pitch;
    let max_z = s.min_z + (s.nz.saturating_sub(1)) as f64 * s.pitch;
    let nx = (((max_x - s.min_x) / p).ceil() as usize).saturating_add(1).max(1);
    let nz = (((max_z - s.min_z) / p).ceil() as usize).saturating_add(1).max(1);
    let mut y = vec![f64::NEG_INFINITY; nx * nz];
    let mut sum_y = 0.0f64;
    let mut cnt_y = 0usize;

    for col in 0..s.nx.saturating_mul(s.nz) {
        let (Some(&a), Some(&b)) = (s.start.get(col), s.start.get(col + 1)) else {
            continue;
        };
        if a >= b {
            continue;
        }
        let wx = s.min_x + (col % s.nx) as f64 * s.pitch;
        let wz = s.min_z + (col / s.nx) as f64 * s.pitch;
        let ix = (((wx - s.min_x) / p).floor() as isize).clamp(0, (nx - 1) as isize) as usize;
        let iz = (((wz - s.min_z) / p).floor() as isize).clamp(0, (nz - 1) as isize) as usize;
        let mut top = f64::NEG_INFINITY;
        for k in a..b {
            let sy = s.y.get(k).copied().unwrap_or(f64::NAN);
            if sy.is_finite() {
                top = top.max(sy);
            }
        }
        if top.is_finite() {
            sum_y += top;
            cnt_y += 1;
            if let Some(slot) = y.get_mut(iz * nx + ix) {
                *slot = slot.max(top);
            }
        }
    }
    let fallback = if cnt_y > 0 { sum_y / cnt_y as f64 } else { 0.0 };
    for v in &mut y {
        if !v.is_finite() {
            *v = fallback;
        }
    }
    AltitudeGrid {
        x0: s.min_x,
        z0: s.min_z,
        pitch: p,
        nx,
        nz,
        y,
    }
}

/// Auto-detects helicopter landing zones: placed `"air"` spawns (helipads) plus clear flat ground clearings
/// (`clear_radius_m`, `max_slope_deg`, no overhead roof/canopy) spaced at least `spacing_m` apart.
#[must_use]
pub fn detect_helipads_and_lzs(
    s: &Samples,
    spawns: &[VehicleSpawn],
    clear_radius_m: f64,
    max_slope_deg: f64,
    spacing_m: f64,
) -> Vec<AirLandingZone> {
    let mut out: Vec<AirLandingZone> = Vec::new();
    for sp in spawns.iter().filter(|sp| sp.kind == "air") {
        out.push(AirLandingZone {
            kind: "helipad".to_owned(),
            pos: sp.pos,
            clear_radius_m,
        });
    }

    let slope_cos = max_slope_deg.to_radians().cos();
    let rad_cells = (clear_radius_m / s.pitch).ceil() as isize;
    let step_cells = ((spacing_m * 0.5) / s.pitch).round().max(4.0) as usize;
    let min_sp2 = spacing_m * spacing_m;

    let mut iz = rad_cells.max(0) as usize;
    while iz + (rad_cells.max(0) as usize) < s.nz {
        let mut ix = rad_cells.max(0) as usize;
        while ix + (rad_cells.max(0) as usize) < s.nx {
            let col = iz * s.nx + ix;
            let (Some(&a), Some(&b)) = (s.start.get(col), s.start.get(col + 1)) else {
                ix += step_cells;
                continue;
            };
            // Must be single-surface open sky (no overhead roof/canopy) with gentle slope.
            if b != a + 1 {
                ix += step_cells;
                continue;
            }
            let cy = s.y.get(a).copied().unwrap_or(f64::NAN);
            let ny = match &s.normal {
                Normals::F32(v) => f64::from(v.get(a).map_or(0.0, |n| n[1])),
                Normals::F64(v) => v.get(a).map_or(0.0, |n| n[1]),
            };
            if !cy.is_finite() || ny < slope_cos {
                ix += step_cells;
                continue;
            }
            let wx = s.min_x + ix as f64 * s.pitch;
            let wz = s.min_z + iz as f64 * s.pitch;
            if out
                .iter()
                .any(|z| (z.pos[0] - wx).powi(2) + (z.pos[2] - wz).powi(2) < min_sp2)
            {
                ix += step_cells;
                continue;
            }
            // Verify clear flat disk within `clear_radius_m` (no tall obstacles or cliffs).
            let mut flat = true;
            'disk: for dj in (-rad_cells..=rad_cells).step_by(2) {
                for di in (-rad_cells..=rad_cells).step_by(2) {
                    if (di as f64 * s.pitch).hypot(dj as f64 * s.pitch) > clear_radius_m {
                        continue;
                    }
                    let nc = (iz as isize + dj) as usize * s.nx + (ix as isize + di) as usize;
                    let (Some(&na), Some(&nb)) = (s.start.get(nc), s.start.get(nc + 1)) else {
                        flat = false;
                        break 'disk;
                    };
                    if nb != na + 1 {
                        flat = false;
                        break 'disk;
                    }
                    let y2 = s.y.get(na).copied().unwrap_or(f64::NAN);
                    if !y2.is_finite() || (y2 - cy).abs() > 1.8 {
                        flat = false;
                        break 'disk;
                    }
                }
            }
            if flat {
                out.push(AirLandingZone {
                    kind: "clearing".to_owned(),
                    pos: [wx, cy, wz],
                    clear_radius_m,
                });
            }
            ix += step_cells;
        }
        iz += step_cells;
    }
    out
}

/// Builds a complete free-3D [`AirEnvelopeV3`] from `Samples`, vehicle spawns, and optional air-box padding.
#[must_use]
pub fn build_air_envelope(
    level: impl Into<String>,
    s: &Samples,
    spawns: &[VehicleSpawn],
    floor_pitch_m: f64,
    air_box_pad_m: f64,
) -> AirEnvelopeV3 {
    let floor = build_obstacle_floor_from_samples(s, floor_pitch_m);
    let max_x = s.min_x + (s.nx.saturating_sub(1)) as f64 * s.pitch;
    let max_z = s.min_z + (s.nz.saturating_sub(1)) as f64 * s.pitch;
    let ground_box = [s.min_x, s.min_z, max_x, max_z];
    let air_box = [
        s.min_x - air_box_pad_m,
        s.min_z - air_box_pad_m,
        max_x + air_box_pad_m,
        max_z + air_box_pad_m,
    ];
    let max_floor_y = floor.y.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let ceiling_y = if max_floor_y.is_finite() {
        max_floor_y + 320.0
    } else {
        400.0
    };
    let bounds = AirspaceBounds {
        ground_box,
        air_box,
        ceiling_y,
    };

    let cx = f64::midpoint(ground_box[0], ground_box[2]);
    let cz = f64::midpoint(ground_box[1], ground_box[3]);
    let portal_y = if max_floor_y.is_finite() {
        max_floor_y + 160.0
    } else {
        200.0
    };
    let air_portals = vec![
        AirPortal {
            label: "north".to_owned(),
            pos: [cx, portal_y, air_box[3] - 40.0],
            heading: [0.0, -1.0],
            entry_speed_mps: 65.0,
        },
        AirPortal {
            label: "south".to_owned(),
            pos: [cx, portal_y, air_box[1] + 40.0],
            heading: [0.0, 1.0],
            entry_speed_mps: 65.0,
        },
        AirPortal {
            label: "east".to_owned(),
            pos: [air_box[2] - 40.0, portal_y, cz],
            heading: [-1.0, 0.0],
            entry_speed_mps: 65.0,
        },
        AirPortal {
            label: "west".to_owned(),
            pos: [air_box[0] + 40.0, portal_y, cz],
            heading: [1.0, 0.0],
            entry_speed_mps: 65.0,
        },
    ];

    let landing_zones = detect_helipads_and_lzs(s, spawns, 10.0, 12.0, 60.0);

    AirEnvelopeV3 {
        format: TRAVERSAL_V3_FORMAT.to_owned(),
        version: TRAVERSAL_V3_VERSION,
        domain: "air".to_owned(),
        level: level.into(),
        bounds,
        profiles: AircraftProfile::all(),
        floor,
        landing_zones,
        runways: Vec::new(),
        air_portals,
    }
}

/// Formats a Frostbite 1.5 `GameSharedResources.CombatAreaTriggerEntityData` XML fragment (plus its 4 linked
/// `GameSharedResources.AreaTriggerInclude` corner vertices) defining an expanded aircraft combat area with
/// `AllowedVehicles`, `SpawnHeight`, and `InitalSpeed` (DICE's exact field spelling) so aircraft get full
/// turn-around airspace while infantry and ground vehicles remain bounded by the ground combat area.
#[must_use]
pub fn air_combat_area_xml(
    name: &str,
    air_box: [f64; 4],
    spawn_height: f64,
    initial_speed: f64,
    allowed_vehicles: &[&str],
    base_guid_prefix: &str,
) -> String {
    let corners = [
        (air_box[0], air_box[1]),
        (air_box[2], air_box[1]),
        (air_box[2], air_box[3]),
        (air_box[0], air_box[3]),
    ];
    let trig_guid = format!("{base_guid_prefix}-0000-0000-0000-000000000001");
    let mut xml = String::new();
    for (idx, &(x, z)) in corners.iter().enumerate() {
        let g = format!("{base_guid_prefix}-0000-0000-0000-00000000001{}", idx + 1);
        let next_g = format!("{base_guid_prefix}-0000-0000-0000-00000000001{}", (idx + 1) % 4 + 1);
        let _ = write!(
            xml,
            "\t<instance guid=\"{g}\" type=\"GameSharedResources.AreaGeometryEntityData\">\n\
             \t\t<complex name=\"Transform\">1/0/0/0/0/1/0/0/0/0/1/0/{x:.2}/0/{z:.2}</complex>\n\
             \t\t<field name=\"Next\" ref=\"{next_g}\"/>\n\
             \t</instance>\n"
        );
    }
    let first_pt = format!("{base_guid_prefix}-0000-0000-0000-000000000011");
    let _ = write!(
        xml,
        "\t<instance guid=\"{trig_guid}\" type=\"GameSharedResources.CombatAreaTriggerEntityData\">\n\
         \t\t<field name=\"Name\">{name}</field>\n\
         \t\t<field name=\"Enabled\">true</field>\n\
         \t\t<field name=\"UseTeamRestriction\">false</field>\n\
         \t\t<field name=\"SpawnHeight\">{spawn_height:.1}</field>\n\
         \t\t<field name=\"InitalSpeed\">{initial_speed:.1}</field>\n\
         \t\t<field name=\"Geometry\" ref=\"{first_pt}\"/>\n\
         \t\t<array name=\"AllowedVehicles\">\n"
    );
    for v in allowed_vehicles {
        let _ = writeln!(xml, "\t\t\t<item ref=\"{v}\"/>");
    }
    xml.push_str("\t\t</array>\n\t</instance>\n");
    xml
}

/// Builds the 16 m altitude floor (`max(terrain_y, object_top_y) + clearance_m`).
#[must_use]
pub fn build_altitude_floor(
    x0: f64,
    z0: f64,
    nx: usize,
    nz: usize,
    terrain_y: &[f64],
    object_tops: &[[f64; 3]],
    cfg: &AirSettings,
) -> AltitudeGrid {
    let mut y = vec![0.0; nx * nz];
    for (slot, &ty) in y.iter_mut().zip(terrain_y.iter()) {
        *slot = ty;
    }
    for &[ox, oy, oz] in object_tops {
        if nx == 0 || nz == 0 {
            break;
        }
        let ix = ((ox - x0) / cfg.floor_pitch_m).round() as isize;
        let iz = ((oz - z0) / cfg.floor_pitch_m).round() as isize;
        if ix >= 0 && ix < nx as isize && iz >= 0 && iz < nz as isize {
            let idx = iz as usize * nx + ix as usize;
            if let Some(slot) = y.get_mut(idx)
                && oy > *slot
            {
                *slot = oy;
            }
        }
    }
    for v in &mut y {
        *v += cfg.clearance_m;
    }
    AltitudeGrid {
        x0,
        z0,
        pitch: cfg.floor_pitch_m,
        nx,
        nz,
        y,
    }
}

/// Builds the cruise surface (`floor + cruise_offset_m`) and raises neighbouring cells so
/// no step exceeds `max_climb_deg` (7° default).
#[must_use]
pub fn build_cruise_surface(floor: &AltitudeGrid, cfg: &AirSettings) -> AltitudeGrid {
    let mut y: Vec<f64> = floor.y.iter().map(|&v| v + cfg.cruise_offset_m).collect();
    let max_step_card = floor.pitch * cfg.max_climb_deg.to_radians().tan();
    let max_step_diag = max_step_card * std::f64::consts::SQRT_2;
    let nx = floor.nx;
    let nz = floor.nz;
    if nx > 0 && nz > 0 {
        // Two-way sweep (fast Bellman-Ford relaxation) until climb constraint holds everywhere
        for _ in 0..64 {
            let mut changed = false;
            for iz in 0..nz {
                for ix in 0..nx {
                    let cur = y.get(iz * nx + ix).copied().unwrap_or(0.0);
                    let mut req = cur;
                    for (dx, dz, step) in [
                        (-1isize, 0isize, max_step_card),
                        (1, 0, max_step_card),
                        (0, -1, max_step_card),
                        (0, 1, max_step_card),
                        (-1, -1, max_step_diag),
                        (1, -1, max_step_diag),
                        (-1, 1, max_step_diag),
                        (1, 1, max_step_diag),
                    ] {
                        let nbr_x = ix as isize + dx;
                        let nbr_z = iz as isize + dz;
                        if nbr_x >= 0 && nbr_x < nx as isize && nbr_z >= 0 && nbr_z < nz as isize {
                            let nb = y.get(nbr_z as usize * nx + nbr_x as usize).copied().unwrap_or(0.0);
                            if nb - step > req {
                                req = nb - step;
                            }
                        }
                    }
                    if req > cur + 1e-6 {
                        if let Some(slot) = y.get_mut(iz * nx + ix) {
                            *slot = req;
                        }
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }
    AltitudeGrid {
        x0: floor.x0,
        z0: floor.z0,
        pitch: floor.pitch,
        nx,
        nz,
        y,
    }
}

/// A cruise route node in the air world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AirNode {
    /// World position `[x, y, z]`.
    pub pos: [f64; 3],
}

/// Directed edge between two cruise air nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AirEdge {
    /// Source air node index.
    pub from: usize,
    /// Target air node index.
    pub to: usize,
    /// Travel cost (3D distance + climb penalty).
    pub cost: f64,
}

/// Builds the 64 m spaced cruise graph from `cruise`.
#[must_use]
pub fn build_cruise_graph(cruise: &AltitudeGrid, cfg: &AirSettings) -> (Vec<AirNode>, Vec<AirEdge>) {
    let step = ((cfg.node_spacing_m / cruise.pitch).round() as usize).max(1);
    let cols = cruise.nx.div_ceil(step);
    let rows = cruise.nz.div_ceil(step);
    let mut nodes = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let iz = (r * step).min(cruise.nz.saturating_sub(1));
        for c in 0..cols {
            let ix = (c * step).min(cruise.nx.saturating_sub(1));
            let x = cruise.x0 + ix as f64 * cruise.pitch;
            let z = cruise.z0 + iz as f64 * cruise.pitch;
            let y = cruise.y.get(iz * cruise.nx + ix).copied().unwrap_or(0.0);
            nodes.push(AirNode { pos: [x, y, z] });
        }
    }
    let mut edges = Vec::with_capacity(nodes.len() * 8);
    for r in 0..rows {
        for c in 0..cols {
            let a = r * cols + c;
            let Some(pa) = nodes.get(a).map(|n| n.pos) else {
                continue;
            };
            for (dr, dc) in [
                (-1isize, 0isize),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
                (1, 1),
            ] {
                let nr = r as isize + dr;
                let nc = c as isize + dc;
                if nr < 0 || nr >= rows as isize || nc < 0 || nc >= cols as isize {
                    continue;
                }
                let b = nr as usize * cols + nc as usize;
                let Some(pb) = nodes.get(b).map(|n| n.pos) else {
                    continue;
                };
                let dx = pb[0] - pa[0];
                let dy = pb[1] - pa[1];
                let dz = pb[2] - pa[2];
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                // Penalize climbing slightly to prefer level cruise corridors
                let climb_penalty = if dy > 0.0 { dy * 2.0 } else { 0.0 };
                edges.push(AirEdge {
                    from: a,
                    to: b,
                    cost: dist + climb_penalty,
                });
            }
        }
    }
    (nodes, edges)
}

/// A checked carrier-deck or runway take-off lane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeoffLane {
    /// Start position on deck/runway.
    pub start: [f64; 3],
    /// Heading unit vector `(hx, hz)`.
    pub heading: [f64; 2],
    /// Clear checked runway length (m, `75..=150`).
    pub length_m: f64,
    /// Target cruise node index at climb-out (`JUMP 300 m`).
    pub climb_node: usize,
    /// Team mask (`1` = Team1, `2` = Team2, `3` = both).
    pub team_mask: u8,
}

/// Checks a take-off lane starting at `spawn` along `(hx, hz)` against `obstacles` (cylinders `[x, top_y, z, r]`)
/// and links its climb-out (`JUMP 300 m`) to the nearest cruise node. Returns `None` if obstructed within `takeoff_min_m`.
#[must_use]
pub fn check_takeoff_lane(
    spawn: [f64; 3],
    heading: [f64; 2],
    team_mask: u8,
    obstacles: &[[f64; 4]],
    cruise_nodes: &[AirNode],
    cfg: &AirSettings,
) -> Option<TakeoffLane> {
    let hlen = heading[0].hypot(heading[1]);
    if hlen <= 1e-6 || cruise_nodes.is_empty() {
        return None;
    }
    let hx = heading[0] / hlen;
    let hz = heading[1] / hlen;

    // Walk in 5 m steps up to takeoff_max_m; stop at first obstacle rising above deck + 2 m
    let mut clear_len = 0.0;
    let mut d = 5.0;
    while d <= cfg.takeoff_max_m + 1e-6 {
        let px = spawn[0] + hx * d;
        let pz = spawn[2] + hz * d;
        let blocked = obstacles
            .iter()
            .any(|&[ox, oy, oz, r]| oy > spawn[1] + 2.0 && (px - ox).hypot(pz - oz) <= r + 6.0);
        if blocked {
            break;
        }
        clear_len = d;
        d += 5.0;
    }
    if clear_len < cfg.takeoff_min_m {
        return None;
    }

    let jx = spawn[0] + hx * (clear_len + cfg.climb_jump_m);
    let jz = spawn[2] + hz * (clear_len + cfg.climb_jump_m);
    let climb_node = cruise_nodes
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (a.pos[0] - jx).hypot(a.pos[2] - jz);
            let db = (b.pos[0] - jx).hypot(b.pos[2] - jz);
            da.total_cmp(&db)
        })
        .map(|(i, _)| i)?;

    Some(TakeoffLane {
        start: spawn,
        heading: [hx, hz],
        length_m: clear_len,
        climb_node,
        team_mask,
    })
}

/// Parachute drop or repair-pad landing target in the air world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AirTarget {
    /// `"parachute_drop"` or `"repair_pad"`.
    pub kind: String,
    /// Target world position `[x, y, z]`.
    pub pos: [f64; 3],
    /// Nearest cruise node for approach (`DROP 400 m`).
    pub approach_node: usize,
    /// Team mask (`1` = Team1, `2` = Team2, `3` = both).
    pub team_mask: u8,
}

/// Side-file v3 (`bfbc2-traversal` v3) air-world section stamped with the soldier `.hpd` SHA-256.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AirWorldV3 {
    /// Format tag (`"bfbc2-traversal"`).
    pub format: String,
    /// Format version (`3`).
    pub version: u32,
    /// Level name.
    pub level: String,
    /// SHA-256 of the soldier `pathdata.hpd` this air world was built against.
    pub hpd_sha256: String,
    /// Air builder settings.
    pub settings: AirSettings,
    /// Cruise route nodes.
    pub nodes: Vec<AirNode>,
    /// Directed cruise route edges.
    pub edges: Vec<AirEdge>,
    /// Checked take-off lanes.
    pub takeoff_lanes: Vec<TakeoffLane>,
    /// Parachute drops and repair-pad targets.
    pub targets: Vec<AirTarget>,
}

impl AirWorldV3 {
    /// Creates a new v3 air-world container.
    #[must_use]
    pub fn new(
        level: impl Into<String>,
        hpd_sha256: impl Into<String>,
        settings: AirSettings,
        nodes: Vec<AirNode>,
        edges: Vec<AirEdge>,
        takeoff_lanes: Vec<TakeoffLane>,
        targets: Vec<AirTarget>,
    ) -> Self {
        Self {
            format: TRAVERSAL_V3_FORMAT.to_owned(),
            version: TRAVERSAL_V3_VERSION,
            level: level.into(),
            hpd_sha256: hpd_sha256.into(),
            settings,
            nodes,
            edges,
            takeoff_lanes,
            targets,
        }
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, reason = "unit test")]
mod tests {
    use super::*;

    #[test]
    fn floor_cruise_smoothing_and_graph() {
        let cfg = AirSettings::default();
        // 10x10 grid at 16 m pitch with a 100 m spire at the centre
        let mut terrain = vec![0.0; 100];
        terrain[55] = 0.0;
        let floor = build_altitude_floor(0.0, 0.0, 10, 10, &terrain, &[[80.0, 100.0, 80.0]], &cfg);
        assert_eq!(floor.sample(80.0, 80.0), 125.0); // 100 + 25 m clearance
        assert_eq!(floor.sample(0.0, 0.0), 25.0);

        let cruise = build_cruise_surface(&floor, &cfg);
        let max_step = cfg.floor_pitch_m * cfg.max_climb_deg.to_radians().tan();
        // Adjacent cells must never exceed 7 deg climb slope
        for iz in 0..cruise.nz {
            for ix in 0..(cruise.nx - 1) {
                let dy = (cruise.y[iz * cruise.nx + ix] - cruise.y[iz * cruise.nx + ix + 1]).abs();
                assert!(dy <= max_step + 1e-4, "slope exceeded: {dy} > {max_step}");
            }
        }
        let (nodes, edges) = build_cruise_graph(&cruise, &cfg);
        assert_ne!(nodes.len(), 0);
        assert_ne!(edges.len(), 0);
    }

    #[test]
    #[allow(clippy::expect_used, reason = "unit test")]
    fn takeoff_lane_checks_obstacles_and_v3_roundtrip() {
        let cfg = AirSettings::default();
        let nodes = vec![
            AirNode { pos: [0.0, 85.0, 0.0] },
            AirNode {
                pos: [450.0, 85.0, 0.0],
            },
        ];
        // Clear carrier deck -> full 150 m lane linked to climb node 1
        let lane = check_takeoff_lane([0.0, 12.0, 0.0], [1.0, 0.0], 1, &[], &nodes, &cfg).expect("clear deck lane");
        assert_eq!(lane.length_m, 150.0);
        assert_eq!(lane.climb_node, 1);

        // Obstacle at 40 m ahead (< 75 m min) -> rejected
        let blocked = check_takeoff_lane([0.0, 12.0, 0.0], [1.0, 0.0], 1, &[[40.0, 25.0, 0.0, 5.0]], &nodes, &cfg);
        assert!(blocked.is_none());

        let world = AirWorldV3::new(
            "coral_sea",
            "cafebabe",
            cfg,
            nodes,
            vec![AirEdge {
                from: 0,
                to: 1,
                cost: 450.0,
            }],
            vec![lane],
            vec![AirTarget {
                kind: "repair_pad".to_owned(),
                pos: [0.0, 12.0, 0.0],
                approach_node: 0,
                team_mask: 1,
            }],
        );
        let json = serde_json::to_string(&world).expect("serialize");
        let back: AirWorldV3 = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, world);
        assert_eq!((back.format.as_str(), back.version), ("bfbc2-traversal", 3));
    }

    #[test]
    #[allow(clippy::expect_used, reason = "unit test")]
    fn free_3d_envelope_strafe_arc_lzs_and_combat_area_xml() {
        // 40 x 40 flat ground at 2 m pitch (80 x 80 m) with a 35 m radio tower at (40, 40)
        let nx = 40usize;
        let nz = 40usize;
        let mut start = Vec::with_capacity(nx * nz + 1);
        let mut y = Vec::with_capacity(nx * nz);
        let mut normal = Vec::with_capacity(nx * nz);
        for j in 0..nz {
            for i in 0..nx {
                start.push(y.len());
                let wx = i as f64 * 2.0;
                let wz = j as f64 * 2.0;
                if (wx - 40.0).abs() <= 2.0 && (wz - 40.0).abs() <= 2.0 {
                    y.push(35.0);
                } else {
                    y.push(5.0);
                }
                normal.push([0.0f32, 1.0, 0.0]);
            }
        }
        start.push(y.len());
        let s = Samples {
            nx,
            nz,
            pitch: 2.0,
            min_x: 0.0,
            min_z: 0.0,
            start: start.into(),
            y: y.into(),
            y_f32: false,
            normal: Normals::F32(normal),
            flags: vec![0; nx * nz],
            hit: None,
            header: [0.0; 6],
        };
        let env = build_air_envelope("test_air", &s, &[], 8.0, 450.0);
        assert_eq!(env.profiles.len(), 4);
        assert_eq!(env.air_portals.len(), 4);
        assert!(
            !env.landing_zones.is_empty(),
            "flat ground should yield at least one LZ"
        );

        // Helicopter strafing dive over open flat ground (z=10, y=50 -> 20) clears 10 m floor (5 + 10 = 15 m).
        assert!(env.floor.arc_clear([10.0, 50.0, 10.0], [70.0, 20.0, 10.0], 10.0, 16));
        // Same low dive straight through the 35 m tower at (40, 40) MUST be rejected!
        assert!(!env.floor.arc_clear([10.0, 50.0, 40.0], [70.0, 20.0, 40.0], 10.0, 16));
        // High jet/bomber pass at y=100 over the 35 m tower clears 35 m clearance cleanly.
        assert!(env.floor.arc_clear([10.0, 100.0, 40.0], [70.0, 100.0, 40.0], 35.0, 16));

        let xml = air_combat_area_xml(
            "AirCombatArea_All",
            env.bounds.air_box,
            180.0,
            65.0,
            &["Objects/Vehicles/Air/AH64/AH64", "Objects/Vehicles/Air/Zero/Zero"],
            "AA110000",
        );
        assert!(xml.contains("GameSharedResources.AreaGeometryEntityData"));
        assert!(xml.contains("GameSharedResources.CombatAreaTriggerEntityData"));
        assert!(xml.contains("<field name=\"SpawnHeight\">180.0</field>"));
        assert!(xml.contains("<field name=\"InitalSpeed\">65.0</field>"));
        assert!(xml.contains("Objects/Vehicles/Air/AH64/AH64"));
    }
}
