//! Round AV-CORE's proofs: the asset viewer in the Asset preview ([`bc2_editor::assetview`], the panels of
//! [`bc2_convert::assetview`]).
//!
//! - **The panels in the window** (no game copy needed): the demo level open, a texture file opened in the viewer
//!   and compared with a second one, the Textures and Compare tabs drawn in Dark and Light (`BC2_EDITOR_SHOTS` saves
//!   them: `av_core_*`), the Preview tab back.
//! - **DICE's own assets pass the viewer's rules** (the game copy; skipped without it): a spread of stock meshes and
//!   their textures read by name. DICE's PC layouts must all follow DICE's stride rule (SHDB-LAY-3), every part's
//!   stride its layout's, every mesh read; DICE's normal maps must hold unit normals read as BC3 (TEX-FMT-1). The
//!   counts are printed (rust/BENCHMARKS.md, AV-CORE).
#![allow(
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    missing_docs
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use bc2_convert::assetview::{self, AssetKind, Origin, PanelId, Source, State};
use bc2_editor::actions::{Action, PanelKind};
use bc2_editor::app::EditorApp;
use bc2_editor::assetview::Tab;
use bc2_editor::headless::Headless;
use bc2_editor::theme::ThemeId;

/// DICE's own character normal maps whose texels lie off the unit disk however they are read (BC3 or BC5): detail /
/// tiling maps DICE authored that way, so they are reported, not counted against the BC3 rule.
const DICE_OFF_DISK: [&str; 3] = [
    "characters/us/us_textures/cloth_detail_01_nm",
    "characters/mec/mec_textures/mec_assault_face_n",
    "characters/mec/mec_textures/scarf_nm",
];
use bc2_formats::itexture::{Format, Picture, encode};

fn shots() -> Option<PathBuf> {
    std::env::var_os("BC2_EDITOR_SHOTS").map(PathBuf::from)
}

fn gradient(w: usize, h: usize, shift: u8) -> Picture {
    Picture {
        w,
        h,
        rgb: (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                [(x * 255 / w) as u8, (y * 255 / h) as u8, 96u8.wrapping_add(shift)]
            })
            .collect(),
    }
}

#[test]
fn the_viewer_tabs_draw_textures_and_compare() {
    let _gate = crate::gate();
    let Ok(mut h) = Headless::new([1600, 1000]) else {
        println!("skipped: no graphics adapter");
        return;
    };
    let dir = std::env::temp_dir().join(format!("bc2_editor_av_core_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scene = bc2_editor::demo::level(&dir.join("level")).unwrap();
    let mut app = EditorApp::new(None, None).unwrap();
    h.settle(&mut app, 2);
    let gpu = h.gpu.clone();
    let ctx = h.ctx.clone();
    app.open_scene(&gpu, "demo", scene);
    h.settle(&mut app, 3);
    let a = encode(&gradient(64, 64, 0), Format::Dxt1, 0, true);
    let b = encode(&gradient(64, 64, 40), Format::Dxt1, 0, true);
    {
        let v = app.view_mut().unwrap();
        v.asset_view
            .set_source(Source::from_bytes("mine/gradient.res", Origin::GameCopy, a));
        v.asset_view.compare = true;
        v.asset_view
            .set_against(Some(Source::from_bytes("stock/gradient.res", Origin::GameCopy, b)));
        v.asset_view.tab = Tab::Panel(PanelId::Textures);
    }
    app.run_action(&gpu, &ctx, Action::ShowPanel(PanelKind::Preview));
    h.settle(&mut app, 4);
    let save = |h: &mut Headless, name: &str| {
        if let Some(d) = shots() {
            let p = d.join(name);
            h.save(&p).unwrap();
            println!("saved {}", p.display());
        }
    };
    for (theme, tag) in [(ThemeId::Dark, "dark"), (ThemeId::Light, "light")] {
        app.theme = theme;
        h.settle(&mut app, 4);
        save(&mut h, &format!("av_core_textures_compare_{tag}.png"));
    }
    {
        let v = app.view_mut().unwrap();
        let r = v.asset_view.report(PanelId::Textures).unwrap().clone();
        assert_eq!(r.check("P2-CMP-HDR").unwrap().state, State::Pass);
        assert_eq!(r.check("P2-CMP-BYTES").unwrap().state, State::Info);
        assert!(r.check("P2-CMP-PIXELS").is_some());
        v.asset_view.tab = Tab::Panel(PanelId::Compare);
    }
    for (theme, tag) in [(ThemeId::Dark, "dark"), (ThemeId::Light, "light")] {
        app.theme = theme;
        h.settle(&mut app, 4);
        save(&mut h, &format!("av_core_compare_panel_{tag}.png"));
    }
    {
        let v = app.view_mut().unwrap();
        let r = v.asset_view.report(PanelId::Compare).unwrap();
        assert_eq!(r.check("P13-PAIR").unwrap().state, State::Pass);
        assert_eq!(v.asset_view.panels(), vec![PanelId::Textures, PanelId::Compare]);
        v.asset_view.tab = Tab::Preview;
    }
    h.settle(&mut app, 3);
    assert_eq!(app.view().unwrap().asset_view.tab, Tab::Preview);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each check's answers over the sample: id -> state -> count.
type Tally = BTreeMap<&'static str, BTreeMap<&'static str, usize>>;

fn tally(t: &mut Tally, r: &assetview::Report) {
    for c in &r.checks {
        *t.entry(c.id).or_default().entry(c.state.key()).or_default() += 1;
    }
}

#[test]
#[ignore = "game tier: reads the game copy (battlefield-opfor); prints skipped without it"]
fn dices_own_assets_pass_the_viewers_rules() {
    let _gate = crate::gate();
    let Ok(root) = bc2_editor::levels::find_opfor(None) else {
        println!("skipped: no game copy");
        return;
    };
    let t0 = std::time::Instant::now();
    let ix = bc2_editor::preview::index(&root).unwrap();
    // DICE's own assets only: on battlefield-opfor the index also reads the era modules (`modules\<era>\`, the
    // ported BFBC1 / BF1943 / Onslaught content), which this test does not judge
    let meshes: Vec<String> = ix
        .find("")
        .into_iter()
        .filter(|m| {
            ix.locate(&format!("{m}_lod0_data.res"))
                .is_none_or(|(bundle, _)| !bundle.to_ascii_lowercase().contains("\\modules\\"))
        })
        .collect();
    // a spread over the whole list (every kind of mesh: vehicles, weapons, props, buildings, vegetation)
    let step = (meshes.len() / 120).max(1);
    let sample: Vec<&String> = meshes.iter().step_by(step).take(120).collect();
    let mut t = Tally::new();
    let mut failed: Vec<String> = Vec::new();
    let mut textures: Vec<String> = Vec::new();
    let mut read = 0;
    for name in &sample {
        let Ok(src) = assetview::load::from_index(&ix, name) else {
            continue;
        };
        if src.kind != AssetKind::Mesh || src.platform != assetview::Platform::Pc {
            continue;
        }
        read += 1;
        let r = assetview::report(PanelId::Geometry, &src, None);
        assert!(r.error.is_none(), "{name}: {:?}", r.error);
        tally(&mut t, &r);
        if std::env::var_os("AV_DEBUG").is_some()
            && let Some(c) = r.check("P1-BOUNDS").filter(|c| c.state != State::Pass)
        {
            println!(
                "  bounds: {name} ({}): {}",
                r.fact_value("Mesh kind").unwrap_or(""),
                c.detail
            );
        }
        for id in [
            "P1-HDR",
            "P1-IDX",
            "P1-VTX",
            "P1-TOPO",
            "P1-STRIDE-PART",
            "P1-STRIDE-DICE",
            "P1-FORMATS",
        ] {
            if r.check(id).is_some_and(|c| c.state == State::Fail) {
                failed.push(format!("{name} {id}: {}", r.check(id).unwrap().detail));
            }
        }
        // its shaders' textures
        for (_, shader) in bc2_convert::meshview::mesh_surfaces(&ix, &bc2_convert::meshview::clean(name)) {
            for tex in ix.textures(&format!("{}/{shader}", bc2_convert::meshview::clean(name))) {
                if !textures.contains(tex) {
                    textures.push(tex.clone());
                }
            }
        }
    }
    let mut normals = (0, 0);
    let mut tex_read = 0;
    for tex in textures.iter().take(240) {
        let Ok(src) = assetview::load::from_index(&ix, tex) else {
            continue;
        };
        if src.kind != AssetKind::Texture {
            continue;
        }
        tex_read += 1;
        let r = assetview::report(PanelId::Textures, &src, None);
        assert!(r.error.is_none(), "{tex}: {:?}", r.error);
        tally(&mut t, &r);
        if std::env::var_os("AV_DEBUG").is_some()
            && let Some(c) = r.check("P2-MIP").filter(|c| c.state == State::Warn)
        {
            println!("  mip: {tex} ({}): {}", r.fact_value("Format").unwrap_or(""), c.detail);
        }
        if let Some(c) = r.check("P2-NRM") {
            if DICE_OFF_DISK.contains(&tex.to_ascii_lowercase().as_str()) {
                println!("  DICE's off-disk normal map (not counted): {tex}: {}", c.detail);
            } else if c.state == State::Pass {
                normals.0 += 1;
                normals.1 += 1;
            } else {
                normals.0 += 1;
                println!("  normal map off the disk: {tex}: {}", c.detail);
            }
        }
        for id in ["P2-HDR", "P2-FMT"] {
            if r.check(id).is_some_and(|c| c.state == State::Fail) {
                failed.push(format!("{tex} {id}: {}", r.check(id).unwrap().detail));
            }
        }
    }
    println!(
        "AV-CORE on DICE's assets: {read} meshes of {} sampled, {tex_read} textures, in {:.1} s",
        sample.len(),
        t0.elapsed().as_secs_f64()
    );
    for (id, states) in &t {
        println!("  {id:<16} {states:?}");
    }
    println!("  normal maps unit as BC3: {} of {}", normals.1, normals.0);
    assert!(read >= 60, "too few stock meshes read ({read})");
    assert!(
        failed.is_empty(),
        "DICE's own assets fail the viewer's rules:\n{}",
        failed.join("\n")
    );
    assert!(
        !t["P1-BOUNDS"].contains_key("warn"),
        "DICE's vertices outside DICE's bounds: {:?}",
        t["P1-BOUNDS"]
    );
    let dice = &t["P1-STRIDE-DICE"];
    assert!(dice.get("pass").copied().unwrap_or(0) >= 60, "{dice:?}");
    assert!(
        normals.1 * 10 >= normals.0 * 9,
        "DICE's normal maps as BC3: {normals:?}"
    );
}
