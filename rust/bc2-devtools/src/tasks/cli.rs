//! `bc2tools tasks`'s command line (the retired `tasks/build.py`'s, the same arguments and outputs).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::ops::{self, now_s};
use super::{
    Paths, Registry, board, dump_shards, find, parse_shards, problems, read_shards, roadmap, show, splice, tasks_md,
    write_shards,
};
pub use crate::Outcome;
use crate::text::{read_text, strip, write_text};

/// The usage text.
pub const USAGE: &str =
    "usage: bc2tools tasks                    write every generated file (ROADMAP.md's part, tasks/board.json,
                                         battlefield-opfor's docs/tasks/TASKS.md)
       bc2tools tasks --check            fail if the registry is invalid or a generated file is stale
       bc2tools tasks --fmt              rewrite tasks/registry/ in its canonical form, each task in its lane's
                                         file (after a hand edit)
       bc2tools tasks show <code>        print one task (its code, an alias or an old code)
       bc2tools tasks merge <code> [--date D] [--version V] [--actual-h X] [--tokens N]
                                         at a round's merge: Done, its CHANGELOG fragment, its version
       bc2tools tasks cut [--version X.Y.Z] [--date D]   release CHANGELOG's Unreleased as a version
       bc2tools tasks next [--top N]     the launchable rounds in priority order
       bc2tools tasks stale [--minutes M]   running rounds whose worktree went quiet (default 45)
       bc2tools tasks budget             est_h against actual_h per round and per priority group
options: --bfo <path> (default BFBC2_BFO_ROOT, else battlefield-opfor beside the suite); --strict-bfo (a stale
         battlefield-opfor TASKS.md fails --check); --suite <path> (default: the checkout holding the current folder)
";

const VALUED: [&str; 8] = [
    "--bfo",
    "--date",
    "--version",
    "--actual-h",
    "--tokens",
    "--top",
    "--minutes",
    "--suite",
];

fn opt<'a>(argv: &'a [String], name: &str) -> Option<&'a str> {
    let i = argv.iter().position(|a| a == name)?;
    argv.get(i + 1).map(String::as_str)
}

/// Every generated file: (path, text, whether it is battlefield-opfor's).
///
/// # Errors
/// VERSION or ROADMAP.md cannot be read, or ROADMAP.md has no markers.
pub fn outputs(reg: &Registry, paths: &Paths) -> Result<Vec<(PathBuf, String, bool)>, String> {
    let version = strip(&read_text(&paths.version()).map_err(|e| format!("VERSION: {e}"))?).to_owned();
    let road = read_text(&paths.roadmap()).map_err(|e| format!("ROADMAP.md: {e}"))?;
    let mut out = vec![
        (
            paths.roadmap(),
            splice(&road, &roadmap(reg, &version, &paths.suite))?,
            false,
        ),
        (paths.board(), board(reg), false),
    ];
    if paths.bfo.join("docs").join("tasks").is_dir() {
        out.push((paths.tasks_md(), tasks_md(reg, &version, &paths.suite), true));
    }
    Ok(out)
}

fn fail(o: &mut Outcome, msg: &str) -> Outcome {
    let _ = writeln!(o.stderr, "{msg}");
    o.code = 1;
    std::mem::take(o)
}

/// Run `bc2tools tasks <argv>` on the suite at `suite`; `today` is the local date (YYYY-MM-DD) for `--date`'s
/// default.
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "the command line's branches, as the Python's main()"
)]
pub fn run(argv: &[String], suite: &Path, today: &str) -> Outcome {
    let mut o = Outcome::default();
    if argv.iter().any(|a| a == "--help" || a == "-h") {
        o.stdout = USAGE.to_owned();
        return o;
    }
    let paths = Paths {
        suite: suite.to_path_buf(),
        bfo: super::bfo_root(suite, opt(argv, "--bfo")),
    };
    let shards = match read_shards(&paths.registry()) {
        Ok(t) => t,
        Err(e) => return fail(&mut o, &e),
    };
    let mut reg = match parse_shards(&shards) {
        Ok(r) => r,
        Err(e) => return fail(&mut o, &e),
    };
    let mut shards = shards;
    let date = opt(argv, "--date").unwrap_or(today).to_owned();
    let args: Vec<&str> = argv
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            !a.starts_with("--") && (*i == 0 || !argv.get(i - 1).is_some_and(|p| VALUED.contains(&p.as_str())))
        })
        .map(|(_, a)| a.as_str())
        .collect();
    let num = |name: &str, default: f64| -> Result<f64, String> {
        opt(argv, name).map_or(Ok(default), |v| {
            strip(v)
                .parse::<f64>()
                .map_err(|_| format!("{name}: not a number: {v}"))
        })
    };
    if argv.iter().any(|a| a == "--fmt") {
        if let Err(e) = write_shards(&paths.registry(), &dump_shards(&reg)) {
            return fail(&mut o, &e);
        }
        o.stdout.push_str("tasks/registry: canonical form written\n");
        return o;
    }
    match args.first().copied() {
        Some("show") => {
            let t = args.get(1).and_then(|c| find(&reg, c));
            match t {
                Some(t) => {
                    let _ = writeln!(o.stdout, "{}", show(t));
                }
                None => {
                    let rest: Vec<String> = args.iter().skip(1).map(|a| crate::text::repr(a)).collect();
                    let _ = writeln!(o.stdout, "no task [{}]", rest.join(", "));
                    o.code = 1;
                }
            }
            return o;
        }
        Some(cmd @ ("next" | "stale" | "budget")) => {
            o.code = match cmd {
                "next" => match num("--top", 5.0) {
                    Ok(top) => ops::cmd_next(
                        &reg,
                        top.max(0.0) as usize,
                        &ops::rounds_dir(&paths.suite),
                        now_s(),
                        &mut o.stdout,
                    ),
                    Err(e) => return fail(&mut o, &e),
                },
                "stale" => match num("--minutes", super::STALE_MIN) {
                    Ok(m) => ops::cmd_stale(
                        &reg,
                        m,
                        now_s(),
                        &ops::rounds_dir(&paths.suite),
                        &ops::acquire_processes(),
                        &mut o.stdout,
                    ),
                    Err(e) => return fail(&mut o, &e),
                },
                _ => ops::cmd_budget(&reg, &mut o.stdout),
            };
            return o;
        }
        Some(cmd @ ("merge" | "cut")) => {
            let r = if cmd == "merge" {
                let Some(code) = args.get(1) else {
                    o.stdout.push_str(
                        "usage: bc2tools tasks merge <code> [--date YYYY-MM-DD] [--version V] [--actual-h X] \
                         [--tokens N]\n",
                    );
                    o.code = 2;
                    return o;
                };
                let actual = match opt(argv, "--actual-h").map(|v| strip(v).parse::<f64>()) {
                    None => None,
                    Some(Ok(v)) => Some(v),
                    Some(Err(_)) => return fail(&mut o, "--actual-h: not a number"),
                };
                let tokens = match opt(argv, "--tokens").map(|v| strip(v).parse::<i64>()) {
                    None => None,
                    Some(Ok(v)) => Some(v),
                    Some(Err(_)) => return fail(&mut o, "--tokens: not a whole number"),
                };
                ops::merge(
                    &mut reg,
                    code,
                    &date,
                    opt(argv, "--version").unwrap_or(""),
                    actual,
                    tokens,
                    &paths,
                    &mut o.stdout,
                )
            } else {
                let version = match opt(argv, "--version") {
                    Some(v) => v.to_owned(),
                    None => match read_text(&paths.version()) {
                        Ok(v) => ops::next_minor(strip(&v)),
                        Err(e) => return fail(&mut o, &format!("VERSION: {e}")),
                    },
                };
                ops::cut(&mut reg, &version, &date, &paths, &mut o.stdout)
            };
            if let Err(e) = r {
                return fail(&mut o, &e);
            }
            shards = dump_shards(&reg);
            if let Err(e) = write_shards(&paths.registry(), &shards) {
                return fail(&mut o, &e);
            }
        }
        Some(other) => {
            let _ = writeln!(
                o.stdout,
                "unknown command {} (bc2tools tasks --help)",
                crate::text::repr(other)
            );
            o.code = 2;
            return o;
        }
        None => {}
    }
    let mut found = problems(&reg, &shards, &paths);
    let outs = match outputs(&reg, &paths) {
        Ok(x) => x,
        Err(e) => return fail(&mut o, &e),
    };
    let current = |p: &Path, new: &str| read_text(p).is_ok_and(|old| old == new);
    if argv.iter().any(|a| a == "--check") {
        let strict = argv.iter().any(|a| a == "--strict-bfo");
        let mut stale = Vec::new();
        for (path, new, is_bfo) in &outs {
            if !current(path, new) {
                if *is_bfo && !strict {
                    let _ = writeln!(
                        o.stdout,
                        "note: {} is behind the registry (run bc2tools tasks there, or --strict-bfo to fail)",
                        path.display()
                    );
                } else {
                    stale.push(path.display().to_string());
                }
            }
        }
        found.extend(stale.into_iter().map(|p| format!("{p}: stale (run: bc2tools tasks)")));
        for p in &found {
            let _ = writeln!(o.stdout, "FAIL {p}");
        }
        if found.is_empty() {
            let _ = writeln!(
                o.stdout,
                "ok   tasks: {} tasks valid, the generated files current",
                reg.task.len()
            );
        }
        o.code = i32::from(!found.is_empty());
        return o;
    }
    if !found.is_empty() {
        for p in &found {
            let _ = writeln!(o.stdout, "FAIL {p}");
        }
        o.code = 1;
        return o;
    }
    for (path, new, _) in &outs {
        if !current(path, new) {
            if let Err(e) = write_text(path, new) {
                return fail(&mut o, &format!("{}: {e}", path.display()));
            }
            let _ = writeln!(o.stdout, "wrote {}", path.display());
        }
    }
    o
}
