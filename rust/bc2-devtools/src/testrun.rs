//! `bc2tools test`: the suite's tiered test runner (the retired `run_tests.py`, ported in round TOOLS-RS1 for what
//! still exists after PX2-PX7 deleted the suite's Python on 2026-12-01).
//!
//! ```text
//! bc2tools test [quick | game | full] [-j N] [--only <name>] [--list] [--plan] [--no-game]
//! ```
//!
//! - `quick` (no game data): cargo fmt --check, clippy -D warnings, the workspace's tests built and run (every test
//!   not `#[ignore]`), the task registry's check (`bc2tools tasks --check`), the specification's
//!   (`bc2tools spec --check`), and the replayed goldens of `tests/goldens/` when their crate is there (round GOLD1).
//! - `game` (+ the game copy: battlefield-opfor, found as `bc2_gamefs::game::find_opfor` finds it): the tests marked
//!   `#[ignore = "game tier: ..."]`, the DBX and FBRB corpus tests (release), and the goldens' game-copy replays.
//! - `full`: the game tier (its other entries were Python tests; `--list` names them).
//!
//! Entries run `-j N` at a time (default half the CPU threads, at most 8); the cargo entries one at a time in their
//! listed order (they share the build folder's lock). One line per entry as it finishes, the failures' last 25 lines
//! at the end, exit code 1 if any failed. An entry whose last line starts with "skipped" ran nothing (no game copy, no
//! graphics adapter): it counts as skipped. `--plan` prints the schedule from the durations kept after each run
//! (`%LOCALAPPDATA%\bfbc2-tool-suite\bc2tools_test_times.json`) without running anything. `--no-game` runs the quick
//! tier's entries that need nothing but the checkout (CI).
//!
//! The entries `run_tests.py` had whose Python tests are gone are listed by `--list` as retired: nothing runs them.

use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Instant;

use crate::text::{Json, dumps, read_text, splitlines, strip};

/// The tiers, in order: each runs the ones before it too.
pub const TIERS: [&str; 3] = ["quick", "game", "full"];

/// What an entry runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `cargo <args>` in `rust/`
    Cargo(Vec<String>),
    /// `bc2tools tasks --check`, in process
    Tasks,
    /// `bc2tools spec --check`, in process
    Spec,
    /// an entry that cannot run here, with why (listed as skipped)
    Absent(String),
}

/// One entry of a tier.
#[derive(Debug, Clone)]
pub struct Entry {
    /// its stable key
    pub id: String,
    /// what it tests
    pub name: String,
    /// the tier that first runs it
    pub tier: &'static str,
    /// what it runs
    pub action: Action,
    /// it reads the game copy
    pub game: bool,
}

impl Entry {
    fn uses_cargo(&self) -> bool {
        matches!(self.action, Action::Cargo(_))
    }
}

fn cargo(args: &[&str]) -> Action {
    Action::Cargo(args.iter().map(|a| (*a).to_owned()).collect())
}

/// The goldens' crate of round GOLD1 (`tests/goldens/` replayed): the workspace member whose package name has
/// "golden" in it, if any.
#[must_use]
pub fn goldens_crate(suite: &Path) -> Option<String> {
    let rd = std::fs::read_dir(suite.join("rust")).ok()?;
    let mut found = Vec::new();
    for e in rd.filter_map(Result::ok) {
        let Ok(text) = read_text(&e.path().join("Cargo.toml")) else {
            continue;
        };
        let name = splitlines(&text).into_iter().find_map(|l| {
            strip(l)
                .strip_prefix("name = \"")
                .and_then(|r| r.strip_suffix('"'))
                .map(str::to_owned)
        });
        if let Some(n) = name.filter(|n| n.contains("golden")) {
            found.push(n);
        }
    }
    found.sort();
    found.into_iter().next()
}

/// Every entry, in the listed order.
#[must_use]
pub fn entries(suite: &Path) -> Vec<Entry> {
    let e = |id: &str, name: &str, tier: &'static str, action: Action, game: bool| Entry {
        id: id.to_owned(),
        name: name.to_owned(),
        tier,
        action,
        game,
    };
    let gold = goldens_crate(suite);
    let gold_action = |game: bool| match &gold {
        Some(c) if game => cargo(&["test", "-p", c, "--", "--ignored"]),
        Some(c) => cargo(&["test", "-p", c]),
        None => Action::Absent("round GOLD1's goldens crate is not in rust/ yet".to_owned()),
    };
    vec![
        e(
            "rust-fmt",
            "Rust core: cargo fmt --check",
            "quick",
            cargo(&["fmt", "--all", "--check"]),
            false,
        ),
        e(
            "rust-clippy",
            "Rust core: clippy, warnings as errors",
            "quick",
            cargo(&["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]),
            false,
        ),
        e(
            "rust-build",
            "Rust core: the tests built (cargo test --no-run)",
            "quick",
            cargo(&["test", "--workspace", "--no-run"]),
            false,
        ),
        e(
            "rust-quick",
            "Rust core: the quick tests of every crate (no whole levels; the task harness's too)",
            "quick",
            cargo(&["test", "--workspace"]),
            false,
        ),
        e(
            "tasks-registry",
            "the task registry: tasks/registry.toml valid and the generated files current (bc2tools tasks --check)",
            "quick",
            Action::Tasks,
            false,
        ),
        e(
            "spec-trace",
            "specification: rule index and citations (bc2tools spec --check)",
            "quick",
            Action::Spec,
            false,
        ),
        e(
            "goldens",
            "the retired Python tests' recorded answers replayed on synthetic inputs (tests/goldens/, GOLD1)",
            "quick",
            gold_action(false),
            false,
        ),
        e(
            "rust-game",
            "Rust core: the game tests (#[ignore = \"game tier: ...\"]: whole levels, the editor, levelwrite, the renderer)",
            "game",
            cargo(&[
                "test",
                "--workspace",
                "--",
                "--ignored",
                "--skip",
                "corpus_xml_matches_dbxedit",
                "--skip",
                "every_bundle_extracts",
            ]),
            true,
        ),
        e(
            "rust-dbx-corpus",
            "Rust DBX reader against DbxEdit, every fingerprinted file; every bundle extracted (release)",
            "game",
            cargo(&[
                "test",
                "--release",
                "-p",
                "bc2-formats",
                "--test",
                "corpus",
                "--test",
                "fbrb_corpus",
                "--",
                "--ignored",
                "--nocapture",
            ]),
            true,
        ),
        e(
            "goldens:game",
            "the retired Python tests' recorded answers replayed on the game copy (tests/goldens/ *_game, GOLD1)",
            "game",
            gold_action(true),
            true,
        ),
    ]
}

/// The entries `run_tests.py` had whose Python tests were deleted (PX2-PX7, 2026-12-01): (id, tier). `tasks-harness`
/// is not among them: its checks are bc2-devtools' cargo tests (rust-quick).
pub const RETIRED: &[(&str, &str)] = include!("testrun_retired.in");

#[derive(Debug, Clone)]
struct Opts {
    tier: &'static str,
    jobs: usize,
    only: Option<String>,
    list: bool,
    plan: bool,
    no_game: bool,
}

const USAGE: &str = "usage: bc2tools test [quick | game | full] [-j N] [--only <name>] [--list] [--plan] [--no-game] [--suite <folder>]\n";

fn parse(argv: &[String]) -> Result<Opts, String> {
    let threads = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    let mut o = Opts {
        tier: "quick",
        jobs: (threads / 2).clamp(1, 8),
        only: None,
        list: false,
        plan: false,
        no_game: false,
    };
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "quick" => o.tier = "quick",
            "game" => o.tier = "game",
            "full" => o.tier = "full",
            "-j" | "--jobs" => {
                o.jobs = it
                    .next()
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|n| *n >= 1)
                    .ok_or("-j needs a number of at least 1")?;
            }
            "--only" => o.only = Some(it.next().ok_or("--only needs a name")?.to_lowercase()),
            "--list" => o.list = true,
            "--plan" => o.plan = true,
            "--no-game" => o.no_game = true,
            other => return Err(format!("unknown argument {}", crate::text::repr(other))),
        }
    }
    Ok(o)
}

fn tier_index(t: &str) -> usize {
    TIERS.iter().position(|x| *x == t).unwrap_or(0)
}

/// The kept durations' file (id -> seconds).
fn times_file() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    base.join("bfbc2-tool-suite").join("bc2tools_test_times.json")
}

fn load_times() -> HashMap<String, f64> {
    read_text(&times_file())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| {
            v.as_object().map(|o| {
                o.iter()
                    .filter_map(|(k, v)| v.as_f64().map(|s| (k.clone(), s)))
                    .collect()
            })
        })
        .unwrap_or_default()
}

fn keep_times(passed: &[(String, f64)]) {
    if passed.is_empty() {
        return;
    }
    let mut all: BTreeMap<String, f64> = load_times().into_iter().collect();
    for (id, s) in passed {
        all.insert(id.clone(), *s);
    }
    let j = Json::Obj(all.into_iter().map(|(k, v)| (k, Json::Float(v))).collect());
    let f = times_file();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&f, dumps(&j, 1, true, true) + "\n");
}

fn guess(tier: &str) -> f64 {
    match tier {
        "quick" => 30.0,
        "game" => 600.0,
        _ => 1800.0,
    }
}

/// The next entry that may start: a non-cargo entry, or the first pending cargo entry when no cargo entry runs.
fn next_startable(chosen: &[&Entry], pending: &[usize], running: &[usize]) -> Option<usize> {
    let is_cargo = |i: &usize| chosen.get(*i).is_some_and(|e| e.uses_cargo());
    let cargo_busy = running.iter().any(is_cargo);
    let next_cargo = pending.iter().copied().find(is_cargo);
    pending
        .iter()
        .copied()
        .find(|i| !is_cargo(i) || (!cargo_busy && Some(*i) == next_cargo))
}

/// The schedule: (entry index, start, end) with `jobs` at a time and the cargo entries one at a time in order.
fn schedule(chosen: &[&Entry], jobs: usize, times: &HashMap<String, f64>) -> Vec<(usize, f64, f64)> {
    let dur = |e: &Entry| times.get(&e.id).copied().unwrap_or_else(|| guess(e.tier));
    let mut out = Vec::new();
    let mut running: Vec<(usize, f64)> = Vec::new(); // (index, end)
    let mut now = 0.0f64;
    let mut pending: Vec<usize> = (0..chosen.len()).collect();
    while !pending.is_empty() {
        let run_ix: Vec<usize> = running.iter().map(|r| r.0).collect();
        match next_startable(chosen, &pending, &run_ix) {
            Some(i) if running.len() < jobs => {
                let end = now + chosen.get(i).map_or(0.0, |e| dur(e));
                running.push((i, end));
                out.push((i, now, end));
                pending.retain(|p| *p != i);
            }
            _ => {
                let Some(pos) = running
                    .iter()
                    .enumerate()
                    .min_by(|a, b| a.1.1.total_cmp(&b.1.1))
                    .map(|(p, _)| p)
                else {
                    break;
                };
                now = running.remove(pos).1;
            }
        }
    }
    out
}

/// One entry's run: (passed, output, its last line, seconds).
type Ran = (bool, String, String, f64);

fn run_one(e: &Entry, suite: &Path, game: Option<&Path>) -> Ran {
    let t0 = Instant::now();
    let (ok, out) = match &e.action {
        Action::Cargo(args) => {
            let mut c = Command::new("cargo");
            c.args(args).current_dir(suite.join("rust"));
            if let Some(g) = game {
                let bfo = g.join("engine").is_dir() && g.join("modules").is_dir();
                c.env(if bfo { "BFO_ROOT" } else { "OPFOR_ROOT" }, g);
            }
            match c.output() {
                Ok(o) => (
                    o.status.success(),
                    String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr),
                ),
                Err(err) => (false, format!("cargo could not start: {err}")),
            }
        }
        Action::Tasks => {
            let o = crate::tasks::cli::run(&["--check".to_owned()], suite, "");
            (o.code == 0, o.stdout + &o.stderr)
        }
        Action::Spec => {
            let o = crate::spec::run(&["--check".to_owned()], suite);
            (o.code == 0, o.stdout + &o.stderr)
        }
        Action::Absent(why) => (true, format!("skipped: {why}")),
    };
    let last = splitlines(&out)
        .into_iter()
        .rev()
        .map(strip)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_owned();
    (ok, out, last, t0.elapsed().as_secs_f64())
}

fn is_skip(ok: bool, last: &str) -> bool {
    ok && last.to_lowercase().starts_with("skipped")
}

fn result_line(ok: bool, name: &str, secs: f64, last: &str) -> String {
    let tag = if is_skip(ok, last) {
        "skip"
    } else if ok {
        "ok  "
    } else {
        "FAIL"
    };
    let short: String = last.chars().take(90).collect();
    format!("{tag} {name:42} {secs:6.1} s   {short}")
}

macro_rules! say {
    ($($t:tt)*) => {{
        let mut so = std::io::stdout();
        let _ = writeln!(so, $($t)*);
        let _ = so.flush();
    }};
}

fn list(chosen: &[&Entry], skipped: &[(&Entry, String)], tier_i: usize) {
    for e in chosen {
        say!("{:6} {}  [{}]", e.tier, e.name, e.id);
    }
    for (e, why) in skipped {
        say!("skip   {}  ({why})", e.name);
    }
    let retired: Vec<&str> = RETIRED
        .iter()
        .filter(|(_, t)| tier_index(t) <= tier_i)
        .map(|(id, _)| *id)
        .collect();
    say!(
        "retired ({}): run_tests.py's entries whose Python tests were deleted with the suite's Python (PX2-PX7, \
         2026-12-01); nothing runs them (tasks-harness is bc2-devtools' cargo tests now):",
        retired.len()
    );
    for chunk in retired.chunks(8) {
        say!("  {}", chunk.join(", "));
    }
}

fn plan(chosen: &[&Entry], tier: &str, jobs: usize) {
    let times = load_times();
    let rows = schedule(chosen, jobs, &times);
    let known = chosen.iter().filter(|e| times.contains_key(&e.id)).count();
    say!(
        "Plan: {tier}, {} test(s), {jobs} at a time, the cargo entries one at a time",
        chosen.len()
    );
    say!(
        "durations: {known} of {} from {}; the others guessed (quick 30 s, game 600 s, full 1800 s)",
        chosen.len(),
        times_file().display()
    );
    say!("{:>7} {:>7}  test", "start", "end");
    for (i, s, e) in &rows {
        if let Some(x) = chosen.get(*i) {
            say!("{s:7.0} {e:7.0}  {}", x.name.chars().take(90).collect::<String>());
        }
    }
    let total = rows.iter().map(|p| p.2).fold(0.0, f64::max);
    let serial: f64 = rows.iter().map(|p| p.2 - p.1).sum();
    say!(
        "\nexpected wall-clock: {total:.0} s ({:.1} min); one at a time: {serial:.0} s ({:.1} min)",
        total / 60.0,
        serial / 60.0
    );
}

/// Run `bc2tools test <argv>` on the suite at `suite`; `game` is the game copy (battlefield-opfor) if found.
#[must_use]
pub fn run(argv: &[String], suite: &Path, game: Option<&Path>) -> i32 {
    if argv.iter().any(|a| a == "--help" || a == "-h") {
        let _ = std::io::stdout().write_all(USAGE.as_bytes());
        return 0;
    }
    let opts = match parse(argv) {
        Ok(o) => o,
        Err(e) => {
            let _ = std::io::stderr().write_all(format!("bc2tools test: {e}\n{USAGE}").as_bytes());
            return 2;
        }
    };
    if opts.no_game && opts.tier != "quick" {
        say!(
            "bc2tools test: --no-game runs the quick tier's game-free entries; the {} tier needs the game copy",
            opts.tier
        );
        return 2;
    }
    let all = entries(suite);
    let tier_i = tier_index(opts.tier);
    let in_tier: Vec<&Entry> = all
        .iter()
        .filter(|e| tier_index(e.tier) <= tier_i)
        .filter(|e| {
            opts.only
                .as_ref()
                .is_none_or(|o| e.name.to_lowercase().contains(o.as_str()) || e.id.contains(o.as_str()))
        })
        .collect();
    if let Some(o) = &opts.only
        && in_tier.is_empty()
    {
        let msg = format!(
            "bc2tools test: --only {} matches no test of the {} tier (bc2tools test {} --list names them)\n",
            crate::text::repr(o),
            opts.tier,
            opts.tier
        );
        let _ = std::io::stderr().write_all(msg.as_bytes());
        return 2;
    }
    let mut chosen: Vec<&Entry> = Vec::new();
    let mut skipped: Vec<(&Entry, String)> = Vec::new();
    for e in in_tier {
        if let Action::Absent(why) = &e.action {
            skipped.push((e, why.clone()));
        } else if e.game && opts.no_game {
            skipped.push((e, "needs the game copy (--no-game)".to_owned()));
        } else if e.game && game.is_none() {
            skipped.push((
                e,
                "no game copy: battlefield-opfor not found (BFO_ROOT, or beside the suite)".to_owned(),
            ));
        } else {
            chosen.push(e);
        }
    }
    if opts.list {
        list(&chosen, &skipped, tier_i);
        return 0;
    }
    if opts.plan {
        plan(&chosen, opts.tier, opts.jobs);
        return 0;
    }
    let mut head = format!("BFBC2 Tool Suite tests: {}, {} test(s)", opts.tier, chosen.len());
    if let Some(g) = game.filter(|_| chosen.iter().any(|e| e.game)) {
        head += &format!(", game copy at {}", g.display());
    }
    if opts.jobs > 1 {
        head += &format!(", {} at a time", opts.jobs);
    }
    if opts.no_game {
        head += ", game-free entries only";
    }
    say!("{head}");
    for (e, why) in &skipped {
        say!("skip {}: {why}", e.name);
    }
    let start = Instant::now();
    let results = run_all(&chosen, opts.jobs, suite, game);
    let mut failures = Vec::new();
    let mut no_data = Vec::new();
    let mut passed = Vec::new();
    for (i, e) in chosen.iter().enumerate() {
        let Some((ok, out, last, secs)) = results.get(&i) else {
            continue;
        };
        if is_skip(*ok, last) {
            no_data.push((e.name.clone(), last.clone()));
        } else if *ok {
            passed.push((e.id.clone(), *secs));
        } else {
            failures.push((e.name.clone(), out.clone()));
        }
    }
    keep_times(&passed);
    for (name, out) in &failures {
        say!("\n--- {name} (last 25 lines) ---");
        let lines = splitlines(out);
        say!(
            "{}",
            lines
                .get(lines.len().saturating_sub(25)..)
                .unwrap_or_default()
                .join("\n")
        );
    }
    if !no_data.is_empty() {
        say!(
            "\nskipped for want of data, a program or a graphics adapter ({}):",
            no_data.len()
        );
        for (name, last) in &no_data {
            say!("  {name}: {}", last.chars().take(110).collect::<String>());
        }
    }
    let n_passed = chosen.len() - failures.len() - no_data.len();
    let mut total = format!(
        "{n_passed} of {} passed in {:.0} s",
        chosen.len(),
        start.elapsed().as_secs_f64()
    );
    if !no_data.is_empty() {
        total += &format!("; {} skipped (ran nothing: listed above)", no_data.len());
    }
    if !skipped.is_empty() {
        total += &format!("; {} left out (listed at the start)", skipped.len());
    }
    say!("\n{total}");
    i32::from(!failures.is_empty())
}

/// Run the entries `jobs` at a time, the cargo entries one at a time in order; one line each as it finishes.
fn run_all(chosen: &[&Entry], jobs: usize, suite: &Path, game: Option<&Path>) -> HashMap<usize, Ran> {
    let (tx, rx) = mpsc::channel::<(usize, Ran)>();
    let mut results: HashMap<usize, Ran> = HashMap::new();
    let mut pending: Vec<usize> = (0..chosen.len()).collect();
    let mut running: Vec<usize> = Vec::new();
    std::thread::scope(|scope| {
        loop {
            while running.len() < jobs {
                let Some(i) = next_startable(chosen, &pending, &running) else {
                    break;
                };
                pending.retain(|p| *p != i);
                running.push(i);
                let Some(e) = chosen.get(i).copied() else { continue };
                let tx = tx.clone();
                scope.spawn(move || {
                    let r = run_one(e, suite, game);
                    let _ = tx.send((i, r));
                });
            }
            if running.is_empty() {
                break;
            }
            let Ok((i, r)) = rx.recv() else { break };
            running.retain(|x| *x != i);
            if let Some(e) = chosen.get(i) {
                say!("{}", result_line(r.0, &e.name, r.3, &r.2));
            }
            results.insert(i, r);
        }
    });
    results
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;

    fn entry(id: &str, cargo_: bool) -> Entry {
        Entry {
            id: id.to_owned(),
            name: id.to_owned(),
            tier: "quick",
            action: if cargo_ { cargo(&["x"]) } else { Action::Tasks },
            game: false,
        }
    }

    #[test]
    fn cargo_entries_run_one_at_a_time_in_order() {
        let es = [entry("a", true), entry("b", true), entry("c", false)];
        let refs: Vec<&Entry> = es.iter().collect();
        let times: HashMap<String, f64> = [("a", 10.0), ("b", 5.0), ("c", 3.0)]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        assert_eq!(
            schedule(&refs, 4, &times),
            vec![(0, 0.0, 10.0), (2, 0.0, 3.0), (1, 10.0, 15.0)]
        );
        assert_eq!(
            schedule(&refs, 1, &times),
            vec![(0, 0.0, 10.0), (1, 10.0, 15.0), (2, 15.0, 18.0)]
        );
    }

    #[test]
    fn options_and_tiers() {
        let o = parse(&["game".into(), "-j".into(), "3".into(), "--only".into(), "Spec".into()]);
        let o = o.unwrap();
        assert_eq!((o.tier, o.jobs, o.only.as_deref()), ("game", 3, Some("spec")));
        assert!(parse(&["--bogus".into()]).is_err());
        assert!(parse(&["-j".into(), "0".into()]).is_err());
        let es = entries(Path::new("."));
        assert!(es.iter().all(|e| TIERS.contains(&e.tier)));
        assert!(es.iter().any(|e| e.id == "goldens") && es.iter().any(|e| e.id == "goldens:game"));
        assert!(RETIRED.iter().all(|(id, _)| es.iter().all(|e| e.id != *id)));
        assert!(!RETIRED.iter().any(|(id, _)| *id == "tasks-harness"));
        assert_eq!(RETIRED.len(), 248);
    }

    #[test]
    fn goldens_entry_follows_its_crate() {
        let dir = std::env::temp_dir().join(format!("bc2-devtools-gold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let krate = dir.join("rust").join("bc2-goldens");
        std::fs::create_dir_all(&krate).unwrap();
        assert!(goldens_crate(&dir).is_none());
        std::fs::write(krate.join("Cargo.toml"), "[package]\nname = \"bc2-goldens\"\n").unwrap();
        assert_eq!(goldens_crate(&dir).as_deref(), Some("bc2-goldens"));
        let es = entries(&dir);
        let g = es.iter().find(|e| e.id == "goldens:game").map(|e| e.action.clone());
        assert_eq!(g, Some(cargo(&["test", "-p", "bc2-goldens", "--", "--ignored"])));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn result_lines_and_skips() {
        assert!(is_skip(true, "skipped: no game copy"));
        assert!(!is_skip(false, "skipped: no game copy"));
        assert_eq!(
            result_line(true, "x", 1.25, "done"),
            format!("ok   {:42} {:6.1} s   done", "x", 1.25)
        );
    }
}
