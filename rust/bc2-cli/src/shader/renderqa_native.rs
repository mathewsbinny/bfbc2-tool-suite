//! `bfbc2 renderqa ... --api dx9|dx10|dx11`: renderqa's drawing in Rust on any of BFBC2's PC renderers (round RQ-DX9,
//! spec RNDR-DX9-5), through `bc2_render::qa`. A run that names `--api` (or the `apicompare` command) is drawn here;
//! every other run is `renderqa.py`'s, as before.
//!
//! ```text
//! bfbc2 renderqa render <mesh>... --api dx9 [--db level:<lv> | --db <file>] [--stage <folder | bundle.fbrb>]...
//!        [--list <file>] [--limit N] [--size 256] [--weather <folder>] [--envmap <cube>] [--together] [-o <out>]
//! bfbc2 renderqa patches --api dx9 --db level:<lv> [--terrain <name>] --at <x>,<z> | centre [--radius 2] [...]
//! bfbc2 renderqa apicompare <mesh>... --api dx9 --against dx11 [--at <x>,<z> ...] [--ssim 0.95] [...]
//! bfbc2 renderqa world <level>... [--opfor <root>] [--size 960] [--warp] [-o <out>]
//! ```
//!
//! - `render`: `<out>/<mesh>.png`, the three views across (renderqa.py's naming), and `results.json`.
//! - `patches`: the level's terrain patches within `--radius` patches of `--at`, from above and at three-quarters:
//!   `<out>/patches_<x>_<z>.png`.
//! - `apicompare`: each mesh (and with `--at` the patches) drawn on both APIs: `<out>/<mesh>.png` with the `--api`
//!   row, the `--against` row and the difference row; `results.json` with each view's [`qa::Diff`]; exit code 1 when
//!   a view's SSIM is under `--ssim` or its coverage overlap under `--iou` (default 0.95 each).
//! - `world` (round RX-TOOLS-1): each level drawn whole on Direct3D 11 from three views, `<out>/<lv>_<view>.png` and
//!   `results.json`; a level of any root (battlefield-opfor's modules too), placed from the editor's copy (made when
//!   missing) and read from its bundles in place.
//! - A draw whose input layout Direct3D 11 refuses is recorded (`refused:` notes, the views' counts) and left out; the
//!   rest is drawn (round RX-TOOLS-1).
//!
//! `--db level:<lv>`: the level's database for the API (`levels/<lv>/shaders/dx<N>_single.res`) from the staged
//! files, then the level's prepared folders in OPFOR's `work` (`bc2_render::files::level_folders`), else - nothing
//! staged, nothing prepared - its bundles in place as the root's registry stacks them (round RX-TOOLS-1). `--stage`:
//! unpacked bundle folders (their `fbrb.manifest`), or bundles read in place (`.fbrb`); with bundles, only bundles are
//! read. The light is `--weather`'s (default `weather/r_mp005`), else the level's own weather, else `MP_005`'s from
//! OPFOR's work, else a neutral one; `results.json`'s `light` says which.

// a command line's report: its lines on stdout, its refusals on stderr
#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bc2_render::files::{Files, level_folders, package_stack_for_opfor};
use bc2_render::material::{Db, Prepared, TextureFiles, prepare};
use bc2_render::qa::{self, Api, Renderer, View};
use bc2_render::terrain::Terrain;
use bc2_render::weather;
use serde_json::{Value, json};

/// Whether a renderqa command line is this module's (all renderqa runs now use the native Rust renderer).
#[must_use]
pub fn wants(argv: &[String]) -> bool {
    argv.first()
        .is_some_and(|c| matches!(c.as_str(), "render" | "patches" | "apicompare" | "world"))
        || argv
            .iter()
            .any(|a| a == "--api" || a.starts_with("--api=") || a == "apicompare")
}

#[derive(Debug, Default)]
struct Args {
    command: String,
    meshes: Vec<String>,
    api: String,
    against: String,
    db: Option<String>,
    stage: Vec<String>,
    list: Option<String>,
    limit: Option<usize>,
    size: u32,
    weather: Option<String>,
    envmap: String,
    warp: bool,
    together: bool,
    opfor: Option<String>,
    out: Option<String>,
    terrain: Option<String>,
    at: Option<(f64, f64)>,
    radius: usize,
    ssim: f64,
    iou: f64,
}

fn parse(argv: &[String]) -> Result<Args, String> {
    let mut a = Args {
        size: 256,
        envmap: "Textures/Sky/Sky_Beach_Generic_RGBA16f".into(),
        against: "dx11".into(),
        radius: 2,
        ssim: 0.95,
        iou: 0.95,
        ..Args::default()
    };
    let mut k = 0;
    let mut pos = Vec::new();
    while k < argv.len() {
        let s = argv.get(k).cloned().unwrap_or_default();
        let (key, inline) = match s.split_once('=') {
            Some((x, v)) if x.starts_with("--") => (x.to_owned(), Some(v.to_owned())),
            _ => (s.clone(), None),
        };
        let mut value = || -> Result<String, String> {
            if let Some(v) = inline.clone() {
                return Ok(v);
            }
            k += 1;
            argv.get(k).cloned().ok_or_else(|| format!("{key}: a value is needed"))
        };
        let num =
            |v: String| -> Result<f64, String> { v.parse::<f64>().map_err(|_| format!("{key}: not a number: {v}")) };
        match key.as_str() {
            "--api" => a.api = value()?,
            "--against" => a.against = value()?,
            "--db" => a.db = Some(value()?),
            "--stage" => a.stage.push(value()?),
            "--list" => a.list = Some(value()?),
            "--limit" => a.limit = Some(num(value()?)? as usize),
            "--size" => a.size = num(value()?)? as u32,
            "--weather" => a.weather = Some(value()?),
            "--envmap" => a.envmap = value()?,
            "--warp" => a.warp = true,
            "--together" => a.together = true,
            "--opfor" => a.opfor = Some(value()?),
            "-o" | "--out" => a.out = Some(value()?),
            "--terrain" => a.terrain = Some(value()?),
            "--at" => {
                let v = value()?;
                if v.eq_ignore_ascii_case("centre") || v.eq_ignore_ascii_case("center") {
                    a.at = Some((f64::NAN, f64::NAN)); // the terrain's middle
                } else {
                    let (x, z) = v
                        .split_once(',')
                        .ok_or_else(|| format!("--at {v}: give x,z or centre"))?;
                    a.at = Some((num(x.to_owned())?, num(z.to_owned())?));
                }
            }
            "--radius" => a.radius = num(value()?)? as usize,
            "--ssim" => a.ssim = num(value()?)?,
            "--iou" => a.iou = num(value()?)?,
            "--find" | "--truth" | "--only" | "--height" | "--sun" | "--opaque" | "--coverage" => {
                return Err(format!("{key}: not drawn with --api (renderqa.py's option)"));
            }
            _ if key.starts_with('-') && key.len() > 1 => return Err(format!("unrecognized argument: {key}")),
            _ => pos.push(s),
        }
        k += 1;
    }
    let mut it = pos.into_iter();
    a.command = it.next().ok_or("no command (render, patches, apicompare, world)")?;
    a.meshes = it.collect();
    if !matches!(a.command.as_str(), "render" | "patches" | "apicompare" | "world") {
        return Err(format!(
            "{}: with --api the commands are render, patches, apicompare and world",
            a.command
        ));
    }
    if a.command == "world" {
        // the whole-level view is the Direct3D 11 renderer's (bc2_render::world)
        if !a.api.is_empty() && a.api != "dx11" {
            return Err(format!("world: --api {}: the whole level is drawn on dx11", a.api));
        }
        a.api = "dx11".into();
        if a.size == 256 {
            a.size = 960;
        }
    }
    if a.api.is_empty() {
        a.api = "dx9".into();
    }
    Ok(a)
}

/// The files a run reads: the staged folders or bundles first, then the level's prepared folders.
fn files_for(a: &Args, opfor: Option<&Path>, level: Option<&str>) -> Result<Files, String> {
    let bundles: Vec<PathBuf> = a
        .stage
        .iter()
        .filter(|s| s.to_lowercase().ends_with(".fbrb"))
        .map(PathBuf::from)
        .collect();
    if !bundles.is_empty() {
        if bundles.len() != a.stage.len() {
            return Err("--stage: give unpacked folders or bundles (.fbrb), not both".into());
        }
        return Files::bundles(&bundles).map_err(|e| e.to_string());
    }
    let mut folders: Vec<PathBuf> = a.stage.iter().map(PathBuf::from).collect();
    if let (Some(o), Some(lv)) = (opfor, level) {
        let prepared = level_folders(o, lv);
        // round RX-TOOLS-1: a level nothing prepared (battlefield-opfor's module levels, or a game install's) is
        // read from its bundles in place, as the root's registry stacks them (`cache\package.mft` and `modules\`);
        // the shared `navkit\common` folders alone do not make a level prepared
        if a.stage.is_empty()
            && !bc2_render::level::is_prepared(o, lv)
            && let Some(stack) = package_stack_for_opfor(o, lv)
        {
            return Files::bundles(&stack).map_err(|e| e.to_string());
        }
        folders.extend(prepared);
    }
    Ok(Files::new(&folders))
}

fn read_db(files: &Files, a: &Args, api: Api) -> Result<(Db, String), String> {
    let spec = a.db.clone().ok_or("--db is needed (level:<name> or a database file)")?;
    let (data, label) = if let Some(lv) = spec.strip_prefix("level:") {
        let name = api.database(lv);
        let data = qa::settle(files, || files.read(&name)).map_err(|e| e.to_string())?;
        (
            data.ok_or_else(|| format!("{name}: not in the staged or level files"))?,
            name,
        )
    } else {
        (std::fs::read(&spec).map_err(|e| format!("{spec}: {e}"))?, spec.clone())
    };
    Ok((qa::database(&data, api).map_err(|e| format!("{label}: {e}"))?, label))
}

/// The light: `--weather`'s state from the files (default `weather/r_mp005`; a folder is read by its partitions'
/// names, or through its weather entity: BF1943's `weather/wake_island`); when the files do not hold it and the run
/// names `--db level:<lv>` without `--weather`, the level's own weather ([`weather::of_level`], round RX-TOOLS-1: a
/// WW2 level was lit by `MP_005`'s or a neutral light); else `MP_005`'s from the work folder, else a neutral one.
/// The label says which.
fn light(
    files: &Files,
    a: &Args,
    opfor: Option<&Path>,
    level: Option<&str>,
) -> (weather::Values, weather::Post, String) {
    let folder = a.weather.clone().unwrap_or_else(|| "weather/r_mp005".into());
    let w = qa::settle(files, || weather::read(files, &folder))
        .ok()
        .and_then(Result::ok)
        .map(|w| {
            let label = format!("{folder}: {}", w.state);
            (w, label)
        })
        .or_else(|| match (&a.weather, level) {
            (None, Some(lv)) => qa::settle(files, || weather::of_level(files, lv))
                .ok()
                .and_then(Result::ok)
                .map(|w| {
                    let label = format!("{} (the level's own)", w.state);
                    (w, label)
                }),
            _ => None,
        })
        .or_else(|| {
            let o = opfor?;
            let f = Files::new(&level_folders(o, "mp_005"));
            weather::read(&f, &folder)
                .ok()
                .map(|w| (w, format!("{folder} (mp_005's files)")))
        });
    let (w, label) = w.unwrap_or_else(|| (weather::neutral(), "neutral (no weather found)".into()));
    let (v, p) = weather::light(&w, weather::NOON_DIR);
    (v, p, label)
}

/// The draws the device refused in a shot's views, each once, as notes (round RX-TOOLS-1: a refused input layout is
/// recorded and the rest drawn, where it ended the whole run).
fn refusals(views: &[View]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in views.iter().flat_map(|v| &v.refused) {
        let note = format!("refused: {r}");
        if !out.contains(&note) {
            out.push(note);
        }
    }
    out
}

/// What one API draws: the meshes' views (or the patches').
struct Drawn {
    shots: Vec<(String, Vec<View>, Vec<String>)>,
    device: String,
    database: String,
    /// Where the light came from ([`light`]'s label).
    light: String,
}

fn level_of(a: &Args) -> Option<String> {
    a.db.as_deref()
        .and_then(|d| d.strip_prefix("level:"))
        .map(str::to_owned)
}

fn draw(a: &Args, api: Api, opfor: Option<&Path>, meshes: &[String]) -> Result<Drawn, String> {
    let level = level_of(a);
    let files = files_for(a, opfor, level.as_deref())?;
    let (db, database) = read_db(&files, a, api)?;
    let (values, post, light_label) = light(&files, a, opfor, level.as_deref());
    let mut dev = Renderer::new(api, a.warp).map_err(|e| e.to_string())?;
    let device = dev.describe();
    let mut cache = TextureFiles::new();
    let mut shots = Vec::new();
    let none = std::collections::HashMap::new();
    // with bundles, each round fetches what the last one missed (a texture missed is cached as missing: start over)
    let prepared: Vec<Prepared> = qa::settle(&files, || {
        cache = TextureFiles::new();
        meshes
            .iter()
            .map(|m| prepare(&files, &db, m, &a.envmap, &mut cache))
            .collect()
    })
    .map_err(|e| e.to_string())?;
    let groups: Vec<(String, Vec<Prepared>)> = if a.together && !prepared.is_empty() {
        vec![(meshes.join(" + "), prepared)]
    } else {
        meshes
            .iter()
            .cloned()
            .zip(prepared.into_iter().map(|p| vec![p]))
            .collect()
    };
    for (name, ps) in groups {
        let mut notes: Vec<String> = ps.iter().flat_map(|p| p.notes.clone()).collect();
        let views = qa::shoot(&mut dev, api, &ps, &qa::VIEWS, a.size, &values, &post, &cache, &none)
            .map_err(|e| format!("{name}: {e}"))?;
        notes.extend(refusals(&views));
        shots.push((name, views, notes));
    }
    if let Some((x, z)) = a.at {
        // the level's own terrain (its TerrainEntityData: a campaign's `Terrains/<T>/Terrain`, a BFBC1 level's
        // shared one; round RX-TOOLS-1), else the level's name
        let tname = a
            .terrain
            .clone()
            .or_else(|| {
                let l = level.as_ref()?;
                qa::settle(&files, || bc2_render::placement::read(&files, l))
                    .ok()
                    .and_then(Result::ok)
                    .and_then(|p| p.terrain)
            })
            .or_else(|| level.as_ref().map(|l| l.to_uppercase()))
            .ok_or("--terrain is needed (no level:<name> database)")?;
        let terrain = qa::settle(&files, || {
            let mut c = cache.clone();
            let t = Terrain::load(&files, &db, &tname, &a.envmap, &mut c);
            (t, c)
        })
        .map_err(|e| e.to_string())?;
        cache = terrain.1;
        let terrain = terrain.0.map_err(|e| e.to_string())?;
        let mut notes: Vec<String> = terrain
            .draws
            .iter()
            .enumerate()
            .filter_map(|(k, d)| d.as_ref().err().map(|e| format!("patch shader {k}: {e}")))
            .collect();
        let (x, z) = if x.is_nan() {
            (
                f64::midpoint(f64::from(terrain.hf.min[0]), f64::from(terrain.hf.max[0])),
                f64::midpoint(f64::from(terrain.hf.min[2]), f64::from(terrain.hf.max[2])),
            )
        } else {
            (x, z)
        };
        let ps = qa::patches_around(&terrain, x, z, a.radius, api);
        if ps.is_empty() {
            notes.push(format!("no patch drawn around {x}, {z}"));
        }
        let views = qa::shoot(
            &mut dev,
            api,
            &ps,
            &qa::PATCH_VIEWS,
            a.size,
            &values,
            &post,
            &cache,
            &terrain.raw,
        )
        .map_err(|e| format!("patches: {e}"))?;
        notes.extend(refusals(&views));
        shots.push((format!("patches_{}_{}", x.round(), z.round()), views, notes));
    }
    Ok(Drawn {
        shots,
        device,
        database,
        light: light_label,
    })
}

fn meshes_of(a: &Args) -> Result<Vec<String>, String> {
    let mut m = a.meshes.clone();
    if let Some(l) = &a.list {
        let t = std::fs::read_to_string(l).map_err(|e| format!("{l}: {e}"))?;
        m.extend(
            t.lines()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with('#'))
                .map(str::to_owned),
        );
    }
    if let Some(n) = a.limit {
        m.truncate(n);
    }
    Ok(m)
}

fn run_args(a: &Args) -> Result<i32, String> {
    let api = Api::parse(&a.api).ok_or_else(|| format!("--api {}: give dx9, dx10 or dx11", a.api))?;
    let opfor = super::shaderdb::find_opfor(a.opfor.as_deref()).ok().map(PathBuf::from);
    let out = PathBuf::from(a.out.clone().unwrap_or_else(|| {
        std::env::temp_dir()
            .join("renderqa")
            .join(&a.command)
            .to_string_lossy()
            .into_owned()
    }));
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let meshes = meshes_of(a)?;
    if a.command == "world" {
        let root = opfor.ok_or("world: no root found (give --opfor, or set BFO_ROOT)")?;
        return world(a, &root, &meshes, &out);
    }
    if meshes.is_empty() && a.at.is_none() {
        return Err("no mesh named (give names, --list, or --at x,z for patches)".into());
    }
    if a.command == "patches" && a.at.is_none() {
        return Err("patches: --at x,z is needed".into());
    }
    let size = a.size;
    let mut results: BTreeMap<String, Value> = BTreeMap::new();
    let mut code = 0;
    if a.command == "apicompare" {
        let other = Api::parse(&a.against).ok_or_else(|| format!("--against {}: give dx9, dx10 or dx11", a.against))?;
        let x = draw(a, api, opfor.as_deref(), &meshes)?;
        let y = draw(a, other, opfor.as_deref(), &meshes)?;
        for ((name, va, notes), (_, vb, notes_b)) in x.shots.iter().zip(&y.shots) {
            let mut views = BTreeMap::new();
            let diffs: Vec<Vec<u8>> = va.iter().zip(vb).map(|(p, q)| qa::diff_image(q, p)).collect();
            for (p, q) in va.iter().zip(vb) {
                let d = qa::compare(q, p, size as usize);
                let pass = d.ssim >= a.ssim && d.iou >= a.iou;
                if !pass {
                    code = 1;
                }
                println!(
                    "{name} {}: ssim {:.4}, iou {:.4}, mae {:.2}, max {}, differing {:.2} %, psnr {:.1} dB, draws {} / {}{}",
                    p.name,
                    d.ssim,
                    d.iou,
                    d.mae,
                    d.max,
                    100.0 * d.differing,
                    d.psnr,
                    p.draws,
                    q.draws,
                    if pass { "" } else { "  FAIL" }
                );
                views.insert(
                    p.name.clone(),
                    json!({"ssim": d.ssim, "iou": d.iou, "mae": d.mae, "max": d.max, "differing": d.differing,
                           "psnr": if d.psnr.is_finite() { json!(d.psnr) } else { json!("inf") },
                           "draws": [p.draws, q.draws], "exposure": [p.exposure, q.exposure], "pass": pass}),
                );
            }
            let rows = vec![
                va.iter().map(|v| v.rgba.as_slice()).collect(),
                vb.iter().map(|v| v.rgba.as_slice()).collect(),
                diffs.iter().map(Vec::as_slice).collect(),
            ];
            let (w, h, px) = qa::sheet(&rows, size);
            qa::save_png(&out.join(format!("{}.png", qa::safe(name))), w, h, &px).map_err(|e| e.to_string())?;
            results.insert(name.clone(), json!({"views": views, "notes": [notes, notes_b]}));
        }
        let meta = json!({"kind": "apicompare", "api": api.name(), "against": other.name(), "size": size,
                          "devices": [x.device, y.device], "databases": [x.database, y.database],
                          "light": [x.light, y.light],
                          "tolerance": {"ssim": a.ssim, "iou": a.iou}});
        write_results(&out, &meta, &results)?;
    } else {
        let x = draw(
            a,
            api,
            opfor.as_deref(),
            if a.command == "patches" { &[] } else { &meshes },
        )?;
        for (name, views, notes) in &x.shots {
            let row = vec![views.iter().map(|v| v.rgba.as_slice()).collect()];
            let (w, h, px) = qa::sheet(&row, size);
            qa::save_png(&out.join(format!("{}.png", qa::safe(name))), w, h, &px).map_err(|e| e.to_string())?;
            let drawn: Vec<usize> = views.iter().map(|v| v.mask.iter().filter(|&&m| m).count()).collect();
            println!(
                "{name}: {} draws, drawn pixels {drawn:?}",
                views.first().map_or(0, |v| v.draws)
            );
            for n in notes {
                println!("  {n}");
            }
            results.insert(
                name.clone(),
                json!({"drawn": drawn, "notes": notes,
                "draws": views.first().map_or(0, |v| v.draws)}),
            );
        }
        let meta = json!({"kind": a.command, "api": api.name(), "size": size, "device": x.device,
                          "database": x.database, "light": x.light});
        write_results(&out, &meta, &results)?;
    }
    println!("wrote {}", out.display());
    Ok(code)
}

/// The whole-level views (AUD-BC1's bc1view): from above the level's middle, high from the south-west, low from the
/// north-east and middling from the south-east (yaw, pitch in degrees; distance in metres).
const WORLD_VIEWS: [(&str, f64, f64, f64); 3] = [
    ("high_sw", 225.0, 35.0, 350.0),
    ("low_ne", 45.0, 12.0, 120.0),
    ("mid_se", 135.0, 22.0, 220.0),
];

/// A world note's kind, for the counts in `results.json`.
fn note_kind(note: &str) -> &'static str {
    for k in [
        "no-mesh",
        "no-layout",
        "no-entry",
        "no-program",
        "layout-fallback",
        "bound-empty",
        "missing-texture",
        "dimension",
        "shader-set",
        "strip:",
        "water:",
        "patch shader",
        "terrain:",
        "post-process:",
        "placements:",
        "sky",
        "weather",
    ] {
        if note.contains(k) {
            return k;
        }
    }
    "other"
}

/// `world` (round RX-TOOLS-1, AUD-BC1's bc1view made a command): each level named, of any root (battlefield-opfor's
/// `engine\` and `modules\` levels included: `bc2_render::level::load`), drawn whole on Direct3D 11 - objects, group
/// members, terrain, strips, water, sky, the weather's light and DICE's post-process - from [`WORLD_VIEWS`];
/// `<out>/<lv>_<view>.png` and `results.json` (counts, notes by kind, per view the draws made, refused and the pixels
/// drawn). A draw the device refuses is recorded and left out; a level that does not load is recorded (exit 1).
fn world(a: &Args, root: &Path, levels: &[String], out: &Path) -> Result<i32, String> {
    if levels.is_empty() {
        return Err("world: name the levels".into());
    }
    let mut dev = bc2_render::d3d::Device::new(a.warp).map_err(|e| e.to_string())?;
    let (w, h) = (a.size.max(64), (a.size.max(64) * 9 / 16).max(36));
    let mut results: BTreeMap<String, Value> = BTreeMap::new();
    let mut code = 0;
    for lv in levels {
        let lv = lv.to_lowercase();
        let t0 = std::time::Instant::now();
        let mut world = match bc2_render::level::load(root, &lv) {
            Ok(x) => x,
            Err(e) => {
                println!("{lv}: LOAD FAILED {e}");
                results.insert(lv, json!({"error": e.to_string()}));
                code = 1;
                continue;
            }
        };
        let c = world.counts;
        let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
        for n in &world.notes {
            *kinds.entry(note_kind(n)).or_default() += 1;
        }
        // the target: the terrain's middle, else the objects' centroid
        let target = if let Some(t) = &world.terrain {
            let (x, z) = (
                f64::midpoint(f64::from(t.hf.min[0]), f64::from(t.hf.max[0])),
                f64::midpoint(f64::from(t.hf.min[2]), f64::from(t.hf.max[2])),
            );
            [x, t.hf.height(x, z), z]
        } else {
            let n = f64::from(u32::try_from(world.objects.len().max(1)).unwrap_or(u32::MAX));
            let s = world.objects.iter().fold([0.0; 3], |s, i| {
                [s[0] + i.world[3], s[1] + i.world[7], s[2] + i.world[11]]
            });
            s.map(|v| v / n)
        };
        println!(
            "{lv}: objects {} members {} meshes {} strips {} water {} terrain {} ({:.1} s)",
            c.objects,
            c.members,
            c.meshes,
            c.strips,
            c.water,
            if world.terrain.is_some() { "yes" } else { "NONE" },
            t0.elapsed().as_secs_f64()
        );
        let mut views = BTreeMap::new();
        for (tag, yaw, pitch, dist) in WORLD_VIEWS {
            let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
            let eye = [
                target[0] + dist * pitch.cos() * yaw.sin(),
                target[1] + dist * pitch.sin(),
                target[2] + dist * pitch.cos() * yaw.cos(),
            ];
            let cam = bc2_render::frame::Camera::look(
                eye,
                target,
                60f64.to_radians(),
                0.5,
                4000.0,
                f64::from(w) / f64::from(h),
            );
            let raw = world.raw().clone();
            let r = world
                .frame(&cam, target, [w, h], true)
                .and_then(|f| dev.render(&f, &world.textures, &raw));
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    println!("  {tag}: FAILED {e}");
                    views.insert(tag, json!({"error": e.to_string()}));
                    code = 1;
                    continue;
                }
            };
            let drawn = r.classes.iter().filter(|&&k| k > 0).count();
            let nan = r.hdr.iter().filter(|v| !v.is_finite()).count();
            let mut unique: Vec<&String> = r.refused.iter().collect();
            unique.sort();
            unique.dedup();
            println!(
                "  {tag}: {} draws, {} refused ({} unique), drawn {drawn} of {}, non-finite {nan}",
                r.draws,
                r.refused.len(),
                unique.len(),
                w * h
            );
            if r.ldr.is_empty() {
                views.insert(
                    tag,
                    json!({"draws": r.draws, "refused": r.refused.len(), "drawn": drawn,
                                         "note": "no post-process: no picture"}),
                );
            } else {
                qa::save_png(&out.join(format!("{lv}_{tag}.png")), w, h, &r.ldr).map_err(|e| e.to_string())?;
                views.insert(
                    tag,
                    json!({"draws": r.draws, "refused": r.refused.len(), "refused_unique": unique,
                                         "drawn": drawn, "non_finite": nan}),
                );
            }
        }
        results.insert(
            lv,
            json!({"counts": {"objects": c.objects, "members": c.members, "meshes": c.meshes,
                              "overridden": c.overridden, "strips": c.strips, "water": c.water},
                   "terrain": world.terrain.is_some(), "note_kinds": kinds, "notes": world.notes,
                   "views": views, "seconds": t0.elapsed().as_secs_f64()}),
        );
    }
    let meta = json!({"kind": "world", "api": "dx11", "size": [w, h], "root": root.display().to_string(),
                      "device": if a.warp { "Direct3D 11 (WARP)" } else { "Direct3D 11" }});
    write_results(out, &meta, &results)?;
    println!("wrote {}", out.display());
    Ok(code)
}

fn write_results(out: &Path, meta: &Value, results: &BTreeMap<String, Value>) -> Result<(), String> {
    let body = json!({"meta": meta, "results": results});
    let text = serde_json::to_string_pretty(&body).map_err(|e| e.to_string())?;
    std::fs::write(out.join("results.json"), text).map_err(|e| format!("results.json: {e}"))
}

/// Runs a native renderqa command line; its exit code (2 for a refused command line, as argparse's).
#[must_use]
pub fn run(argv: &[String]) -> i32 {
    let a = match parse(argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("renderqa: error: {e}");
            return 2;
        }
    };
    match run_args(&a) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("renderqa: error: {e}");
            1
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| (*x).to_owned()).collect()
    }

    // spec: RNDR-DX9-5 / PX3 (all render/patches/apicompare runs are drawn natively in Rust)
    #[test]
    fn native_renderqa_runs_without_python() {
        assert!(wants(&v(&["render", "m", "--api", "dx9"])));
        assert!(wants(&v(&["apicompare", "m"])));
        assert!(wants(&v(&["render", "m", "--db", "level:mp_005"])));
        let a = parse(&v(&[
            "apicompare",
            "a",
            "b",
            "--api=dx9",
            "--against",
            "dx10",
            "--at",
            "1.5,-2",
            "-o",
            "x",
        ]))
        .unwrap();
        assert_eq!(
            (a.command.as_str(), a.meshes.len(), a.against.as_str()),
            ("apicompare", 2, "dx10")
        );
        assert_eq!(a.at, Some((1.5, -2.0)));
        assert!(parse(&v(&["compare", "m", "--api", "dx9"])).is_err());
        // round RX-TOOLS-1: the whole-level view, on Direct3D 11 only
        assert!(wants(&v(&["world", "mp_005"])));
        let w = parse(&v(&["world", "sp_01_greenacres", "wake_island_s"])).unwrap();
        assert_eq!((w.api.as_str(), w.size, w.meshes.len()), ("dx11", 960, 2));
        assert!(parse(&v(&["world", "mp_005", "--api", "dx9"])).is_err());
        assert!(parse(&v(&["render", "m", "--api", "dx9", "--opaque"])).is_err());
    }
}
