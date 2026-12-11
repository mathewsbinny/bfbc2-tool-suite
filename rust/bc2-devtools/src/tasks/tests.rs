//! The registry tools on a synthetic registry, slot folder and git worktrees in a temp folder (the retired
//! `tests/test_tasks_harness.py`'s checks, and the generator's): nothing of the real registry, rounds folder or
//! repositories is read or written.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use toml::Value;

use super::ops::{self, now_s};
use super::*;

const REGISTRY: &str = r#"[meta]
schema = 1

[[category]]
id = "tooling"
name = "Tooling"
definition = "Tools."

[[priority]]
rank = 1
title = "First"
ruled = "2026-11-28"
tasks = ["b", "a"]

[[priority]]
rank = 2
title = "Second"
ruled = "2026-11-28"
lanes = ["next"]

[[task]]
id = "a"
code = "A"
title = "Needs a slot"
lane = "next"
repos = ["suite"]
category = "tooling"
needs_slot = true
est_h = 3.0

[[task]]
id = "b"
code = "B"
title = "No slot, scored"
lane = "next"
repos = ["suite"]
category = "tooling"
score = { d = 2, t = 2, h = 1.5 }

[[task]]
id = "c"
code = "C"
title = "Waits for D"
lane = "next"
repos = ["suite"]
category = "tooling"
depends = ["d"]

[[task]]
id = "d"
code = "D"
title = "Open dependency"
lane = "run"
repos = ["suite"]
category = "tooling"
agent_state = "running"
worktrees = ["{wt_old}", "{wt_new}"]
est_h = 2.0

[[task]]
id = "e"
code = "E"
title = "Running in a dead worktree"
lane = "run"
repos = ["suite"]
category = "tooling"
agent_state = "running"
worktrees = ["{wt_old}"]

[[task]]
id = "f"
code = "F"
title = "Blocked"
lane = "next"
repos = ["suite"]
category = "tooling"
agent_state = "blocked"

[[task]]
id = "g"
code = "G"
title = "Done earlier"
lane = "done"
repos = ["suite"]
category = "tooling"
done = "2026-11-01"
est_h = 4.0
actual_h = 6.0
tokens = 1000

[[task]]
id = "h"
code = "H"
title = "Depends on a done task"
lane = "next"
repos = ["suite"]
category = "tooling"
depends = ["g"]
"#;

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let n = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let p = std::env::temp_dir().join(format!("bc2-devtools-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn set_mtime(p: &Path, t: f64) {
    let mut o = std::fs::OpenOptions::new();
    o.write(true);
    #[cfg(windows)]
    {
        // FILE_FLAG_BACKUP_SEMANTICS: a folder can be opened to set its time
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(0x0200_0000);
    }
    let f = o.open(p).unwrap();
    f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs_f64(t))
        .unwrap();
}

fn git(path: &Path, args: &[&str], when: Option<f64>) {
    let mut c = Command::new("git");
    c.arg("-C").arg(path).args(args);
    for k in ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"] {
        c.env(k, "t");
    }
    for k in ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
        c.env(k, "t@t");
    }
    if let Some(w) = when {
        let d = format!("{} +0000", w as i64);
        c.env("GIT_COMMITTER_DATE", &d).env("GIT_AUTHOR_DATE", &d);
    }
    assert!(c.output().unwrap().status.success(), "git {args:?}");
}

fn make_repo(path: &Path, at: f64) {
    std::fs::create_dir_all(path).unwrap();
    git(path, &["init", "-q"], None);
    std::fs::write(path.join("f.txt"), "x").unwrap();
    git(path, &["add", "."], None);
    git(path, &["commit", "-q", "-m", "c"], Some(at));
    set_mtime(&path.join("f.txt"), at);
    set_mtime(&path.join(".git"), at);
}

fn harness(tmp: &Path, now: f64) -> Registry {
    let (old, new) = (tmp.join("wt_old"), tmp.join("wt_new"));
    make_repo(&old, now - 3.0 * 3600.0);
    make_repo(&new, now - 3.0 * 3600.0);
    std::fs::write(new.join("edit.txt"), "y").unwrap(); // an untracked file written just now
    let text = REGISTRY
        .replace("{wt_old}", &old.to_string_lossy().replace('\\', "/"))
        .replace("{wt_new}", &new.to_string_lossy().replace('\\', "/"));
    parse(&text).unwrap()
}

fn suite_files(root: &Path) -> Paths {
    std::fs::create_dir_all(root.join("tasks").join("changes")).unwrap();
    std::fs::write(root.join("CHANGELOG.md"), "# Changelog\n\n## [Unreleased]\n").unwrap();
    std::fs::write(root.join("VERSION"), "0.4.0\n").unwrap();
    Paths {
        suite: root.to_path_buf(),
        bfo: root.join("no-bfo"),
    }
}

fn names(out: &str) -> Vec<String> {
    out.lines()
        .skip(1)
        .filter(|l| !l.is_empty() && !l.starts_with("..."))
        .filter_map(|l| l.split_whitespace().next().map(str::to_owned))
        .collect()
}

#[test]
fn harness_next_stale_budget_merge() {
    let tmp = Tmp::new("harness");
    let now = now_s();
    let mut reg = harness(&tmp.0, now);
    let paths = suite_files(&tmp.0.join("suite"));

    // validation: the harness fields are accepted, then checked
    let bad = problems(&reg, &dump_shards(&reg), &paths);
    assert!(
        bad.iter().all(|p| p.contains("canonical") || p.contains("category")),
        "{bad:?}"
    );
    let mut broken = reg.clone();
    let t = &mut broken.task[0];
    t.insert("agent_state".into(), Value::String("sleeping".into()));
    t.insert("est_h".into(), Value::String("lots".into()));
    t.insert("tokens".into(), Value::Float(1.5));
    t.insert("needs_slot".into(), Value::String("yes".into()));
    let bad = problems(&broken, &dump_shards(&broken), &paths);
    for needle in ["agent_state", "est_h", "tokens", "needs_slot"] {
        assert!(
            bad.iter().any(|p| p.contains(needle)),
            "{needle} not validated: {bad:?}"
        );
    }

    // est_h defaults to score.h
    assert_eq!(est_h(find(&reg, "a").unwrap()), Some(3.0));
    assert_eq!(est_h(find(&reg, "b").unwrap()), Some(1.5));
    assert_eq!(est_h(find(&reg, "c").unwrap()), None);

    // next: priority order, depends done, not running or blocked, slots
    let rounds = tmp.0.join("rounds");
    let slots = rounds.join(".slots");
    std::fs::create_dir_all(&slots).unwrap();
    let mut out = String::new();
    assert_eq!(cmd_next(&reg, 5, &rounds, now, &mut out), 0);
    assert_eq!(names(&out), ["B", "A", "H"], "{out}");
    assert!(out.contains("2 of 2 free") && out.contains("build slot free"), "{out}");
    std::fs::write(slots.join("slot1"), "x1 2026-11-28T10:00:00").unwrap();
    std::fs::write(slots.join("slot2"), "x2 2026-11-28T10:00:00").unwrap();
    let mut out = String::new();
    cmd_next(&reg, 5, &rounds, now_s(), &mut out);
    assert_eq!(names(&out), ["B", "H"], "both slots held: {out}");
    set_mtime(&slots.join("slot2"), now - 2.0 * 3600.0); // older than 90 minutes: stale, so free
    let mut out = String::new();
    cmd_next(&reg, 5, &rounds, now_s(), &mut out);
    assert_eq!(names(&out), ["B", "A", "H"], "a stale slot: {out}");
    let mut out = String::new();
    cmd_next(&reg, 1, &rounds, now_s(), &mut out);
    assert_eq!(out.lines().count(), 3, "--top 1: {out}");

    // stale: D has a fresh file in wt_new, E only the old worktree
    let codes = |rows: Vec<(&Task, String)>| rows.iter().map(|(t, _)| s(t, "code").to_owned()).collect::<Vec<_>>();
    assert_eq!(codes(stale_rounds(&reg, 45.0, now_s())), ["E"]);
    assert_eq!(codes(stale_rounds(&reg, 45.0, now_s() + 3.0 * 3600.0)), ["D", "E"]);
    let mut out = String::new();
    assert_eq!(cmd_stale(&reg, 600.0, now_s(), &rounds, &[], &mut out), 0);
    assert!(
        !out.contains("no running round") && out.contains("orphan slot"),
        "{out}"
    );

    // orphaned slots and acquires: x1 names no task, d is running (live), e is quiet
    let procs = [(11, "D".to_owned()), (12, "E".to_owned()), (13, "ghost".to_owned())];
    let (sl, waiting) = orphan_slots(&reg, &rounds, 45.0, now_s(), &procs);
    assert!(
        sl.len() == 2 && sl[0].contains("slot1") && sl[0].contains("names no task"),
        "{sl:?}"
    );
    let pids: Vec<&str> = waiting.iter().map(|w| w.split(':').next().unwrap_or("")).collect();
    assert_eq!(pids, ["pid 12", "pid 13"]);
    let _ = acquire_processes();

    // budget
    let mut out = String::new();
    assert_eq!(cmd_budget(&reg, &mut out), 0);
    assert!(
        out.contains("Per priority group") && out.contains("Total") && out.contains("1.50x"),
        "{out}"
    );
    let all: Vec<&Task> = reg.task.iter().collect();
    let sums = budget_sums(&all);
    assert_eq!((sums.1, sums.2), (1.5 + 3.0 + 2.0 + 4.0, 6.0));

    // merge records actual_h and tokens
    let mut out = String::new();
    merge(
        &mut reg,
        "D",
        "2026-11-28",
        "",
        Some(2.5),
        Some(123_456),
        &paths,
        &mut out,
    )
    .unwrap();
    let t = find(&reg, "d").unwrap();
    assert_eq!(s(t, "lane"), "done");
    assert_eq!(t.get("actual_h"), Some(&Value::Float(2.5)));
    assert_eq!(t.get("tokens"), Some(&Value::Integer(123_456)));
    assert_eq!(s(t, "agent_state"), "done");
    let text = dump(&reg);
    assert!(text.contains("actual_h = 2.5") && text.contains("tokens = 123456"));
}

#[test]
fn canonical_form_and_checks() {
    let tmp = Tmp::new("canon");
    let paths = suite_files(&tmp.0);
    let reg = parse(&REGISTRY.replace("{wt_old}", "x").replace("{wt_new}", "y")).unwrap();
    let canon = dump(&reg);
    // canonical: the dump of the dump is the same text, and the check accepts it
    assert_eq!(dump(&parse(&canon).unwrap()), canon);
    assert!(canon.starts_with("[meta]\nschema = 1\n\n[[category]]\nid = \"tooling\""));
    assert!(canon.contains("score = { d = 2, t = 2, h = 1.5 }"));
    let shards = dump_shards(&reg);
    assert!(
        problems(&reg, &shards, &paths).is_empty(),
        "{:?}",
        problems(&reg, &shards, &paths)
    );
    // the causeway repository is a known one (round CW0's tasks)
    let cw = canon.replace(
        "title = \"Depends on a done task\"\nlane = \"next\"\nrepos = [\"suite\"]",
        "title = \"Depends on a done task\"\nlane = \"next\"\nrepos = [\"causeway\"]",
    );
    assert_ne!(cw, canon);
    let cw_reg = parse(&cw).unwrap();
    assert_eq!(problems(&cw_reg, &dump_shards(&cw_reg), &paths), Vec::<String>::new());
    // a hand edit out of order is not canonical
    let mut swapped = shards.clone();
    for (_, text) in &mut swapped {
        *text = text.replacen(
            "title = \"Needs a slot\"\nlane = \"next\"",
            "lane = \"next\"\ntitle = \"Needs a slot\"",
            1,
        );
    }
    let p = problems(&parse_shards(&swapped).unwrap(), &swapped, &paths);
    assert_eq!(
        p,
        ["tasks/registry/next.toml is not in its canonical form (run: bc2tools tasks --fmt)"]
    );
    // references, lanes, dates, duplicates, fragments
    let bad = canon
        .replace("depends = [\"d\"]", "depends = [\"zz\"]")
        .replace(
            "title = \"Running in a dead worktree\"\nlane = \"run\"",
            "title = \"Running in a dead worktree\"\nlane = \"nowhere\"",
        )
        .replace("done = \"2026-11-01\"", "done = \"1 Nov\"")
        .replace("code = \"H\"", "code = \"a\"");
    std::fs::write(paths.changes().join("g.md"), "### Added\n\n- x\n").unwrap();
    std::fs::write(paths.changes().join("nobody.md"), "x").unwrap();
    let bad_reg = parse(&bad).unwrap();
    let p = problems(&bad_reg, &dump_shards(&bad_reg), &paths);
    for want in [
        "task c: depends names 'zz', no task has that id",
        "task e: unknown lane 'nowhere'",
        "task g: done '1 Nov' is not YYYY-MM-DD",
        "task h: code or alias 'a' is also a's",
        "tasks/changes/g.md: task g is done but its fragment was not merged (bc2tools tasks merge)",
        "tasks/changes/nobody.md: no task has the id 'nobody'",
    ] {
        assert!(p.iter().any(|x| x == want), "missing {want:?} in {p:?}");
    }
}

#[test]
fn merge_fragment_and_cut() {
    let tmp = Tmp::new("merge");
    let paths = suite_files(&tmp.0);
    std::fs::write(
        paths.changelog(),
        "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- old fix\n\n## [0.4.0] - 2026-11-01\n\n- x\n",
    )
    .unwrap();
    std::fs::write(
        paths.changes().join("b.md"),
        "\n### Added\n\n- b's feature\n\n### Fixed\n\n- b's fix\n",
    )
    .unwrap();
    let mut reg = parse(&REGISTRY.replace("{wt_old}", "x").replace("{wt_new}", "y")).unwrap();
    let mut out = String::new();
    merge(&mut reg, "b", "2026-12-01", "", None, None, &paths, &mut out).unwrap();
    assert_eq!(
        out,
        "CHANGELOG.md: b.md added to Unreleased\nB: done 2026-12-01, version unreleased\n"
    );
    assert!(!paths.changes().join("b.md").exists());
    let cl = std::fs::read_to_string(paths.changelog()).unwrap();
    assert_eq!(
        cl,
        "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- old fix\n\n### Added\n\n- b's feature\n\n### Fixed\n\n- b's fix\n\n\
         ## [0.4.0] - 2026-11-01\n\n- x\n"
    );
    let t = find(&reg, "B").unwrap();
    assert_eq!((s(t, "started"), s(t, "done")), ("2026-12-01", "2026-12-01"));
    // no fragment: no CHANGELOG entry
    let mut out = String::new();
    merge(&mut reg, "h", "2026-12-02", "", None, None, &paths, &mut out).unwrap();
    assert!(
        out.starts_with("H: no tasks/changes/h.md, so no CHANGELOG entry"),
        "{out}"
    );
    // cut: one list per heading, Added first; VERSION and the released tasks' version
    let mut out = String::new();
    cut(&mut reg, "0.5.0", "2026-12-03", &paths, &mut out).unwrap();
    let cl = std::fs::read_to_string(paths.changelog()).unwrap();
    assert!(
        cl.contains(
            "## [Unreleased]\n\n## [0.5.0] - 2026-12-03\n\n### Added\n\n- b's feature\n\n### Fixed\n\n- old fix\n\n\n- b's fix\n\n## [0.4.0]"
        ),
        "{cl}"
    );
    assert_eq!(std::fs::read_to_string(paths.version()).unwrap(), "0.5.0\n");
    assert_eq!(s(find(&reg, "b").unwrap(), "version"), "0.5.0");
    assert_eq!(ops::next_minor("0.38.2"), "0.39.0");
    // an unknown code
    assert!(
        merge(
            &mut reg,
            "nope",
            "2026-12-03",
            "",
            None,
            None,
            &paths,
            &mut String::new()
        )
        .is_err()
    );
}

#[test]
fn generated_files() {
    let tmp = Tmp::new("gen");
    let paths = suite_files(&tmp.0);
    std::fs::create_dir_all(tmp.0.join("rust")).unwrap();
    std::fs::write(
        tmp.0.join("rust").join("BENCHMARKS.md"),
        "# B\n\n## G: the round `g`\n\n```\n## X: in a fence\n```\n\n## G: again\n",
    )
    .unwrap();
    let text = REGISTRY.replace("{wt_old}", "x").replace("{wt_new}", "y").replace(
        "tokens = 1000",
        "tokens = 1000\nbenchmarks = [\"G\"]\nkb = [\"docs/a/b.md#s\"]",
    );
    let reg = parse(&text).unwrap();
    let road = roadmap(&reg, "0.4.0", &paths.suite);
    assert!(road.starts_with(&format!(
        "{BEGIN}\n\n8 tasks in the registry, 7 open; the suite's version 0.4.0"
    )));
    assert!(
        road.contains("1. **First** (the user, 2026-11-28): `B`, `A`."),
        "{road}"
    );
    assert!(
        road.contains("2. **Second** (the user, 2026-11-28): `B`, `A`, `C`, `F`, `H`."),
        "{road}"
    );
    assert!(
        road.contains(
            "- **G** (2026-11-01): Done earlier. Evidence: [BENCHMARKS \"G\"](rust/BENCHMARKS.md#g-the-round-g)"
        ),
        "{road}"
    );
    assert!(road.ends_with(&format!("\n{END}\n")));
    for old in BEGIN_OLD {
        let spliced = splice(&format!("# R\n\n{old}\nold\n{END}\ntail\n"), &road).unwrap();
        assert_eq!(spliced, format!("# R\n\n{road}tail\n"));
    }
    assert!(BEGIN.contains("tasks/registry/:"));
    assert!(splice("no markers", &road).is_err());
    let md = tasks_md(&reg, "0.4.0", &paths.suite);
    assert!(
        md.contains(
            "| G | 2026-11-01 |  | suite | Done earlier | [b.md](../a/b.md#s); `<suite>/rust/BENCHMARKS.md` \"G\" |"
        ),
        "{md}"
    );
    assert!(
        md.contains("Lanes: In progress 2, Ready to merge 0, Queued next 5,"),
        "{md}"
    );
    let b = board(&reg);
    assert!(b.starts_with(
        "{\n\"cats\": [\n{\n\"id\": \"tooling\",\n\"name\": \"Tooling\"\n}\n],\n\"generator\": \"bc2tools tasks\""
    ));
    assert!(b.contains("\"score\": {\n\"d\": 2,\n\"h\": 1.5,\n\"t\": 2\n},"), "{b}");
    assert!(b.contains("\"score\": null,"));
    assert!(b.ends_with("}\n"));
    // show: every non-empty field; a missing score shows as {}
    let shown = show(find(&reg, "c").unwrap());
    assert_eq!(
        shown,
        "id: c\ncode: C\ntitle: Waits for D\nlane: next\nrepos: suite\ncategory: tooling\ndepends: d\nscore: {}"
    );
    // the slug of a heading as GitHub makes it
    assert_eq!(
        render::slug("TOOLS-RS1: the `bc2tools` [port](x.md), 2026"),
        "tools-rs1-the-bc2tools-port-2026"
    );
    assert_eq!(render::clip("a b c d e f", 8), "a b ...");
}

#[test]
fn cli_writes_and_checks() {
    let tmp = Tmp::new("cli");
    let paths = suite_files(&tmp.0);
    // the whole registry by hand in one shard: not canonical, and --fmt splits it into its lanes' files
    std::fs::create_dir_all(paths.registry()).unwrap();
    std::fs::write(
        paths.shard("meta"),
        REGISTRY.replace("{wt_old}", "x").replace("{wt_new}", "y"),
    )
    .unwrap();
    std::fs::write(paths.roadmap(), format!("# Roadmap\n\n{}\n{END}\n", BEGIN_OLD[1])).unwrap();
    let bfo = tmp.0.join("bfo");
    std::fs::create_dir_all(bfo.join("docs").join("tasks")).unwrap();
    let args = |a: &[&str]| -> Vec<String> {
        a.iter()
            .map(|x| (*x).to_owned())
            .chain(["--bfo".to_owned(), bfo.to_string_lossy().into_owned()])
            .collect()
    };
    // not canonical (worktrees belongs before agent_state): the generator refuses until --fmt
    let o = cli::run(&args(&[]), &tmp.0, "2026-12-03");
    assert_eq!(o.code, 1, "{}{}", o.stdout, o.stderr);
    assert!(
        o.stdout
            .starts_with("FAIL tasks/registry/meta.toml is not in its canonical form"),
        "{}",
        o.stdout
    );
    let o = cli::run(&args(&["--fmt"]), &tmp.0, "2026-12-03");
    assert_eq!(o.stdout, "tasks/registry: canonical form written\n");
    assert_eq!(shard_names(&paths), ["done", "meta", "next", "run"]);
    let o = cli::run(&args(&["--check"]), &tmp.0, "2026-12-03");
    assert_eq!(o.code, 1, "{}", o.stdout);
    assert!(
        o.stdout.contains("ROADMAP.md: stale (run: bc2tools tasks)"),
        "{}",
        o.stdout
    );
    assert!(o.stdout.contains("TASKS.md is behind the registry"), "{}", o.stdout);
    let o = cli::run(&args(&[]), &tmp.0, "2026-12-03");
    assert_eq!(o.code, 0, "{}", o.stdout);
    assert!(
        o.stdout.contains("wrote ") && o.stdout.contains("TASKS.md"),
        "{}",
        o.stdout
    );
    let o = cli::run(&args(&["--check", "--strict-bfo"]), &tmp.0, "2026-12-03");
    assert_eq!(
        (o.code, o.stdout.as_str()),
        (0, "ok   tasks: 8 tasks valid, the generated files current\n")
    );
    let o = cli::run(&args(&["show", "nope"]), &tmp.0, "2026-12-03");
    assert_eq!((o.code, o.stdout.as_str()), (1, "no task ['nope']\n"));
    let o = cli::run(&args(&["merge", "H"]), &tmp.0, "2026-12-03");
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(o.stdout.contains("H: done 2026-12-03"), "{}", o.stdout);
    let reg = parse_shards(&read_shards(&paths.registry()).unwrap()).unwrap();
    assert_eq!(s(find(&reg, "h").unwrap(), "lane"), "done");
    // the merge moved h from next.toml to done.toml
    let read = |n: &str| std::fs::read_to_string(paths.shard(n)).unwrap();
    assert!(read("done").contains("id = \"h\"") && !read("next").contains("id = \"h\""));
    let o = cli::run(&args(&["--check", "--strict-bfo"]), &tmp.0, "2026-12-03");
    assert_eq!(o.code, 0, "the merge regenerated everything: {}", o.stdout);
    let o = cli::run(&args(&["bogus"]), &tmp.0, "2026-12-03");
    assert_eq!(o.code, 2);
}

fn shard_names(paths: &Paths) -> Vec<String> {
    read_shards(&paths.registry())
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect()
}

#[test]
fn shards_by_lane() {
    let tmp = Tmp::new("shards");
    let paths = suite_files(&tmp.0);
    let mut reg = parse(&REGISTRY.replace("{wt_old}", "x").replace("{wt_new}", "y")).unwrap();
    let shards = dump_shards(&reg);
    // meta first, then the lanes with tasks in LANES' order; the shards hold exactly dump's tables
    let names: Vec<&str> = shards.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["meta", "run", "next", "done"]);
    assert!(shards[0].1.starts_with("[meta]") && !shards[0].1.contains("[[task]]"));
    assert!(shards[1].1.starts_with("[[task]]\nid = \"d\""), "{}", shards[1].1);
    let joined: Vec<&str> = shards.iter().map(|(_, t)| t.as_str()).collect();
    let mut one = joined.join("\n").lines().map(str::to_owned).collect::<Vec<_>>();
    let mut all = dump(&reg).lines().map(str::to_owned).collect::<Vec<_>>();
    one.sort();
    all.sort();
    assert_eq!(one, all);
    // the round trip: read back, the same registry, the tasks by id
    write_shards(&paths.registry(), &shards).unwrap();
    let back = parse_shards(&read_shards(&paths.registry()).unwrap()).unwrap();
    assert_eq!(dump(&back), dump(&reg));
    assert_eq!(
        problems(&back, &read_shards(&paths.registry()).unwrap(), &paths),
        Vec::<String>::new()
    );
    // a task moved to another lane moves to that lane's file; a lane left empty loses its file
    for t in &mut reg.task {
        if s(t, "lane") == "done" {
            t.insert("lane".into(), Value::String("dropped".into()));
            t.remove("done");
            t.insert("reason".into(), Value::String("a test".into()));
        }
    }
    write_shards(&paths.registry(), &dump_shards(&reg)).unwrap();
    assert_eq!(shard_names(&paths), ["dropped", "meta", "next", "run"]);
    // a hand edit of a lane without moving the task: both files are out of their canonical form
    let next = std::fs::read_to_string(paths.shard("next")).unwrap();
    std::fs::write(
        paths.shard("next"),
        next.replacen("lane = \"next\"", "lane = \"hold\"", 1),
    )
    .unwrap();
    let sh = read_shards(&paths.registry()).unwrap();
    let p = problems(&parse_shards(&sh).unwrap(), &sh, &paths);
    assert_eq!(
        p,
        [
            "tasks/registry/next.toml is not in its canonical form (run: bc2tools tasks --fmt)",
            "tasks/registry/hold.toml is missing (run: bc2tools tasks --fmt)",
        ]
    );
    // a stray file, the retired single file, and a shard at the size limit
    std::fs::write(paths.registry().join("stray.toml"), "").unwrap();
    std::fs::write(paths.legacy_registry(), "").unwrap();
    let mut big = parse_shards(&read_shards(&paths.registry()).unwrap()).unwrap();
    big.task[0].insert("body".into(), Value::String("x".repeat(SHARD_LIMIT)));
    let sh = read_shards(&paths.registry()).unwrap();
    let p = problems(&big, &sh, &paths);
    let lane = shard_of(&big.task[0]);
    for want in [
        "tasks/registry/stray.toml holds no lane's tasks (run: bc2tools tasks --fmt)".to_owned(),
        "tasks/registry.toml: the registry is split into tasks/registry/<lane>.toml; move its tasks there and delete it"
            .to_owned(),
        format!("tasks/registry/{lane}.toml: "),
    ] {
        assert!(p.iter().any(|x| x.starts_with(&want)), "missing {want:?} in {p:?}");
    }
    assert!(
        p.iter()
            .any(|x| x.ends_with("at or over the 1000000-byte limit of a pushed file")),
        "{p:?}"
    );
    // a task of no known lane has a file of its own, and --check names its lane
    let mut odd = reg.clone();
    odd.task[0].insert("lane".into(), Value::String("nowhere".into()));
    assert!(dump_shards(&odd).iter().any(|(n, _)| n == UNKNOWN_SHARD));
}
