//! `bfbc2 data plan`: the migration from today's layout to the design, as a list of steps with their sizes, the
//! consumers to update and the rounds each waits for. It writes the plan file and nothing else.
//!
//! The steps, in order:
//! 1. the data root and its categories made;
//! 2. a manifest for every source and extraction that has none (hashes read where the set is today), the BF1943
//!    extraction's own manifest copied in;
//! 3. stale scratch and orphaned build folders deleted, dangerous links removed (the link, never its target) - before
//!    the moves, so nothing is moved only to be deleted;
//! 4. every set still at its old place moved home - innermost first (OPFOR's sources leave `work\` before `work\`
//!    itself moves) - then checked against its manifest, and its old path left as a junction (a folder) or a hard
//!    link (a file) so callers that still use it keep working until they ask the resolver;
//! 5. the shared base of the game's unchanged files made (`installs\bfbc2-base`: hard links to a copy's files that
//!    match the retail install), then each game copy's unchanged files made hard links to it.
//!
//! A move is a rename on one volume (instant); a plan never copies a set. Plans are `bfbc2-data-plan/1`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::doctor::{self, is_game_copy};
use super::fsx;
use super::registry::{KINDS, Registry, Set, Where};
use super::{anonymise, size_text};

/// The plan format.
pub const FORMAT: &str = "bfbc2-data-plan/1";

/// What a step does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Op {
    /// Make the folder `to`.
    Mkdir,
    /// Hash the set at `from` into the manifest `to`.
    Manifest,
    /// Copy the manifest `from` to `to` in the suite's format.
    CopyManifest,
    /// Remove the link `from` (never its target).
    Unlink,
    /// Rename `from` to `to` (one volume).
    Move,
    /// Check `from` against the set's manifest.
    Verify,
    /// Leave a junction at `from` pointing to `to`.
    Junction,
    /// Leave a hard link at `from` to the file `to`.
    Hardlink,
    /// Delete the tree `from` (its links removed first).
    Delete,
    /// Make the base `to`: hard links to the files of `from` that match the retail install `retail`.
    Base,
    /// Replace the files of `from` that match the base `to` by hard links to it.
    Dedupe,
}

/// One step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Its number (1, 2, ...).
    pub id: usize,
    /// What it does.
    pub op: Op,
    /// Its source (real path).
    #[serde(default)]
    pub from: Option<PathBuf>,
    /// Its destination (real path).
    #[serde(default)]
    pub to: Option<PathBuf>,
    /// The retail install ([`Op::Base`]).
    #[serde(default)]
    pub retail: Option<PathBuf>,
    /// The set it is about.
    #[serde(default)]
    pub set: Option<String>,
    /// Bytes involved (moved, deleted, shared).
    pub bytes: u64,
    /// Why.
    pub why: String,
    /// The callers to update (they keep working through the compat link meanwhile).
    #[serde(default)]
    pub consumers: Vec<String>,
    /// The rounds it waits for (`bfbc2 data apply --done <ROUND>` says one has finished).
    #[serde(default)]
    pub wait_for: Vec<String>,
}

/// A plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// [`FORMAT`].
    pub format: String,
    /// The data root it was made for.
    pub data_root: PathBuf,
    /// The projects folder it was made for.
    pub projects: PathBuf,
    /// The steps, in order.
    pub steps: Vec<Step>,
}

impl Plan {
    /// Read from a file.
    ///
    /// # Errors
    /// Unreadable or not a plan.
    pub fn load(p: &Path) -> Result<Self, String> {
        let t = fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let plan: Self = serde_json::from_slice(&t).map_err(|e| format!("{}: not a data plan ({e})", p.display()))?;
        if plan.format != FORMAT {
            return Err(format!("{}: format {:?}, not {FORMAT}", p.display(), plan.format));
        }
        Ok(plan)
    }

    /// Written atomically, sorted keys.
    ///
    /// # Errors
    /// The write failed.
    pub fn save(&self, p: &Path) -> Result<(), String> {
        let v = serde_json::to_value(self).map_err(|e| e.to_string())?;
        let mut t = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
        t.push('\n');
        crate::atomic::write(p, &[t.as_bytes()]).map_err(|e| format!("{}: {e}", p.display()))
    }

    /// Bytes moved, deleted and shared.
    #[must_use]
    pub fn totals(&self) -> (u64, u64, u64) {
        let sum = |ops: &[Op]| self.steps.iter().filter(|s| ops.contains(&s.op)).map(|s| s.bytes).sum();
        (sum(&[Op::Move]), sum(&[Op::Delete]), sum(&[Op::Dedupe, Op::Base]))
    }
}

struct Builder {
    steps: Vec<Step>,
}

impl Builder {
    fn add(
        &mut self,
        op: Op,
        from: Option<PathBuf>,
        to: Option<PathBuf>,
        set: Option<&Set>,
        bytes: u64,
        why: String,
    ) -> &mut Step {
        let id = self.steps.len() + 1;
        self.steps.push(Step {
            id,
            op,
            from,
            to,
            retail: None,
            set: set.map(|s| s.name.clone()),
            bytes,
            why,
            consumers: set.map_or_default(|s| s.consumers.clone()),
            wait_for: set.map_or_default(|s| s.wait_for.clone()),
        });
        self.steps
            .last_mut()
            .unwrap_or_else(|| unreachable!("a step was just pushed"))
    }
}

/// The plan's settings.
#[derive(Debug, Clone)]
pub struct Options {
    /// The doctor's settings (stale ages, sizes).
    pub doctor: doctor::Options,
}

fn depth(p: &Path) -> usize {
    p.components().count()
}

/// Computes the plan from the registry and what is on disk now.
#[must_use]
#[allow(clippy::too_many_lines, reason = "the steps in their order, one block each")]
pub fn compute(reg: &Registry, opts: &Options) -> Plan {
    let mut b = Builder { steps: Vec::new() };
    if !reg.root.is_dir() {
        b.add(Op::Mkdir, None, Some(reg.root.clone()), None, 0, "the data root".into());
    }
    for k in KINDS.iter().chain(["manifests"].iter()) {
        let d = reg.root.join(k);
        if !d.is_dir() {
            b.add(Op::Mkdir, None, Some(d), None, 0, format!("the {k} category"));
        }
    }
    // 2. manifests
    let mut moving: Vec<(&Set, PathBuf, PathBuf)> = Vec::new();
    for s in reg.ordered() {
        let loc = reg.locate(s);
        if loc.at == Where::Legacy
            && let Some(home) = reg.home(s)
        {
            moving.push((s, loc.path.clone(), home));
        }
        if !matches!(s.kind.as_str(), "sources" | "extracted") || loc.at == Where::Missing || !s.moves {
            continue;
        }
        if reg.own_manifest(s).is_file() {
            continue;
        }
        let w = fsx::walk(&loc.path, 0, &|_| false);
        match reg.manifest(s) {
            Some(m) => {
                b.add(
                    Op::CopyManifest,
                    Some(m),
                    Some(reg.own_manifest(s)),
                    Some(s),
                    0,
                    "its existing manifest, into the data root".into(),
                )
                .wait_for
                .clear();
            }
            None => {
                b.add(
                    Op::Manifest,
                    Some(loc.path.clone()),
                    Some(reg.own_manifest(s)),
                    Some(s),
                    w.bytes,
                    format!("hash-record {} files before anything moves", w.files),
                )
                .wait_for
                .clear();
            }
        }
    }
    // 3. stale scratch, orphaned build folders and dangerous links (before the moves: nothing is moved to be deleted)
    for s in reg.ordered().into_iter().filter(|s| !s.scratch.is_empty()) {
        let loc = reg.locate(s);
        for name in &s.scratch {
            let p = loc.path.join(name);
            if !p.is_dir() || fsx::is_link(&p) {
                continue;
            }
            let w = fsx::walk(&p, 0, &|_| false);
            let age = w
                .newest
                .and_then(|t| std::time::SystemTime::now().duration_since(t).ok())
                .unwrap_or_default();
            if w.bytes == 0 || age < opts.doctor.stale {
                continue;
            }
            let step = b.add(
                Op::Delete,
                Some(p.clone()),
                None,
                Some(s),
                w.bytes,
                format!("stale scratch ({name}: a step's working folder, deleted at the step's end since round D1)"),
            );
            step.wait_for.clone_from(&s.scratch_wait_for);
            step.consumers = vec![format!(
                "its own stage script only (caches.py WORK_KINDS '{name}': scratch)"
            )];
        }
    }
    let report = doctor::run(reg, super::registry::RootFrom::Given, &opts.doctor);
    for p in report
        .problems
        .iter()
        .filter(|p| p.section == "orphans" && p.what.starts_with("build folder"))
    {
        {
            let path = p.real.clone();
            let step = b.add(
                Op::Delete,
                Some(path),
                None,
                None,
                p.bytes,
                format!("{} (rebuilt by cargo when needed)", p.what),
            );
            step.wait_for = vec!["SC1".into()];
        }
    }
    for l in report.links.iter().filter(|l| l.dangerous) {
        {
            let at = l.real_at.clone();
            let owner = round_of(reg, &at);
            let step = b.add(
                Op::Unlink,
                Some(at),
                None,
                None,
                0,
                format!(
                    "a game copy reached through a link ({}); the link goes, its target stays",
                    l.target
                ),
            );
            step.wait_for = owner.into_iter().collect();
        }
    }
    // the bytes each move takes: what is under it, less what moved out before it or was deleted from it
    let mut gone: Vec<(PathBuf, u64)> = b
        .steps
        .iter()
        .filter(|s| s.op == Op::Delete)
        .filter_map(|s| s.from.clone().map(|f| (f, s.bytes)))
        .collect();
    // 4. moves, innermost first
    moving.sort_by_key(|(_, from, _)| std::cmp::Reverse(depth(from)));
    for (s, from, home) in &moving {
        let w = fsx::walk(from, 0, &|_| false);
        for l in w
            .links
            .iter()
            .filter(|l| l.target.as_deref().is_some_and(|t| fsx::is_under(t, from)))
        {
            b.add(
                Op::Unlink,
                Some(l.at.clone()),
                None,
                Some(s),
                0,
                "a link into the set itself would point at the old place after the move".into(),
            );
        }
        let inner: u64 = gone
            .iter()
            .filter(|(g, _)| fsx::is_under(g, from) && g != from)
            .map(|(_, n)| *n)
            .sum();
        let bytes = w.bytes.saturating_sub(inner);
        gone.push((from.clone(), bytes));
        b.add(
            Op::Move,
            Some(from.clone()),
            Some(home.clone()),
            Some(s),
            bytes,
            format!("{} files home ({})", w.files, s.kind),
        );
        let has_manifest = matches!(s.kind.as_str(), "sources" | "extracted") || reg.manifest(s).is_some();
        if has_manifest {
            b.add(
                Op::Verify,
                Some(home.clone()),
                None,
                Some(s),
                w.bytes,
                "checked against its manifest after the move".into(),
            );
        }
        match s.compat.as_deref() {
            Some("junction") if !s.file => {
                b.add(
                    Op::Junction,
                    Some(from.clone()),
                    Some(home.clone()),
                    Some(s),
                    0,
                    "the old path keeps working until its callers ask the resolver".into(),
                );
            }
            Some("hardlink") if s.file => {
                b.add(
                    Op::Hardlink,
                    Some(from.clone()),
                    Some(home.clone()),
                    Some(s),
                    0,
                    "the old path keeps working (one file, two names, no extra bytes)".into(),
                );
            }
            _ => {}
        }
    }
    // 5. the base and the hard-linked copies
    plan_base(reg, &report, &mut b);
    Plan {
        format: FORMAT.into(),
        data_root: reg.root.clone(),
        projects: reg.projects.clone(),
        steps: b.steps,
    }
}

/// The round a path belongs to (`_rounds\<round>\...`), upper-cased as rounds are named.
fn round_of(reg: &Registry, p: &Path) -> Option<String> {
    let rest = p.strip_prefix(reg.projects.join(super::registry::ROUNDS_DIR)).ok()?;
    rest.components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().to_uppercase())
}

fn plan_base(reg: &Registry, report: &doctor::Report, b: &mut Builder) {
    let (Some(base_set), Some(retail_set)) = (reg.sets.get("bfbc2-base"), reg.sets.get("bfbc2-retail")) else {
        return;
    };
    let Some(base) = reg.home(base_set) else { return };
    let retail = reg.locate(retail_set).path;
    if !is_game_copy(&retail) {
        return;
    }
    // the copies, the registered installs first, then the ones the doctor found
    let mut copies: Vec<PathBuf> = Vec::new();
    for s in reg
        .ordered()
        .into_iter()
        .filter(|s| s.kind == "installs" && s.name != "bfbc2-base")
    {
        let p = reg.locate(s).path;
        if is_game_copy(&p) {
            copies.push(p);
        }
    }
    for d in &report.duplicates {
        if let Some(p) =
            Some(d.real_copy.clone()).filter(|p| is_game_copy(p) && !copies.iter().any(|c| fsx::is_under(p, c)))
        {
            copies.push(p);
        }
    }
    // the base comes from the copy most like retail (no extra bytes: hard links to its files)
    let mut best: Option<(u64, PathBuf)> = None;
    for c in &copies {
        let d = doctor::compare_copies(c, &retail, false);
        if best.as_ref().is_none_or(|(n, _)| d.same_bytes > *n) {
            best = Some((d.same_bytes, c.clone()));
        }
    }
    let Some((same, from)) = best else { return };
    if !base.is_dir() {
        let step = b.add(
            Op::Base,
            Some(from.clone()),
            Some(base.clone()),
            Some(base_set),
            same,
            format!(
                "the retail game's unchanged files, as hard links to {}'s (files unlike retail copied from it)",
                anonymise(&from)
            ),
        );
        step.retail = Some(retail.clone());
    }
    for c in copies.iter().filter(|c| **c != from) {
        // the base holds retail's files: what a copy shares with it is what the copy shares with retail
        let d = doctor::compare_copies(c, &retail, false);
        let gain = d.same_bytes.saturating_sub(d.linked_bytes);
        if gain == 0 {
            continue;
        }
        let set = reg
            .ordered()
            .into_iter()
            .find(|s| s.kind == "installs" && fsx::is_under(c, &reg.locate(s).path));
        let step = b.add(Op::Dedupe, Some(c.clone()), Some(base.clone()), set.or(Some(base_set)), gain,
            format!("{} of files alike in the base become hard links (each copy's own installs replace files, so they stay its own)", size_text(gain)));
        if let Some(r) = round_of(reg, c) {
            step.wait_for.push(r);
        }
        step.wait_for.sort();
        step.wait_for.dedup();
    }
}

/// The plan as text.
#[must_use]
pub fn render(p: &Plan) -> String {
    use std::fmt::Write as _;
    let mut o = String::new();
    let (moved, deleted, shared) = p.totals();
    let _ = writeln!(
        o,
        "data plan for {} ({} steps): {} moved, {} deleted, {} shared as hard links",
        anonymise(&p.data_root),
        p.steps.len(),
        size_text(moved),
        size_text(deleted),
        size_text(shared)
    );
    for s in &p.steps {
        let op = serde_json::to_value(s.op)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        let mut line = format!("{:>3}. {op:<13}", s.id);
        if let Some(f) = &s.from {
            let _ = write!(line, " {}", anonymise(f));
        }
        if let Some(t) = &s.to {
            let _ = write!(line, " -> {}", anonymise(t));
        }
        if s.bytes > 0 {
            let _ = write!(line, "  [{}]", size_text(s.bytes));
        }
        let _ = writeln!(o, "{line}");
        let _ = writeln!(
            o,
            "       {}{}",
            s.why,
            if s.wait_for.is_empty() {
                String::new()
            } else {
                format!("; waits for {}", s.wait_for.join(", "))
            }
        );
        if matches!(s.op, Op::Move) && !s.consumers.is_empty() {
            let _ = writeln!(o, "       callers to update: {}", s.consumers.join("; "));
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_sets_move_before_the_folder_holding_them() {
        let d = std::env::temp_dir().join(format!("bc2-plan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let projects = d.join("p");
        let root = projects.join("_data");
        for f in [
            "opfor/work/navsample/a.bin",
            "opfor/work/levels/b.bin",
            "opfor/work/console_deps/c.bin",
        ] {
            let p = fsx::join_rel(&projects, f);
            fs::create_dir_all(p.parent().unwrap_or(&d)).ok();
            fs::write(&p, b"data").ok();
        }
        let text = r#"{"format":"bfbc2-data-registry/1","sets":[
            {"name":"nav","kind":"sources","path":"nav","legacy":["{projects}/opfor/work/navsample"],"compat":"junction"},
            {"name":"w","kind":"work","path":"w","legacy":["{projects}/opfor/work"],"compat":"junction","scratch":["console_deps"],"scratch_wait_for":["OR13"],"wait_for":["OR15"]}]}"#;
        let reg = Registry::from_text(text, "t", &root, &projects).unwrap_or_else(|e| unreachable!("{e}"));
        // every scratch counts as stale here (a fresh folder's own time is now)
        let opts = Options {
            doctor: doctor::Options {
                scan_projects: false,
                stale: std::time::Duration::ZERO,
                ..doctor::Options::default()
            },
        };
        let plan = compute(&reg, &opts);
        let kinds: Vec<(Op, Option<String>)> = plan.steps.iter().map(|s| (s.op, s.set.clone())).collect();
        let pos = |op: Op, set: &str| kinds.iter().position(|x| *x == (op, Some(set.to_string())));
        assert!(pos(Op::Manifest, "nav") < pos(Op::Move, "nav"));
        assert!(pos(Op::Move, "nav") < pos(Op::Verify, "nav"));
        assert!(pos(Op::Junction, "nav") < pos(Op::Move, "w"), "{kinds:?}");
        let del = plan
            .steps
            .iter()
            .find(|s| s.op == Op::Delete)
            .unwrap_or_else(|| unreachable!("{kinds:?}"));
        assert_eq!(del.wait_for, vec!["OR13".to_string()]);
        let mv = plan
            .steps
            .iter()
            .find(|s| s.op == Op::Move && s.set.as_deref() == Some("w"))
            .unwrap_or_else(|| unreachable!());
        assert_eq!(mv.wait_for, vec!["OR15".to_string()]);
        assert!(render(&plan).contains("waits for OR15"));
        let pf = d.join("plan.json");
        plan.save(&pf).ok();
        assert_eq!(Plan::load(&pf).ok(), Some(plan));
        let _ = fs::remove_dir_all(&d);
    }
}
