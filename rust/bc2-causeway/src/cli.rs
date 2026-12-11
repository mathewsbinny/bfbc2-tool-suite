//! The command line (`bc2-causeway`, run by `bc2tools causeway`):
//!
//! ```text
//! scene <level> [--out <file.cwscene>] [--extent core|full] [--margin <m>] [--root <folder>]
//!     the level's source scene (default: <level>.cwscene in the current folder)
//! bake <level> [--out <file.cwnav>] [--threads <n>] [--extent ..] [--margin ..] [--root ..]
//!     the scene, then causeway-build's bake (CW1: the rasterised tile cache) beside it
//! batch [--levels a,b,..] [--out-dir <folder>] [--bake] [--threads <n>] [--report <file.json>]
//!       [--expect <navmp1_baseline.json>] [--extent ..] [--margin ..] [--root ..]
//!     every prepared level (or the ones named): counts and timings; scenes (and bakes) written only with --out-dir
//! measure <plan.json> [--root <folder>] [--bakes <folder>] [--out <results.json>] [--detail <routes.json>]
//!         [--baseline <baseline.json>] [--tactical-out <file>] [--tactical-baseline <file>] [--about <text>]
//!     the bot navigation gate on causeway's infantry layer (round CW14, [`crate::measure`]): each plan level's
//!     spawns routed to its objectives on its `.cwnav` (and on NavKit's / DICE's files beside it), results in
//!     BOTM-GATE-3's format; with --baseline gated one way (exit 1 on a loss). The plan's points and meshes are
//!     relative to --root (default: the plan's folder), its `.cwnav` files to --bakes (default: --root);
//!     --tactical-out writes the tactical counts per level, --tactical-baseline gates them (objectives with two
//!     lanes and with a sniper perch may not fall)
//! ```
//!
//! `--root` (round BFO-DATA4; `--opfor`, its old name, still taken) names the root the level was prepared from (`bfbc2 prepare_level`: battlefield-opfor's levels in the
//! data root's prepared levels, a legacy folder's `work\levels\<lv>`); default `BFO_ROOT`, `OPFOR_ROOT`, else
//! `battlefield-opfor` beside one of the current folder's parents (round BFO-DATA1). Nothing is written there.

use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{Value, json};

use crate::level::{Source, prepared_levels, read_level};
use crate::scene::{Counts, Extent, Options, build_scene};

/// Usage text.
pub const USAGE: &str = "usage: bc2-causeway scene <level> [--out <file>] [--extent core|full] [--margin <m>] [--root <folder>]\n       \
     bc2-causeway bake <level> [--out <file.cwnav>] [--threads <n>] [--extent ..] [--margin ..] [--root ..]\n       \
     bc2-causeway batch [--levels a,b] [--out-dir <folder>] [--bake] [--threads <n>] [--report <file.json>] \
     [--expect <baseline.json>] [--extent ..] [--margin ..] [--root ..]\n       \
     bc2-causeway measure <plan.json> [--root <folder>] [--bakes <folder>] [--out <results.json>] \
     [--detail <routes.json>] [--baseline <results.json>] [--tactical-out <file>] [--tactical-baseline <file>] \
     [--about <text>]\n";

struct Args {
    pos: Vec<String>,
    opts: Vec<(String, Option<String>)>,
}

const SWITCHES: &[&str] = &["--bake"];

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args {
        pos: Vec::new(),
        opts: Vec::new(),
    };
    let mut it = args.iter();
    while let Some(x) = it.next() {
        if let Some(name) = x.strip_prefix("--") {
            if SWITCHES.contains(&x.as_str()) {
                a.opts.push((name.to_owned(), None));
            } else {
                let v = it.next().ok_or_else(|| format!("{x} needs a value"))?;
                a.opts.push((name.to_owned(), Some(v.clone())));
            }
        } else {
            a.pos.push(x.clone());
        }
    }
    Ok(a)
}

impl Args {
    fn get(&self, k: &str) -> Option<&str> {
        self.opts
            .iter()
            .rev()
            .find(|(n, _)| n == k)
            .and_then(|(_, v)| v.as_deref())
    }
    fn has(&self, k: &str) -> bool {
        self.opts.iter().any(|(n, _)| n == k)
    }
    fn options(&self) -> Result<Options, String> {
        let extent = match self.get("extent").unwrap_or("core") {
            "core" => Extent::Core,
            "full" => Extent::Full,
            e => return Err(format!("--extent {e}: core or full")),
        };
        let margin = self
            .get("margin")
            .map_or(Ok(250.0), str::parse::<f64>)
            .map_err(|e| format!("--margin: {e}"))?;
        Ok(Options { extent, margin })
    }
    fn threads(&self) -> Result<usize, String> {
        self.get("threads")
            .map_or(Ok(4), str::parse::<usize>)
            .map_err(|e| format!("--threads: {e}"))
    }
}

/// The root the levels were prepared from (round BFO-DATA1): `--root` (or its old name `--opfor`) (battlefield-opfor, a game install or a
/// legacy folder), else `BFO_ROOT`, `OPFOR_ROOT`, else `battlefield-opfor` beside the current folder or one of its
/// parents ([`bc2_gamefs::game::find_opfor`]). The legacy `project-opfor-bfbc2` is never discovered.
fn opfor(a: &Args) -> Result<PathBuf, String> {
    if let Some(p) = a.get("root").or_else(|| a.get("opfor")) {
        return Ok(PathBuf::from(p));
    }
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    bc2_gamefs::game::find_opfor(None, true, bc2_gamefs::game::Beside::Above(&[cwd.as_path()]))
        .map_err(|e| e.to_string())
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(d) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// One level's run: the scene (and bake), its counts and timings.
#[derive(Debug, Clone)]
pub struct Run {
    /// Level.
    pub level: String,
    /// Counts.
    pub counts: Counts,
    /// Scene bytes.
    pub scene_bytes: usize,
    /// Read the level, seconds.
    pub read_s: f64,
    /// Build the scene and its bytes, seconds.
    pub scene_s: f64,
    /// Bake, seconds (0 when not baked).
    pub bake_s: f64,
    /// Baked bytes and causeway-build's report line.
    pub bake: Option<(usize, String)>,
    /// What the reader noted.
    pub notes: Vec<String>,
    /// Level-wide figures over every object (CW0's measures).
    pub level_stats: Value,
}

/// CW0's level-wide measures (every object, all bodies, the whole level): what `tests/real.rs` compares.
#[must_use]
pub fn level_stats(lv: &crate::level::Level) -> Value {
    use std::collections::BTreeMap;
    let (mut all, mut hc_intact, mut later) = (0usize, 0usize, 0usize);
    let mut dest_bps = std::collections::BTreeSet::new();
    let (mut inst, mut parts, mut ruins) = (0usize, 0usize, 0usize);
    let mut hist: BTreeMap<usize, usize> = BTreeMap::new();
    for o in &lv.objects {
        let Some(bp) = lv.blueprints.get(&o.bp) else { continue };
        for p in &bp.pieces {
            let n = p.tris.len();
            all += n;
            let gone = p.part.is_some_and(|(_, s)| s > 0);
            if gone {
                later += n;
            } else if crate::level::BODIES.contains(&p.body) {
                hc_intact += n;
            }
        }
        if bp.destructible() {
            dest_bps.insert(o.bp.as_str());
            inst += 1;
            parts += bp.parts.len();
            if bp.ruin.is_some() {
                ruins += 1;
            }
            for p in &bp.parts {
                *hist.entry(p.states.len()).or_default() += 1;
            }
        }
    }
    let refused = lv.blueprints.values().filter(|b| b.refused).count();
    let missing = lv.blueprints.values().filter(|b| b.no_collision).count();
    json!({
        "placed_objects": lv.placed_count,
        "group_members": lv.objects.len() - lv.placed_count,
        "collision_tris_all": all,
        "ai_bodies_intact_tris": hc_intact,
        "later_state_tris": later,
        "destructible_blueprints": dest_bps.len(),
        "destructible_instances": inst,
        "parts": parts,
        "ruin_instances": ruins,
        "states_per_part": hist.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>(),
        "ladders": lv.ladders.len(),
        "terrain_size": lv.terrain.as_ref().map(|h| h.size),
        "water_triangles": lv.water.as_ref().map_or(0, |w| w.triangles.len()),
        "vehicle_spawners": lv.spawners.len(),
        "vehicle_blueprints_found": lv.vehicles.values().filter(|v| v.found).count(),
        "vehicle_blueprints": lv.vehicles.len(),
        "blueprints_refused": refused,
        "blueprints_without_collision": missing,
        "object_refs_from_partition": lv.refs_from_partition,
    })
}

/// Read a level, build its scene, write it (with `out`), bake it (with `bake`).
///
/// # Errors
/// The level not prepared or damaged, a file not written, the bake refusing the scene.
pub fn run_level(
    opfor: &Path,
    level: &str,
    opts: &Options,
    out: Option<&Path>,
    bake: Option<(&Path, usize)>,
) -> Result<Run, String> {
    let t0 = Instant::now();
    let src = Source::open(opfor, level).map_err(|e| e.to_string())?;
    let lv = read_level(&src).map_err(|e| e.to_string())?;
    let read_s = t0.elapsed().as_secs_f64();
    let t1 = Instant::now();
    let (scene, counts) = build_scene(&lv, opts);
    let bytes = scene.to_bytes();
    drop(scene);
    let scene_s = t1.elapsed().as_secs_f64();
    if let Some(p) = out {
        write(p, &bytes)?;
    }
    let mut run = Run {
        level: lv.name.clone(),
        counts,
        scene_bytes: bytes.len(),
        read_s,
        scene_s,
        bake_s: 0.0,
        bake: None,
        notes: lv.notes.clone(),
        level_stats: level_stats(&lv),
    };
    drop(lv);
    if let Some((nav_path, threads)) = bake {
        let t2 = Instant::now();
        let (nav, report) = causeway_build::bake(&bytes, causeway_build::BakeOptions { threads })
            .map_err(|e| format!("{level}: bake: {e}"))?;
        run.bake_s = t2.elapsed().as_secs_f64();
        // the gate (round CONC-ALL): every bake carries the concealment layer, empty with its reason when the level
        // has no ground cover; a bake without it is never written
        let v = causeway_format::NavView::open(&nav).map_err(|e| format!("{level}: bake: {e}"))?;
        if let Some(why) = v.stale_reason() {
            return Err(format!("{level}: bake: {why}"));
        }
        drop(v);
        write(nav_path, &nav)?;
        run.bake = Some((nav.len(), report.line()));
    }
    Ok(run)
}

fn run_json(r: &Run) -> Value {
    json!({
        "level": r.level,
        "counts": r.counts.line(),
        "scene_bytes": r.scene_bytes,
        "read_s": (r.read_s * 100.0).round() / 100.0,
        "scene_s": (r.scene_s * 100.0).round() / 100.0,
        "bake_s": (r.bake_s * 100.0).round() / 100.0,
        "bake": r.bake.as_ref().map(|(n, l)| json!({"bytes": n, "report": l})),
        "water_dm_m2": r.counts.water,
        "pieces_volume_pos_neg": [r.counts.winding.0, r.counts.winding.1],
        "ground_cover": {"types": r.counts.ground_types, "cells": r.counts.ground_cells,
            "tall_cells": r.counts.ground_tall_cells, "none": (!r.counts.ground_none.is_empty()).then_some(&r.counts.ground_none)},
        "notes": r.notes,
        "level_stats": r.level_stats,
    })
}

/// Run the command line; the exit code.
#[must_use]
#[allow(clippy::print_stdout, clippy::print_stderr, reason = "a command line")]
pub fn main(args: &[String]) -> i32 {
    match run(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("bc2-causeway: {e}");
            if e.starts_with("usage") { 2 } else { 1 }
        }
    }
}

#[allow(clippy::print_stdout, reason = "a command line")]
fn run(args: &[String]) -> Result<(), String> {
    let (cmd, rest) = args.split_first().ok_or_else(|| USAGE.to_owned())?;
    let a = parse(rest)?;
    let opts = a.options()?;
    match cmd.as_str() {
        "scene" | "bake" => {
            let level = a.pos.first().ok_or_else(|| USAGE.to_owned())?.to_lowercase();
            let root = opfor(&a)?;
            let (scene_out, nav_out) = if cmd == "scene" {
                (
                    PathBuf::from(a.get("out").map_or_else(|| format!("{level}.cwscene"), str::to_owned)),
                    None,
                )
            } else {
                let nav = PathBuf::from(a.get("out").map_or_else(|| format!("{level}.cwnav"), str::to_owned));
                (nav.with_extension("cwscene"), Some(nav))
            };
            let threads = a.threads()?;
            let r = run_level(
                &root,
                &level,
                &opts,
                Some(&scene_out),
                nav_out.as_deref().map(|p| (p, threads)),
            )?;
            println!(
                "{}: {} bytes ({}), read {:.2} s, scene {:.2} s",
                scene_out.display(),
                r.scene_bytes,
                r.counts.line(),
                r.read_s,
                r.scene_s
            );
            if let (Some(p), Some((n, line))) = (&nav_out, &r.bake) {
                println!("{}: {n} bytes ({line}), bake {:.2} s", p.display(), r.bake_s);
            }
            if r.counts.ground_none.is_empty() {
                println!(
                    "  ground cover: types={} cells={} tall_cells={}",
                    r.counts.ground_types, r.counts.ground_cells, r.counts.ground_tall_cells
                );
            } else {
                println!("  ground cover: none: {}", r.counts.ground_none);
            }
            if !r.counts.ground_sources.is_empty() {
                println!("  ground cover from: {}", r.counts.ground_sources);
            }
            for n in &r.notes {
                println!("  note: {n}");
            }
            Ok(())
        }
        "batch" => batch(&a, &opts),
        "measure" => measure(&a),
        _ => Err(USAGE.to_owned()),
    }
}

#[allow(clippy::print_stdout, reason = "a command line")]
fn batch(a: &Args, opts: &Options) -> Result<(), String> {
    let root = opfor(a)?;
    let prepared = prepared_levels(&root);
    let levels: Vec<String> = match a.get("levels") {
        Some(l) => l
            .split(',')
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
        None => prepared.clone(),
    };
    let out_dir = a.get("out-dir").map(PathBuf::from);
    let bake = a.has("bake");
    if bake && out_dir.is_none() {
        return Err("--bake needs --out-dir".into());
    }
    let threads = a.threads()?;
    let t0 = Instant::now();
    let mut rows = Vec::new();
    let mut failed = Vec::new();
    for lv in &levels {
        let scene_out = out_dir.as_ref().map(|d| d.join(format!("{lv}.cwscene")));
        let nav_out = out_dir.as_ref().filter(|_| bake).map(|d| d.join(format!("{lv}.cwnav")));
        match run_level(
            &root,
            lv,
            opts,
            scene_out.as_deref(),
            nav_out.as_deref().map(|p| (p, threads)),
        ) {
            Ok(r) => {
                println!(
                    "{lv}: read {:.2} s, scene {:.2} s{}, {} bytes; {}",
                    r.read_s,
                    r.scene_s,
                    if bake {
                        format!(", bake {:.2} s", r.bake_s)
                    } else {
                        String::new()
                    },
                    r.scene_bytes,
                    r.counts.line()
                );
                rows.push(run_json(&r));
            }
            Err(e) => {
                println!("{lv}: FAILED {e}");
                failed.push(json!({"level": lv, "error": e}));
            }
        }
    }
    // the levels an expectation list names that are not prepared here
    let mut not_prepared = Vec::new();
    if let Some(p) = a.get("expect") {
        let v: Value = serde_json::from_slice(&std::fs::read(p).map_err(|e| format!("{p}: {e}"))?)
            .map_err(|e| format!("{p}: {e}"))?;
        if let Some(m) = v.get("levels").and_then(Value::as_object) {
            for k in m.keys() {
                if !prepared.iter().any(|x| x == k) {
                    not_prepared.push(k.clone());
                }
            }
        }
    }
    let report = json!({
        "tool": crate::scene::ADAPTER,
        "extent": format!("{:?}", opts.extent).to_lowercase(),
        "margin_m": opts.margin,
        "threads": threads,
        "levels_run": rows.len(),
        "levels_failed": failed,
        "total_s": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        "expected_but_not_prepared": not_prepared,
        "levels": rows,
    });
    if let Some(p) = a.get("report") {
        write(
            Path::new(p),
            serde_json::to_string_pretty(&report)
                .map_err(|e| e.to_string())?
                .as_bytes(),
        )?;
    }
    println!(
        "{} levels in {:.1} s, {} failed{}",
        levels.len() - failed_len(&report),
        t0.elapsed().as_secs_f64(),
        failed_len(&report),
        if not_prepared.is_empty() {
            String::new()
        } else {
            format!("; {} expected levels not prepared", not_prepared.len())
        }
    );
    Ok(())
}

/// `measure`: a plan's levels on causeway (and the other files named), the results, the gate. A loss is an error
/// (exit code 1) after the results are written.
#[allow(clippy::print_stdout, reason = "a command line")]
fn measure(a: &Args) -> Result<(), String> {
    use bc2_navbuild::botmeasure::{self, Results, Tolerance};
    let plan_path = PathBuf::from(a.pos.first().ok_or_else(|| USAGE.to_owned())?);
    let plan: Value =
        serde_json::from_slice(&std::fs::read(&plan_path).map_err(|e| format!("{}: {e}", plan_path.display()))?)
            .map_err(|e| format!("{}: {e}", plan_path.display()))?;
    let base = a.get("root").map_or_else(
        || plan_path.parent().map_or_else(PathBuf::new, Path::to_path_buf),
        PathBuf::from,
    );
    let bakes = a.get("bakes").map_or_else(|| base.clone(), PathBuf::from);
    let levels = crate::measure::read_plan(&plan, &base, &bakes)?;
    let mut results = Results {
        about: a
            .get("about")
            .map(str::to_owned)
            .or_else(|| plan.get("about").and_then(Value::as_str).map(str::to_owned)),
        generator: plan.get("generator").and_then(Value::as_str).map(str::to_owned),
        tolerance: Some(Tolerance::default()),
        ..Results::default()
    };
    let mut details = serde_json::Map::new();
    let mut skipped = Vec::new();
    for l in &levels {
        let t = Instant::now();
        if l.cwnav.as_ref().is_some_and(|p| !p.is_file()) {
            println!("{}: skipped, no .cwnav", l.name);
            skipped.push(l.name.clone());
            continue;
        }
        let (rep, detail) = crate::measure::measure_level(l)?;
        for line in botmeasure::summary_lines(&l.name, &rep) {
            println!("{line}");
        }
        println!("  ({:.1} s)", t.elapsed().as_secs_f64());
        let points = crate::measure::plan_points(l)?;
        let tact = match &l.cwnav {
            Some(p) => {
                let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
                crate::measure::tactical_summary(&b)?
            }
            None => Value::Null,
        };
        if let Some(o) = tact.get("objectives") {
            println!(
                "  tactical: {o} objectives, {} with >= 2 lanes from a spawn group, {} with a sniper perch within 150 m",
                tact["objectives_with_2_lanes"], tact["objectives_with_sniper_perch"]
            );
        }
        details.insert(
            l.name.clone(),
            json!({"failed_routes": crate::measure::detail_json(&points, &detail), "tactical": tact}),
        );
        results.levels.insert(l.name.clone(), rep);
    }
    let text = serde_json::to_string_pretty(&results).map_err(|e| e.to_string())?;
    if let Some(p) = a.get("out") {
        write(Path::new(p), text.as_bytes())?;
    }
    if let Some(p) = a.get("tactical-out") {
        let v = crate::measure::tactical_counts(&details);
        write(
            Path::new(p),
            serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?.as_bytes(),
        )?;
    }
    let mut tact_losses = 0usize;
    if let Some(p) = a.get("tactical-baseline") {
        let b: Value = serde_json::from_slice(&std::fs::read(p).map_err(|e| format!("{p}: {e}"))?)
            .map_err(|e| format!("{p}: {e}"))?;
        let (losses, missing) = crate::measure::tactical_gate(&b, &details);
        for l in &losses {
            println!("LOSS tactical {l}");
        }
        for m in &missing {
            println!("missing tactical: {m}");
        }
        println!("tactical gate: {} losses, {} missing", losses.len(), missing.len());
        tact_losses = losses.len();
    }
    if let Some(p) = a.get("detail") {
        let v = Value::Object(details);
        write(
            Path::new(p),
            serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?.as_bytes(),
        )?;
    }
    if let Some(p) = a.get("baseline") {
        let b: Results = serde_json::from_slice(&std::fs::read(p).map_err(|e| format!("{p}: {e}"))?)
            .map_err(|e| format!("{p}: {e}"))?;
        let tol = b.tolerance.unwrap_or_default();
        let g = botmeasure::gate(&b, &results, &tol);
        for l in &g.losses {
            println!("LOSS {l}");
        }
        for m in &g.missing {
            println!("missing: {m}");
        }
        println!(
            "gate: {} compared, {} losses, {} missing",
            g.compared,
            g.losses.len(),
            g.missing.len()
        );
        if !g.losses.is_empty() {
            return Err(format!("{} losses against {p}", g.losses.len()));
        }
    }
    if tact_losses > 0 {
        return Err(format!("{tact_losses} tactical losses"));
    }
    if !skipped.is_empty() {
        println!("skipped (no .cwnav): {}", skipped.join(", "));
    }
    Ok(())
}

fn failed_len(r: &Value) -> usize {
    r.get("levels_failed").and_then(Value::as_array).map_or(0, Vec::len)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let a = parse(&[
            "mp_005".into(),
            "--extent".into(),
            "full".into(),
            "--bake".into(),
            "--threads".into(),
            "2".into(),
        ])
        .unwrap();
        assert_eq!(a.pos, ["mp_005"]);
        assert!(a.has("bake"));
        assert_eq!(a.threads().unwrap(), 2);
        assert_eq!(a.options().unwrap().extent, Extent::Full);
        assert!(parse(&["--out".into()]).is_err());
        let b = parse(&["--extent".into(), "half".into()]).unwrap();
        assert!(b.options().is_err());
    }

    #[test]
    fn unknown_command_is_usage() {
        assert_eq!(main(&["frobnicate".into()]), 2);
        assert_eq!(main(&[]), 2);
    }
}
