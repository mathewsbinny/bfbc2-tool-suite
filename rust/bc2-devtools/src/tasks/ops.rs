//! The commands that change the registry (merge, cut) and the agent harness's reports (next, stale, budget; round
//! HARN1).

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::SystemTime;

use regex::Regex;
use toml::Value;

use super::render::{cell, clip, open_key, ranks};
use super::{Paths, Registry, SLOT_STALE_MIN, SLOTS, Task, by_id, field, fs, index, list, s};
use crate::text::{float_g, read_text, splitlines, strip, write_text};

macro_rules! say {
    ($out:expr, $($t:tt)*) => {{
        let _ = writeln!($out, $($t)*);
    }};
}

#[allow(clippy::expect_used, reason = "constant patterns")]
static NEXT_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^## \[").expect("pattern"));
#[allow(clippy::expect_used, reason = "constant patterns")]
static REMOVED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^### Removed").expect("pattern"));

/// Seconds since the epoch.
#[must_use]
pub fn now_s() -> f64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn mtime(p: &Path) -> Option<f64> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    m.duration_since(SystemTime::UNIX_EPOCH).ok().map(|d| d.as_secs_f64())
}

/// Python's `sum()` of floats (3.12+: Neumaier's compensated sum).
fn fsum(xs: impl IntoIterator<Item = f64>) -> f64 {
    let (mut hi, mut lo) = (0.0f64, 0.0f64);
    for x in xs {
        let t = hi + x;
        if hi.abs() >= x.abs() {
            lo += (hi - t) + x;
        } else {
            lo += (x - t) + hi;
        }
        hi = t;
    }
    if lo != 0.0 && lo.is_finite() { hi + lo } else { hi }
}

// ------------------------------------------------------------------------------------- merge-time CHANGELOG steps

fn section_span(text: &str, heading: &str) -> Result<(usize, usize), String> {
    let a = text
        .find(heading)
        .ok_or_else(|| format!("CHANGELOG.md has no {}", crate::text::repr(heading)))?
        + heading.len();
    let b = NEXT_VERSION.find_at(text, a).map_or(text.len(), |m| m.start());
    Ok((a, b))
}

/// One Added / Changed / Fixed / Removed list each, the lead paragraphs first.
#[must_use]
pub fn consolidate(body: &str) -> String {
    let mut lead: Vec<&str> = Vec::new();
    let mut parts: Vec<(String, Vec<&str>)> = Vec::new();
    let mut cur: Option<usize> = None;
    for line in splitlines(body.trim_matches('\n')) {
        if let Some(h) = line.strip_prefix("### ") {
            let h = strip(h).to_owned();
            let i = if let Some(i) = parts.iter().position(|(k, _)| *k == h) {
                i
            } else {
                parts.push((h, Vec::new()));
                parts.len() - 1
            };
            cur = Some(i);
        } else if let Some(p) = cur.and_then(|i| parts.get_mut(i)) {
            p.1.push(line);
        } else {
            lead.push(line);
        }
    }
    const MAIN: [&str; 4] = ["Added", "Changed", "Fixed", "Removed"];
    let mut order: Vec<&(String, Vec<&str>)> = MAIN.iter().filter_map(|h| parts.iter().find(|(k, _)| k == h)).collect();
    order.extend(parts.iter().filter(|(k, _)| !MAIN.contains(&k.as_str())));
    let mut out = lead.join("\n").trim_matches('\n').to_owned();
    for (h, items) in order {
        let items = items.join("\n");
        let _ = write!(out, "\n\n### {h}\n\n{}", items.trim_matches('\n'));
    }
    out.trim_matches('\n').to_owned()
}

fn read(p: &Path) -> Result<String, String> {
    read_text(p).map_err(|e| format!("{}: {e}", p.display()))
}

fn write(p: &Path, text: &str) -> Result<(), String> {
    write_text(p, text).map_err(|e| format!("{}: {e}", p.display()))
}

/// Release CHANGELOG's Unreleased as `version`.
///
/// # Errors
/// CHANGELOG.md has no Unreleased section, it is empty, or a file cannot be read or written.
pub fn cut(reg: &mut Registry, version: &str, date: &str, paths: &Paths, out: &mut String) -> Result<(), String> {
    let text = read(&paths.changelog())?;
    let (a, b) = section_span(&text, "## [Unreleased]")?;
    let body = consolidate(text.get(a..b).unwrap_or(""));
    if body.is_empty() {
        return Err("CHANGELOG.md: Unreleased is empty, nothing to release".to_owned());
    }
    write(
        &paths.changelog(),
        &format!(
            "{}\n\n## [{version}] - {date}\n\n{body}\n\n{}",
            text.get(..a).unwrap_or(""),
            text.get(b..).unwrap_or("")
        ),
    )?;
    write(&paths.version(), &format!("{version}\n"))?;
    for t in &mut reg.task {
        if s(t, "version") == "unreleased" {
            t.insert("version".into(), Value::String(version.to_owned()));
        }
    }
    say!(out, "CHANGELOG.md: Unreleased released as {version}; VERSION {version}");
    Ok(())
}

/// The next minor version of `v` (X.Y.Z -> X.Y+1.0).
#[must_use]
pub fn next_minor(v: &str) -> String {
    let n: Vec<u64> = v.split('.').map(|x| x.trim().parse().unwrap_or(0)).collect();
    format!(
        "{}.{}.0",
        n.first().copied().unwrap_or(0),
        n.get(1).copied().unwrap_or(0) + 1
    )
}

/// At a round's merge: Done, its CHANGELOG fragment, its version.
///
/// # Errors
/// No task has the code, or a file cannot be read or written.
#[allow(clippy::too_many_arguments, reason = "the command's options")]
pub fn merge(
    reg: &mut Registry,
    code: &str,
    date: &str,
    version: &str,
    actual_h: Option<f64>,
    tokens: Option<i64>,
    paths: &Paths,
    out: &mut String,
) -> Result<(), String> {
    let i = *index(reg)
        .get(&code.to_lowercase())
        .ok_or_else(|| format!("no task {}", crate::text::repr(code)))?;
    let (id, frag) = {
        let t = reg.task.get_mut(i).ok_or("no task")?;
        t.insert("lane".into(), Value::String("done".into()));
        t.insert("done".into(), Value::String(date.into()));
        if !s(t, "agent_state").is_empty() {
            t.insert("agent_state".into(), Value::String("done".into()));
        }
        if let Some(h) = actual_h {
            t.insert("actual_h".into(), Value::Float(h));
        }
        if let Some(n) = tokens {
            t.insert("tokens".into(), Value::Integer(n));
        }
        let started = [s(t, "started"), s(t, "raised"), date]
            .into_iter()
            .find(|x| !x.is_empty())
            .unwrap_or(date)
            .to_owned();
        t.insert("started".into(), Value::String(started));
        let id = s(t, "id").to_owned();
        (id.clone(), paths.changes().join(format!("{id}.md")))
    };
    if frag.is_file() {
        let body = read(&frag)?.trim_matches('\n').to_owned();
        let text = read(&paths.changelog())?;
        let (a, b) = section_span(&text, "## [Unreleased]")?;
        let old = text.get(a..b).unwrap_or("").trim_matches('\n');
        let new = if old.is_empty() {
            body.clone()
        } else {
            format!("{old}\n\n{body}")
        };
        write(
            &paths.changelog(),
            &format!(
                "{}\n\n{new}\n\n{}",
                text.get(..a).unwrap_or(""),
                text.get(b..).unwrap_or("")
            ),
        )?;
        std::fs::remove_file(&frag).map_err(|e| format!("{}: {e}", frag.display()))?;
        if let Some(t) = reg.task.get_mut(i) {
            t.insert("version".into(), Value::String("unreleased".into()));
        }
        say!(out, "CHANGELOG.md: {id}.md added to Unreleased");
        if REMOVED.is_match(&body) {
            let v = next_minor(strip(&read(&paths.version())?));
            cut(reg, &v, date, paths, out)?;
        }
    } else if !version.is_empty() {
        // a branch that wrote CHANGELOG / VERSION the old way (before TK0): its version, and the Unreleased entries
        // its version heading took in
        for u in &mut reg.task {
            if s(u, "version") == "unreleased" {
                u.insert("version".into(), Value::String(version.to_owned()));
            }
        }
        if let Some(t) = reg.task.get_mut(i) {
            t.insert("version".into(), Value::String(version.to_owned()));
        }
    } else if let Some(t) = reg.task.get(i) {
        say!(
            out,
            "{}: no tasks/changes/{id}.md, so no CHANGELOG entry (nothing a user notices)",
            s(t, "code")
        );
    }
    if let Some(t) = reg.task.get(i) {
        let v = s(t, "version");
        say!(
            out,
            "{}: done {date}{}",
            s(t, "code"),
            if v.is_empty() {
                String::new()
            } else {
                format!(", version {v}")
            }
        );
    }
    Ok(())
}

// ------------------------------------------------------------------------------- the agent harness (round HARN1)

/// The estimate in agent-hours: `est_h`, else `score.h`, else None.
#[must_use]
pub fn est_h(t: &Task) -> Option<f64> {
    let v = match field(t, "est_h") {
        Some(v) => Some(v),
        None => t.get("score").and_then(Value::as_table).and_then(|sc| sc.get("h")),
    };
    match v {
        Some(Value::Integer(i)) => Some(*i as f64),
        Some(Value::Float(f)) => Some(*f),
        _ => None,
    }
}

fn actual_h(t: &Task) -> Option<f64> {
    match field(t, "actual_h") {
        Some(Value::Integer(i)) => Some(*i as f64),
        Some(Value::Float(f)) => Some(*f),
        _ => None,
    }
}

fn fmt_h(v: Option<f64>) -> String {
    v.map_or_else(|| "?".to_owned(), float_g)
}

/// The rounds folder: `BFBC2_ROUNDS_ROOT`, else the nearest parent of the suite holding `buildslot.ps1`, else the
/// `_rounds` folder beside the suite.
#[must_use]
pub fn rounds_dir(suite: &Path) -> PathBuf {
    if let Some(v) = std::env::var_os("BFBC2_ROUNDS_ROOT").filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    if let Some(d) = suite.ancestors().find(|d| d.join("buildslot.ps1").is_file()) {
        return d.to_path_buf();
    }
    suite.parent().unwrap_or(suite).join("_rounds")
}

fn slot_holder(f: &Path) -> String {
    let text = read_text(f).unwrap_or_default();
    let first = text.split(' ').next().unwrap_or("");
    let h = strip(first);
    if h.is_empty() { "?".to_owned() } else { h.to_owned() }
}

/// The live build slots: the files `.slots/slot1` and `slot2` in the rounds folder, each holding "<round>
/// <timestamp>"; one older than 90 minutes is stale and counts as free. [(holder, age in minutes)].
#[must_use]
pub fn slot_holders(rdir: &Path, now: f64) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    for n in 1..=SLOTS {
        let f = rdir.join(".slots").join(format!("slot{n}"));
        let Some(m) = mtime(&f).filter(|_| f.is_file()) else {
            continue;
        };
        let age = (now - m) / 60.0;
        if age <= SLOT_STALE_MIN {
            out.push((slot_holder(&f), age as i64));
        }
    }
    out
}

/// Open rounds that can start now, in priority order, each with why.
#[must_use]
pub fn launchable(reg: &Registry, free_slots: usize) -> Vec<(&Task, String)> {
    let ix = by_id(reg);
    let rk = ranks(reg);
    let mut ts: Vec<&Task> = reg
        .task
        .iter()
        .filter(|t| {
            let (lane, state) = (s(t, "lane"), s(t, "agent_state"));
            (lane == "next" || (lane == "run" && state == "queued"))
                && !matches!(state, "running" | "blocked" | "done")
                && list(t, "depends")
                    .into_iter()
                    .filter_map(|d| ix.get(d))
                    .all(|d| s(d, "lane") == "done")
                && !(needs_slot(t) && free_slots < 1)
        })
        .collect();
    ts.sort_by(|a, b| open_key(a, &rk).cmp(&open_key(b, &rk)));
    ts.into_iter()
        .map(|t| {
            let mut why = match rk.get(s(t, "id")) {
                Some((g, _)) => format!("priority group {g}"),
                None => "no priority group".to_owned(),
            } + "; ";
            let deps = list(t, "depends");
            if deps.is_empty() {
                why += "no depends";
            } else {
                let codes: Vec<&str> = deps
                    .into_iter()
                    .filter_map(|d| ix.get(d))
                    .map(|d| s(d, "code"))
                    .collect();
                why += &format!("depends done: {}", codes.join(", "));
            }
            if needs_slot(t) {
                why += &format!("; build slot free ({free_slots} of {SLOTS})");
            } else {
                why += "; no build slot needed";
            }
            (t, why)
        })
        .collect()
}

fn needs_slot(t: &Task) -> bool {
    matches!(t.get("needs_slot"), Some(Value::Boolean(true)))
}

/// `next [--top N]`.
pub fn cmd_next(reg: &Registry, top: usize, rdir: &Path, now: f64, out: &mut String) -> i32 {
    let held = slot_holders(rdir, now);
    let free = SLOTS.saturating_sub(held.len());
    let held_s = if held.is_empty() {
        String::new()
    } else {
        format!(
            " (held by {})",
            held.iter()
                .map(|(h, a)| format!("{h} {a} min"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    say!(
        out,
        "build slots: {free} of {SLOTS} free{held_s}; free RAM is not checked here"
    );
    let rows = launchable(reg, free);
    if rows.is_empty() {
        say!(out, "no launchable round");
        return 0;
    }
    for (t, why) in rows.iter().take(top) {
        say!(
            out,
            "{:<14} est {:>5} h  {}  [{why}]",
            s(t, "code"),
            fmt_h(est_h(t)),
            cell(&clip(s(t, "title"), 70))
        );
    }
    if rows.len() > top {
        say!(out, "... {} more (--top N)", rows.len() - top);
    }
    0
}

fn git(path: &Path, args: &[&str]) -> String {
    Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// The newest of: the last commit's time, the mtime of every modified or untracked file and the worktree's `.git`.
#[must_use]
pub fn last_activity(path: &Path) -> Option<f64> {
    if !path.is_dir() {
        return None;
    }
    let mut times: Vec<f64> = Vec::new();
    let ct = git(path, &["log", "-1", "--format=%ct"]);
    let ct = strip(&ct);
    if !ct.is_empty()
        && ct.chars().all(|c| c.is_ascii_digit())
        && let Ok(v) = ct.parse::<f64>()
    {
        times.push(v);
    }
    for f in splitlines(&git(path, &["ls-files", "-m", "-o", "--exclude-standard"])) {
        times.extend(mtime(&path.join(f)));
    }
    times.extend(mtime(&path.join(".git")));
    times.into_iter().reduce(f64::max)
}

/// Rounds marked running whose worktrees have been quiet for more than `minutes` (or are missing).
#[must_use]
pub fn stale_rounds(reg: &Registry, minutes: f64, now: f64) -> Vec<(&Task, String)> {
    let mut ts: Vec<&Task> = reg.task.iter().collect();
    ts.sort_by(|a, b| s(a, "code").cmp(s(b, "code")));
    let mut out = Vec::new();
    for t in ts {
        if s(t, "agent_state") != "running" {
            continue;
        }
        let wts = list(t, "worktrees");
        if wts.is_empty() {
            out.push((t, "running, but no worktrees recorded".to_owned()));
            continue;
        }
        let seen: Vec<f64> = wts.iter().filter_map(|w| last_activity(Path::new(w))).collect();
        let Some(last) = seen.into_iter().reduce(f64::max) else {
            out.push((t, "running, but no worktree exists on disk".to_owned()));
            continue;
        };
        let idle = (now - last) / 60.0;
        if idle > minutes {
            out.push((t, format!("quiet for {} min", idle as i64)));
        }
    }
    out
}

/// [(pid, round)] of the running `buildslot.ps1 acquire <round>` processes (Windows; empty elsewhere).
#[must_use]
pub fn acquire_processes() -> Vec<(u32, String)> {
    if !cfg!(windows) {
        return Vec::new();
    }
    #[allow(clippy::expect_used, reason = "constant pattern")]
    static LINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"^(\d+)\t.*buildslot\.ps1"?\s+acquire\s+"?([^"\s]+)"#).expect("pattern"));
    let ps = r#"Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -match 'buildslot\.ps1' } | ForEach-Object { "$($_.ProcessId)`t$($_.CommandLine)" }"#;
    let Ok(o) = Command::new("powershell").args(["-NoProfile", "-Command", ps]).output() else {
        return Vec::new();
    };
    splitlines(&String::from_utf8_lossy(&o.stdout))
        .into_iter()
        .filter_map(|l| {
            let m = LINE.captures(l)?;
            Some((m[1].parse().ok()?, m[2].to_owned()))
        })
        .collect()
}

fn dead_rounds(reg: &Registry, minutes: f64, now: f64) -> HashMap<String, String> {
    let quiet: HashMap<&str, String> = stale_rounds(reg, minutes, now)
        .into_iter()
        .map(|(t, w)| (s(t, "id"), w))
        .collect();
    let mut out = HashMap::new();
    for t in &reg.task {
        let why = quiet.get(s(t, "id")).cloned().unwrap_or_else(|| {
            if s(t, "agent_state") == "running" {
                String::new()
            } else {
                "no running agent".to_owned()
            }
        });
        if !why.is_empty() {
            out.insert(s(t, "id").to_owned(), why.clone());
            out.insert(s(t, "code").to_lowercase(), why);
        }
    }
    out
}

/// Report-only: (slot files held by a round with no live agent, acquire processes waiting for one).
#[must_use]
pub fn orphan_slots(
    reg: &Registry,
    rdir: &Path,
    minutes: f64,
    now: f64,
    procs: &[(u32, String)],
) -> (Vec<String>, Vec<String>) {
    let dead = dead_rounds(reg, minutes, now);
    let ix = index(reg);
    let why = |name: &str| -> String {
        match ix.get(&name.to_lowercase()).and_then(|i| reg.task.get(*i)) {
            Some(t) => dead.get(s(t, "id")).cloned().unwrap_or_default(),
            None => "names no task".to_owned(),
        }
    };
    let mut slots = Vec::new();
    for n in 1..=SLOTS {
        let f = rdir.join(".slots").join(format!("slot{n}"));
        let Some(m) = mtime(&f).filter(|_| f.is_file()) else {
            continue;
        };
        let holder = slot_holder(&f);
        let age = ((now - m) / 60.0) as i64;
        let w = why(&holder);
        if !w.is_empty() {
            slots.push(format!("slot{n}: held by {holder} for {age} min, {w}"));
        }
    }
    let waiting = procs
        .iter()
        .filter(|(_, r)| !why(r).is_empty())
        .map(|(pid, r)| format!("pid {pid}: buildslot.ps1 acquire {r}, {}", why(r)))
        .collect();
    (slots, waiting)
}

/// `stale [--minutes M]`.
pub fn cmd_stale(
    reg: &Registry,
    minutes: f64,
    now: f64,
    rdir: &Path,
    procs: &[(u32, String)],
    out: &mut String,
) -> i32 {
    let rows = stale_rounds(reg, minutes, now);
    let (slots, waiting) = orphan_slots(reg, rdir, minutes, now, procs);
    if rows.is_empty() && slots.is_empty() && waiting.is_empty() {
        say!(
            out,
            "no running round quiet for more than {} min, no orphaned slot or acquire",
            float_g(minutes)
        );
        return 0;
    }
    for (t, why) in rows {
        let wts = list(t, "worktrees").join(", ");
        say!(
            out,
            "{:<14} {why}  [{}]",
            s(t, "code"),
            if wts.is_empty() { fs(t, "owner") } else { wts }
        );
    }
    for x in slots {
        say!(out, "orphan slot   {x} (report only: delete the file to free it)");
    }
    for x in waiting {
        say!(out, "orphan acquire {x} (report only: stop the process yourself)");
    }
    0
}

/// (rounds, est_h, actual_h, est_h of the rounds that have an actual_h, tokens).
#[must_use]
pub fn budget_sums(ts: &[&Task]) -> (usize, f64, f64, f64, i64) {
    let est = fsum(ts.iter().map(|t| est_h(t).unwrap_or(0.0)));
    let act = fsum(ts.iter().filter_map(|t| actual_h(t)));
    let est_done = fsum(
        ts.iter()
            .filter(|t| field(t, "actual_h").is_some() && est_h(t).is_some())
            .map(|t| est_h(t).unwrap_or(0.0)),
    );
    let tok = ts
        .iter()
        .map(|t| t.get("tokens").and_then(Value::as_integer).unwrap_or(0))
        .sum();
    (ts.len(), est, act, est_done, tok)
}

fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

fn budget_line(label: &str, sums: (usize, f64, f64, f64, i64)) -> String {
    let (n, est, act, est_done, tok) = sums;
    let ratio = if est_done == 0.0 {
        "-".to_owned()
    } else {
        format!("{:.2}x", act / est_done)
    };
    format!(
        "{label:<44} {n:>3}  est {est:>7.1}  actual {act:>7.1}  actual/est {ratio:>6}  tokens {:>12}",
        thousands(tok)
    )
}

/// `budget`: est_h against actual_h per round and per priority group, with totals.
pub fn cmd_budget(reg: &Registry, out: &mut String) -> i32 {
    let rk = ranks(reg);
    let groups: HashMap<i64, String> = reg
        .priority
        .iter()
        .map(|p| (p.get("rank").and_then(Value::as_integer).unwrap_or(0), fs(p, "title")))
        .collect();
    let key = |t: &Task| (rk.get(s(t, "id")).copied().unwrap_or((99, 0)), s(t, "code").to_owned());
    let mut rows: Vec<&Task> = reg
        .task
        .iter()
        .filter(|t| est_h(t).is_some() || field(t, "actual_h").is_some())
        .collect();
    rows.sort_by_key(|t| key(t));
    say!(
        out,
        "Per round (est_h defaults to score.h; actual_h and tokens are recorded at the merge)"
    );
    for t in &rows {
        let group = rk
            .get(s(t, "id"))
            .map_or_else(|| "-".to_owned(), |(g, _)| g.to_string());
        let tokens = field(t, "tokens").map_or_else(|| "-".to_owned(), super::py_str);
        say!(
            out,
            "{:<14} group {group:>2}  est {:>5}  actual {:>5}  tokens {tokens}",
            s(t, "code"),
            fmt_h(est_h(t)),
            fmt_h(actual_h(t))
        );
    }
    say!(out, "\nPer priority group");
    let gs: BTreeSet<i64> = rows.iter().filter_map(|t| rk.get(s(t, "id")).map(|r| r.0)).collect();
    for g in gs {
        let label: String = format!("{g}. {}", groups.get(&g).map_or("?", String::as_str))
            .chars()
            .take(44)
            .collect();
        let members: Vec<&Task> = rows
            .iter()
            .copied()
            .filter(|t| rk.get(s(t, "id")).is_some_and(|r| r.0 == g))
            .collect();
        say!(out, "{}", budget_line(&label, budget_sums(&members)));
    }
    let loose: Vec<&Task> = rows.iter().copied().filter(|t| !rk.contains_key(s(t, "id"))).collect();
    if !loose.is_empty() {
        say!(out, "{}", budget_line("(no priority group)", budget_sums(&loose)));
    }
    say!(out, "\n{}", budget_line("Total", budget_sums(&rows)));
    0
}
