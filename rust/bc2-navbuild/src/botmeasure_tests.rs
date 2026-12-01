#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::print_stdout,
    clippy::panic
)]

use super::*;

fn loaded(cut: bool) -> NavData {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("bc2-botmeasure-{}-{seq}-{cut}", std::process::id()));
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

/// One event connection as `DbxEdit xml` writes it (`LevelData.EventConnections`).
fn event(src: &str, dst: &str, sev: &str, tev: &str) -> String {
    format!(
        "<complex>\n<field ref=\"{src}\" name=\"Source\" />\n<field ref=\"{dst}\" name=\"Target\" />\n\
         <complex name=\"SourceEvent\">\n<field name=\"Name\">{sev}</field>\n<field name=\"Id\">0</field>\n\
         </complex>\n<complex name=\"TargetEvent\">\n<field name=\"Name\">{tev}</field>\n\
         <field name=\"Id\">0</field>\n</complex>\n</complex>\n"
    )
}

fn untransformed(guid: &str, typ: &str, body: &str) -> String {
    format!("<instance guid=\"{guid}\" type=\"{typ}\">{body}</instance>\n")
}

fn staged(p: &Points) -> Vec<(&str, Option<i64>)> {
    p.objectives.iter().map(|o| (o.key.as_str(), o.stage)).collect()
}

// spec: BOTM-PTS-4
#[test]
fn level_xml_mcom_stages() {
    let vn = "<field ref=\"objects/vietnam/props/mp_objective_vietnam/mp_objective_vietnam_01/f1c5\" \
              name=\"ReferencedObject\" />";
    let bc1 = "<field ref=\"Objects/Objects/MPobjective/MPobjective/4356A5FC\" name=\"ReferencedObject\" />";
    let any = "<field ref=\"objects/props/crate/crate/0001\" name=\"ReferencedObject\" />";
    let mt = "GameSharedResources.MultipleTriggerEntityData";
    let mut xml = [
        instance("AAAAAAAA-1", "Game.AlternateSpawnEntityData", "", [1.0, 2.0, 3.0]),
        instance(
            "CCCCCCCC-1",
            "Game.CapturePointEntityData",
            "<field name=\"Name\">Base</field>",
            [5.0, 0.0, 5.0],
        ),
        // stage 2's (listed first: the partition's order is kept), Vietnam's blueprint
        instance("33333333-A", "Entity.ReferenceObjectData", vn, [30.0, 0.0, 0.0]),
        // stage 0: BFBC1's blueprint in its own case, and an object that is an M-COM by its arm interaction
        instance("11111111-A", "Entity.ReferenceObjectData", bc1, [10.0, 0.0, 0.0]),
        instance("11111111-B", "Entity.ReferenceObjectData", any, [11.0, 0.0, 0.0]),
        instance("22222222-A", "Entity.ReferenceObjectData", vn, [20.0, 0.0, 0.0]),
        // an M-COM that feeds no stage counter: no stage
        instance("44444444-A", "Entity.ReferenceObjectData", vn, [40.0, 0.0, 0.0]),
        // a prop with no interaction and no M-COM blueprint is not an objective
        instance("55555555-A", "Entity.ReferenceObjectData", any, [50.0, 0.0, 0.0]),
        untransformed("A0000000-0", "GameSharedResources.GameInteractionEntityData", ""),
        untransformed("B0000000-0", mt, "<field name=\"Name\">Base 1 crates destroyed</field>"),
        untransformed("B0000001-0", mt, "<field name=\"Name\">Base 2 crates destroyed</field>"),
        untransformed("B0000002-0", mt, "<field name=\"Name\">Base 3 crates destroyed</field>"),
        // a per-team relay counter, fed by stage 0 too: a chain of one, not the stage order
        untransformed("B00000FF-0", mt, "<field name=\"Name\">Team1_trigger</field>"),
    ]
    .concat();
    for (s, d, se, te) in [
        ("11111111-b", "a0000000-0", "onDestroyed", "Disable"),
        ("11111111-a", "b00000ff-0", "onDestroyed", "Trigger"),
        ("11111111-a", "b0000000-0", "onDestroyed", "Trigger"),
        ("11111111-b", "b0000000-0", "onDestroyed", "Trigger"),
        ("11111111-b", "b00000ff-0", "onDestroyed", "Trigger"),
        ("22222222-a", "b0000001-0", "onDestroyed", "Trigger"),
        ("33333333-a", "b0000002-0", "onDestroyed", "Trigger"),
        // a damage event is not a stage feed
        ("44444444-a", "b0000000-0", "onDamaged", "Trigger"),
        ("b0000000-0", "b0000001-0", "OnTrigger", "Enable"),
        ("b0000001-0", "b0000002-0", "OnTrigger", "Enable"),
    ] {
        xml.push_str(&event(s, d, se, te));
    }
    let p = points_from_level_xml(&xml, "x.xml");
    assert_eq!(
        staged(&p),
        vec![
            ("MCOM_33333333", Some(2)),
            ("MCOM_11111111", Some(0)),
            ("MCOM_22222222", Some(1)),
            ("MCOM_44444444", None),
        ],
        "one objective per (M-COM, stage): 11111111-A and -B share their first 8 characters and stage"
    );
    assert_eq!(p.spawns.len(), 1);
    // the stage advances: stage 0 -> 1, 1 -> 2 (the stageless M-COM is in no advance)
    assert_eq!(p.advances(), vec![(1, 2), (2, 0)]);
    // without the stage logic the M-COMs have no stage, as before
    let bare: String = xml.split("<complex>\n<field ref=").next().unwrap().to_owned();
    assert!(
        staged(&points_from_level_xml(&bare, "x.xml"))
            .iter()
            .all(|(_, s)| s.is_none())
    );
}

// spec: BOTM-PTS-4
#[test]
fn level_xml_spawn_stages() {
    let vn = "<field ref=\"objects/vietnam/props/mp_objective_vietnam/mp_objective_vietnam_01/f1c5\" \
              name=\"ReferencedObject\" />";
    let mt = "GameSharedResources.MultipleTriggerEntityData";
    let cp = "GameSharedResources.CapturePointEntityData";
    let ss = "GameSharedResources.SoldierSpawnEntityData";
    let spawner = |team: &str, on: bool, alts: &[&str]| {
        let items: String = alts.iter().fold(String::new(), |s, a| s + "<item ref=\"" + a + "\" />");
        format!(
            "<field name=\"Enabled\">{on}</field><field name=\"Team\">{team}</field>\
             <array name=\"AlternativeSpawnPoints\">{items}</array>"
        )
    };
    let base = |on: bool, sp: &str| {
        format!("<field name=\"Enabled\">{on}</field><array name=\"Spawners\"><item ref=\"{sp}\" /></array>")
    };
    let mut xml = [
        // the defenders' stage-0 base, the attackers' base of both stages, the defenders' stage-1 base
        instance("A0000001-0", "Game.AlternateSpawnEntityData", "", [1.0, 0.0, 0.0]),
        instance("A0000002-0", "Game.AlternateSpawnEntityData", "", [2.0, 0.0, 0.0]),
        instance("A0000003-0", "Game.AlternateSpawnEntityData", "", [3.0, 0.0, 0.0]),
        // a spawn no soldier spawn in use lists: left out
        instance("A0000009-0", "Game.AlternateSpawnEntityData", "", [9.0, 0.0, 0.0]),
        instance("11111111-A", "Entity.ReferenceObjectData", vn, [10.0, 0.0, 0.0]),
        instance("22222222-A", "Entity.ReferenceObjectData", vn, [20.0, 0.0, 0.0]),
        untransformed("B0000000-0", mt, ""),
        untransformed("B0000001-0", mt, ""),
        untransformed("C0000001-0", cp, &base(true, "d0000001-0")),
        untransformed("C0000002-0", cp, &base(true, "d0000002-0")),
        untransformed("C0000003-0", cp, &base(false, "d0000003-0")),
        // the attackers' spawn of the base, disabled by its own event in stage 1
        untransformed("D0000001-0", ss, &spawner("Team2", true, &["a0000001-0"])),
        untransformed("D0000002-0", ss, &spawner("Team1", false, &["a0000002-0"])),
        untransformed("D0000003-0", ss, &spawner("Team2", false, &["a0000003-0"])),
        // a soldier spawn no base lists, enabled by its field
        untransformed("D0000004-0", ss, &spawner("Team1", true, &["a0000002-0"])),
    ]
    .concat();
    for (s, d, se, te) in [
        ("11111111-a", "b0000000-0", "onDestroyed", "Trigger"),
        ("22222222-a", "b0000001-0", "onDestroyed", "Trigger"),
        ("b0000000-0", "b0000001-0", "OnTrigger", "Enable"),
        ("b0000000-0", "c0000001-0", "OnTrigger", "Disable"),
        ("b0000001-0", "c0000003-0", "OnEnabled", "Enable"),
        ("b0000000-0", "d0000004-0", "OnTrigger", "Disable"),
    ] {
        xml.push_str(&event(s, d, se, te));
    }
    let p = points_from_level_xml(&xml, "x.xml");
    let got: Vec<(&str, &str, Option<i64>)> = p
        .spawns
        .iter()
        .map(|s| (s.id.as_str(), s.team.as_str(), s.stage))
        .collect();
    assert_eq!(
        got,
        vec![
            ("A0000001", "Team2", Some(0)),
            ("A0000002", "Team1", Some(0)),
            ("A0000002", "Team1", Some(1)),
            ("A0000003", "Team2", Some(1)),
        ]
    );
    // each stage's spawns only to that stage's M-COM
    assert_eq!(p.pairs(), vec![(0, 0), (1, 0), (2, 1), (3, 1)]);
}

/// OPFOR's game copy (`OPFOR_GAME`, or `project-opfor-bfbc2\game` beside the suite) and battlefield-opfor's BFBC1
/// module (`BFO_BFBC1`, or `battlefield-opfor\modules\bfbc1` beside it): the real levels' bundles.
fn level_bundle(lv: &str) -> Option<PathBuf> {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let game = std::env::var_os("OPFOR_GAME").map(PathBuf::from).or_else(|| {
        here.ancestors()
            .map(|a| a.join("project-opfor-bfbc2").join("game"))
            .find(|g| g.join("Package").is_dir())
    });
    let bc1 = std::env::var_os("BFO_BFBC1").map(PathBuf::from).or_else(|| {
        here.ancestors()
            .map(|a| a.join("battlefield-opfor").join("modules").join("bfbc1"))
            .find(|g| g.join("levels").is_dir())
    });
    [
        game.map(|g| g.join("Package").join("levels")),
        bc1.map(|b| b.join("levels")),
    ]
    .into_iter()
    .flatten()
    .map(|d| d.join(lv).join("level-00.fbrb"))
    .find(|p| p.is_file())
}

// spec: BOTM-PTS-4
/// Every Vietnam Rush / Squad Rush level and every converted BFBC1 Gold Rush level, read from its bundle: the M-COMs
/// (the gold crates) per stage as the level's own stage logic has them; skipped without the game data.
#[test]
fn real_levels_mcom_stages() {
    let expect: &[(&str, &[usize])] = &[
        ("nam_mp_002r", &[2, 2, 2]),
        ("nam_mp_003r", &[2, 2, 2]),
        ("nam_mp_005r", &[2, 2, 2]),
        ("nam_mp_006r", &[2, 2, 2]),
        ("nam_mp_007r", &[2, 2, 2]),
        ("nam_mp_002sr", &[1, 1]),
        ("nam_mp_003sr", &[1, 1]),
        ("nam_mp_005sr", &[1, 1]),
        ("nam_mp_006sr", &[1, 1]),
        ("nam_mp_007sr", &[1, 1]),
        ("mp_beachhead_day1", &[2, 2, 2, 2, 2]),
        ("mp_harbour_day1", &[2, 2, 2, 2, 2]),
        ("mp_ignition_day1", &[2, 2, 2, 2, 2]),
        ("mp_monastery_day1", &[2, 2, 2, 2, 2]),
        ("mp_beachhead_day2", &[2, 2, 2]),
        ("mp_harbour_day2", &[2, 2, 2]),
        ("mp_ignition_day2", &[2, 2, 2]),
        ("mp_monastery_day2", &[2, 2, 2]),
        // BFBC1's campaign levels have no Gold Rush crates
        ("sp_01_greenacres", &[]),
    ];
    let mut read = 0;
    for (lv, want) in expect {
        let Some(bundle) = level_bundle(lv) else {
            println!("skipped {lv}: no bundle");
            continue;
        };
        let name = format!("levels/{lv}.dbx");
        let data = bc2_formats::fbrb::read_path_uncached(&bundle, &[name.as_str()]).unwrap();
        let xml = bc2_formats::dbx::to_xml(&data[0]).unwrap();
        let p = points_from_level_xml(&xml, lv);
        let mut per = vec![0usize; want.len()];
        for o in &p.objectives {
            let s = usize::try_from(o.stage.unwrap_or_else(|| panic!("{lv}: {} has no stage", o.key))).unwrap();
            assert!(s < want.len(), "{lv}: stage {s} of {}", o.key);
            per[s] += 1;
        }
        assert_eq!(&per, want, "{lv}: M-COMs per stage");
        if want.is_empty() {
            assert!(p.objectives.iter().all(|o| !o.key.starts_with("MCOM_")), "{lv}");
            assert!(
                p.spawns.iter().all(|s| s.stage.is_none()),
                "{lv}: no stage logic, no spawn stages"
            );
            read += 1;
            continue;
        }
        // every stage has its own spawns of both teams (the bases its stage logic enables), and only those
        let mut sp: Vec<BTreeMap<&str, usize>> = vec![BTreeMap::new(); want.len()];
        for s in &p.spawns {
            let k = usize::try_from(s.stage.unwrap_or_else(|| panic!("{lv}: spawn {} has no stage", s.id))).unwrap();
            *sp[k].entry(s.team.as_str()).or_default() += 1;
        }
        println!("{lv}: spawns per stage {sp:?}");
        assert!(
            sp.iter().all(|m| m.len() == 2),
            "{lv}: both teams in every stage: {sp:?}"
        );
        // two pinned: each base's soldier spawns' alternate spawns, as the stage logic enables the bases
        let pinned: &[(&str, &[[usize; 2]])] = &[
            ("nam_mp_002r", &[[12, 13], [15, 10], [12, 11]]),
            ("mp_harbour_day2", &[[8, 5], [8, 9], [5, 7]]),
        ];
        if let Some((_, w)) = pinned.iter().find(|(n, _)| n == lv) {
            let got: Vec<[usize; 2]> = sp
                .iter()
                .map(|m| {
                    [
                        m.get("Team1").copied().unwrap_or(0),
                        m.get("Team2").copied().unwrap_or(0),
                    ]
                })
                .collect();
            assert_eq!(&got[..], *w, "{lv}: Team1 / Team2 spawns per stage");
        }
        read += 1;
    }
    println!("{read} of {} levels read", expect.len());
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

// spec: KYRT-NODE-1, NAV-JOINGAP
#[test]
fn mesh_join_ignores_closer_portal_less_pocket() {
    use crate::navdata::{GRID, Island, MeshJoinIndex, NavArea, NavData, Y_OFFSET};

    // Main area 0 at x = 0..4.8 m, z = 0..1.6 m (y = 0), node 0 at (4.0, Y_OFFSET, 0.0)
    // Portal-less pocket area 1 beside it at x = -1.6 m (y = 0), node 1 at (-1.6, Y_OFFSET, 0.0)
    // Point stands on main area 0 at (0.0, 0.0, 0.0): pocket node 1 is closer (1.6 m) than main node 0 (4.0 m).
    let nav = NavData {
        path: PathBuf::from("synthetic.hpd"),
        areas: vec![
            NavArea {
                sector: 0,
                index: 0,
                tile: (0, 0),
                layer: 0,
                pitch: GRID,
                min_y: 0.0,
                max_y: 1.9,
                outline: vec![],
                portals: vec![],
                borders: vec![],
                island: 0,
                cells: 2,
                ladder: false,
            },
            NavArea {
                sector: 0,
                index: 1,
                tile: (0, 0),
                layer: 0,
                pitch: GRID,
                min_y: 0.0,
                max_y: 1.9,
                outline: vec![],
                portals: vec![],
                borders: vec![],
                island: 1,
                cells: 1,
                ladder: false,
            },
        ],
        cell_ij: vec![[0, 0], [5, 0], [-2, 0]],
        cell_y: vec![0.0, 0.0, 0.0],
        cell_area: vec![0, 0, 1],
        node_pos: vec![[4.0, Y_OFFSET, 0.0], [-1.6, Y_OFFSET, 0.0]],
        node_sector: vec![0, 0],
        edges: vec![],
        edge_cost: vec![],
        node_island: vec![0, 1],
        islands: vec![
            Island {
                nodes: 1,
                cells: 2,
                centre: [2.0, 0.0, 0.0],
            },
            Island {
                nodes: 1,
                cells: 1,
                centre: [-1.6, 0.0, 0.0],
            },
        ],
        ladder_edge: vec![],
    };

    let p = [0.0, 0.0, 0.0];
    // Legacy Euclidean join picks the closer pocket node (1, dist 1.6 m)
    let (old_node, old_d) = navdata::join(&nav, p);
    assert_eq!(old_node, Some(1));
    assert!((old_d - 1.6).abs() < 1e-9);

    // KYRT-NODE-1 mesh-aware join resolves p onto area 0 and picks main node 0 (dist 4.0 m)
    let idx = MeshJoinIndex::new(&nav);
    let (new_node, new_d) = idx.join(&nav, p);
    assert_eq!(new_node, Some(0));
    assert!((new_d - 4.0).abs() < 1e-9);

    // Off-mesh point (far from any cell) falls back to legacy join (pocket node 1)
    let off = [-3.2, 0.0, 0.0];
    assert_eq!(idx.join(&nav, off).0, Some(1));
}

// spec: BOTM-AIR-1, BOTM-AIR-2, BOTM-AIR-3
#[test]
fn botm_air_excludes_parachute_orphans_and_sdm_markers() {
    let spawner = |alts: &[&str]| -> String {
        use std::fmt::Write as _;
        let mut items = String::new();
        for a in alts {
            let _ = write!(items, "<item ref=\"{a}\" />");
        }
        format!("<array name=\"AlternativeSpawnPoints\">{items}</array>")
    };
    let xml = [
        // Ground spawn (used by SS-GROUND)
        instance("11111111-0", "Game.AlternateSpawnEntityData", "", [10.0, 1.0, 10.0]),
        // Air-drop spawn (used by SS-AIR -> Delay -> EnableParachute)
        instance("22222222-0", "Game.AlternateSpawnEntityData", "", [10.0, 150.0, 10.0]),
        // Orphan alternate spawn (not referenced by any SoldierSpawnEntityData)
        instance("33333333-0", "Game.AlternateSpawnEntityData", "", [20.0, 1.0, 20.0]),
        untransformed("AAAA0001-0", "Game.SoldierSpawnEntityData", &spawner(&["11111111-0"])),
        untransformed("AAAA0002-0", "Game.SoldierSpawnEntityData", &spawner(&["22222222-0"])),
        untransformed("BBBB0001-0", "Game.DelayTriggerEntityData", ""),
        untransformed("CCCC0001-0", "Game.CharacterStateTriggerEntityData", ""),
        instance(
            "DDDD0001-0",
            "Game.CapturePointEntityData",
            "<field name=\"Name\">Team 1</field>",
            [15.0, 1.0, 15.0],
        ),
        event("AAAA0002-0", "BBBB0001-0", "OnSpawn", "In"),
        event("BBBB0001-0", "CCCC0001-0", "Out", "EnableParachute"),
    ]
    .concat();

    // Non-SDM: only ground spawn 11111111 kept; air spawn 22222222 and orphan 33333333 excluded; CP kept
    let cq = points_from_level_xml(&xml, "mp_008cq.xml");
    assert_eq!(
        cq.spawns.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        vec!["11111111"]
    );
    assert_eq!(cq.objectives.len(), 1);

    // SDM (BOTM-AIR-3): same ground spawn filtering, and CapturePointEntityData markers excluded
    let sdm = points_from_level_xml(&xml, "mp_001sdm.xml");
    assert_eq!(
        sdm.spawns.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        vec!["11111111"]
    );
    assert_eq!(sdm.objectives.len(), 0);
}
