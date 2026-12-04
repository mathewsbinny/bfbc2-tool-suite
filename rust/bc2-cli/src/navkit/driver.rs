//! `navkit.py`'s command line (`main`: levels, prepare, compare, check, install, restore; the rest handed to the
//! Python) and `prepare_level.py` (the editor's prepare: NavKit's prepare and the terrain unpack, its progress as
//! `@step` / `@log` / `@error` / `@done` lines flushed as they come).

use std::path::Path;

use bc2_gamefs::ledger::{self as gameledger, Ledger, Legacy};
use regex::Regex;

use super::navcompare;
use super::prepare::{heightfield_of, prepare};
use super::project::{BACKUP_SUFFIX, Log, NEW_SUFFIX, Print, Project, suite};
use super::{navkit_error, py_float, splitlines, strip};
use crate::pyfmt::{self, str_repr};
use crate::pyjson::{self, Value};
use crate::pyos::{self, join, join2};
use crate::pyproc::{Fail, Py, PyErr, PyResult};

fn index_error() -> Fail {
    Fail::Err(PyErr::new("IndexError", "list index out of range"))
}

use bc2_gamefs::liveness::game_running;

fn traversal_path(folder: &str, lv: &str) -> PyResult<String> {
    join2(folder, &format!("{lv}.traversal.json"))
}

/// `levels(pr)`.
fn levels(py: &mut Py, pr: &Project) -> PyResult<()> {
    py.print("level        AI path data   NavKit")?;
    for (lv, _) in pr.level_dirs()? {
        let ai = if pr.dice_pathdata(&lv)?.is_some() {
            "yes (samplable)"
        } else {
            "no"
        };
        let mut done = Vec::new();
        if pyos::isfile(&join(&pr.work, &["navkit", &lv, "navkit.json"])?) {
            done.push("prepared");
        }
        if pyos::isfile(&join(&pr.work, &["navkit", &lv, "pathdata.hpd"])?) {
            done.push("built");
        }
        if installed(pr, &lv)? {
            done.push("INSTALLED");
        }
        py.print(&format!("{lv:<12} {ai:<14} {}", done.join(", ")))?;
    }
    Ok(())
}

/// The owner NavKit installs a level's path data as, in the game copy's install ledger.
pub(crate) fn owner(lv: &str) -> String {
    format!("navkit:{}", lv.to_lowercase())
}

fn ledger_fail(e: &gameledger::LedgerError) -> Fail {
    navkit_error(e.to_string())
}

/// The game-relative path of a game file.
fn game_rel(pr: &Project, p: &str) -> PyResult<String> {
    Ok(pyos::relpath(p, &pr.game)?.replace('\\', "/"))
}

/// `installed(pr, lv)`: NavKit's install of the level is in the game copy's install ledger, or its markers from
/// before the ledger are beside the path data.
fn installed(pr: &Project, lv: &str) -> PyResult<bool> {
    let pd = pr.pathdata(lv)?;
    if pyos::isfile(&format!("{pd}{BACKUP_SUFFIX}")) || pyos::isfile(&format!("{pd}{NEW_SUFFIX}")) {
        return Ok(true);
    }
    let led = Ledger::new(Path::new(&pr.game));
    Ok(!led.owner_files(&owner(lv)).map_err(|e| ledger_fail(&e))?.is_empty())
}

/// NavKit's own legacy markers beside the path data (`.opfor-orig` / `.opfor-new`, from before the install ledger)
/// adopted into the ledger; another tool's refused in words.
fn adopt_legacy(py: &mut Py, led: &mut Ledger, lv: &str, rel: &str) -> PyResult<()> {
    match led.adopt_legacy(&owner(lv), &[rel.to_owned()], Legacy::NavKit) {
        Ok(Some(_)) => py.print(&format!(
            "  NavKit's markers from before the install ledger moved into it ({rel})"
        )),
        Ok(None) => Ok(()),
        Err(e) => Err(ledger_fail(&e)),
    }
}

/// `traversal_made_for(trav)`: the `pathdata_sha1` the annotations were made for (None: no file, not JSON, no key).
fn made_for(trav: &str) -> PyResult<Option<String>> {
    if !pyos::isfile(trav) {
        return Ok(None);
    }
    Ok(match std::fs::read(trav).ok().and_then(|d| pyjson::loads_utf8(&d)) {
        Some(Value::Dict(items)) => items
            .into_iter()
            .find(|(k, _)| k == "pathdata_sha1")
            .and_then(|(_, v)| v.as_str().map(str::to_owned)),
        Some(other) => {
            let t = match other {
                Value::List(_) => "list",
                Value::Str(_) => "str",
                Value::Int(_) => "int",
                Value::Float(_) => "float",
                Value::Bool(_) => "bool",
                _ => "NoneType",
            };
            return Err(Fail::Err(PyErr::new(
                "AttributeError",
                format!("'{t}' object has no attribute 'get'"),
            )));
        }
        None => None,
    })
}

/// `install(pr, lv, src=src)`: the built file (and its traversal annotations, when made for it) installed as
/// `navkit:<lv>` in the game copy's install ledger (round DF2): what was there is kept there once, by its sha256, and
/// `restore` gives it back whatever was installed over NavKit since.
pub(super) fn install(py: &mut Py, pr: &Project, lv: &str, src: Option<&str>) -> PyResult<()> {
    let ours = match src.filter(|s| !s.is_empty()) {
        Some(s) => s.to_owned(),
        None => join2(&pr.out_dir(lv)?, "pathdata.hpd")?,
    };
    if !pyos::isfile(&ours) {
        return Err(navkit_error(format!("{lv}: not built yet")));
    }
    if game_running() {
        return Err(navkit_error("the game is running - close it first"));
    }
    let dest = pr.pathdata(lv)?;
    let rel = game_rel(pr, &dest)?;
    let mut led = Ledger::new(Path::new(&pr.game));
    adopt_legacy(py, &mut led, lv, &rel)?;
    let me = owner(lv);
    let holders = led.holders(&rel).map_err(|e| ledger_fail(&e))?;
    let data = pyos::read(&ours)?;
    let trav = traversal_path(&pyos::dirname(&ours)?, lv)?;
    let trav_dest = traversal_path(&pyos::dirname(&dest)?, lv)?;
    let trav_rel = game_rel(pr, &trav_dest)?;
    let with_trav = made_for(&trav)?.as_deref() == Some(pyos::sha1_hex(&data).as_str());
    let mut files = vec![(rel.clone(), data)];
    if with_trav {
        files.push((trav_rel.clone(), pyos::read(&trav)?));
    }
    if !holders.contains(&me) {
        match holders.last() {
            Some(top) => py.print(&format!(
                "  installed over {top}'s file (either can be reverted first: the ledger keeps what each one replaced)"
            ))?,
            None if pyos::isfile(&dest) => py.print(&format!(
                "  the original {} kept in the game copy's install ledger (restore puts it back)",
                pyos::basename(&dest)?
            ))?,
            None => py.print(&format!(
                "  noting {} had no original (restore will remove it)",
                pyos::basename(&dest)?
            ))?,
        }
    }
    let plan = led
        .install(&me, &files, false, "NavKit path data", false)
        .map_err(|e| ledger_fail(&e))?;
    for n in &plan.notes {
        py.print(&format!("  {n}"))?;
    }
    py.print(&format!(
        "== installed {} as {}",
        pyos::relpath(&ours, &pr.root)?,
        pyos::relpath(&dest, &pr.root)?
    ))?;
    if with_trav {
        py.print(&format!(
            "  traversal annotations installed as {}",
            pyos::relpath(&trav_dest, &pr.root)?
        ))?;
    } else {
        if pyos::isfile(&trav) {
            py.print(&format!(
                "  traversal annotations {} not installed: made for another path-data file",
                pyos::basename(&trav)?
            ))?;
        }
        // stale annotations nobody installed through the ledger (from before it): none for another file
        if pyos::isfile(&trav_dest) && led.holders(&trav_rel).map_err(|e| ledger_fail(&e))?.is_empty() {
            std::fs::remove_file(&trav_dest).map_err(|e| crate::pyproc::os_error(&trav_dest, &e))?;
        }
    }
    Ok(())
}

/// `restore(pr, lv)`: NavKit's install taken out of the game copy's install ledger - the file from before NavKit put
/// back, or, when another tool installed over NavKit since, NavKit's layer taken out from under it (that tool's
/// revert then gives back what was there before NavKit).
fn restore(py: &mut Py, pr: &Project, lv: &str) -> PyResult<()> {
    let dest = pr.pathdata(lv)?;
    let rel = game_rel(pr, &dest)?;
    let me = owner(lv);
    let legacy = gameledger::legacy_markers(Path::new(&dest))
        .iter()
        .any(|m| m.eq_ignore_ascii_case(BACKUP_SUFFIX) || m.eq_ignore_ascii_case(NEW_SUFFIX));
    let mut led = Ledger::new(Path::new(&pr.game));
    let installed = !led.owner_files(&me).map_err(|e| ledger_fail(&e))?.is_empty();
    if !installed && !legacy {
        return py.print(&format!("{lv}: nothing to restore (no NavKit file installed)"));
    }
    if game_running() {
        return Err(navkit_error("the game is running - close it first"));
    }
    adopt_legacy(py, &mut led, lv, &rel)?;
    if led.owner_files(&me).map_err(|e| ledger_fail(&e))?.is_empty() {
        return py.print(&format!("{lv}: nothing to restore (no NavKit file installed)"));
    }
    let holders = led.holders(&rel).map_err(|e| ledger_fail(&e))?;
    let above = holders
        .iter()
        .position(|h| *h == me)
        .and_then(|i| holders.get(i + 1))
        .cloned();
    let plan = led.uninstall(&me, false).map_err(|e| ledger_fail(&e))?;
    for n in plan.notes.iter().filter(|n| !n.contains("taken out from under")) {
        py.print(&format!("  {n}"))?;
    }
    if let Some(o) = above {
        py.print(&format!(
            "== NavKit's {} taken out from under {o}'s install: the file stays {o}'s, and its revert now puts back \
             what was there before NavKit",
            pyos::relpath(&dest, &pr.root)?
        ))?;
    } else if pyos::isfile(&dest) {
        py.print(&format!("== restored the original {}", pyos::relpath(&dest, &pr.root)?))?;
    } else {
        py.print(&format!(
            "== removed the installed {} (the level had no path data before)",
            pyos::relpath(&dest, &pr.root)?
        ))?;
    }
    let trav = traversal_path(&pyos::dirname(&dest)?, lv)?;
    if pyos::isfile(&trav)
        && led
            .holders(&game_rel(pr, &trav)?)
            .map_err(|e| ledger_fail(&e))?
            .is_empty()
    {
        std::fs::remove_file(&trav).map_err(|e| crate::pyproc::os_error(&trav, &e))?;
    }
    Ok(())
}

/// The converted level partition `<work>\levels\<lv>\dist\levels\<s['level']>.xml` (falling back to `pkg\levels`).
fn level_xml(pr: &Project, lv: &str, s: &Value) -> PyResult<String> {
    let name = match s.get("level") {
        Some(Value::Str(n)) => n.clone(),
        Some(_) => return Err(Fail::Python),
        None => return Err(Fail::Err(PyErr::new("KeyError", "'level'"))),
    };
    let lw = pr.level_work(lv)?;
    let dist = join(&lw, &["dist", "levels", &format!("{name}.xml")])?;
    if pyos::isfile(&dist) {
        return Ok(dist);
    }
    let pkg = join(&lw, &["pkg", "levels", &format!("{name}.xml")])?;
    if pyos::isfile(&pkg) {
        return Ok(pkg);
    }
    Ok(dist)
}

/// `compare(pr, lv, reference=, candidate=)`.
fn compare(py: &mut Py, pr: &Project, lv: &str, reference: Option<&str>, candidate: Option<&str>) -> PyResult<()> {
    let s = pr.settings(lv)?;
    let reference = match reference.filter(|r| !r.is_empty()) {
        Some(r) => Some(r.to_owned()),
        None => pr.dice_pathdata(lv)?,
    };
    let candidate = match candidate.filter(|c| !c.is_empty()) {
        Some(c) => c.to_owned(),
        None => join2(&pr.out_dir(lv)?, "pathdata.hpd")?,
    };
    let Some(reference) = reference.filter(|r| pyos::isfile(r)) else {
        return Err(navkit_error(format!(
            "{lv}: no reference file (the level has no original path data; pass --reference)"
        )));
    };
    if !pyos::isfile(&candidate) {
        return Err(navkit_error(format!(
            "{lv}: no candidate file {candidate} (build first, or pass --candidate)"
        )));
    }
    let xml = level_xml(pr, lv, &s)?;
    py.print(&format!(
        "== compare {lv}: reference {}, candidate {}",
        pyos::relpath(&reference, &pr.root)?,
        pyos::relpath(&candidate, &pr.root)?
    ))?;
    for l in navcompare::report(&navcompare::compare(&xml, &reference, &candidate)?) {
        py.print(&format!("  {l}"))?;
    }
    Ok(())
}

/// `check(pr, lv)`: ordercheck as its own process (bfbc2.exe's port, as navkit.py runs ordercheck.py), its report
/// kept as check.txt, the summary against the original.
fn check(py: &mut Py, pr: &Project, lv: &str) -> PyResult<()> {
    let s = pr.settings(lv)?;
    let ours = join2(&pr.out_dir(lv)?, "pathdata.hpd")?;
    if !pyos::isfile(&ours) {
        return Err(navkit_error(format!("{lv}: not built yet")));
    }
    let xml = level_xml(pr, lv, &s)?;
    let rf = pr.dice_pathdata(lv)?;
    let script = join(&suite()?, &["bfbc2-auto-navkit", "tools", "ordercheck.py"])?;
    let mut args = vec![xml.clone()];
    args.extend(rf.iter().cloned());
    args.push(ours.clone());
    // the summary first (no side effects): where the core refuses, the line goes to the Python before the ordercheck
    // process has written its log
    // (an error it raises is raised where the Python meets it, after ordercheck's run)
    let summary = match &rf {
        Some(rf) => match navcompare::compare(&xml, rf, &ours) {
            Ok(r) => Some(Ok(navcompare::report(&r))),
            Err(Fail::Python) => return Err(Fail::Python),
            Err(e) => Some(Err(e)),
        },
        None => None,
    };
    py.print(&format!(
        "== check {lv}{}",
        if rf.is_some() {
            " against the original path data"
        } else {
            " (self-check: no original path data)"
        }
    ))?;
    let exe = std::env::current_exe().map_err(|_| Fail::Python)?;
    let mut c = std::process::Command::new(exe);
    c.arg("ordercheck").args(&args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        c.creation_flags(0x0800_0000);
    }
    let o = c.output().map_err(|_| Fail::Python)?;
    let mut text = Vec::new();
    text.extend_from_slice(&o.stdout);
    text.extend_from_slice(&o.stderr);
    if !text.is_ascii() {
        return Err(Fail::Python); // the locale decoding with errors='replace': left to Python
    }
    let text = super::universal(&String::from_utf8_lossy(&text));
    let out: Vec<String> = splitlines(strip(&text)).into_iter().map(str::to_owned).collect();
    if o.status.code() != Some(0) {
        let tail = &out[out.len().saturating_sub(3)..];
        return Err(navkit_error(format!(
            "python.exe {script} failed: {}",
            tail.join(" | ")
        )));
    }
    let report = join2(&pr.out_dir(lv)?, "check.txt")?;
    pyos::write_text_utf8(&report, &format!("{}\n", out.join("\n")))?;
    let key = Regex::new(r"positions:|on an area|route check|self-check").map_err(|_| Fail::Python)?;
    for l in &out {
        if key.is_match(l) && !l.starts_with("  ") {
            py.print(&format!("  {l}"))?;
        }
    }
    if let Some(lines) = summary {
        py.print("  summary against the original:")?;
        for l in lines? {
            py.print(&format!("    {l}"))?;
        }
    }
    py.print(&format!("  full report: {}", pyos::relpath(&report, &pr.root)?))
}

/// `status(pr, lv)` (round O5): every line made before the first is printed, so a value the port does not write as
/// the Python does (a settings field of another type) hands the whole run to the Python.
fn status(py: &mut Py, pr: &Project, lv: &str) -> PyResult<()> {
    let mut out = vec![format!("{lv}:")];
    let dice = pr.dice_pathdata(lv)?;
    out.push(format!("  original path data : {}", dice.as_deref().unwrap_or("none")));
    let prepared = pyos::isfile(&join(&pr.work, &["navkit", lv, "navkit.json"])?);
    out.push(format!(
        "  prepared           : {}",
        if prepared { "yes" } else { "no" }
    ));
    if prepared {
        let s = match pr.settings(lv) {
            Ok(s) => s,
            Err(Fail::Err(e)) if e.kind == "NavKitError" => {
                // the lines before it are out when the Python raises (a damaged navkit.json)
                for line in &out {
                    py.print(line)?;
                }
                return Err(Fail::Err(e));
            }
            Err(e) => return Err(e),
        };
        let nums = |k: &str| -> PyResult<String> {
            let Some(Value::List(v)) = s.get(k) else {
                return Err(Fail::Python);
            };
            let parts: Vec<String> = v
                .iter()
                .map(|x| match x {
                    Value::Int(i) if i.unsigned_abs() < (1 << 53) => Ok(pyfmt::float_g(*i as f64)),
                    Value::Float(f) => Ok(pyfmt::float_g(*f)),
                    _ => Err(Fail::Python),
                })
                .collect::<PyResult<_>>()?;
            Ok(parts.join(","))
        };
        let int = |k: &str| -> PyResult<String> {
            match s.get(k) {
                Some(Value::Int(i)) => Ok(i.to_string()),
                _ => Err(Fail::Python),
            }
        };
        out.push(format!(
            "    box {}, y {}, offsets {},{}",
            nums("box")?,
            nums("y")?,
            int("xoff")?,
            int("zoff")?
        ));
    }
    let when = |p: &str| -> PyResult<String> {
        if pyos::isfile(p) {
            Ok(crate::clock::ctime(pyos::getmtime(p)?))
        } else {
            Ok("no".to_owned())
        }
    };
    for suf in ["", "_hi"] {
        let p = join(
            &bc2_navbuild::inputs::samples_of(&pr.root, lv),
            &[&format!("{lv}_navkit{suf}.bin")],
        )?;
        out.push(format!("  samples{suf:12}: {}", when(&p)?));
    }
    let built = join(&pr.work, &["navkit", lv, "pathdata.hpd"])?;
    out.push(format!("  built              : {}", when(&built)?));
    out.push(format!(
        "  installed in game  : {}",
        if installed(pr, lv)? { "yes" } else { "no" }
    ));
    for line in out {
        py.print(&line)?;
    }
    Ok(())
}

fn floats_arg(v: &str) -> PyResult<Vec<f64>> {
    v.split(',').map(py_float).collect()
}

/// `navkit.py <command> <level> [options]` (`main`).
pub fn navkit(py: &mut Py, argv: &[String]) -> PyResult<i32> {
    let mut args: Vec<String> = argv.to_vec();
    let mut opts: Vec<(&str, String)> = Vec::new();
    for k in [
        "--box",
        "--y",
        "--root",
        "--reference",
        "--candidate",
        "--navtune",
        "--out",
        "--from",
        "--pitch",
        "--stage",
        "--base",
        "--features",
    ] {
        if let Some(i) = args.iter().position(|a| a == k) {
            let v = args.get(i + 1).cloned().ok_or_else(index_error)?;
            opts.push((k, v));
            args.drain(i..i + 2);
        }
    }
    let opt = |k: &str| opts.iter().find(|(x, _)| *x == k).map(|(_, v)| v.as_str());
    let yes = args.iter().any(|a| a == "--yes");
    let install_flag = args.iter().any(|a| a == "--install");
    // build / apply / all: no D lines or F cells (navbuild.BuildSettings detail_features off; round NK5: in Rust)
    let no_detail = args.iter().any(|a| a == "--no-detail");
    args.retain(|a| a != "--yes" && a != "--install" && a != "--no-detail");
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        py.print(&pyfmt::docstring(
            r#""""NavKit driver: one command per step, from a level name to an installed pathdata.hpd.

  python navkit.py levels                     list the game's levels (and which can be sampled)
  python navkit.py prepare SP_01              unpack + convert the level, extract its objects,
                                              choose the sampling box and sector offsets
  python navkit.py sample  SP_01 [--yes]      in-game collision sampling (launches the game): two runs at 0.8 m,
                                              then two at 0.2 m over the level's detailed zones (if it has any)
  python navkit.py sample  SP_01 --offline [--dice] [--vehicle]
                                              the same samples computed from the level's own collision and
                                              terrain, without the game (the Rust core's offline sampler) into
                                              work\\navsample_offline; --dice: DICE's own detailed sectors at 0.2 m
                                              too; --vehicle: a vehicle-shaped run at 1 m (<level>_navkit_veh.bin).
                                              bfbc2 navkit sample also takes --like <in-game files> (validate) and
                                              --stage <folder> --base <level> (an export's stage)
  python navkit.py build   SP_01              generate pathdata.hpd
  python navkit.py check   SP_01              score it (against DICE's file if the level has one)
  python navkit.py apply   SP_01 [--navtune file] [--out file] [--install]
                                              build with the edits of the level's navigation side file
                                              (work\\navkit\\<level>\\<level>.navtune.json, made in the
                                              map editor's AI workspace) into work\\navkit\\<level>\\pathdata.hpd,
                                              traversals into <level>.traversal.json, a report next to it;
                                              --install: then install it
  python navkit.py install SP_01 [--from file]  copy it (or another built file) into the game, with its
                                              traversal annotations (DICE's file is backed up once)
  python navkit.py restore SP_01              put the original file back
  python navkit.py all     SP_01 [--yes]      prepare, sample, build, check
  python navkit.py status  SP_01              what has been done for a level
  python navkit.py compare SP_01 [--reference a.hpd] [--candidate b.hpd]
                                              two path-data files on the level's AI positions
                                              (default: the original against NavKit's build)

Options: --box minX,minZ,maxX,maxZ and --y bottom,top (prepare / sample: override the sampling box),
         --pitch 0.8 / 0.2 (sample: that pass only; 0.2 = a detailed-zone run over the level's detailed sectors;
         writes <level>_navkit_p02.bin / _hi_p02.bin, the level's settings and its 0.8 m samples untouched),
         --root <folder> (battlefield-opfor, a game install, or a legacy folder with game\\ and work\\; default:
                BFO_ROOT, OPFOR_ROOT, else battlefield-opfor beside or above the suite),
         --no-detail (build / apply / all: no D lines or F cells - the build setting detail_features off).

NavKit works on the root's game data (battlefield-opfor's engine\\ and modules\\, a game install, or a legacy game\\)
and uses its in-game sampler. FbrbTool's and DbxEdit's commands run in process (the suite's Rust core).
python navkit.py where prints the root's folders as JSON ({"root", "game", "work"}): its prepared levels and NavKit's
outputs are in work (battlefield-opfor's and a game install's in the data root's prepared levels).

Files (in the root's work folder): work\\levels\\<level>\\ (unpacked level, objects), work\\navkit\\<level>\\
(settings, pathdata.hpd, check report), work\\navsample\\<level>_navkit*.bin (samples, written by OPFOR's
[dev] navsample). See QUICKSTART.md.""""#,
        ))?;
        return Ok(0);
    }
    // round NAV-FEAT: OPFOR's optional features (`off` - the DICE-parity build - unless asked for)
    let features = match opt("--features") {
        None => bc2_navbuild::navfeat::Features {
            doorways: true,
            breaches: true,
            ..bc2_navbuild::navfeat::Features::default()
        },
        Some(v) => bc2_navbuild::navfeat::Features::from_name(v).ok_or_else(|| {
            navkit_error(format!(
                "--features {}: off, report, opfor, or a list of ladders=off|side|graph, all-ground, doors, \
                 breaches, report",
                str_repr(v)
            ))
        })?,
    };
    let bx = opt("--box").map(floats_arg).transpose()?;
    let y = opt("--y").map(floats_arg).transpose()?;
    let r = (|| -> PyResult<i32> {
        let given = opt("--root").filter(|v| !v.is_empty());
        let pr = Project::new(given)?;
        let cmd = args[0].as_str();
        if cmd == "levels" {
            levels(py, &pr)?;
            return Ok(0);
        }
        if cmd == "where" {
            // round BFO-DATA4: where a root's prepared levels and NavKit's outputs are (battlefield-opfor reads its
            // built path data from there)
            let v = serde_json::json!({ "root": pr.root, "game": pr.game, "work": pr.work });
            py.print(&v.to_string())?;
            return Ok(0);
        }
        if args.len() < 2 {
            return Err(navkit_error(format!(
                "{cmd}: which level? (e.g. navkit.py {cmd} SP_01)"
            )));
        }
        // round NKS-deep C: the offline sampler in Rust (the in-game one below stays the Python's)
        if cmd == "sample" && args.iter().any(|a| a == "--offline") {
            let o = super::sample::Opts {
                pitch: opt("--pitch"),
                out: opt("--out"),
                stage: opt("--stage"),
                base: opt("--base"),
            };
            return super::sample::offline(py, &pr, &args[1..], &o);
        }
        let lv = pr.level(&args[1])?;
        match cmd {
            // the game (sample): the Python's
            "sample" => Err(Fail::Python),
            // round NK5: NavKit's build in Rust (bc2_navbuild::build)
            "build" => super::build::build_level(py, &pr, &lv, no_detail, features).map(|()| 0),
            "all" => all(py, &pr, &lv, (bx.as_deref(), y.as_deref()), yes, (no_detail, features)),
            // round NK1: a DICE base; round NK5: a NavKit base (a rebuild with the walkability edits)
            "apply" => super::apply::apply(
                py,
                &pr,
                &lv,
                (opt("--navtune"), opt("--out")),
                install_flag,
                (no_detail, features),
            )
            .map(|()| 0),
            "status" => status(py, &pr, &lv).map(|()| 0),
            // unbuffered (navkitGUI: python -u, or PYTHONUNBUFFERED for this binary): each line out as it comes
            "prepare" if std::env::var("PYTHONUNBUFFERED").is_ok_and(|v| !v.is_empty()) => {
                prepare(py, &pr, &lv, &mut Streamed, bx.as_deref(), y.as_deref()).map(|()| 0)
            }
            "prepare" => prepare(py, &pr, &lv, &mut Print, bx.as_deref(), y.as_deref()).map(|()| 0),
            "compare" => compare(py, &pr, &lv, opt("--reference"), opt("--candidate")).map(|()| 0),
            "check" => check(py, &pr, &lv).map(|()| 0),
            "install" => install(py, &pr, &lv, opt("--from")).map(|()| 0),
            "restore" => restore(py, &pr, &lv).map(|()| 0),
            _ => Err(navkit_error(format!("unknown command {}", str_repr(cmd)))),
        }
    })();
    match r {
        Err(Fail::Err(e)) if e.kind == "NavKitError" => {
            py.print(&format!("error: {}", e.msg))?;
            py.log("ERROR", format!("{}: {}", argv.join(" "), e.msg));
            Ok(1)
        }
        other => other,
    }
}

/// `all`: prepare, the sampling (it starts the game: `navkit.py sample`, the one step left to the Python, run as a
/// child with this console), then build and check when the sampling ran (`sample_level` returned True: the samples
/// were written again; a cancelled or refused sampling writes none).
fn all(
    py: &mut Py,
    pr: &Project,
    lv: &str,
    (bx, y): (Option<&[f64]>, Option<&[f64]>),
    _yes: bool,
    (no_detail, features): (bool, bc2_navbuild::navfeat::Features),
) -> PyResult<i32> {
    prepare(py, pr, lv, &mut Print, bx, y)?;
    py.flush_now();
    let opts = super::sample::Opts {
        pitch: None,
        out: None,
        stage: None,
        base: None,
    };
    let code = super::sample::offline(py, pr, &[lv.to_owned()], &opts)?;
    if code != 0 {
        return Ok(code);
    }
    super::build::build_level(py, pr, lv, no_detail, features)?;
    check(py, pr, lv)?;
    Ok(0)
}

/// `log=print` with the line written out at once (an unbuffered prepare: the reader follows it).
struct Streamed;

impl Log for Streamed {
    fn log(&mut self, py: &mut Py, text: &str) -> PyResult<()> {
        py.print(text)?;
        py.flush_now();
        Ok(())
    }
}

/// `prepare_level.py`'s progress lines.
struct Progress {
    terrain_only: bool,
    steps: u32,
    step: u32,
}

fn emit(py: &mut Py, kind: &str, text: &str) -> PyResult<()> {
    let line = format!("@{kind} {text}");
    py.print(line.trim_end_matches(super::py_space))?;
    py.flush_now();
    Ok(())
}

impl Progress {
    fn start(&mut self, py: &mut Py, n: u32, what: &str) -> PyResult<()> {
        if n > self.step {
            self.step = n;
            emit(py, "step", &format!("{n} {} {what}", self.steps))?;
        }
        Ok(())
    }
}

impl Log for Progress {
    fn log(&mut self, py: &mut Py, text: &str) -> PyResult<()> {
        let t = strip(text);
        let low = t.to_lowercase();
        if !self.terrain_only {
            if (low.starts_with("unpacking") || low.ends_with("already unpacked")) && !low.contains("_common") {
                self.start(py, 2, "Unpacking the level")?;
            } else if low.starts_with("extracting objects") {
                self.start(py, 3, "Extracting objects, collision and spawn points")?;
            }
        }
        if !t.is_empty() {
            emit(py, "log", t)?;
        }
        Ok(())
    }
}

/// Round BFO-DATA1: the era a level of the root belongs to - `bfbc2` for the game's own (Dist) levels; for a Package
/// or module level, `vietnam` (`nam_*`), `onslaught` (`ons_*`), else the battlefield-opfor module its level bundle
/// is in (`bf1943`, `bfbc1`, ...), else `bfbc2`.
fn era_of(lv: &str, bundle: Option<&Path>) -> String {
    let lv = lv.to_lowercase();
    if lv.starts_with("nam_") {
        return "vietnam".into();
    }
    if lv.starts_with("ons_") {
        return "onslaught".into();
    }
    let comps: Vec<String> = bundle.map_or_else(Vec::new, |b| {
        b.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect()
    });
    comps
        .iter()
        .position(|c| c == "modules")
        .and_then(|i| comps.get(i + 1).cloned())
        .unwrap_or_else(|| "bfbc2".into())
}

/// The content profile's word of a Package level (the editor's `Profile::word`, from the bundles it loads).
fn profile_word(l: &bc2_scene::levelprep::PackageLevel) -> &'static str {
    let has = |c: &str| l.level.iter().any(|b| b.label().starts_with(&format!("{c}/")));
    if has("ww2_common") {
        "WW2 (Pacific War)"
    } else if has("nam_common") || l.lv.starts_with("nam_") {
        "Vietnam"
    } else {
        "BFBC2"
    }
}

/// Round BFO-DATA1: a Package / module level prepared as the editor prepares it ([`bc2_scene::levelprep::prepare`]:
/// its partitions, blueprints, collision, height field and water into `<work>\editor\levels\<lv>`), its steps and log
/// as `prepare_level`'s progress lines.
fn prepare_package(py: &mut Py, root: &Path, l: &bc2_scene::levelprep::PackageLevel) -> PyResult<()> {
    let mut lines: Vec<(String, String)> = Vec::new();
    let r = bc2_scene::levelprep::prepare(
        root,
        l,
        profile_word(l),
        &mut |e| match e {
            bc2_scene::levelprep::Event::Step { n, of, what } => {
                lines.push(("step".into(), format!("{n} {of} {what}")));
            }
            bc2_scene::levelprep::Event::Log(t) => lines.push(("log".into(), t.trim().to_owned())),
        },
        &std::sync::atomic::AtomicBool::new(false),
    );
    for (k, t) in &lines {
        emit(py, k, t)?;
    }
    r.map(drop).map_err(|e| navkit_error(e.text()))
}

/// One level of `prepare_level --all` / `--era`: what was prepared and how it went.
struct Done {
    lv: String,
    era: String,
    kind: &'static str,
    error: Option<String>,
    seconds: f64,
}

/// The index of a root's prepared levels (`<work>\prepared-levels.json`, `bfbc2-prepared-levels/1`): each level's era,
/// kind (`dist`: NavKit's prepare into `levels\<lv>`; `package`: the editor's copy in `editor\levels\<lv>`), result and
/// time, merged with the levels an earlier run prepared.
fn write_index(work: &Path, root: &Path, done: &[Done]) -> std::io::Result<()> {
    let path = work.join("prepared-levels.json");
    let mut levels: std::collections::BTreeMap<String, serde_json::Value> = std::fs::read(&path)
        .ok()
        .and_then(|d| serde_json::from_slice::<serde_json::Value>(&d).ok())
        .and_then(|v| v.get("levels").and_then(serde_json::Value::as_object).cloned())
        .map_or_else(std::collections::BTreeMap::new, |m| m.into_iter().collect());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    for d in done {
        levels.insert(
            d.lv.clone(),
            serde_json::json!({
                "era": d.era,
                "kind": d.kind,
                "ok": d.error.is_none(),
                "error": d.error,
                "seconds": (d.seconds * 10.0).round() / 10.0,
                "prepared_unix": now,
                "folder": if d.kind == "dist" { format!("levels/{}", d.lv) } else { format!("editor/levels/{}", d.lv) },
            }),
        );
    }
    let v = serde_json::json!({
        "format": "bfbc2-prepared-levels/1",
        "source": bc2_gamefs::data::anonymise(root),
        "levels": levels,
    });
    std::fs::create_dir_all(work)?;
    let text = serde_json::to_string_pretty(&v).map_err(std::io::Error::other)?;
    std::fs::write(&path, text + "\n")
}

/// Round BFO-DATA1: `prepare_level --all [--era <era>]... [--root <root>]`: every level of the root, or of the eras
/// named - the game's Dist levels through NavKit's prepare and the terrain unpack, the Package / module levels
/// (Vietnam, BFBC1, BF1943, Onslaught, the extra modes) as the editor prepares them - into the root's work folder
/// (the data root's prepared levels for battlefield-opfor and a game install), with an index. A level that fails is
/// reported and the rest go on.
fn prepare_many(py: &mut Py, opfor: Option<&str>, eras: &[String]) -> PyResult<i32> {
    let pr = Project::new(opfor)?;
    let root = std::path::PathBuf::from(&pr.root);
    let want = |era: &str| eras.is_empty() || eras.iter().any(|e| e.eq_ignore_ascii_case(era));
    let mut todo: Vec<(String, String, Option<bc2_scene::levelprep::PackageLevel>)> = Vec::new();
    for (lv, _) in pr.level_dirs()? {
        if want("bfbc2") {
            todo.push((lv, "bfbc2".into(), None));
        }
    }
    for l in bc2_scene::levelprep::package_levels(&root) {
        let era = era_of(&l.lv, l.level.first().map(|b| b.path.as_path()));
        if want(&era) {
            todo.push((l.lv.clone(), era, Some(l)));
        }
    }
    emit(
        py,
        "log",
        &format!(
            "{} levels to prepare into {}",
            todo.len(),
            bc2_gamefs::data::anonymise(Path::new(&pr.work))
        ),
    )?;
    let mut done = Vec::new();
    for (lv, era, pkg) in todo {
        emit(py, "log", &format!("== {lv} ({era})"))?;
        let t = std::time::Instant::now();
        let r = if let Some(l) = &pkg {
            prepare_package(py, &root, l)
        } else {
            let mut p = Progress {
                terrain_only: false,
                steps: 4,
                step: 0,
            };
            prepare(py, &pr, &lv, &mut p, None, None).and_then(|()| heightfield_of(py, &pr.root, &lv, &mut p).map(drop))
        };
        let error = match r {
            Ok(()) => None,
            Err(Fail::Err(e)) => Some(if e.kind == "NavKitError" {
                e.msg.clone()
            } else {
                e.line_str()
            }),
            Err(Fail::Python) => Some("the Rust port of the prepare refused an input".into()),
        };
        if let Some(e) = &error {
            emit(py, "log", &format!("{lv}: FAILED - {e}"))?;
        }
        done.push(Done {
            lv,
            era,
            kind: if pkg.is_some() { "package" } else { "dist" },
            error,
            seconds: t.elapsed().as_secs_f64(),
        });
    }
    if let Err(e) = write_index(Path::new(&pr.work), &root, &done) {
        emit(py, "log", &format!("the index could not be written: {e}"))?;
    }
    let failed = done.iter().filter(|d| d.error.is_some()).count();
    emit(py, "log", &format!("{} prepared, {failed} failed", done.len() - failed))?;
    emit(py, "done", "")?;
    Ok(i32::from(failed > 0))
}

/// `prepare_level.py <level> [--root <folder>] [--terrain-only]`; round BFO-DATA1: also `--all` / `--era <era>`
/// ([`prepare_many`]), and a Package / module level by name ([`prepare_package`]).
pub fn prepare_level(py: &mut Py, argv: &[String]) -> PyResult<i32> {
    let mut args: Vec<String> = argv.to_vec();
    let mut opfor: Option<String> = None;
    if let Some(i) = args.iter().position(|a| a == "--root") {
        opfor = args.get(i + 1).cloned();
        let end = (i + 2).min(args.len());
        args.drain(i..end);
    }
    let mut eras: Vec<String> = Vec::new();
    while let Some(i) = args.iter().position(|a| a == "--era") {
        eras.extend(args.get(i + 1).cloned());
        let end = (i + 2).min(args.len());
        args.drain(i..end);
    }
    let all = args.iter().any(|a| a == "--all");
    args.retain(|a| a != "--all");
    if (all || !eras.is_empty()) && args.is_empty() {
        return match prepare_many(py, opfor.as_deref().filter(|o| !o.is_empty()), &eras) {
            Ok(code) => Ok(code),
            Err(Fail::Err(e)) => {
                emit(py, "error", &e.msg)?;
                Ok(1)
            }
            Err(Fail::Python) => Err(Fail::Python),
        };
    }
    let terrain_only = args.iter().any(|a| a == "--terrain-only");
    args.retain(|a| a != "--terrain-only");
    if args.len() != 1 {
        emit(
            py,
            "error",
            "Which level? (prepare_level.py <level> [--root <folder>] [--terrain-only])",
        )?;
        return Ok(1);
    }
    let mut started = false;
    let r = (|| -> PyResult<()> {
        let pr = Project::new(opfor.as_deref().filter(|o| !o.is_empty()))?;
        let lv = match pr.level(&args[0]) {
            Ok(lv) => lv,
            Err(e) => {
                // round BFO-DATA1: a Package / module level (Vietnam, BFBC1, BF1943, Onslaught, the extra modes)
                let root = Path::new(&pr.root);
                let Some(l) = bc2_scene::levelprep::find(root, &args[0]) else {
                    return Err(e);
                };
                started = true;
                return prepare_package(py, root, &l);
            }
        };
        let mut p = Progress {
            terrain_only,
            steps: if terrain_only { 1 } else { 4 },
            step: 0,
        };
        started = true;
        if !terrain_only {
            p.start(py, 1, "Unpacking the shared bundles (sp_common, mp_common)")?;
            prepare(py, &pr, &lv, &mut p, None, None)?;
        }
        let steps = p.steps;
        p.start(py, steps, "Unpacking the terrain")?;
        heightfield_of(py, &pr.root, &lv, &mut p).map(drop)
    })();
    match r {
        Ok(()) => {
            emit(py, "done", "")?;
            Ok(0)
        }
        Err(Fail::Err(e)) => {
            let text = if e.kind == "NavKitError" {
                e.msg.clone()
            } else {
                e.line_str()
            };
            emit(py, "error", &text)?;
            Ok(1)
        }
        Err(Fail::Python) if !started => Err(Fail::Python),
        Err(Fail::Python) => {
            // past the first progress line the Python cannot take the run over: said in words
            emit(
                py,
                "error",
                "the Rust port of the prepare refused an input the Python would read (bfbc2.exe)",
            )?;
            Ok(1)
        }
    }
}

trait LineStr {
    fn line_str(&self) -> String;
}

impl LineStr for PyErr {
    /// `f'{type(e).__name__}: {e}'`.
    fn line_str(&self) -> String {
        format!("{}: {}", self.kind, self.msg)
    }
}
