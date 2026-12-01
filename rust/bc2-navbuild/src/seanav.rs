//! Round `WW2-SEA1`: Rust boat-world builder & side-file v3 (`bfbc2-traversal` v3) transfers for
//! LCVP / PBL / PWC watercraft, extending [`crate::watermesh`] with WW2 carrier cradle drops,
//! 25 m beach landing-zone spacing, micro-island diagnostics, and carrier-to-objective trip checks.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::navdata::{MeshJoinIndex, NavData, SMALL_ISLAND};
use crate::watermesh::{self, Profile};

/// Side-file v3 format identifier (extends `bfbc2-traversal` v2 with `worlds` + `transfers`).
pub const TRAVERSAL_V3_FORMAT: &str = "bfbc2-traversal";
/// Side-file v3 version number.
pub const TRAVERSAL_V3_VERSION: u32 = 3;
/// Minimum spacing between beach landing zones on the same island and water region (m).
pub const LANDING_ZONE_SPACING_M: f64 = 25.0;
/// Maximum distance from a landing-zone bow point to a soldier route node (m).
pub const ALIGHT_SOLDIER_SNAP_M: f64 = 10.0;
/// Height above sea level above which a boat spawner is treated as a carrier cradle drop (m).
pub const CRADLE_HEIGHT_THRESHOLD_M: f64 = 5.0;

/// Extended WW2/BFBC2 watercraft specification (merges `seanav1943` + `watermesh::Profile`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoatSpec {
    /// Profile name (`"lcvp"`, `"pbl"`, `"pwc"`).
    pub name: String,
    /// Hull half-width / clearance radius (m).
    pub radius_m: f64,
    /// Hull draft below sea level (m).
    pub draft_m: f64,
    /// Hull height above sea level (m).
    pub height_m: f64,
    /// Nominal cruise speed (m/s).
    pub speed_mps: f64,
    /// Bow ramp / boarding reach ahead of centre (m).
    pub bow_offset_m: f64,
    /// Minimum turning radius (m).
    pub turn_radius_m: f64,
    /// Beach grounding depth threshold for LCVP/boat unloading (m).
    pub beach_depth_m: f64,
}

impl BoatSpec {
    /// Returns the shipped boat specification for `"lcvp"`, `"pbl"`, or `"pwc"`.
    #[must_use]
    pub fn by_name(name: &str) -> Option<Self> {
        let base: Profile = watermesh::profile(name)?;
        let (turn_radius_m, beach_depth_m) = match base.name {
            "lcvp" => (8.0, 0.9),
            "pbl" => (12.0, 1.0),
            "pwc" => (4.0, 0.5),
            _ => return None,
        };
        Some(Self {
            name: base.name.to_owned(),
            radius_m: base.radius,
            draft_m: base.draft,
            height_m: base.height,
            speed_mps: base.speed,
            bow_offset_m: base.reach,
            turn_radius_m,
            beach_depth_m,
        })
    }
}

/// Kind of soldier <-> boat domain transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferKind {
    /// Board a water-level boat at a spawn or dock.
    Board,
    /// Board a carrier-cradled LCVP (>5 m above sea) that drops into the sea on release.
    CradleDrop,
    /// Unload onto a beach (LCVP bow ramp or shallow shore).
    AlightBeach,
    /// Unload onto a dock / pier 0.3–3.0 m above water.
    AlightDock,
}

/// One domain transition between the soldier `.hpd` world and a boat world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoatTransfer {
    /// Transfer kind.
    pub kind: TransferKind,
    /// World position of the soldier entry/exit point.
    pub pos: [f64; 3],
    /// For `CradleDrop`, the sea-level splashdown point under the cradle.
    pub drop_pos: Option<[f64; 3]>,
    /// Resolved soldier `.hpd` route node index (via `KYRT-NODE-1` `MeshJoinIndex`).
    pub soldier_node: Option<usize>,
    /// Resolved soldier island index (`nav.node_island[soldier_node]`).
    pub soldier_island: Option<usize>,
    /// Nearest boat-world route node index.
    pub boat_node: usize,
    /// Boat-world connected water region index.
    pub boat_region: usize,
    /// Team mask (`1` = Team1, `2` = Team2, `3` = both).
    pub team_mask: u8,
}

/// Boat-world node in side-file v3.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeaNode {
    /// World position `[x, y, z]` (at sea level).
    pub pos: [f64; 3],
    /// Clearance from nearest obstacle / shallow (m).
    pub clearance_m: f64,
    /// Connected water region index.
    pub region: usize,
}

/// Boat-world edge in side-file v3.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeaEdge {
    /// Source node index.
    pub from: usize,
    /// Target node index.
    pub to: usize,
    /// Euclidean travel length (m).
    pub cost_m: f64,
}

/// Input spawner for building `Board` / `CradleDrop` transfers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoatSpawner {
    /// Spawner world position.
    pub pos: [f64; 3],
    /// Team mask (`1` = Team1, `2` = Team2, `3` = both).
    pub team_mask: u8,
}

/// Candidate shore alight point before spacing & soldier-island filtering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShoreCandidate {
    /// Bow / alight world position on land/dock.
    pub pos: [f64; 3],
    /// Whether this is a dock (`true`) or beach (`false`).
    pub is_dock: bool,
    /// Nearest boat node index.
    pub boat_node: usize,
    /// Boat region index.
    pub boat_region: usize,
}

/// Result of building boat transfers, including micro-island warnings (`island < 25` nodes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransferReport {
    /// Accepted transfers.
    pub transfers: Vec<BoatTransfer>,
    /// Transfers whose soldier node sits on a micro-island (`< 25` nodes) — flagged per `WW2-BOT0`.
    pub micro_island_warnings: usize,
}

/// Builds `Board`, `CradleDrop`, `AlightBeach`, and `AlightDock` transfers stamped onto `nav`.
#[must_use]
pub fn build_boat_transfers(
    nav: &NavData,
    nodes: &[SeaNode],
    spawners: &[BoatSpawner],
    shores: &[ShoreCandidate],
    sea_level: f64,
) -> TransferReport {
    let join = MeshJoinIndex::new(nav);
    let mut transfers = Vec::new();
    let mut micro_island_warnings = 0usize;

    let nearest_boat = |x: f64, z: f64| -> Option<(usize, usize)> {
        nodes
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let da = (a.pos[0] - x).hypot(a.pos[2] - z);
                let db = (b.pos[0] - x).hypot(b.pos[2] - z);
                da.total_cmp(&db)
            })
            .map(|(idx, n)| (idx, n.region))
    };

    // 1. Spawners -> Board or CradleDrop
    for sp in spawners {
        let Some((boat_node, boat_region)) = nearest_boat(sp.pos[0], sp.pos[2]) else {
            continue;
        };
        let is_cradle = sp.pos[1] > sea_level + CRADLE_HEIGHT_THRESHOLD_M;
        let (soldier_node, _) = join.join(nav, sp.pos);
        let soldier_island = soldier_node.and_then(|n| nav.node_island.get(n).map(|&x| x as usize));
        if let Some(isl) = soldier_island
            && nav.islands.get(isl).is_some_and(|i| i.nodes < SMALL_ISLAND)
        {
            micro_island_warnings += 1;
        }
        transfers.push(BoatTransfer {
            kind: if is_cradle {
                TransferKind::CradleDrop
            } else {
                TransferKind::Board
            },
            pos: sp.pos,
            drop_pos: is_cradle.then_some([sp.pos[0], sea_level, sp.pos[2]]),
            soldier_node,
            soldier_island,
            boat_node,
            boat_region,
            team_mask: sp.team_mask,
        });
    }

    // 2. Shore candidates -> AlightBeach / AlightDock (spaced >= 25 m per (soldier_island, boat_region))
    let mut kept_per_pair: BTreeMap<(usize, usize), Vec<[f64; 3]>> = BTreeMap::new();
    for sh in shores {
        let (soldier_node, dist) = join.join(nav, sh.pos);
        let (Some(sn), true) = (soldier_node, dist <= ALIGHT_SOLDIER_SNAP_M) else {
            continue;
        };
        let Some(&isl_u32) = nav.node_island.get(sn) else {
            continue;
        };
        let isl = isl_u32 as usize;
        if nav.islands.get(isl).is_none_or(|i| i.nodes < SMALL_ISLAND) {
            micro_island_warnings += 1;
            continue;
        }
        let existing = kept_per_pair.entry((isl, sh.boat_region)).or_default();
        if existing
            .iter()
            .any(|p| (p[0] - sh.pos[0]).hypot(p[2] - sh.pos[2]) < LANDING_ZONE_SPACING_M)
        {
            continue;
        }
        existing.push(sh.pos);
        transfers.push(BoatTransfer {
            kind: if sh.is_dock {
                TransferKind::AlightDock
            } else {
                TransferKind::AlightBeach
            },
            pos: sh.pos,
            drop_pos: None,
            soldier_node: Some(sn),
            soldier_island: Some(isl),
            boat_node: sh.boat_node,
            boat_region: sh.boat_region,
            team_mask: 3,
        });
    }

    TransferReport {
        transfers,
        micro_island_warnings,
    }
}

/// Carrier-to-objective trip check: counts how many `(start_island, objective_island)` pairs are
/// connected by at least one `Board`/`CradleDrop` -> same `boat_region` -> `Alight*` transfer.
#[must_use]
pub fn trip_check(transfers: &[BoatTransfer], start_islands: &[usize], objective_islands: &[usize]) -> (usize, usize) {
    let mut board_regions: BTreeMap<usize, HashSet<usize>> = BTreeMap::new();
    let mut alight_regions: BTreeMap<usize, HashSet<usize>> = BTreeMap::new();
    for t in transfers {
        let Some(isl) = t.soldier_island else { continue };
        match t.kind {
            TransferKind::Board | TransferKind::CradleDrop => {
                board_regions.entry(isl).or_default().insert(t.boat_region);
            }
            TransferKind::AlightBeach | TransferKind::AlightDock => {
                alight_regions.entry(isl).or_default().insert(t.boat_region);
            }
        }
    }
    let mut reached = 0usize;
    let total = start_islands.len() * objective_islands.len();
    for &s in start_islands {
        for &o in objective_islands {
            if s == o {
                reached += 1;
                continue;
            }
            let ok = board_regions.get(&s).is_some_and(|sr| {
                alight_regions
                    .get(&o)
                    .is_some_and(|or| sr.iter().any(|r| or.contains(r)))
            });
            if ok {
                reached += 1;
            }
        }
    }
    (reached, total)
}

/// Side-file v3 (`bfbc2-traversal` v3) boat-world section stamped with the soldier `.hpd` SHA-256.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeaWorldV3 {
    /// Format tag (`"bfbc2-traversal"`).
    pub format: String,
    /// Format version (`3`).
    pub version: u32,
    /// Level name.
    pub level: String,
    /// SHA-256 of the soldier `pathdata.hpd` this boat world was built against.
    pub hpd_sha256: String,
    /// Boat specification (`lcvp` / `pbl` / `pwc`).
    pub profile: BoatSpec,
    /// Sea level height (m).
    pub sea_level: f64,
    /// Boat-world nodes.
    pub nodes: Vec<SeaNode>,
    /// Boat-world edges.
    pub edges: Vec<SeaEdge>,
    /// Soldier <-> boat transfers.
    pub transfers: Vec<BoatTransfer>,
}

impl SeaWorldV3 {
    /// Creates a new v3 boat-world container.
    #[must_use]
    pub fn new(
        level: impl Into<String>,
        hpd_sha256: impl Into<String>,
        profile: BoatSpec,
        sea_level: f64,
        nodes: Vec<SeaNode>,
        edges: Vec<SeaEdge>,
        transfers: Vec<BoatTransfer>,
    ) -> Self {
        Self {
            format: TRAVERSAL_V3_FORMAT.to_owned(),
            version: TRAVERSAL_V3_VERSION,
            level: level.into(),
            hpd_sha256: hpd_sha256.into(),
            profile,
            sea_level,
            nodes,
            edges,
            transfers,
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing, reason = "unit test")]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::navdata::{GRID, Island, NavArea, Y_OFFSET};

    fn synthetic_carrier_and_beach() -> NavData {
        // Island 0: carrier deck (30 nodes at y=12 m, x=0..10)
        // Island 1: beach (40 nodes at y=1 m, x=100..140)
        // Island 2: tiny 5-node micro-island (should be warned/rejected for alight)
        let mut node_pos = Vec::new();
        let mut node_sector = Vec::new();
        let mut node_island = Vec::new();
        for i in 0..30 {
            node_pos.push([f64::from(i) * 0.5, 12.0 + Y_OFFSET, 0.0]);
            node_sector.push(0);
            node_island.push(0);
        }
        for i in 0..40 {
            node_pos.push([100.0 + f64::from(i), 1.0 + Y_OFFSET, 0.0]);
            node_sector.push(1);
            node_island.push(1);
        }
        for i in 0..5 {
            node_pos.push([200.0 + f64::from(i), 1.0 + Y_OFFSET, 0.0]);
            node_sector.push(2);
            node_island.push(2);
        }
        NavData {
            path: PathBuf::from("wake_synthetic.hpd"),
            areas: vec![NavArea {
                sector: 0,
                index: 0,
                tile: (0, 0),
                layer: 0,
                pitch: GRID,
                min_y: 0.0,
                max_y: 15.0,
                outline: vec![],
                portals: vec![],
                borders: vec![],
                island: 0,
                cells: 0,
                ladder: false,
            }],
            cell_ij: vec![],
            cell_y: vec![],
            cell_area: vec![],
            node_pos,
            node_sector,
            edges: vec![],
            edge_cost: vec![],
            node_island,
            islands: vec![
                Island {
                    nodes: 30,
                    cells: 30,
                    centre: [5.0, 12.0, 0.0],
                },
                Island {
                    nodes: 40,
                    cells: 40,
                    centre: [120.0, 1.0, 0.0],
                },
                Island {
                    nodes: 5,
                    cells: 5,
                    centre: [202.0, 1.0, 0.0],
                },
            ],
            ladder_edge: vec![],
        }
    }

    #[test]
    fn boat_specs_cover_lcvp_pbl_pwc() {
        let lcvp = BoatSpec::by_name("lcvp").expect("lcvp");
        assert_eq!(
            (lcvp.radius_m, lcvp.draft_m, lcvp.bow_offset_m, lcvp.turn_radius_m),
            (2.5, 0.9, 5.5, 8.0)
        );
        assert!(BoatSpec::by_name("pbl").is_some());
        assert!(BoatSpec::by_name("pwc").is_some());
        assert!(BoatSpec::by_name("unknown").is_none());
    }

    #[test]
    fn cradle_drop_beach_spacing_trip_check_and_v3_roundtrip() {
        let nav = synthetic_carrier_and_beach();
        let sea_nodes = vec![
            SeaNode {
                pos: [5.0, 0.0, 0.0],
                clearance_m: 12.0,
                region: 0,
            },
            SeaNode {
                pos: [105.0, 0.0, 0.0],
                clearance_m: 8.0,
                region: 0,
            },
            SeaNode {
                pos: [135.0, 0.0, 0.0],
                clearance_m: 8.0,
                region: 0,
            },
        ];
        let spawners = vec![BoatSpawner {
            pos: [5.0, 12.0, 0.0],
            team_mask: 1,
        }];
        // Two beach points 10 m apart (< 25 m -> second deduped), one 30 m away (kept), one on 5-node micro-island (warned & rejected)
        let shores = vec![
            ShoreCandidate {
                pos: [102.0, 1.0, 0.0],
                is_dock: false,
                boat_node: 1,
                boat_region: 0,
            },
            ShoreCandidate {
                pos: [112.0, 1.0, 0.0],
                is_dock: false,
                boat_node: 1,
                boat_region: 0,
            },
            ShoreCandidate {
                pos: [132.0, 1.0, 0.0],
                is_dock: false,
                boat_node: 2,
                boat_region: 0,
            },
            ShoreCandidate {
                pos: [201.0, 1.0, 0.0],
                is_dock: false,
                boat_node: 2,
                boat_region: 0,
            },
        ];
        let rep = build_boat_transfers(&nav, &sea_nodes, &spawners, &shores, 0.0);
        assert_eq!(rep.micro_island_warnings, 1);
        assert_eq!(rep.transfers.len(), 3); // 1 CradleDrop + 2 AlightBeach
        assert_eq!(rep.transfers[0].kind, TransferKind::CradleDrop);
        assert_eq!(rep.transfers[0].drop_pos, Some([5.0, 0.0, 0.0]));
        assert_eq!(trip_check(&rep.transfers, &[0], &[1]), (1, 1));

        let world = SeaWorldV3::new(
            "wake_island_s",
            "deadbeef",
            BoatSpec::by_name("lcvp").expect("lcvp"),
            0.0,
            sea_nodes,
            vec![SeaEdge {
                from: 0,
                to: 1,
                cost_m: 100.0,
            }],
            rep.transfers,
        );
        let json = serde_json::to_string(&world).expect("serialize");
        let back: SeaWorldV3 = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, world);
        assert_eq!((back.format.as_str(), back.version), ("bfbc2-traversal", 3));
    }
}
