//! `bfbc2 data doctor`: a read-only look at the data on this machine against the registry. It writes nothing.
//!
//! - every registered set: where it is (home, legacy, in place, missing), its size against its budget, whether its
//!   manifest verifies (sizes always; hashes sampled, or all with `--full`) and what uses it;
//! - duplicated content: every game copy under the projects folder against the project's own copy and the retail
//!   install (same path and size, head and tail bytes alike - every byte with `--full`; hard links counted once);
//! - stale scratch: OPFOR's per-step scratch folders (the registry's `scratch` list, caches.py `WORK_KINDS`) and the
//!   round folders' `scratch\`, untouched for longer than a day;
//! - links: every junction and symbolic link, where it points, and the dangerous ones (a game copy reached through
//!   a link outside its registered compat path: a delete that followed it would empty the game);
//! - orphans: round worktrees whose repository forgot them, round folders with no worktree, build folders with no
//!   checkout;
//! - unregistered folders over the size limit;
//!
//! each problem with a plain fix. Paths are anonymised ([`super::anonymise`]).

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rayon::prelude::*;
use serde::Serialize;

use super::fsx::{self, Walk};
use super::manifest::{self, Depth, Manifest};
use super::registry::{Registry, RootFrom, Set, Where};
use super::{anonymise, size_text};

/// The doctor's settings.
#[derive(Debug, Clone)]
pub struct Options {
    /// Hash every manifest file and every duplicate candidate.
    pub full: bool,
    /// Files hashed per manifest when sampled.
    pub sample: usize,
    /// A folder at least this big and in no set is reported.
    pub large: u64,
    /// Scratch untouched this long is stale.
    pub stale: Duration,
    /// A round folder written this recently is live.
    pub live: Duration,
    /// Walk the projects folder (links, game copies, orphans, unregistered folders).
    pub scan_projects: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            full: false,
            sample: 24,
            large: 1_000_000_000,
            stale: Duration::from_hours(24),
            live: Duration::from_secs(3_600),
            scan_projects: true,
        }
    }
}

/// One problem and its fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// What section found it.
    pub section: String,
    /// What is wrong.
    pub what: String,
    /// The path (anonymised).
    pub path: String,
    /// The bytes involved.
    pub bytes: u64,
    /// What to do.
    pub fix: String,
    /// The real path (for the plan; never shown).
    #[serde(skip)]
    pub real: PathBuf,
}

/// A registered set as found.
#[derive(Debug, Clone, Serialize)]
pub struct SetReport {
    /// The set's name.
    pub name: String,
    /// Its category.
    pub kind: String,
    /// How it was found.
    pub at: Where,
    /// Where (anonymised).
    pub path: String,
    /// Its home (anonymised; empty: registered in place).
    pub home: String,
    /// Bytes.
    pub bytes: u64,
    /// Files.
    pub files: u64,
    /// The budget in bytes.
    pub budget: Option<u64>,
    /// The manifest used (anonymised).
    pub manifest: Option<String>,
    /// The manifest check's line.
    pub verify: Option<String>,
    /// Whether the check passed.
    pub verifies: Option<bool>,
    /// What reads it.
    pub consumers: Vec<String>,
    /// Never to leave the machine.
    pub private: bool,
    /// Whether it can be made again.
    pub regenerable: String,
}

/// One game copy compared with another.
#[derive(Debug, Clone, Serialize)]
pub struct Duplicate {
    /// The copy (anonymised).
    pub copy: String,
    /// What it was compared with (anonymised).
    pub with: String,
    /// Bytes of files alike in both.
    pub same_bytes: u64,
    /// Files alike in both.
    pub same_files: u64,
    /// Of those, bytes already shared (hard links).
    pub linked_bytes: u64,
    /// Whether contents were hashed in full (else size, head and tail).
    pub full: bool,
    /// The copy's real path (for the plan; never shown).
    #[serde(skip)]
    pub real_copy: PathBuf,
}

/// A link found.
#[derive(Debug, Clone, Serialize)]
pub struct LinkReport {
    /// Where (anonymised).
    pub at: String,
    /// Its target (anonymised).
    pub target: String,
    /// Whether the target exists.
    pub alive: bool,
    /// A game copy reached through a link outside its registered place.
    pub dangerous: bool,
    /// A registered set's compat link.
    pub registered: bool,
    /// The link's real path (for the plan; never shown).
    #[serde(skip)]
    pub real_at: PathBuf,
}

/// The whole report.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// The data root (anonymised).
    pub data_root: String,
    /// Where the data root came from.
    pub data_root_from: RootFrom,
    /// Whether it exists yet.
    pub data_root_exists: bool,
    /// The projects folder (anonymised).
    pub projects: String,
    /// The registered sets.
    pub sets: Vec<SetReport>,
    /// Game copies compared.
    pub duplicates: Vec<Duplicate>,
    /// Links.
    pub links: Vec<LinkReport>,
    /// The problems, each with a fix.
    pub problems: Vec<Problem>,
    /// Bytes walked under the projects folder.
    pub projects_bytes: u64,
    /// Private paths checked.
    pub private_checked: usize,
    /// Public repositories (with a remote) scanned for private content (anonymised).
    pub public_repos: Vec<String>,
}

fn problem(r: &mut Report, section: &str, what: String, path: &Path, bytes: u64, fix: String) {
    r.problems.push(Problem {
        section: section.into(),
        what,
        path: anonymise(path),
        bytes,
        fix,
        real: path.to_path_buf(),
    });
}

fn gb(b: f64) -> u64 {
    #[allow(clippy::cast_precision_loss, reason = "a budget in GB")]
    let v = b * 1e9;
    v.max(0.0) as u64
}

fn age(t: Option<SystemTime>) -> Duration {
    t.and_then(|t| SystemTime::now().duration_since(t).ok())
        .unwrap_or(Duration::MAX)
}

/// The size of a path from the projects walk when it was walked that deep, else walked now.
fn size_of(p: &Path, scan: Option<&Walk>) -> (u64, u64, Option<SystemTime>) {
    if let Some((b, f, n)) = scan.and_then(|w| w.folders.get(p)) {
        return (*b, *f, *n);
    }
    let w = fsx::walk(p, 0, &|_| false);
    (w.bytes, w.files, w.newest)
}

/// Whether a folder is a game copy: the game's executable, or `Dist\win32`, `Package` and `database.dbmanifest`
/// (bfo's engine, which runs as OPFOREngine.exe; a folder of loose bundles or an install backup is not one).
#[must_use]
pub fn is_game_copy(d: &Path) -> bool {
    d.join("BFBC2Game.exe").is_file()
        || (d.join("Dist").join("win32").is_dir()
            && d.join("Package").is_dir()
            && d.join("database.dbmanifest").is_file())
}

fn head_tail(p: &Path, size: u64) -> Option<Vec<u8>> {
    const N: u64 = 4096;
    let mut f = fs::File::open(p).ok()?;
    let mut out = vec![0u8; N.min(size) as usize];
    f.read_exact(&mut out).ok()?;
    if size > N {
        f.seek(SeekFrom::Start(size.saturating_sub(N).max(N))).ok()?;
        let mut tail = Vec::new();
        f.take(N).read_to_end(&mut tail).ok()?;
        out.extend(tail);
    }
    Some(out)
}

/// Files alike in `copy` and `with` (their `Dist` and `Package` folders): same path and size, then head and tail (or
/// every byte when `full`). Hard links to one file count as alike and as already shared.
#[must_use]
pub fn compare_copies(copy: &Path, with: &Path, full: bool) -> Duplicate {
    let mut pairs = Vec::new();
    for sub in ["Dist", "Package"] {
        let a: BTreeMap<String, u64> = fsx::files(&copy.join(sub)).into_iter().collect();
        let b: BTreeMap<String, u64> = fsx::files(&with.join(sub)).into_iter().collect();
        for (rel, size) in &a {
            if b.get(rel) == Some(size) {
                pairs.push((
                    fsx::join_rel(&copy.join(sub), rel),
                    fsx::join_rel(&with.join(sub), rel),
                    *size,
                ));
            }
        }
    }
    let alike: Vec<(u64, bool)> = pairs
        .par_iter()
        .filter_map(|(a, b, size)| {
            let (ia, ib) = (fsx::file_id(a), fsx::file_id(b));
            if ia.is_some() && ia.map(|i| (i.0, i.1)) == ib.map(|i| (i.0, i.1)) {
                return Some((*size, true));
            }
            let same = if full {
                manifest::hash(a)
                    .ok()
                    .zip(manifest::hash(b).ok())
                    .is_some_and(|(x, y)| x == y)
            } else {
                head_tail(a, *size).is_some_and(|x| Some(x) == head_tail(b, *size))
            };
            same.then_some((*size, false))
        })
        .collect();
    Duplicate {
        copy: anonymise(copy),
        with: anonymise(with),
        same_bytes: alike.iter().map(|x| x.0).sum(),
        same_files: alike.len() as u64,
        linked_bytes: alike.iter().filter(|x| x.1).map(|x| x.0).sum(),
        full,
        real_copy: copy.to_path_buf(),
    }
}

#[allow(clippy::too_many_lines, reason = "the checks of one set, in order")]
fn check_set(reg: &Registry, s: &Set, opts: &Options, scan: Option<&Walk>, r: &mut Report) {
    let loc = reg.locate(s);
    let (bytes, files, _) = if loc.at == Where::Missing {
        (0, 0, None)
    } else {
        size_of(&loc.path, scan)
    };
    let budget = s.budget_gb.map(gb);
    let man = reg.manifest(s);
    let mut verify = None;
    let mut verifies = None;
    if let (Some(m), true) = (&man, loc.at != Where::Missing) {
        match Manifest::load(m) {
            Ok(m) => {
                let c = manifest::verify(
                    &loc.path,
                    &m,
                    if opts.full {
                        Depth::Full
                    } else {
                        Depth::Sampled(opts.sample)
                    },
                    s.file,
                );
                verifies = Some(c.ok());
                if !c.ok() {
                    problem(r, "sets", format!("{}/{}: its manifest fails: {}", s.kind, s.name, c.summary()), &loc.path, bytes,
                        "find what changed it (bfbc2 data doctor --full lists every file); restore it from its producer or a backup, then check again".into());
                }
                verify = Some(c.summary());
            }
            Err(e) => verify = Some(e),
        }
    }
    match loc.at {
        Where::Missing if s.moves && s.legacy.is_empty() => {}
        Where::Missing => problem(
            r,
            "sets",
            format!("{}/{}: not found", s.kind, s.name),
            &loc.path,
            0,
            format!(
                "make it ({}) or say where it is in {}",
                s.producer,
                anonymise(&reg.root.join("registry.json"))
            ),
        ),
        Where::Legacy => problem(
            r,
            "sets",
            format!("{}/{}: still at its old place", s.kind, s.name),
            &loc.path,
            bytes,
            format!(
                "bfbc2 data plan moves it to {}{}",
                reg.home(s).map_or_default(|h| anonymise(&h)),
                if s.wait_for.is_empty() {
                    String::new()
                } else {
                    format!(" (after {})", s.wait_for.join(", "))
                }
            ),
        ),
        _ => {}
    }
    if man.is_none() && loc.at != Where::Missing && matches!(s.kind.as_str(), "sources" | "extracted") && s.moves {
        problem(
            r,
            "sets",
            format!(
                "{}/{}: no manifest (a {} set must be hash-recorded)",
                s.kind, s.name, s.kind
            ),
            &loc.path,
            bytes,
            format!(
                "bfbc2 data plan writes one ({}) before the move",
                anonymise(&reg.own_manifest(s))
            ),
        );
    }
    if let Some(b) = budget.filter(|b| bytes > *b) {
        problem(
            r,
            "sets",
            format!(
                "{}/{}: {} over its budget of {}",
                s.kind,
                s.name,
                size_text(bytes),
                size_text(b)
            ),
            &loc.path,
            bytes - b,
            if s.regenerable == "no" {
                "raise its budget in the registry (it cannot be made again)".into()
            } else {
                "prune it (bfbc2 data plan lists the stale parts), or raise its budget".into()
            },
        );
    }
    r.sets.push(SetReport {
        name: s.name.clone(),
        kind: s.kind.clone(),
        at: loc.at,
        path: anonymise(&loc.path),
        home: reg.home(s).map_or_default(|h| anonymise(&h)),
        bytes,
        files,
        budget,
        manifest: man.as_deref().map(anonymise),
        verify,
        verifies,
        consumers: s.consumers.clone(),
        private: s.private,
        regenerable: s.regenerable.clone(),
    });
}

/// Scratch folders: OPFOR's per-step scratch (the registry's list) and every round's `scratch\`.
fn scratch_folders(reg: &Registry) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    for w in reg.sets.values().filter(|s| !s.scratch.is_empty()) {
        let loc = reg.locate(w);
        for name in &w.scratch {
            let p = loc.path.join(name);
            if p.is_dir() {
                out.push((
                    p,
                    format!(
                        "{}'s {name} (a step's scratch: deleted at the step's end since round D1)",
                        w.name
                    ),
                ));
            }
        }
    }
    if let Ok(rd) = fs::read_dir(reg.projects.join(super::registry::ROUNDS_DIR)) {
        let mut rounds: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        rounds.sort();
        for r in rounds {
            let p = r.join("scratch");
            if p.is_dir() && !fsx::is_link(&p) {
                out.push((p, "a round's scratch".into()));
            }
        }
    }
    out
}

fn worktree_gitdir(wt: &Path) -> Option<PathBuf> {
    let t = fs::read_to_string(wt.join(".git")).ok()?;
    t.lines()
        .find_map(|l| l.strip_prefix("gitdir:"))
        .map(|g| PathBuf::from(g.trim()))
}

fn check_orphans(reg: &Registry, opts: &Options, scan: Option<&Walk>, r: &mut Report) {
    let rounds_dir = reg.projects.join(super::registry::ROUNDS_DIR);
    let mut round_names = Vec::new();
    if let Ok(rd) = fs::read_dir(&rounds_dir) {
        let mut rounds: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        rounds.sort();
        for round in rounds {
            let name = round.file_name().map_or_default(|n| n.to_string_lossy().to_lowercase());
            round_names.push(name.clone());
            let mut worktrees = 0;
            let mut kids: Vec<PathBuf> =
                fs::read_dir(&round).map_or_default(|rd| rd.filter_map(Result::ok).map(|e| e.path()).collect());
            kids.sort();
            for k in kids {
                if !k.join(".git").is_file() {
                    continue;
                }
                worktrees += 1;
                if let Some(g) = worktree_gitdir(&k).filter(|g| !g.is_dir()) {
                    let (b, _, _) = size_of(&k, scan);
                    problem(r, "orphans", format!("worktree {name}: its repository no longer knows it ({} is gone)", anonymise(&g)), &k, b,
                        "save anything unmerged, remove its links (cmd /c rmdir each), then delete the folder; `git worktree prune` in its repository".into());
                }
            }
            let (b, _, newest) = size_of(&round, scan);
            if worktrees == 0 && age(newest) > opts.stale && b > 0 {
                problem(
                    r,
                    "orphans",
                    format!(
                        "round folder {name}: no worktree, untouched for {} days",
                        age(newest).as_secs() / 86_400
                    ),
                    &round,
                    b,
                    "keep its REPORT.md (KB0 moves reports into the knowledge base), then delete it (links first)"
                        .into(),
                );
            }
        }
    }
    let targets = reg.projects.join("rust-targets");
    if let Ok(rd) = fs::read_dir(&targets) {
        let mut dirs: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in dirs {
            if !["CACHEDIR.TAG", ".rustc_info.json"].iter().any(|m| d.join(m).is_file()) {
                continue;
            }
            let n = d.file_name().map_or_default(|n| n.to_string_lossy().to_lowercase());
            let checkout = reg.projects.join(&n).join("rust").is_dir()
                || reg.projects.join(&n).join("Cargo.toml").is_file()
                || round_names.contains(&n)
                || fs::read_dir(&reg.projects).is_ok_and(|rd| {
                    rd.filter_map(Result::ok).any(|e| {
                        e.file_name()
                            .to_string_lossy()
                            .to_lowercase()
                            .ends_with(&format!("-{n}"))
                    })
                });
            let (b, _, newest) = size_of(&d, scan);
            if !checkout && age(newest) > opts.live {
                problem(
                    r,
                    "orphans",
                    format!("build folder {n}: no checkout or round of that name"),
                    &d,
                    b,
                    "delete it (python -m bfbc2core.caches --prune-targets --delete, or bfbc2 data apply of the plan)"
                        .into(),
                );
            }
        }
    }
}

/// Runs the doctor.
#[must_use]
pub fn run(reg: &Registry, from: RootFrom, opts: &Options) -> Report {
    let mut r = Report {
        data_root: anonymise(&reg.root),
        data_root_from: from,
        data_root_exists: reg.root.is_dir(),
        projects: anonymise(&reg.projects),
        sets: Vec::new(),
        duplicates: Vec::new(),
        links: Vec::new(),
        problems: Vec::new(),
        projects_bytes: 0,
        private_checked: 0,
        public_repos: Vec::new(),
    };
    let projects = reg.projects.clone();
    let scope: Vec<String> = reg.scope.iter().map(|s| s.to_lowercase()).collect();
    // only the folders the data architecture covers (the user's other projects are not walked)
    let skip = move |p: &Path| {
        !scope.is_empty()
            && p.parent() == Some(projects.as_path())
            && !p
                .file_name()
                .is_some_and(|n| scope.contains(&n.to_string_lossy().to_lowercase()))
    };
    let scan = opts.scan_projects.then(|| fsx::walk(&reg.projects, 4, &skip));
    if let Some(w) = &scan {
        r.projects_bytes = w.bytes;
    }
    for s in reg.ordered() {
        check_set(reg, s, opts, scan.as_ref(), &mut r);
    }
    let located: Vec<(&Set, PathBuf)> = reg.ordered().into_iter().map(|s| (s, reg.locate(s).path)).collect();
    // game copies: the registered installs and every game copy under the projects folder
    let mut copies: Vec<PathBuf> = located
        .iter()
        .filter(|(s, p)| s.kind == "installs" && p.is_dir() && is_game_copy(p))
        .map(|(_, p)| p.clone())
        .collect();
    if let Some(w) = &scan {
        for d in w.folders.keys() {
            if is_game_copy(d) && !copies.iter().any(|c| fsx::is_under(d, c) || fsx::is_under(c, d)) {
                copies.push(d.clone());
            }
        }
    }
    // the reference copy others duplicate: battlefield-opfor's engine (round REPO-05: was the retired OPFOR's game\)
    let reference = reg
        .sets
        .get("bfo-engine")
        .map(|s| reg.locate(s).path)
        .filter(|p| p.is_dir());
    let retail = reg
        .sets
        .get("bfbc2-retail")
        .map(|s| reg.locate(s).path)
        .filter(|p| p.is_dir());
    for c in &copies {
        for with in [&reference, &retail].into_iter().flatten() {
            if fsx::is_under(c, with) || fsx::is_under(with, c) {
                continue;
            }
            let d = compare_copies(c, with, opts.full);
            let shareable = d.same_bytes - d.linked_bytes;
            if shareable >= opts.large && Some(with) == reference.as_ref() {
                problem(&mut r, "duplicates", format!("{} of this game copy duplicate {} ({} files)", size_text(shareable), d.with, d.same_files), c, shareable,
                    "bfbc2 data plan shares them as hard links to installs\\bfbc2-base (writers replace files, so a copy's own installs stay its own)".into());
            }
            r.duplicates.push(d);
        }
    }
    if let Some(w) = &scan {
        check_links(reg, w, &copies, &located, &mut r);
        for (p, what) in scratch_folders(reg) {
            let (b, _, newest) = size_of(&p, scan.as_ref());
            if b > 0 && age(newest) > opts.stale {
                problem(
                    &mut r,
                    "scratch",
                    format!(
                        "stale scratch: {what}, untouched for {} days",
                        age(newest).as_secs() / 86_400
                    ),
                    &p,
                    b,
                    "bfbc2 data plan deletes it after the rounds that may compare against it".into(),
                );
            }
        }
        check_orphans(reg, opts, scan.as_ref(), &mut r);
        check_privacy(reg, w, &mut r);
        check_unregistered(reg, w, opts, &located, &copies, &mut r);
    }
    r
}

fn check_links(reg: &Registry, w: &Walk, copies: &[PathBuf], located: &[(&Set, PathBuf)], r: &mut Report) {
    let installs: Vec<&PathBuf> = located
        .iter()
        .filter(|(s, _)| s.kind == "installs")
        .map(|(_, p)| p)
        .chain(copies.iter())
        .collect();
    for l in &w.links {
        let target = l.target.clone().unwrap_or_default();
        let registered = located.iter().any(|(s, _)| reg.legacy(s).iter().any(|lp| lp == &l.at));
        let dangerous = !registered
            && installs
                .iter()
                .any(|g| fsx::is_under(&target, g) || fsx::is_under(g, &target));
        if dangerous {
            problem(
                r,
                "links",
                format!(
                    "a game copy is reachable through this link ({}): a delete that follows it empties the game",
                    anonymise(&target)
                ),
                &l.at,
                0,
                format!(
                    "remove the link itself: cmd /c rmdir \"{}\" (never del /s or a recursive delete through it); a round gets a hard-linked copy instead",
                    anonymise(&l.at)
                ),
            );
        } else if !l.alive {
            problem(
                r,
                "links",
                format!("a dead link (its target {} is gone)", anonymise(&target)),
                &l.at,
                0,
                format!("cmd /c rmdir \"{}\"", anonymise(&l.at)),
            );
        }
        r.links.push(LinkReport {
            at: anonymise(&l.at),
            target: anonymise(&target),
            alive: l.alive,
            dangerous,
            registered,
            real_at: l.at.clone(),
        });
    }
}

/// Text that marks decompiler output (Ghidra's), each in two halves so this file does not hold it whole: a tracked
/// file of a public repository holding any of them joined has left the private tier.
pub const DECOMP_MARKERS: [[&str; 2]; 4] = [
    ["WARNING: Subroutine does not ", "return"],
    ["/* WARNING: Removing ", "unreachable block"],
    ["undefined4 ", "FUN_"],
    ["// Decompiled ", "by"],
];

/// A repository's remotes (`git remote`; none: no remote, or not a repository).
fn remotes(repo: &Path) -> Vec<String> {
    std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .arg("remote")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or_default(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::to_string)
                .filter(|l| !l.is_empty())
                .collect()
        })
}

/// The repository holding `p`: the nearest folder at or above it with a `.git`, up to `stop`.
fn repo_of(p: &Path, stop: &Path) -> Option<PathBuf> {
    p.ancestors()
        .take_while(|a| fsx::is_under(a, stop) && *a != stop)
        .find(|a| a.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Tracked files of a repository holding decompiler output ([`DECOMP_MARKERS`]); text files under 1 MB.
#[must_use]
pub fn leaked_decomp(repo: &Path) -> Vec<String> {
    let Some(out) = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["ls-files", "-z"])
        .output()
        .ok()
    else {
        return Vec::new();
    };
    let list = String::from_utf8_lossy(&out.stdout).into_owned();
    let markers: Vec<String> = DECOMP_MARKERS.iter().map(|m| m.concat()).collect();
    let mut hits: Vec<String> = list
        .split('\0')
        .filter(|f| !f.is_empty())
        .collect::<Vec<_>>()
        .par_iter()
        .filter(|f| {
            let p = fsx::join_rel(repo, f);
            fs::metadata(&p).is_ok_and(|m| m.len() < 1_000_000)
                && fs::read(&p).is_ok_and(|b| {
                    let t = String::from_utf8_lossy(&b);
                    markers.iter().any(|m| t.contains(m.as_str()))
                })
        })
        .map(|f| (*f).to_string())
        .collect();
    hits.sort();
    hits
}

fn check_privacy(reg: &Registry, w: &Walk, r: &mut Report) {
    let private = reg.private_paths();
    let fix_remote =
        "a private folder never has a remote: `git remote remove <name>` in it (and check nothing was pushed)";
    for p in &private {
        let repo = p.ancestors().find(|a| a.join(".git").exists());
        if let Some(repo) = repo
            && !remotes(repo).is_empty()
        {
            problem(
                r,
                "privacy",
                format!("private data in a repository with a remote ({})", anonymise(repo)),
                p,
                0,
                fix_remote.into(),
            );
        }
    }
    // the public repositories: the projects with a remote
    let mut public: Vec<PathBuf> = fs::read_dir(&reg.projects).map_or_default(|rd| {
        rd.filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.join(".git").exists())
            .collect()
    });
    public.sort();
    // the projects the data architecture covers (the registry's scope; the user's other projects are not read)
    let in_scope = |p: &Path| {
        reg.scope.is_empty()
            || p.file_name()
                .is_some_and(|n| reg.scope.iter().any(|s| s.eq_ignore_ascii_case(&n.to_string_lossy())))
    };
    public.retain(|p| in_scope(p) && !private.iter().any(|x| fsx::is_under(p, x)) && !remotes(p).is_empty());
    r.private_checked = private.len();
    r.public_repos = public.iter().map(|p| anonymise(p)).collect();
    for l in &w.links {
        let Some(t) = &l.target else { continue };
        if private.iter().any(|x| fsx::is_under(t, x))
            && let Some(repo) = repo_of(&l.at, &reg.projects).filter(|rp| public.contains(rp))
        {
            problem(
                r,
                "privacy",
                format!(
                    "a public repository ({}) links into private data ({})",
                    anonymise(&repo),
                    anonymise(t)
                ),
                &l.at,
                0,
                format!(
                    "cmd /c rmdir \"{}\"; private data is read from its own folder, never through a public checkout",
                    anonymise(&l.at)
                ),
            );
        }
    }
    for repo in &public {
        for f in leaked_decomp(repo) {
            problem(r, "privacy", "decompiler output tracked in a public repository".into(), &fsx::join_rel(repo, &f), 0,
                "move it to battlefield-decomp-work (the private tier), `git rm --cached` it, and never push it; if pushed, rewrite that history".into());
        }
    }
}

fn check_unregistered(
    reg: &Registry,
    w: &Walk,
    opts: &Options,
    located: &[(&Set, PathBuf)],
    copies: &[PathBuf],
    r: &mut Report,
) {
    let known: Vec<&PathBuf> = located.iter().map(|(_, p)| p).collect();
    let already: Vec<PathBuf> = r.problems.iter().map(|p| PathBuf::from(&p.path)).collect();
    let mut reported: Vec<PathBuf> = Vec::new();
    for (d, (b, _, _)) in &w.folders {
        if *b < opts.large || d == &reg.projects {
            continue;
        }
        let depth = d.strip_prefix(&reg.projects).map_or(0, |p| p.components().count());
        if depth < 2 {
            continue; // the projects themselves
        }
        let inside_known = known.iter().any(|k| fsx::is_under(d, k) || fsx::is_under(k, d));
        let in_copy = copies.iter().any(|c| fsx::is_under(d, c));
        let shown = PathBuf::from(anonymise(d));
        let done = reported.iter().any(|x| fsx::is_under(d, x)) || already.iter().any(|x| fsx::is_under(&shown, x));
        let build = d.components().any(|c| {
            let c = c.as_os_str().to_string_lossy().to_lowercase();
            c == "target" || c == "rust-targets" || c == ".git"
        });
        if inside_known || in_copy || done || build {
            continue;
        }
        reported.push(d.clone());
        let fix = if copies.iter().any(|c| fsx::is_under(c, d)) {
            "it holds a game copy: see duplicated content".to_string()
        } else {
            format!(
                "register it (kind and budget) in {}, or delete it if nothing reads it",
                anonymise(&reg.root.join("registry.json"))
            )
        };
        problem(
            r,
            "unregistered",
            format!("{} in no registered set", size_text(*b)),
            d,
            *b,
            fix,
        );
    }
}

/// The report as text.
#[must_use]
#[allow(clippy::too_many_lines, reason = "the report's sections, in order")]
pub fn render(r: &Report) -> String {
    use std::fmt::Write as _;
    let mut o = String::new();
    let from = match r.data_root_from {
        RootFrom::Given => "--data-root",
        RootFrom::Env => "BFBC2_DATA",
        RootFrom::Settings => "settings data_root",
        RootFrom::Default => "default: <projects>\\_data",
    };
    let _ = writeln!(
        o,
        "data root  {} ({from}{})",
        r.data_root,
        if r.data_root_exists { "" } else { "; not made yet" }
    );
    let _ = writeln!(o, "projects   {} ({} walked)", r.projects, size_text(r.projects_bytes));
    let _ = writeln!(o, "\ndata sets ({})", r.sets.len());
    for s in &r.sets {
        let at = match s.at {
            Where::Home => "home",
            Where::Legacy => "legacy",
            Where::InPlace => "in place",
            Where::Missing => "MISSING",
        };
        let budget = s.budget.map_or_default(|b| format!(" / {}", size_text(b)));
        let _ = writeln!(
            o,
            "  {:<34} {at:<8} {:>9}{budget:<11} {}",
            format!("{}/{}", s.kind, s.name),
            size_text(s.bytes),
            s.path
        );
        let _ = writeln!(
            o,
            "      manifest: {}{}",
            s.verify.as_deref().unwrap_or("none"),
            if s.private { "; PRIVATE" } else { "" }
        );
        if !s.consumers.is_empty() {
            let _ = writeln!(o, "      used by: {}", s.consumers.join("; "));
        }
    }
    if !r.duplicates.is_empty() {
        let _ = writeln!(
            o,
            "\ngame copies compared ({})",
            if r.duplicates.first().is_some_and(|d| d.full) {
                "every byte"
            } else {
                "size, head and tail"
            }
        );
        for d in &r.duplicates {
            let _ = writeln!(
                o,
                "  {}\n      vs {}: {} alike in {} files, {} already hard links",
                d.copy,
                d.with,
                size_text(d.same_bytes),
                d.same_files,
                size_text(d.linked_bytes)
            );
        }
    }
    let _ = writeln!(
        o,
        "\nprivacy: {} private folders checked; {} public repositories scanned for decompiler output and links into them ({})",
        r.private_checked,
        r.public_repos.len(),
        r.public_repos.join(", ")
    );
    let n_links = r.links.len();
    let bad = r.links.iter().filter(|l| l.dangerous).count();
    let _ = writeln!(o, "\nlinks: {n_links} junctions or symbolic links, {bad} dangerous");
    let mut sections: BTreeMap<&str, Vec<&Problem>> = BTreeMap::new();
    for p in &r.problems {
        sections.entry(p.section.as_str()).or_default().push(p);
    }
    let order = [
        "sets",
        "duplicates",
        "scratch",
        "links",
        "privacy",
        "orphans",
        "unregistered",
    ];
    let _ = writeln!(
        o,
        "\nproblems ({}, {} involved)",
        r.problems.len(),
        size_text(r.problems.iter().map(|p| p.bytes).sum())
    );
    for sec in order {
        let Some(ps) = sections.get(sec) else { continue };
        let _ = writeln!(o, "  [{sec}]");
        for (i, p) in ps.iter().enumerate() {
            if sec == "links" && i >= 12 {
                let _ = writeln!(
                    o,
                    "    ... and {} more links like these (--json lists them all)",
                    ps.len() - 12
                );
                break;
            }
            let _ = writeln!(o, "    {}\n      {}\n      fix: {}", p.what, p.path, p.fix);
        }
    }
    o
}
