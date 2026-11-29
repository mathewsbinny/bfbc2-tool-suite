//! `bfbc2 levelcheck`: the Level & bundle inspector's command line (round AV-P18, [`bc2_levelwrite::levelcheck`],
//! `spec/transforms/levelcheck.md`): whether a built or installed level is wired into the game copy as the game
//! needs it - the same report the editor's Asset Viewer shows, for Setup's validate step and CI.
//!
//! ```text
//! bfbc2 levelcheck <level> [--game <folder>] [--stage <plan or stage folder>] [--server <folder>]
//!                  [--compare <level>] [--deep] [--json] [--out <report.json>]
//! bfbc2 levelcheck --all [--game <folder>] [--json] [--out <report.json>]
//! bfbc2 levelcheck <level> --bfo <battlefield-opfor folder> --era <bfbc1|bfbc2|vietnam|bf1943> ...
//! ```
//!
//! `--game`: the game folder (or Project OPFOR's checkout, whose `game\` it reads; default: Project OPFOR's beside
//! the suite or `OPFOR_ROOT`). `--stage`: a map export's plan folder (`stage\`, `shared\`) or stage folder laid over
//! the copy as its install would leave it (the level's name is the stage's when none is given). `--server`: the
//! server's game copy, checked to register the level as the client does. `--compare`: another level of the copy set
//! beside it (DICE's stock level, another build): the wiring that differs. `--deep`: every mesh the level reaches
//! against its shader databases. `--bfo` / `--era`: battlefield-opfor's staged engine with that era's module routed
//! over it and its merged registry (a ported BFBC1 level). `--all`: every level of the copy, one line each (with `--json`, every report).
//!
//! Only reads. Exit codes: 0 playable (no crash, nothing broken); 1 a crash or broken finding (any level with
//! `--all`); 2 usage, or no game copy.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use bc2_levelwrite::levelcheck::{self, Install, Options, Report, Severity};

const USAGE: &str = "usage: bfbc2 levelcheck <level> [--game <folder>] [--stage <folder>] [--server <folder>] \
                     [--compare <level>] [--bfo <folder> --era <era>] [--deep] [--json] [--out <report.json>]\n       bfbc2 levelcheck --all \
                     [--game <folder>] [--json] [--out <report.json>]\nWhether a built or installed level is wired \
                     into the game copy: registration, bundles, references, menus, shaders, path data, mode layer.\n";

fn usage(why: &str) -> ExitCode {
    let mut e = std::io::stderr().lock();
    if !why.is_empty() {
        let _ = writeln!(e, "bfbc2 levelcheck: {why}");
    }
    let _ = write!(e, "{USAGE}");
    ExitCode::from(2)
}

#[derive(Default)]
struct Args {
    level: Option<String>,
    game: Option<PathBuf>,
    stage: Option<PathBuf>,
    server: Option<PathBuf>,
    compare: Option<String>,
    bfo: Option<PathBuf>,
    era: Option<String>,
    out: Option<PathBuf>,
    deep: bool,
    json: bool,
    all: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} needs a value"));
        match x.as_str() {
            "--game" => a.game = Some(value("--game")?.into()),
            "--stage" => a.stage = Some(value("--stage")?.into()),
            "--server" => a.server = Some(value("--server")?.into()),
            "--compare" => a.compare = Some(value("--compare")?),
            "--out" => a.out = Some(value("--out")?.into()),
            "--bfo" => a.bfo = Some(value("--bfo")?.into()),
            "--era" => a.era = Some(value("--era")?),
            "--deep" => a.deep = true,
            "--json" => a.json = true,
            "--all" => a.all = true,
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s => {
                if a.level.replace(s.to_owned()).is_some() {
                    return Err("one level at a time (or --all)".into());
                }
            }
        }
    }
    Ok(a)
}

fn game_of(given: Option<&PathBuf>) -> Option<PathBuf> {
    let root = if let Some(g) = given {
        g.clone()
    } else {
        let here = std::env::current_exe().ok()?;
        let exe_dir = here.parent()?.to_path_buf();
        let cwd = std::env::current_dir().unwrap_or_else(|_| exe_dir.clone());
        let starts = [cwd.as_path(), exe_dir.as_path()];
        bc2_gamefs::game::find_opfor(None, true, bc2_gamefs::game::Beside::Above(&starts)).ok()?
    };
    let g = levelcheck::game_folder(&root);
    g.join("Dist").join("win32").is_dir().then_some(g)
}

/// One finding as a line: its severity, code, what and where, then the fix.
fn line(f: &levelcheck::Finding) -> String {
    let mut s = format!(
        "{:<8} {:<13} {} [{}]",
        f.severity.word().to_ascii_uppercase(),
        f.code,
        f.what,
        f.place
    );
    if f.severity > Severity::Info {
        let _ = write!(s, "\n{:22}fix: {}", "", f.fix);
    }
    if let Some(a) = &f.crash_at {
        let _ = write!(s, "\n{:22}the game stops at {a}", "");
    }
    if !f.guarded_by.is_empty() {
        let _ = write!(s, "\n{:22}guarded by OPFOR's host: {}", "", f.guarded_by.join("; "));
    }
    s
}

fn text(r: &Report) -> String {
    let mut s = format!(
        "{} ({}, {}; {}): {} crash, {} broken, {} warning, {} info - {}\n",
        r.level,
        r.era,
        r.origin,
        r.source,
        r.counts[0],
        r.counts[1],
        r.counts[2],
        r.counts[3],
        if r.ok() {
            "playable"
        } else {
            "NOT playable as installed"
        }
    );
    for f in &r.findings {
        s.push_str(&line(f));
        s.push('\n');
    }
    s
}

fn emit(a: &Args, body: &str) -> Result<(), String> {
    if let Some(o) = &a.out {
        std::fs::write(o, body).map_err(|e| format!("{}: {e}", o.display()))?;
    } else {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(body.as_bytes());
    }
    Ok(())
}

/// Runs `bfbc2 levelcheck <args>`.
pub fn main(args: &[String]) -> ExitCode {
    let a = match parse(args) {
        Ok(a) => a,
        Err(e) => return usage(&e),
    };
    let base = if let Some(b) = &a.bfo {
        let era = a.era.clone().unwrap_or_else(|| "bfbc2".into());
        if !b.join("engine").join("Dist").join("win32").is_dir() {
            return usage(&format!("{}: no battlefield-opfor engine folder", b.display()));
        }
        Install::routed(b, &era)
    } else {
        let Some(game) = game_of(a.game.as_ref()) else {
            return usage("no game copy (give --game <folder>)");
        };
        Install::open(&game, "the game copy")
    };
    let opts = Options {
        server: a
            .server
            .as_ref()
            .map(|s| Install::open(&levelcheck::game_folder(s), "the server copy")),
        deep: a.deep,
    };
    if a.all {
        let inst = base.clone();
        let reports: Vec<Report> = inst
            .levels()
            .iter()
            .map(|l| levelcheck::inspect(&inst, l, &opts))
            .collect();
        let body = if a.json {
            serde_json::to_string_pretty(&reports).unwrap_or_default() + "\n"
        } else {
            reports.iter().fold(String::new(), |mut o, r| {
                let _ = writeln!(
                    o,
                    "{:<24} {:<10} {:<8} crash {:>2}  broken {:>2}  warning {:>2}",
                    r.level, r.era, r.origin, r.counts[0], r.counts[1], r.counts[2]
                );
                o
            })
        };
        if let Err(e) = emit(&a, &body) {
            return usage(&e);
        }
        return ExitCode::from(u8::from(!reports.iter().all(Report::ok)));
    }
    let level = match (&a.level, &a.stage) {
        (Some(l), _) => l.clone(),
        (None, Some(s)) => match levelcheck::stage_level(s) {
            Some(l) => l,
            None => return usage(&format!("{}: no level in the stage (give its name)", s.display())),
        },
        (None, None) => return usage("which level?"),
    };
    let mut inst = base.clone();
    if let Some(s) = &a.stage {
        inst = match inst.with_stage(s, &level) {
            Ok(i) => i,
            Err(e) => return usage(&format!("{}: {e}", s.display())),
        };
    }
    let r = levelcheck::inspect(&inst, &level, &opts);
    let c = a.compare.as_ref().map(|o| {
        let b = levelcheck::inspect(&base, o, &opts);
        levelcheck::compare(&r, &b)
    });
    let body = if a.json {
        match &c {
            None => r.to_json(),
            Some(c) => {
                serde_json::to_string_pretty(&serde_json::json!({ "report": r, "compare": c })).unwrap_or_default()
                    + "\n"
            }
        }
    } else {
        let mut s = text(&r);
        if let Some(c) = &c {
            let _ = write!(
                s,
                "\ncompare: {} against {}: {} difference(s)\n",
                c.a,
                c.b,
                c.differences.len()
            );
            for d in &c.differences {
                let _ = write!(s, "  {}\n    {}\n    {}\n", d.what, d.a, d.b);
            }
        }
        s
    };
    if let Err(e) = emit(&a, &body) {
        return usage(&e);
    }
    ExitCode::from(u8::from(!r.ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let a = parse(&[
            "mp_001".into(),
            "--deep".into(),
            "--compare".into(),
            "mp_002".into(),
            "--json".into(),
        ]);
        let a = a.unwrap_or_default();
        assert_eq!(a.level.as_deref(), Some("mp_001"));
        assert_eq!(a.compare.as_deref(), Some("mp_002"));
        assert!(a.deep && a.json && !a.all);
        assert!(parse(&["a".into(), "b".into()]).is_err());
        assert!(parse(&["--game".into()]).is_err());
        assert!(parse(&["--nope".into()]).is_err());
    }
}
