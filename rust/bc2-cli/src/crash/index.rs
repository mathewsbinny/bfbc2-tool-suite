//! `bc2tools crashes`: the crash index (round CRASH-GROUP-1). It scans the live runs' evidence under the rounds
//! folder (`_rounds`), groups the crashes by (module, faulting address, exception code) and writes
//! `<rounds>\crashes\index.json` and `index.md`. Rounds read it before diagnosing a crash: a known group gets its new
//! occurrence, not a new investigation (`_rounds\agent_rules.md`, "Crash grouping").
//!
//! ```text
//! bc2tools crashes scan [--rounds <dir>] [--out <dir>] [--suite <dir>] [--include-locked]
//! bc2tools crashes list [--rounds <dir>] [--all] [--json]
//! bc2tools crashes show <group id | address> [--rounds <dir>] [--json]
//! ```
//!
//! Evidence read (never written, moved or deleted):
//! - the host's crash lines (`[OPFOR-HOST] [date time] CRASH code=0x.. eip=0x.. (module+0x..) ... ret=[..]` and the
//!   top-level filter's `... fb_ret=[+i=0x..]`) in `*.log` files, `session.json`'s `crash_lines` and any JSON string;
//! - minidumps (`*.dmp`): the exception stream, the module list and the words at the stack pointer. `fc*.dmp` are
//!   procdump's first-chance dumps (the fault may have been handled); the others count as crash dumps. Dumps are
//!   pointed at by path, size and SHA-1, never copied;
//! - results files' crash records (`crash_eip`, `crash: {code, eip}`), counted only where no log or dump of the same
//!   round shows that address.
//!
//! One crash seen in several copies (a host log and its slice, a session's `crash_lines`) is one event: a host line
//! is identified by its text from `CRASH` on (the registers make it unique), a dump by its hash. An occurrence is one
//! session's events of one group; a later crash line in the same log is marked `follow_on` (the engine's re-raise
//! after the first fault). Known fixes and statuses come from `<out>\known.json` (hand-kept, read only here); a
//! group marked fixed that is seen after its `fixed_on` date reads `regressed`. Without an entry the status comes
//! from the suite's task registry (`--suite`, else `BFBC2_SUITE`, else `bfbc2-tool-suite` beside the rounds folder):
//! `tracked` when an open task names the address, `done-task` when only finished ones do (and
//! `recurred-after-done` when it was seen after the latest one's `done` date), else `open`.
//!
//! The scan skips `live-warm`, `crashes`, every folder with a `.git` entry (worktrees and repositories), every
//! junction or link, and the round named in `LIVE.lock` (a live run in progress) unless `--include-locked`.

// serde_json::Value's `[]` never panics on a read (a missing key is Null); the writes are on objects built here by
// `json!`, which are objects.
#![allow(
    clippy::indexing_slicing,
    reason = "Value indexing: reads give Null, writes only on json! objects"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Map, Value, json};

use super::common::localtime;
use super::minidump;

const USAGE: &str = "usage: bc2tools crashes scan [--rounds <dir>] [--out <dir>] [--suite <dir>] [--include-locked]\n       \
                     bc2tools crashes list [--rounds <dir>] [--all] [--json]\n       \
                     bc2tools crashes show <group id | address> [--rounds <dir>] [--json]\n\
                     The crash index: live-run crashes grouped by module, address and exception code.\n";

/// The game image's range (`frostbite.bin`, mapped at the exe's base; the host's own stack filter uses it).
const EXE_LO: u64 = 0x0040_0000;
const EXE_HI: u64 = 0x01D2_0000;
const EXE_MODULE: &str = "frostbite.bin";
/// The index file's format.
const FORMAT: u32 = 1;
/// Logs larger than this are not read (none of the live runs' logs comes near it).
const MAX_LOG: u64 = 256 << 20;
const MAX_JSON: u64 = 64 << 20;
/// Lines kept before a crash line.
const CONTEXT_LINES: usize = 3;
/// A crash line within this many lines after another one in the same log is a follow-on.
const FOLLOW_ON_WINDOW: usize = 200;

fn out(line: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{line}");
}

fn usage(why: &str) -> ExitCode {
    if !why.is_empty() {
        eprintln!("bc2tools crashes: {why}");
    }
    eprint!("{USAGE}");
    ExitCode::from(2)
}

fn failed(why: &str) -> ExitCode {
    eprintln!("bc2tools crashes: {why}");
    ExitCode::from(1)
}

/// The command line.
pub fn main(args: &[String]) -> ExitCode {
    let Some((cmd, rest)) = args.split_first() else {
        return usage("");
    };
    let opts = match Opts::parse(rest) {
        Ok(o) => o,
        Err(why) => return usage(&why),
    };
    let Some(rounds) = opts.rounds.clone().or_else(find_rounds) else {
        return usage("no rounds folder: pass --rounds <dir> or set BFBC2_ROUNDS");
    };
    let out_dir = opts.out.clone().unwrap_or_else(|| rounds.join("crashes"));
    let r = match cmd.as_str() {
        "scan" => scan_main(&rounds, &out_dir, &opts),
        "list" => list_main(&out_dir, &opts),
        "show" => show_main(&out_dir, &opts),
        other => return usage(&format!("unknown command {other:?}")),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => failed(&why),
    }
}

#[derive(Default)]
struct Opts {
    rounds: Option<PathBuf>,
    out: Option<PathBuf>,
    suite: Option<PathBuf>,
    include_locked: bool,
    all: bool,
    json: bool,
    target: Option<String>,
}

impl Opts {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--rounds" => o.rounds = Some(PathBuf::from(it.next().ok_or("--rounds needs a folder")?)),
                "--out" => o.out = Some(PathBuf::from(it.next().ok_or("--out needs a folder")?)),
                "--suite" => o.suite = Some(PathBuf::from(it.next().ok_or("--suite needs a folder")?)),
                "--include-locked" => o.include_locked = true,
                "--all" => o.all = true,
                "--json" => o.json = true,
                s if s.starts_with("--") => return Err(format!("unknown option {s}")),
                s if o.target.is_none() => o.target = Some(s.to_owned()),
                s => return Err(format!("unexpected argument {s:?}")),
            }
        }
        Ok(o)
    }
}

/// `BFBC2_ROUNDS`, else the nearest `_rounds` folder at or above the working folder, or beside one of its parents.
fn find_rounds() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os("BFBC2_ROUNDS") {
        return Some(PathBuf::from(v));
    }
    let cwd = std::env::current_dir().ok()?;
    for d in cwd.ancestors() {
        if d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("_rounds")) {
            return Some(d.to_path_buf());
        }
        let r = d.join("_rounds");
        if r.join("agent_rules.md").is_file() {
            return Some(r);
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------------------------
// Sightings: one piece of evidence of one crash event.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    /// A host crash line (the process's unhandled exception).
    HostLine,
    /// A dump taken at or after the crash.
    CrashDump,
    /// procdump's first-chance dump: the fault may have been handled.
    FirstChance,
    /// A results file's crash record.
    Results,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::HostLine => "host_line",
            Kind::CrashDump => "crash_dump",
            Kind::FirstChance => "first_chance_dump",
            Kind::Results => "results",
        }
    }
}

#[derive(Debug, Clone)]
struct Sighting {
    kind: Kind,
    code: Option<u32>,
    addr: u64,
    /// The module and offset the evidence names (a host line's `(module+0x..)`, a dump's module list).
    module: Option<(String, u64)>,
    stack: Vec<u64>,
    hook: Option<String>,
    /// The event's identity: copies of one event share it.
    identity: String,
    /// The evidence's path, relative to the rounds folder, with `/`.
    path: String,
    when: Option<String>,
    session: String,
    round: String,
    /// How specific the session is (3: `sessions/<name>`, 2: a folder with session.json, 1: the file).
    rank: u8,
    follow_on: bool,
    context: Vec<String>,
    sha1: Option<String>,
    size: Option<u64>,
}

/// A host crash line's fields.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HostCrash {
    code: u32,
    eip: u64,
    module: Option<(String, u64)>,
    stack: Vec<u64>,
    hook: Option<String>,
    when: Option<String>,
    identity: String,
}

fn hex_prefix(s: &str) -> Option<u64> {
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
    let end = s.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(s.len());
    u64::from_str_radix(s.get(..end)?, 16).ok()
}

fn after<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    s.find(key).and_then(|i| s.get(i + key.len()..))
}

fn bracket<'a>(s: &'a str, key: &str) -> Option<&'a str> {
    let rest = after(s, key)?;
    rest.get(..rest.find(']')?)
}

/// `YYYY-MM-DD HH:MM:SS` at the end of `s` (the host line's time, before `CRASH`).
fn trailing_time(s: &str) -> Option<String> {
    let t = s.trim_end();
    let cand = t.get(t.len().checked_sub(19)?..)?;
    let ok = cand.char_indices().all(|(i, c)| match i {
        4 | 7 => c == '-',
        10 => c == ' ',
        13 | 16 => c == ':',
        _ => c.is_ascii_digit(),
    });
    ok.then(|| cand.to_owned())
}

/// Parses a host crash line (`... CRASH code=0x.. eip=0x.. ...`).
fn parse_host_line(line: &str) -> Option<HostCrash> {
    let at = line.find("CRASH code=")?;
    let body = line.get(at..)?.trim_end();
    let code = u32::try_from(hex_prefix(after(body, "code=")?)?).ok()?;
    let eip_text = after(body, " eip=")?;
    let eip = hex_prefix(eip_text)?;
    let mut module = None;
    if let Some(p) = eip_text.find(' ').and_then(|i| eip_text.get(i..))
        && let Some(inner) = p.strip_prefix(" (")
        && let Some(close) = inner.find(')')
        && let Some((name, off)) = inner.get(..close).and_then(|m| m.split_once("+0x"))
        && let Ok(off) = u64::from_str_radix(off, 16)
    {
        module = Some((name.to_owned(), off));
    }
    let mut stack: Vec<u64> = Vec::new();
    if let Some(r) = bracket(body, " ret=[") {
        stack = r.split_whitespace().filter_map(hex_prefix).collect();
    } else if let Some(r) = bracket(body, "fb_ret=[") {
        stack = r
            .split_whitespace()
            .filter_map(|t| t.split_once('=').and_then(|(_, v)| hex_prefix(v)))
            .collect();
    }
    Some(HostCrash {
        code,
        eip,
        module,
        stack,
        hook: bracket(body, " hook=[").map(str::to_owned),
        when: trailing_time(line.get(..at)?),
        identity: format!("line:{body}"),
    })
}

/// Seconds of a `YYYY-MM-DD HH:MM:SS` time, counted from its own month (enough to compare two near times).
fn month_seconds(t: &str) -> Option<i64> {
    let num = |a: usize, b: usize| t.get(a..b).and_then(|x| x.parse::<i64>().ok());
    Some(((num(8, 10)? * 24 + num(11, 13)?) * 60 + num(14, 16)?) * 60 + num(17, 19)?)
}

/// Whether a crash line at `now` belongs to the run of the crash line before it at `prev` (in a crash-only log
/// that collects many runs, an earlier run's line comes before). An untimed line (the top-level filter's re-raise)
/// follows; two timed lines must be at most 60 s apart.
fn same_run(prev: Option<&str>, now: Option<&str>) -> bool {
    match (prev, now) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(p), Some(c)) => {
            p.get(..7) == c.get(..7)
                && month_seconds(p)
                    .zip(month_seconds(c))
                    .is_some_and(|(a, b)| (0..=60).contains(&(b - a)))
        }
    }
}

fn local_time(t: i64) -> Option<String> {
    let tm = localtime(t)?;
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        tm.year, tm.mon, tm.day, tm.hour, tm.min, tm.sec
    ))
}

fn mtime(meta: &std::fs::Metadata) -> Option<i64> {
    let d = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(d.as_secs()).ok()
}

// ---------------------------------------------------------------------------------------------------------------
// The walk.

/// A file found by the walk: its path, its path relative to the rounds folder (`/`), size and modified time.
struct Found {
    path: PathBuf,
    rel: String,
    size: u64,
    mtime: Option<i64>,
}

/// Whether `rel` ends in `.<ext>` (any case).
fn has_ext(rel: &str, ext: &str) -> bool {
    Path::new(rel).extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn is_link(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        // FILE_ATTRIBUTE_REPARSE_POINT: junctions and links
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

/// The folders under the rounds folder the scan never enters.
fn skipped_top(locked: &BTreeSet<String>, name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "live-warm" || lower == "crashes" || lower == "rust-targets" || locked.contains(&lower)
}

/// The round named in `LIVE.lock` (its first word; `task-` / `probe-` prefixes also name the bare round).
fn locked_rounds(rounds: &Path) -> BTreeSet<String> {
    let mut s = BTreeSet::new();
    if let Ok(t) = std::fs::read_to_string(rounds.join("LIVE.lock"))
        && let Some(w) = t.split_whitespace().next()
    {
        let w = w.to_ascii_lowercase();
        for p in ["task-", "probe-"] {
            if let Some(r) = w.strip_prefix(p) {
                s.insert(r.to_owned());
            }
        }
        s.insert(w);
    }
    s
}

fn walk(rounds: &Path, locked: &BTreeSet<String>, files: &mut Vec<Found>, skipped: &mut Vec<String>) {
    let mut stack = vec![(rounds.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        if !rel.is_empty() && entries.iter().any(|e| e.file_name() == ".git") {
            continue; // a worktree or a repository: sources, not evidence
        }
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else {
                continue;
            };
            if is_link(&meta) {
                continue;
            }
            let child_rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if meta.is_dir() {
                if rel.is_empty() && skipped_top(locked, &name) {
                    if locked.contains(&name.to_ascii_lowercase()) {
                        skipped.push(name);
                    }
                    continue;
                }
                stack.push((e.path(), child_rel));
            } else if meta.is_file() && !rel.is_empty() {
                files.push(Found {
                    path: e.path(),
                    rel: child_rel,
                    size: meta.len(),
                    mtime: mtime(&meta),
                });
            }
        }
    }
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
}

/// The round and session a file belongs to, and how specific that session is.
fn session_of(rel: &str, session_dirs: &BTreeSet<String>) -> (String, String, u8) {
    let parts: Vec<&str> = rel.split('/').collect();
    let base = usize::from(parts.first() == Some(&"_archive"));
    let round = parts.get(base).copied().unwrap_or_default().to_owned();
    let dir_parts = parts.len().saturating_sub(1);
    let sessions_at = parts.iter().take(dir_parts).position(|p| *p == "sessions");
    // the deepest folder holding a session.json (sessions may be grouped: sessions/<group>/<session>/)
    for n in (1..=dir_parts).rev() {
        let dir = parts.get(..n).unwrap_or_default().join("/");
        if session_dirs.contains(&dir) {
            let rank = if sessions_at.is_some_and(|i| i < n) { 3 } else { 2 };
            return (round, dir, rank);
        }
    }
    if let Some(i) = sessions_at
        && i + 1 < dir_parts
    {
        return (round, parts.get(..=i + 1).unwrap_or_default().join("/"), 3);
    }
    let stem = rel.rsplit_once('.').map_or(rel, |(s, _)| s);
    (round, stem.to_owned(), 1)
}

// ---------------------------------------------------------------------------------------------------------------
// Readers.

fn host_sighting(h: HostCrash, f: &Found, session: &(String, String, u8)) -> Sighting {
    Sighting {
        kind: Kind::HostLine,
        code: Some(h.code),
        addr: h.eip,
        module: h.module,
        stack: h.stack,
        hook: h.hook,
        identity: h.identity,
        path: f.rel.clone(),
        when: h.when.or_else(|| f.mtime.and_then(local_time)),
        round: session.0.clone(),
        session: session.1.clone(),
        rank: session.2,
        follow_on: false,
        context: Vec::new(),
        sha1: None,
        size: None,
    }
}

fn read_log(f: &Found, session: &(String, String, u8), into: &mut Vec<Sighting>) {
    if f.size > MAX_LOG {
        return;
    }
    let Ok(file) = std::fs::File::open(&f.path) else {
        return;
    };
    let mut recent: Vec<String> = Vec::new();
    let mut last_crash: Option<(usize, Option<String>)> = None;
    let mut buf = Vec::new();
    let mut r = BufReader::new(file);
    let mut n = 0usize;
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        n += 1;
        let line = String::from_utf8_lossy(&buf);
        let line = line.trim_end();
        if let Some(h) = parse_host_line(line) {
            let own = h.when.clone();
            let mut s = host_sighting(h, f, session);
            s.follow_on = last_crash
                .as_ref()
                .is_some_and(|(l, prev)| n - l <= FOLLOW_ON_WINDOW && same_run(prev.as_deref(), own.as_deref()));
            s.context.clone_from(&recent);
            last_crash = Some((n, own));
            into.push(s);
        } else if !line.is_empty() {
            if recent.len() == CONTEXT_LINES {
                recent.remove(0);
            }
            recent.push(line.chars().take(240).collect());
        }
    }
}

fn hash_file(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = sha1_smol::Sha1::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(buf.get(..n)?);
    }
    Some(h.digest().to_string())
}

/// The previous index's dump hashes, by path, size and modified time (so an unchanged dump is not hashed again).
type HashCache = BTreeMap<String, (u64, i64, String)>;

fn read_dump(f: &Found, session: &(String, String, u8), cache: &HashCache, into: &mut Vec<Sighting>) -> bool {
    let Some(d) = minidump::read(&f.path) else {
        return false;
    };
    let sha1 = match (cache.get(&f.rel), f.mtime) {
        (Some((size, mt, h)), Some(m)) if *size == f.size && *mt == m => Some(h.clone()),
        _ => hash_file(&f.path),
    };
    let Some((code, addr)) = d.exception else {
        return false;
    };
    if code == 0x406D_1388 {
        return false; // SetThreadName's notification, not a fault
    }
    let file_name = f.rel.rsplit('/').next().unwrap_or_default().to_ascii_lowercase();
    let kind = if file_name.starts_with("fc") {
        Kind::FirstChance
    } else {
        Kind::CrashDump
    };
    let module = d.module_of(addr).map(|m| (m.name.clone(), addr - m.base));
    let stack = d
        .stack_words
        .iter()
        .map(|w| u64::from(*w))
        .filter(|w| (EXE_LO..EXE_HI).contains(w))
        .take(16)
        .collect();
    into.push(Sighting {
        kind,
        code: Some(code),
        addr,
        module,
        stack,
        hook: None,
        identity: format!("dump:{}", sha1.clone().unwrap_or_else(|| f.rel.clone())),
        path: f.rel.clone(),
        when: local_time(i64::from(d.time)).or_else(|| f.mtime.and_then(local_time)),
        round: session.0.clone(),
        session: session.1.clone(),
        rank: session.2,
        follow_on: false,
        context: Vec::new(),
        sha1,
        size: Some(f.size),
    });
    true
}

/// A JSON file: every string holding a host crash line, and results records (`crash_eip`, `crash: {code, eip}`).
fn read_json(f: &Found, session: &(String, String, u8), into: &mut Vec<Sighting>) {
    if f.size > MAX_JSON {
        return;
    }
    let Ok(text) = std::fs::read_to_string(&f.path) else {
        return;
    };
    if !text.contains("CRASH code=") && !text.contains("crash") {
        return;
    }
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    let mut ctx = JsonCtx {
        f,
        session,
        into,
        label: String::new(),
    };
    ctx.visit(&v, "");
}

struct JsonCtx<'a> {
    f: &'a Found,
    session: &'a (String, String, u8),
    into: &'a mut Vec<Sighting>,
    label: String,
}

impl JsonCtx<'_> {
    fn visit(&mut self, v: &Value, pointer: &str) {
        match v {
            Value::String(s) => {
                if let Some(h) = parse_host_line(s) {
                    let mut sg = host_sighting(h, self.f, self.session);
                    sg.when = sg.when.or_else(|| self.f.mtime.and_then(local_time));
                    self.into.push(sg);
                }
            }
            Value::Array(a) => {
                // a later crash line in one list (session.json's crash_lines) follows the first one
                let mut crashed = false;
                for (i, x) in a.iter().enumerate() {
                    let before = self.into.len();
                    self.visit(x, &format!("{pointer}/{i}"));
                    if x.is_string() && self.into.len() > before {
                        if let Some(last) = self.into.last_mut() {
                            last.follow_on = crashed;
                        }
                        crashed = true;
                    }
                }
            }
            Value::Object(o) => {
                let saved = self.label.clone();
                if let Some(n) = ["name", "session", "level"]
                    .iter()
                    .find_map(|k| o.get(*k).and_then(Value::as_str))
                {
                    n.clone_into(&mut self.label);
                }
                self.record(o, pointer);
                for (k, x) in o {
                    self.visit(x, &format!("{pointer}/{k}"));
                }
                self.label = saved;
            }
            _ => {}
        }
    }

    fn record(&mut self, o: &Map<String, Value>, pointer: &str) {
        let (eip, code, module) = if let Some(e) = o.get("crash_eip").and_then(Value::as_str) {
            (
                hex_prefix(e),
                o.get("crash_code").and_then(Value::as_str).and_then(hex_prefix),
                None,
            )
        } else if let Some(c) = o.get("crash").and_then(Value::as_object) {
            let m = c.get("module").and_then(Value::as_str).and_then(|m| {
                let (n, off) = m.split_once("+0x")?;
                Some((n.to_owned(), u64::from_str_radix(off, 16).ok()?))
            });
            (
                c.get("eip").and_then(Value::as_str).and_then(hex_prefix),
                c.get("code").and_then(Value::as_str).and_then(hex_prefix),
                m,
            )
        } else {
            return;
        };
        let Some(eip) = eip else {
            return;
        };
        let session = if self.label.is_empty() {
            format!("{}#{pointer}", self.f.rel)
        } else {
            format!("{}#{}", self.f.rel, self.label)
        };
        self.into.push(Sighting {
            kind: Kind::Results,
            code: code.and_then(|c| u32::try_from(c).ok()),
            addr: eip,
            module,
            stack: Vec::new(),
            hook: None,
            identity: format!("results:{}#{pointer}", self.f.rel),
            path: format!("{}#{pointer}", self.f.rel),
            when: self.f.mtime.and_then(local_time),
            round: self.session.0.clone(),
            session,
            rank: 0,
            follow_on: false,
            context: Vec::new(),
            sha1: None,
            size: None,
        });
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Modules and groups.

/// What the evidence taught about the modules: names by lower case, and DLL bases seen.
#[derive(Default)]
struct Modules {
    names: BTreeMap<String, String>,
    bases: BTreeMap<String, BTreeSet<u64>>,
}

impl Modules {
    fn canonical(&mut self, name: &str) -> String {
        let key = name.to_ascii_lowercase();
        self.names.entry(key).or_insert_with(|| name.to_owned()).clone()
    }

    fn learn(&mut self, s: &Sighting) {
        if let Some((m, off)) = &s.module
            && !is_exe(s.addr)
            && let Some(base) = s.addr.checked_sub(*off)
        {
            let m = self.canonical(m);
            self.bases.entry(m).or_default().insert(base);
        }
    }

    /// The module and offset of an address the evidence did not name (a DLL base seen elsewhere, within 2 MB).
    fn guess(&self, addr: u64) -> Option<(String, u64)> {
        self.bases
            .iter()
            .flat_map(|(m, bs)| bs.iter().map(move |b| (m, *b)))
            .filter(|(_, b)| addr >= *b && addr - b < 0x0020_0000)
            .min_by_key(|(_, b)| addr - b)
            .map(|(m, b)| (m.clone(), addr - b))
    }
}

fn is_exe(addr: u64) -> bool {
    (EXE_LO..EXE_HI).contains(&addr)
}

/// A group's key: the module, the address (absolute in the game image, an offset in a DLL) and the code.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    module: String,
    /// The absolute address in the game image or an unknown module; the offset in a named DLL.
    at: u64,
    relative: bool,
    code: Option<u32>,
}

impl Key {
    fn of(s: &Sighting, mods: &mut Modules) -> Self {
        if is_exe(s.addr) {
            return Self {
                module: EXE_MODULE.to_owned(),
                at: s.addr,
                relative: false,
                code: s.code,
            };
        }
        let named = s.module.clone().filter(|(m, _)| !m.eq_ignore_ascii_case(EXE_MODULE));
        match named.or_else(|| mods.guess(s.addr)) {
            Some((m, off)) => Self {
                module: mods.canonical(&m),
                at: off,
                relative: true,
                code: s.code,
            },
            None => Self {
                module: "unknown".to_owned(),
                at: s.addr,
                relative: false,
                code: s.code,
            },
        }
    }

    fn id(&self) -> String {
        let code = self.code.map_or_else(|| "????????".to_owned(), |c| format!("{c:08X}"));
        if self.relative {
            format!("{}!+0x{:X}:{code}", self.module, self.at)
        } else {
            format!("{}!0x{:08X}:{code}", self.module, self.at)
        }
    }
}

fn code_name(code: Option<u32>) -> &'static str {
    match code {
        Some(0xC000_0005) => "ACCESS_VIOLATION",
        Some(0x8000_0003) => "BREAKPOINT",
        Some(0x8000_0004) => "SINGLE_STEP",
        Some(0xC000_001D) => "ILLEGAL_INSTRUCTION",
        Some(0xC000_0094) => "INT_DIVIDE_BY_ZERO",
        Some(0xC000_0096) => "PRIVILEGED_INSTRUCTION",
        Some(0xC000_00FD) => "STACK_OVERFLOW",
        Some(0xC000_0374) => "HEAP_CORRUPTION",
        Some(0xC000_0409) => "STACK_BUFFER_OVERRUN",
        Some(0xE06D_7363) => "CPP_EXCEPTION",
        Some(_) => "other",
        None => "unknown",
    }
}

/// One event: the sightings sharing an identity.
struct Event {
    sightings: Vec<Sighting>,
}

impl Event {
    /// The sighting whose session is the most specific (then the first by path).
    fn lead(&self) -> Option<&Sighting> {
        self.sightings
            .iter()
            .max_by(|a, b| a.rank.cmp(&b.rank).then_with(|| b.path.cmp(&a.path)))
    }

    fn kind(&self) -> Kind {
        self.sightings.iter().map(|s| s.kind).min().unwrap_or(Kind::Results)
    }

    fn when(&self) -> Option<String> {
        self.sightings.iter().filter_map(|s| s.when.clone()).min()
    }
}

#[derive(Default)]
struct Occurrence {
    round: String,
    session: String,
    events: Vec<Event>,
}

impl Occurrence {
    fn fatal(&self) -> bool {
        self.events.iter().any(|e| e.kind() != Kind::FirstChance)
    }

    /// Every host-line event of the occurrence follows an earlier crash line (in any copy of it: a log, a slice or
    /// session.json's `crash_lines`).
    fn follow_on(&self) -> bool {
        let host: Vec<&Event> = self.events.iter().filter(|e| e.kind() == Kind::HostLine).collect();
        !host.is_empty() && host.iter().all(|e| e.sightings.iter().any(|s| s.follow_on))
    }

    fn when(&self) -> Option<String> {
        self.events.iter().filter_map(Event::when).min()
    }

    fn stack(&self) -> Vec<u64> {
        let all = || self.events.iter().flat_map(|e| e.sightings.iter());
        all()
            .filter(|s| s.kind == Kind::HostLine && !s.stack.is_empty())
            .chain(all().filter(|s| s.kind != Kind::HostLine && !s.stack.is_empty()))
            .map(|s| s.stack.clone())
            .next()
            .unwrap_or_default()
    }

    fn to_json(&self) -> Value {
        let mut ev: Vec<Value> = Vec::new();
        let mut seen = BTreeSet::new();
        for s in self.events.iter().flat_map(|e| e.sightings.iter()) {
            if !seen.insert(s.path.clone()) {
                continue;
            }
            let mut o = json!({"path": s.path, "kind": s.kind.name()});
            if let Some(h) = &s.sha1 {
                o["sha1"] = json!(h);
            }
            if let Some(n) = s.size {
                o["size"] = json!(n);
            }
            ev.push(o);
        }
        let context = self
            .events
            .iter()
            .flat_map(|e| e.sightings.iter())
            .find(|s| !s.context.is_empty())
            .map_or_default(|s| s.context.clone());
        let hook = self
            .events
            .iter()
            .flat_map(|e| e.sightings.iter())
            .find_map(|s| s.hook.clone());
        let mut o = json!({
            "session": self.session,
            "round": self.round,
            "when": self.when(),
            "fatal": self.fatal(),
            "follow_on": self.follow_on(),
            "events": self.events.len(),
            "top_of_stack": self.stack().iter().take(8).map(|a| format!("0x{a:08X}")).collect::<Vec<_>>(),
            "evidence": ev,
        });
        if let Some(h) = hook {
            o["hook"] = json!(h);
        }
        if !context.is_empty() {
            o["log_before"] = json!(context);
        }
        o
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Known fixes and round mentions.

/// `known.json`'s entry: matched by `id`, or by `address` (any module / code at that game-image address).
#[derive(Debug, Clone)]
struct Known {
    id: Option<String>,
    address: Option<u64>,
    entry: Map<String, Value>,
}

fn read_known(path: &Path) -> Result<Vec<Known>, String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(Vec::new());
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{}: not JSON ({e})", path.display()))?;
    Ok(v.get("groups").and_then(Value::as_array).map_or_default(|a| {
        a.iter()
            .filter_map(Value::as_object)
            .map(|o| Known {
                id: o.get("id").and_then(Value::as_str).map(str::to_owned),
                address: o.get("address").and_then(Value::as_str).and_then(hex_prefix),
                entry: o.clone(),
            })
            .collect()
    }))
}

/// Every `0x` + 5..8 hex digit value in the rounds' JSON files (results, verdicts), by round folder.
fn round_mentions(rounds: &Path, files: &[Found]) -> BTreeMap<u64, BTreeSet<String>> {
    let mut m: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
    let mut add_file = |rel: &str, path: &Path, size: u64| {
        if size > MAX_JSON {
            return;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let parts: Vec<&str> = rel.split('/').collect();
        let round = match parts.as_slice() {
            ["live-queue", "done", f] | ["live-queue", f] => f.trim_end_matches(".json").to_owned(),
            ["_archive", r, ..] | [r, ..] => (*r).to_owned(),
            [] => return,
        };
        for v in hex_values(&text) {
            m.entry(v).or_default().insert(round.clone());
        }
    };
    for f in files {
        // round-level JSON only: <round>/<x>.json, _archive/<round>/<x>.json, live-queue/(done/)<x>.json
        let depth = f.rel.matches('/').count();
        let top = f.rel.starts_with("_archive/") && depth == 2
            || f.rel.starts_with("live-queue/")
            || !f.rel.starts_with("_archive/") && depth == 1;
        if top && has_ext(&f.rel, "json") {
            add_file(&f.rel, &f.path, f.size);
        }
    }
    // live-queue is not walked as evidence of crashes, but its packages and verdicts name addresses
    for sub in ["live-queue", "live-queue/done"] {
        let Ok(rd) = std::fs::read_dir(rounds.join(sub)) else {
            continue;
        };
        let mut names: Vec<_> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        names.sort();
        for p in names {
            if p.extension().is_some_and(|e| e == "json")
                && let Ok(meta) = std::fs::metadata(&p)
            {
                let rel = format!("{sub}/{}", p.file_name().unwrap_or_default().to_string_lossy());
                if !files.iter().any(|f| f.rel == rel) {
                    add_file(&rel, &p, meta.len());
                }
            }
        }
    }
    m
}

/// A registry task naming an address: its code, lane and `done` date.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct TaskRef {
    code: String,
    lane: String,
    done: Option<String>,
}

/// `key = "value"` on its own line of a TOML block.
fn toml_str(block: &str, key: &str) -> Option<String> {
    block.lines().find_map(|l| {
        let v = l.strip_prefix(key)?.trim_start().strip_prefix('=')?.trim();
        Some(v.strip_prefix('"')?.strip_suffix('"')?.to_owned())
    })
}

/// Every `0x` + 5..8 hex digit value in `text`.
fn hex_values(text: &str) -> BTreeSet<u64> {
    let mut found = BTreeSet::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while let Some(p) = text.get(i..).and_then(|t| t.find("0x")) {
        let start = i + p + 2;
        let mut end = start;
        while bytes.get(end).is_some_and(u8::is_ascii_hexdigit) {
            end += 1;
        }
        let word_end = !bytes.get(end).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
        if word_end
            && (5..=8).contains(&(end - start))
            && let Some(v) = text.get(start..end).and_then(|h| u64::from_str_radix(h, 16).ok())
        {
            found.insert(v);
        }
        i = end.max(start);
    }
    found
}

/// The suite's task registry: the tasks naming each address.
fn registry_mentions(suite: Option<&Path>) -> BTreeMap<u64, BTreeSet<TaskRef>> {
    let mut m: BTreeMap<u64, BTreeSet<TaskRef>> = BTreeMap::new();
    let Some(dir) = suite.map(|s| s.join("tasks").join("registry")) else {
        return m;
    };
    let Ok(rd) = std::fs::read_dir(&dir) else {
        return m;
    };
    let mut files: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
    files.sort();
    for f in files.iter().filter(|p| p.extension().is_some_and(|e| e == "toml")) {
        let Ok(text) = std::fs::read_to_string(f) else {
            continue;
        };
        for block in text.split("[[task]]").skip(1) {
            let (Some(code), Some(lane)) = (toml_str(block, "code"), toml_str(block, "lane")) else {
                continue;
            };
            let t = TaskRef {
                code,
                lane,
                done: toml_str(block, "done"),
            };
            for v in hex_values(block) {
                m.entry(v).or_default().insert(t.clone());
            }
        }
    }
    m
}

/// `--suite`, `BFBC2_SUITE`, else `bfbc2-tool-suite` beside the rounds folder.
fn suite_dir(opt: Option<&Path>, rounds: &Path) -> Option<PathBuf> {
    let cands = [
        opt.map(Path::to_path_buf),
        std::env::var_os("BFBC2_SUITE").map(PathBuf::from),
        rounds.parent().map(|p| p.join("bfbc2-tool-suite")),
    ];
    cands
        .into_iter()
        .flatten()
        .find(|d| d.join("tasks").join("registry").is_dir())
}

// ---------------------------------------------------------------------------------------------------------------
// scan

/// The whole scan's result, before it is written.
struct Index {
    groups: Vec<Value>,
    stats: Value,
}

fn scan(rounds: &Path, out_dir: &Path, suite: Option<&Path>, include_locked: bool) -> Result<Index, String> {
    let locked = if include_locked {
        BTreeSet::new()
    } else {
        locked_rounds(rounds)
    };
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    walk(rounds, &locked, &mut files, &mut skipped);
    let session_dirs: BTreeSet<String> = files
        .iter()
        .filter_map(|f| f.rel.strip_suffix("/session.json").map(str::to_owned))
        .collect();
    let cache = previous_hashes(&out_dir.join("index.json"));
    let mut sightings = Vec::new();
    let (mut logs, mut dumps, mut dumps_no_exception, mut jsons) = (0usize, 0usize, 0usize, 0usize);
    for f in &files {
        let lower = f.rel.to_ascii_lowercase();
        let session = session_of(&f.rel, &session_dirs);
        if has_ext(&lower, "log") {
            logs += 1;
            read_log(f, &session, &mut sightings);
        } else if has_ext(&lower, "dmp") {
            dumps += 1;
            if !read_dump(f, &session, &cache, &mut sightings) {
                dumps_no_exception += 1;
            }
        } else if has_ext(&lower, "json") && !lower.starts_with("live-queue/") {
            jsons += 1;
            read_json(f, &session, &mut sightings);
        }
    }
    let known = read_known(&out_dir.join("known.json"))?;
    let mentions = Mentions {
        rounds: round_mentions(rounds, &files),
        tasks: registry_mentions(suite),
    };
    let groups = build_groups(sightings, &known, &mentions);
    let stats = json!({
        "files_walked": files.len(),
        "logs_read": logs,
        "dumps_read": dumps,
        "dumps_without_exception": dumps_no_exception,
        "json_read": jsons,
        "skipped_locked": skipped,
        "registry_read": suite.is_some(),
    });
    Ok(Index { groups, stats })
}

fn previous_hashes(index: &Path) -> HashCache {
    let mut c = HashCache::new();
    let Ok(text) = std::fs::read_to_string(index) else {
        return c;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return c;
    };
    if let Some(o) = v.get("dump_hashes").and_then(Value::as_object) {
        for (k, e) in o {
            if let (Some(size), Some(m), Some(h)) = (
                e.get("size").and_then(Value::as_u64),
                e.get("mtime").and_then(Value::as_i64),
                e.get("sha1").and_then(Value::as_str),
            ) {
                c.insert(k.clone(), (size, m, h.to_owned()));
            }
        }
    }
    c
}

/// Where the addresses are named: the rounds' JSON files and the task registry.
#[derive(Default)]
struct Mentions {
    rounds: BTreeMap<u64, BTreeSet<String>>,
    tasks: BTreeMap<u64, BTreeSet<TaskRef>>,
}

fn build_groups(sightings: Vec<Sighting>, known: &[Known], mentions: &Mentions) -> Vec<Value> {
    let mut mods = Modules::default();
    for s in &sightings {
        mods.learn(s);
    }
    // events: sightings by identity
    let mut events: BTreeMap<String, Vec<Sighting>> = BTreeMap::new();
    for s in sightings {
        events.entry(s.identity.clone()).or_default().push(s);
    }
    // occurrences: events by (group, session); results-only records join an occurrence of their round's group
    let mut groups: BTreeMap<Key, BTreeMap<String, Occurrence>> = BTreeMap::new();
    let mut results: Vec<(Key, Event)> = Vec::new();
    for (_, ss) in events {
        let ev = Event { sightings: ss };
        let Some(lead) = ev.lead().cloned() else {
            continue;
        };
        let key = Key::of(&lead, &mut mods);
        if ev.kind() == Kind::Results {
            results.push((key, ev));
            continue;
        }
        let occ = groups.entry(key).or_default().entry(lead.session.clone()).or_default();
        occ.round.clone_from(&lead.round);
        occ.session.clone_from(&lead.session);
        occ.events.push(ev);
    }
    let mut results_refs: BTreeMap<Key, Vec<String>> = BTreeMap::new();
    for (key, ev) in results {
        let Some(lead) = ev.lead().cloned() else {
            continue;
        };
        // a results record without a code joins a group of the same address in its round, if any
        let same_place =
            |k: &Key| k.module == key.module && k.at == key.at && (key.code.is_none() || k.code == key.code);
        let host = groups
            .iter()
            .find(|(k, occs)| same_place(k) && occs.values().any(|o| o.round == lead.round))
            .map(|(k, _)| k.clone());
        if let Some(k) = host {
            results_refs.entry(k).or_default().push(lead.path.clone());
        } else {
            let occ = groups.entry(key).or_default().entry(lead.session.clone()).or_default();
            occ.round.clone_from(&lead.round);
            occ.session.clone_from(&lead.session);
            occ.events.push(ev);
        }
    }
    let mut out: Vec<Value> = groups
        .iter()
        .map(|(k, occs)| group_json(k, occs, results_refs.get(k), known, mentions))
        .collect();
    out.sort_by_key(sort_key);
    out
}

/// The status the registry gives a group without a `known.json` entry.
fn task_status(tasks: &[&TaskRef], last_seen: Option<&str>) -> String {
    if tasks.is_empty() {
        return "open".to_owned();
    }
    if tasks.iter().any(|t| t.lane != "done" && t.lane != "dropped") {
        return "tracked".to_owned();
    }
    let done = tasks.iter().filter_map(|t| t.done.as_deref()).max();
    match (done, last_seen.and_then(|l| l.get(..10))) {
        (Some(d), Some(l)) if l > d => "recurred-after-done".to_owned(),
        _ => "done-task".to_owned(),
    }
}

/// Fatal first, then the most sessions, then the latest seen, then the id.
fn sort_key(g: &Value) -> (bool, std::cmp::Reverse<u64>, std::cmp::Reverse<String>, String) {
    (
        !g.get("fatal").and_then(Value::as_bool).unwrap_or(false),
        std::cmp::Reverse(g.get("sessions").and_then(Value::as_u64).unwrap_or(0)),
        std::cmp::Reverse(
            g.get("last_seen")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        ),
        g.get("id").and_then(Value::as_str).unwrap_or_default().to_owned(),
    )
}

fn group_json(
    k: &Key,
    occs: &BTreeMap<String, Occurrence>,
    results_refs: Option<&Vec<String>>,
    known: &[Known],
    mentions: &Mentions,
) -> Value {
    let id = k.id();
    let mut occ_list: Vec<&Occurrence> = occs.values().collect();
    occ_list.sort_by(|a, b| a.when().cmp(&b.when()).then_with(|| a.session.cmp(&b.session)));
    let whens: Vec<String> = occ_list.iter().filter_map(|o| o.when()).collect();
    let first = whens.iter().min().cloned();
    let last = whens.iter().max().cloned();
    let fatal = occ_list.iter().any(|o| o.fatal());
    let rounds: BTreeSet<&str> = occ_list.iter().map(|o| o.round.as_str()).collect();
    let mut stacks: BTreeMap<Vec<u64>, usize> = BTreeMap::new();
    for o in &occ_list {
        let top: Vec<u64> = o.stack().into_iter().take(3).collect();
        if !top.is_empty() {
            *stacks.entry(top).or_default() += 1;
        }
    }
    let mut stacks: Vec<(Vec<u64>, usize)> = stacks.into_iter().collect();
    stacks.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let hooks: BTreeSet<String> = occ_list
        .iter()
        .flat_map(|o| o.events.iter().flat_map(|e| e.sightings.iter()))
        .filter_map(|s| s.hook.clone())
        .collect();
    let abs = if k.relative { None } else { Some(k.at) };
    let entry = known.iter().find(|e| e.id.as_deref() == Some(id.as_str())).or_else(|| {
        known
            .iter()
            .find(|e| e.id.is_none() && abs.is_some() && e.address == abs)
    });
    let tasks: Vec<&TaskRef> = abs
        .and_then(|a| mentions.tasks.get(&a))
        .map_or_default(|s| s.iter().collect());
    let mut status = entry
        .and_then(|e| e.entry.get("status"))
        .and_then(Value::as_str)
        .map_or_else(|| task_status(&tasks, last.as_deref()), str::to_owned);
    let fixed_on = entry
        .and_then(|e| e.entry.get("fixed_on"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    if status == "fixed"
        && let (Some(f), Some(l)) = (&fixed_on, &last)
        && l.get(..10).unwrap_or_default() > f.as_str()
    {
        "regressed".clone_into(&mut status);
    }
    let mentioned: Vec<&String> = abs
        .and_then(|a| mentions.rounds.get(&a))
        .map_or_default(|s| s.iter().filter(|r| !rounds.contains(r.as_str())).collect());
    let mut g = json!({
        "id": id,
        "module": k.module,
        "code": k.code.map(|c| format!("0x{c:08X}")),
        "code_name": code_name(k.code),
        "fatal": fatal,
        "status": status,
        "sessions": occ_list.len(),
        "fatal_sessions": occ_list.iter().filter(|o| o.fatal()).count(),
        "follow_on_sessions": occ_list.iter().filter(|o| o.follow_on()).count(),
        "first_chance_only_sessions": occ_list.iter().filter(|o| !o.fatal()).count(),
        "events": occ_list.iter().map(|o| o.events.len()).sum::<usize>(),
        "first_seen": first,
        "last_seen": last,
        "rounds": rounds,
        "mentioned_in": mentioned,
        "tasks": tasks.iter().map(|t| json!({"code": t.code, "lane": t.lane, "done": t.done})).collect::<Vec<_>>(),
        "top_stacks": stacks.iter().take(5).map(|(s, n)| json!({
            "frames": s.iter().map(|a| format!("0x{a:08X}")).collect::<Vec<_>>(),
            "sessions": n,
        })).collect::<Vec<_>>(),
        "occurrences": occ_list.iter().map(|o| o.to_json()).collect::<Vec<_>>(),
    });
    if k.relative {
        g["offset"] = json!(format!("0x{:X}", k.at));
    } else {
        g["address"] = json!(format!("0x{:08X}", k.at));
    }
    if !hooks.is_empty() {
        g["hooks"] = json!(hooks);
    }
    if let Some(r) = results_refs {
        g["results_refs"] = json!(r);
    }
    if let Some(e) = entry {
        let mut kn = e.entry.clone();
        kn.remove("id");
        kn.remove("address");
        kn.remove("status");
        g["known"] = Value::Object(kn);
    }
    g
}

fn scan_main(rounds: &Path, out_dir: &Path, opts: &Opts) -> Result<(), String> {
    if !rounds.is_dir() {
        return Err(format!("{}: not a folder", rounds.display()));
    }
    let suite = suite_dir(opts.suite.as_deref(), rounds);
    let idx = scan(rounds, out_dir, suite.as_deref(), opts.include_locked)?;
    let mut hashes = Map::new();
    let files_mtime = |rel: &str| std::fs::metadata(rounds.join(rel)).ok().and_then(|m| mtime(&m));
    for g in &idx.groups {
        for o in g["occurrences"].as_array().into_iter().flatten() {
            for e in o["evidence"].as_array().into_iter().flatten() {
                if let (Some(p), Some(h), Some(n)) = (e["path"].as_str(), e["sha1"].as_str(), e["size"].as_u64())
                    && let Some(m) = files_mtime(p)
                {
                    hashes.insert(p.to_owned(), json!({"size": n, "mtime": m, "sha1": h}));
                }
            }
        }
    }
    let fatal = idx.groups.iter().filter(|g| g["fatal"] == json!(true)).count();
    let doc = json!({
        "format": FORMAT,
        "tool": "bc2tools crashes scan",
        "generated": local_time(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|d| i64::try_from(d.as_secs()).ok())
                .unwrap_or(0)
        ),
        "rounds_dir": "_rounds",
        "about": "Live-run crashes grouped by (module, faulting address, exception code). Paths are relative to the \
                  rounds folder. Regenerate with `bc2tools crashes scan`; statuses and fixes come from known.json.",
        "stats": idx.stats,
        "groups_total": idx.groups.len(),
        "groups_fatal": fatal,
        "groups": idx.groups,
        "dump_hashes": hashes,
    });
    std::fs::create_dir_all(out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())? + "\n";
    write_atomic(&out_dir.join("index.json"), &text)?;
    write_atomic(&out_dir.join("index.md"), &markdown(&doc))?;
    out(&format!(
        "{}: {} groups ({} fatal) from {} logs, {} dumps, {} JSON files",
        out_dir.join("index.json").display(),
        doc["groups_total"],
        fatal,
        doc["stats"]["logs_read"],
        doc["stats"]["dumps_read"],
        doc["stats"]["json_read"]
    ));
    if let Some(s) = doc["stats"]["skipped_locked"].as_array().filter(|a| !a.is_empty()) {
        out(&format!(
            "skipped (live run in progress, LIVE.lock): {}",
            s.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(())
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

fn cell(v: &Value) -> String {
    match v {
        Value::String(s) => s.replace('|', "\\|"),
        Value::Null => "-".to_owned(),
        Value::Array(a) => a.iter().map(cell).collect::<Vec<_>>().join(", "),
        x => x.to_string(),
    }
}

fn known_fix(g: &Value) -> String {
    let k = &g["known"];
    if let Some(f) = k["fix"].as_str() {
        return f.to_owned();
    }
    let tasks: Vec<String> = g["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| Some(format!("{} ({})", t["code"].as_str()?, t["lane"].as_str()?)))
        .collect();
    if tasks.is_empty() {
        "-".to_owned()
    } else {
        tasks.join(", ")
    }
}

fn markdown(doc: &Value) -> String {
    use std::fmt::Write as _;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "# Crash index\n\nGenerated by `bc2tools crashes scan` ({}); do not edit: statuses and fixes go in \
         `known.json`. Details and evidence paths: `index.json`, or `bc2tools crashes show <id>`.\n",
        cell(&doc["generated"])
    );
    let groups = doc["groups"].as_array().cloned().unwrap_or_default();
    let row = |s: &mut String, g: &Value| {
        let _ = writeln!(
            s,
            "| `{}` | {} | {} | {} | {} | {} | {} | {} |",
            cell(&g["id"]),
            cell(&g["status"]),
            known_fix(g),
            cell(&g["sessions"]),
            cell(&g["follow_on_sessions"]),
            cell(&g["first_seen"]),
            cell(&g["last_seen"]),
            cell(&g["rounds"]),
        );
    };
    let head = "| group (module!address:code) | status | fix / diagnosis | sessions | follow-on | first seen | last \
                seen | rounds |\n|---|---|---|---|---|---|---|---|";
    let _ = writeln!(s, "## Fatal crashes\n\n{head}");
    for g in groups.iter().filter(|g| g["fatal"] == json!(true)) {
        row(&mut s, g);
    }
    let fc: Vec<&Value> = groups.iter().filter(|g| g["fatal"] != json!(true)).collect();
    let _ = writeln!(
        s,
        "\n## First-chance faults only ({} groups; the fault may have been handled)\n\n{head}",
        fc.len()
    );
    for g in fc.iter().take(30) {
        row(&mut s, g);
    }
    let _ = writeln!(
        s,
        "\nFiles: {} walked, {} logs, {} dumps ({} without an exception), {} JSON.",
        cell(&doc["stats"]["files_walked"]),
        cell(&doc["stats"]["logs_read"]),
        cell(&doc["stats"]["dumps_read"]),
        cell(&doc["stats"]["dumps_without_exception"]),
        cell(&doc["stats"]["json_read"])
    );
    s
}

// ---------------------------------------------------------------------------------------------------------------
// list / show

fn load(out_dir: &Path) -> Result<Value, String> {
    let p = out_dir.join("index.json");
    let text =
        std::fs::read_to_string(&p).map_err(|e| format!("{}: {e} (run `bc2tools crashes scan` first)", p.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: not JSON ({e})", p.display()))
}

fn list_main(out_dir: &Path, opts: &Opts) -> Result<(), String> {
    let doc = load(out_dir)?;
    let groups: Vec<&Value> = doc["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|g| opts.all || g["fatal"] == json!(true))
        .collect();
    if opts.json {
        let brief: Vec<Value> = groups
            .iter()
            .map(|g| {
                json!({"id": g["id"], "status": g["status"], "fix": g["known"]["fix"], "sessions": g["sessions"],
                       "follow_on_sessions": g["follow_on_sessions"], "first_seen": g["first_seen"],
                       "last_seen": g["last_seen"], "fatal": g["fatal"]})
            })
            .collect();
        out(&serde_json::to_string_pretty(&brief).map_err(|e| e.to_string())?);
        return Ok(());
    }
    out("sessions follow-on status      last seen            group / fix");
    for g in groups {
        out(&format!(
            "{:>8} {:>9} {:<11} {:<20} {}  {}",
            cell(&g["sessions"]),
            cell(&g["follow_on_sessions"]),
            cell(&g["status"]),
            cell(&g["last_seen"]),
            cell(&g["id"]),
            known_fix(g)
        ));
    }
    Ok(())
}

/// The groups `target` names: an exact id, else every group at that address (or DLL offset).
fn matching<'a>(doc: &'a Value, target: &str) -> Vec<&'a Value> {
    let groups: Vec<&Value> = doc["groups"].as_array().into_iter().flatten().collect();
    if let Some(g) = groups.iter().find(|g| g["id"].as_str() == Some(target)) {
        return vec![g];
    }
    let t = if target.starts_with("0x") || target.starts_with("0X") {
        target.to_owned()
    } else {
        format!("0x{target}")
    };
    let Some(want) = hex_prefix(&t) else {
        return Vec::new();
    };
    groups
        .into_iter()
        .filter(|g| {
            [&g["address"], &g["offset"]]
                .iter()
                .any(|v| v.as_str().and_then(hex_prefix) == Some(want))
        })
        .collect()
}

fn show_main(out_dir: &Path, opts: &Opts) -> Result<(), String> {
    let Some(target) = &opts.target else {
        return Err("show needs a group id or an address".to_owned());
    };
    let doc = load(out_dir)?;
    let found = matching(&doc, target);
    if found.is_empty() {
        return Err(format!("no group matches {target:?}"));
    }
    if opts.json {
        out(&serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?);
        return Ok(());
    }
    for g in found {
        out(&format!(
            "{}  {} {}  status {}",
            cell(&g["id"]),
            cell(&g["code_name"]),
            if g["fatal"] == json!(true) {
                "fatal"
            } else {
                "first-chance only"
            },
            cell(&g["status"])
        ));
        out(&format!(
            "  sessions {} (follow-on {}), events {}, first {}, last {}",
            cell(&g["sessions"]),
            cell(&g["follow_on_sessions"]),
            cell(&g["events"]),
            cell(&g["first_seen"]),
            cell(&g["last_seen"])
        ));
        out(&format!("  rounds: {}", cell(&g["rounds"])));
        if g["mentioned_in"].as_array().is_some_and(|a| !a.is_empty()) {
            out(&format!("  also named in: {}", cell(&g["mentioned_in"])));
        }
        if g["tasks"].as_array().is_some_and(|a| !a.is_empty()) {
            out(&format!("  tasks: {}", known_fix(g)));
        }
        if let Some(k) = g["known"].as_object() {
            for (key, v) in k {
                out(&format!("  known {key}: {}", cell(v)));
            }
        }
        for h in g["hooks"].as_array().into_iter().flatten() {
            out(&format!("  hook: {}", cell(h)));
        }
        for s in g["top_stacks"].as_array().into_iter().flatten() {
            out(&format!(
                "  stack top {} ({} sessions)",
                cell(&s["frames"]),
                cell(&s["sessions"])
            ));
        }
        for o in g["occurrences"].as_array().into_iter().flatten() {
            out(&format!(
                "  - {} {}{}{}",
                cell(&o["when"]),
                cell(&o["session"]),
                if o["follow_on"] == json!(true) {
                    " [follow-on]"
                } else {
                    ""
                },
                if o["fatal"] == json!(true) {
                    ""
                } else {
                    " [first-chance]"
                }
            ));
            for e in o["evidence"].as_array().into_iter().flatten() {
                let h = e["sha1"]
                    .as_str()
                    .map_or_default(|h| format!(" sha1 {}", h.get(..12).unwrap_or(h)));
                out(&format!("      {} ({}){h}", cell(&e["path"]), cell(&e["kind"])));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE_A: &str = "[OPFOR-HOST] 2026-12-11 20:26:14 CRASH code=0xC0000005 eip=0x006C4802 (frostbite.bin+0x2C4802) \
                          rw=0 target=0x00000000 eax=0x00000000 esp=0x01F9EC8C hook=[host code 0x5067b2 past the entry \
                          of the hook at 0x008F4720 lf.havok.havok.part_setup (nearest registered)] ret=[0x006C6608 \
                          0x00610B7D 0x00627CD2 0x777A2400] thread=31996";
    const LINE_B: &str = "[OPFOR-HOST] CRASH code=0x80000003 eip=0x401090 rw=0 target=0x00000000 eax=0x00401090 \
                          fb_ret=[+1=0x01347A5B +3=0x014D3AD4] (first-chance faults before: 2)";
    const LINE_C: &str = "[OPFOR-HOST] CRASH code=0xC0000005 eip=0x72B0500A (MSVCR80.dll+0x1500A) rw=0";
    const LINE_D: &str = "[OPFOR-HOST] CRASH code=0xC0000005 eip=0x72b0500a rw=1";

    #[test]
    fn parses_both_host_line_forms() {
        let a = parse_host_line(LINE_A).unwrap_or_else(|| HostCrash {
            code: 0,
            eip: 0,
            module: None,
            stack: vec![],
            hook: None,
            when: None,
            identity: String::new(),
        });
        assert_eq!((a.code, a.eip), (0xC000_0005, 0x006C_4802));
        assert_eq!(a.module, Some(("frostbite.bin".to_owned(), 0x2C_4802)));
        assert_eq!(a.stack.first(), Some(&0x006C_6608));
        assert_eq!(a.when.as_deref(), Some("2026-12-11 20:26:14"));
        assert!(a.hook.as_deref().is_some_and(|h| h.contains("part_setup")));
        let b = parse_host_line(LINE_B);
        assert_eq!(b.as_ref().map(|b| (b.code, b.eip)), Some((0x8000_0003, 0x0040_1090)));
        assert_eq!(b.map(|b| b.stack), Some(vec![0x0134_7A5B, 0x014D_3AD4]));
        assert!(parse_host_line("no crash here").is_none());
    }

    #[test]
    fn follow_on_needs_the_same_run() {
        assert!(same_run(Some("2026-12-11 20:26:14"), None));
        assert!(same_run(Some("2026-12-11 20:26:14"), Some("2026-12-11 20:26:50")));
        assert!(!same_run(Some("2026-12-11 20:26:14"), Some("2026-12-11 21:26:14")));
        assert!(!same_run(None, Some("2026-12-11 20:26:14")));
    }

    #[test]
    fn hex_values_and_task_status() {
        let v = hex_values("eip 0x006C4802, 0x58FA09; not 0x1234 nor 0x123456789 nor 0x5AC4DDz");
        assert_eq!(v.into_iter().collect::<Vec<_>>(), vec![0x0058_FA09, 0x006C_4802]);
        let done = TaskRef {
            code: "BC1-FIX-06".to_owned(),
            lane: "done".to_owned(),
            done: Some("2026-12-01".to_owned()),
        };
        let open = TaskRef {
            code: "BC1-FIX-09".to_owned(),
            lane: "next".to_owned(),
            done: None,
        };
        assert_eq!(task_status(&[], None), "open");
        assert_eq!(task_status(&[&done], Some("2026-11-30 10:00:00")), "done-task");
        assert_eq!(
            task_status(&[&done], Some("2026-12-02 10:00:00")),
            "recurred-after-done"
        );
        assert_eq!(task_status(&[&done, &open], Some("2026-12-02 10:00:00")), "tracked");
    }

    #[test]
    fn sessions_are_the_most_specific_folder() {
        let dirs: BTreeSet<String> = ["r1/run/a".to_owned()].into_iter().collect();
        assert_eq!(
            session_of("live-train-5/sessions/s01/fc.dmp", &dirs),
            ("live-train-5".to_owned(), "live-train-5/sessions/s01".to_owned(), 3)
        );
        assert_eq!(
            session_of("_archive/bot-live1/host-logs/x.log", &dirs),
            ("bot-live1".to_owned(), "_archive/bot-live1/host-logs/x".to_owned(), 1)
        );
        assert_eq!(session_of("r1/run/a/host.log", &dirs).2, 2);
        let grouped: BTreeSet<String> = ["t8/sessions/g/s1".to_owned()].into_iter().collect();
        assert_eq!(session_of("t8/sessions/g/s1/fc.dmp", &grouped).1, "t8/sessions/g/s1");
    }

    fn sighting(line: &str, path: &str, session: &str) -> Sighting {
        let found = Found {
            path: PathBuf::from(path),
            rel: path.to_owned(),
            size: 1,
            mtime: None,
        };
        let h = parse_host_line(line);
        assert!(h.is_some());
        let mut s = host_sighting(
            h.unwrap_or_else(|| unreachable!()),
            &found,
            &("r".to_owned(), session.to_owned(), 3),
        );
        s.when.get_or_insert_with(|| "2026-12-01 00:00:00".to_owned());
        s
    }

    #[test]
    fn copies_are_one_event_and_dll_addresses_group_by_offset() {
        let ss = vec![
            sighting(LINE_A, "r/sessions/s1/host.log", "r/sessions/s1"),
            sighting(LINE_A, "r/sessions/s1/crash_slice.log", "r/sessions/s1"),
            sighting(LINE_B, "r/sessions/s1/host.log", "r/sessions/s1"),
            sighting(LINE_C, "r/sessions/s2/host.log", "r/sessions/s2"),
            sighting(LINE_D, "r/sessions/s3/host.log", "r/sessions/s3"),
        ];
        let known = vec![Known {
            id: None,
            address: Some(0x006C_4802),
            entry: [
                ("status".to_owned(), json!("fixed")),
                ("fixed_on".to_owned(), json!("2026-11-01")),
            ]
            .into_iter()
            .collect(),
        }];
        let g = build_groups(ss, &known, &Mentions::default());
        let ids: Vec<&str> = g.iter().filter_map(|g| g["id"].as_str()).collect();
        assert!(ids.contains(&"frostbite.bin!0x006C4802:C0000005"));
        assert!(ids.contains(&"MSVCR80.dll!+0x1500A:C0000005"));
        assert!(ids.contains(&"frostbite.bin!0x00401090:80000003"));
        let a = g.iter().find(|g| g["id"] == json!("frostbite.bin!0x006C4802:C0000005"));
        assert_eq!(a.map(|a| a["events"].clone()), Some(json!(1)));
        assert_eq!(a.map(|a| a["status"].clone()), Some(json!("regressed")));
        let dll = g.iter().find(|g| g["id"] == json!("MSVCR80.dll!+0x1500A:C0000005"));
        assert_eq!(dll.map(|d| d["sessions"].clone()), Some(json!(2)));
    }
}
