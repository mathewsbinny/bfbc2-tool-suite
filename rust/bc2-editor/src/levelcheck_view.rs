//! The Asset Viewer's Level & bundle inspector (round AV-P18): whether a built or installed level is wired into the
//! game copy as the game needs it, shown from [`bc2_levelwrite::levelcheck`]'s report - the findings worst first, each
//! with its severity, what, where and how to fix it; the registration; every bundle the level has or loads; the facts;
//! and the Compare mode (this level against DICE's stock one, or two builds: the wiring that differs).
//!
//! Self-contained: the view owns its state and runs the inspection on a worker thread. The Asset Viewer registers it
//! with one call: [`LevelCheckView::handles`] says whether an asset is a level (a level bundle, a level folder or a
//! map export's plan folder) and [`LevelCheckView::ui`] draws it in the viewer's panel with the editor's palette.
//! `bfbc2 levelcheck --json` prints the same report.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use bc2_levelwrite::levelcheck::{self, Comparison, Install, Options, Report, Severity};
use eframe::egui::{self, Color32, Pos2, RichText, Sense, Stroke, Vec2};

use crate::theme::Palette;

/// The viewer mode's title.
pub const TITLE: &str = "Level & bundle inspector";

/// What a run gives back: the level's report and, in Compare mode, the other's and the comparison.
type Done = Result<(Report, Option<(Report, Comparison)>), String>;

/// The inspector's view: the level chosen, the options, the last report.
pub struct LevelCheckView {
    /// The game copy read.
    pub game: PathBuf,
    /// A map export's plan or stage folder laid over the copy (the level as an install would leave it).
    pub stage: Option<PathBuf>,
    /// The server's game copy, when there is one.
    pub server: Option<PathBuf>,
    /// The level inspected (lower case).
    pub level: String,
    /// The level compared with (Compare mode), `None` when off.
    pub compare_with: Option<String>,
    /// The deep checks (every mesh the level reaches against its shader databases).
    pub deep: bool,
    /// The copy's levels, for the pickers.
    pub levels: Vec<String>,
    /// The last report.
    pub report: Option<Report>,
    /// The last comparison.
    pub comparison: Option<Comparison>,
    /// Severities shown (crash, broken, warning, info).
    pub show: [bool; 4],
    /// Why the last run failed.
    pub error: Option<String>,
    running: Option<Receiver<Done>>,
}

impl LevelCheckView {
    /// The view of a game copy, its levels listed; `level` chosen first.
    #[must_use]
    pub fn new(game: &Path, level: &str) -> Self {
        let levels = Install::open(game, "the game copy").levels();
        Self {
            game: game.to_path_buf(),
            stage: None,
            server: None,
            level: level.to_ascii_lowercase(),
            compare_with: None,
            deep: false,
            levels,
            report: None,
            comparison: None,
            show: [true, true, true, false],
            error: None,
            running: None,
        }
    }

    /// The level an asset is, when it is one: a level bundle (`...\levels\<lv>\level-00.fbrb`), a level folder, or a
    /// map export's plan or stage folder (its level's name). The Asset Viewer's dispatch asks this.
    #[must_use]
    pub fn handles(path: &Path) -> Option<String> {
        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase());
        if path.is_dir() {
            if path.join("level-00.fbrb").is_file() {
                return name(path);
            }
            return levelcheck::stage_level(path).map(|l| l.to_ascii_lowercase());
        }
        let file = name(path)?;
        let is_level_bundle = KINDS_FILES.contains(&file.as_str());
        let parent = path.parent()?;
        let in_levels = parent.parent().and_then(name).is_some_and(|n| n == "levels");
        (is_level_bundle && in_levels).then(|| name(parent)).flatten()
    }

    /// Whether a run is going.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// Starts the inspection (and the comparison) on a worker thread.
    pub fn start(&mut self) {
        let (tx, rx) = channel();
        let game = self.game.clone();
        let stage = self.stage.clone();
        let server = self.server.clone();
        let level = self.level.clone();
        let other = self.compare_with.clone();
        let deep = self.deep;
        std::thread::spawn(move || {
            let _ = tx.send(run(
                &game,
                stage.as_deref(),
                server.as_deref(),
                &level,
                other.as_deref(),
                deep,
            ));
        });
        self.running = Some(rx);
        self.error = None;
    }

    /// Takes a finished run's result (`true`: one arrived).
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.running else { return false };
        match rx.try_recv() {
            Ok(done) => {
                self.running = None;
                match done {
                    Ok((r, c)) => {
                        self.report = Some(r);
                        self.comparison = c.map(|x| x.1);
                    }
                    Err(e) => self.error = Some(e),
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.running = None;
                self.error = Some("the inspection stopped without a report".into());
                true
            }
        }
    }

    /// Draws the view.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        if self.poll() {
            ui.ctx().request_repaint();
        }
        if self.busy() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        ui.heading(TITLE);
        ui.label(
            RichText::new(
                "Whether a built or installed level is wired into the game copy: registration, bundles, references, \
                 menus, shaders, path data, mode layer.",
            )
            .color(p.ink_muted),
        );
        ui.add_space(6.0);
        self.controls(ui, p);
        ui.separator();
        if let Some(e) = &self.error {
            ui.label(RichText::new(format!("The inspection failed: {e}")).color(p.status_error));
        }
        let Some(r) = self.report.clone() else {
            if !self.busy() {
                ui.label(RichText::new("Choose a level and press Inspect.").color(p.ink_muted));
            }
            return;
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            self.summary(ui, p, &r);
            ui.add_space(4.0);
            egui::CollapsingHeader::new("Findings")
                .default_open(true)
                .show(ui, |ui| self.findings(ui, p, &r));
            if let Some(c) = &self.comparison {
                egui::CollapsingHeader::new(format!("Compare: {} against {}", c.a, c.b))
                    .default_open(true)
                    .show(ui, |ui| comparison(ui, p, c));
            }
            egui::CollapsingHeader::new("Registration").show(ui, |ui| registration(ui, p, &r));
            egui::CollapsingHeader::new("Bundles").show(ui, |ui| bundles(ui, p, &r));
            egui::CollapsingHeader::new("Facts").show(ui, |ui| facts(ui, p, &r));
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Level");
            egui::ComboBox::from_id_salt("levelcheck level")
                .selected_text(self.level.to_ascii_uppercase())
                .show_ui(ui, |ui| {
                    for l in &self.levels {
                        ui.selectable_value(&mut self.level, l.clone(), l.to_ascii_uppercase());
                    }
                });
            let mut on = self.compare_with.is_some();
            if ui
                .checkbox(&mut on, "Compare with")
                .on_hover_text("Set another level beside this one (DICE's stock level, or another build) and list the wiring that differs")
                .changed()
            {
                self.compare_with = on.then(|| self.levels.first().cloned().unwrap_or_default());
            }
            if let Some(other) = self.compare_with.as_mut() {
                egui::ComboBox::from_id_salt("levelcheck other")
                    .selected_text(other.to_ascii_uppercase())
                    .show_ui(ui, |ui| {
                        for l in &self.levels {
                            ui.selectable_value(other, l.clone(), l.to_ascii_uppercase());
                        }
                    });
            }
            ui.checkbox(&mut self.deep, "Deep checks")
                .on_hover_text("Also every mesh the level reaches against its shader databases (reads the common bundles: a minute or more)");
            let busy = self.busy();
            if ui.add_enabled(!busy && !self.level.is_empty(), egui::Button::new("Inspect")).clicked() {
                self.start();
            }
            if busy {
                ui.spinner();
                ui.label(RichText::new("Reading the bundles...").color(p.ink_muted));
            }
            if let Some(r) = &self.report
                && ui.button("Copy JSON").on_hover_text("The report as `bfbc2 levelcheck --json` prints it").clicked()
            {
                ui.ctx().copy_text(r.to_json());
            }
        });
        if let Some(s) = &self.stage {
            ui.label(RichText::new(format!("With the stage {}", s.display())).color(p.ink_muted));
        }
    }

    fn summary(&mut self, ui: &mut egui::Ui, p: &Palette, r: &Report) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{} ({}, {})", r.level, r.era, r.origin)).strong());
            for (k, s) in Severity::WORST_FIRST.into_iter().enumerate() {
                let n = r.counts.get(k).copied().unwrap_or(0);
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                shape(ui.painter(), rect.center(), 5.5, s, colour(p, s));
                if let Some(on) = self.show.get_mut(k) {
                    ui.checkbox(on, RichText::new(format!("{n} {}", s.word())).color(colour(p, s)));
                }
            }
            let verdict = if r.ok() {
                ("Playable", p.status_ok)
            } else {
                ("Not playable as installed", p.status_error)
            };
            ui.label(RichText::new(verdict.0).strong().color(verdict.1));
        });
    }

    fn findings(&self, ui: &mut egui::Ui, p: &Palette, r: &Report) {
        let mut shown = 0;
        for (k, f) in r.findings.iter().enumerate() {
            let i = Severity::WORST_FIRST.iter().position(|s| *s == f.severity).unwrap_or(3);
            if !self.show.get(i).copied().unwrap_or(true) {
                continue;
            }
            shown += 1;
            ui.push_id(("levelcheck finding", k), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    shape(ui.painter(), rect.center(), 5.5, f.severity, colour(p, f.severity));
                    ui.label(RichText::new(word(f.severity)).strong().color(colour(p, f.severity)));
                    ui.label(RichText::new(&f.code).monospace().color(p.ink_muted))
                        .on_hover_text(format!("Rests on {}", f.spec.join(", ")));
                    ui.label(RichText::new(&f.title).strong().color(p.ink));
                });
                ui.indent("body", |ui| {
                    ui.label(RichText::new(&f.what).color(p.ink));
                    ui.label(RichText::new(format!("Where: {}", f.place)).color(p.ink_muted));
                    if f.severity > Severity::Info {
                        ui.label(RichText::new(format!("Fix: {}", f.fix)).color(p.ink_muted));
                    }
                    if let Some(a) = &f.crash_at {
                        ui.label(RichText::new(format!("The game stops at {a}.")).color(p.ink_muted));
                    }
                    if !f.guarded_by.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "OPFOR's host guards it: {} (an unpatched game still crashes)",
                                f.guarded_by.join("; ")
                            ))
                            .color(p.status_info),
                        );
                    }
                });
                ui.add_space(4.0);
            });
        }
        if shown == 0 {
            ui.label(RichText::new("Nothing to show at the severities chosen.").color(p.ink_muted));
        }
    }
}

/// The level bundles' file names (`level-00.fbrb` ...).
const KINDS_FILES: [&str; 4] = ["level-00.fbrb", "terrain-00.fbrb", "ingame-00.fbrb", "loader-00.fbrb"];

fn run(game: &Path, stage: Option<&Path>, server: Option<&Path>, level: &str, other: Option<&str>, deep: bool) -> Done {
    let mut inst = Install::open(game, "the game copy");
    if let Some(s) = stage {
        inst = inst.with_stage(s, level).map_err(|e| format!("{}: {e}", s.display()))?;
    }
    let opts = Options {
        server: server.map(|s| Install::open(s, "the server copy")),
        deep,
    };
    let r = levelcheck::inspect(&inst, level, &opts);
    let c = other.map(|o| {
        let b = levelcheck::inspect(&Install::open(game, "the game copy"), o, &opts);
        let c = levelcheck::compare(&r, &b);
        (b, c)
    });
    Ok((r, c))
}

/// A severity's word, capitalised.
#[must_use]
pub fn word(s: Severity) -> &'static str {
    match s {
        Severity::Crash => "Crash",
        Severity::Broken => "Broken",
        Severity::Warning => "Warning",
        Severity::Info => "Info",
    }
}

/// A severity's colour in the editor's palette.
#[must_use]
pub fn colour(p: &Palette, s: Severity) -> Color32 {
    match s {
        Severity::Crash | Severity::Broken => p.status_error,
        Severity::Warning => p.status_warn,
        Severity::Info => p.status_info,
    }
}

/// The design's status shapes: an octagon for a crash or a broken part, a triangle for a warning, a circle for info.
fn shape(painter: &egui::Painter, c: Pos2, r: f32, s: Severity, colour: Color32) {
    let pts: Vec<Pos2> = match s {
        Severity::Crash | Severity::Broken => (0..8)
            .map(|k| {
                let a = (k as f32 + 0.5) * std::f32::consts::TAU / 8.0;
                c + Vec2::new(a.cos(), a.sin()) * r
            })
            .collect(),
        Severity::Warning => vec![
            c + Vec2::new(0.0, -r),
            c + Vec2::new(r, r * 0.8),
            c + Vec2::new(-r, r * 0.8),
        ],
        Severity::Info => {
            painter.circle_filled(c, r, colour);
            return;
        }
    };
    painter.add(egui::Shape::convex_polygon(pts, colour, Stroke::NONE));
}

fn registration(ui: &mut egui::Ui, p: &Palette, r: &Report) {
    if r.registration.is_empty() {
        ui.label(RichText::new("package.mft registers nothing for the level.").color(p.status_error));
    }
    for b in &r.registration {
        for l in b {
            ui.label(RichText::new(l).monospace().color(p.ink));
        }
        ui.add_space(2.0);
    }
    ui.label(RichText::new("bundleManifest").strong());
    if r.manifest.is_empty() {
        ui.label(RichText::new("(no line)").color(p.ink_muted));
    }
    for l in &r.manifest {
        ui.label(RichText::new(l.replace('\t', "  ")).monospace().color(p.ink));
    }
}

fn bundles(ui: &mut egui::Ui, p: &Palette, r: &Report) {
    egui::Grid::new("levelcheck bundles").striped(true).show(ui, |ui| {
        for h in ["Kind", "Bundle", "Own", "Entries", "Partitions", "File size", "Payload"] {
            ui.label(RichText::new(h).strong());
        }
        ui.end_row();
        for b in &r.bundles {
            ui.label(&b.kind);
            ui.label(
                RichText::new(&b.name)
                    .monospace()
                    .color(if b.present { p.ink } else { p.status_error }),
            );
            ui.label(if b.own { "own" } else { "loads" });
            ui.label(b.entries.to_string());
            ui.label(b.partitions.to_string());
            ui.label(if b.present { size(b.bytes) } else { "missing".into() });
            ui.label(size(b.payload));
            ui.end_row();
        }
    });
}

fn facts(ui: &mut egui::Ui, p: &Palette, r: &Report) {
    egui::Grid::new("levelcheck facts").striped(true).show(ui, |ui| {
        for (k, v) in &r.facts {
            ui.label(RichText::new(k).color(p.ink_muted));
            ui.label(RichText::new(v).color(p.ink));
            ui.end_row();
        }
    });
}

fn comparison(ui: &mut egui::Ui, p: &Palette, c: &Comparison) {
    if c.differences.is_empty() {
        ui.label(RichText::new("The two levels are wired the same way.").color(p.status_ok));
        return;
    }
    egui::Grid::new("levelcheck compare").striped(true).show(ui, |ui| {
        ui.label(RichText::new("What").strong());
        ui.label(RichText::new(&c.a).strong());
        ui.label(RichText::new(&c.b).strong());
        ui.end_row();
        for d in &c.differences {
            ui.label(RichText::new(&d.what).color(p.ink));
            ui.label(RichText::new(&d.a).color(p.ink_muted));
            ui.label(RichText::new(&d.b).color(p.ink_muted));
            ui.end_row();
        }
    });
}

fn size(n: u64) -> String {
    #[allow(clippy::cast_precision_loss, reason = "a size shown to one decimal")]
    let mb = n as f64 / 1_048_576.0;
    if mb >= 1.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: LVCHK-CMP-1
    #[test]
    #[allow(clippy::panic, reason = "a test")]
    fn the_view_draws_a_report_and_a_comparison() {
        let tokens = crate::theme::Tokens::embedded().unwrap_or_else(|e| panic!("{e:?}"));
        let p = Palette::new(tokens, crate::theme::ThemeId::Dark);
        let mut v = LevelCheckView::new(Path::new("no such folder"), "mp_001");
        assert_eq!(v.levels, Vec::<String>::new());
        let mut r = Report {
            tool: "levelcheck".into(),
            version: levelcheck::VERSION,
            level: "MP_001".into(),
            source: "a test".into(),
            era: "bfbc2".into(),
            origin: "dice".into(),
            bundles: Vec::new(),
            registration: vec![vec!["BundleSource game:levels/mp_001/level-00.fbrb".into()]],
            manifest: Vec::new(),
            facts: [("era".to_owned(), "bfbc2".to_owned())].into_iter().collect(),
            findings: Vec::new(),
            counts: [0; 4],
        };
        v.report = Some(r.clone());
        r.level = "MP_002".into();
        r.counts = [1, 0, 0, 0];
        v.comparison = Some(levelcheck::compare(v.report.as_ref().unwrap_or(&r), &r));
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            v.ui(ui, &p);
        });
        assert!(!out.shapes.is_empty(), "the view drew nothing");
        out.textures_delta.clear();
        assert!(v.report.is_some());
        assert_eq!(
            LevelCheckView::handles(Path::new("C:/g/Package/levels/mp_009cq/level-00.fbrb")).as_deref(),
            Some("mp_009cq")
        );
        assert_eq!(
            LevelCheckView::handles(Path::new("C:/g/Package/levels/mp_009cq/x.res")),
            None
        );
    }
}
