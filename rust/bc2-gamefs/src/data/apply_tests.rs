//! `bfbc2 data apply` on temp trees with junctions: a whole plan, resume, refusals, interrupted moves, deletes that
//! never follow a link into a game copy.

#![allow(
    clippy::many_single_char_names,
    reason = "t the tree, r the registry, p the plan, f its file, o the options"
)]

use std::fs;
use std::path::{Path, PathBuf};

use super::apply::{self, Cut, Options};
use super::doctor;
use super::fsx;
use super::plan::{self, Op, Plan};
use super::registry::Registry;

struct Tree {
    d: PathBuf,
    projects: PathBuf,
    root: PathBuf,
}

impl Drop for Tree {
    fn drop(&mut self) {
        // links first, never followed
        let w = fsx::walk(&self.d, 0, &|_| false);
        for l in w.links {
            let _ = fsx::remove_link(&l.at);
        }
        let _ = fs::remove_dir_all(&self.d);
    }
}

fn put(p: &Path, data: &[u8]) {
    fs::create_dir_all(p.parent().unwrap_or(p)).ok();
    fs::write(p, data).ok();
}

fn tree(tag: &str) -> Tree {
    let d = std::env::temp_dir().join(format!("bc2-apply-{tag}-{}", std::process::id()));
    if d.exists() {
        let w = fsx::walk(&d, 0, &|_| false);
        for l in w.links {
            let _ = fsx::remove_link(&l.at);
        }
        let _ = fs::remove_dir_all(&d);
    }
    let projects = d.join("p");
    put(
        &projects.join("opfor").join("work").join("navsample").join("rec1.bin"),
        &[1u8; 300],
    );
    put(
        &projects
            .join("opfor")
            .join("work")
            .join("navsample")
            .join("sub")
            .join("rec2.bin"),
        &[2u8; 200],
    );
    put(
        &projects.join("opfor").join("work").join("console_deps").join("x.bin"),
        &[3u8; 50],
    );
    put(
        &projects.join("opfor").join("game").join("Package").join("a.fbrb"),
        &[4u8; 1000],
    );
    put(
        &projects
            .join("opfor")
            .join("game")
            .join("Dist")
            .join("win32")
            .join("b.fbrb"),
        &[5u8; 500],
    );
    put(&projects.join("opfor").join("game").join("BFBC2Game.exe"), b"MZ");
    let root = projects.join("_data");
    Tree { d, projects, root }
}

const REG: &str = r#"{"format":"bfbc2-data-registry/1","sets":[
    {"name":"nav","kind":"sources","path":"opfor/navsample","legacy":["{projects}/opfor/work/navsample"],"compat":"junction"},
    {"name":"w","kind":"work","path":"opfor","legacy":["{projects}/opfor/work"],"compat":"junction","scratch":["console_deps"],"wait_for":["OR15"]},
    {"name":"opfor-game","kind":"installs","legacy":["{projects}/opfor/game"],"move":false}]}"#;

fn reg(t: &Tree) -> Registry {
    Registry::from_text(REG, "t", &t.root, &t.projects).unwrap_or_else(|e| unreachable!("{e}"))
}

fn opts() -> Options {
    Options {
        skip_process_check: true,
        live_age: Some(std::time::Duration::ZERO),
        ..Options::default()
    }
}

fn make_plan(r: &Registry, t: &Tree) -> (Plan, PathBuf) {
    let o = plan::Options {
        doctor: doctor::Options {
            scan_projects: false,
            stale: std::time::Duration::ZERO,
            ..doctor::Options::default()
        },
    };
    let p = plan::compute(r, &o);
    let f = t.d.join("plan.json");
    p.save(&f).ok();
    (p, f)
}

fn junctions_work(t: &Tree) -> bool {
    let probe = t.d.join("probe");
    fs::create_dir_all(t.d.join("probe-target")).ok();
    let ok = fsx::make_junction(&probe, &t.d.join("probe-target")).is_ok();
    let _ = fsx::remove_link(&probe);
    ok
}

#[test]
fn a_whole_plan_runs_waits_for_its_rounds_and_resumes() {
    let t = tree("whole");
    if !junctions_work(&t) {
        if cfg!(windows) {
            unreachable!("mklink /J failed on Windows")
        }
        return;
    }
    let r = reg(&t);
    let (p, f) = make_plan(&r, &t);
    // the move of work\ waits for OR15: the run stops there, everything before it done
    let o1 = apply::run(&r, &p, &f, &opts()).unwrap_or_else(|e| unreachable!("{e}"));
    let (stop, why) = o1.refused.clone().unwrap_or_else(|| unreachable!("{o1:?}"));
    assert!(why.contains("OR15"), "{why}");
    assert!(
        p.steps
            .iter()
            .any(|s| s.id == stop && s.op == Op::Move && s.set.as_deref() == Some("w"))
    );
    let home = t.root.join("sources").join("opfor").join("navsample");
    assert!(home.join("sub").join("rec2.bin").is_file(), "navsample moved home");
    let old = t.projects.join("opfor").join("work").join("navsample");
    assert!(
        fsx::is_link(&old) && old.join("rec1.bin").is_file(),
        "its old path is a junction"
    );
    assert!(t.root.join("manifests").join("nav.json").is_file());
    // again with OR15 said finished: the earlier steps are not run twice, the rest is
    let mut o = opts();
    o.done_rounds.insert("OR15".into());
    let o2 = apply::run(&r, &p, &f, &o).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(o2.refused.is_none() && o2.failed.is_none(), "{o2:?}");
    assert_eq!(o2.already.len(), o1.done.len());
    let work = t.root.join("work").join("opfor");
    assert!(
        work.join("navsample").join("rec1.bin").is_file(),
        "the junction moved with work\\ and still leads home"
    );
    assert!(!work.join("console_deps").exists(), "stale scratch deleted");
    assert!(
        t.projects
            .join("opfor")
            .join("game")
            .join("Package")
            .join("a.fbrb")
            .is_file(),
        "the game copy untouched"
    );
    // a third run has nothing left
    let o3 = apply::run(&r, &p, &f, &o).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(o3.done.is_empty() && o3.already.len() == p.steps.len(), "{o3:?}");
}

#[test]
fn an_interrupted_move_resumes_either_side_of_the_rename() {
    for cut in [Cut::BeforeAct, Cut::AfterAct] {
        let t = tree(&format!("cut{cut:?}"));
        if !junctions_work(&t) {
            if cfg!(windows) {
                unreachable!("mklink /J failed on Windows")
            }
            return;
        }
        let r = reg(&t);
        let (p, f) = make_plan(&r, &t);
        let mv = p.steps.iter().find(|s| s.op == Op::Move).map_or_default(|s| s.id);
        let mut o = opts();
        o.cut = Some((mv, cut));
        assert!(apply::run(&r, &p, &f, &o).is_err());
        let home = t.root.join("sources").join("opfor").join("navsample");
        assert_eq!(home.is_dir(), cut == Cut::AfterAct);
        let o2 = apply::run(&r, &p, &f, &opts()).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(o2.recovered.iter().any(|(id, _)| *id == mv), "{o2:?}");
        assert!(home.join("rec1.bin").is_file());
        let events = apply::read_journal(&apply::journal_path(&f)).unwrap_or_default();
        assert_eq!(events.iter().filter(|e| e.step == mv && e.state == "done").count(), 1);
    }
}

#[test]
fn a_move_with_both_sides_present_is_refused_for_a_person_to_look_at() {
    let t = tree("both");
    if !junctions_work(&t) {
        if cfg!(windows) {
            unreachable!("mklink /J failed on Windows")
        }
        return;
    }
    let r = reg(&t);
    let (p, f) = make_plan(&r, &t);
    let mv = p.steps.iter().find(|s| s.op == Op::Move).map_or_default(|s| s.id);
    let mut o = opts();
    o.cut = Some((mv, Cut::BeforeAct));
    assert!(apply::run(&r, &p, &f, &o).is_err());
    fs::create_dir_all(t.root.join("sources").join("opfor").join("navsample")).ok();
    let o2 = apply::run(&r, &p, &f, &opts()).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(o2.refused.map(|x| x.0), Some(mv));
}

#[test]
fn live_paths_and_fresh_locks_are_refused() {
    let t = tree("live");
    if !junctions_work(&t) {
        if cfg!(windows) {
            unreachable!("mklink /J failed on Windows")
        }
        return;
    }
    let r = reg(&t);
    let (p, f) = make_plan(&r, &t);
    let mut o = opts();
    o.live.push(t.projects.join("opfor").join("work"));
    let out = apply::run(&r, &p, &f, &o).unwrap_or_else(|e| unreachable!("{e}"));
    let (id, why) = out.refused.unwrap_or_else(|| unreachable!());
    assert!(why.contains("live"), "{why}");
    assert!(
        p.steps
            .iter()
            .any(|s| s.id == id && matches!(s.op, Op::Manifest | Op::Move))
    );
    assert!(
        t.projects
            .join("opfor")
            .join("work")
            .join("navsample")
            .join("rec1.bin")
            .is_file()
    );
    // a fresh lock file inside the set
    put(
        &t.projects
            .join("opfor")
            .join("work")
            .join("navsample")
            .join("rebuild.lock"),
        b"{}",
    );
    let out = apply::run(&r, &p, &f, &opts()).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(out.refused.is_some_and(|(_, w)| w.contains("lock")));
}

#[test]
fn a_delete_removes_links_first_and_never_reaches_the_game() {
    let t = tree("delete");
    if !junctions_work(&t) {
        if cfg!(windows) {
            unreachable!("mklink /J failed on Windows")
        }
        return;
    }
    let scratch = t.projects.join("opfor").join("work").join("console_deps");
    let game = t.projects.join("opfor").join("game");
    fsx::make_junction(&scratch.join("s$lv"), &game).ok();
    let r = reg(&t);
    let (p, f) = make_plan(&r, &t);
    let del = p
        .steps
        .iter()
        .find(|s| s.op == Op::Delete)
        .cloned()
        .unwrap_or_else(|| unreachable!());
    let only = Plan {
        steps: vec![plan::Step { id: 1, ..del }],
        ..p
    };
    let out = apply::run(&r, &only, &f, &opts()).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(out.done, vec![1], "{out:?}");
    assert!(!scratch.exists());
    assert!(game.join("Package").join("a.fbrb").is_file() && game.join("Dist").join("win32").join("b.fbrb").is_file());
    let ev = apply::read_journal(&apply::journal_path(&f)).unwrap_or_default();
    assert!(ev.iter().any(|e| e.state == "unlinked" && e.detail.contains("s$lv")));
}

#[test]
fn the_doctor_finds_the_dangerous_link_and_the_duplicate_copy() {
    let t = tree("doctor");
    if !junctions_work(&t) {
        if cfg!(windows) {
            unreachable!("mklink /J failed on Windows")
        }
        return;
    }
    let game = t.projects.join("opfor").join("game");
    let copy = t.projects.join("_rounds").join("r1").join("opfor").join("game");
    put(&copy.join("database.dbmanifest"), b"x");
    for (rel, n) in [("Package/a.fbrb", 1000usize), ("Dist/win32/b.fbrb", 500)] {
        let b = fs::read(fsx::join_rel(&game, rel)).unwrap_or_default();
        assert_eq!(b.len(), n);
        put(&fsx::join_rel(&copy, rel), &b);
    }
    fs::create_dir_all(t.projects.join("_rounds").join("r1").join("scratch")).ok();
    fsx::make_junction(&t.projects.join("_rounds").join("r1").join("scratch").join("g"), &game).ok();
    let r = reg(&t);
    let o = doctor::Options {
        large: 1000,
        ..doctor::Options::default()
    };
    let rep = doctor::run(&r, super::registry::RootFrom::Given, &o);
    assert!(rep.links.iter().any(|l| l.dangerous), "{:?}", rep.links);
    let dup = rep
        .duplicates
        .iter()
        .find(|d| d.copy.ends_with("game") && d.same_files == 2);
    assert!(dup.is_some_and(|d| d.same_bytes == 1500), "{:?}", rep.duplicates);
    assert!(rep.problems.iter().any(|p| p.section == "duplicates"));
    assert!(
        rep.sets
            .iter()
            .any(|s| s.name == "nav" && s.at == super::registry::Where::Legacy)
    );
    let text = doctor::render(&rep);
    assert!(text.contains("dangerous") && text.contains("fix: "));
    // the plan unlinks the dangerous link (waiting for its round) and never deletes the game
    let pl = plan::compute(&r, &plan::Options { doctor: o });
    assert!(
        pl.steps
            .iter()
            .any(|s| s.op == Op::Unlink && s.wait_for == vec!["R1".to_string()])
    );
    assert!(
        !pl.steps
            .iter()
            .any(|s| s.op == Op::Delete && s.from.as_deref().is_some_and(|f| fsx::is_under(&game, f)))
    );
}
