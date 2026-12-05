//! The APT panel's data on a synthetic movie written in both byte orders (no game data), and the gated real-data
//! tests on a BFBC2 PC movie and a BFBC1 Xbox 360 movie.

#![allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::float_cmp,
    reason = "a test: a failed read is the failure"
)]

use super::fixture::movie;
use super::*;

fn view(big: bool, exchanged: bool) -> View {
    View::from_members("synthetic.res", &movie(big, exchanged), &Context::default()).expect("the synthetic movie")
}

#[test]
fn header_timeline_and_display_list() {
    let v = view(false, false);
    assert_eq!(
        (v.name.as_str(), v.width, v.height, v.ms_per_frame),
        ("synthetic", 640, 480, 33)
    );
    assert!(!v.big_endian);
    assert_eq!(
        v.exports,
        vec![Export {
            name: "Root".into(),
            character: 0
        }]
    );
    let t = &v.timelines[0];
    assert_eq!(t.frames.len(), 2);
    assert_eq!(t.frames[0].labels, vec!["start".to_string()]);
    let f0 = v.display_list(0, 0);
    assert_eq!(f0.len(), 1);
    assert_eq!(
        (f0[0].character, f0[0].x, f0[0].name.as_deref()),
        (1, 10.0, Some("title_mc"))
    );
    // frame 1 moves the object at depth 1 (flags 0x05: move + matrix); the name stays
    let f1 = v.display_list(0, 1);
    assert_eq!(
        (f1.len(), f1[0].x, f1[0].since, f1[0].name.as_deref()),
        (1, 50.0, 1, Some("title_mc"))
    );
    let json = v.to_json(Some(1));
    assert_eq!(json["display_list"]["objects"][0]["x"], 50.0);
}

#[test]
fn characters_and_geometry() {
    let v = view(false, false);
    assert_eq!(v.characters.len(), 3);
    match &v.character(1).expect("the shape").detail {
        Detail::Shape { bounds, parts } => {
            assert_eq!(*bounds, [0.0, 0.0, 100.0, 40.0]);
            assert_eq!(parts.len(), 1);
            assert_eq!(
                (parts[0].kind, parts[0].colour, parts[0].points.len()),
                ("solid", 0xFFFF_0000, 3)
            );
        }
        d => panic!("not a shape: {d:?}"),
    }
    assert_eq!(v.character(2).map(|c| &c.detail), Some(&Detail::Image { texture: 2 }));
    assert!(v.notes.is_empty(), "{:?}", v.notes);
}

#[test]
fn code_functions_and_fn2_headers() {
    let v = view(false, false);
    assert_eq!(v.functions.len(), 1);
    let f = &v.functions[0];
    assert_eq!(
        (f.name.as_str(), f.opcode, f.registers, f.flags),
        ("onPress", "DefineFunction2", Some(2), Some(0x29))
    );
    assert_eq!(f.flag_names, vec!["PreloadThis", "SuppressArguments", "SuppressSuper"]);
    assert!(!f.exchanged);
    assert_eq!(f.instructions, 1);
    assert_eq!(v.fn2_exchanged, (0, 1));
    // the frame action and the function body
    assert_eq!(v.streams.len(), 2);
    assert!(matches!(
        v.streams[0].kind,
        StreamKind::FrameAction { owner: 0, frame: 0 }
    ));
    assert!(matches!(&v.streams[1].kind, StreamKind::Function { name } if name == "onPress"));
    assert_eq!(v.streams[0].instructions[0].defines, Some(0));
    // FIX6's V1: the exchanged header is flagged and the movie gets a warning
    let x = view(false, true);
    assert_eq!((x.functions[0].registers, x.functions[0].flags), (Some(0x29), Some(2)));
    assert!(x.functions[0].exchanged);
    assert_eq!(x.fn2_exchanged, (1, 1));
    assert!(x.notes.iter().any(|n| n.text.contains("APT-CODE-8")));
}

#[test]
fn engine_strings_and_platform() {
    let v = view(false, false);
    let names: Vec<(&str, &str)> = v.engine.iter().map(|e| (e.kind, e.name.as_str())).collect();
    assert_eq!(names, vec![("extern", "platform"), ("fscommand", "quit")]);
    assert!(v.engine.iter().all(|e| e.binding.verdict == Verdict::NotChecked));
    let key = v.strings.iter().find(|s| s.text == "ID_M_TITLE").expect("the key");
    assert!(key.loc_key && key.constant);
    assert!(!v.strings.iter().find(|s| s.text == "Xenon").expect("Xenon").loc_key);
    assert_eq!(v.platform_checks.len(), 1);
    let p = &v.platform_checks[0];
    assert_eq!(p.value, "Xenon");
    assert!(p.reads_platform);
    assert!(p.compare.as_deref().is_some_and(|c| c.starts_with("Equals2")));
    assert!(is_loc_key("WIN32_ID_M_X") && is_loc_key("$ID_A1") && !is_loc_key("ID_") && !is_loc_key("Id_x"));
}

#[test]
fn census_flags_names() {
    let mut b = Bindings::default();
    let census = r#"{"services": [
        {"era": "bfbc1", "movie": "main_root", "kind": "extern", "name": "platform", "side": "host_fed",
         "pc_site": "none", "notes": "n"},
        {"era": "bfbc1", "movie": "main_root", "kind": "command", "name": "quit", "side": "none",
         "pc_site": "", "notes": ""}]}"#;
    b.read_census_text("trace.json", census).expect("the census");
    let v = View::from_members(
        "synthetic.res",
        &movie(true, false),
        &Context {
            bindings: Some(&b),
            loc: None,
        },
    )
    .expect("the movie");
    let verdict = |n: &str| v.engine.iter().find(|e| e.name == n).map(|e| e.binding.verdict);
    assert_eq!(verdict("platform"), Some(Verdict::HostFed));
    assert_eq!(verdict("quit"), Some(Verdict::Unbound));
    assert!(b.read_census_text("x.json", "{}").is_err());
}

#[test]
fn both_byte_orders_read_the_same_and_compare() {
    let (le, be) = (view(false, false), view(true, false));
    assert!(be.big_endian);
    assert_eq!(be.platform, "Xbox 360 (big-endian)");
    assert_eq!(le.timelines, be.timelines);
    assert_eq!(le.characters.len(), be.characters.len());
    assert_eq!(le.functions, be.functions);
    assert_eq!(le.engine, be.engine);
    let d = diff(&be, &le);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d.header[0].key, "platform");
    // an exchanged conversion: the function's header differs
    let d = diff(&be, &view(false, true));
    assert_eq!(d.functions.len(), 1);
    assert_eq!(d.functions[0].kind, ChangeKind::Changed);
    assert!(diff(&le, &le).is_empty());
}

#[test]
fn clear_errors() {
    let mut m = movie(false, false);
    m.insert("synthetic.const".into(), b"not a constant file".to_vec());
    let e = View::from_members("bad.res", &m, &Context::default()).expect_err("no movie");
    assert!(e.to_string().contains("not a readable APT movie"), "{e}");
    let mut m = movie(false, false);
    m.remove(&"synthetic.apt".to_owned());
    let e = View::from_members("bad.res", &m, &Context::default()).expect_err("no .apt");
    assert!(e.to_string().contains("has no .apt member"), "{e}");
    // a movie cut short: the character table points past the end
    let mut m = movie(false, false);
    let a = m.get(&"synthetic.apt".to_owned()).expect("apt").clone();
    let cut = a.len() - 70;
    m.insert("synthetic.apt".into(), a[..cut].to_vec());
    assert!(View::from_members("cut.res", &m, &Context::default()).is_err());
}

// --------------------------------------------------------------------------------------- the game tier's real data

/// The PC main menu bundle DICE shipped: battlefield-opfor's `engine\Package\menu\main\mainmenu-00.fbrb` (round
/// BFO-DATA7: byte for byte the retail install's, SHA-1 15722b50...; battlefield-opfor's own menus are in its modules),
/// found as the tools find battlefield-opfor (`BFO_ROOT`, or above the suite).
fn pc_menu_bundle() -> Option<std::path::PathBuf> {
    let root = bc2_gamefs::game::test_root(std::path::Path::new(env!("CARGO_MANIFEST_DIR")))?;
    let p = bc2_gamefs::game::game_dir(&root)
        .join("Package")
        .join("menu")
        .join("main")
        .join("mainmenu-00.fbrb");
    p.is_file().then_some(p)
}

/// BFBC1's Xbox 360 main menu bundle: `BFBC1_XBOX_MOVIE` (a `.res` or `bundle.fbrb:name`), else
/// `dist\xenon\menu\main\mainmenu-00.fbrb:main_root` in the data root's extracted BFBC1 (`extracted/bfbc1`, which
/// battlefield-opfor's opfor-cli extracts from the user's disc image).
fn bfbc1_xbox_movie() -> Option<String> {
    if let Some(v) = std::env::var_os("BFBC1_XBOX_MOVIE").filter(|v| !v.is_empty()) {
        return Some(v.to_string_lossy().into_owned());
    }
    let (reg, _) = bc2_gamefs::data::registry::open(None, None).ok()?;
    let set = reg.get("extracted", "bfbc1").ok()?;
    let b = reg
        .locate(set)
        .path
        .join("dist")
        .join("xenon")
        .join("menu")
        .join("main")
        .join("mainmenu-00.fbrb");
    b.is_file().then(|| format!("{}:main_root", b.display()))
}

/// A BFBC2 PC menu movie: DICE's `main_popups` from the PC main menu bundle (spec FIX6's evidence).
#[test]
#[ignore = "game tier: reads the game copy's main menu bundle (round BFO-DATA7)"]
fn real_pc_movie() {
    let Some(bundle) = pc_menu_bundle() else {
        println!("skipped: no game copy's main menu bundle (battlefield-opfor: BFO_ROOT, or above the suite)");
        return;
    };
    let spec = format!("{}:main_popups", bundle.display());
    let v = View::load(&spec, None, &Context::default()).expect("the PC movie");
    assert!(!v.big_endian);
    assert!(v.timelines.len() > 1 && !v.characters.is_empty() && !v.functions.is_empty());
    assert!(!v.engine.is_empty() && !v.strings.is_empty());
    // DICE's PC movies read the DefineFunction2 word the PC way (FIX6: at most 3 per movie the other way)
    assert!(v.fn2_exchanged.0 <= 3, "{:?}", v.fn2_exchanged);
    assert!(!v.display_list(0, 0).is_empty() || v.timelines[0].frames.len() > 1);
    assert!(diff(&v, &v).is_empty());
}

/// A BFBC1 Xbox 360 movie: BFBC1's `main_root` (see [`bfbc1_xbox_movie`]); skipped with a note when BFBC1's console
/// files are not on this machine.
#[test]
#[ignore = "game tier: reads BFBC1's extracted Xbox 360 files (round BFO-DATA7)"]
fn real_bfbc1_xbox_movie() {
    let Some(spec) = bfbc1_xbox_movie() else {
        println!(
            "skipped: BFBC1's Xbox 360 files are absent (no extracted/bfbc1 set with dist/xenon/menu/main/mainmenu-00.fbrb \
             in the data root; battlefield-opfor's opfor-cli extracts them from the disc image; or set BFBC1_XBOX_MOVIE)"
        );
        return;
    };
    let v = View::load(&spec, None, &Context::default()).expect("the Xbox movie");
    assert!(v.big_endian);
    assert_ne!(v.functions.len(), 0);
    // the Xbox movie's own headers are not exchanged (that is a converter's bug)
    assert_eq!(v.fn2_exchanged.0, 0, "{:?}", v.fn2_exchanged);
    assert!(!v.platform_checks.is_empty() || !v.engine.is_empty());
}
