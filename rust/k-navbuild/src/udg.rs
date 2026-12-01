//! Stage 1: Uniform Discrete Grid (UDG) walkability flood and corner mask cleanup
//! (`0x011527A0` -> `0x01151790` -> `0x01151230` -> `0x0114FE50`).

use std::collections::BTreeMap;

use bc2_navbuild::{Level, Rule};

/// Cardinal directions in Kynapse's `CUdgVertex` pointer order (`+0x10`, `+0x14`, `+0x18`, `+0x1C`).
pub const DIRS4: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// Diagonal directions corresponding to bits 4..7 of `CUdgVertex+0x0C`.
pub const DIRS_DIAG: [(i64, i64); 4] = [(1, 1), (-1, 1), (1, -1), (-1, -1)];

/// Map a diagonal step `(dx, dz)` to its index `0..4` in [`DIRS_DIAG`].
#[must_use]
pub const fn diag_index(dx: i64, dz: i64) -> Option<usize> {
    match (dx, dz) {
        (1, 1) => Some(0),
        (-1, 1) => Some(1),
        (1, -1) => Some(2),
        (-1, -1) => Some(3),
        _ => None,
    }
}

/// One walkable cell in Kynapse's per-sector Uniform Discrete Grid (`Kaim::CUdgVertex`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UdgVertex {
    /// Local grid column X within the sector window.
    pub x: i64,
    /// Local grid column Z within the sector window.
    pub z: i64,
    /// Underlying `bc2_navbuild::Level` surface index.
    pub surface: usize,
    /// Surface height in metres.
    pub y: f64,
    /// 8-bit blocked-direction mask (`CUdgVertex+0x0C` after `0x0114FE50`: bit set = blocked, 0 = open;
    /// bits 0..3 cardinal, bits 4..7 diagonal).
    pub mask: u8,
    /// Resolved 4-connected neighbour vertex indices (`+x`, `-x`, `+z`, `-z`).
    pub nb4: [Option<usize>; 4],
}

/// One tile's slice of the sector UDG, indexed by local `(x, z)` column.
#[derive(Debug, Clone, Default)]
pub struct UdgTile {
    /// Tile coordinates `(tx, tz)`.
    pub key: (i64, i64),
    /// Vertices belonging to this tile.
    pub vertices: Vec<UdgVertex>,
    /// Columns `(x, z)` -> vertex indices inside `self.vertices`, sorted by `y` ascending.
    pub columns: BTreeMap<(i64, i64), Vec<usize>>,
}

impl UdgTile {
    /// Whether diagonal direction `diag_idx` (`0..4` in [`DIRS_DIAG`]) is open after `0x0114FE50` cleanup.
    #[must_use]
    pub fn can_step_diag(&self, vid: usize, diag_idx: usize) -> bool {
        self.vertices
            .get(vid)
            .is_some_and(|v| diag_idx < 4 && (v.mask & (1u8 << (diag_idx + 4))) == 0)
    }
}

/// Stage 1 output for a single 100 m sector.
#[derive(Debug, Clone, Default)]
pub struct UdgSector {
    /// Sector origin in global grid coordinates `(gi0, gj0)`.
    pub origin: (i64, i64),
    /// Tiles in deterministic `(tx, tz)` order.
    pub tiles: Vec<UdgTile>,
}

/// Kynapse's 8-neighbour corner/diagonal mask cleanup (`Kaim::CMapBuilder::FUN_0114fe50`, NKM3):
/// operates on the 8-bit reachability mask at `CUdgVertex+0x0C` (bits 0..3 cardinal, bits 4..7 diagonal) to
/// mark blocked diagonal corners when adjacent cardinal passages are absent.
#[must_use]
pub const fn corner_mask_cleanup(mut mask: u8) -> u8 {
    if (mask & 0x34) == 0 {
        mask |= 0x30;
    }
    if (mask & 0xC8) == 0 {
        mask |= 0xC0;
    }
    if (mask & 0x51) == 0 {
        mask |= 0x50;
    }
    if (mask & 0xA2) == 0 {
        mask |= 0xA0;
    }
    if (mask & 0x8A) == 0 {
        mask |= 0x80;
    }
    if (mask & 0x49) == 0 {
        mask |= 0x40;
    }
    if (mask & 0x26) == 0 {
        mask |= 0x20;
    }
    if (mask & 0x15) == 0 {
        mask |= 0x10;
    }
    mask
}

/// Build Stage 1's per-sector UDG from `level` within `window`, tiled by `(start, tile, tiles)`, computing
/// 8-bit reachability masks, applying `0x0114FE50` corner mask cleanup, and linking cardinal `nb4` pointers.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "matches sector grid window + tiling parameters"
)]
pub fn build_udg(
    level: &Level,
    gi0: i64,
    gj0: i64,
    window: (i64, i64),
    start: (i64, i64),
    tile: i64,
    tiles: i64,
    rule: Rule,
) -> UdgSector {
    type ColSurfs = BTreeMap<(i64, i64), Vec<usize>>;
    let mut by_tile: BTreeMap<(i64, i64), ColSurfs> = BTreeMap::new();
    let tile_size = tile.max(1);
    let max_tile = (tiles - 1).max(0);

    for j in window.0..window.1 {
        for i in window.0..window.1 {
            let mut ks: Vec<usize> = level.surfaces(gi0 + i, gj0 + j).collect();
            if ks.is_empty() {
                continue;
            }
            ks.sort_by(|&a, &b| level.y(a).total_cmp(&level.y(b)));
            let tx = ((i - start.0).max(0) / tile_size).min(max_tile);
            let tz = ((j - start.1).max(0) / tile_size).min(max_tile);
            by_tile.entry((tx, tz)).or_default().insert((i, j), ks);
        }
    }

    let mut out_tiles = Vec::with_capacity(by_tile.len());
    for (tkey, col_surfs) in by_tile {
        let mut vertices: Vec<UdgVertex> = Vec::new();
        let mut columns: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
        let mut surf_to_vid: BTreeMap<(i64, i64, usize), usize> = BTreeMap::new();

        for (&(x, z), ks) in &col_surfs {
            let mut vids = Vec::with_capacity(ks.len());
            for &k in ks {
                let vid = vertices.len();
                vertices.push(UdgVertex {
                    x,
                    z,
                    surface: k,
                    y: level.y(k),
                    mask: 0,
                    nb4: [None; 4],
                });
                surf_to_vid.insert((x, z, k), vid);
                vids.push(vid);
            }
            columns.insert((x, z), vids);
        }

        // Populate 8-bit blocked masks (`0x01151230`: 0 = open, 1 = blocked) and cardinal `nb4` pointers,
        // then apply `0x0114FE50` corner/diagonal mask cleanup.
        for vid in 0..vertices.len() {
            let Some(v) = vertices.get(vid).copied() else {
                continue;
            };
            let mut blocked_mask = 0xFFu8;
            let mut nb4 = [None; 4];

            for (dir_idx, &(dx, dz)) in DIRS4.iter().enumerate() {
                if let Some(nk) = level.neighbour(v.surface, gi0 + v.x, gj0 + v.z, dx, dz, None, rule) {
                    blocked_mask &= !(1u8 << dir_idx);
                    if let Some(&nvid) = surf_to_vid.get(&(v.x + dx, v.z + dz, nk))
                        && let Some(slot) = nb4.get_mut(dir_idx)
                    {
                        *slot = Some(nvid);
                    }
                }
            }
            for (dir_idx, &(dx, dz)) in DIRS_DIAG.iter().enumerate() {
                if level
                    .neighbour(v.surface, gi0 + v.x, gj0 + v.z, dx, dz, None, rule)
                    .is_some()
                {
                    blocked_mask &= !(1u8 << (dir_idx + 4));
                }
            }

            let cleaned = corner_mask_cleanup(blocked_mask);
            if let Some(slot) = vertices.get_mut(vid) {
                slot.mask = cleaned;
                slot.nb4 = nb4;
            }
        }

        out_tiles.push(UdgTile {
            key: tkey,
            vertices,
            columns,
        });
    }

    UdgSector {
        origin: (gi0, gj0),
        tiles: out_tiles,
    }
}
