//! `bfbc2 navwater_mesh <level> [--profile pbl|pwc] [--pitch 2] [--box minx,minz,maxx,maxz] [--infantry <pathdata.hpd>]
//! [--out <folder>] [--root <folder>] [--no-objects] [--no-samples]`: NavKit's `tools\navwater_mesh.py` (round PX1,
//! ported as it is: the boats' side file is a prototype the ROADMAP's later rounds replace) over
//! `bc2_navbuild::watermesh`. The side file, the report and the printed lines are the Python's value for value; two
//! deliberate differences: the grids' zlib streams are flate2's (zlib-rs) at level 9, not CPython's zlib - the same
//! arrays when decoded -, and the picture is a raster without matplotlib's axes and title (navplot). A level the core
//! does not read (a sample file or Havok packfile it refuses, a level XML it leaves to the Python, a box from float32
//! water vertices) hands the command line to the Python.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::manual_midpoint,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    reason = "a port of Python: indexes after their lengths are checked, the Python's functions' shape kept"
)]

use std::io::{Read as _, Write as _};

use bc2_navbuild::pyjson::{self, Value};
use bc2_navbuild::pymath::round_to;
use bc2_navbuild::walk::Samples;
use bc2_navbuild::watermesh::{self as wmesh, F_BLOCKED, F_DRY, F_FREE, F_WATER, Grid, WaterMesh, py_repr};

use super::navplot::{Canvas, hex};
use super::navwater::water_mesh;
use super::pycommon::{find_opfor, original_file, py_float};
use crate::pyfmt::{docstring, float_repr, thousands};
use crate::pyos;
use crate::pyproc::{Fail, Py, PyErr, PyResult, os_error, read_file};

const SOURCE: &str = r#""""NavKit: navigation mesh for boats on a level's water - a side file for OPFOR's bot layer (prototype, 2026-10-26).

  navwater_mesh.py <level> [--profile pbl|pwc] [--pitch 2] [--box minx,minz,maxx,maxz] [--infantry <pathdata.hpd>]
                   [--out <folder>] [--root <folder>] [--no-objects] [--no-samples]

Why a side file and not Kynapse data: BC2 has no water pathfinding. The AI's vehicle profiles
(mp_common / sp_common AI/Behaviours, AIVehicleBehaviourData) carry a Navigation type of NTNone, NTGround or
NTHelicopter - the only three the executable knows - and the patrol boat's driver profile \"PBL\" is NTNone with no
PathfindingType: the game never asks Kynapse for a boat route (the jet ski's driver uses the \"Car\" profile, NTGround
on the land vehicle data, which has no water). See research\\CROSS_DOMAIN_ROUTES.md.

The mesh: a grid of cells (default 2 m) over the level's water surface (core/bfbc2core/water.py), within a box
(default: the in-game sampling box of the level, else the terrain's bounds). A cell is
  water        the water surface lies above the terrain there,
  blocked      the terrain, a sampled surface (OPFOR's in-game collision samples, when there are some) or a
               placed object's collision triangle lies in the hull band: from the boat's draft under the surface
               to its height above it (shallows, piers, docks, wrecks, ships, buoys, bridge piers); a bridge deck
               higher than the band does not block,
  navigable    water and not blocked,
  free         navigable and no blocked or dry cell within the boat's radius (the boat's centre may go there).
Free cells form regions (8-connected, a diagonal step needs a free side cell). Each region gets route nodes (in
each block of 8 x 8 cells the cell with the most clearance per region piece), edges between nodes up to two
blocks apart that see each other over free cells (cost: metres), and repair links where a region's graph would
fall apart. Shore links join the boat mesh to infantry ground (a path-data file's walkable cells): a free cell
within reach of infantry ground at the water line (beach: ground down to 1.5 m under the surface - DICE's wading
limit, navwater.py) or just above it (dock: object ground up to 3 m above), one per 20 m of shore, each with the
infantry route node and island at its land end. Sea-vehicle spawns of the level are attached to the mesh.

Output (only under the --out folder, default the root's work\\navwater\\<level>\\):
  <level>.<profile>.watermesh.json   the side file (format 'opfor-watermesh' 1, described in WATERMESH_FORMAT)
  <level>.<profile>.png              a picture of it
  <level>.<profile>.report.json      the validation figures""""#;
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `base64.b64encode(data).decode('ascii')`.
fn b64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n =
            (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= c.len() {
                out.push(char::from(B64[((n >> (18 - 6 * k)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// `base64.b64decode(s)` of [`b64`]'s text.
fn unb64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    for c in s.as_bytes().chunks(4) {
        let mut n = 0u32;
        let mut pad = 0;
        for &b in c {
            let v = match b {
                b'=' => {
                    pad += 1;
                    0
                }
                _ => B64.iter().position(|&x| x == b)? as u32,
            };
            n = (n << 6) | v;
        }
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        out.extend_from_slice(&bytes[..3 - pad]);
    }
    Some(out)
}

/// `base64.b64encode(zlib.compress(data, 9))`.
fn grid_text(data: &[u8]) -> PyResult<String> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(9));
    e.write_all(data)
        .and_then(|()| e.finish())
        .map(|z| b64(&z))
        .map_err(|e| Fail::Err(PyErr::new("zlib.error", e.to_string())))
}

/// `zlib.decompress(base64.b64decode(s))`.
fn grid_bytes(s: &str) -> Option<Vec<u8>> {
    let z = unb64(s)?;
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(z.as_slice())
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

/// `np.save(path, tris)` of an (n, 3, 3) float32 array (format 1.0, the header padded as NumPy pads it).
fn save_npy(path: &str, tris: &[[[f32; 3]; 3]]) -> PyResult<()> {
    let shape = format!("({}, 3, 3)", tris.len());
    let mut header = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': {shape}, }}");
    header.push_str(&" ".repeat(21usize.saturating_sub(tris.len().to_string().len())));
    let hlen = header.len() + 1;
    let pad = 64 - (10 + hlen) % 64;
    let mut out = b"\x93NUMPY\x01\x00".to_vec();
    out.extend_from_slice(&((hlen + pad) as u16).to_le_bytes());
    out.extend_from_slice(header.as_bytes());
    out.extend(std::iter::repeat_n(b' ', pad));
    out.push(b'\n');
    for v in tris.iter().flatten().flatten() {
        out.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, out).map_err(|e| os_error(path, &e))
}

/// `np.load(cache)` of [`save_npy`]'s file.
fn load_npy(path: &str) -> PyResult<Vec<[[f32; 3]; 3]>> {
    match bc2_navbuild::build::read_tris_npy(std::path::Path::new(path)) {
        Ok(None) => Ok(Vec::new()),
        Ok(Some(t)) if t.from_f32 => Ok(t
            .tris
            .iter()
            .map(|tri| [0, 1, 2].map(|k| tri[k].map(|v| v as f32)))
            .collect()),
        _ => Err(Fail::Python),
    }
}

/// A JSON list of the level's objects (`json.load`), or `[]` without the file.
fn objects_of(path: &str) -> PyResult<Vec<(String, [f64; 16])>> {
    if !pyos::isfile(path) {
        return Ok(Vec::new());
    }
    let data = read_file(path)?;
    let Some(Value::List(l)) = pyjson::loads_ansi(&data) else {
        return Err(Fail::Python);
    };
    let mut out = Vec::new();
    for o in &l {
        let Some(Value::Str(bp)) = o.get("bp") else {
            return Err(Fail::Python);
        };
        let Some(Value::List(m)) = o.get("m") else {
            return Err(Fail::Python);
        };
        if m.len() != 16 {
            return Err(Fail::Python);
        }
        let mut mm = [0f64; 16];
        for (slot, v) in mm.iter_mut().zip(m) {
            *slot = match v {
                Value::Int(i) if i.unsigned_abs() < (1 << 53) => *i as f64,
                Value::Float(f) => *f,
                _ => return Err(Fail::Python),
            };
        }
        out.push((bp.clone(), mm));
    }
    Ok(out)
}

/// `object_triangles(root, lv, log, cache)`.
fn object_triangles(py: &mut Py, root: &str, lv: &str, cache: &str) -> PyResult<Vec<[[f32; 3]; 3]>> {
    if pyos::isfile(cache) {
        return load_npy(cache);
    }
    let l = pyos::join(&bc2_navbuild::inputs::work_of(&root), &["levels", lv])?;
    let objs = objects_of(&pyos::join2(&l, "objects.json")?)?;
    let groups = objects_of(&pyos::join2(&l, "group_instances.json")?)?;
    let mut bases = vec![pyos::join2(&l, "pkg")?, pyos::join2(&l, "dist")?];
    for c in ["sp_common", "mp_common"] {
        bases.push(pyos::join(&bc2_navbuild::inputs::work_of(&root), &["navkit", "common", c])?);
    }
    bases.retain(|b| pyos::isdir(b));
    let havok = bc2_scene::collision::havok_index(&bases);
    let mut local: std::collections::HashMap<String, Option<Vec<[[f32; 3]; 3]>>> = std::collections::HashMap::new();
    let mut tris = Vec::new();
    let mut missing = std::collections::HashSet::new();
    for (bp, m) in objs.iter().chain(groups.iter()) {
        if !local.contains_key(bp) {
            let t = match havok.get(bp) {
                Some(p) => {
                    let data = std::fs::read(p).map_err(|_| Fail::Python)?;
                    bc2_formats::havok::triangles(&data).map_err(|_| Fail::Python)?
                }
                None => None,
            };
            local.insert(bp.clone(), t);
        }
        match &local[bp] {
            Some(t) => tris.extend(wmesh::world_triangles(t, m)),
            None => {
                missing.insert(bp.clone());
            }
        }
    }
    py.print(&format!(
        "objects: {} placed, {} group instances, {} collision triangles; {} blueprints without collision",
        objs.len(),
        groups.len(),
        thousands(tris.len() as i128),
        missing.len()
    ))?;
    pyos::makedirs(&pyos::dirname(cache)?)?;
    save_npy(cache, &tris)?;
    Ok(tris)
}

fn set(stats: &mut Vec<(String, Value)>, k: &str, v: Value) {
    match stats.iter_mut().find(|(n, _)| n == k) {
        Some(slot) => slot.1 = v,
        None => stats.push((k.to_owned(), v)),
    }
}

fn get<'a>(stats: &'a [(String, Value)], k: &str) -> &'a Value {
    stats.iter().find(|(n, _)| n == k).map_or(&Value::Null, |(_, v)| v)
}

fn int(n: usize) -> Value {
    Value::Int(n as i128)
}

/// `picture(wm, path)` as a raster (navplot).
fn picture(wm: &WaterMesh, path: &str) -> PyResult<()> {
    let g = wm.grid;
    let ext = [
        g.x0 - g.pitch / 2.0,
        g.z0 - g.pitch / 2.0,
        g.x0 + (g.nx as f64 - 0.5) * g.pitch,
        g.z0 + (g.nz as f64 - 0.5) * g.pitch,
    ];
    let size = (g.nx.max(g.nz) as usize).clamp(880, 4000);
    let mut cv = Canvas::world(ext, size, [237, 237, 230]);
    let rgb = |r: f64, gg: f64, b: f64| {
        [
            (r * 255.0).round() as u8,
            (gg * 255.0).round() as u8,
            (b * 255.0).round() as u8,
        ]
    };
    for j in 0..g.nz {
        for i in 0..g.nx {
            let f = wm.flags[g.at(i, j)];
            let c = if f & F_FREE != 0 {
                rgb(0.30, 0.52, 0.80)
            } else if f & F_BLOCKED != 0 {
                rgb(0.85, 0.45, 0.35)
            } else if f & F_WATER != 0 {
                rgb(0.62, 0.74, 0.86)
            } else if f & F_DRY != 0 {
                rgb(0.80, 0.76, 0.66)
            } else {
                continue;
            };
            cv.cell(g.x(i), g.z(j), g.pitch, c);
        }
    }
    let pos: Vec<[f64; 3]> = (0..wm.nodes.len()).map(|k| wm.node_pos(k)).collect();
    for &(a, b) in &wm.edges {
        let (pa, pb) = (cv.at(pos[a][0], pos[a][2]), cv.at(pos[b][0], pos[b][2]));
        cv.line(pa, pb, rgb(0.1, 0.2, 0.45));
    }
    for p in &pos {
        let (u, v) = cv.at(p[0], p[2]);
        cv.square(u, v, 0, rgb(0.05, 0.1, 0.3));
    }
    for l in &wm.shore {
        let c = hex(if l.kind == "beach" { "#1b7f3a" } else { "#a0522d" });
        cv.line(cv.at(l.boat[0], l.boat[2]), cv.at(l.land[0], l.land[2]), c);
        let (u, v) = cv.at(l.land[0], l.land[2]);
        cv.square(u, v, 1, c);
    }
    for s in &wm.spawns {
        let (u, v) = cv.at(s.pos[0], s.pos[2]);
        cv.mark(u, v, 5, true, hex("#d4a017"));
        cv.mark(u, v, 5, false, hex("#d4a017"));
    }
    cv.save(path)
}

/// `level_xml(root, lv)`'s text, `None` where the Python's `contextlib.suppress` gives None.
fn level_xml_text(root: &str, lv: &str) -> PyResult<Option<String>> {
    let want = format!("{lv}.xml");
    let mut saw_dir = false;
    for sub in ["dist", "pkg"] {
        let d = pyos::join(&bc2_navbuild::inputs::work_of(&root), &["levels", lv, sub, "levels"])?;
        let Ok(names) = pyos::listdir(&d) else {
            continue;
        };
        saw_dir = true;
        if let Some(f) = names.iter().find(|f| f.to_lowercase() == want) {
            let Ok(data) = std::fs::read(pyos::join2(&d, f)?) else {
                return Ok(None);
            };
            return Ok(Some(bc2_navbuild::navparity::universal_text(&data)));
        }
    }
    if !saw_dir {
        return Ok(None);
    }
    Err(Fail::Python) // open(None): the Python's TypeError
}

/// Options of a run.
struct Run<'a> {
    profile: wmesh::Profile,
    pitch: f64,
    bbox: Option<[f64; 4]>,
    infantry: Option<&'a str>,
    out_dir: Option<&'a str>,
    use_objects: bool,
    use_samples: bool,
}

/// `level_run(root, lv, ...)`: the mesh, or `None` (no water: its line printed).
fn level_run(py: &mut Py, root: &str, lv: &str, o: &Run<'_>) -> PyResult<Option<WaterMesh>> {
    let t0 = std::time::Instant::now();
    let out_dir = match o.out_dir.filter(|s| !s.is_empty()) {
        Some(d) => d.to_owned(),
        None => pyos::join(&bc2_navbuild::inputs::work_of(&root), &["navwater", lv])?,
    };
    pyos::makedirs(&out_dir)?;
    let tool = &bc2_navbuild::inputs::quiet_tool;
    let mut lines = Vec::new();
    let name = bc2_navbuild::inputs::heightfield_of(
        root,
        lv,
        &mut |m| {
            lines.push(m.to_owned());
            Ok(())
        },
        tool,
    );
    for l in &lines {
        py.print(l)?;
    }
    let name = name.map_err(crate::navshared::fail)?;
    let w = water_mesh(&pyos::join(&bc2_navbuild::inputs::work_of(&root), &["levels", lv, "terrain"])?, &name)?;
    let Some(w) = w.filter(|w| !w.triangles.is_empty()) else {
        py.print(&format!("{lv}: no water"))?;
        return Ok(None);
    };
    let hf = bc2_navbuild::inputs::level_terrain(root, lv, tool).map_err(crate::navshared::fail)?;
    let mut samples = None;
    for n in [format!("{lv}_navkit.bin"), format!("{lv}_full.bin")] {
        let p = pyos::join(&bc2_navbuild::inputs::work_of(&root), &["navsample", &n])?;
        if o.use_samples && pyos::isfile(&p) {
            samples = Some(Samples::load(std::path::Path::new(&p)).map_err(|_| Fail::Python)?.0);
            break;
        }
    }
    let bx = match (o.bbox, &samples, &hf) {
        (Some(b), _, _) => b,
        (None, Some(s), _) => [
            s.min_x,
            s.min_z,
            s.min_x + (s.nx - 1) as f64 * s.pitch,
            s.min_z + (s.nz - 1) as f64 * s.pitch,
        ],
        (None, None, Some(h)) => [
            f64::from(h.min[0]),
            f64::from(h.min[2]),
            f64::from(h.max[0]),
            f64::from(h.max[2]),
        ],
        (None, None, None) => return Err(Fail::Python), // the water's float32 extent: NumPy's float32 arithmetic
    };
    let g = Grid::make(bx, o.pitch);
    py.print(&format!(
        "{lv}: box x {}..{}, z {}..{}, {} x {} cells of {} m",
        super::pycommon::fixed(bx[0], 0),
        super::pycommon::fixed(bx[2], 0),
        super::pycommon::fixed(bx[1], 0),
        super::pycommon::fixed(bx[3], 0),
        g.nx,
        g.nz,
        float_repr(o.pitch)
    ))?;
    let surface = wmesh::surface_heights(&g, &w.vertices, &w.triangles).map_err(|_| Fail::Python)?;
    let bed = wmesh::terrain_heights(&g, hf.as_ref());
    let mut extra = vec![false; g.len()];
    let mut sources = vec![Value::Str("terrain height field".into())];
    if let Some(s) = &samples {
        let n = wmesh::mark_samples(&g, &surface, &mut extra, s, &o.profile);
        sources.push(Value::Str(format!(
            "in-game samples ({} surfaces in the hull band)",
            thousands(n as i128)
        )));
    }
    if o.use_objects {
        let tris = object_triangles(py, root, lv, &pyos::join2(&out_dir, "object_tris.npy")?)?;
        let n = wmesh::mark_triangles(&g, &surface, &mut extra, &tris, &o.profile);
        sources.push(Value::Str(format!(
            "object collision ({} points in the hull band)",
            thousands(n as i128)
        )));
    }
    let mut wm = wmesh::build(&surface, &bed, &g, &o.profile, &extra, lv);
    set(&mut wm.stats, "obstacle_sources", Value::List(sources));
    set(
        &mut wm.stats,
        "box",
        Value::List(bx.iter().map(|&b| Value::Float(round_to(b, 1))).collect()),
    );
    let v = wmesh::validate(&wm);
    set(&mut wm.stats, "structure", Value::Dict(v.figures.clone()));
    let inf = match o.infantry.filter(|p| !p.is_empty()) {
        Some(p) => Some(p.to_owned()),
        None => original_file(&pyos::join(
        &bc2_navbuild::inputs::game_of(&root),
        &[
                "Output",
                "win32",
                "ai",
                "levels",
                lv,
                "infantry",
                "pathdata.hpd",
            ],
        )?)?,
    };
    let mut links = Vec::new();
    let mut infantry = Value::Null;
    match inf.filter(|p| !p.is_empty() && pyos::isfile(p)) {
        Some(p) => {
            let data = read_file(&p)?;
            let f = bc2_formats::hpd::parse(&data).map_err(|_| Fail::Python)?;
            let nav =
                bc2_navbuild::navdata::build(std::path::Path::new(&p), &f, hf.as_ref()).map_err(|_| Fail::Python)?;
            let cells = wmesh::Infantry::of(&nav);
            links = wmesh::shore_links(&g, &surface, &wm.flags, &wm.region, &cells, hf.as_ref(), &o.profile);
            infantry = Value::Dict(vec![
                ("file".into(), Value::Str(pyos::relpath(&p, root)?)),
                ("sha1".into(), Value::Str(pyos::sha1_hex(&data))),
            ]);
            let gr = bc2_navbuild::navdata::GRID;
            let key = |x: f64, z: f64| ((x / gr).round_ties_even() as i64, (z / gr).round_ties_even() as i64);
            let mut at: std::collections::HashMap<(i64, i64), Vec<f64>> = std::collections::HashMap::new();
            for (q, &yy) in cells.xz.iter().zip(&cells.y) {
                at.entry(key(q[0], q[1])).or_default().push(yy);
            }
            let on = links
                .iter()
                .filter(|l| {
                    at.get(&key(l.land[0], l.land[2]))
                        .is_some_and(|ys| ys.iter().any(|yy| (yy - l.land[1]).abs() < 0.05))
                })
                .count();
            let n = links.len().max(1) as f64;
            let pct = |c: usize| Value::Float(round_to(100.0 * c as f64 / n, 1));
            let regions: std::collections::HashSet<i64> = links.iter().map(|l| l.region).collect();
            set(
                &mut wm.stats,
                "shore",
                Value::Dict(vec![
                    ("links".into(), int(links.len())),
                    ("beach".into(), int(links.iter().filter(|l| l.kind == "beach").count())),
                    ("dock".into(), int(links.iter().filter(|l| l.kind == "dock").count())),
                    ("land_on_infantry_cell_pct".into(), pct(on)),
                    (
                        "land_on_island_25plus_pct".into(),
                        pct(links.iter().filter(|l| l.land_island_nodes >= 25).count()),
                    ),
                    (
                        "land_with_route_node_pct".into(),
                        pct(links.iter().filter(|l| l.land_node.is_some()).count()),
                    ),
                    (
                        "land_main_island_pct".into(),
                        pct(links.iter().filter(|l| l.land_island == 0).count()),
                    ),
                    ("boat_regions_with_link".into(), int(regions.len())),
                ]),
            );
        }
        None => py.print(&format!("{lv}: no infantry path data - no shore links"))?,
    }
    let xml = level_xml_text(root, lv)?;
    let spawns = match xml.as_deref().filter(|x| !x.is_empty()) {
        Some(x) => wmesh::sea_spawns(x).ok_or(Fail::Python)?,
        None => Vec::new(),
    };
    wmesh::attach(&mut wm, links, &spawns);
    let in_box = wm
        .spawns
        .iter()
        .filter(|s| {
            let (i, j) = g.cell_of(s.pos[0], s.pos[2]);
            g.inside(i, j)
        })
        .count();
    let mut regs: Vec<i64> = wm.spawns.iter().filter_map(|s| s.region).collect();
    regs.sort_unstable();
    regs.dedup();
    set(
        &mut wm.stats,
        "spawns",
        Value::Dict(vec![
            ("sea_spawns".into(), int(wm.spawns.len())),
            ("in_box".into(), int(in_box)),
            (
                "attached".into(),
                int(wm.spawns.iter().filter(|s| s.node.is_some()).count()),
            ),
            (
                "regions".into(),
                Value::List(regs.iter().map(|&r| Value::Int(i128::from(r))).collect()),
            ),
        ]),
    );
    let routes = wmesh::route_check(&wm);
    set(&mut wm.stats, "routes", Value::List(routes));
    set(&mut wm.stats, "structure_ok", Value::Bool(v.ok));
    set(
        &mut wm.stats,
        "seconds",
        Value::Float(round_to(t0.elapsed().as_secs_f64(), 1)),
    );
    let base = pyos::join2(&out_dir, &format!("{lv}.{}", o.profile.name))?;
    let surface32: Vec<u8> = wm.surface.iter().flat_map(|v| v.to_le_bytes()).collect();
    let region32: Vec<u8> = wm.region.iter().flat_map(|&v| (v as i32).to_le_bytes()).collect();
    let grids = Value::Dict(vec![
        ("flags".into(), Value::Str(grid_text(&wm.flags)?)),
        ("surface".into(), Value::Str(grid_text(&surface32)?)),
        ("region".into(), Value::Str(grid_text(&region32)?)),
    ]);
    let (nodes, edges, regions) = wmesh::graph_values(&wm);
    let p = &o.profile;
    let doc = Value::Dict(vec![
        ("format".into(), Value::Str("opfor-watermesh".into())),
        ("version".into(), Value::Int(1)),
        ("level".into(), Value::Str(lv.into())),
        (
            "profile".into(),
            Value::Dict(vec![
                ("name".into(), Value::Str(p.name.into())),
                ("radius".into(), Value::Float(p.radius)),
                ("draft".into(), Value::Float(p.draft)),
                ("height".into(), Value::Float(p.height)),
                ("speed".into(), Value::Float(p.speed)),
            ]),
        ),
        ("pitch".into(), Value::Float(g.pitch)),
        (
            "origin".into(),
            Value::List(vec![Value::Float(g.x0), Value::Float(g.z0)]),
        ),
        ("nx".into(), Value::Int(i128::from(g.nx))),
        ("nz".into(), Value::Int(i128::from(g.nz))),
        ("grids".into(), grids),
        ("regions".into(), regions),
        ("nodes".into(), nodes.clone()),
        ("edges".into(), edges),
        (
            "shore_links".into(),
            Value::List(wm.shore.iter().map(wmesh::link_value).collect()),
        ),
        (
            "spawns".into(),
            Value::List(wm.spawns.iter().map(wmesh::spawn_value).collect()),
        ),
        ("infantry".into(), infantry),
        ("stats".into(), Value::Dict(wm.stats.clone())),
    ]);
    let mesh_path = format!("{base}.watermesh.json");
    let text = wmesh::dumps_compact(&doc);
    pyos::write_text_plain(&mesh_path, &text)?;
    let report = |stats: &[(String, Value)]| {
        pyjson::dumps(
            &Value::Dict(vec![
                ("level".into(), Value::Str(lv.into())),
                ("profile".into(), Value::Str(p.name.into())),
                ("stats".into(), Value::Dict(stats.to_vec())),
            ]),
            Some(1),
        )
    };
    let report_path = format!("{base}.report.json");
    pyos::write_text_plain(&report_path, &report(&wm.stats))?;
    // the written file reads back the same
    let back = pyjson::loads_ansi(&read_file(&mesh_path)?).ok_or(Fail::Python)?;
    let grid_of = |k: &str| {
        back.get("grids")
            .and_then(|gr| gr.get(k))
            .and_then(Value::as_str)
            .and_then(grid_bytes)
    };
    let nodes_back: Option<Vec<(i64, i64)>> = back.get("nodes").and_then(Value::as_list).map(|l| {
        l.iter()
            .filter_map(|n| match n.as_list() {
                Some([x, _, z, ..]) => Some(g.cell_of(x.as_f64()?, z.as_f64()?)),
                _ => None,
            })
            .collect()
    });
    let same = grid_of("flags").as_deref() == Some(wm.flags.as_slice())
        && grid_of("region").as_deref() == Some(region32.as_slice())
        && nodes_back.as_deref() == Some(wm.nodes.as_slice());
    set(&mut wm.stats, "read_back_identical", Value::Bool(same));
    pyos::write_text_plain(&report_path, &report(&wm.stats))?;
    picture(&wm, &format!("{base}.png"))?;
    Ok(Some(wm))
}

/// `summary_lines(wm)`.
fn summary_lines(wm: &WaterMesh) -> Vec<String> {
    let s = &wm.stats;
    let n = |k: &str| match get(s, k) {
        Value::Int(i) => thousands(*i),
        v => py_repr(v),
    };
    let r = |k: &str| py_repr(get(s, k));
    let ok = matches!(get(s, "structure_ok"), Value::Bool(true));
    let mut out = vec![
        format!(
            "{} ({}): water {} cells ({} m2) in the box; navigable {} %, free for the hull {} % (shallow {}, collision {} cells); {} regions, largest {} % of the free water; {} nodes, {} edges, {} repair paths",
            wm.level,
            wm.profile.name,
            n("water_cells"),
            n("water_m2"),
            r("navigable_pct_of_water"),
            r("free_pct_of_water"),
            n("shallow_cells"),
            n("collision_cells"),
            r("regions"),
            r("largest_region_pct_of_free"),
            n("nodes"),
            n("edges"),
            r("repair_paths")
        ),
        format!(
            "  structure {}: {}; read back identical: {}",
            if ok { "OK" } else { "FAILED" },
            r("structure"),
            r("read_back_identical")
        ),
    ];
    let srcs: Vec<String> = match get(s, "obstacle_sources") {
        Value::List(l) => l.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    };
    out.push(format!("  obstacles from: {}", srcs.join(", ")));
    if s.iter().any(|(k, _)| k == "shore") {
        out.push(format!("  shore links: {}", r("shore")));
    }
    out.push(format!("  sea-vehicle spawns: {}", r("spawns")));
    if let Value::List(l) = get(s, "routes") {
        for x in l {
            out.push(format!("    {}", py_repr(x)));
        }
    }
    out.push(format!("  {} s", r("seconds")));
    out
}

pub fn run(py: &mut Py, args: &[String]) -> PyResult<i32> {
    if args.is_empty() || args[0].starts_with("--") {
        py.print(&docstring(SOURCE))?;
        return Ok(1);
    }
    let opt = |k: &str| -> PyResult<Option<&str>> {
        match args.iter().position(|a| a == k) {
            None => Ok(None),
            Some(i) => args.get(i + 1).map(|s| Some(s.as_str())).ok_or(Fail::Python),
        }
    };
    let root = find_opfor(opt("--root")?, "NavKitError")?;
    if !args[0].is_ascii() {
        return Err(Fail::Python);
    }
    let lv = args[0].to_ascii_lowercase();
    let profile = wmesh::profile(opt("--profile")?.unwrap_or("pbl")).ok_or(Fail::Python)?;
    let bbox = match opt("--box")?.filter(|s| !s.is_empty()) {
        Some(b) => {
            let v = b.split(',').map(py_float).collect::<PyResult<Vec<f64>>>()?;
            Some(<[f64; 4]>::try_from(v).map_err(|_| Fail::Python)?)
        }
        None => None,
    };
    let pitch = match opt("--pitch")? {
        Some(p) => py_float(p)?,
        None => 2.0,
    };
    if !(pitch.is_finite() && pitch > 0.0) {
        return Err(Fail::Python);
    }
    let o = Run {
        profile,
        pitch,
        bbox,
        infantry: opt("--infantry")?,
        out_dir: opt("--out")?,
        use_objects: !args.iter().any(|a| a == "--no-objects"),
        use_samples: !args.iter().any(|a| a == "--no-samples"),
    };
    let Some(wm) = level_run(py, &root, &lv, &o)? else {
        return Ok(1);
    };
    for line in summary_lines(&wm) {
        py.print(&line)?;
    }
    let good = matches!(get(&wm.stats, "structure_ok"), Value::Bool(true))
        && matches!(get(&wm.stats, "read_back_identical"), Value::Bool(true));
    Ok(i32::from(!good))
}
