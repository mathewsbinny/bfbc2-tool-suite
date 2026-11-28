//! `bfbc2 data apply <plan>`: a reviewed plan carried out step by step, guarded and resumable.
//!
//! - **The journal** (`<plan>.journal.jsonl`, beside the plan, one JSON line per event as the install ledger keeps
//!   its intent before acting): `begin` before a step acts, `done` after; a step with `begin` and no `done` was cut
//!   short and is recovered on the next run (a move whose source is gone and destination there is done; one whose
//!   destination is missing runs again; one with both is refused, to be looked at). A run starts after the last
//!   finished step.
//! - **Guards**, before each step: its rounds must be said finished (`--done <ROUND>`); no running process may have
//!   its executable inside the paths; no lock file (`*.lock`) younger than six hours may be inside them, nor the
//!   paths be inside a round folder written in the last hour, nor inside a `--live` path; a move or link never
//!   overwrites; a move stays on one volume. A refused step stops the run, with the reason.
//! - **Links first**: a delete removes the links inside its tree (journaled with their targets) before anything
//!   else, and a move refuses a tree holding a link that points into itself (the plan unlinks those first).
//! - **Checks after**: a move counts the files and bytes before and after; a verify step hashes against the set's
//!   manifest; a base or dedupe step hashes both files before it links them.

#![allow(
    clippy::many_single_char_names,
    reason = "s the step, o the options, j the journal, f / t a step's from and to"
)]

use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use super::fsx;
use super::manifest::{self, Depth, Manifest};
use super::plan::{Op, Plan, Step};
use super::registry::{ROUNDS_DIR, Registry};

/// Where a simulated interruption happens (tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// After `begin` is journaled, before the step acts.
    BeforeAct,
    /// After the step acted, before `done` is journaled.
    AfterAct,
}

/// The apply's settings.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The rounds said finished.
    pub done_rounds: BTreeSet<String>,
    /// Paths said live (refused).
    pub live: Vec<PathBuf>,
    /// Stop after this many steps run (0: all).
    pub max_steps: usize,
    /// Tests: stop as if killed at this step.
    pub cut: Option<(usize, Cut)>,
    /// Hash every manifest file in verify steps (else sampled).
    pub full: bool,
    /// Don't look at running processes (tests on temp trees).
    pub skip_process_check: bool,
    /// A round folder written this recently is live.
    pub live_age: Option<Duration>,
}

/// One journal line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// The step.
    pub step: usize,
    /// `begin`, `done`, `refused`, `failed`, or `unlinked` (a link removed: `detail` is its target).
    pub state: String,
    /// What happened.
    #[serde(default)]
    pub detail: String,
    /// Bytes and files before (a move).
    #[serde(default)]
    pub before: Option<(u64, u64)>,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// Steps finished in this run.
    pub done: Vec<usize>,
    /// Steps finished in an earlier run.
    pub already: Vec<usize>,
    /// The step refused, and why (the run stopped there).
    pub refused: Option<(usize, String)>,
    /// The step that failed, and why.
    pub failed: Option<(usize, String)>,
    /// An interrupted step recovered (step, how).
    pub recovered: Vec<(usize, String)>,
}

/// The journal beside a plan.
#[must_use]
pub fn journal_path(plan: &Path) -> PathBuf {
    let mut s = plan.as_os_str().to_owned();
    s.push(".journal.jsonl");
    PathBuf::from(s)
}

/// The journal's events (none: no journal).
///
/// # Errors
/// A line that is not an event (a torn last line is skipped).
pub fn read_journal(j: &Path) -> Result<Vec<Event>, String> {
    let Ok(t) = fs::read_to_string(j) else {
        return Ok(Vec::new());
    };
    let lines: Vec<&str> = t.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        match serde_json::from_str::<Event>(l) {
            Ok(e) => out.push(e),
            Err(_) if i + 1 == lines.len() => {} // torn by a kill mid-write
            Err(e) => return Err(format!("{}: line {}: {e}", j.display(), i + 1)),
        }
    }
    Ok(out)
}

struct Journal {
    path: PathBuf,
}

impl Journal {
    fn log(&self, e: &Event) -> Result<(), String> {
        let line = serde_json::to_string(e).map_err(|x| x.to_string())?;
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|x| format!("{}: {x}", self.path.display()))?;
        writeln!(f, "{line}")
            .and_then(|()| f.sync_all())
            .map_err(|x| format!("{}: {x}", self.path.display()))
    }

    fn ev(&self, step: usize, state: &str, detail: impl Into<String>) -> Result<(), String> {
        self.log(&Event {
            step,
            state: state.into(),
            detail: detail.into(),
            before: None,
        })
    }
}

/// The paths a step touches.
fn paths(s: &Step) -> Vec<&Path> {
    [&s.from, &s.to, &s.retail]
        .into_iter()
        .flatten()
        .map(PathBuf::as_path)
        .collect()
}

/// Running processes' executables (Windows: through PowerShell's process list; elsewhere none).
fn process_images() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-Process | ForEach-Object { $_.Path } | Where-Object { $_ }",
            ])
            .output();
        out.map_or_default(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| PathBuf::from(l.trim()))
                .collect()
        })
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

fn young_lock(p: &Path, depth: usize) -> Option<PathBuf> {
    let rd = fs::read_dir(p).ok()?;
    let mut entries: Vec<fs::DirEntry> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for e in entries {
        let Ok(ft) = e.file_type() else { continue };
        let path = e.path();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lock")) {
            let fresh = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .is_some_and(|a| a < Duration::from_hours(6));
            if fresh {
                return Some(path);
            }
        } else if ft.is_dir()
            && depth > 0
            && let Some(l) = young_lock(&path, depth - 1)
        {
            return Some(l);
        }
    }
    None
}

/// Why a step must not run now (None: it may).
fn refusal(reg: &Registry, s: &Step, o: &Options, images: &[PathBuf]) -> Option<String> {
    let waiting: Vec<&String> = s
        .wait_for
        .iter()
        .filter(|r| !o.done_rounds.iter().any(|d| d.eq_ignore_ascii_case(r)))
        .collect();
    if !waiting.is_empty() {
        return Some(format!(
            "waits for {} (say it has finished: --done {})",
            waiting.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "),
            waiting.first().map_or("", |s| s.as_str())
        ));
    }
    for p in paths(s) {
        if let Some(l) = o.live.iter().find(|l| fsx::is_under(p, l) || fsx::is_under(l, p)) {
            return Some(format!("{} is live (--live {})", p.display(), l.display()));
        }
        if let Some(img) = images.iter().find(|i| fsx::is_under(i, p)) {
            return Some(format!("a running process holds {}: {}", p.display(), img.display()));
        }
        if p.is_dir()
            && let Some(l) = young_lock(p, 2)
        {
            return Some(format!(
                "a lock file younger than six hours is inside {}: {}",
                p.display(),
                l.display()
            ));
        }
        let rounds = reg.projects.join(ROUNDS_DIR);
        if let Ok(rest) = p.strip_prefix(&rounds)
            && let Some(r) = rest.components().next()
        {
            let round = rounds.join(r);
            let w = fsx::walk(&round, 0, &|_| false);
            let age = w
                .newest
                .and_then(|t| SystemTime::now().duration_since(t).ok())
                .unwrap_or(Duration::MAX);
            if age < o.live_age.unwrap_or(Duration::from_secs(3600)) {
                return Some(format!(
                    "round folder {} was written {} min ago: a live round",
                    round.display(),
                    age.as_secs() / 60
                ));
            }
        }
    }
    if matches!(s.op, Op::Move | Op::Junction | Op::Hardlink | Op::Base) {
        let dest = if s.op == Op::Move || s.op == Op::Base {
            &s.to
        } else {
            &s.from
        };
        if let Some(d) = dest.as_ref().filter(|d| fs::symlink_metadata(d).is_ok()) {
            return Some(format!("{} already exists: nothing is overwritten", d.display()));
        }
    }
    None
}

fn need<'a>(p: Option<&'a PathBuf>, what: &str, s: &Step) -> Result<&'a PathBuf, String> {
    p.ok_or_else(|| format!("step {} ({:?}) has no {what}", s.id, s.op))
}

fn same_volume(a: &Path, b: &Path) -> bool {
    let root = |p: &Path| {
        p.components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
    };
    root(a) == root(b)
}

fn mkparent(p: &Path) -> Result<(), String> {
    match p.parent() {
        Some(d) => fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display())),
        None => Ok(()),
    }
}

fn set_manifest(reg: &Registry, s: &Step) -> Option<(Manifest, bool)> {
    let set = reg.sets.get(s.set.as_deref()?)?;
    let m = Manifest::load(&reg.manifest(set)?).ok()?;
    Some((m, set.file))
}

/// Hard links `from`'s files that match the base (same path, size and SHA-256) to it; returns bytes linked.
fn dedupe(from: &Path, base: &Path) -> Result<u64, String> {
    let mut linked = 0;
    for sub in ["Dist", "Package"] {
        for (rel, size) in fsx::files(&from.join(sub)) {
            let (a, b) = (
                fsx::join_rel(&from.join(sub), &rel),
                fsx::join_rel(&base.join(sub), &rel),
            );
            if fs::metadata(&b).map(|m| m.len()).ok() != Some(size) {
                continue;
            }
            let (ia, ib) = (fsx::file_id(&a), fsx::file_id(&b));
            if ia.is_some() && ia.map(|i| (i.0, i.1)) == ib.map(|i| (i.0, i.1)) {
                continue; // already one file
            }
            let (ha, hb) = (manifest::hash(&a), manifest::hash(&b));
            if let (Ok(x), Ok(y)) = (ha, hb)
                && x == y
            {
                fsx::replace_with_hardlink(&a, &b).map_err(|e| format!("{}: {e}", a.display()))?;
                linked += size;
            }
        }
    }
    Ok(linked)
}

/// Makes the base: for each retail file, a hard link to `from`'s file when it is alike, else a copy of retail's.
fn make_base(from: &Path, retail: &Path, base: &Path) -> Result<Manifest, String> {
    let tmp = base.with_extension("making");
    if tmp.exists() {
        fsx::remove_tree(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    let mut files = Vec::new();
    for sub in ["Dist", "Package"] {
        for (rel, size) in fsx::files(&retail.join(sub)) {
            let r = fsx::join_rel(&retail.join(sub), &rel);
            let f = fsx::join_rel(&from.join(sub), &rel);
            let t = fsx::join_rel(&tmp.join(sub), &rel);
            mkparent(&t)?;
            let hr = manifest::hash(&r).map_err(|e| format!("{}: {e}", r.display()))?;
            let alike =
                fs::metadata(&f).map(|m| m.len()).ok() == Some(size) && manifest::hash(&f).is_ok_and(|h| h == hr);
            if alike {
                fs::hard_link(&f, &t).map_err(|e| format!("{}: {e}", t.display()))?;
            } else {
                fs::copy(&r, &t).map_err(|e| format!("{}: {e}", t.display()))?;
            }
            files.push(manifest::Entry {
                path: format!("{sub}/{rel}"),
                size,
                sha256: hr,
            });
        }
    }
    fs::rename(&tmp, base).map_err(|e| format!("{}: {e}", base.display()))?;
    Ok(Manifest {
        format: Some(manifest::FORMAT.into()),
        set: Some("bfbc2-base".into()),
        files,
    })
}

/// Removes every link inside `p` (journaled with its target) before a delete.
fn unlink_inside(p: &Path, j: &Journal, step: usize) -> Result<(), String> {
    let w = fsx::walk(p, 0, &|_| false);
    for l in w.links {
        j.ev(
            step,
            "unlinked",
            format!(
                "{} -> {}",
                l.at.display(),
                l.target.as_deref().map_or_default(|t| t.display().to_string())
            ),
        )?;
        fsx::remove_link(&l.at).map_err(|e| format!("{}: {e}", l.at.display()))?;
    }
    Ok(())
}

/// Carries out one step.
#[allow(clippy::too_many_lines, reason = "one arm per operation")]
fn act(reg: &Registry, s: &Step, o: &Options, j: &Journal) -> Result<String, String> {
    match s.op {
        Op::Mkdir => {
            let t = need(s.to.as_ref(), "to", s)?;
            fs::create_dir_all(t).map_err(|e| format!("{}: {e}", t.display()))?;
            Ok("made".into())
        }
        Op::Manifest => {
            let (f, t) = (need(s.from.as_ref(), "from", s)?, need(s.to.as_ref(), "to", s)?);
            let m = manifest::build(f, s.set.as_deref().unwrap_or_default())?;
            m.save(t)?;
            Ok(format!("{} files hashed", m.files.len()))
        }
        Op::CopyManifest => {
            let (f, t) = (need(s.from.as_ref(), "from", s)?, need(s.to.as_ref(), "to", s)?);
            let mut m = Manifest::load(f)?;
            m.format = Some(manifest::FORMAT.into());
            m.set.clone_from(&s.set);
            m.save(t)?;
            Ok(format!("{} files", m.files.len()))
        }
        Op::Unlink => {
            let f = need(s.from.as_ref(), "from", s)?;
            if fs::symlink_metadata(f).is_err() {
                return Ok("already gone".into());
            }
            j.ev(
                s.id,
                "unlinked",
                format!(
                    "{} -> {}",
                    f.display(),
                    fsx::link_target(f).map_or_default(|t| t.display().to_string())
                ),
            )?;
            fsx::remove_link(f).map_err(|e| format!("{}: {e}", f.display()))?;
            Ok("link removed, target kept".into())
        }
        Op::Move => {
            let (f, t) = (need(s.from.as_ref(), "from", s)?, need(s.to.as_ref(), "to", s)?);
            if !same_volume(f, t) {
                return Err(format!(
                    "{} and {} are on different volumes: a move would be a copy",
                    f.display(),
                    t.display()
                ));
            }
            let before = fsx::walk(f, 0, &|_| false);
            if let Some(l) = before
                .links
                .iter()
                .find(|l| l.target.as_deref().is_some_and(|x| fsx::is_under(x, f)))
            {
                return Err(format!(
                    "{} holds a link into itself ({}): unlink it first",
                    f.display(),
                    l.at.display()
                ));
            }
            j.log(&Event {
                step: s.id,
                state: "counted".into(),
                detail: String::new(),
                before: Some((before.bytes, before.files)),
            })?;
            mkparent(t)?;
            fs::rename(f, t).map_err(|e| {
                format!(
                    "rename {} -> {}: {e} (a file inside is open?)",
                    f.display(),
                    t.display()
                )
            })?;
            let after = fsx::walk(t, 0, &|_| false);
            if (after.bytes, after.files) != (before.bytes, before.files) {
                return Err(format!(
                    "{}: {} files / {} bytes before, {} / {} after",
                    t.display(),
                    before.files,
                    before.bytes,
                    after.files,
                    after.bytes
                ));
            }
            Ok(format!("{} files, {} bytes", after.files, after.bytes))
        }
        Op::Verify => {
            let f = need(s.from.as_ref(), "from", s)?;
            let Some((m, single)) = set_manifest(reg, s) else {
                return Err(format!("no manifest for {}", s.set.as_deref().unwrap_or("?")));
            };
            let c = manifest::verify(f, &m, if o.full { Depth::Full } else { Depth::Sampled(24) }, single);
            if c.ok() { Ok(c.summary()) } else { Err(c.summary()) }
        }
        Op::Junction => {
            let (f, t) = (need(s.from.as_ref(), "from", s)?, need(s.to.as_ref(), "to", s)?);
            fsx::make_junction(f, t).map_err(|e| e.to_string())?;
            Ok("junction left".into())
        }
        Op::Hardlink => {
            let (f, t) = (need(s.from.as_ref(), "from", s)?, need(s.to.as_ref(), "to", s)?);
            fs::hard_link(t, f).map_err(|e| format!("{}: {e}", f.display()))?;
            Ok("hard link left".into())
        }
        Op::Delete => {
            let f = need(s.from.as_ref(), "from", s)?;
            if fs::symlink_metadata(f).is_err() {
                return Ok("already gone".into());
            }
            unlink_inside(f, j, s.id)?;
            fsx::remove_tree(f).map_err(|e| format!("{}: {e}", f.display()))?;
            Ok("deleted".into())
        }
        Op::Base => {
            let (f, t, r) = (
                need(s.from.as_ref(), "from", s)?,
                need(s.to.as_ref(), "to", s)?,
                need(s.retail.as_ref(), "retail", s)?,
            );
            let m = make_base(f, r, t)?;
            if let Some(set) = reg.sets.get("bfbc2-base") {
                m.save(&reg.own_manifest(set))?;
            }
            Ok(format!("{} files", m.files.len()))
        }
        Op::Dedupe => {
            let (f, t) = (need(s.from.as_ref(), "from", s)?, need(s.to.as_ref(), "to", s)?);
            let n = dedupe(f, t)?;
            Ok(format!("{n} bytes now hard links"))
        }
    }
}

/// What an interrupted step's state on disk says: `Some(true)` done, `Some(false)` run it again, `None` look at it.
fn recover(s: &Step) -> Option<bool> {
    let exists = |p: &Option<PathBuf>| p.as_ref().is_some_and(|p| fs::symlink_metadata(p).is_ok());
    match s.op {
        Op::Move => match (exists(&s.from), exists(&s.to)) {
            (false, true) => Some(true),
            (true, false) => Some(false),
            _ => None,
        },
        Op::Junction | Op::Hardlink => Some(exists(&s.from)),
        Op::Unlink | Op::Delete => Some(!exists(&s.from)),
        Op::Base => Some(exists(&s.to)),
        Op::Mkdir | Op::Manifest | Op::CopyManifest | Op::Verify | Op::Dedupe => Some(false),
    }
}

/// Runs the plan (see the module's rules).
///
/// # Errors
/// The plan was made for another data root, or the journal is unreadable or unwritable.
pub fn run(reg: &Registry, plan: &Plan, plan_file: &Path, o: &Options) -> Result<Outcome, String> {
    if !fsx::is_under(&plan.data_root, &reg.root) || !fsx::is_under(&reg.root, &plan.data_root) {
        return Err(format!(
            "the plan is for the data root {}, not {}: make a new plan",
            plan.data_root.display(),
            reg.root.display()
        ));
    }
    let j = Journal {
        path: journal_path(plan_file),
    };
    let events = read_journal(&j.path)?;
    let done: BTreeSet<usize> = events.iter().filter(|e| e.state == "done").map(|e| e.step).collect();
    let begun: BTreeSet<usize> = events.iter().filter(|e| e.state == "begin").map(|e| e.step).collect();
    let images = if o.skip_process_check {
        Vec::new()
    } else {
        process_images()
    };
    let mut out = Outcome::default();
    let mut ran = 0;
    for s in &plan.steps {
        if done.contains(&s.id) {
            out.already.push(s.id);
            continue;
        }
        if begun.contains(&s.id) {
            match recover(s) {
                Some(true) => {
                    j.ev(s.id, "done", "recovered: it had finished before the interruption")?;
                    out.recovered.push((s.id, "had finished".into()));
                    out.done.push(s.id);
                    continue;
                }
                Some(false) => out.recovered.push((s.id, "runs again".into())),
                None => {
                    let why = "interrupted, and both its source and destination exist: look at them, then remove the wrong one".to_string();
                    j.ev(s.id, "refused", why.clone())?;
                    out.refused = Some((s.id, why));
                    return Ok(out);
                }
            }
        }
        if o.max_steps > 0 && ran >= o.max_steps {
            break;
        }
        if let Some(why) = refusal(reg, s, o, &images) {
            j.ev(s.id, "refused", why.clone())?;
            out.refused = Some((s.id, why));
            return Ok(out);
        }
        j.ev(s.id, "begin", format!("{:?}", s.op))?;
        if o.cut == Some((s.id, Cut::BeforeAct)) {
            return Err("interrupted (test)".into());
        }
        match act(reg, s, o, &j) {
            Ok(d) => {
                if o.cut == Some((s.id, Cut::AfterAct)) {
                    return Err("interrupted (test)".into());
                }
                j.ev(s.id, "done", d)?;
                out.done.push(s.id);
                ran += 1;
            }
            Err(e) => {
                j.ev(s.id, "failed", e.clone())?;
                out.failed = Some((s.id, e));
                return Ok(out);
            }
        }
    }
    Ok(out)
}
