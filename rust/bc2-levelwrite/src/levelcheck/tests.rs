//! The inspector on a synthetic game copy (no game data): a clean level raises no crash, nothing broken and no
//! warning; each copy broken one way raises its rule, with its severity, where and fix; the compare view lists the
//! differences; the rules table is the spec file's.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::struct_excessive_bools,
    clippy::too_many_lines,
    reason = "a test"
)]

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use bc2_formats::dbx::{self, DbxFile, Element};
use bc2_formats::fbrb::{self, Layout, PackItem};
use bc2_formats::shaderdb::{self, Named, ShaderDb};

use super::*;

const LV: &str = "synth_lv";
const LD: &str = "AAAAAAAA-0000-0000-0000-000000000000";
const BP: &str = "BBBBBBBB-0000-0000-0000-000000000001";

fn text(f: &mut DbxFile, n: &str, v: &str) -> Element {
    Element::text(f, "field", &[("name", n)], v)
}

fn rf(f: &mut DbxFile, n: &str, g: &str) -> Element {
    Element::text(f, "field", &[("ref", g), ("name", n)], "")
}

fn boolean(f: &mut DbxFile, n: &str, v: bool) -> Element {
    Element::scalar(f, "field", 6, &[("name", n)], [0, u8::from(v)])
}

fn at(f: &mut DbxFile, p: [f32; 3]) -> Element {
    let mut t = Vec::new();
    for v in [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, p[0], p[1], p[2], 1.0f32,
    ] {
        t.extend(v.to_be_bytes());
    }
    Element::numbers(f, "complex", &[("name", "Transform")], 4, &t)
}

fn partition(f: &mut DbxFile, insts: Vec<Element>) -> Vec<u8> {
    let p = Element::container(f, "partition", &[("guid", "P")], insts);
    f.roots.push(p);
    dbx::write(f).unwrap()
}

/// What the synthetic level is made with; each test breaks one thing.
#[derive(Clone)]
struct Synth {
    blueprint: String,
    objects_null: bool,
    has_ai: bool,
    desc: bool,
    list: bool,
    mode: &'static str,
    partless: bool,
    streamed: bool,
    manifest: bool,
    level_block: bool,
    class: &'static str,
}

impl Synth {
    fn clean() -> Self {
        Self {
            blueprint: format!("objects/crate/{BP}"),
            objects_null: false,
            has_ai: false,
            desc: true,
            list: true,
            mode: "gamemodes/conquest/CCCCCCCC-0000-0000-0000-000000000001",
            partless: false,
            streamed: false,
            manifest: true,
            level_block: true,
            class: "Entity.ReferenceObjectData",
        }
    }

    fn level(&self) -> Vec<u8> {
        let mut f = DbxFile::default();
        let mut insts = Vec::new();
        let mut objs = Vec::new();
        let mut g = 1u32;
        let mut guid = || {
            g += 1;
            format!("AAAAAAAA-0000-0000-0000-{g:012}")
        };
        let mut add = |f: &mut DbxFile, ty: &str, kids: Vec<Element>, listed: bool, g: String| {
            let t = if ty.contains('.') {
                ty.to_owned()
            } else {
                format!("Entity.{ty}")
            };
            insts.push(Element::container(f, "instance", &[("guid", &g), ("type", &t)], kids));
            if listed {
                objs.push(g.clone());
            }
            g
        };
        for team in ["Team1", "Team2"] {
            let k = vec![text(&mut f, "Team", team), at(&mut f, [0.0, 0.0, 10.0])];
            add(&mut f, "SoldierSpawnEntityData", k, true, guid());
        }
        let k = vec![
            text(&mut f, "Name", "A"),
            boolean(&mut f, "UnableToChangeTeam", false),
            at(&mut f, [5.0; 3]),
        ];
        add(&mut f, "CapturePointEntityData", k, true, guid());
        let k = vec![text(&mut f, "TeamId", "Team1")];
        add(&mut f, "TicketCounterEntityData", k, true, guid());
        for t in [
            "HumanPlayerEntityData",
            "MissionEntityData",
            "AutoTeamEntityData",
            "CombatAreaTriggerEntityData",
        ] {
            add(&mut f, t, Vec::new(), true, guid());
        }
        let k = vec![rf(&mut f, "Blueprint", &self.blueprint), at(&mut f, [1.0, 0.0, 1.0])];
        add(&mut f, self.class, k, true, guid());
        let mut items: Vec<Element> = objs
            .iter()
            .map(|g| Element::text(&mut f, "item", &[("ref", g)], ""))
            .collect();
        if self.objects_null {
            items.push(Element::text(&mut f, "item", &[("ref", "null")], ""));
        }
        let objects = Element::container(&mut f, "array", &[("name", "Objects")], items);
        let name = text(&mut f, "Name", &format!("Levels/{}", LV.to_ascii_uppercase()));
        let ai = boolean(&mut f, "HasAI", self.has_ai);
        let fly = boolean(&mut f, "HasFlyingAI", false);
        let pt = Element::container(&mut f, "array", &[("name", "PathfindingTypes")], Vec::new());
        let tex = rf(
            &mut f,
            "Texture",
            "ui/minimap/synth/DDDDDDDD-0000-0000-0000-000000000001",
        );
        let mm = Element::container(&mut f, "complex", &[("name", "MinimapSettings")], vec![tex]);
        let ld = Element::container(
            &mut f,
            "instance",
            &[("guid", LD), ("type", "Entity.LevelData")],
            vec![name, objects, ai, fly, pt, mm],
        );
        insts.insert(0, ld);
        partition(&mut f, insts)
    }

    fn description(&self) -> Vec<u8> {
        let mut f = DbxFile::default();
        let n = text(&mut f, "Name", &format!("{}_NAME", LV.to_ascii_uppercase()));
        let m = rf(&mut f, "GameMode", self.mode);
        let d = Element::container(&mut f, "complex", &[("name", "Description")], vec![n, m]);
        let a = Element::container(
            &mut f,
            "instance",
            &[
                ("guid", "EEEEEEEE-0000-0000-0000-000000000001"),
                ("type", "Entity.LevelDescriptionAsset"),
            ],
            vec![d],
        );
        partition(&mut f, vec![a])
    }

    fn list(&self) -> Vec<u8> {
        let mut f = DbxFile::default();
        let mut items = vec![Element::text(&mut f, "item", &[], "mp_001.dbx")];
        if self.list {
            items.push(Element::text(&mut f, "item", &[], &format!("{LV}.dbx")));
            items.push(Element::text(&mut f, "item", &[], &format!("{LV}_description.dbx")));
        }
        let r = Element::container(&mut f, "array", &[("name", "Results")], items);
        let q = Element::container(
            &mut f,
            "instance",
            &[
                ("guid", "FFFFFFFF-0000-0000-0000-000000000001"),
                ("type", "Entity.LevelListQuery"),
            ],
            vec![r],
        );
        partition(&mut f, vec![q])
    }

    fn one(ty: &str, g: &str) -> Vec<u8> {
        let mut f = DbxFile::default();
        let i = Element::container(&mut f, "instance", &[("guid", g), ("type", ty)], Vec::new());
        partition(&mut f, vec![i])
    }

    fn database(&self) -> Vec<u8> {
        let mut db = ShaderDb {
            version: 120,
            ..ShaderDb::default()
        };
        db.entries.push(Named {
            name: Cow::Borrowed(b"Objects/Crate/Crate_Mesh/Default"),
            guid: &[7; 16],
        });
        db.groups.push((&[7; 16], vec![]));
        if !self.partless {
            db.parts.push(Named {
                name: Cow::Borrowed(b"Objects/Crate/Crate_Mesh_lod0/part0/Default"),
                guid: &[8; 16],
            });
        }
        shaderdb::write(&db)
    }

    /// The game copy, in a new temporary folder.
    fn write(&self) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "levelcheck-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let up = LV.to_ascii_uppercase();
        let db = self.database();
        let mut level = vec![
            (format!("Levels/{up}.dbx"), "<non-resource>".to_owned(), self.level()),
            (
                format!("Levels/{up}/Shaders/Dx9_Single.res"),
                "ShaderDatabase".to_owned(),
                db.clone(),
            ),
            (
                format!("Levels/{up}/Shaders/Dx10_Single.res"),
                "ShaderDatabase".to_owned(),
                db.clone(),
            ),
            (
                format!("Levels/{up}/Shaders/Dx11_Single.res"),
                "ShaderDatabase".to_owned(),
                db,
            ),
            (
                "UI/Minimap/Synth.dbx".to_owned(),
                "<non-resource>".to_owned(),
                Self::one("Render.TextureAsset", "DDDDDDDD-0000-0000-0000-000000000001"),
            ),
        ];
        if self.streamed {
            level.push(("Sound/x_waveDataSns_0".into(), "<non-resource>".into(), vec![1, 2, 3]));
        }
        let lvdir = root.join("Package").join("levels").join(LV);
        pack(&lvdir.join("level-00.fbrb"), &level);
        for k in ["terrain", "ingame", "loader"] {
            pack(
                &lvdir.join(format!("{k}-00.fbrb")),
                &[(format!("Levels/{up}/{k}.txt"), "Raw".into(), vec![0])],
            );
        }
        let common = root.join("Dist").join("win32").join("levels").join("mp_common");
        pack(
            &common.join("level-00.fbrb"),
            &[(
                "Objects/Crate.dbx".into(),
                "<non-resource>".into(),
                Self::one("Entity.StaticModelEntityData", BP),
            )],
        );
        let mut startup = vec![
            (
                "Gamemodes/Conquest.dbx".to_owned(),
                "<non-resource>".to_owned(),
                Self::one("Entity.GameModeAsset", "CCCCCCCC-0000-0000-0000-000000000001"),
            ),
            ("LevelListQuery.dbx".into(), "<non-resource>".into(), self.list()),
        ];
        if self.desc {
            startup.push((
                format!("Levels/{up}_description.dbx"),
                "<non-resource>".into(),
                self.description(),
            ));
        }
        pack(&root.join("Package").join("async").join("startup-00.fbrb"), &startup);
        pack(
            &root.join("Package").join("async").join("ondemand_awards-00.fbrb"),
            &[
                (
                    format!("Awards/images/loadingScreens/{LV}.res"),
                    "ITexture".into(),
                    vec![0],
                ),
                (format!("Awards/images/Levels/{LV}.res"), "ITexture".into(), vec![0]),
            ],
        );
        let mut mft = String::from("Signature 0000\r\nAuthorative\r\n");
        for k in KINDS {
            if k == "level" && !self.level_block {
                continue;
            }
            let _ = write!(mft, "\r\nBundleSource game:levels/{LV}/{k}-00.fbrb\r\n");
            let _ = write!(mft, "BundleTarget package:levels/{LV}/{k}-00.fbrb\r\n");
            if k == "level" {
                mft.push_str("BundleTarget game:levels/mp_common/level-00.fbrb\r\n");
            }
        }
        let dist = root.join("Dist").join("win32");
        std::fs::write(dist.join("package.mft"), mft).unwrap();
        let mut bm = String::new();
        if self.manifest {
            for k in KINDS {
                let _ = writeln!(bm, "levels/{LV}/{k}\t00000000-0000-0000-0000-000000000000\t1");
            }
        }
        std::fs::write(dist.join("bundleManifest"), bm).unwrap();
        // DICE's registry backed up without the level: an added level
        std::fs::write(dist.join("package.mft.opfor-orig"), "Signature 0000\r\nAuthorative\r\n").unwrap();
        std::fs::write(
            root.join("maps.ini"),
            format!("[SYNTH]\nname=Synth\nConquest=Levels/{}\n", LV.to_ascii_uppercase()),
        )
        .unwrap();
        root
    }
}

fn pack(path: &Path, entries: &[(String, String, Vec<u8>)]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let items: Vec<PackItem<'_>> = entries
        .iter()
        .map(|(n, t, d)| PackItem {
            name: n,
            type_name: t,
            flags: 0x10000,
            size2: d.len() as u32,
            data: d,
        })
        .collect();
    std::fs::write(path, fbrb::pack(&items, &Layout::default()).unwrap()).unwrap();
}

fn run(s: &Synth) -> (Report, PathBuf) {
    let root = s.write();
    let r = inspect(&Install::open(&root, "the synthetic copy"), LV, &Options::default());
    (r, root)
}

fn codes(r: &Report, at_least: Severity) -> Vec<String> {
    let mut v: Vec<String> = r
        .findings
        .iter()
        .filter(|f| f.severity >= at_least)
        .map(|f| f.code.clone())
        .collect();
    v.dedup();
    v
}

fn find<'a>(r: &'a Report, code: &str) -> &'a Finding {
    r.findings
        .iter()
        .find(|f| f.code == code)
        .unwrap_or_else(|| panic!("no {code}: {:#?}", r.findings))
}

// spec: LVCHK-REG-1, LVCHK-BND-5, LVCHK-REF-1, LVCHK-MODE-1, LVCHK-SND-1
#[test]
fn a_clean_level_is_wired() {
    let (r, root) = run(&Synth::clean());
    assert!(codes(&r, Severity::Warning).is_empty(), "{:#?}", r.findings);
    assert_eq!(r.origin, "added");
    assert_eq!(r.era, "bfbc2");
    assert_eq!(r.registration.len(), 4);
    assert_eq!(r.facts.get("mode layer").map(String::as_str), Some("CQ"));
    assert_eq!(r.facts.get("LevelData.HasAI").map(String::as_str), Some("false"));
    assert!(
        r.bundles
            .iter()
            .any(|b| b.own && b.kind == "level" && b.partitions == 2)
    );
    // the JSON is the report
    let back: Report = serde_json::from_str(&r.to_json()).unwrap();
    assert_eq!(back, r);
    let _ = std::fs::remove_dir_all(root);
}

// spec: LVCHK-REG-1, LVCHK-REG-3, LVCHK-BND-3, LVCHK-REF-2, LVCHK-REF-6, LVCHK-MENU-1, LVCHK-MENU-2, LVCHK-MENU-3
#[test]
fn each_break_raises_its_rule() {
    let cases: Vec<(&str, Synth, Severity)> = vec![
        (
            "LVCHK-REG-1",
            Synth {
                level_block: false,
                ..Synth::clean()
            },
            Severity::Crash,
        ),
        (
            "LVCHK-REG-3",
            Synth {
                manifest: false,
                ..Synth::clean()
            },
            Severity::Crash,
        ),
        (
            "LVCHK-BND-3",
            Synth {
                streamed: true,
                ..Synth::clean()
            },
            Severity::Crash,
        ),
        (
            "LVCHK-REF-2",
            Synth {
                objects_null: true,
                ..Synth::clean()
            },
            Severity::Crash,
        ),
        (
            "LVCHK-REF-6",
            Synth {
                blueprint: "objects/nowhere/BBBBBBBB-0000-0000-0000-000000000009".into(),
                ..Synth::clean()
            },
            Severity::Crash,
        ),
        (
            "LVCHK-REF-5",
            Synth {
                blueprint: "objects/crate/BBBBBBBB-0000-0000-0000-000000000009".into(),
                ..Synth::clean()
            },
            Severity::Broken,
        ),
        (
            "LVCHK-MENU-1",
            Synth {
                desc: false,
                ..Synth::clean()
            },
            Severity::Crash,
        ),
        (
            "LVCHK-MENU-2",
            Synth {
                list: false,
                ..Synth::clean()
            },
            Severity::Warning,
        ),
        (
            "LVCHK-MENU-3",
            Synth {
                mode: "gamemodes/nomode/CCCCCCCC-0000-0000-0000-000000000009",
                ..Synth::clean()
            },
            Severity::Crash,
        ),
        (
            "LVCHK-SHD-2",
            Synth {
                partless: true,
                ..Synth::clean()
            },
            Severity::Crash,
        ),
        (
            "LVCHK-AI-1",
            Synth {
                has_ai: true,
                ..Synth::clean()
            },
            Severity::Warning,
        ),
        (
            "LVCHK-ERA-1",
            Synth {
                class: "Entity.LevelDescription",
                ..Synth::clean()
            },
            Severity::Crash,
        ),
    ];
    for (code, s, sev) in cases {
        let (r, root) = run(&s);
        let f = find(&r, code);
        assert_eq!(f.severity, sev, "{code}: {f:#?}");
        assert!(!f.fix.is_empty() && !f.place.is_empty() && !f.what.is_empty(), "{f:#?}");
        assert!(!r.ok() || sev < Severity::Broken, "{code}");
        if sev == Severity::Crash && rules::rule(code).and_then(|r| r.crash).is_some() {
            assert!(f.crash_at.is_some(), "{f:#?}");
        }
        let _ = std::fs::remove_dir_all(root);
    }
}

// spec: LVCHK-REG-4
#[test]
fn the_server_copy_must_match() {
    let client = Synth::clean().write();
    let server = Synth {
        manifest: false,
        level_block: false,
        ..Synth::clean()
    }
    .write();
    let opts = Options {
        server: Some(Install::open(&server, "the server")),
        deep: false,
    };
    let r = inspect(&Install::open(&client, "the client"), LV, &opts);
    let f = find(&r, "LVCHK-REG-4");
    assert_eq!(f.severity, Severity::Crash);
    assert!(
        r.findings.iter().filter(|f| f.code == "LVCHK-REG-4").count() >= 2,
        "{:#?}",
        r.findings
    );
    let _ = std::fs::remove_dir_all(client);
    let _ = std::fs::remove_dir_all(server);
}

// spec: LVCHK-CMP-1
#[test]
fn compare_lists_the_wiring_that_differs() {
    let (a, ra) = run(&Synth::clean());
    let (b, rb) = run(&Synth {
        manifest: false,
        desc: false,
        ..Synth::clean()
    });
    let c = compare(&a, &b);
    assert!(c.differences.iter().any(|d| d.what == "bundleManifest lines"), "{c:#?}");
    assert!(
        c.differences
            .iter()
            .any(|d| d.what.starts_with("finding: LVCHK-MENU-1") && d.a == "holds" && d.b == "crash")
    );
    assert_eq!(compare(&a, &a).differences, Vec::new());
    let _ = std::fs::remove_dir_all(ra);
    let _ = std::fs::remove_dir_all(rb);
}

// spec: LVCHK-REG-2
#[test]
fn a_stage_laid_over_the_copy_is_read_as_installed() {
    let root = Synth {
        level_block: false,
        manifest: false,
        ..Synth::clean()
    }
    .write();
    // the stage: the level's bundles and the shared files as the install would leave them
    let good = Synth::clean().write();
    let plan = root.join("plan");
    let stage = plan.join("stage");
    std::fs::create_dir_all(&stage).unwrap();
    for k in KINDS {
        std::fs::copy(
            good.join("Package")
                .join("levels")
                .join(LV)
                .join(format!("{k}-00.fbrb")),
            stage.join(format!("{k}-00.fbrb")),
        )
        .unwrap();
    }
    std::fs::write(stage.join(format!("{}_description.dbx", LV.to_ascii_uppercase())), b"").unwrap();
    std::fs::create_dir_all(plan.join("shared")).unwrap();
    let dist = good.join("Dist").join("win32");
    std::fs::copy(dist.join("package.mft"), plan.join("shared").join("package.mft")).unwrap();
    std::fs::copy(dist.join("bundleManifest"), plan.join("shared").join("bundleManifest")).unwrap();
    assert_eq!(stage_level(&plan).as_deref(), Some("SYNTH_LV"));
    let inst = Install::open(&root, "the copy").with_stage(&plan, LV).unwrap();
    assert!(inst.has_overlay());
    let r = inspect(&inst, LV, &Options::default());
    assert!(codes(&r, Severity::Warning).is_empty(), "{:#?}", r.findings);
    assert!(r.source.ends_with("with the stage"));
    // a target that is not there
    let mft = std::fs::read_to_string(plan.join("shared").join("package.mft")).unwrap();
    std::fs::write(
        plan.join("shared").join("package.mft"),
        mft.replace("mp_common", "mp_gone"),
    )
    .unwrap();
    let r = inspect(
        &Install::open(&root, "the copy").with_stage(&plan, LV).unwrap(),
        LV,
        &Options::default(),
    );
    assert_eq!(find(&r, "LVCHK-REG-2").severity, Severity::Crash);
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(good);
}

// spec: LVCHK-ERA-2
#[test]
fn rules_table_is_the_spec_file() {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/transforms/levelcheck.md");
    let text = std::fs::read_to_string(spec).unwrap();
    let heads: Vec<(String, String)> = text
        .lines()
        .filter_map(|l| l.strip_prefix("### "))
        .filter_map(|l| l.split_once(": "))
        .filter(|(c, _)| c.starts_with("LVCHK-"))
        .map(|(c, t)| (c.to_owned(), t.trim().to_owned()))
        .collect();
    let table: Vec<(String, String)> = rules::RULES
        .iter()
        .map(|r| (r.code.to_owned(), r.title.to_owned()))
        .collect();
    assert_eq!(heads, table);
}
