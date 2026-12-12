//! `bfbc2 data`: the data architecture's tools (round DA0, `docs/dev/explanation/data-root.md`, [`bc2_gamefs::data`]).
//!
//! ```text
//! bfbc2 data where <kind> <name>         where a registered data set is (data_path(kind, name))
//! bfbc2 data doctor [--full] [--json]    read-only: every set, its size, manifest and users; duplicates, stale
//!                                        scratch, links (dangerous ones), privacy, orphans, unregistered folders
//! bfbc2 data plan [--out <plan.json>] [--json]
//!                                        the migration as steps; writes the plan file only
//! bfbc2 data apply <plan.json> [--yes] [--done <ROUND>]... [--live <path>]... [--steps <n>] [--full]
//!                                        a reviewed plan carried out (without --yes: what would run, nothing done)
//! common: --data-root <folder>  --projects <folder>  --no-scan (doctor, plan: no walk of the projects folder)
//! ```
//!
//! Exit codes: 0 fine; 1 problems found (doctor), a step refused or failed (apply), or an error; 2 usage.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bc2_gamefs::data::{self, apply, doctor, plan, registry};

macro_rules! say {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}

const USAGE: &str = "usage: bfbc2 data where <kind> <name>\n       \
                     bfbc2 data doctor [--full] [--json] [--no-scan] [--sample <n>]\n       \
                     bfbc2 data plan [--out <plan.json>] [--json] [--no-scan]\n       \
                     bfbc2 data apply <plan.json> [--yes] [--done <ROUND>]... [--live <path>]... [--steps <n>] [--full]\n\
                     common: --data-root <folder> --projects <folder>\n\
                     The data root (BFBC2_DATA, settings data_root, else <projects>\\_data), its registry and the \
                     migration to it (docs/dev/explanation/data-root.md).\n";

fn fail(msg: &str) -> ExitCode {
    eprintln!("data: {}", data::anonymise_str(msg));
    ExitCode::from(1)
}

fn usage(msg: &str) -> ExitCode {
    eprint!("data: {msg}\n{USAGE}");
    ExitCode::from(2)
}

/// The arguments: positionals, flags, and repeatable values.
#[derive(Default)]
struct Args {
    pos: Vec<String>,
    flags: BTreeSet<String>,
    vals: Vec<(String, String)>,
}

const VALUED: [&str; 8] = [
    "--data-root",
    "--projects",
    "--out",
    "--done",
    "--live",
    "--steps",
    "--sample",
    "--large-gb",
];

fn parse(a: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = a.iter();
    while let Some(x) = it.next() {
        if VALUED.contains(&x.as_str()) {
            let v = it.next().ok_or(format!("{x} needs a value"))?;
            out.vals.push((x.clone(), v.clone()));
        } else if x.starts_with("--") {
            out.flags.insert(x.clone());
        } else {
            out.pos.push(x.clone());
        }
    }
    Ok(out)
}

impl Args {
    fn val(&self, k: &str) -> Option<&str> {
        self.vals.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    fn all(&self, k: &str) -> Vec<String> {
        self.vals
            .iter()
            .filter(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
            .collect()
    }
    fn has(&self, k: &str) -> bool {
        self.flags.contains(k)
    }
    fn unknown(&self, known: &[&str]) -> Option<String> {
        self.flags.iter().find(|f| !known.contains(&f.as_str())).cloned()
    }
}

fn doctor_opts(a: &Args) -> Result<doctor::Options, String> {
    let mut o = doctor::Options {
        full: a.has("--full"),
        scan_projects: !a.has("--no-scan"),
        ..doctor::Options::default()
    };
    if let Some(s) = a.val("--sample") {
        o.sample = s.parse().map_err(|_| format!("--sample {s}: not a number"))?;
    }
    if let Some(g) = a.val("--large-gb") {
        let v: f64 = g.parse().map_err(|_| format!("--large-gb {g}: not a number"))?;
        o.large = (v.max(0.0) * 1e9) as u64;
    }
    Ok(o)
}

fn json(v: &impl serde::Serialize) -> String {
    serde_json::to_value(v)
        .and_then(|v| serde_json::to_string_pretty(&v))
        .unwrap_or_default()
}

/// Runs `bfbc2 data <args>`.
#[allow(clippy::too_many_lines, reason = "one arm per command")]
pub fn main(args: &[String]) -> ExitCode {
    let Some((cmd, rest)) = args.split_first() else {
        return usage("which command?");
    };
    let a = match parse(rest) {
        Ok(a) => a,
        Err(e) => return usage(&e),
    };
    let (reg, from) = match registry::open(a.val("--data-root").map(Path::new), a.val("--projects").map(Path::new)) {
        Ok(x) => x,
        Err(e) => return fail(&e),
    };
    match cmd.as_str() {
        "where" => {
            let (kind, name) = match a.pos.as_slice() {
                [k, n] => (k.as_str(), n.as_str()),
                [kn] if kn.contains('/') => kn.split_once('/').unwrap_or_default(),
                _ => return usage("where <kind> <name>"),
            };
            match reg.data_path(kind, name) {
                Ok(p) => {
                    say!("{}", p.display());
                    ExitCode::SUCCESS
                }
                Err(e) => fail(&e),
            }
        }
        "doctor" => {
            if let Some(f) = a.unknown(&["--full", "--json", "--no-scan"]) {
                return usage(&format!("unknown option {f}"));
            }
            let o = match doctor_opts(&a) {
                Ok(o) => o,
                Err(e) => return usage(&e),
            };
            let r = doctor::run(&reg, from, &o);
            if a.has("--json") {
                say!("{}", json(&r));
            } else {
                say!("{}", doctor::render(&r).trim_end());
            }
            if r.problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        "plan" => {
            if let Some(f) = a.unknown(&["--json", "--no-scan"]) {
                return usage(&format!("unknown option {f}"));
            }
            let o = match doctor_opts(&a) {
                Ok(o) => plan::Options { doctor: o },
                Err(e) => return usage(&e),
            };
            let p = plan::compute(&reg, &o);
            let out = PathBuf::from(a.val("--out").unwrap_or("data-plan.json"));
            if let Err(e) = p.save(&out) {
                return fail(&e);
            }
            if a.has("--json") {
                say!("{}", json(&p));
            } else {
                say!("{}", plan::render(&p).trim_end());
                say!(
                    "plan written to {} - nothing was moved; review it, then: bfbc2 data apply {} --yes",
                    data::anonymise(&out),
                    data::anonymise(&out)
                );
            }
            ExitCode::SUCCESS
        }
        "apply" => {
            if let Some(f) = a.unknown(&["--yes", "--full"]) {
                return usage(&format!("unknown option {f}"));
            }
            let [file] = a.pos.as_slice() else {
                return usage("apply <plan.json>");
            };
            let pf = PathBuf::from(file);
            let p = match plan::Plan::load(&pf) {
                Ok(p) => p,
                Err(e) => return fail(&e),
            };
            let mut o = apply::Options {
                done_rounds: a.all("--done").into_iter().map(|r| r.to_uppercase()).collect(),
                live: a.all("--live").into_iter().map(PathBuf::from).collect(),
                full: a.has("--full"),
                ..apply::Options::default()
            };
            if let Some(n) = a.val("--steps") {
                match n.parse() {
                    Ok(n) => o.max_steps = n,
                    Err(_) => return usage(&format!("--steps {n}: not a number")),
                }
            }
            if !a.has("--yes") {
                let done: BTreeSet<usize> = apply::read_journal(&apply::journal_path(&pf))
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|e| e.state == "done")
                    .map(|e| e.step)
                    .collect();
                let left: Vec<&plan::Step> = p.steps.iter().filter(|s| !done.contains(&s.id)).collect();
                say!(
                    "{} of {} steps left; nothing done without --yes:",
                    left.len(),
                    p.steps.len()
                );
                let rest = plan::Plan {
                    steps: left.into_iter().cloned().collect(),
                    ..p
                };
                say!("{}", plan::render(&rest).trim_end());
                return ExitCode::SUCCESS;
            }
            match apply::run(&reg, &p, &pf, &o) {
                Ok(out) => {
                    for (id, how) in &out.recovered {
                        say!("step {id}: interrupted earlier, {how}");
                    }
                    say!("{} steps done now, {} done before", out.done.len(), out.already.len());
                    if let Some((id, why)) = &out.refused {
                        say!("step {id} refused: {}", data::anonymise_str(why));
                    }
                    if let Some((id, why)) = &out.failed {
                        say!("step {id} failed: {}", data::anonymise_str(why));
                    }
                    say!("journal: {}", data::anonymise(&apply::journal_path(&pf)));
                    if out.refused.is_some() || out.failed.is_some() {
                        ExitCode::from(1)
                    } else {
                        ExitCode::SUCCESS
                    }
                }
                Err(e) => fail(&e),
            }
        }
        other => usage(&format!("unknown command {other}")),
    }
}
