//! Round AV-CORE: the asset viewer's tabs and panels inside the Asset preview ([`crate::assetview`]; the panels and
//! checks are [`bc2_convert::assetview`]'s). The tab strip above the preview (Preview, then the panels of the asset's
//! kind: built ones in ink, planned ones faint), the Open box, Compare mode's second source, and each panel: its
//! facts, its checks with their answers in the status colours, its tables, and for textures the channel view with
//! the second source and their difference beside it.
#![allow(clippy::format_push_string, reason = "text built line by line")]

#[allow(
    clippy::wildcard_imports,
    reason = "a part of app.rs in a file of its own: its types and helpers"
)]
use super::*;

use bc2_convert::assetview::compare::GROUND_TRUTH;
use bc2_convert::assetview::texture::{ChannelView, difference, picture};
use bc2_convert::assetview::{AssetKind, Origin, PanelId, Report, State};
use bc2_convert::meshview::Image;

use crate::assetview::Tab as ViewTab;

/// The viewer's pictures on screen (the texture panel's): what they were drawn from and the textures.
#[derive(Default)]
pub struct AssetViewShown {
    key: String,
    pictures: Vec<(String, egui::TextureHandle, [usize; 2])>,
}

/// The colour of a check's answer.
fn state_colour(p: &Palette, s: State) -> Color32 {
    match s {
        State::Pass => p.status_ok,
        State::Fail => p.status_error,
        State::Warn => p.status_warn,
        State::Info => p.status_info,
        State::NotRun => p.ink_faint,
    }
}

/// A check's answer as the chip's word.
const fn state_word(s: State) -> &'static str {
    match s {
        State::Pass => "PASS",
        State::Fail => "FAIL",
        State::Warn => "WARN",
        State::Info => "INFO",
        State::NotRun => "NOT RUN",
    }
}

fn texture_of(ctx: &egui::Context, name: &str, img: &Image) -> egui::TextureHandle {
    let ci = egui::ColorImage::from_rgb([img.w.max(1), img.h.max(1)], &img.rgb);
    ctx.load_texture(name, ci, egui::TextureOptions::NEAREST)
}

impl Tabs<'_> {
    /// The tab strip and the Open box above the preview; `true` when the Preview tab is shown (the caller draws it).
    pub(super) fn asset_view_tabs(&mut self, ui: &mut egui::Ui) -> bool {
        let p = self.palette;
        let m = self.metrics;
        // the viewer follows the preview's mesh while no asset was opened by hand
        if let Some(md) = self.view.preview.models.first() {
            let (mesh, lod) = (md.mesh.clone(), md.read.lod);
            let root = self.view.root.clone();
            self.view.asset_view.follow(root, &mesh, lod);
        }
        if self.view.asset_view.poll() {
            self.view.asset_view_shown.key.clear();
        }
        if self.view.asset_view.reading() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        }
        let mut open: Option<String> = None;
        let has_mesh = !self.view.preview.models.is_empty();
        egui::Frame::new()
            .inner_margin(Margin::symmetric(m.space_2 as i8, m.space_1 as i8))
            .show(ui, |ui| {
                let av = &mut self.view.asset_view;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(2.0, 4.0);
                    if ui
                        .selectable_label(av.tab == ViewTab::Preview, "Preview")
                        .on_hover_text("The mesh drawn: levels of detail, parts, destruction states, textures")
                        .clicked()
                    {
                        av.tab = ViewTab::Preview;
                    }
                    for panel in av.panels() {
                        let on = av.tab == ViewTab::Panel(panel);
                        let text =
                            RichText::new(panel.title()).color(if panel.built() || on { p.ink } else { p.ink_faint });
                        let hover = if panel.built() {
                            format!("{} {}: {}", panel.code(), panel.title(), panel.about())
                        } else {
                            format!(
                                "{} {} - planned ({}): {}",
                                panel.code(),
                                panel.title(),
                                panel.task(),
                                panel.about()
                            )
                        };
                        if ui.selectable_label(on, text).on_hover_text(hover).clicked() {
                            av.tab = ViewTab::Panel(panel);
                        }
                    }
                    if av.has_apt()
                        && ui
                            .selectable_label(av.tab == ViewTab::Apt, "Menus & HUD (APT)")
                            .on_hover_text(
                                "P17 (AV-P17): the menu movie's timeline, characters, byte code, what it asks of the                                  engine, strings and platform compares",
                            )
                            .clicked()
                    {
                        av.tab = ViewTab::Apt;
                    }
                    if av.level_check.is_some()
                        && ui
                            .selectable_label(av.tab == ViewTab::Level, crate::levelcheck_view::TITLE)
                            .on_hover_text("P18 (AV-P18): a level's wiring into the game copy, findings worst first")
                            .clicked()
                    {
                        av.tab = ViewTab::Level;
                    }
                });
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut av.open_text)
                            .hint_text(
                                RichText::new("Open an asset: a name in the game copy, or a file").color(p.ink_faint),
                            )
                            .desired_width((ui.available_width() - 64.0).max(80.0)),
                    );
                    let r = r.on_hover_text(
                        "A mesh, texture or other asset by its name in the game copy \
                         (Objects/Props/Crate/Crate_Mesh), or a file on disk: your own asset, a converted one, or an \
                         Xbox 360 source. Enter opens it.",
                    );
                    let enter =
                        r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !av.open_text.trim().is_empty();
                    if ui.button("Open").clicked() || enter {
                        open = Some(av.open_text.clone());
                    }
                    if has_mesh
                        && av.opened_by_hand()
                        && ui
                            .small_button("Mesh")
                            .on_hover_text("Back to the preview's mesh (the level of detail it shows)")
                            .clicked()
                    {
                        av.follow_preview();
                    }
                });
                if av.reading() {
                    ui.label(
                        RichText::new("Reading\u{2026}")
                            .text_style(style("small"))
                            .color(p.ink_muted),
                    );
                } else if !av.status.is_empty() {
                    ui.label(
                        RichText::new(&av.status)
                            .text_style(style("small"))
                            .color(p.status_warn),
                    );
                }
            });
        if let Some(what) = open {
            let root = self.view.root.clone();
            self.view.asset_view.open(root, &what);
        }
        self.view.asset_view.tab == ViewTab::Preview
    }

    /// The panel of the viewer's tab (not the Preview).
    pub(super) fn asset_view_panel(&mut self, ui: &mut egui::Ui) {
        let p = self.palette;
        let m = self.metrics;
        if self.view.asset_view.tab == ViewTab::Apt {
            self.view.asset_view.apt.ui(ui, &p);
            return;
        }
        if self.view.asset_view.tab == ViewTab::Level {
            if let Some(lv) = self.view.asset_view.level_check.as_mut() {
                lv.ui(ui, &p);
            }
            return;
        }
        let ViewTab::Panel(panel) = self.view.asset_view.tab else {
            return;
        };
        let Some(src) = self.view.asset_view.source.clone() else {
            egui::Frame::new()
                .inner_margin(Margin::same(m.space_3 as i8))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "No asset open: pick a mesh or an object to preview, or type an asset's name or a file \
                             in the Open box.",
                        )
                        .color(p.ink_muted),
                    );
                });
            return;
        };
        // what is open, and compare mode
        let mut against: Option<String> = None;
        let mut stock = false;
        egui::Frame::new()
            .inner_margin(Margin::symmetric(m.space_2 as i8, m.space_1 as i8))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{}  -  {}, {}",
                        src.name,
                        src.kind.label(),
                        src.platform.label()
                    ))
                    .text_style(style("body-strong"))
                    .color(p.ink),
                );
                let av = &mut self.view.asset_view;
                let mut on = av.compare;
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(&mut on, "Compare")
                        .on_hover_text(
                            "Put the asset beside its ground truth - DICE's PC copy, the Xbox source it was \
                             converted from, the stock asset a mod replaces, or any other file - and check what \
                             differs.",
                        )
                        .changed()
                    {
                        av.set_compare(on);
                    }
                    if av.compare {
                        if let Some(a) = &av.against {
                            ui.label(
                                RichText::new(format!("with {} ({})", a.name, a.platform.label()))
                                    .text_style(style("small"))
                                    .color(p.ink_muted),
                            );
                        } else {
                            ui.label(
                                RichText::new("no second source yet")
                                    .text_style(style("small"))
                                    .color(p.ink_faint),
                            );
                        }
                    }
                });
                if av.compare {
                    ui.horizontal(|ui| {
                        let hint = GROUND_TRUTH
                            .iter()
                            .map(|(k, v)| format!("{k}: {v}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        ui.add(
                            egui::TextEdit::singleline(&mut av.against_text)
                                .hint_text(
                                    RichText::new("Compare with: a name in the game copy, or a file")
                                        .color(p.ink_faint),
                                )
                                .desired_width((ui.available_width() - 150.0).max(80.0)),
                        )
                        .on_hover_text(format!("Where the ground truth is:\n{hint}"));
                        if ui.button("Load").clicked() {
                            against = Some(av.against_text.clone());
                        }
                        if matches!(src.origin, Origin::File(_))
                            && ui
                                .button("Stock asset")
                                .on_hover_text("The game copy's asset of this file's name: the one a mod replaces")
                                .clicked()
                        {
                            stock = true;
                        }
                    });
                }
            });
        let root = self.view.root.clone();
        if let Some(a) = against {
            self.view.asset_view.open_against(root.clone(), &a);
        }
        if stock {
            self.view.asset_view.open_stock_twin(root);
        }
        let Some(report) = self.view.asset_view.report(panel).cloned() else {
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt("asset viewer panel")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(m.space_2 as i8, m.space_1 as i8))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(panel.about())
                                .text_style(style("small"))
                                .color(p.ink_muted),
                        );
                        ui.add_space(m.space_1);
                        if panel == PanelId::Textures && src.kind == AssetKind::Texture {
                            self.texture_pictures(ui);
                        }
                        report_ui(ui, &p, &report);
                    });
            });
    }

    /// The texture panel's pictures: the channel view and level, the second source's and their difference.
    fn texture_pictures(&mut self, ui: &mut egui::Ui) {
        let p = self.palette;
        let av = &mut self.view.asset_view;
        let Some(a) = av.decoded(0) else { return };
        let Ok(a) = a.as_ref() else { return };
        let normal = bc2_convert::assetview::texture::is_normal_map(a.fmt);
        let mut view = av
            .channel
            .unwrap_or(if normal { ChannelView::Normal } else { ChannelView::Rgb });
        let levels = a.levels.len();
        ui.horizontal_wrapped(|ui| {
            for v in ChannelView::ALL {
                if ui.selectable_label(view == v, v.label()).clicked() {
                    view = v;
                }
            }
            egui::ComboBox::from_id_salt("asset viewer level")
                .width(88.0)
                .selected_text(format!("Level {}", av.level))
                .show_ui(ui, |ui| {
                    for k in 0..levels {
                        ui.selectable_value(&mut av.level, k, format!("Level {k}"));
                    }
                });
        });
        av.channel = Some(view);
        let level = av.level.min(levels.saturating_sub(1));
        let b = av.decoded(1);
        let b = b.as_deref().and_then(|r| r.as_ref().ok());
        let key = format!("{} {:?} {level} {}", av.revision, view, b.is_some());
        let shown = &mut self.view.asset_view_shown;
        if shown.key != key {
            shown.pictures.clear();
            let ctx = ui.ctx().clone();
            if let Some(la) = a.levels.get(level) {
                let img = picture(la, view);
                shown.pictures.push((
                    "This asset".into(),
                    texture_of(&ctx, "asset viewer a", &img),
                    [img.w, img.h],
                ));
                if let Some(lb) = b.and_then(|b| b.levels.iter().find(|l| (l.w, l.h) == (la.w, la.h))) {
                    let img = picture(lb, view);
                    shown.pictures.push((
                        "The other".into(),
                        texture_of(&ctx, "asset viewer b", &img),
                        [img.w, img.h],
                    ));
                    if let Some(d) = difference(la, lb) {
                        shown.pictures.push((
                            "Difference (x 4)".into(),
                            texture_of(&ctx, "asset viewer diff", &d),
                            [d.w, d.h],
                        ));
                    }
                }
            }
            shown.key = key;
        }
        let n = shown.pictures.len().max(1) as f32;
        let edge = ((ui.available_width() - 8.0 * (n - 1.0)) / n).clamp(64.0, 512.0);
        ui.horizontal(|ui| {
            for (label, tex, [w, h]) in &shown.pictures {
                ui.vertical(|ui| {
                    let scale = edge / (*w).max(*h).max(1) as f32;
                    let drawn = Vec2::new(*w as f32 * scale, *h as f32 * scale);
                    let (rect, _) = ui.allocate_exact_size(drawn, Sense::hover());
                    ui.painter().rect_filled(rect, CornerRadius::ZERO, p.surface_3);
                    ui.painter().image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    ui.label(
                        RichText::new(format!("{label}: {w} x {h}"))
                            .text_style(style("small"))
                            .color(p.ink_muted),
                    );
                });
            }
        });
        ui.add_space(4.0);
    }
}

/// One report: its error, facts, checks and tables.
fn report_ui(ui: &mut egui::Ui, p: &Palette, r: &Report) {
    if let Some(e) = &r.error {
        ui.label(RichText::new(e).color(p.status_error));
        ui.add_space(4.0);
    }
    if !r.facts.is_empty() {
        egui::Grid::new(("asset viewer facts", r.panel.key()))
            .num_columns(2)
            .spacing(Vec2::new(12.0, 2.0))
            .show(ui, |ui| {
                for f in &r.facts {
                    ui.label(RichText::new(f.label).text_style(style("small")).color(p.ink_muted))
                        .on_hover_text(f.help);
                    ui.label(RichText::new(&f.value).text_style(style("value")).color(p.ink));
                    ui.end_row();
                }
            });
        ui.add_space(6.0);
    }
    let [pass, fail, warn, info, not_run] = r.counts();
    ui.label(
        RichText::new(format!(
            "Checks: {pass} pass, {fail} fail, {warn} warn, {info} info, {not_run} not run"
        ))
        .text_style(style("body-strong"))
        .color(if fail > 0 { p.status_error } else { p.ink }),
    );
    for c in &r.checks {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(state_word(c.state))
                    .text_style(style("small"))
                    .strong()
                    .color(state_colour(p, c.state)),
            );
            let mut hover = c.help.to_owned();
            if !c.rule.is_empty() {
                hover.push_str(&format!("\nRule: {}", c.rule));
            }
            if !c.audit.is_empty() {
                hover.push_str(&format!("\nAudit check: {}", c.audit.join(", ")));
            }
            hover.push_str(&format!("\nCheck id: {}", c.id));
            ui.label(RichText::new(c.label).color(p.ink)).on_hover_text(hover);
        });
        ui.label(
            RichText::new(format!("    {}", c.detail))
                .text_style(style("small"))
                .color(p.ink_muted),
        );
    }
    ui.add_space(6.0);
    for (k, t) in r.tables.iter().enumerate() {
        egui::CollapsingHeader::new(RichText::new(format!("{} ({})", t.title, t.rows.len())).color(p.ink))
            .id_salt(("asset viewer table", r.panel.key(), k))
            .default_open(k < 2 && t.rows.len() <= 64)
            .show(ui, |ui| {
                ui.label(RichText::new(t.help).text_style(style("small")).color(p.ink_muted));
                egui::ScrollArea::horizontal()
                    .id_salt(("asset viewer table scroll", r.panel.key(), k))
                    .show(ui, |ui| {
                        egui::Grid::new(("asset viewer grid", r.panel.key(), k))
                            .striped(true)
                            .spacing(Vec2::new(10.0, 2.0))
                            .show(ui, |ui| {
                                for c in &t.columns {
                                    ui.label(RichText::new(*c).text_style(style("small")).color(p.ink_muted));
                                }
                                ui.end_row();
                                for row in t.rows.iter().take(500) {
                                    for cell in row {
                                        ui.label(RichText::new(cell).text_style(style("value")).color(p.ink));
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                if t.rows.len() > 500 {
                    ui.label(
                        RichText::new(format!(
                            "first 500 of {} rows (bfbc2 assetview --json has them all)",
                            t.rows.len()
                        ))
                        .text_style(style("small"))
                        .color(p.ink_faint),
                    );
                }
            });
    }
}
