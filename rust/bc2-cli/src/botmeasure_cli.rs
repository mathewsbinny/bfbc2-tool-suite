//! `bfbc2 botmeasure`: the bot navigation measurement gate (round BOT-MEAS1, [`bc2_navbuild::botmeasure`],
//! `spec/transforms/botmeasure.md`): a level's spawns routed to its objectives on path-data files, the figures kept
//! as a baseline, and a later run failed when it loses against it.
//!
//! ```text
//! bfbc2 botmeasure measure --name <level> (--config <config.json> | --xml <level.xml> | --level-dir <work\levels\lv>)
//!                          --mesh <label>=<pathdata.hpd> ... [--reference <label>] [--out <results.json>]
//! bfbc2 botmeasure run <plan.json> [--root <folder>] [--out <results.json>] [--baseline <baseline.json>]
//!                      [--require-all]
//! bfbc2 botmeasure gate <baseline.json> <results.json>
//! bfbc2 botmeasure fixture <folder>
//! ```
//!
//! `measure`: one level, its points from a stock-MP configuration, a prepared level XML or a level's work folder
//! (its first `<lv>.xml` under `pkg\levels\`, else `dist\levels\`), each `--mesh` measured; `--reference` names the
//! file the others get a parity column against (DICE's of the same world). `run`: every level of a plan (BOTM-GATE-1:
//! `{"about", "generator", "tolerance": {...}, "levels": [{"name", "points": {"config" | "level_xml" | "level_dir":
//! path}, "meshes": {label: path}, "reference", "builds": {label: {"generator", "build_seconds", "peak_ram_mb",
//! "output_bytes", "counts": {name: n}}}}]}`, paths relative to `--root`, else to the plan's folder; BOTM-GATE-3); a
//! level whose files are not there is skipped (with `--require-all` that fails the run); with `--baseline` the
//! results are gated against it. The results carry the plan's tolerance, generator and build records, so a run's
//! results are a baseline. `gate`: two results files. `fixture`:
//! writes the synthetic level the quick tier measures (BOTM-GATE-2): `synthetic.hpd`, `synthetic_cut.hpd` (two
//! areas apart), `synthetic_config.json`.
//!
//! Only reads the game's files; writes only `--out` and the fixture. Exit codes: 0 measured / passed; 1 a loss, a
//! file that does not read, or (with `--require-all`) a level skipped; 2 usage.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bc2_navbuild::botmeasure::{self, BuildStats, LevelReport, MeshMeasures, Points, Results, Tolerance};
use bc2_navbuild::navdata;
use serde_json::Value;

const USAGE: &str = "usage: bfbc2 botmeasure measure --name <level> (--config <config.json> | --xml <level.xml> | \
                     --level-dir <folder>)\n                           --mesh <label>=<pathdata.hpd> ... \
                     [--reference <label>] [--out <results.json>]\n       bfbc2 botmeasure run <plan.json> [--root \
                     <folder>] [--out <results.json>] [--baseline <baseline.json>] [--require-all]\n       bfbc2 \
                     botmeasure gate <baseline.json> <results.json>\n       bfbc2 botmeasure fixture <folder>\n\
                     The bot navigation gate: spawns routed to objectives on path data, against a stored baseline.\n";

fn usage(why: &str) -> ExitCode {
    if !why.is_empty() {
        eprintln!("bfbc2 botmeasure: {why}");
    }
    eprint!("{USAGE}");
    ExitCode::from(2)
}

fn failed(why: &str) -> ExitCode {
    eprintln!("bfbc2 botmeasure: {why}");
    ExitCode::from(1)
}

fn out(line: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{line}");
}

/// The command line.
pub fn main(args: &[String]) -> ExitCode {
    let Some((cmd, rest)) = args.split_first() else {
        return usage("");
    };
    let r = match cmd.as_str() {
        "measure" => measure_main(rest),
        "run" => run_main(rest),
        "gate" => gate_main(rest),
        "fixture" => fixture_main(rest),
        other => return usage(&format!("unknown command {other:?}")),
    };
    match r {
        Ok(code) => code,
        Err(Fail::Usage(why)) => usage(&why),
        Err(Fail::Failed(why)) => failed(&why),
    }
}

enum Fail {
    Usage(String),
    Failed(String),
}

fn to_value(r: &Results) -> Result<Value, Fail> {
    serde_json::to_value(r).map_err(|e| Fail::Failed(e.to_string()))
}

fn read_json(path: &Path) -> Result<Value, Fail> {
    let text = std::fs::read_to_string(path).map_err(|e| Fail::Failed(format!("{}: {e}", path.display())))?;
    serde_json::from_str(&text).map_err(|e| Fail::Failed(format!("{}: not JSON ({e})", path.display())))
}

fn write_json(path: &Path, v: &Value) -> Result<(), Fail> {
    let text = serde_json::to_string_pretty(v).map_err(|e| Fail::Failed(e.to_string()))? + "\n";
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| Fail::Failed(format!("{}: {e}", path.display())))
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// Where a level's points come from.
enum Source {
    Config(PathBuf),
    Xml(PathBuf),
    LevelDir(PathBuf),
}

impl Source {
    /// The file it reads (a level folder's XML once found), or `None` when it is not there.
    fn file(&self) -> Option<PathBuf> {
        match self {
            Self::Config(p) | Self::Xml(p) => p.is_file().then(|| p.clone()),
            Self::LevelDir(d) => botmeasure::level_xml(d),
        }
    }

    fn points(&self) -> Result<Points, Fail> {
        let what = match self {
            Self::Config(p) | Self::Xml(p) | Self::LevelDir(p) => p.display().to_string(),
        };
        let Some(f) = self.file() else {
            return Err(Fail::Failed(format!("{what}: no points file there")));
        };
        match self {
            Self::Config(_) => botmeasure::points_from_config(&read_json(&f)?, &file_name(&f)).map_err(Fail::Failed),
            Self::Xml(_) | Self::LevelDir(_) => {
                let data = std::fs::read(&f).map_err(|e| Fail::Failed(format!("{}: {e}", f.display())))?;
                Ok(botmeasure::points_from_level_xml(
                    &String::from_utf8_lossy(&data),
                    &file_name(&f),
                ))
            }
        }
    }
}

/// One file measured for the points: its figures with its label and digest.
fn measure_file(path: &Path, points: &Points) -> Result<MeshMeasures, Fail> {
    let data = std::fs::read(path).map_err(|e| Fail::Failed(format!("{}: {e}", path.display())))?;
    let nav = navdata::load(path, None).map_err(|e| Fail::Failed(e.to_string()))?;
    let mut m = botmeasure::measure(&nav, points);
    m.file = botmeasure::file_label(path);
    m.sha1 = botmeasure::sha1_16(&data);
    Ok(m)
}

/// One level: points and files to a report.
fn measure_level(source: &Source, meshes: &[(String, PathBuf)], reference: Option<&str>) -> Result<LevelReport, Fail> {
    let points = source.points()?;
    let mut measured = Vec::with_capacity(meshes.len());
    for (label, path) in meshes {
        measured.push((label.clone(), measure_file(path, &points)?));
    }
    Ok(botmeasure::level_report(&points, measured, reference))
}

fn print_level(name: &str, rep: &LevelReport) {
    for l in botmeasure::summary_lines(name, rep) {
        out(&l);
    }
}

fn measure_main(args: &[String]) -> Result<ExitCode, Fail> {
    let (mut name, mut source, mut reference, mut out_path) = (None, None, None, None);
    let mut meshes = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || {
            it.next()
                .cloned()
                .ok_or_else(|| Fail::Usage(format!("{a} needs a value")))
        };
        match a.as_str() {
            "--name" => name = Some(val()?),
            "--config" => source = Some(Source::Config(val()?.into())),
            "--xml" => source = Some(Source::Xml(val()?.into())),
            "--level-dir" => source = Some(Source::LevelDir(val()?.into())),
            "--reference" => reference = Some(val()?),
            "--out" => out_path = Some(PathBuf::from(val()?)),
            "--mesh" => {
                let v = val()?;
                let Some((label, path)) = v.split_once('=') else {
                    return Err(Fail::Usage(format!("--mesh {v}: <label>=<pathdata.hpd>")));
                };
                meshes.push((label.to_owned(), PathBuf::from(path)));
            }
            other => return Err(Fail::Usage(format!("unknown argument {other:?}"))),
        }
    }
    let name = name.ok_or_else(|| Fail::Usage("--name is required".into()))?;
    let source = source.ok_or_else(|| Fail::Usage("--config, --xml or --level-dir is required".into()))?;
    if meshes.is_empty() {
        return Err(Fail::Usage("at least one --mesh".into()));
    }
    if let Some(r) = &reference
        && !meshes.iter().any(|(l, _)| l == r)
    {
        return Err(Fail::Usage(format!("--reference {r}: no --mesh of that label")));
    }
    let rep = measure_level(&source, &meshes, reference.as_deref())?;
    print_level(&name, &rep);
    if let Some(p) = out_path {
        let mut res = Results::default();
        res.levels.insert(name, rep);
        write_json(&p, &to_value(&res)?)?;
    }
    Ok(ExitCode::SUCCESS)
}

/// A plan's level.
struct PlanLevel {
    name: String,
    source: Source,
    meshes: Vec<(String, PathBuf)>,
    reference: Option<String>,
    /// BOTM-GATE-3: per mesh label its build record, copied into the results.
    builds: BTreeMap<String, BuildStats>,
}

fn plan_levels(plan: &Value, root: &Path) -> Result<Vec<PlanLevel>, Fail> {
    let bad = |why: String| Fail::Failed(format!("the plan: {why}"));
    let levels = plan
        .get("levels")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("no \"levels\" list".into()))?;
    let mut out = Vec::with_capacity(levels.len());
    for (k, l) in levels.iter().enumerate() {
        let name = l
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| bad(format!("level {k} has no name")))?
            .to_owned();
        let p = l.get("points").ok_or_else(|| bad(format!("{name}: no \"points\"")))?;
        let path_of = |key: &str| p.get(key).and_then(Value::as_str).map(|s| root.join(s));
        let source = if let Some(f) = path_of("config") {
            Source::Config(f)
        } else if let Some(f) = path_of("level_xml") {
            Source::Xml(f)
        } else if let Some(d) = path_of("level_dir") {
            Source::LevelDir(d)
        } else {
            return Err(bad(format!(
                "{name}: points need \"config\", \"level_xml\" or \"level_dir\""
            )));
        };
        let meshes: Vec<(String, PathBuf)> = l
            .get("meshes")
            .and_then(Value::as_object)
            .ok_or_else(|| bad(format!("{name}: no \"meshes\"")))?
            .iter()
            .map(|(label, v)| {
                v.as_str()
                    .map(|s| (label.clone(), root.join(s)))
                    .ok_or_else(|| bad(format!("{name}: mesh {label} is not a path")))
            })
            .collect::<Result<_, _>>()?;
        let reference = l.get("reference").and_then(Value::as_str).map(str::to_owned);
        if let Some(r) = &reference
            && !meshes.iter().any(|(m, _)| m == r)
        {
            return Err(bad(format!("{name}: reference {r} is not one of its meshes")));
        }
        let builds: BTreeMap<String, BuildStats> = match l.get("builds") {
            Some(b) => serde_json::from_value(b.clone()).map_err(|e| bad(format!("{name}: builds: {e}")))?,
            None => BTreeMap::new(),
        };
        if let Some(label) = builds.keys().find(|b| !meshes.iter().any(|(m, _)| m == *b)) {
            return Err(bad(format!("{name}: build {label} is not one of its meshes")));
        }
        out.push(PlanLevel {
            name,
            source,
            meshes,
            reference,
            builds,
        });
    }
    Ok(out)
}

fn read_results(path: &Path) -> Result<Results, Fail> {
    let v = read_json(path)?;
    let r: Results = serde_json::from_value(v)
        .map_err(|e| Fail::Failed(format!("{}: not botmeasure results ({e})", path.display())))?;
    if r.format != botmeasure::FORMAT || r.version != botmeasure::VERSION {
        return Err(Fail::Failed(format!(
            "{}: format {} version {}, not {} version {}",
            path.display(),
            r.format,
            r.version,
            botmeasure::FORMAT,
            botmeasure::VERSION
        )));
    }
    Ok(r)
}

/// The gate's lines; whether it passed.
fn report_gate(baseline: &Results, current: &Results) -> bool {
    let tol = baseline.tolerance.unwrap_or_default();
    let g = botmeasure::gate(baseline, current, &tol);
    for m in &g.missing {
        out(&format!("not measured: {m}"));
    }
    for l in &g.losses {
        out(&format!("LOSS {l}"));
    }
    out(&format!(
        "gate: {} files compared, {} losses, {} not measured: {}",
        g.compared,
        g.losses.len(),
        g.missing.len(),
        if g.losses.is_empty() { "passed" } else { "FAILED" }
    ));
    g.losses.is_empty()
}

fn run_main(args: &[String]) -> Result<ExitCode, Fail> {
    let (mut plan_path, mut root, mut out_path, mut baseline, mut require_all) = (None, None, None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || {
            it.next()
                .cloned()
                .ok_or_else(|| Fail::Usage(format!("{a} needs a value")))
        };
        match a.as_str() {
            "--root" => root = Some(PathBuf::from(val()?)),
            "--out" => out_path = Some(PathBuf::from(val()?)),
            "--baseline" => baseline = Some(PathBuf::from(val()?)),
            "--require-all" => require_all = true,
            s if !s.starts_with("--") && plan_path.is_none() => plan_path = Some(PathBuf::from(s)),
            other => return Err(Fail::Usage(format!("unknown argument {other:?}"))),
        }
    }
    let plan_path = plan_path.ok_or_else(|| Fail::Usage("the plan is required".into()))?;
    let plan = read_json(&plan_path)?;
    let root = root.unwrap_or_else(|| plan_path.parent().map_or_else(PathBuf::new, Path::to_path_buf));
    let tolerance: Option<Tolerance> = match plan.get("tolerance") {
        Some(t) => {
            Some(serde_json::from_value(t.clone()).map_err(|e| Fail::Failed(format!("the plan's tolerance: {e}")))?)
        }
        None => None,
    };
    let levels = plan_levels(&plan, &root)?;
    let text = |k: &str| plan.get(k).and_then(Value::as_str).map(str::to_owned);
    let mut res = Results {
        tolerance,
        generator: text("generator"),
        about: text("about"),
        ..Results::default()
    };
    let mut skipped = 0usize;
    for l in &levels {
        let missing: Vec<String> = std::iter::once(l.source.file().is_none().then(|| "its points".to_owned()))
            .chain(
                l.meshes
                    .iter()
                    .map(|(label, p)| (!p.is_file()).then(|| format!("mesh {label}"))),
            )
            .flatten()
            .collect();
        if !missing.is_empty() {
            out(&format!("skipped {}: {} not there", l.name, missing.join(", ")));
            skipped += 1;
            continue;
        }
        let mut rep = measure_level(&l.source, &l.meshes, l.reference.as_deref())?;
        for (label, b) in &l.builds {
            if let Some(m) = rep.mesh.get_mut(label) {
                m.build = Some(b.clone());
            }
        }
        print_level(&l.name, &rep);
        res.levels.insert(l.name.clone(), rep);
    }
    if let Some(p) = &out_path {
        write_json(p, &to_value(&res)?)?;
    }
    out(&format!("{} levels measured, {skipped} skipped", res.levels.len()));
    if res.levels.is_empty() {
        out("skipped: no level of the plan has its files on this PC");
        return Ok(if require_all {
            ExitCode::from(1)
        } else {
            ExitCode::SUCCESS
        });
    }
    let mut ok = !(require_all && skipped > 0);
    if let Some(b) = &baseline {
        let base = read_results(b)?;
        // levels this run skipped are not compared (they are environment, not a loss), unless all were required
        let mut base_here = base.clone();
        if !require_all {
            base_here.levels.retain(|k, _| res.levels.contains_key(k));
        }
        ok &= report_gate(&base_here, &res);
    }
    Ok(if ok { ExitCode::SUCCESS } else { ExitCode::from(1) })
}

fn gate_main(args: &[String]) -> Result<ExitCode, Fail> {
    let [b, c] = args else {
        return Err(Fail::Usage("gate needs <baseline.json> <results.json>".into()));
    };
    let (base, cur) = (read_results(Path::new(b))?, read_results(Path::new(c))?);
    Ok(if report_gate(&base, &cur) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn fixture_main(args: &[String]) -> Result<ExitCode, Fail> {
    let [dir] = args else {
        return Err(Fail::Usage("fixture needs <folder>".into()));
    };
    let dir = Path::new(dir);
    std::fs::create_dir_all(dir).map_err(|e| Fail::Failed(format!("{}: {e}", dir.display())))?;
    let synth = botmeasure::synthetic::pathdata(false).map_err(Fail::Failed)?;
    let cut = botmeasure::synthetic::pathdata(true).map_err(Fail::Failed)?;
    for (name, data) in [("synthetic.hpd", synth), ("synthetic_cut.hpd", cut)] {
        let p = dir.join(name);
        std::fs::write(&p, data).map_err(|e| Fail::Failed(format!("{}: {e}", p.display())))?;
    }
    write_json(&dir.join("synthetic_config.json"), &botmeasure::synthetic::config())?;
    out(&format!(
        "wrote synthetic.hpd, synthetic_cut.hpd, synthetic_config.json in {}",
        dir.display()
    ));
    Ok(ExitCode::SUCCESS)
}
