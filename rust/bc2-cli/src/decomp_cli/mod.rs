//! `bfbc2 decomp`: pure-Rust port of `tools/decomp/` (`decomp.py`, `run_dc.py`, `extract_names.py`,
//! `gen_types.py`, `build_index.py`; rounds DC0 / DC1).

mod extract_names;
mod gen_types;
mod index;

use std::env;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use crate::pystdio;

const USAGE: &str = "\
Usage:
  bfbc2 decomp <addr|name> [--info] [--callers] [--callees] [--all] [--db <dir>] [--limit N]
  bfbc2 decomp --name <part> | --string <text> | --rule <RULE-ID> | --stats | --unconfirmed [--db <dir>] [--limit N]
  bfbc2 decomp plan [--db <dir>] [--opfor <dir>] [--bfopfor <dir>] [--old-symbols <file>] [--exe <file>]
  bfbc2 decomp extract-names --out <file> [--opfor <dir>] [--bfopfor <dir>] [--private <dir>] [--old-symbols <file>] [--exe <file>]
  bfbc2 decomp gen-types --out <file> [--typeinfo <file>]
  bfbc2 decomp index [--db <dir>]
  bfbc2 decomp run <all|import|plan|apply|discover|confirm|dc1|export|measure|index> [--db <dir>] [--exe <file>] [--heap 9G] [--threads 4] [--timeout 90] [--skip FIRST-LAST] [--range FIRST-LAST]";

const PROJECT: &str = "BFBC2";
const PROGRAM: &str = "BFBC2Game.exe";
const WRITTEN: &[&str] = &["ghidra", "pseudo", "index", "logs"];

fn suite_root() -> PathBuf {
    if let Ok(exe) = env::current_exe() {
        for anc in exe.ancestors() {
            if anc.join("spec").join("typeinfo.json").is_file()
                && anc.join("tools").join("decomp").is_dir()
            {
                return anc.to_path_buf();
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        for anc in cwd.ancestors() {
            if anc.join("spec").join("typeinfo.json").is_file()
                && anc.join("tools").join("decomp").is_dir()
            {
                return anc.to_path_buf();
            }
        }
    }
    PathBuf::from(".")
}

fn sibling(suite: &Path, name: &str) -> PathBuf {
    for anc in suite.ancestors().skip(1) {
        let cand = anc.join(name);
        if cand.is_dir() && cand != suite {
            return cand;
        }
    }
    suite
        .parent()
        .map_or_else(|| PathBuf::from(name), |p| p.join(name))
}

fn default_db(suite: &Path) -> PathBuf {
    if let Ok(env_db) = env::var("BFBC2_DECOMP_DB")
        && !env_db.is_empty()
    {
        return PathBuf::from(env_db);
    }
    let rel = Path::new("battlefield-decomp-work").join("bfbc2-decomp");
    for anc in suite.ancestors().skip(1) {
        let cand = anc.join(&rel);
        if cand.is_dir() {
            return cand;
        }
    }
    suite
        .parent()
        .map_or_else(|| rel.clone(), |p| p.join(&rel))
}

fn default_opfor(suite: &Path) -> PathBuf {
    if let Ok(v) = env::var("OPFOR_ROOT")
        && !v.is_empty()
    {
        return PathBuf::from(v);
    }
    sibling(suite, "project-opfor-bfbc2")
}

fn in_git(p: &Path) -> Option<PathBuf> {
    for up in p.ancestors() {
        if up.join(".git").exists() {
            return Some(up.to_path_buf());
        }
    }
    None
}

fn is_private_repo(repo: &Path, db: &Path) -> bool {
    let git = repo.join(".git");
    if !git.is_dir() {
        return false;
    }
    // Accept either the repo root itself or a direct child directory (e.g. battlefield-decomp-work/bfbc2-decomp).
    let valid_loc = repo == db || db.parent() == Some(repo);
    if !valid_loc {
        return false;
    }
    let Ok(config) = fs::read_to_string(git.join("config")) else {
        return false;
    };
    if config.contains("[remote") {
        return false;
    }
    let gi_path = if db.join(".gitignore").is_file() {
        db.join(".gitignore")
    } else {
        repo.join(".gitignore")
    };
    let Ok(gi) = fs::read_to_string(gi_path) else {
        return false;
    };
    let ignored: Vec<String> = gi
        .lines()
        .map(|l| l.trim().trim_matches('/').to_owned())
        .collect();
    WRITTEN
        .iter()
        .all(|w| ignored.iter().any(|ig| ig == w || ig.ends_with(&format!("/{w}"))))
}

fn check_db_safety(db: &Path) -> Result<(), String> {
    let resolved = fs::canonicalize(db).unwrap_or_else(|_| db.to_path_buf());
    if let Some(repo) = in_git(&resolved)
        && !is_private_repo(&repo, &resolved)
    {
        return Err(format!(
            "refused: the database folder {} is inside the git checkout {}; it must stay outside every repo",
            db.display(),
            repo.display()
        ));
    }
    Ok(())
}

fn headless(db: &Path, heap: &str, args: &[String], log_name: &str) -> Result<i32, String> {
    let ghidra = env::var("BFBC2_GHIDRA")
        .ok()
        .filter(|s| !s.is_empty())
        .map_or_else(|| PathBuf::from(r"C:\Tools\ghidra_12.1.4_PUBLIC"), PathBuf::from);
    let bat = ghidra.join("support").join("analyzeHeadless.bat");
    if !bat.is_file() {
        return Err(format!("Ghidra headless launcher not found at {}", bat.display()));
    }
    let logs_dir = db.join("logs");
    fs::create_dir_all(&logs_dir).map_err(|e| format!("mkdir {}: {e}", logs_dir.display()))?;
    let log_path = logs_dir.join(log_name);
    let log_out = File::create(&log_path)
        .map_err(|e| format!("create {}: {e}", log_path.display()))?;
    let log_err = log_out
        .try_clone()
        .map_err(|e| format!("clone log handle: {e}"))?;

    let mut cmd = Command::new(&bat);
    cmd.arg(db.join("ghidra"))
        .arg(PROJECT)
        .args(args)
        .env("GHIDRA_HEADLESS_MAXMEM", heap)
        .stdout(Stdio::from(log_out))
        .stderr(Stdio::from(log_err));

    let status = cmd
        .status()
        .map_err(|e| format!("run {}: {e}", bat.display()))?;
    let code = status.code().unwrap_or(1);
    let preview: Vec<&str> = args.iter().take(3).map(String::as_str).collect();
    pystdio::emit(
        &format!(
            "{} ... exit {code} (log {})\n",
            preview.join(" "),
            log_path.display()
        ),
        "",
    );
    Ok(code)
}

fn next_val<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str, String> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| format!("missing value for {flag}"))
}

fn run_plan_cmd(suite: &Path, args: &[String]) -> Result<i32, String> {
    let mut db_arg: Option<PathBuf> = None;
    let mut opfor = default_opfor(suite);
    let mut bfopfor = sibling(suite, "battlefield-opfor");
    let mut old_symbols: Option<PathBuf> = None;
    let mut exe: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args.get(i).map(String::as_str) {
            Some("--db") => db_arg = Some(PathBuf::from(next_val(args, &mut i, "--db")?)),
            Some("--opfor") => opfor = PathBuf::from(next_val(args, &mut i, "--opfor")?),
            Some("--bfopfor") => bfopfor = PathBuf::from(next_val(args, &mut i, "--bfopfor")?),
            Some("--old-symbols") => {
                old_symbols = Some(PathBuf::from(next_val(args, &mut i, "--old-symbols")?));
            }
            Some("--exe") => exe = Some(PathBuf::from(next_val(args, &mut i, "--exe")?)),
            Some(other) => return Err(format!("unknown option {other}")),
            None => break,
        }
        i += 1;
    }
    let db = db_arg.unwrap_or_else(|| default_db(suite));
    check_db_safety(&db)?;
    let idx = db.join("index");
    let old_default = idx.join("old_project_symbols.jsonl");
    let old_ref = old_symbols
        .as_deref()
        .or_else(|| old_default.is_file().then_some(old_default.as_path()));
    let msg1 = extract_names::run_extract_names(&extract_names::ExtractOpts {
        suite,
        opfor: &opfor,
        bfopfor: &bfopfor,
        private_db: &db,
        old_symbols: old_ref,
        exe: exe.as_deref(),
        out: &idx.join("names.json"),
    })?;
    pystdio::emit(&format!("{msg1}\n"), "");
    let msg2 = gen_types::run_gen_types(
        &suite.join("spec").join("typeinfo.json"),
        &idx.join("types_plan.json"),
    )?;
    pystdio::emit(&format!("{msg2}\n"), "");
    Ok(0)
}

fn run_orchestrator(suite: &Path, args: &[String]) -> Result<i32, String> {
    let Some(step) = args.first().map(String::as_str) else {
        return Err(format!("missing step\n{USAGE}"));
    };
    let mut db_arg: Option<PathBuf> = None;
    let mut exe_arg = String::new();
    let mut heap = "9G".to_owned();
    let mut threads = 4usize;
    let mut timeout = 90usize;
    let mut skip = "0124F000-012BFFFF".to_owned();
    let mut range = String::new();

    let mut i = 1;
    while i < args.len() {
        match args.get(i).map(String::as_str) {
            Some("--db") => db_arg = Some(PathBuf::from(next_val(args, &mut i, "--db")?)),
            Some("--exe") => exe_arg = next_val(args, &mut i, "--exe")?.to_owned(),
            Some("--heap") => heap = next_val(args, &mut i, "--heap")?.to_owned(),
            Some("--threads") => {
                threads = next_val(args, &mut i, "--threads")?
                    .parse()
                    .map_err(|_| "invalid --threads".to_owned())?;
            }
            Some("--timeout") => {
                timeout = next_val(args, &mut i, "--timeout")?
                    .parse()
                    .map_err(|_| "invalid --timeout".to_owned())?;
            }
            Some("--skip") => skip = next_val(args, &mut i, "--skip")?.to_owned(),
            Some("--range") => range = next_val(args, &mut i, "--range")?.to_owned(),
            Some(other) => return Err(format!("unknown option {other}")),
            None => break,
        }
        i += 1;
    }

    let db = db_arg.unwrap_or_else(|| default_db(suite));
    check_db_safety(&db)?;
    let idx = db.join("index");
    fs::create_dir_all(&idx).map_err(|e| format!("mkdir {}: {e}", idx.display()))?;
    let scripts = suite.join("tools").join("decomp").join("ghidra_scripts");

    let steps: Vec<&str> = if step == "all" {
        vec!["import", "plan", "apply", "discover", "confirm", "export", "index"]
    } else {
        vec![step]
    };

    for s in steps {
        let rc = match s {
            "import" => {
                let exe = if exe_arg.is_empty() {
                    default_opfor(suite)
                        .join("game")
                        .join(PROGRAM)
                        .to_string_lossy()
                        .into_owned()
                } else {
                    exe_arg.clone()
                };
                fs::create_dir_all(db.join("ghidra"))
                    .map_err(|e| format!("mkdir ghidra: {e}"))?;
                headless(
                    &db,
                    &heap,
                    &[
                        "-import".to_owned(),
                        exe,
                        "-analysisTimeoutPerFile".to_owned(),
                        "10800".to_owned(),
                    ],
                    "import.log",
                )?
            }
            "plan" => {
                let mut pargs = vec!["--db".to_owned(), db.to_string_lossy().into_owned()];
                if !exe_arg.is_empty() {
                    pargs.push("--exe".to_owned());
                    pargs.push(exe_arg.clone());
                }
                run_plan_cmd(suite, &pargs)?
            }
            "apply" => headless(
                &db,
                &heap,
                &[
                    "-process".to_owned(),
                    PROGRAM.to_owned(),
                    "-noanalysis".to_owned(),
                    "-scriptPath".to_owned(),
                    scripts.to_string_lossy().into_owned(),
                    "-postScript".to_owned(),
                    "ApplyTypes.java".to_owned(),
                    idx.join("types_plan.json").to_string_lossy().into_owned(),
                    idx.join("types_report.json").to_string_lossy().into_owned(),
                    "-postScript".to_owned(),
                    "ApplyNames.java".to_owned(),
                    idx.join("names.json").to_string_lossy().into_owned(),
                    idx.join("names_applied.jsonl").to_string_lossy().into_owned(),
                ],
                "apply.log",
            )?,
            "discover" => {
                let parts: Vec<String> = skip
                    .replace("0x", "")
                    .split('-')
                    .map(ToOwned::to_owned)
                    .collect();
                let mut hargs = vec![
                    "-process".to_owned(),
                    PROGRAM.to_owned(),
                    "-noanalysis".to_owned(),
                    "-scriptPath".to_owned(),
                    scripts.to_string_lossy().into_owned(),
                    "-postScript".to_owned(),
                    "DiscoverFunctions.java".to_owned(),
                    idx.join("discover_report.json").to_string_lossy().into_owned(),
                    idx.join("discovered.jsonl").to_string_lossy().into_owned(),
                ];
                hargs.extend(parts);
                headless(&db, &heap, &hargs, "discover.log")?
            }
            "confirm" => {
                let parts: Vec<String> = skip
                    .replace("0x", "")
                    .split('-')
                    .map(ToOwned::to_owned)
                    .collect();
                let mut hargs = vec![
                    "-process".to_owned(),
                    PROGRAM.to_owned(),
                    "-noanalysis".to_owned(),
                    "-readOnly".to_owned(),
                    "-scriptPath".to_owned(),
                    scripts.to_string_lossy().into_owned(),
                    "-postScript".to_owned(),
                    "ConfirmFunctions.java".to_owned(),
                    idx.join("discovered.jsonl").to_string_lossy().into_owned(),
                    idx.join("provenance.jsonl").to_string_lossy().into_owned(),
                ];
                hargs.extend(parts);
                headless(&db, &heap, &hargs, "confirm.log")?
            }
            "dc1" => headless(
                &db,
                &heap,
                &[
                    "-process".to_owned(),
                    PROGRAM.to_owned(),
                    "-noanalysis".to_owned(),
                    "-scriptPath".to_owned(),
                    scripts.to_string_lossy().into_owned(),
                    "-postScript".to_owned(),
                    "RecoverClassesFromRTTIScript.java".to_owned(),
                    "-postScript".to_owned(),
                    "ApplyDc1.java".to_owned(),
                    idx.join("types_plan.json").to_string_lossy().into_owned(),
                    idx.join("dc1_report.json").to_string_lossy().into_owned(),
                ],
                "dc1.log",
            )?,
            "export" | "measure" => {
                let rng: Vec<String> = if !range.is_empty() && s == "export" {
                    range
                        .replace("0x", "")
                        .split('-')
                        .map(ToOwned::to_owned)
                        .collect()
                } else {
                    Vec::new()
                };
                if !rng.is_empty() {
                    let lo = rng
                        .first()
                        .and_then(|x| u32::from_str_radix(x, 16).ok())
                        .ok_or_else(|| "invalid --range start".to_owned())?;
                    let hi = rng
                        .get(1)
                        .and_then(|x| u32::from_str_radix(x, 16).ok())
                        .ok_or_else(|| "invalid --range end".to_owned())?;
                    if (lo & 0xFFFF) != 0 || (hi.wrapping_add(1) & 0xFFFF) != 0 {
                        return Err(
                            "refused: --range must start and end on 64 KiB boundaries".to_owned(),
                        );
                    }
                }
                let t_str = if s == "export" {
                    threads.to_string()
                } else {
                    "0".to_owned()
                };
                let log = if s == "measure" {
                    "measure.log".to_owned()
                } else if let Some(first) = rng.first() {
                    format!("export_{first}.log")
                } else {
                    "export.log".to_owned()
                };
                let mut hargs = vec![
                    "-process".to_owned(),
                    PROGRAM.to_owned(),
                    "-noanalysis".to_owned(),
                    "-readOnly".to_owned(),
                    "-scriptPath".to_owned(),
                    scripts.to_string_lossy().into_owned(),
                    "-postScript".to_owned(),
                    "ExportDb.java".to_owned(),
                    db.to_string_lossy().into_owned(),
                    t_str,
                    timeout.to_string(),
                ];
                hargs.extend(rng);
                headless(&db, &heap, &hargs, &log)?
            }
            "index" => {
                let msg = index::build_index(&db)?;
                pystdio::emit(&format!("{msg}\n"), "");
                0
            }
            other => return Err(format!("unknown step {other}\n{USAGE}")),
        };
        if rc != 0 {
            return Ok(rc);
        }
    }
    Ok(0)
}

fn run_query_cmd(suite: &Path, args: &[String]) -> Result<i32, String> {
    let mut db_arg: Option<PathBuf> = None;
    let mut q = index::QueryOpts {
        key: None,
        info: false,
        callers: false,
        callees: false,
        name: None,
        string: None,
        rule: None,
        stats: false,
        unconfirmed: false,
        all: false,
        limit: 50,
    };
    let mut i = 0;
    while i < args.len() {
        match args.get(i).map(String::as_str) {
            Some("-h" | "--help") => {
                pystdio::emit(&format!("{USAGE}\n"), "");
                return Ok(0);
            }
            Some("--db") => db_arg = Some(PathBuf::from(next_val(args, &mut i, "--db")?)),
            Some("--info") => q.info = true,
            Some("--callers") => q.callers = true,
            Some("--callees") => q.callees = true,
            Some("--name") => q.name = Some(next_val(args, &mut i, "--name")?.to_owned()),
            Some("--string") => q.string = Some(next_val(args, &mut i, "--string")?.to_owned()),
            Some("--rule") => q.rule = Some(next_val(args, &mut i, "--rule")?.to_owned()),
            Some("--stats") => q.stats = true,
            Some("--unconfirmed") => q.unconfirmed = true,
            Some("--all") => q.all = true,
            Some("--limit") => {
                q.limit = next_val(args, &mut i, "--limit")?
                    .parse()
                    .map_err(|_| "invalid --limit".to_owned())?;
            }
            Some(arg) if !arg.starts_with('-') && q.key.is_none() => q.key = Some(arg.to_owned()),
            Some(other) => return Err(format!("unknown argument {other}\n{USAGE}")),
            None => break,
        }
        i += 1;
    }
    let db_path = db_arg.unwrap_or_else(|| default_db(suite));
    let db = index::Db::open(&db_path)?;
    let (code, out) = db.query(&q)?;
    if code == 2 && out.is_empty() {
        pystdio::emit("", &format!("{USAGE}\n"));
        return Ok(2);
    }
    pystdio::emit(&out, "");
    Ok(code)
}

pub(crate) fn main(args: &[String]) -> ExitCode {
    let suite = suite_root();
    let res = match args.first().map(String::as_str) {
        None | Some("-h" | "--help") => {
            pystdio::emit(&format!("{USAGE}\n"), "");
            Ok(0)
        }
        Some("plan") => run_plan_cmd(&suite, args.get(1..).unwrap_or(&[])),
        Some("index") => {
            let rest = args.get(1..).unwrap_or(&[]);
            let db = if rest.first().map(String::as_str) == Some("--db") {
                rest.get(1)
                    .map(PathBuf::from)
                    .ok_or_else(|| "missing value for --db".to_owned())
            } else {
                Ok(default_db(&suite))
            };
            db.and_then(|d| {
                let msg = index::build_index(&d)?;
                pystdio::emit(&format!("{msg}\n"), "");
                Ok(0)
            })
        }
        Some("gen-types") => {
            let rest = args.get(1..).unwrap_or(&[]);
            let mut out: Option<PathBuf> = None;
            let mut ti = suite.join("spec").join("typeinfo.json");
            let mut i = 0;
            let mut err: Option<String> = None;
            while i < rest.len() {
                match rest.get(i).map(String::as_str) {
                    Some("--out") => match next_val(rest, &mut i, "--out") {
                        Ok(v) => out = Some(PathBuf::from(v)),
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    },
                    Some("--typeinfo") => match next_val(rest, &mut i, "--typeinfo") {
                        Ok(v) => ti = PathBuf::from(v),
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    },
                    Some(o) => {
                        err = Some(format!("unknown option {o}"));
                        break;
                    }
                    None => break,
                }
                i += 1;
            }
            match (err, out) {
                (Some(e), _) => Err(e),
                (None, None) => Err("missing --out".to_owned()),
                (None, Some(o)) => gen_types::run_gen_types(&ti, &o).map(|m| {
                    pystdio::emit(&format!("{m}\n"), "");
                    0
                }),
            }
        }
        Some("extract-names") => {
            let rest = args.get(1..).unwrap_or(&[]);
            let mut out: Option<PathBuf> = None;
            let mut opfor = default_opfor(&suite);
            let mut bfopfor = sibling(&suite, "battlefield-opfor");
            let mut private_db = default_db(&suite);
            let mut old_symbols: Option<PathBuf> = None;
            let mut exe: Option<PathBuf> = None;
            let mut i = 0;
            let mut err: Option<String> = None;
            while i < rest.len() {
                match rest.get(i).map(String::as_str) {
                    Some("--out") => match next_val(rest, &mut i, "--out") {
                        Ok(v) => out = Some(PathBuf::from(v)),
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    },
                    Some("--opfor") => match next_val(rest, &mut i, "--opfor") {
                        Ok(v) => opfor = PathBuf::from(v),
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    },
                    Some("--bfopfor") => match next_val(rest, &mut i, "--bfopfor") {
                        Ok(v) => bfopfor = PathBuf::from(v),
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    },
                    Some("--private") => match next_val(rest, &mut i, "--private") {
                        Ok(v) => private_db = PathBuf::from(v),
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    },
                    Some("--old-symbols") => match next_val(rest, &mut i, "--old-symbols") {
                        Ok(v) => old_symbols = Some(PathBuf::from(v)),
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    },
                    Some("--exe") => match next_val(rest, &mut i, "--exe") {
                        Ok(v) => exe = Some(PathBuf::from(v)),
                        Err(e) => {
                            err = Some(e);
                            break;
                        }
                    },
                    Some(o) => {
                        err = Some(format!("unknown option {o}"));
                        break;
                    }
                    None => break,
                }
                i += 1;
            }
            match (err, out) {
                (Some(e), _) => Err(e),
                (None, None) => Err("missing --out".to_owned()),
                (None, Some(o)) => extract_names::run_extract_names(&extract_names::ExtractOpts {
                    suite: &suite,
                    opfor: &opfor,
                    bfopfor: &bfopfor,
                    private_db: &private_db,
                    old_symbols: old_symbols.as_deref(),
                    exe: exe.as_deref(),
                    out: &o,
                })
                .map(|m| {
                    pystdio::emit(&format!("{m}\n"), "");
                    0
                }),
            }
        }
        Some("run") => run_orchestrator(&suite, args.get(1..).unwrap_or(&[])),
        Some(_) => run_query_cmd(&suite, args),
    };

    match res {
        Ok(code) => ExitCode::from(u8::try_from(code & 0xFF).unwrap_or(1)),
        Err(msg) => {
            pystdio::emit("", &format!("decomp: {msg}\n"));
            ExitCode::from(2)
        }
    }
}
