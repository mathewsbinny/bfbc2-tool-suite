//! Round `WW2-AIR1`: Rust air-world builder & side-file v3 (`bfbc2-traversal` v3 `worlds.air`)
//! ported from `WW2-BOT0`'s `airnav1943` specification:
//! - 16 m altitude floor grid (`max(terrain, object_top) + 25 m` clearance)
//! - 60 m cruise surface above floor, smoothed to `<= 7°` climb slope
//! - 64 m spaced air route nodes with 8-connected directed edges
//! - Checked carrier/runway take-off lanes (`75..150 m`, `start <= 16 m` ahead, climb-out `JUMP 300 m`)
//! - Parachute drop points and repair-pad approach (`DROP 400 m`) landing targets.

use serde::{Deserialize, Serialize};

use crate::seanav::{TRAVERSAL_V3_FORMAT, TRAVERSAL_V3_VERSION};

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
}
