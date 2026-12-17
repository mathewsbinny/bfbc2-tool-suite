//! `bc2tools test`: the suite's tiered test runner (the retired `run_tests.py`, ported in round TOOLS-RS1 for what
//! still exists after PX2-PX7 deleted the suite's Python on 2026-12-01).
//!
//! ```text
//! bc2tools test [quick | game | full] [-j N] [--only <name>] [--list] [--plan] [--no-game] [--strict]
//! ```
//!
//! - `quick` (no game data): cargo fmt --check, clippy -D warnings, the workspace's tests built and run (every test
//!   not `#[ignore]`), the task registry's check (`bc2tools tasks --check`) and the specification's
//!   (`bc2tools spec --check`).
//! - `game` (+ the game copy: battlefield-opfor, found as `bc2_gamefs::game::find_opfor` finds it): the tests marked
//!   `#[ignore = "game tier: ..."]` and the DBX and FBRB corpus tests (release). A test ignored for another reason
//!   runs in no tier (round TEST-PRUNE2): `#[ignore = "blocked: <TASK>: ..."]` waits for that task (the test is its
//!   proof), `#[ignore = "tool: ..."]` is a recorder or a measurement run by hand; [`not_in_a_tier`] finds them.
//!   Round SUITE-NIGHT (TEST-DATA2): the game tier also runs battlefield-opfor's own game tier (its
//!   `tools/game_tier.ps1` in the game copy, `BFO_ROOT` set to it) and xenolith's `frostbite-core` bundle round trip
//!   (`tests/bundle_roundtrip.rs`, release) in the xenolith checkout ([`find_xenolith`]) on the retail BFBC2's `menu`
//!   and `levels/mp_005` bundles (`FROSTBITE_ROUNDTRIP_DIRS` when set). `--strict` makes a test that finds no data fail
//!   instead of printing `game tier: SKIPPED: <why>` (`BFO_GAME_TIER_STRICT=1`, `XENOLITH_GAME_TIER_STRICT=1`).
//! - `full`: the game tier.
//!
//! Entries run `-j N` at a time (default half the CPU threads, at most 8); the cargo entries one at a time in their
//! listed order (they share the build folder's lock). One line per entry as it finishes, the failures' last 25 lines
//! at the end, exit code 1 if any failed. An entry whose last line starts with "skipped" ran nothing (no game copy, no
//! graphics adapter): it counts as skipped. `--plan` prints the schedule from the durations kept after each run
//! (`%LOCALAPPDATA%\bfbc2-tool-suite\bc2tools_test_times.json`) without running anything. `--no-game` runs the quick
//! tier's entries that need nothing but the checkout (CI).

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
    /// battlefield-opfor's game tier: its `tools/game_tier.ps1` in the game copy (round SUITE-NIGHT, TEST-DATA2)
    BfoGameTier,
    /// xenolith's `frostbite-core` bundle round trip on real bundles, in the xenolith checkout (round SUITE-NIGHT)
    XenolithRoundtrip,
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
        matches!(
            self.action,
            Action::Cargo(_) | Action::BfoGameTier | Action::XenolithRoundtrip
        )
    }
}

/// Where the game tier's data and the other repos are (`bc2tools test` finds them; round SUITE-NIGHT).
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// the game copy: battlefield-opfor's checkout with its install (`bc2_gamefs::game::find_opfor`)
    pub game: Option<PathBuf>,
    /// the retail BFBC2 install, read only (`bc2_gamefs::game::retail_install`)
    pub retail: Option<PathBuf>,
    /// a xenolith checkout ([`find_xenolith`])
    pub xenolith: Option<PathBuf>,
}

/// The variable naming a xenolith checkout for the game tier.
pub const XENOLITH_VAR: &str = "XENOLITH_ROOT";
/// The variable xenolith's bundle round trip reads its folders from (`;`-separated).
pub const ROUNDTRIP_VAR: &str = "FROSTBITE_ROUNDTRIP_DIRS";
/// The retail BFBC2's folders the bundle round trip reads by default: the menu's 17 bundles and one level's 4
/// (round XM3 proved both; the whole `Dist/win32` takes about 11 minutes).
pub const ROUNDTRIP_DEFAULTS: [&str; 2] = ["Dist/win32/menu", "Dist/win32/levels/mp_005"];

/// A xenolith checkout: `XENOLITH_ROOT`, else the first `xenolith` folder beside the suite or above it (a round's
/// worktrees sit side by side in `_rounds/<round>/`) that holds `engines/frostbite-core`.
#[must_use]
pub fn find_xenolith(suite: &Path) -> Option<PathBuf> {
    let is_xenolith = |p: &Path| p.join("engines").join("frostbite-core").join("Cargo.toml").is_file();
    if let Some(v) = std::env::var_os(XENOLITH_VAR).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v)).filter(|p| is_xenolith(p));
    }
    let suite = suite.canonicalize().unwrap_or_else(|_| suite.to_path_buf());
    suite
        .ancestors()
        .skip(1)
        .map(|a| a.join("xenolith"))
        .find(|p| is_xenolith(p))
}

/// The folders the bundle round trip reads: `FROSTBITE_ROUNDTRIP_DIRS` when set, else [`ROUNDTRIP_DEFAULTS`] below
/// the retail install, those that exist. None: no folder.
fn roundtrip_dirs(retail: Option<&Path>) -> Option<String> {
    if let Some(v) = std::env::var_os(ROUNDTRIP_VAR).filter(|v| !v.is_empty()) {
        return Some(v.to_string_lossy().into_owned());
    }
    let r = retail?;
    let dirs: Vec<String> = ROUNDTRIP_DEFAULTS
        .iter()
        .map(|d| r.join(d))
        .filter(|d| d.is_dir())
        .map(|d| d.display().to_string())
        .collect();
    (!dirs.is_empty()).then(|| dirs.join(";"))
}

/// The output's `game tier: SKIPPED: <why>` lines (bfo's and xenolith's tests print them when their data is missing).
fn game_tier_skips(out: &str) -> usize {
    splitlines(out)
        .iter()
        .filter(|l| strip(l).starts_with("game tier: SKIPPED:"))
        .count()
}

/// A shell for a repository's PowerShell script: `pwsh` when present, else Windows PowerShell.
fn powershell(script: &Path, args: &[&str]) -> Command {
    let pwsh = Command::new("pwsh")
        .arg("-NoProfile")
        .arg("-Command")
        .arg("exit 0")
        .output()
        .is_ok_and(|o| o.status.success());
    let mut c = Command::new(if pwsh { "pwsh" } else { "powershell" });
    c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .args(args);
    c
}

/// A command's (passed, stdout + stderr).
fn output_of(mut c: Command, what: &str) -> (bool, String) {
    match c.output() {
        Ok(o) => (
            o.status.success(),
            String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr),
        ),
        Err(err) => (false, format!("{what} could not start: {err}")),
    }
}

fn cargo(args: &[&str]) -> Action {
    Action::Cargo(args.iter().map(|a| (*a).to_owned()).collect())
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
    let mut game_args: Vec<String> = ["test", "--workspace", "--", "--ignored"]
        .iter()
        .map(|a| (*a).to_owned())
        .collect();
    // the corpus tests run in release (rust-dbx-corpus); the blocked and tool tests in no tier
    let skips = [
        "corpus_xml_matches_dbxedit".to_owned(),
        "every_bundle_extracts".to_owned(),
    ];
    for name in skips.into_iter().chain(not_in_a_tier(suite)) {
        game_args.push("--skip".to_owned());
        game_args.push(name);
    }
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
            "the task registry: tasks/registry/ valid and the generated files current (bc2tools tasks --check)",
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
            "rust-game",
            "Rust core: the game tests (#[ignore = \"game tier: ...\"]: whole levels, the editor, levelwrite, the renderer)",
            "game",
            Action::Cargo(game_args),
            true,
        ),
        e(
            "bfo-game",
            "battlefield-opfor: its game tier (tools/game_tier.ps1 in the game copy, BFO_ROOT set to it)",
            "game",
            Action::BfoGameTier,
            true,
        ),
        e(
            "xenolith-bundle-roundtrip",
            "xenolith: frostbite-core's bundle round trip on the retail BFBC2's menu and mp_005 bundles (release)",
            "game",
            Action::XenolithRoundtrip,
            false,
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
    ]
}

/// The `#[ignore]`d tests of the workspace (`rust/`) that no tier runs (round TEST-PRUNE2): those whose ignore reason
/// starts with `blocked:` (a task's proof, waiting for that task) or `tool:` (a recorder or a measurement run by
/// hand). Each test's function name, as `--skip` takes it; sorted, each once.
#[must_use]
pub fn not_in_a_tier(suite: &Path) -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if e.file_name() != "target" {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs")
                && let Ok(text) = read_text(&p)
            {
                out.extend(not_in_a_tier_of(&text));
            }
        }
    }
    let mut out = Vec::new();
    walk(&suite.join("rust"), &mut out);
    out.sort();
    out.dedup();
    out
}

/// [`not_in_a_tier`] for one source file's text: the function after each `#[ignore = "blocked: ` or
/// `#[ignore = "tool: ` (within the next few lines: other attributes and `// spec:` lines may come between).
fn not_in_a_tier_of(text: &str) -> Vec<String> {
    let lines = splitlines(text);
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let l = strip(l);
        if !(l.starts_with("#[ignore = \"blocked:") || l.starts_with("#[ignore = \"tool:")) {
            continue;
        }
        let name = lines.iter().skip(i + 1).take(6).find_map(|n| {
            let n = strip(n);
            let rest = n.strip_prefix("fn ").or_else(|| n.strip_prefix("async fn "))?;
            let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
            rest.get(..end).map(str::to_owned)
        });
        out.extend(name);
    }
    out
}

/// What a run does: run the entries, or list them (`--list`), or print their schedule (`--plan`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Show {
    Run,
    List,
    Plan,
}

#[derive(Debug, Clone)]
struct Opts {
    tier: &'static str,
    jobs: usize,
    only: Option<String>,
    show: Show,
    no_game: bool,
    strict: bool,
}

const USAGE: &str = "usage: bc2tools test [quick | game | full] [-j N] [--only <name>] [--list] [--plan] [--no-game] [--strict] [--suite <folder>]\n";

fn parse(argv: &[String]) -> Result<Opts, String> {
    let threads = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    let mut o = Opts {
        tier: "quick",
        jobs: (threads / 2).clamp(1, 8),
        only: None,
        show: Show::Run,
        no_game: false,
        strict: false,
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
            "--list" => o.show = Show::List,
            "--plan" if o.show == Show::Run => o.show = Show::Plan,
            "--plan" => {}
            "--no-game" => o.no_game = true,
            "--strict" => o.strict = true,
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

fn run_one(e: &Entry, suite: &Path, places: &Places, strict: bool) -> Ran {
    let t0 = Instant::now();
    let game = places
        .game
        .as_deref()
        .filter(|g| g.join("engine").is_dir() && g.join("modules").is_dir());
    let (ok, out) = match &e.action {
        Action::Cargo(args) => {
            let mut c = Command::new("cargo");
            c.args(args).current_dir(suite.join("rust"));
            // round REPO-05: battlefield-opfor only (the retired OPFOR_ROOT is gone; another root, a game install, is
            // found by the tests themselves)
            if let Some(g) = game {
                c.env("BFO_ROOT", g);
            }
            output_of(c, "cargo")
        }
        Action::BfoGameTier => {
            let script = game.map(|g| g.join("tools").join("game_tier.ps1"));
            match (game, script.filter(|s| s.is_file())) {
                (Some(g), Some(script)) => {
                    let mut c = powershell(&script, if strict { &["-Strict"] } else { &[] });
                    c.current_dir(g).env("BFO_ROOT", g);
                    output_of(c, "PowerShell")
                }
                _ => (
                    true,
                    "skipped: the game copy holds no tools/game_tier.ps1 (a battlefield-opfor checkout has it)"
                        .to_owned(),
                ),
            }
        }
        Action::XenolithRoundtrip => match (&places.xenolith, roundtrip_dirs(places.retail.as_deref())) {
            (None, _) => (
                !strict,
                format!("skipped: no xenolith checkout ({XENOLITH_VAR}, or a xenolith folder beside the suite)"),
            ),
            (Some(_), None) => (
                !strict,
                format!(
                    "skipped: no bundles to read ({ROUNDTRIP_VAR} unset and no retail BFBC2 install: BFBC2_RETAIL, \
                     or the data registry's bfbc2-retail)"
                ),
            ),
            (Some(x), Some(dirs)) => {
                let mut c = Command::new("cargo");
                c.args([
                    "test",
                    "--release",
                    "--locked",
                    "-p",
                    "frostbite-core",
                    "--test",
                    "bundle_roundtrip",
                    "--",
                    "--ignored",
                    "--nocapture",
                ])
                .current_dir(x)
                .env(ROUNDTRIP_VAR, dirs);
                if strict {
                    c.env("XENOLITH_GAME_TIER_STRICT", "1");
                }
                output_of(c, "cargo")
            }
        },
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
    let mut last = splitlines(&out)
        .into_iter()
        .rev()
        .map(strip)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_owned();
    let skips = game_tier_skips(&out);
    if ok && skips > 0 && !last.to_lowercase().starts_with("skipped") {
        last = format!("{skips} game-tier test(s) SKIPPED for want of data; {last}");
    }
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

fn list(chosen: &[&Entry], skipped: &[(&Entry, String)]) {
    for e in chosen {
        say!("{:6} {}  [{}]", e.tier, e.name, e.id);
    }
    for (e, why) in skipped {
        say!("skip   {}  ({why})", e.name);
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

/// Run `bc2tools test <argv>` on the suite at `suite`; `places` holds the game copy (battlefield-opfor), the retail
/// install and the xenolith checkout, each if found.
#[must_use]
pub fn run(argv: &[String], suite: &Path, places: &Places) -> i32 {
    let game = places.game.as_deref();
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
    if opts.show == Show::List {
        list(&chosen, &skipped);
        return 0;
    }
    if opts.show == Show::Plan {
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
    let results = run_all(&chosen, opts.jobs, suite, places, opts.strict);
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
fn run_all(chosen: &[&Entry], jobs: usize, suite: &Path, places: &Places, strict: bool) -> HashMap<usize, Ran> {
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
                    let r = run_one(e, suite, places, strict);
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
        assert!(!es.iter().any(|e| e.id.contains("golden")));
        let o = parse(&["game".into(), "--strict".into()]).unwrap();
        assert!(o.strict);
        // round SUITE-NIGHT (TEST-DATA2): bfo's tier and xenolith's round trip ride the game tier, one cargo at a time
        for id in ["bfo-game", "xenolith-bundle-roundtrip"] {
            let x = es.iter().find(|e| e.id == id).unwrap();
            assert_eq!(x.tier, "game");
            assert!(x.uses_cargo());
        }
    }

    #[test]
    fn blocked_and_tool_tests_are_in_no_tier() {
        let text = "#[test]
#[ignore = \"blocked: TOOL-11: the export reader\"]
// spec: X-1
fn a_blocked_one() {}
\
                    #[test]
#[ignore = \"game tier: whole levels\"]
fn a_game_one() {}
\
                    #[test]
#[ignore = \"tool: a recorder\"]
#[allow(unused)]
fn a_tool_one() {}
";
        assert_eq!(not_in_a_tier_of(text), ["a_blocked_one", "a_tool_one"]);
        let es = entries(Path::new("."));
        let Some(Action::Cargo(args)) = es.iter().find(|e| e.id == "rust-game").map(|e| e.action.clone()) else {
            panic!("no rust-game entry");
        };
        assert!(
            args.windows(2)
                .any(|w| w[0] == "--skip" && w[1] == "every_bundle_extracts")
        );
    }

    #[test]
    fn result_lines_and_skips() {
        assert!(is_skip(true, "skipped: no game copy"));
        let out = "running 2 tests\n game tier: SKIPPED: no data\ngame tier: unset, reading x\ntest result: ok";
        assert_eq!(game_tier_skips(out), 1);
        assert!(!is_skip(false, "skipped: no game copy"));
        assert_eq!(
            result_line(true, "x", 1.25, "done"),
            format!("ok   {:42} {:6.1} s   done", "x", 1.25)
        );
    }
}
