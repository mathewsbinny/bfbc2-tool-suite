//! `bc2tools spec`: the specification's traceability index (the retired `spec/trace.py`, ported in round
//! TOOLS-RS1). It checks `spec/**/*.md` against `spec/rules/` and the evidence they cite.
//!
//! ```text
//! bc2tools spec --check            every rule ID in the markdown is in the index and the other way round, each
//!                                  rule's status backed by its evidence, every cited test and code path present,
//!                                  every index shard exactly what --emit writes
//! bc2tools spec --lint [FILE ...]  the markdown alone (no index), for the files given or every file
//! bc2tools spec --emit             writes the index from the markdown (after editing rules)
//! bc2tools spec --coverage         rules per status and per area, rules without a test, tests that cite no rule
//! bc2tools spec --json             the --coverage numbers as JSON
//! ```
//!
//! The index is one JSON shard per markdown file that defines rules, at the same path under `spec/rules/`
//! (`spec/engine/gameplay.md` -> `spec/rules/engine/gameplay.json`): `{"about": ..., "rules": [...]}` with sorted
//! keys, the rules in the order of their headings; `--check` fails a shard over [`SHARD_LIMIT`].
//!
//! A rule is a heading `### <AREA>-<SECTION>-<n>: <title>` (level 3 or 4). Its body holds one status line,
//! `Status: **verified**` (or implemented, observed, inferred; optionally ` · Variants: ...`), and its evidence as
//! bracketed items: `[test: path::name]` (a Python `def` / `class` or a Rust `fn` in that file), `[code: path:line]`
//! (or `path:first-last`), `[data: ...]`, `[exe: ...]`, `[inferred: ...]`, `[doc: path:line]`. Paths are relative to
//! the suite; `bfo:` names battlefield-opfor's checkout (`BFBC2_BFO_ROOT`, else beside the suite), `private:` the
//! private decompilation repository (`BFBC2_DECOMP_DB`, else `battlefield-decomp-work/bfbc2-decomp` beside or above
//! the suite), each checked only when that checkout is there (`private:` citations are counted and skipped without
//! it); `xenolith:` names the xenolith checkout (`BFBC2_XENOLITH_ROOT`, else beside the suite), checked the same way.
//! `opfor@<commit>:path` names a file of Project OPFOR BFBC2 as it was at that commit, read with `git cat-file` from
//! its archived repository ([`OPFOR_MIRROR_ENV`], else the data root's [`OPFOR_MIRROR`]: the bare mirror round
//! OPFOR-RETIRE1 made when the project was retired; round REPO-05). Without it they are counted, not checked, and
//! `--check` says so in a `warn` line (a GitHub Actions warning in CI); the unpinned `opfor:` (the working tree) is
//! refused (round BFO-DATA3). A status needs its evidence:
//! verified a test, implemented a code citation, observed a data or exe item, inferred an inferred item.
//!
//! A citation of something the suite no longer has (a deleted Python test or module, a retired document) is marked
//! historical, `[test: retired: old/path.py::name]` (also `code` and `doc`): it is kept as a record, not checked
//! against the files, and counts toward no status.
//!
//! A test cites a rule when the index names it, or when a comment `# spec: ID[, ID ...]` / `// spec: ID[, ...]` sits
//! on its definition line or the comment lines directly above it; `--check` checks every such comment names a rule.
//! Every rule ID the prose names must be defined; IDs of the [`EXTERNAL`] areas must be in that area's index.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;

use regex::Regex;

use crate::Outcome;
use crate::text::{Json, dumps, py_space, read_text, read_text_lossy, rel, splitlines, strip};

/// A shard past 80% of the committed-file limit (1,000,000 bytes) fails `--check`.
pub const SHARD_LIMIT: usize = 800_000;
/// The statuses, in order.
pub const STATUSES: [&str; 4] = ["verified", "implemented", "observed", "inferred"];
const KINDS: [&str; 6] = ["test", "code", "data", "exe", "inferred", "doc"];
/// Rule IDs of other indexes the specification may name: area -> the JSON list of `{"id": ...}` that defines them
/// (L1: the map editor's placement study, IDs such as L1-CQ-001w; moved from bfbc2-map-editor/placement/ when that
/// folder was retired).
pub const EXTERNAL: [(&str, &str); 1] = [("L1", "rust/bc2-levelwrite/data/l1_rules.json")];
const SKIP_DIRS: [&str; 4] = ["target", "__pycache__", ".git", "node_modules"];

fn needs(status: &str) -> &'static [&'static str] {
    match status {
        "verified" => &["test"],
        "implemented" => &["code"],
        "observed" => &["data", "exe"],
        _ => &["inferred"],
    }
}

const ID: &str = r"[A-Z][A-Z0-9]*-[A-Z][A-Z0-9]*-\d+";

#[allow(clippy::expect_used, reason = "constant patterns")]
fn re(p: &str) -> Regex {
    Regex::new(p).expect("pattern")
}

static HEADING: LazyLock<Regex> = LazyLock::new(|| re(r"^(#{1,6})\s+(.*?)\s*$"));
static RULE_HEADING: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^#{{3,4}}\s+({ID}):\s+(.+?)\s*$")));
static LOOSE_ID: LazyLock<Regex> =
    LazyLock::new(|| re(&format!(r"^#{{1,6}}\s+(?:({ID})\b|[A-Z][A-Z0-9]*(?:-[A-Z0-9]+)+\s*:)")));
static STATUS: LazyLock<Regex> = LazyLock::new(|| re(r"^Status:\s+\*\*(\w+)\*\*(?:\s+·\s+Variants:\s+(.+?))?\s*$"));
static EVIDENCE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"\[({}):\s*([^\]]+?)\s*\]", KINDS.join("|"))));
static CODE_REF: LazyLock<Regex> = LazyLock::new(|| re(r"^(.+?):(\d+)(?:-(\d+))?$"));
static SPEC_COMMENT: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?:#|//)\s*spec:\s*({ID}(?:\s*,\s*{ID})*)")));
static PY_DEF: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*(?:async\s+)?(?:def|class)\s+(\w+)"));
static RS_FN: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)"));
static PY_TEST: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:async\s+)?def\s+(test_\w+)"));
static MENTION: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"\b({ID}[a-z]?)\b")));

/// One rule.
#[derive(Debug, Clone)]
pub struct Rule {
    /// `AREA-SECTION-n`
    pub id: String,
    /// its heading's title
    pub title: String,
    /// its markdown file, relative to the suite
    pub file: String,
    /// its heading's line
    pub line: usize,
    /// its status
    pub status: String,
    /// its variants (may be empty)
    pub variants: String,
    /// its evidence: (kind, ref)
    pub evidence: Vec<(String, String)>,
}

impl Rule {
    /// The rule as its index shard holds it.
    #[must_use]
    pub fn index(&self) -> Json {
        let mut d = vec![
            ("id".to_owned(), Json::s(&self.id)),
            ("title".to_owned(), Json::s(&self.title)),
            ("file".to_owned(), Json::s(&self.file)),
            ("status".to_owned(), Json::s(&self.status)),
        ];
        if !self.variants.is_empty() {
            d.push(("variants".to_owned(), Json::s(&self.variants)));
        }
        let ev = self
            .evidence
            .iter()
            .map(|(k, r)| Json::Obj(vec![("kind".to_owned(), Json::s(k)), ("ref".to_owned(), Json::s(r))]))
            .collect();
        d.push(("evidence".to_owned(), Json::Arr(ev)));
        Json::Obj(d)
    }
}

/// One test of the suite and the rules it cites by comment.
#[derive(Debug, Clone)]
pub struct Test {
    /// its file, relative to the suite
    pub path: String,
    /// its name
    pub name: String,
    /// its definition's line
    pub line: usize,
    /// the rule IDs its `spec:` comments name
    pub cites: Vec<String>,
}

/// The environment variable naming the archived Project OPFOR BFBC2 repository (a bare mirror or a clone).
pub const OPFOR_MIRROR_ENV: &str = "BFBC2_OPFOR_MIRROR";
/// The archived Project OPFOR BFBC2 repository inside the data root: the bare mirror of round OPFOR-RETIRE1.
pub const OPFOR_MIRROR: [&str; 4] = ["archive", "projects", "opfor-legacy", "mirror.git"];

/// The data root as the suite's tools find it (`bc2_gamefs::dataroot`'s order, without the dependency): `env_data`
/// (`BFBC2_DATA`), else the settings file's `data_root` (`settings`: `BFBC2_SETTINGS`, else
/// `%APPDATA%\bfbc2-tool-suite\settings.json`), else the `_data` of the first folder above the suite that holds one
/// (a round's worktree under `_rounds\` finds the projects folder's), else `_data` beside the suite.
#[must_use]
pub fn data_root(suite: &Path, env_data: Option<&Path>, settings: Option<&Path>) -> PathBuf {
    if let Some(d) = env_data.filter(|d| !d.as_os_str().is_empty()) {
        return d.to_path_buf();
    }
    let setting = settings
        .and_then(|f| std::fs::read(f).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .filter(|v| v.get("format").and_then(serde_json::Value::as_str) == Some("bfbc2-settings/1"))
        .and_then(|v| {
            v.get("data_root")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .filter(|d| !d.is_empty());
    if let Some(d) = setting {
        return PathBuf::from(d);
    }
    let parent = suite.parent().unwrap_or(suite);
    parent
        .ancestors()
        .map(|d| d.join("_data"))
        .find(|d| d.is_dir())
        .unwrap_or_else(|| parent.join("_data"))
}

/// The archived Project OPFOR BFBC2 repository: `env_mirror` (`BFBC2_OPFOR_MIRROR`), else [`OPFOR_MIRROR`] in the
/// [`data_root`].
#[must_use]
pub fn opfor_mirror(
    suite: &Path,
    env_mirror: Option<&Path>,
    env_data: Option<&Path>,
    settings: Option<&Path>,
) -> PathBuf {
    if let Some(m) = env_mirror.filter(|m| !m.as_os_str().is_empty()) {
        return m.to_path_buf();
    }
    OPFOR_MIRROR
        .iter()
        .fold(data_root(suite, env_data, settings), |p, s| p.join(s))
}

/// Whether `dir` is a git repository `git -C dir cat-file` reads: a checkout (`.git`) or a bare repository (`HEAD`
/// and `objects`).
#[must_use]
pub fn is_git_repo(dir: &Path) -> bool {
    dir.join(".git").exists() || (dir.join("HEAD").is_file() && dir.join("objects").is_dir())
}

/// Why a citation is not checked here.
enum Skip {
    /// the private decompilation repository is not here
    Private,
    /// the archived Project OPFOR BFBC2 repository is not here
    Opfor,
}

/// What a cited path names.
enum Cited {
    /// the file's lines, and whether it is Rust (for its `fn` names)
    Lines(Rc<Vec<String>>, bool),
    /// absent where it must be present
    Missing,
    /// not checked: its checkout is not here (counted when `Some`)
    Skipped(Option<Skip>),
}

/// The checkouts and the caches of one run.
pub struct Spec {
    /// the suite
    pub suite: PathBuf,
    /// the archived Project OPFOR BFBC2 repository, read at pinned commits ([`opfor_mirror`])
    pub opfor: PathBuf,
    /// battlefield-opfor
    pub bfo: PathBuf,
    /// the xenolith checkout
    pub xenolith: PathBuf,
    /// the private decompilation repository
    pub private: PathBuf,
    /// `private:` citations not checked (the repository is not here)
    pub skipped_private: RefCell<Vec<String>>,
    /// `opfor@<commit>:` citations not checked (the archived repository is not here)
    pub skipped_opfor: RefCell<Vec<String>>,
    /// `opfor@<commit>:` citations read from the archived repository
    pub checked_opfor: RefCell<usize>,
    lines: RefCell<HashMap<PathBuf, Rc<Vec<String>>>>,
    pinned: RefCell<HashMap<String, Option<Rc<Vec<String>>>>>,
    external: RefCell<HashMap<String, Option<HashSet<String>>>>,
}

impl Spec {
    /// The suite at `suite`, the other checkouts found as the Python found them.
    #[must_use]
    pub fn new(suite: &Path) -> Spec {
        let parent = suite.parent().unwrap_or(suite).to_path_buf();
        let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let decomp = Path::new("battlefield-decomp-work").join("bfbc2-decomp");
        let private = env("BFBC2_DECOMP_DB").unwrap_or_else(|| {
            parent
                .ancestors()
                .map(|d| d.join(&decomp))
                .find(|p| p.is_dir())
                .unwrap_or_else(|| parent.join(&decomp))
        });
        Spec {
            suite: suite.to_path_buf(),
            opfor: opfor_mirror(
                suite,
                env(OPFOR_MIRROR_ENV).as_deref(),
                env("BFBC2_DATA").as_deref(),
                env("BFBC2_SETTINGS")
                    .or_else(|| env("APPDATA").map(|a| a.join("bfbc2-tool-suite").join("settings.json")))
                    .as_deref(),
            ),
            bfo: env("BFBC2_BFO_ROOT").unwrap_or_else(|| parent.join("battlefield-opfor")),
            xenolith: env("BFBC2_XENOLITH_ROOT").unwrap_or_else(|| parent.join("xenolith")),
            private,
            skipped_private: RefCell::new(Vec::new()),
            skipped_opfor: RefCell::new(Vec::new()),
            checked_opfor: RefCell::new(0),
            lines: RefCell::new(HashMap::new()),
            pinned: RefCell::new(HashMap::new()),
            external: RefCell::new(HashMap::new()),
        }
    }

    /// Round REPO-05: how the `opfor@<commit>:` citations went, appended to `out` - how many were read from the
    /// archived repository, or, when it is missing, a `warn` line saying how many were NOT checked and where it was
    /// looked for (with `ci`, also a GitHub Actions `::warning`), so a run without it is never silently green.
    pub fn opfor_report(&self, out: &mut String, ci: bool) {
        let skipped = self.skipped_opfor.borrow().len();
        let checked = *self.checked_opfor.borrow();
        if skipped > 0 {
            let msg = format!(
                "{skipped} opfor@<commit>: citation(s) NOT CHECKED: the archived Project OPFOR BFBC2 repository is \
                 not at {} (set {OPFOR_MIRROR_ENV} to the opfor-legacy mirror, or BFBC2_DATA to the data root \
                 holding it)",
                self.opfor.display()
            );
            let _ = writeln!(out, "warn {msg}");
            if ci {
                let _ = writeln!(out, "::warning title=spec: opfor citations not checked::{msg}");
            }
        } else if checked > 0 {
            let _ = writeln!(
                out,
                "ok   {checked} opfor@<commit>: citation(s) read from {}",
                self.opfor.display()
            );
        }
    }

    fn rules_dir(&self) -> PathBuf {
        self.suite.join("spec").join("rules")
    }

    fn rel(&self, p: &Path) -> String {
        rel(p, &self.suite)
    }

    fn file_lines(&self, p: &Path) -> Rc<Vec<String>> {
        if let Some(l) = self.lines.borrow().get(p) {
            return l.clone();
        }
        let text = read_text_lossy(p).unwrap_or_default();
        let l = Rc::new(splitlines(&text).into_iter().map(str::to_owned).collect::<Vec<_>>());
        self.lines.borrow_mut().insert(p.to_path_buf(), l.clone());
        l
    }

    /// Every spec markdown file (os.walk order: a folder's files, then its sorted subfolders).
    #[must_use]
    pub fn md_files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        walk(
            &self.suite.join("spec"),
            &|d| !SKIP_DIRS.contains(&d),
            &mut |dir, files| {
                out.extend(files.iter().filter(|f| f.ends_with(".md")).map(|f| dir.join(f)));
            },
        );
        out
    }

    /// The rules of one markdown file; `problems` gets what is malformed.
    pub fn parse(&self, path: &Path, problems: &mut Vec<String>) -> Vec<Rule> {
        let mut rules: Vec<Rule> = Vec::new();
        let mut cur: Option<usize> = None;
        let where_ = self.rel(path);
        let mut in_fence = false;
        let text = read_text_lossy(path).unwrap_or_default();
        for (n, line) in splitlines(&text).into_iter().enumerate() {
            let n = n + 1;
            if line.trim_start_matches(py_space).starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if in_fence {
                if let Some(r) = cur.and_then(|i| rules.get_mut(i)) {
                    add_evidence(r, line);
                }
                continue;
            }
            if HEADING.is_match(line) {
                if let Some(m) = RULE_HEADING.captures(line) {
                    rules.push(Rule {
                        id: m[1].to_owned(),
                        title: m[2].to_owned(),
                        file: where_.clone(),
                        line: n,
                        status: String::new(),
                        variants: String::new(),
                        evidence: Vec::new(),
                    });
                    cur = Some(rules.len() - 1);
                    continue;
                }
                if LOOSE_ID.is_match(line) {
                    problems.push(format!(
                        "{where_}:{n}: a rule heading must be level 3 or 4 and read \"<ID>: <title>\""
                    ));
                }
                cur = None;
                continue;
            }
            let Some(r) = cur.and_then(|i| rules.get_mut(i)) else {
                continue;
            };
            if let Some(s) = STATUS.captures(line) {
                if !r.status.is_empty() {
                    problems.push(format!("{where_}:{n}: {} has a second status line", r.id));
                }
                r.status = s[1].to_owned();
                r.variants = s.get(2).map_or(String::new(), |m| m.as_str().to_owned());
                continue;
            }
            add_evidence(r, line);
        }
        for r in &rules {
            if r.status.is_empty() {
                problems.push(format!("{where_}:{}: {} has no \"Status: **...**\" line", r.line, r.id));
            } else if !STATUSES.contains(&r.status.as_str()) {
                problems.push(format!(
                    "{where_}:{}: {}: status \"{}\" is not one of {}",
                    r.line,
                    r.id,
                    r.status,
                    STATUSES.join(", ")
                ));
            } else if !r.evidence.iter().any(|(k, _)| needs(&r.status).contains(&k.as_str())) {
                problems.push(format!(
                    "{where_}:{}: {} is {} but cites no {} evidence",
                    r.line,
                    r.id,
                    r.status,
                    needs(&r.status).join(" or ")
                ));
            }
            if r.evidence.is_empty() {
                problems.push(format!("{where_}:{}: {} cites no evidence", r.line, r.id));
            }
        }
        rules
    }

    /// What a cited path names: its lines, its absence, or nothing checkable here.
    fn cited(&self, path: &str) -> Result<Cited, String> {
        if path.starts_with("opfor:") {
            return Err(format!(
                "{path} names Project OPFOR BFBC2's working tree, which is retiring: pin it to a commit \
                 (opfor@<commit>:path) or cite where the content lives now"
            ));
        }
        if let Some(rest) = path.strip_prefix("opfor@") {
            let Some((commit, p)) = rest.split_once(':').filter(|(c, p)| {
                (7..=40).contains(&c.len())
                    && c.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    && !p.is_empty()
            }) else {
                return Err(format!(
                    "{path}: a pinned citation reads opfor@<commit, 7-40 lower-case hex>:path"
                ));
            };
            if !is_git_repo(&self.opfor) {
                return Ok(Cited::Skipped(Some(Skip::Opfor)));
            }
            *self.checked_opfor.borrow_mut() += 1;
            return Ok(self
                .pinned_lines(commit, p)
                .map_or(Cited::Missing, |l| Cited::Lines(l, p.ends_with(".rs"))));
        }
        let (full, here) = if let Some(p) = path.strip_prefix("bfo:") {
            (self.bfo.join(p), self.bfo.is_dir())
        } else if let Some(p) = path.strip_prefix("xenolith:") {
            (self.xenolith.join(p), self.xenolith.is_dir())
        } else if let Some(p) = path.strip_prefix("private:") {
            let here = self.private.join("opfor-research").is_dir();
            if !here {
                return Ok(Cited::Skipped(Some(Skip::Private)));
            }
            (self.private.join(p), here)
        } else {
            (self.suite.join(path), true)
        };
        Ok(if full.is_file() {
            Cited::Lines(self.file_lines(&full), path.ends_with(".rs"))
        } else if here {
            Cited::Missing
        } else {
            Cited::Skipped(None)
        })
    }

    /// The lines of `p` at Project OPFOR BFBC2's `commit` (`git cat-file blob`), or None if it has no such file.
    fn pinned_lines(&self, commit: &str, p: &str) -> Option<Rc<Vec<String>>> {
        let key = format!("{commit}:{p}");
        if let Some(l) = self.pinned.borrow().get(&key) {
            return l.clone();
        }
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&self.opfor)
            .args(["cat-file", "blob", &key])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                let text = String::from_utf8_lossy(&o.stdout).into_owned();
                Rc::new(splitlines(&text).into_iter().map(str::to_owned).collect::<Vec<_>>())
            });
        self.pinned.borrow_mut().insert(key, out.clone());
        out
    }

    fn defined_names(lines: &[String], rust: bool) -> HashSet<String> {
        let pat: &Regex = if rust { &RS_FN } else { &PY_DEF };
        lines
            .iter()
            .filter_map(|l| pat.captures(l).map(|m| m[1].to_owned()))
            .collect()
    }

    fn check_evidence(&self, r: &Rule, problems: &mut Vec<String>) {
        for (kind, rf) in &r.evidence {
            if kind != "test" && kind != "code" && kind != "doc" {
                continue;
            }
            let m = if kind == "test" { None } else { CODE_REF.captures(rf) };
            let (path, name) = if kind == "test" {
                rf.split_once("::").unwrap_or((rf.as_str(), ""))
            } else {
                (
                    m.as_ref().map_or(rf.as_str(), |m| m.get(1).map_or("", |g| g.as_str())),
                    "",
                )
            };
            let lines = match self.cited(path) {
                Err(e) => {
                    problems.push(format!("{}:{}: {}: {e}", r.file, r.line, r.id));
                    continue;
                }
                Ok(Cited::Skipped(skip)) => {
                    let list = match skip {
                        Some(Skip::Private) => &self.skipped_private,
                        Some(Skip::Opfor) => &self.skipped_opfor,
                        None => continue,
                    };
                    list.borrow_mut().push(format!("{}: {rf}", r.id));
                    continue;
                }
                Ok(Cited::Missing) => {
                    let what = if kind == "test" { "test" } else { kind.as_str() };
                    problems.push(format!(
                        "{}:{}: {}: {what} file {path} does not exist",
                        r.file, r.line, r.id
                    ));
                    continue;
                }
                Ok(Cited::Lines(lines, rust)) => (lines, rust),
            };
            if kind == "test" {
                if !name.is_empty() {
                    let last = name.rsplit("::").next().unwrap_or(name);
                    if !Self::defined_names(&lines.0, lines.1).contains(last) {
                        problems.push(format!("{}:{}: {}: {path} defines no {last}", r.file, r.line, r.id));
                    }
                }
                continue;
            }
            if kind == "code" && m.is_none() {
                problems.push(format!(
                    "{}:{}: {}: code citation \"{rf}\" has no line (path:line)",
                    r.file, r.line, r.id
                ));
            }
            if let Some(m) = m {
                let num = |i: usize| m.get(i).map(|g| g.as_str().parse::<u64>().unwrap_or(u64::MAX));
                let first = num(2).unwrap_or(0);
                let end = num(3).unwrap_or(first);
                if end > lines.0.len() as u64 || first < 1 {
                    problems.push(format!("{}:{}: {}: {path} has no line {end}", r.file, r.line, r.id));
                }
            }
        }
    }

    /// Every spec file's rules: duplicates, evidence and the prose's mentions checked.
    pub fn collect_all(&self, problems: &mut Vec<String>) -> Vec<Rule> {
        let files = self.md_files();
        self.collect(problems, &files, true)
    }

    /// The given files' rules (no mention check: `--lint FILE ...`).
    pub fn collect_files(&self, problems: &mut Vec<String>, files: &[PathBuf]) -> Vec<Rule> {
        self.collect(problems, files, false)
    }

    fn collect(&self, problems: &mut Vec<String>, files: &[PathBuf], mentions: bool) -> Vec<Rule> {
        let mut rules: Vec<Rule> = Vec::new();
        for p in files {
            rules.extend(self.parse(p, problems));
        }
        // the last definition wins (a third copy names the second), as the Python's dict did
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (i, r) in rules.iter().enumerate() {
            if let Some(prev) = seen.get(&r.id).and_then(|j| rules.get(*j)) {
                problems.push(format!(
                    "{}:{}: {} is already defined at {}:{}",
                    r.file, r.line, r.id, prev.file, prev.line
                ));
            }
            seen.insert(r.id.clone(), i);
            self.check_evidence(r, problems);
        }
        if mentions {
            let ids: HashSet<&str> = seen.keys().map(String::as_str).collect();
            self.check_mentions(&ids, problems);
        }
        rules
    }

    fn external_ids(&self, area: &str) -> Option<HashSet<String>> {
        if let Some(v) = self.external.borrow().get(area) {
            return v.clone();
        }
        let file = EXTERNAL.iter().find(|(a, _)| *a == area).map(|(_, f)| *f)?;
        let v = read_text(&self.suite.join(file))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|j| {
                j.as_array().map(|a| {
                    a.iter()
                        .filter_map(|d| d.get("id"))
                        .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_owned))
                        .collect()
                })
            });
        self.external.borrow_mut().insert(area.to_owned(), v.clone());
        v
    }

    fn check_mentions(&self, ids: &HashSet<&str>, problems: &mut Vec<String>) {
        for p in self.md_files() {
            let mut in_fence = false;
            let lines = self.file_lines(&p);
            for (n, line) in lines.iter().enumerate() {
                if line.trim_start_matches(py_space).starts_with("```") {
                    in_fence = !in_fence;
                    continue;
                }
                if in_fence {
                    continue;
                }
                for m in MENTION.captures_iter(line) {
                    let name = &m[1];
                    let area = name.split('-').next().unwrap_or("");
                    let at = format!("{}:{}", self.rel(&p), n + 1);
                    if let Some((_, file)) = EXTERNAL.iter().find(|(a, _)| *a == area) {
                        match self.external_ids(area) {
                            Some(set) if set.contains(name) => {}
                            Some(_) => problems.push(format!("{at}: {name} is not in {file}")),
                            None => problems.push(format!("{at}: {name}: its index {file} is missing or no list")),
                        }
                    } else if !ids.contains(name) {
                        problems.push(format!("{at}: {name} is named but defined nowhere"));
                    }
                }
            }
        }
    }

    /// Every test source of the suite: Python `test_*.py` files in tests folders, Rust files under `rust/`.
    #[must_use]
    pub fn test_files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let suite = self.suite.clone();
        walk(
            &self.suite,
            &|d| !SKIP_DIRS.contains(&d) && !d.starts_with('.'),
            &mut |dir, files| {
                let r = if dir == suite { ".".to_owned() } else { rel(dir, &suite) };
                for f in files {
                    let py_test = f.ends_with(".py") && f.starts_with("test_") && format!("/{r}").contains("/tests");
                    if py_test || (f.ends_with(".rs") && r.starts_with("rust/")) {
                        out.push(dir.join(f));
                    }
                }
            },
        );
        out
    }

    /// The tests of one file.
    #[must_use]
    pub fn tests_in(&self, p: &Path) -> Vec<Test> {
        let lines = self.file_lines(p);
        let is_rs = p.to_string_lossy().ends_with(".rs");
        let mut out = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let (name, name_line) = if is_rs {
                if strip(line) != "#[test]" {
                    continue;
                }
                let Some(j) = (i + 1..lines.len()).find(|j| lines.get(*j).is_some_and(|l| RS_FN.is_match(l))) else {
                    continue;
                };
                let Some(m) = lines.get(j).and_then(|l| RS_FN.captures(l)) else {
                    continue;
                };
                (m[1].to_owned(), j)
            } else {
                let Some(m) = PY_TEST.captures(line) else { continue };
                (m[1].to_owned(), i)
            };
            let mut cites: Vec<String> = Vec::new();
            let mut k = name_line;
            while let Some(l) = lines.get(k) {
                if let Some(c) = SPEC_COMMENT.captures(l) {
                    cites.extend(c[1].split(',').map(|x| strip(x).to_owned()));
                }
                let st = strip(l);
                if (k < name_line && !(st.starts_with('#') || st.starts_with("//"))) || k == 0 {
                    break;
                }
                k -= 1;
            }
            out.push(Test {
                path: self.rel(p),
                name,
                line: name_line + 1,
                cites,
            });
        }
        out
    }

    /// The coverage numbers (`problems`: a test's `spec:` comment naming no rule).
    #[must_use]
    pub fn coverage(&self, rules: &[Rule], problems: Option<&mut Vec<String>>) -> Json {
        let ids: HashSet<&str> = rules.iter().map(|r| r.id.as_str()).collect();
        let mut cited: HashSet<(String, String)> = HashSet::new();
        for r in rules {
            for (k, rf) in &r.evidence {
                if k == "test" {
                    let (path, name) = rf.split_once("::").unwrap_or((rf.as_str(), ""));
                    cited.insert((path.to_owned(), name.rsplit("::").next().unwrap_or(name).to_owned()));
                }
            }
        }
        let tests: Vec<Test> = self.test_files().iter().flat_map(|p| self.tests_in(p)).collect();
        if let Some(problems) = problems {
            for t in &tests {
                for c in &t.cites {
                    if !ids.contains(c.as_str()) {
                        problems.push(format!(
                            "{}:{}: {}: \"spec: {c}\" names no rule",
                            t.path, t.line, t.name
                        ));
                    }
                }
            }
        }
        let uncited = tests
            .iter()
            .filter(|t| t.cites.is_empty() && !cited.contains(&(t.path.clone(), t.name.clone())))
            .count();
        let mut by_area: BTreeMap<&str, i64> = BTreeMap::new();
        for r in rules {
            *by_area.entry(r.id.split('-').next().unwrap_or("")).or_default() += 1;
        }
        let mut without: Vec<&str> = rules
            .iter()
            .filter(|r| !r.evidence.iter().any(|(k, _)| k == "test"))
            .map(|r| r.id.as_str())
            .collect();
        without.sort_unstable();
        let count = |s: &str| rules.iter().filter(|r| r.status == s).count() as i64;
        Json::Obj(vec![
            ("rules".into(), Json::Int(rules.len() as i64)),
            (
                "by_status".into(),
                Json::Obj(
                    STATUSES
                        .iter()
                        .map(|s| ((*s).to_owned(), Json::Int(count(s))))
                        .collect(),
                ),
            ),
            (
                "by_area".into(),
                Json::Obj(by_area.into_iter().map(|(k, v)| (k.to_owned(), Json::Int(v))).collect()),
            ),
            (
                "rules_without_test".into(),
                Json::Arr(without.into_iter().map(Json::s).collect()),
            ),
            ("tests".into(), Json::Int(tests.len() as i64)),
            ("tests_citing_a_rule".into(), Json::Int((tests.len() - uncited) as i64)),
            ("tests_citing_no_rule".into(), Json::Int(uncited as i64)),
        ])
    }

    /// Every shard `--emit` writes: path relative to `spec/rules/` (`/` separators) -> its exact text.
    #[must_use]
    pub fn shards(rules: &[Rule]) -> BTreeMap<String, String> {
        let mut sorted: Vec<&Rule> = rules.iter().collect();
        sorted.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        let mut by_file: BTreeMap<&str, Vec<&Rule>> = BTreeMap::new();
        for r in sorted {
            by_file.entry(r.file.as_str()).or_default().push(r);
        }
        by_file
            .into_iter()
            .map(|(md, rs)| {
                let about = format!(
                    "The rules of {md}: one shard of the BFBC2 tool suite specification's rule index, written by \
                     bc2tools spec --emit; checked by bc2tools spec --check."
                );
                let data = Json::Obj(vec![
                    ("about".into(), Json::Str(about)),
                    ("rules".into(), Json::Arr(rs.iter().map(|r| r.index()).collect())),
                ]);
                let sub = md.strip_prefix("spec/").unwrap_or(md);
                let stem = sub.strip_suffix(".md").unwrap_or(sub);
                (format!("{stem}.json"), dumps(&data, 1, false, true) + "\n")
            })
            .collect()
    }

    /// Every file under `spec/rules/` (relative, `/` separators), in os.walk order.
    fn existing_shards(&self) -> Vec<String> {
        let mut out = Vec::new();
        let root = self.rules_dir();
        walk(&root, &|_| true, &mut |dir, files| {
            out.extend(files.iter().map(|f| rel(&dir.join(f), &root)));
        });
        out
    }

    fn shard_path(&self, r: &str) -> PathBuf {
        let mut p = self.rules_dir();
        for part in r.split('/') {
            p.push(part);
        }
        p
    }

    fn check_index(&self, rules: &[Rule], problems: &mut Vec<String>) {
        if !self.rules_dir().is_dir() {
            problems.push("spec/rules/ is missing: bc2tools spec --emit".to_owned());
            return;
        }
        let mut index: HashMap<String, serde_json::Value> = HashMap::new();
        for p in self.existing_shards() {
            if !Path::new(&p).extension().is_some_and(|e| e == "json") {
                continue;
            }
            let Some(rs) = read_text(&self.shard_path(&p))
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|v| v.get("rules").and_then(|r| r.as_array().cloned()))
            else {
                problems.push(format!("spec/rules/{p} is not a rule shard (bc2tools spec --emit)"));
                continue;
            };
            for d in rs {
                let id = d
                    .get("id")
                    .map_or_else(String::new, |x| x.as_str().map_or_else(|| x.to_string(), str::to_owned));
                index.insert(id, d);
            }
        }
        let md: HashMap<&str, (serde_json::Value, &str)> = rules
            .iter()
            .map(|r| (r.id.as_str(), (r.index().to_serde(), r.file.as_str())))
            .collect();
        let mut missing: Vec<&str> = md.keys().copied().filter(|i| !index.contains_key(*i)).collect();
        missing.sort_unstable();
        for i in missing {
            let file = md.get(i).map_or("", |x| x.1);
            problems.push(format!(
                "{i} is in {file} but not in spec/rules/ (bc2tools spec --emit)"
            ));
        }
        let mut extra: Vec<&str> = index
            .keys()
            .map(String::as_str)
            .filter(|i| !md.contains_key(i))
            .collect();
        extra.sort_unstable();
        for i in extra {
            problems.push(format!("{i} is in spec/rules/ but in no markdown file"));
        }
        let mut both: Vec<&str> = md.keys().copied().filter(|i| index.contains_key(*i)).collect();
        both.sort_unstable();
        for i in both {
            let (Some((a, _)), Some(b)) = (md.get(i), index.get(i)) else {
                continue;
            };
            if a != b {
                let (ao, bo) = (a.as_object(), b.as_object());
                let mut keys: BTreeSet<&str> = BTreeSet::new();
                for o in [ao, bo].into_iter().flatten() {
                    keys.extend(o.keys().map(String::as_str));
                }
                let diff: Vec<&str> = keys
                    .into_iter()
                    .filter(|k| ao.and_then(|o| o.get(*k)) != bo.and_then(|o| o.get(*k)))
                    .collect();
                problems.push(format!(
                    "{i}: spec/rules/ differs from the markdown in {} (bc2tools spec --emit)",
                    diff.join(", ")
                ));
            }
        }
        let want = Spec::shards(rules);
        for p in self.existing_shards() {
            let Some(text) = want.get(&p) else {
                problems.push(format!(
                    "spec/rules/{p} is not a shard --emit writes (bc2tools spec --emit removes it)"
                ));
                continue;
            };
            if read_text(&self.shard_path(&p)).ok().as_deref() != Some(text.as_str()) {
                problems.push(format!(
                    "spec/rules/{p} is not what --emit writes (bc2tools spec --emit)"
                ));
            }
        }
        // the Python sorted the absolute paths, with Windows' separator
        let mut order: Vec<(&String, &String)> = want.iter().collect();
        order.sort_by_key(|(p, _)| p.replace('/', "\\"));
        for (p, text) in order {
            if !self.shard_path(p).is_file() {
                problems.push(format!("spec/rules/{p} is missing (bc2tools spec --emit)"));
            }
            if text.len() > SHARD_LIMIT {
                problems.push(format!(
                    "spec/rules/{p} is {} bytes, over {} (80% of the committed-file limit): split its markdown file",
                    thousands(text.len()),
                    thousands(SHARD_LIMIT)
                ));
            }
        }
    }

    /// Write every shard whose text changed and remove shards no markdown file defines any more.
    ///
    /// # Errors
    /// A shard cannot be written or removed.
    pub fn emit(&self, rules: &[Rule]) -> std::io::Result<()> {
        let want = Spec::shards(rules);
        for p in self.existing_shards() {
            if !want.contains_key(&p) {
                std::fs::remove_file(self.shard_path(&p))?;
            }
        }
        for (p, text) in &want {
            let path = self.shard_path(p);
            if read_text(&path).ok().as_deref() == Some(text.as_str()) {
                continue;
            }
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d)?;
            }
            let tmp = PathBuf::from(format!("{}.tmp", path.display()));
            std::fs::write(&tmp, text.as_bytes())?;
            std::fs::rename(&tmp, &path)?;
        }
        remove_empty_dirs(&self.rules_dir(), true)
    }
}

fn add_evidence(r: &mut Rule, line: &str) {
    for m in EVIDENCE.captures_iter(line) {
        match m[2].strip_prefix("retired:") {
            // marked historical: kept as a record, never checked, counting toward no status
            Some(old) => r.evidence.push((format!("retired-{}", &m[1]), old.trim().to_owned())),
            None => r.evidence.push((m[1].to_owned(), m[2].to_owned())),
        }
    }
}

fn remove_empty_dirs(dir: &Path, keep: bool) -> std::io::Result<()> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(()) };
    let mut subs: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    subs.sort();
    for s in subs.iter().rev() {
        remove_empty_dirs(s, false)?;
    }
    if !keep && std::fs::read_dir(dir)?.next().is_none() {
        std::fs::remove_dir(dir)?;
    }
    Ok(())
}

fn thousands(n: usize) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `os.walk(top)`: `f(folder, its sorted files)` top-down, into the sorted subfolders `keep` accepts (links to
/// folders are not walked into).
pub(crate) fn walk(top: &Path, keep: &dyn Fn(&str) -> bool, f: &mut dyn FnMut(&Path, &[String])) {
    let Ok(rd) = std::fs::read_dir(top) else { return };
    let mut dirs: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for e in rd.filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            if !e.path().is_dir() {
                files.push(name);
            }
        } else if ft.is_dir() {
            dirs.push(name);
        } else {
            files.push(name);
        }
    }
    dirs.retain(|d| keep(d));
    dirs.sort();
    files.sort();
    f(top, &files);
    for d in dirs {
        walk(&top.join(d), keep, f);
    }
}

fn get<'a>(j: &'a Json, k: &str) -> Option<&'a Json> {
    match j {
        Json::Obj(v) => v.iter().find(|(n, _)| n == k).map(|(_, x)| x),
        _ => None,
    }
}

fn int(j: Option<&Json>) -> i64 {
    if let Some(Json::Int(n)) = j { *n } else { 0 }
}

fn pairs(j: Option<&Json>, name_first: bool) -> String {
    let Some(Json::Obj(v)) = j else { return String::new() };
    v.iter()
        .map(|(k, x)| {
            let n = int(Some(x));
            if name_first {
                format!("{k} {n}")
            } else {
                format!("{n} {k}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Run `bc2tools spec <argv>` on the suite at `suite`.
#[must_use]
pub fn run(argv: &[String], suite: &Path) -> Outcome {
    let mut o = Outcome::default();
    let modes: Vec<&str> = argv
        .iter()
        .map(String::as_str)
        .filter(|a| matches!(*a, "--check" | "--lint" | "--emit" | "--coverage" | "--json"))
        .collect();
    let unknown = argv.iter().any(|a| a.starts_with('-') && !modes.contains(&a.as_str()));
    let files: Vec<&str> = argv
        .iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with('-'))
        .collect();
    if modes.len() != 1 || unknown {
        o.stderr = "usage: bc2tools spec (--check | --lint [FILE ...] | --emit | --coverage | --json)\n".to_owned();
        o.code = 2;
        return o;
    }
    let mode = modes.first().copied().unwrap_or("");
    let spec = Spec::new(suite);
    let mut problems: Vec<String> = Vec::new();
    let rules = if mode == "--lint" && !files.is_empty() {
        let lint: Vec<PathBuf> = files
            .iter()
            .map(|f| std::path::absolute(f).unwrap_or_else(|_| PathBuf::from(f)))
            .collect();
        spec.collect_files(&mut problems, &lint)
    } else {
        spec.collect_all(&mut problems)
    };
    let n_files = rules.iter().map(|r| r.file.as_str()).collect::<HashSet<_>>().len();
    if mode == "--emit" {
        if !problems.is_empty() {
            let _ = writeln!(o.stdout, "{}", problems.join("\n"));
            let _ = writeln!(o.stdout, "FAIL {} problem(s): spec/rules/ not written", problems.len());
            o.code = 1;
            return o;
        }
        if let Err(e) = spec.emit(&rules) {
            let _ = writeln!(o.stderr, "spec/rules/: {e}");
            o.code = 1;
            return o;
        }
        let _ = writeln!(o.stdout, "ok   spec/rules/: {} rules in {n_files} shards", rules.len());
        return o;
    }
    if mode == "--check" {
        spec.check_index(&rules, &mut problems);
        let _ = spec.coverage(&rules, Some(&mut problems));
    }
    if mode == "--lint" || mode == "--check" {
        if !problems.is_empty() {
            let _ = writeln!(o.stdout, "{}", problems.join("\n"));
            let _ = writeln!(o.stdout, "FAIL {} problem(s) in the specification", problems.len());
            o.code = 1;
            return o;
        }
        let skipped = spec.skipped_private.borrow().len();
        if skipped > 0 {
            let _ = writeln!(
                o.stdout,
                "note {skipped} private: citation(s) not checked: the private decompilation repository is not here \
                 ({}; BFBC2_DECOMP_DB)",
                spec.private.display()
            );
        }
        let ci = std::env::var_os("GITHUB_ACTIONS").is_some_and(|v| v == "true");
        spec.opfor_report(&mut o.stdout, ci);
        let counts: Vec<String> = STATUSES
            .iter()
            .map(|s| format!("{} {s}", rules.iter().filter(|r| r.status == *s).count()))
            .collect();
        let _ = writeln!(
            o.stdout,
            "ok   {} rules in {n_files} files: {}",
            rules.len(),
            counts.join(", ")
        );
        return o;
    }
    let cov = spec.coverage(&rules, None);
    if mode == "--json" {
        let _ = writeln!(o.stdout, "{}", dumps(&cov, 1, true, false));
        return o;
    }
    let _ = writeln!(
        o.stdout,
        "{} rules: {}",
        int(get(&cov, "rules")),
        pairs(get(&cov, "by_status"), false)
    );
    let _ = writeln!(o.stdout, "by area: {}", pairs(get(&cov, "by_area"), true));
    let nt = if let Some(Json::Arr(a)) = get(&cov, "rules_without_test") {
        a.len()
    } else {
        0
    };
    let _ = writeln!(o.stdout, "rules without a test: {nt}");
    let _ = writeln!(
        o.stdout,
        "tests: {}, citing a rule {}, citing none {}",
        int(get(&cov, "tests")),
        int(get(&cov, "tests_citing_a_rule")),
        int(get(&cov, "tests_citing_no_rule"))
    );
    if !problems.is_empty() {
        let _ = writeln!(o.stdout, "{}", problems.join("\n"));
    }
    o
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const MD: &str = "# A\n\nProse naming AA-BB-1.\n\n### AA-BB-1: first rule\n\nStatus: **verified** · Variants: PC\n\n\
                      [test: rust/x/src/lib.rs::checks_one] [code: rust/x/src/lib.rs:1-3]\n\n\
                      ### AA-BB-2: second rule\n\nStatus: **observed**\n\n```\n[data: 3 files, in a fence]\n```\n\n## Open questions\n";
    const RS: &str = "pub fn f() {}\n\n// spec: AA-BB-2\n#[test]\nfn checks_one() {}\n\n#[test]\nfn uncited() {}\n";

    fn suite(tag: &str) -> Tmp {
        let t = Tmp(std::env::temp_dir().join(format!("bc2-devtools-spec-{tag}-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&t.0);
        std::fs::create_dir_all(t.0.join("spec")).unwrap();
        std::fs::create_dir_all(t.0.join("rust").join("x").join("src")).unwrap();
        std::fs::write(t.0.join("spec").join("a.md"), MD).unwrap();
        std::fs::write(t.0.join("rust").join("x").join("src").join("lib.rs"), RS).unwrap();
        t
    }

    fn run_(root: &Path, a: &str) -> Outcome {
        run(&[a.to_owned()], root)
    }

    #[test]
    fn emit_then_check_and_coverage() {
        let t = suite("ok");
        let o = run_(&t.0, "--check");
        assert_eq!(o.code, 1);
        assert!(
            o.stdout.contains("AA-BB-1 is in spec/a.md but not in spec/rules/")
                || o.stdout.contains("spec/rules/ is missing")
        );
        let o = run_(&t.0, "--emit");
        assert_eq!(
            (o.code, o.stdout.as_str()),
            (0, "ok   spec/rules/: 2 rules in 1 shards\n")
        );
        let shard = std::fs::read_to_string(t.0.join("spec").join("rules").join("a.json")).unwrap();
        assert!(
            shard.starts_with("{\n \"about\": \"The rules of spec/a.md: one shard"),
            "{shard}"
        );
        assert!(shard.contains("\"evidence\": [\n    {\n     \"kind\": \"test\",\n     \"ref\": \"rust/x/src/lib.rs::checks_one\"\n    },"), "{shard}");
        assert!(shard.contains("\"variants\": \"PC\""));
        let o = run_(&t.0, "--check");
        assert_eq!(
            (o.code, o.stdout.as_str()),
            (
                0,
                "ok   2 rules in 1 files: 1 verified, 0 implemented, 1 observed, 0 inferred\n"
            )
        );
        let o = run_(&t.0, "--coverage");
        assert_eq!(
            o.stdout,
            "2 rules: 1 verified, 0 implemented, 1 observed, 0 inferred\nby area: AA 2\nrules without a test: 1\n\
             tests: 2, citing a rule 1, citing none 1\n"
        );
        let o = run_(&t.0, "--json");
        assert!(
            o.stdout
                .starts_with("{\n \"rules\": 2,\n \"by_status\": {\n  \"verified\": 1,"),
            "{}",
            o.stdout
        );
        // a hand-edited shard and a leftover one are stale; --emit puts them right
        std::fs::write(
            t.0.join("spec").join("rules").join("a.json"),
            shard.replace("first rule", "edited"),
        )
        .unwrap();
        std::fs::create_dir_all(t.0.join("spec").join("rules").join("old")).unwrap();
        std::fs::write(
            t.0.join("spec").join("rules").join("old").join("b.json"),
            "{\"rules\": []}",
        )
        .unwrap();
        let o = run_(&t.0, "--check");
        assert!(
            o.stdout
                .contains("AA-BB-1: spec/rules/ differs from the markdown in title (bc2tools spec --emit)"),
            "{}",
            o.stdout
        );
        assert!(
            o.stdout.contains("spec/rules/old/b.json is not a shard --emit writes"),
            "{}",
            o.stdout
        );
        assert_eq!(run_(&t.0, "--emit").code, 0);
        assert!(!t.0.join("spec").join("rules").join("old").exists());
        assert_eq!(run_(&t.0, "--check").code, 0);
    }

    #[test]
    fn retired_citations_are_records_not_proof() {
        let t = suite("retired");
        let md = "# A

### AA-BB-1: first rule

Status: **verified**

[test: retired: tests/test_gone.py::test_it] [code: retired: gone.py:1-9] [doc: retired: GONE.md:3]

### AA-BB-2: second rule

Status: **verified**

[test: retired: tests/test_gone.py::test_it] [test: rust/x/src/lib.rs::checks_one]

### AA-BB-3: third rule

Status: **inferred**

[inferred: reasoning] [test: retired: a.py::b]
";
        std::fs::write(t.0.join("spec").join("a.md"), md).unwrap();
        let o = run_(&t.0, "--lint");
        assert_eq!(o.code, 1, "{}", o.stdout);
        // only the rule whose sole test is retired fails; nothing says a retired path does not exist
        assert!(
            o.stdout
                .contains("spec/a.md:3: AA-BB-1 is verified but cites no test evidence"),
            "{}",
            o.stdout
        );
        assert!(!o.stdout.contains("AA-BB-2"), "{}", o.stdout);
        assert!(!o.stdout.contains("AA-BB-3"), "{}", o.stdout);
        assert!(!o.stdout.contains("does not exist"), "{}", o.stdout);
        // lowered to inferred (as a round does), the rule passes; the index keeps the records as retired-<kind>
        let fixed = md.replacen(
            "Status: **verified**",
            "Status: **inferred**

[inferred: why]",
            1,
        );
        std::fs::write(t.0.join("spec").join("a.md"), fixed).unwrap();
        assert_eq!(run_(&t.0, "--emit").code, 0);
        let shard = std::fs::read_to_string(t.0.join("spec").join("rules").join("a.json")).unwrap();
        assert!(shard.contains("\"kind\": \"retired-test\""), "{shard}");
        assert!(shard.contains("\"ref\": \"tests/test_gone.py::test_it\""), "{shard}");
    }

    #[test]
    fn xenolith_citations_are_checked_when_the_checkout_is_there() {
        let t = suite("xen");
        let md = "# A

### AA-BB-1: first rule

Status: **verified**

[test: xenolith:crates/y/src/lib.rs::real_one]
";
        std::fs::write(t.0.join("spec").join("a.md"), md).unwrap();
        // no checkout beside the suite: skipped
        assert_eq!(run_(&t.0, "--lint").code, 0);
        let x = t.0.parent().unwrap().join(format!("xenolith-{}", std::process::id()));
        std::fs::create_dir_all(x.join("crates").join("y").join("src")).unwrap();
        std::fs::write(
            x.join("crates").join("y").join("src").join("lib.rs"),
            "fn other() {}
",
        )
        .unwrap();
        let spec = Spec {
            xenolith: x.clone(),
            ..Spec::new(&t.0)
        };
        let mut problems = Vec::new();
        let rules = spec.collect_files(&mut problems, &[t.0.join("spec").join("a.md")]);
        let _ = std::fs::remove_dir_all(&x);
        assert_eq!(rules.len(), 1);
        assert!(
            problems.iter().any(|p| p.contains("defines no real_one")),
            "{problems:?}"
        );
    }

    fn git(dir: &Path, args: &[&str], input: Option<&str>) -> String {
        use std::io::Write as _;
        let mut c = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin
            .take()
            .unwrap()
            .write_all(input.unwrap_or("").as_bytes())
            .unwrap();
        let out = c.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn opfor_citations_are_pinned_and_read_from_its_history() {
        let t = suite("pin");
        // a stand-in for Project OPFOR BFBC2's repository: one tree (no commit needed: any tree-ish pins)
        let o = t.0.parent().unwrap().join(format!("opfor-pin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        git(&o, &["init", "-q"], None);
        let rs = git(
            &o,
            &["hash-object", "-w", "--stdin"],
            Some("fn one() {}\nfn two() {}\n"),
        );
        let py = git(
            &o,
            &["hash-object", "-w", "--stdin"],
            Some("def test_it():\n    pass\n"),
        );
        let tree = git(
            &o,
            &["mktree"],
            Some(&format!("100644 blob {rs}\tlib.rs\n100644 blob {py}\ttest_a.py\n")),
        );
        let pin = &tree[..12];
        let md = format!(
            "# A\n\n### AA-BB-1: pinned\n\nStatus: **verified**\n\n[test: opfor@{pin}:test_a.py::test_it] \
             [code: opfor@{pin}:lib.rs:1-2] [doc: opfor@{pin}:lib.rs:2]\n\n\
             ### AA-BB-2: pinned, wrong\n\nStatus: **verified**\n\n[test: opfor@{pin}:lib.rs::three] \
             [code: opfor@{pin}:lib.rs:3] [code: opfor@{pin}:gone.rs:1] [code: opfor:lib.rs:1] \
             [code: opfor@XYZ:lib.rs:1]\n"
        );
        std::fs::write(t.0.join("spec").join("a.md"), md).unwrap();
        let files = [t.0.join("spec").join("a.md")];
        let spec = Spec {
            opfor: o.clone(),
            ..Spec::new(&t.0)
        };
        let mut problems = Vec::new();
        let _ = spec.collect_files(&mut problems, &files);
        // no repository: the pinned citations are counted and skipped; the unpinned and malformed still fail
        let away = Spec {
            opfor: t.0.join("no-opfor-here"),
            ..Spec::new(&t.0)
        };
        let mut away_problems = Vec::new();
        let _ = away.collect_files(&mut away_problems, &files);
        let _ = std::fs::remove_dir_all(&o);
        let has = |ps: &[String], s: &str| ps.iter().any(|p| p.contains(s));
        assert!(!problems.iter().any(|p| p.contains("AA-BB-1")), "{problems:?}");
        for w in [
            &format!("opfor@{pin}:lib.rs defines no three"),
            &format!("opfor@{pin}:lib.rs has no line 3"),
            &format!("code file opfor@{pin}:gone.rs does not exist"),
            "opfor:lib.rs names Project OPFOR BFBC2's working tree",
            "opfor@XYZ:lib.rs: a pinned citation reads",
        ] {
            assert!(has(&problems, w), "missing {w:?} in {problems:?}");
        }
        assert_eq!(problems.len(), 5, "{problems:?}");
        assert_eq!(away_problems.len(), 2, "{away_problems:?}");
        assert!(has(&away_problems, "names Project OPFOR BFBC2's working tree"));
        assert_eq!(away.skipped_opfor.borrow().len(), 6);
        assert_eq!(spec.skipped_opfor.borrow().len(), 0);
        assert_eq!(*spec.checked_opfor.borrow(), 6);
    }

    /// Round REPO-05: the archived repository is a bare mirror in the data root
    /// (`<data>\archive\projects\opfor-legacy\mirror.git`), found from a round's worktree too, and read as the
    /// checkout was: every pinned citation checked, none skipped.
    #[test]
    fn opfor_citations_are_read_from_the_bare_mirror_in_the_data_root() {
        let t = suite("mirror");
        let top =
            t.0.parent()
                .unwrap()
                .join(format!("bc2-devtools-projects-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let data = top.join("_data");
        let mirror = OPFOR_MIRROR.iter().fold(data.clone(), |p, s| p.join(s));
        std::fs::create_dir_all(&mirror).unwrap();
        git(&mirror, &["init", "-q", "--bare"], None);
        let rs = git(&mirror, &["hash-object", "-w", "--stdin"], Some("fn one() {}\n"));
        let tree = git(&mirror, &["mktree"], Some(&format!("100644 blob {rs}\tlib.rs\n")));
        let pin = &tree[..12];
        // the main checkout and a round's worktree (`_rounds\<round>\bfbc2-tool-suite`) find the same mirror
        let main = top.join("bfbc2-tool-suite");
        let round = top.join("_rounds").join("r").join("bfbc2-tool-suite");
        for s in [&main, &round] {
            std::fs::create_dir_all(s).unwrap();
            assert_eq!(opfor_mirror(s, None, None, None), mirror, "{}", s.display());
        }
        assert!(is_git_repo(&mirror));
        assert!(!is_git_repo(&top));
        // the variables win: the mirror's, then the data root's, then the settings file's data_root
        let other = top.join("other");
        assert_eq!(opfor_mirror(&main, Some(&other), Some(&data), None), other);
        let env_data = top.join("elsewhere");
        assert_eq!(
            opfor_mirror(&main, None, Some(&env_data), None),
            OPFOR_MIRROR.iter().fold(env_data, |p, s| p.join(s))
        );
        let settings = top.join("settings.json");
        std::fs::write(&settings, r#"{"format": "bfbc2-settings/1", "data_root": "X:\\d"}"#).unwrap();
        assert_eq!(
            opfor_mirror(&main, None, None, Some(&settings)),
            OPFOR_MIRROR.iter().fold(PathBuf::from("X:\\d"), |p, s| p.join(s))
        );
        let md = format!("# A\n\n### AA-BB-1: pinned\n\nStatus: **implemented**\n\n[code: opfor@{pin}:lib.rs:1]\n");
        std::fs::write(t.0.join("spec").join("a.md"), md).unwrap();
        let files = [t.0.join("spec").join("a.md")];
        let spec = Spec {
            opfor: opfor_mirror(&round, None, None, None),
            ..Spec::new(&t.0)
        };
        let mut problems = Vec::new();
        let _ = spec.collect_files(&mut problems, &files);
        let _ = std::fs::remove_dir_all(&top);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(*spec.checked_opfor.borrow(), 1);
        assert_eq!(spec.skipped_opfor.borrow().len(), 0);
    }

    /// Round REPO-05: without the archived repository `--check` passes but says, in a `warn` line, how many pinned
    /// citations it did not check and where it looked.
    #[test]
    fn a_missing_mirror_is_a_plain_warning() {
        let t = suite("nomirror");
        let md = MD.replace(
            "[code: rust/x/src/lib.rs:1-3]",
            "[code: rust/x/src/lib.rs:1-3] [doc: opfor@abcdef1:a.py:1]",
        );
        std::fs::write(t.0.join("spec").join("a.md"), md).unwrap();
        let spec = Spec {
            opfor: t.0.join("no-mirror-here"),
            ..Spec::new(&t.0)
        };
        let mut problems = Vec::new();
        let _ = spec.collect_all(&mut problems);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(spec.skipped_opfor.borrow().len(), 1);
        assert_eq!(*spec.checked_opfor.borrow(), 0);
        let mut out = String::new();
        spec.opfor_report(&mut out, false);
        assert!(
            out.starts_with("warn 1 opfor@<commit>: citation(s) NOT CHECKED"),
            "{out}"
        );
        assert!(
            out.contains("no-mirror-here") && out.contains(OPFOR_MIRROR_ENV),
            "{out}"
        );
        let mut ci = String::new();
        spec.opfor_report(&mut ci, true);
        assert!(ci.lines().nth(1).is_some_and(|l| l.starts_with("::warning ")), "{ci}");
    }

    #[test]
    fn lint_problems() {
        let t = suite("bad");
        let md = MD
            .replace("rust/x/src/lib.rs:1-3", "rust/x/src/lib.rs:7-30")
            .replace("checks_one]", "nothing_here]")
            .replace(
                "Prose naming AA-BB-1.",
                "Prose naming AA-BB-9 and L1-CQ-001w.\n\n## CSUM-1: loose",
            )
            + "\n### AA-BB-1: twice\n\nStatus: **guessed**\n\n[code: private:x.md:1] [doc: opfor:y.md]\n";
        std::fs::write(t.0.join("spec").join("a.md"), md).unwrap();
        std::fs::write(
            t.0.join("rust").join("x").join("src").join("lib.rs"),
            RS.replace("AA-BB-2", "ZZ-QQ-1"),
        )
        .unwrap();
        let o = run_(&t.0, "--lint");
        let want = [
            "spec/a.md:5: a rule heading must be level 3 or 4 and read \"<ID>: <title>\"",
            "spec/a.md:23: AA-BB-1: status \"guessed\" is not one of verified, implemented, observed, inferred",
            "spec/a.md:23: AA-BB-1 is already defined at spec/a.md:7",
            "spec/a.md:7: AA-BB-1: rust/x/src/lib.rs defines no nothing_here",
            "spec/a.md:7: AA-BB-1: rust/x/src/lib.rs has no line 30",
            "spec/a.md:3: AA-BB-9 is named but defined nowhere",
            "spec/a.md:3: L1-CQ-001w: its index rust/bc2-levelwrite/data/l1_rules.json is missing or no list",
            "spec/a.md:23: AA-BB-1: opfor:y.md names Project OPFOR BFBC2's working tree, which is retiring: pin it to \
             a commit (opfor@<commit>:path) or cite where the content lives now",
        ];
        for w in want {
            assert!(o.stdout.lines().any(|l| l == w), "missing {w:?} in\n{}", o.stdout);
        }
        assert_eq!(o.code, 1);
        // a test's spec comment naming no rule fails --check
        let o = run_(&t.0, "--check");
        assert!(
            o.stdout
                .contains("rust/x/src/lib.rs:5: checks_one: \"spec: ZZ-QQ-1\" names no rule"),
            "{}",
            o.stdout
        );
        // --lint FILE: no mention check
        let o = run(
            &[
                "--lint".to_owned(),
                t.0.join("spec").join("a.md").to_string_lossy().into_owned(),
            ],
            &t.0,
        );
        assert!(!o.stdout.contains("named but defined nowhere"), "{}", o.stdout);
        assert_eq!(run(&[], &t.0).code, 2);
    }
}
