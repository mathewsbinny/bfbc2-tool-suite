//! The APT panel drawn headless on the synthetic movie: every tab, both byte orders, Compare, the JSON, and an
//! error shown in words.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "a test: a failed read is the failure"
)]

use bc2_menu::aptview::fixture::movie;
use eframe::egui;

use super::hook::{ViewerPanel, accepts};
use super::{AptPanel, Tab};
use crate::theme::{Palette, ThemeId, Tokens};

fn run(panel: &mut AptPanel) {
    let tokens = Tokens::embedded().expect("the tokens");
    let p = Palette::new(tokens, ThemeId::Dark);
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        panel.ui(ui, &p);
    });
    // no renderer takes the font atlas here
    out.textures_delta.clear();
}

#[test]
fn every_tab_draws() {
    let mut panel = AptPanel::default();
    panel.open_members("synthetic.res", &movie(true, false));
    assert!(panel.error.is_none());
    for (t, _, _) in Tab::ALL {
        panel.tab = t;
        panel.frame = 1;
        panel.character = Some(1);
        run(&mut panel);
    }
    assert_eq!(panel.json()["display_list"]["frame"], 1);
}

#[test]
fn compare_and_errors() {
    let mut panel = AptPanel::default();
    panel.open_members("pc.res", &movie(false, true));
    let other =
        bc2_menu::aptview::View::from_members("xbox.res", &movie(true, false), &bc2_menu::aptview::Context::default())
            .expect("the movie");
    panel.diff = panel.view.as_ref().map(|a| bc2_menu::aptview::diff(a, &other));
    panel.other = Some(other);
    panel.tab = Tab::Compare;
    run(&mut panel);
    assert!(
        panel.json()["diff"]["functions"]
            .as_array()
            .is_some_and(|f| f.len() == 1)
    );
    panel.open("no_such_movie.res");
    assert!(
        panel.error.as_deref().is_some_and(|e| e.contains("not found")),
        "{:?}",
        panel.error
    );
    run(&mut panel);
    assert_eq!(panel.id(), "apt");
    assert!(accepts("SwfMovie", "Menu/main_nav.res") && accepts("", "x.apt") && !accepts("Texture", "x.res"));
}
