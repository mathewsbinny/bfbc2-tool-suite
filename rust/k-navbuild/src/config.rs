//! Kynapse `CMapBuilder` parameters (`0x011483D0` / DICE writer `0x00F1A94D`).

/// Parameters matching Kynapse's `<MapBuilder>` configuration block in `BFBC2Game.exe`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KynapseConfig {
    /// Sample pitch in metres (`+0x520`: 0.8 normal, 0.2 detailed, 1.0 vehicle).
    pub pitch: f64,
    /// Entity height in metres (`+0x4DC`: 1.9 infantry, 4.0 vehicle).
    pub entity_height: f64,
    /// Entity / edge clearance radius in metres (`+0x56C`: 0.45 infantry, 1.5 vehicle).
    pub edge_radius: f64,
    /// Maximum vertical step height (`+0x4E8`: 0.5 m).
    pub step_max: f64,
    /// Maximum walkable ground slope in degrees (`+0x4F4`: 40.0).
    pub ground_slope_max: f64,
    /// Node propagation step distance (`+0x560`: 2.0 m).
    pub dist_propagation: f64,
    /// Maximum node density spacing (`+0x564`: 4.0 m).
    pub dist_density_max: f64,
    /// Minimum node density spacing (`+0x568`: 1.0 m).
    pub dist_density_min: f64,
    /// Maximum edge length (`+0x554`: 15.0 m).
    pub dist_edge_max: f64,
    /// Maximum edge vertical delta (`+0x578`: 1000.0 m).
    pub max_delta_height: f64,
    /// Over-connection spanner ratio (`+0x58C`: 1.2).
    pub over_connection_ratio: f64,
    /// `OverSimplify` (`+0x584`: true by default).
    pub over_simplify: bool,
    /// `this[0x596]` strict seam mode in `FUN_011b31c0` (`0x0114.c:5796` initializes to `false`).
    pub strict_area_seams: bool,
    /// Maximum in-place local map binary record size (`+0x598`: 32767 bytes triggers `0x011B4BB0` midline cut).
    pub max_local_map_binary_size: usize,
    /// Sector side length in metres (100.0 m).
    pub sector_size: f64,
    /// Enable walkable cross-sector overlap stitching in the Linker stage (`0x010D6xxx`).
    pub linker_stitch: bool,
}

impl KynapseConfig {
    /// DICE's stock Infantry `<MapBuilder>` preset (`AI/Pathfinding/Infantry`).
    #[must_use]
    pub const fn infantry(detailed: bool) -> Self {
        Self {
            pitch: if detailed { 0.2 } else { 0.8 },
            entity_height: 1.9,
            edge_radius: 0.45,
            step_max: 0.5,
            ground_slope_max: 40.0,
            dist_propagation: 2.0,
            dist_density_max: 4.0,
            dist_density_min: 1.0,
            dist_edge_max: 15.0,
            max_delta_height: 1000.0,
            over_connection_ratio: 1.2,
            over_simplify: true,
            strict_area_seams: false,
            max_local_map_binary_size: 32_767,
            sector_size: 100.0,
            linker_stitch: true,
        }
    }

    /// DICE's stock Vehicle `<MapBuilder>` preset (`AI/Pathfinding/Vehicles`).
    #[must_use]
    pub const fn vehicle() -> Self {
        Self {
            pitch: 1.0,
            entity_height: 4.0,
            edge_radius: 2.5,
            step_max: 0.4,
            ground_slope_max: 26.0,
            dist_propagation: 8.0,
            dist_density_max: 12.0,
            dist_density_min: 3.0,
            dist_edge_max: 50.0,
            max_delta_height: 1000.0,
            over_connection_ratio: 1.2,
            over_simplify: true,
            strict_area_seams: false,
            max_local_map_binary_size: 32_767,
            sector_size: 100.0,
            linker_stitch: true,
        }
    }

    /// Naval / water-surface `<MapBuilder>` preset (1.0 m grid, flat water surface, hull-radius clearance).
    #[must_use]
    pub const fn naval(hull_radius: f64) -> Self {
        Self {
            pitch: 1.0,
            entity_height: 4.0,
            edge_radius: hull_radius,
            step_max: 0.4,
            ground_slope_max: 15.0,
            dist_propagation: 12.0,
            dist_density_max: 20.0,
            dist_density_min: 6.0,
            dist_edge_max: 50.0,
            max_delta_height: 1000.0,
            over_connection_ratio: 1.2,
            over_simplify: true,
            strict_area_seams: false,
            max_local_map_binary_size: 32_767,
            sector_size: 100.0,
            linker_stitch: true,
        }
    }
}

impl Default for KynapseConfig {
    fn default() -> Self {
        Self::infantry(false)
    }
}
