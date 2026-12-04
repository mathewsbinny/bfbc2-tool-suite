//! The editor's outliner against the Python Map Inspector (round G1's scene-model proof): for `SP_01`, `MP_005`,
//! `MP_009GR` and `ONS_MP_004`, the editor finds and loads the level itself (`levels::load_options`, `bc2_scene`) and
//! its outliner lists the same entities, in the same order, with the same categories (the inspector's layers),
//! teams and positions as the inspector listed them (recorded once by `record_inspector.py` into `tests/data`).
//! On the same load, the property tree and link view (round GR1, before the inspector was retired; `inspect_parity.rs`
//! until round TEST-PRUNE1 folded it in here, which read the same four levels again): for a sample of each level's
//! objects (of every type the first, middle and last, every 50th static group member, the most referencing and most
//! referenced), the editor's [`Inspection`](bc2_editor::inspect::Inspection) gives the same property tree as the
//! inspector's Selection panel walked it (names, nesting, child counts, references and the objects they lead to,
//! `dbx.value` texts), the same references (`Entity.refs`) and the same "referenced by" list (`Inspector.referrers`).
//! Those answers are kept as digests (`tests/data/inspector_props_*.json.gz`, recorded by GR1's
//! `record_inspector_props.py`): each list's length and the SHA-1 of its compact JSON (`json.dumps`, separators `,`
//! and `:`, `ensure_ascii=False`), which the test makes the same way from the editor's answers.
//! Then each level is drawn with a flag selected and the outline checked, as in the window.
//!
//! Skipped (with a note) when the game copy is not there or a level is not prepared; `BC2_EDITOR_SHOTS=<folder>`
//! saves a window screenshot of each level.
#![allow(
    clippy::many_single_char_names,
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::print_stdout,
    missing_docs
)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use bc2_editor::app::EditorApp;
use bc2_editor::headless::Headless;
use bc2_editor::inspect::{Inspection, Links, PropNode};
use bc2_editor::levels;
use bc2_editor::model::{self, Outliner};
use bc2_scene::scene::{self, Scene};
use serde_json::{Value, json};

const LEVELS: [&str; 4] = ["sp_01", "mp_005", "mp_009gr", "ons_mp_004"];

/// A recording of `tests/data` (`<name>.json.gz`).
fn recorded(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("data")
        .join(format!("{name}.json.gz"));
    let mut s = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(&path).unwrap())
        .read_to_string(&mut s)
        .unwrap();
    serde_json::from_str(&s).unwrap()
}

/// The inspector's rows of a property tree: `[name, "c", count, children]`, `[name, "r", ref, target]`,
/// `[name, "v", value]`.
fn rows(nodes: &[PropNode], links: &Links) -> Value {
    Value::Array(
        nodes
            .iter()
            .map(|n| match (&n.children, &n.reference) {
                (Some(c), _) => json!([n.name, "c", c.len(), rows(c, links)]),
                (None, Some(r)) => json!([n.name, "r", r, links.resolve(r)]),
                (None, None) => json!([n.name, "v", n.value]),
            })
            .collect(),
    )
}

fn digest(v: &Value, count: usize) -> Value {
    let text = serde_json::to_string(v).unwrap();
    json!([count, sha1_smol::Sha1::from(text.as_bytes()).digest().to_string()])
}

fn fields(nodes: &[PropNode]) -> usize {
    nodes.iter().map(|n| 1 + n.count()).sum()
}

/// Round GR1's check on a loaded level: the sampled objects' property trees, references and referrers as the Map
/// Inspector showed them (`inspector_props_<lv>`).
fn property_trees_and_links(lv: &str, s: &Scene) {
    let want = recorded(&format!("inspector_props_{lv}"));
    assert_eq!(want["level"].as_str().unwrap(), s.name, "{lv}");
    assert_eq!(want["entities"].as_u64().unwrap(), s.entities.len() as u64, "{lv}");
    let ins = Inspection::new(s, None, &BTreeSet::new());
    let (mut n_fields, mut n_refs, mut n_referrers) = (0, 0, 0);
    let sample = want["sample"].as_array().unwrap();
    for row in sample {
        let k = usize::try_from(row["index"].as_u64().unwrap()).unwrap();
        let e = &s.entities[k];
        assert_eq!(e.guid, row["guid"].as_str().unwrap(), "{lv}: guid of {k}");
        assert_eq!(e.type_name, row["type"].as_str().unwrap(), "{lv}: type of {k}");
        let tree = ins.tree(s, k).unwrap();
        let got = rows(&tree, &ins.links);
        assert_eq!(
            digest(&got, fields(&tree)),
            row["tree"],
            "{lv}: property tree of {} ({}): {got}",
            e.guid,
            e.short_type
        );
        let refs: Vec<Value> = ins.links.refs(k).iter().map(|r| json!([r.path, r.reference])).collect();
        assert_eq!(
            digest(&Value::Array(refs.clone()), refs.len()),
            row["refs"],
            "{lv}: references of {}",
            e.guid
        );
        let by: Vec<Value> = ins.links.referrers(k).iter().map(|(f, t)| json!([f, t])).collect();
        assert_eq!(
            digest(&Value::Array(by.clone()), by.len()),
            row["referrers"],
            "{lv}: referrers of {}",
            e.guid
        );
        n_fields += fields(&tree);
        n_refs += refs.len();
        n_referrers += by.len();
    }
    println!(
        "{lv}: {} objects' property trees ({n_fields} fields), references ({n_refs}) and referrers ({n_referrers}) as \
         the Map Inspector showed them; {} event connections",
        sample.len(),
        ins.links.events.len()
    );
}

/// Round BFO-DATA1: whether battlefield-opfor's stockmp module (its bots layer: `SoldierSpawnEntityData` and
/// `AreaOrderEntityData` added to every multiplayer level) overlays the level's bundle - then the level is not DICE's
/// as the inspector recorded it (`OPFOR_ROOT=<game install>` compares it).
fn bots_layer(root: &std::path::Path, lv: &str) -> bool {
    bc2_gamefs::game::resolve_bundle_ref(root, &format!("package:levels/{lv}/level-00.fbrb"))
        .is_some_and(|p| p.starts_with(root.join("modules").join("stockmp")))
}

/// Whether the level resolves from battlefield-opfor's onslaught module (the console Onslaught port, OR13). The
/// recorded `inspector_ons_mp_004` (7,100 entities) predates that build, which lists 6,575 in both battlefield-opfor
/// and OPFOR's copy; until the inspector is re-recorded on the current port (task INSP-ONS1), it is not compared.
fn onslaught_port(root: &std::path::Path, lv: &str) -> bool {
    bc2_gamefs::game::resolve_bundle_ref(root, &format!("package:levels/{lv}/level-00.fbrb"))
        .is_some_and(|p| p.starts_with(root.join("modules").join("onslaught")))
}

#[test]
fn outliner_lists_what_the_map_inspector_lists() {
    let _gate = crate::gate();
    let Ok(root) = levels::find_opfor(None) else {
        println!("skipped: no game copy");
        return;
    };
    let mut checked = 0;
    for lv in LEVELS {
        if bots_layer(&root, lv) {
            println!("skipped {lv}: battlefield-opfor's stockmp bots layer overlays it");
            continue;
        }
        if onslaught_port(&root, lv) {
            println!("skipped {lv}: the recording predates battlefield-opfor's Onslaught port (INSP-ONS1)");
            continue;
        }
        let found = match levels::load_options(&root, lv) {
            Ok(f) => f,
            Err(e) => {
                println!("skipped {lv}: {e}");
                continue;
            }
        };
        let s = scene::load(&found.options).unwrap();
        let o = Outliner::new(&s);
        let want = recorded(&format!("inspector_{lv}"));
        assert_eq!(want["level"].as_str().unwrap(), s.name, "{lv}");
        let rows = want["entities"].as_array().unwrap();
        // every entity once, in the inspector's order
        let mut entries: Vec<&model::Entry> = o.entries().collect();
        assert_eq!(entries.len(), rows.len(), "{lv}: entity count");
        entries.sort_by_key(|e| e.entity);
        let mut counts: BTreeMap<String, u64> = BTreeMap::new();
        for (e, row) in entries.iter().zip(rows) {
            let r = row.as_array().unwrap();
            let ent = &s.entities[e.entity];
            assert_eq!(e.entity as u64, r[0].as_u64().unwrap(), "{lv}: order");
            assert_eq!(ent.guid, r[1].as_str().unwrap(), "{lv}: guid of {}", e.entity);
            assert_eq!(e.category, r[2].as_str().unwrap(), "{lv}: category of {}", ent.guid);
            let layer = model::inspector_layer(ent);
            assert_eq!(layer, r[3].as_str().unwrap(), "{lv}: layer of {}", ent.guid);
            assert_eq!(e.team.map(u64::from), r[4].as_u64(), "{lv}: team of {}", ent.guid);
            match (e.position, r[5].as_array()) {
                (None, None) => {}
                (Some(p), Some(q)) => {
                    for (a, b) in p.iter().zip(q) {
                        // both are the stored single-precision transform, widened
                        let b = b.as_f64().unwrap();
                        assert_eq!(*a as f32, b as f32, "{lv}: position of {}", ent.guid);
                        assert_eq!(
                            f64::from(*a as f32),
                            *a,
                            "{lv}: position of {} is a stored single",
                            ent.guid
                        );
                    }
                }
                (a, b) => panic!("{lv}: position of {}: {a:?} vs {b:?}", ent.guid),
            }
            *counts.entry(layer).or_default() += 1;
        }
        // the inspector's layer counts, and the outliner's groups add up to them
        let want_counts: BTreeMap<String, u64> = want["counts"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_u64().unwrap()))
            .collect();
        assert_eq!(counts, want_counts, "{lv}: counts per layer");
        let group_total: usize = o.groups.iter().map(|g| g.entries.len()).sum();
        assert_eq!(group_total, rows.len());
        println!(
            "{lv}: {} entities, {} groups, as the Map Inspector lists them",
            rows.len(),
            o.groups.len()
        );
        property_trees_and_links(lv, &s);
        checked += 1;
    }
    println!("{checked} of {} levels compared with the Map Inspector", LEVELS.len());
}

#[test]
#[ignore = "game tier: four whole levels drawn; run_tests.py game runs it (tests/test_rust.py run --game)"]
fn each_level_draws_with_its_selection_outlined() {
    let _gate = crate::gate();
    if levels::find_opfor(None).is_err() {
        println!("skipped: no game copy");
        return;
    }
    let Ok(mut h) = Headless::new([1600, 950]) else {
        println!("skipped: no graphics adapter");
        return;
    };
    for lv in LEVELS {
        let mut app = EditorApp::new(None, None).unwrap();
        h.settle(&mut app, 2);
        if let Err(e) = app.open_level_blocking(&h.gpu, lv) {
            println!("skipped {lv}: {e}");
            continue;
        }
        // select the first flag (else the first spawn) and focus it, as F does
        let pick = {
            let v = app.view().unwrap();
            let by = |c: &str| {
                v.scene()
                    .entities
                    .iter()
                    .find(|e| e.category == c && e.position().is_some())
                    .map(|e| e.index)
            };
            by("capture point").or_else(|| by("soldier spawn")).unwrap()
        };
        let gpu = h.gpu.clone();
        app.select(&gpu, Some(pick));
        app.focus_selected();
        h.settle(&mut app, 12);
        // the selected entity's projected position is inside the view; a click there keeps it selected
        let at = app.project_entity(pick).expect("the selection is in view");
        h.click(&mut app, at);
        assert_eq!(app.view().unwrap().selected, Some(pick), "{lv}: clicking the selection");
        let img = h.image().unwrap();
        let sel = app.palette().selection;
        let rect = app.view().unwrap().view_rect().unwrap();
        let outline = (rect.top() as u32..rect.bottom() as u32)
            .flat_map(|y| (rect.left() as u32..rect.right() as u32).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let k = ((y * 1600 + x) * 4) as usize;
                img[k..k + 3] == [sel.r(), sel.g(), sel.b()]
            })
            .count();
        assert!(outline > 30, "{lv}: {outline} outline pixels");
        if let Some(dir) = std::env::var_os("BC2_EDITOR_SHOTS") {
            let p = std::path::Path::new(&dir).join(format!("window_{lv}_dark.png"));
            bc2_editor::render::write_png(&p, [1600, 950], &img).unwrap();
            println!("saved {}", p.display());
        }
        println!("{lv}: drawn, {outline} outline pixels around the selection");
    }
}
