//! The generated files: ROADMAP.md's part, `tasks/board.json` and battlefield-opfor's `docs/tasks/TASKS.md`.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use toml::Value;
use unicode_general_category::{GeneralCategory as G, get_general_category};

use super::{
    ARCHIVE, BEGIN, BEGIN_OLD, BENCHES, END, LANES, OPEN, Registry, Task, by_id, fs, is_empty, list, priorities, s,
};
use crate::text::{Json, dumps, read_text, split_ws, strip};

#[allow(clippy::expect_used, reason = "constant patterns")]
static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").expect("pattern"));
#[allow(clippy::expect_used, reason = "constant patterns")]
static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,6})\s+(.*?)\s*$").expect("pattern"));
#[allow(clippy::expect_used, reason = "constant patterns")]
static VERSION_HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^## \[([^\]]+)\]").expect("pattern"));

fn lane_name(lane: &str) -> &'static str {
    LANES.iter().find(|(k, _)| *k == lane).map_or("", |(_, v)| v)
}

// ------------------------------------------------------------------------------------------------- the evidence

fn render_plain(h: &str) -> String {
    LINK.replace_all(h, "$1").replace('`', "")
}

fn is_lmn(c: char) -> bool {
    matches!(
        get_general_category(c),
        G::UppercaseLetter
            | G::LowercaseLetter
            | G::TitlecaseLetter
            | G::ModifierLetter
            | G::OtherLetter
            | G::NonspacingMark
            | G::SpacingMark
            | G::EnclosingMark
            | G::DecimalNumber
            | G::LetterNumber
            | G::OtherNumber
    )
}

/// GitHub's heading anchor (battlefield-opfor's docs check slugs the same way).
#[must_use]
pub fn slug(h: &str) -> String {
    let plain = render_plain(h);
    strip(&plain)
        .to_lowercase()
        .chars()
        .filter_map(|c| {
            if is_lmn(c) || c == '_' || c == '-' {
                Some(c)
            } else if c == ' ' {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

/// {section name: (file, anchor)} for every `## <name>: ...` heading of BENCHMARKS and its archive; the name is the
/// heading's text before the first colon.
#[must_use]
pub fn bench_sections(root: &Path) -> HashMap<String, (String, String)> {
    let mut out: HashMap<String, (String, String)> = HashMap::new();
    for rel in BENCHES {
        let Ok(text) = read_text(&root.join(rel)) else { continue };
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut fence = false;
        for line in crate::text::splitlines(&text) {
            if line.trim_start_matches(crate::text::py_space).starts_with("```") {
                fence = !fence;
            }
            if fence {
                continue;
            }
            let Some(m) = HEADING.captures(line) else { continue };
            let (hashes, title) = (&m[1], &m[2]);
            let base = slug(title);
            let n = seen.get(&base).copied().unwrap_or(0);
            seen.insert(base.clone(), n + 1);
            let anchor = if n == 0 { base } else { format!("{base}-{n}") };
            if hashes.len() == 2
                && let Some((name, _)) = title.split_once(':')
            {
                out.entry(strip(name).to_owned()).or_insert((rel.to_owned(), anchor));
            }
        }
    }
    out
}

/// The versions CHANGELOG.md has headings for.
#[must_use]
pub fn changelog_versions(text: &str) -> BTreeSet<String> {
    VERSION_HEADING.captures_iter(text).map(|c| c[1].to_owned()).collect()
}

// ------------------------------------------------------------------------------------------------ the renderers

/// A table cell: whitespace runs as one space, `|` escaped.
#[must_use]
pub fn cell(x: &str) -> String {
    split_ws(x).join(" ").replace('|', "\\|")
}

/// At most `n` characters, cut at a space with ` ...`.
#[must_use]
pub fn clip(x: &str, n: usize) -> String {
    let joined = split_ws(x).join(" ");
    let chars: Vec<char> = joined.chars().collect();
    if chars.len() <= n {
        return joined;
    }
    let lim = n.saturating_sub(3).min(chars.len());
    let cut = chars
        .get(..lim)
        .and_then(|h| h.iter().rposition(|c| *c == ' '))
        .unwrap_or(0);
    let end = if cut > 0 { cut } else { lim };
    let head: String = chars.get(..end).unwrap_or_default().iter().collect();
    head.trim_end_matches([',', ';', ':']).to_owned() + " ..."
}

fn repos(t: &Task) -> String {
    list(t, "repos").join(", ")
}

fn codes(ts: &[&Task]) -> String {
    ts.iter()
        .map(|t| format!("`{}`", s(t, "code")))
        .collect::<Vec<_>>()
        .join(", ")
}

/// {task id: (its priority group's rank, its place in the group)}; lane selectors place after the listed ids.
#[must_use]
pub fn ranks(reg: &Registry) -> HashMap<String, (i64, usize)> {
    let mut out: HashMap<String, (i64, usize)> = HashMap::new();
    for p in priorities(reg) {
        let rank = p.get("rank").and_then(Value::as_integer).unwrap_or(0);
        for (i, tid) in list(p, "tasks").into_iter().enumerate() {
            out.entry(tid.to_owned()).or_insert((rank, i));
        }
        for lane in list(p, "lanes") {
            for t in &reg.task {
                if s(t, "lane") == lane {
                    out.entry(s(t, "id").to_owned()).or_insert((rank, 10_000));
                }
            }
        }
    }
    out
}

/// The sort key of an open task: its priority place, the date raised, the code.
pub(super) fn open_key<'a>(t: &'a Task, rk: &HashMap<String, (i64, usize)>) -> ((i64, usize), &'a str, &'a str) {
    let raised = s(t, "raised");
    (
        rk.get(s(t, "id")).copied().unwrap_or((99, 0)),
        if raised.is_empty() { "9999" } else { raised },
        s(t, "code"),
    )
}

/// A lane's tasks: done and dropped newest first; the open lanes in priority order, then by date raised.
#[must_use]
pub fn by_lane<'a>(reg: &'a Registry, lane: &str) -> Vec<&'a Task> {
    let mut ts: Vec<&Task> = reg.task.iter().filter(|t| s(t, "lane") == lane).collect();
    if lane == "done" || lane == "dropped" {
        let key = |t: &Task| {
            let d = s(t, "done");
            (
                if d.is_empty() {
                    s(t, "raised").to_owned()
                } else {
                    d.to_owned()
                },
                s(t, "code").to_owned(),
            )
        };
        ts.sort_by_key(|t| std::cmp::Reverse(key(t)));
    } else {
        let rk = ranks(reg);
        ts.sort_by(|a, b| open_key(a, &rk).cmp(&open_key(b, &rk)));
    }
    ts
}

fn on_roadmap(t: &Task) -> bool {
    list(t, "repos")
        .iter()
        .any(|r| matches!(*r, "suite" | "xenolith" | "all"))
}

fn evidence(t: &Task, sections: &HashMap<String, (String, String)>, prefix: &str) -> String {
    let mut out = Vec::new();
    for b in list(t, "benchmarks") {
        let (rel, anchor) = sections
            .get(b)
            .cloned()
            .unwrap_or_else(|| (BENCHES[0].to_owned(), String::new()));
        let name = basename(&rel).replace(".md", "");
        if prefix.is_empty() {
            out.push(format!("[{name} \"{b}\"]({rel}#{anchor})"));
        } else {
            out.push(format!("`{prefix}{rel}` \"{b}\""));
        }
    }
    out.join("; ")
}

/// `os.path.basename` (Windows: either separator).
fn basename(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

fn after(t: &Task, ix: &HashMap<&str, &Task>) -> String {
    list(t, "depends")
        .into_iter()
        .filter_map(|d| ix.get(d))
        .filter(|d| !matches!(s(d, "lane"), "done" | "dropped"))
        .map(|d| s(d, "code"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn priority_lines(reg: &Registry) -> Vec<String> {
    let mut out = Vec::new();
    let ids = by_id(reg);
    for p in priorities(reg) {
        let mut members: Vec<&Task> = list(p, "tasks")
            .into_iter()
            .filter_map(|i| ids.get(i).copied())
            .collect();
        for lane in list(p, "lanes") {
            for t in by_lane(reg, lane) {
                if !members.iter().any(|m| std::ptr::eq(*m, t)) {
                    members.push(t);
                }
            }
        }
        let live: Vec<&Task> = members
            .iter()
            .copied()
            .filter(|t| !matches!(s(t, "lane"), "done" | "dropped"))
            .collect();
        let finished = members.iter().filter(|t| s(t, "lane") == "done").count();
        let by = p.get("by").map_or_else(|| "the user".to_owned(), super::py_str);
        let mut ruled = format!("{by}, {}", fs(p, "ruled"));
        if super::truthy(p.get("source")) {
            ruled += &format!("; {}", fs(p, "source"));
        }
        let mut line = format!(
            "{}. **{}** ({ruled}): {}",
            fs(p, "rank"),
            fs(p, "title"),
            if live.is_empty() {
                "nothing open".to_owned()
            } else {
                codes(&live)
            }
        );
        if finished > 0 {
            line += &format!(" (done: {finished})");
        }
        out.push(line + ".");
    }
    out
}

fn with_body(t: &Task, n: usize) -> String {
    let body = s(t, "body");
    if body.is_empty() {
        String::new()
    } else {
        format!(": {}", cell(&clip(body, n)))
    }
}

/// ROADMAP.md's generated part.
#[must_use]
pub fn roadmap(reg: &Registry, version: &str, root: &Path) -> String {
    let sections = bench_sections(root);
    let ix = by_id(reg);
    let n_open = reg.task.iter().filter(|t| OPEN.contains(&s(t, "lane"))).count();
    let mut o: Vec<String> = vec![
        BEGIN.to_owned(),
        String::new(),
        format!(
            "{} tasks in the registry, {n_open} open; the suite's version {version} (`VERSION`). Every task with its \
             full scope, decisions and links: `tasks/registry/` (`bc2tools tasks show <code>`); every \
             repository's tasks on one page: battlefield-opfor's `docs/tasks/TASKS.md`.",
            reg.task.len()
        ),
        String::new(),
        "## Priority order".to_owned(),
        String::new(),
        "The groups in the order the user ranked them, each with the ruling it comes from; a line lists the group's \
         open tasks in order (the queues below follow it)."
            .to_owned(),
        String::new(),
    ];
    o.extend(priority_lines(reg));
    o.extend(
        [
            "",
            "## In progress",
            "",
            "| Round | Branch | Repositories | What | Since |",
            "|---|---|---|---|---|",
        ]
        .map(String::from),
    );
    for t in by_lane(reg, "run") {
        let started = s(t, "started");
        o.push(format!(
            "| {} | {} | {} | {} | {} |",
            s(t, "code"),
            cell(s(t, "owner")),
            repos(t),
            cell(s(t, "title")),
            if started.is_empty() { s(t, "raised") } else { started }
        ));
    }
    o.extend(
        [
            "",
            "## Ready to merge",
            "",
            "| Round | Branch | Repositories | What | Merge after |",
            "|---|---|---|---|---|",
        ]
        .map(String::from),
    );
    for t in by_lane(reg, "merge") {
        o.push(format!(
            "| {} | {} | {} | {} | {} |",
            s(t, "code"),
            cell(s(t, "owner")),
            repos(t),
            cell(s(t, "title")),
            after(t, &ix)
        ));
    }
    for lane in ["next", "later"] {
        o.extend([
            String::new(),
            format!("## {}", lane_name(lane)),
            String::new(),
            "| Task | Repositories | What | After |".to_owned(),
            "|---|---|---|---|".to_owned(),
        ]);
        for t in by_lane(reg, lane) {
            if on_roadmap(t) {
                o.push(format!(
                    "| {} | {} | {}{} | {} |",
                    s(t, "code"),
                    repos(t),
                    cell(s(t, "title")),
                    with_body(t, 170),
                    after(t, &ix)
                ));
            }
        }
    }
    let mut bfo_only: Vec<&Task> = reg
        .task
        .iter()
        .filter(|t| OPEN.contains(&s(t, "lane")) && !on_roadmap(t))
        .collect();
    bfo_only.sort_by(|a, b| s(a, "code").cmp(s(b, "code")));
    o.extend([
        String::new(),
        "## battlefield-opfor's and Project OPFOR's own queue".to_owned(),
        String::new(),
        format!(
            "{} open tasks touch neither the suite nor xenolith; they are in battlefield-opfor's \
             `docs/tasks/TASKS.md`: {}.",
            bfo_only.len(),
            codes(&bfo_only)
        ),
    ]);
    o.extend(["", "## On hold", "", "| Task | Repositories | What |", "|---|---|---|"].map(String::from));
    for t in by_lane(reg, "hold") {
        if on_roadmap(t) {
            o.push(format!(
                "| {} | {} | {}{} |",
                s(t, "code"),
                repos(t),
                cell(s(t, "title")),
                with_body(t, 170)
            ));
        }
    }
    o.extend([
        String::new(),
        "## Done".to_owned(),
        String::new(),
        format!(
            "One line per round, most recent first: the date it was merged, the version that released it, its \
             evidence. The rows this section had until 2026-11-28 (each round's result in a sentence or a \
             paragraph) are in git history, in `{ARCHIVE}`; the commit messages and CHANGELOG.md have the rest."
        ),
        String::new(),
    ]);
    for t in by_lane(reg, "done") {
        if !on_roadmap(t) {
            continue;
        }
        let version = s(t, "version");
        let meta = format!(
            "{}{}",
            s(t, "done"),
            if version.is_empty() {
                String::new()
            } else {
                format!(", {version}")
            }
        );
        let ev = evidence(t, &sections, "");
        o.push(format!(
            "- **{}** ({meta}): {}{}",
            s(t, "code"),
            cell(s(t, "title")),
            if ev.is_empty() {
                String::new()
            } else {
                format!(". Evidence: {ev}")
            }
        ));
    }
    o.extend(["", "## Dropped and merged", ""].map(String::from));
    for t in by_lane(reg, "dropped") {
        if on_roadmap(t) {
            o.push(format!(
                "- **{}**: {} - {}",
                s(t, "code"),
                cell(s(t, "title")),
                dropped_why(t, &ix)
            ));
        }
    }
    o.extend([String::new(), END.to_owned()]);
    o.join("\n") + "\n"
}

fn dropped_why(t: &Task, ix: &HashMap<&str, &Task>) -> String {
    let merged = list(t, "merged_into");
    let reason = s(t, "reason");
    if !merged.is_empty() {
        let names: Vec<&str> = merged.iter().map(|m| ix.get(m).map_or(*m, |x| s(x, "code"))).collect();
        let why = format!("merged into {}", names.join(", "));
        return if reason.is_empty() {
            why
        } else {
            format!("{why} ({})", cell(reason))
        };
    }
    format!("dropped: {}", cell(reason))
}

/// ROADMAP.md with its generated part replaced by `body` (the markers before round TOOLS-RS1 found too).
///
/// # Errors
/// ROADMAP.md has no BEGIN / END GENERATED markers.
pub fn splice(text: &str, body: &str) -> Result<String, String> {
    let a = text.find(BEGIN).or_else(|| BEGIN_OLD.iter().find_map(|m| text.find(m)));
    let b = text.find(END);
    match (a, b) {
        (Some(a), Some(b)) if b >= a => {
            let rest = text.get(b + END.len()..).unwrap_or("");
            let mut chars = rest.chars();
            chars.next();
            Ok(format!("{}{body}{}", text.get(..a).unwrap_or(""), chars.as_str()))
        }
        _ => Err("ROADMAP.md has no BEGIN / END GENERATED markers".to_owned()),
    }
}

/// battlefield-opfor's `docs/tasks/TASKS.md`.
#[must_use]
pub fn tasks_md(reg: &Registry, version: &str, root: &Path) -> String {
    let sections = bench_sections(root);
    let ix = by_id(reg);
    let counts: Vec<String> = LANES
        .iter()
        .map(|(l, name)| format!("{name} {}", reg.task.iter().filter(|t| s(t, "lane") == *l).count()))
        .collect();
    let mut o: Vec<String> =
        vec![
        "# Tasks".to_owned(),
        String::new(),
        "**Generated** by the suite's `bc2tools tasks` from `<suite>/tasks/registry/`, the one task registry of \
         every repository (round TK0, 2026-11-28): do not edit this page, edit the registry and run `bc2tools tasks` \
         in the suite. The suite's `ROADMAP.md` is written from the same registry."
            .to_owned(),
        String::new(),
        format!("{} tasks; the suite at version {version}. Lanes: {}.", reg.task.len(), counts.join(", ")),
        String::new(),
        "- **Owner** is the round's branch (its worktree under `<rounds>/<round>/`).".to_owned(),
        "- **After** lists the open tasks it waits for.".to_owned(),
        "- A task's full scope, its decisions (who ruled, when, where) and its links: `bc2tools tasks show <code>`."
            .to_owned(),
        String::new(),
    ];
    for lane in OPEN {
        let ts = by_lane(reg, lane);
        o.extend([
            format!("## {} ({})", lane_name(lane), ts.len()),
            String::new(),
            "| Task | Repositories | Category | What | Owner / after | Links |".to_owned(),
            "|---|---|---|---|---|---|".to_owned(),
        ]);
        for t in ts {
            let what = cell(s(t, "title")) + &with_body(t, 220);
            let own: Vec<String> = [cell(s(t, "owner")), after(t, &ix)]
                .into_iter()
                .filter(|x| !x.is_empty())
                .collect();
            o.push(format!(
                "| {} | {} | {} | {what} | {} | {} |",
                s(t, "code"),
                repos(t),
                s(t, "category"),
                own.join(" / "),
                kb_links(t, &sections)
            ));
        }
        o.push(String::new());
    }
    let done = by_lane(reg, "done");
    o.extend([
        format!("## {} ({})", lane_name("done"), done.len()),
        String::new(),
        "Most recent first.".to_owned(),
        String::new(),
        "| Task | Done | Version | Repositories | What | Evidence |".to_owned(),
        "|---|---|---|---|---|---|".to_owned(),
    ]);
    for t in done {
        o.push(format!(
            "| {} | {} | {} | {} | {} | {} |",
            s(t, "code"),
            s(t, "done"),
            s(t, "version"),
            repos(t),
            cell(s(t, "title")),
            kb_links(t, &sections)
        ));
    }
    let dropped = by_lane(reg, "dropped");
    o.extend([
        String::new(),
        format!("## {} ({})", lane_name("dropped"), dropped.len()),
        String::new(),
        "| Task | Repositories | What | Why |".to_owned(),
        "|---|---|---|---|".to_owned(),
    ]);
    for t in dropped {
        o.push(format!(
            "| {} | {} | {} | {} |",
            s(t, "code"),
            repos(t),
            cell(s(t, "title")),
            dropped_why(t, &ix)
        ));
    }
    o.join("\n") + "\n"
}

fn kb_links(t: &Task, sections: &HashMap<String, (String, String)>) -> String {
    let mut out: Vec<String> = Vec::new();
    for k in list(t, "kb") {
        let path = k
            .strip_prefix("docs/")
            .map_or_else(|| format!("../../{k}"), str::to_owned);
        out.push(format!("[{}](../{path})", basename(k.split('#').next().unwrap_or(k))));
    }
    let ev = evidence(t, sections, "<suite>/");
    if !ev.is_empty() {
        out.push(ev);
    }
    out.join("; ")
}

/// A TOML value as JSON.
fn json_of(v: &Value) -> Json {
    match v {
        Value::String(x) => Json::s(x),
        Value::Integer(i) => Json::Int(*i),
        Value::Float(f) => Json::Float(*f),
        Value::Boolean(b) => Json::Bool(*b),
        Value::Datetime(d) => Json::Str(d.to_string()),
        Value::Array(a) => Json::Arr(a.iter().map(json_of).collect()),
        Value::Table(t) => Json::Obj(t.iter().map(|(k, x)| (k.clone(), json_of(x))).collect()),
    }
}

fn json_field(t: &Task, k: &str) -> Json {
    t.get(k).map_or_else(|| Json::s(""), json_of)
}

fn json_list(t: &Task, k: &str) -> Json {
    t.get(k).map_or_else(|| Json::Arr(Vec::new()), json_of)
}

/// `tasks/board.json`: the task board's data.
#[must_use]
pub fn board(reg: &Registry) -> String {
    let mut ts: Vec<&Task> = reg.task.iter().collect();
    ts.sort_by(|a, b| s(a, "id").cmp(s(b, "id")));
    let tasks: Vec<Json> = ts
        .into_iter()
        .map(|t| {
            let date = ["done", "started", "raised"]
                .iter()
                .map(|k| s(t, k))
                .find(|d| !d.is_empty())
                .unwrap_or("");
            let score = t
                .get("score")
                .filter(|v| super::truthy(Some(v)))
                .map_or(Json::Null, json_of);
            Json::Obj(vec![
                ("id".into(), json_field(t, "id")),
                ("lane".into(), json_field(t, "lane")),
                ("code".into(), json_field(t, "code")),
                ("title".into(), json_field(t, "title")),
                ("repo".into(), Json::Str(list(t, "repos").join(" · "))),
                ("category".into(), json_field(t, "category")),
                ("tags".into(), json_list(t, "tags")),
                ("note".into(), json_field(t, "body")),
                ("date".into(), Json::s(date)),
                ("version".into(), json_field(t, "version")),
                ("depends".into(), json_list(t, "depends")),
                (
                    "decided".into(),
                    Json::Bool(t.get("decisions").is_some_and(|d| !is_empty(d))),
                ),
                ("onRoadmap".into(), Json::Bool(on_roadmap(t))),
                ("score".into(), score),
                ("contention".into(), Json::Bool(false)),
            ])
        })
        .collect();
    let data = Json::Obj(vec![
        ("generator".into(), Json::s("bc2tools tasks")),
        ("registry".into(), Json::s("tasks/registry/")),
        (
            "lanes".into(),
            Json::Arr(
                LANES
                    .iter()
                    .map(|(k, v)| Json::Obj(vec![("id".into(), Json::s(k)), ("name".into(), Json::s(v))]))
                    .collect(),
            ),
        ),
        (
            "cats".into(),
            Json::Arr(
                reg.category
                    .iter()
                    .map(|c| {
                        Json::Obj(vec![
                            ("id".into(), json_field(c, "id")),
                            ("name".into(), json_field(c, "name")),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("tasks".into(), Json::Arr(tasks)),
    ]);
    dumps(&data, 0, false, true) + "\n"
}
