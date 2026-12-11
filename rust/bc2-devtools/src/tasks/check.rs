//! `--check`'s registry validation (`problems`).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use toml::Value;

use super::render::{bench_sections, changelog_versions};
use super::{
    AGENT_STATES, CATEGORY_KEYS, LANES, Paths, REPOS, REQUIRED, Registry, SHARD_LIMIT, Shards, TASK_KEYS, dump_shards,
    field, list, py_repr, s, truthy,
};
use crate::text::{read_text, repr};

#[allow(clippy::expect_used, reason = "constant patterns")]
static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9.+-]*$").expect("pattern"));
#[allow(clippy::expect_used, reason = "constant patterns")]
pub(super) static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").expect("pattern"));
#[allow(clippy::expect_used, reason = "constant patterns")]
static SEMVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+\.\d+\.\d+$").expect("pattern"));

fn is_num(v: &Value) -> bool {
    matches!(v, Value::Integer(_) | Value::Float(_))
}

fn lane_known(l: &str) -> bool {
    LANES.iter().any(|(k, _)| *k == l)
}

/// The registry's files against their canonical form (`shards` as read; [`dump_shards`]), the size limit and the
/// retired single file.
fn layout_problems(reg: &Registry, shards: &Shards, paths: &Paths, out: &mut Vec<String>) {
    let canon = dump_shards(reg);
    for (name, text) in &canon {
        match shards.iter().find(|(n, _)| n == name) {
            None => out.push(format!(
                "tasks/registry/{name}.toml is missing (run: bc2tools tasks --fmt)"
            )),
            Some((_, have)) if have != text => out.push(format!(
                "tasks/registry/{name}.toml is not in its canonical form (run: bc2tools tasks --fmt)"
            )),
            Some(_) => {}
        }
        if text.len() >= SHARD_LIMIT {
            out.push(format!(
                "tasks/registry/{name}.toml: {} bytes, at or over the {SHARD_LIMIT}-byte limit of a pushed file",
                text.len()
            ));
        }
    }
    for (name, _) in shards {
        if !canon.iter().any(|(n, _)| n == name) {
            out.push(format!(
                "tasks/registry/{name}.toml holds no lane's tasks (run: bc2tools tasks --fmt)"
            ));
        }
    }
    if paths.legacy_registry().exists() {
        out.push(
            "tasks/registry.toml: the registry is split into tasks/registry/<lane>.toml; move its tasks there and \
             delete it"
                .to_owned(),
        );
    }
}

/// Every problem of the registry (`shards` are its files as read, compared with their canonical form).
#[must_use]
#[allow(
    clippy::too_many_lines,
    reason = "one check after another, as the Python's problems()"
)]
pub fn problems(reg: &Registry, shards: &Shards, paths: &Paths) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    layout_problems(reg, shards, paths, &mut out);
    let cats: Vec<&str> = reg.category.iter().map(|c| s(c, "id")).collect();
    if cats.iter().collect::<HashSet<_>>().len() != cats.len() {
        out.push("a category id is used twice".to_owned());
    }
    for c in &reg.category {
        for k in CATEGORY_KEYS {
            if !truthy(c.get(k)) {
                let id = c.get("id").map_or_else(|| "?".to_owned(), super::py_str);
                out.push(format!("category {id}: no {k}"));
            }
        }
    }
    let mut ids: HashSet<&str> = HashSet::new();
    let mut names: HashMap<String, &str> = HashMap::new();
    for t in &reg.task {
        let tid = s(t, "id");
        let where_ = format!("task {}", if tid.is_empty() { s(t, "code") } else { tid });
        for k in REQUIRED {
            if !truthy(t.get(k)) {
                out.push(format!("{where_}: no {k}"));
            }
        }
        for k in t.keys() {
            if !TASK_KEYS.contains(&k.as_str()) {
                out.push(format!("{where_}: unknown field {}", repr(k)));
            }
        }
        if ids.contains(tid) {
            out.push(format!("{where_}: duplicate id"));
        }
        ids.insert(tid);
        if !ID.is_match(tid) {
            out.push(format!("{where_}: the id is not lower case letters, digits and . + -"));
        }
        let mut all_names = vec![s(t, "code")];
        all_names.extend(list(t, "aliases"));
        for name in all_names {
            let key = name.to_lowercase();
            if let Some(owner) = names.get(&key)
                && *owner != tid
            {
                out.push(format!("{where_}: code or alias {} is also {owner}'s", repr(name)));
            }
            names.insert(key, tid);
        }
        let lane = s(t, "lane");
        if !lane_known(lane) {
            out.push(format!(
                "{where_}: unknown lane {}",
                t.get("lane").map_or_else(|| repr(""), py_repr)
            ));
        }
        if !cats.contains(&s(t, "category")) {
            let c = t.get("category").map_or_else(|| repr(""), py_repr);
            out.push(format!("{where_}: unknown category {c}"));
        }
        for r in list(t, "repos") {
            if !REPOS.contains(&r) {
                out.push(format!("{where_}: unknown repository {}", repr(r)));
            }
        }
        for k in ["raised", "started", "done"] {
            let v = s(t, k);
            if !v.is_empty() && !DATE.is_match(v) {
                out.push(format!("{where_}: {k} {} is not YYYY-MM-DD", repr(v)));
            }
        }
        let done = s(t, "done");
        if lane == "done" && done.is_empty() {
            out.push(format!("{where_}: done with no done date"));
        }
        if lane != "done" && !done.is_empty() {
            out.push(format!("{where_}: a done date but lane {lane}"));
        }
        let merged = list(t, "merged_into");
        if lane == "dropped" && !(truthy(t.get("reason")) || !merged.is_empty()) {
            out.push(format!(
                "{where_}: dropped with no reason and nothing it was merged into"
            ));
        }
        if !merged.is_empty() && lane != "dropped" {
            out.push(format!(
                "{where_}: merged_into but lane {lane} (a merged task is dropped)"
            ));
        }
        let version = s(t, "version");
        if !version.is_empty() && version != "unreleased" && !SEMVER.is_match(version) {
            out.push(format!(
                "{where_}: version {} is not X.Y.Z or \"unreleased\"",
                repr(version)
            ));
        }
        if !version.is_empty() && lane != "done" {
            out.push(format!(
                "{where_}: a version but lane {lane} (versions are assigned at the merge)"
            ));
        }
        if let Some(sc) = t.get("score")
            && truthy(Some(sc))
        {
            let ok = sc.as_table().is_some_and(|sc| {
                let keys: HashSet<&str> = sc.keys().map(String::as_str).collect();
                keys == HashSet::from(["d", "t", "h"])
                    && sc.values().all(|x| is_num(x) || matches!(x, Value::Boolean(_)))
            });
            if !ok {
                out.push(format!(
                    "{where_}: score is not {{ d = <1-5>, t = <1-5>, h = <agent-hours> }}"
                ));
            }
        }
        if let Some(v) = field(t, "needs_slot") {
            let ok = match v {
                Value::Boolean(_) => true,
                Value::Integer(i) => *i == 0 || *i == 1,
                Value::Float(f) => *f == 0.0 || *f == 1.0,
                _ => false,
            };
            if !ok {
                out.push(format!("{where_}: needs_slot is not true or false"));
            }
        }
        for k in ["est_h", "actual_h"] {
            if let Some(v) = field(t, k) {
                let ok = match v {
                    Value::Integer(i) => *i >= 0,
                    Value::Float(f) => *f >= 0.0 || f.is_nan(),
                    _ => false,
                };
                if !ok {
                    out.push(format!("{where_}: {k} is not a number of hours"));
                }
            }
        }
        if let Some(v) = field(t, "tokens")
            && !matches!(v, Value::Integer(i) if *i >= 0)
        {
            out.push(format!("{where_}: tokens is not a whole number"));
        }
        if let Some(v) = field(t, "agent_state")
            && !v.as_str().is_some_and(|a| AGENT_STATES.contains(&a))
        {
            out.push(format!(
                "{where_}: unknown agent_state {} (one of {})",
                py_repr(v),
                AGENT_STATES.join(", ")
            ));
        }
        if let Some(Value::Array(ws)) = t.get("worktrees")
            && !ws.iter().all(|w| w.as_str().is_some_and(|w| !w.is_empty()))
        {
            out.push(format!("{where_}: worktrees are not paths"));
        }
        if s(t, "agent_state") == "running" && (lane == "done" || lane == "dropped") {
            out.push(format!("{where_}: agent_state running but lane {lane}"));
        }
        for d in t
            .get("decisions")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let Some(d) = d.as_table() else { continue };
            for k in ["date", "by", "source", "choice"] {
                if !truthy(d.get(k)) {
                    out.push(format!("{where_}: a decision with no {k}"));
                }
            }
            if let Some(date) = d.get("date").and_then(Value::as_str)
                && !date.is_empty()
                && !DATE.is_match(date)
            {
                out.push(format!("{where_}: decision date {} is not YYYY-MM-DD", repr(date)));
            }
        }
    }
    for t in &reg.task {
        let id = s(t, "id");
        let where_ = format!("task {id}");
        for k in ["depends", "merged_into"] {
            for r in list(t, k) {
                if !ids.contains(r) {
                    out.push(format!("{where_}: {k} names {}, no task has that id", repr(r)));
                } else if r == id {
                    out.push(format!("{where_}: {k} names itself"));
                }
            }
        }
        let parent = s(t, "parent");
        if !parent.is_empty() && !ids.contains(parent) {
            out.push(format!("{where_}: parent {} is no task id", repr(parent)));
        }
    }
    for p in &reg.priority {
        let rank = p.get("rank").map_or_else(|| "None".to_owned(), super::py_str);
        for r in list(p, "tasks") {
            if !ids.contains(r) {
                out.push(format!("priority {rank}: names {}, no task has that id", repr(r)));
            }
        }
        for l in list(p, "lanes") {
            if !lane_known(l) {
                out.push(format!("priority {rank}: unknown lane {}", repr(l)));
            }
        }
    }
    let sections = bench_sections(&paths.suite);
    for t in &reg.task {
        for b in list(t, "benchmarks") {
            if !sections.contains_key(b) {
                out.push(format!(
                    "task {}: benchmarks names section {}, which neither BENCHMARKS file has",
                    s(t, "id"),
                    repr(b)
                ));
            }
        }
    }
    let versions = changelog_versions(&read_text(&paths.changelog()).unwrap_or_default());
    for t in &reg.task {
        let v = s(t, "version");
        let heading = if v == "unreleased" { "Unreleased" } else { v };
        if !v.is_empty() && !versions.contains(heading) {
            out.push(format!(
                "task {}: version {v} has no heading in CHANGELOG.md",
                s(t, "id")
            ));
        }
    }
    if paths.bfo.is_dir() {
        for t in &reg.task {
            for k in list(t, "kb") {
                let file = k.split('#').next().unwrap_or(k);
                if !paths.bfo.join(file).exists() {
                    out.push(format!(
                        "task {}: kb names {}, missing in {}",
                        s(t, "id"),
                        repr(k),
                        paths.bfo.display()
                    ));
                }
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(paths.changes()) {
        let mut files: Vec<String> = rd
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        for f in files {
            let Some(id) = f.strip_suffix(".md") else { continue };
            if f == "README.md" {
                continue;
            }
            match reg.task.iter().find(|t| s(t, "id") == id) {
                None => out.push(format!("tasks/changes/{f}: no task has the id {}", repr(id))),
                Some(t) if matches!(s(t, "lane"), "done" | "dropped") => out.push(format!(
                    "tasks/changes/{f}: task {id} is {} but its fragment was not merged (bc2tools tasks merge)",
                    s(t, "lane")
                )),
                Some(_) => {}
            }
        }
    }
    out
}
