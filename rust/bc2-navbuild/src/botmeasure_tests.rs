#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::float_cmp)]

use super::*;

fn loaded(cut: bool) -> NavData {
    let dir = std::env::temp_dir().join(format!("bc2-botmeasure-{}-{cut}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("pathdata.hpd");
    std::fs::write(&p, synthetic::pathdata(cut).unwrap()).unwrap();
    let nav = navdata::load(&p, None).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    nav
}

fn points() -> Points {
    points_from_config(&synthetic::config(), "config.json").unwrap()
}

// spec: BOTM-PTS-2, BOTM-PTS-3
#[test]
fn config_points_and_pairs() {
    let p = points();
    assert_eq!(p.spawns.len(), 3);
    // the defender's order on the same M-COM and stage is the same objective
    assert_eq!(p.objectives.len(), 3);
    assert_eq!(
        p.objectives
            .iter()
            .map(|o| (o.key.as_str(), o.stage))
            .collect::<Vec<_>>(),
        vec![("mcom_a", Some(0)), ("mcom_b", Some(1)), ("mcom_c", Some(1))]
    );
    // the staged spawn only with its stage's objective; the others with every objective
    assert_eq!(p.pairs(), vec![(0, 0), (1, 0), (1, 1), (1, 2), (2, 0), (2, 1), (2, 2)]);
    assert_eq!(p.advances(), vec![(0, 1), (0, 2)]);
    assert!(points_from_config(&serde_json::json!({"spawners": []}), "x").is_err());
    assert!(points_from_config(&serde_json::json!({"spawners": [{"pos": [1, 2]}], "orders": []}), "x").is_err());
}

fn instance(guid: &str, typ: &str, body: &str, pos: [f64; 3]) -> String {
    format!(
        "<instance guid=\"{guid}\" type=\"{typ}\"><complex name=\"Transform\">1/0/0/0/0/1/0/0/0/0/1/0/{}/{}/{}/1</complex>{body}</instance>\n",
        pos[0], pos[1], pos[2]
    )
}

// spec: BOTM-PTS-1
#[test]
fn level_xml_points() {
    let conquest = [
        instance("AAAAAAAA-1", "Game.AlternateSpawnEntityData", "", [1.0, 2.0, 3.0]),
        // at the origin: a template, not placed
        instance("BBBBBBBB-1", "Game.AlternateSpawnEntityData", "", [0.0, 0.0, 0.0]),
        instance(
            "CCCCCCCC-1",
            "Game.CapturePointEntityData",
            "<field name=\"Name\">A</field>",
            [5.0, 0.0, 5.0],
        ),
        instance(
            "DDDDDDDD-1",
            "Game.CapturePointEntityData",
            "<field name=\"UnableToChangeTeam\">true</field><field name=\"Name\">Base</field>",
            [9.0, 0.0, 9.0],
        ),
        instance(
            "EEEEEEEE-1",
            "Game.CapturePointEntityData",
            "<field name=\"Name\"></field>",
            [7.0, 0.0, 7.0],
        ),
        instance("FFFFFFFF-1", "Entity.StaticModelEntityData", "", [4.0, 0.0, 4.0]),
    ]
    .concat();
    let p = points_from_level_xml(&conquest, "mp_x.xml");
    assert_eq!(p.spawns.len(), 1);
    assert_eq!(p.spawns[0].id, "AAAAAAAA");
    assert_eq!(p.spawns[0].pos, [1.0, 2.0, 3.0]);
    // the base (cannot change team) is not an objective; a capture point without a name is its guid's
    assert_eq!(
        p.objectives.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
        vec!["A", "EEEEEEEE"]
    );
    // Rush: the M-COMs are the objectives, the capture points (the bases) are not
    let rush = [
        conquest,
        instance(
            "12345678-9",
            "Entity.ReferenceObjectData",
            "<field name=\"Blueprint\">objects/mpobjective/mpobjective</field>",
            [3.0, 0.0, 3.0],
        ),
    ]
    .concat();
    let p = points_from_level_xml(&rush, "mp_x.xml");
    assert_eq!(
        p.objectives.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
        vec!["MCOM_12345678"]
    );
    assert_eq!(p.pairs().len(), 1);
}

// spec: BOTM-GRF-1, BOTM-GRF-2, BOTM-RTE-1, BOTM-RTE-2, BOTM-RTE-3
#[test]
fn synthetic_measures() {
    let nav = loaded(false);
    assert_eq!((nav.node_pos.len(), nav.edges.len(), nav.islands.len()), (5, 5, 2));
    let m = measure(&nav, &points());
    assert_eq!((m.nodes, m.edges, m.islands, m.islands_ge25), (5, 5, 2, 0));
    assert_eq!(m.main_nodes_pct, 80.0);
    assert!(m.cells_0p8 > 5000, "{}", m.cells_0p8);
    assert_eq!(m.walkable_area_m2, (m.cells_0p8 as f64 * 0.64) as i64);
    assert!(m.main_area_m2 < m.walkable_area_m2 && m.main_area_m2 > m.walkable_area_m2 * 9 / 10);
    let s = &m.spawn_to_objective;
    assert_eq!((s.pairs, s.found, s.found_pct), (7, 3, Some(42.86)));
    // M -> A 20 m, B -> M -> A 40 m, B -> B 0 m
    assert_eq!(s.len_median_m, Some(20.0));
    // 20 / 20.62, 40 / 50.99, 0
    assert_eq!(s.detour_median, Some(0.784));
    assert_eq!(
        (s.run_s_median, s.sprint_s_median, s.run_s_max),
        (Some(5.7), Some(3.2), Some(11.4))
    );
    assert_eq!(
        s.fail_reasons,
        BTreeMap::from([
            ("the points are on different islands".to_owned(), 2),
            ("same island, but no route along the edges' directions".to_owned(), 2),
        ])
    );
    let a = m.objective_to_next_stage.as_ref().unwrap();
    assert_eq!(
        (a.pairs, a.found, a.len_median_m, a.detour_median),
        (2, 1, Some(40.0), Some(1.0))
    );
    // T: reached from A, no way back
    assert_eq!((m.one_way_trap_nodes, m.reach_from_main_nodes), (Some(1), Some(4)));
    // a point no node is near
    let mut far = points();
    far.spawns[1].pos = [150.0, 0.0, 150.0];
    let f = measure(&nav, &far).spawn_to_objective;
    assert_eq!(f.fail_reasons["no route node within 15 m of the start point"], 3);
}

// spec: BOTM-PAR-1
#[test]
fn parity_column() {
    let pts = points();
    let good = measure(&loaded(false), &pts);
    let cut = measure(&loaded(true), &pts);
    let rep = level_report(
        &pts,
        vec![("dice".into(), good.clone()), ("ours".into(), cut)],
        Some("dice"),
    );
    let p = &rep.parity["ours"];
    assert_eq!(p.reference, "dice");
    // s0 -> A is lost (M and A apart); B -> B (0 m) and nothing else is left: the median 0 m
    assert_eq!(p.found_delta, -2);
    assert_eq!(p.len_median_pct, Some(-100.0));
    assert_eq!(p.walkable_area_pct, Some(0.0));
    assert!(!rep.parity.contains_key("dice"));
    assert_eq!(rep.points.pairs, 7);
    assert_eq!(rep.points.advance_pairs, 2);
    assert_eq!(pct(128.5, 127.1), Some(1.1));
}

// spec: BOTM-GATE-1
#[test]
fn gate_losses() {
    let pts = points();
    let good = measure(&loaded(false), &pts);
    let mut base = Results::default();
    base.levels.insert(
        "synthetic".into(),
        level_report(&pts, vec![("navkit".into(), good.clone())], None),
    );
    let tol = Tolerance::default();
    let same = gate(&base, &base, &tol);
    assert!(same.losses.is_empty() && same.missing.is_empty());
    assert_eq!(same.compared, 1);
    let mut worse = Results::default();
    worse.levels.insert(
        "synthetic".into(),
        level_report(&pts, vec![("navkit".into(), measure(&loaded(true), &pts))], None),
    );
    let g = gate(&base, &worse, &tol);
    let metrics: Vec<&str> = g.losses.iter().map(|l| l.metric.as_str()).collect();
    assert!(metrics.contains(&"spawn_to_objective.found_pct"), "{metrics:?}");
    assert!(metrics.contains(&"objective_to_next_stage.found_pct"), "{metrics:?}");
    assert!(metrics.contains(&"main_nodes_pct"), "{metrics:?}");
    // a tolerance wide enough lets it through
    let loose = Tolerance {
        found_pct: 100.0,
        len_median_pct: 1000.0,
        detour_median: 10.0,
        islands_ge25: 10,
        main_nodes_pct: 100.0,
        walkable_area_pct: 100.0,
        one_way_trap_nodes: 10,
    };
    // ... but for a set of routes with none left: always a loss
    let l = gate(&base, &worse, &loose).losses;
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0].metric, "objective_to_next_stage.len_median_m");
    // better is no loss
    assert_eq!(gate(&worse, &base, &tol).losses, vec![]);
    // a file the results lack is missing
    let g = gate(&base, &Results::default(), &tol);
    assert_eq!((g.compared, g.missing.len()), (0, 1));
    // the results' JSON reads back as written
    let text = serde_json::to_string(&base).unwrap();
    assert_eq!(serde_json::from_str::<Results>(&text).unwrap(), base);
}

#[test]
fn medians_and_labels() {
    assert_eq!(median(&[]), None);
    assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
    assert_eq!(
        file_label(Path::new("a/navkit/regress/ons_mp_002.hpd")),
        "regress/ons_mp_002.hpd"
    );
    assert_eq!(sha1_16(b"abc"), "a9993e364706816a");
}

// spec: BOTM-GATE-3
#[test]
fn baseline_with_build_records() {
    // a baseline as NavKit's baseline builds write it: the generator, and per file its build record
    let text = r#"{"format": "bfbc2-botmeasure", "version": 1, "generator": "navkit 0.38.0 NKS-deep-D",
        "about": "NAV-MP1", "rules": {"join_xz": 15.0, "join_y": 4.0, "run_speed": 3.5, "sprint_speed": 6.3,
        "cell_area_m2": 0.64, "large_island_nodes": 25},
        "levels": {"mp_005": {"points": {"source": "MP_005.xml", "spawns": 41, "objectives": 3, "pairs": 123,
            "advance_pairs": 0},
          "mesh": {"navkit": {"nodes": 10, "edges": 20, "islands": 1, "islands_ge25": 0, "main_nodes_pct": 100.0,
            "cells_0p8": 100, "walkable_area_m2": 64, "main_area_m2": 64,
            "spawn_to_objective": {"pairs": 123, "found": 120, "found_pct": 97.56, "len_median_m": 180.0},
            "build": {"generator": "navkit 0.38.0", "build_seconds": 812.5, "peak_ram_mb": 2900.0,
              "output_bytes": 13416104, "counts": {"sectors": 64, "areas": 9000}}}}}}}"#;
    let base: Results = serde_json::from_str(text).unwrap();
    assert_eq!(base.generator.as_deref(), Some("navkit 0.38.0 NKS-deep-D"));
    let b = base.levels["mp_005"].mesh["navkit"].build.as_ref().unwrap();
    assert_eq!((b.output_bytes, b.counts["sectors"]), (Some(13_416_104), 64));
    // the build record is kept, not gated: the same measures without it pass
    let mut cur = base.clone();
    cur.levels
        .get_mut("mp_005")
        .unwrap()
        .mesh
        .get_mut("navkit")
        .unwrap()
        .build = None;
    assert_eq!(gate(&base, &cur, &Tolerance::default()).losses, vec![]);
    // and it is written back as read
    let again: Results = serde_json::from_str(&serde_json::to_string(&base).unwrap()).unwrap();
    assert_eq!(again, base);
}
