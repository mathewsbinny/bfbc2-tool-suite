//! The asset viewer's "Menus & HUD (APT)" panel (round AV-P17; the read-only half of UI0-UI3): any APT movie - a
//! BFBC2 PC menu or HUD, or the Xbox 360 movies of BFBC1, BF1943 and Onslaught - shown as its timeline and the
//! display list of a frame (drawn from the movie's own geometry; images and sprites as labelled outlines), its
//! characters, its byte code (every stream disassembled, the `DefineFunction2` headers with the exchanged-header
//! check), what it asks of the engine (flagged against the exe's table and XBM34-0's census), its strings and
//! localization keys, its platform compares, and Compare: a second movie side by side.
//!
//! The data is [`bc2_menu::aptview`]'s (the same `bfbc2 aptview` writes as JSON); this module only draws it, in the
//! suite's design language ([`crate::theme`]). It plugs into the asset viewer's framework through [`hook`]: a
//! panel with an id, a title, the assets it accepts, its drawing and its JSON.

pub mod hook;
mod stage;

use bc2_menu::aptview::{
    self, Bindings, ChangeKind, Context, Detail, Diff, Item, StreamKind, Verdict, View, diff, fn2_flag_names,
};
use bc2_menu::common::Members;
use eframe::egui::{self, Color32, RichText, TextStyle};

use crate::theme::Palette;

/// The panel's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    /// Header, notes, imports and exports.
    #[default]
    Overview,
    /// Frames, labels, items and the stage.
    Timeline,
    /// The character table.
    Characters,
    /// Streams, functions, constants.
    Code,
    /// Extern reads, `FSCommands`, events.
    Engine,
    /// Strings, localization keys, platform compares.
    Strings,
    /// Two movies side by side.
    Compare,
}

impl Tab {
    const ALL: [(Self, &'static str, &'static str); 7] = [
        (
            Self::Overview,
            "Overview",
            "The movie's size, frame rate, imports, exports and anything wrong with it",
        ),
        (
            Self::Timeline,
            "Timeline",
            "Frames and frame labels; the stage drawn as it stands at the selected frame",
        ),
        (
            Self::Characters,
            "Characters",
            "Shapes, text fields, fonts, sprites, images and sounds of the movie",
        ),
        (
            Self::Code,
            "Code",
            "The ActionScript byte code: every action and function disassembled",
        ),
        (
            Self::Engine,
            "Engine",
            "What the movie asks of the game: extern values, FSCommands, events",
        ),
        (
            Self::Strings,
            "Strings",
            "The movie's texts, its localization keys and its platform checks",
        ),
        (
            Self::Compare,
            "Compare",
            "A second movie side by side: what differs in functions, names, labels, texts",
        ),
    ];
}

/// The panel.
#[derive(Default)]
pub struct AptPanel {
    /// The movie shown.
    pub view: Option<View>,
    /// The second movie of Compare.
    pub other: Option<View>,
    /// The differences of the two.
    pub diff: Option<Diff>,
    /// The last error, in words.
    pub error: Option<String>,
    /// The tab shown.
    pub tab: Tab,
    /// The timeline shown (0: the movie's).
    pub timeline: usize,
    /// The frame shown.
    pub frame: usize,
    /// The character selected.
    pub character: Option<u32>,
    /// The stream selected.
    pub stream: usize,
    /// The list filter.
    pub filter: String,
    /// The engine names' table and census.
    pub bindings: Option<Bindings>,
    /// The typed movie, compare movie, exe and census paths.
    pub inputs: [String; 4],
    /// The Overview's "show the stage's outlines only" switch.
    pub outlines: bool,
}

impl AptPanel {
    /// The movie of a resource's members (the asset browser's entry).
    pub fn open_members(&mut self, label: &str, members: &Members) {
        let cx = Context {
            bindings: self.bindings.as_ref(),
            loc: None,
        };
        self.set(View::from_members(label, members, &cx).map_err(|e| e.to_string()));
    }

    /// A movie named as `bfbc2 aptview` names one (a file, `bundle.fbrb:name`, ...).
    pub fn open(&mut self, spec: &str) {
        let cx = Context {
            bindings: self.bindings.as_ref(),
            loc: None,
        };
        self.set(View::load(spec.trim(), None, &cx).map_err(|e| e.to_string()));
    }

    /// The second movie of Compare.
    pub fn open_other(&mut self, spec: &str) {
        let cx = Context {
            bindings: self.bindings.as_ref(),
            loc: None,
        };
        match View::load(spec.trim(), None, &cx) {
            Ok(v) => {
                self.diff = self.view.as_ref().map(|a| diff(a, &v));
                self.other = Some(v);
                self.error = None;
                self.tab = Tab::Compare;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn set(&mut self, v: Result<View, String>) {
        match v {
            Ok(v) => {
                self.diff = self.other.as_ref().map(|b| diff(&v, b));
                self.view = Some(v);
                self.error = None;
                self.timeline = 0;
                self.frame = 0;
                self.character = None;
                self.stream = 0;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The exe's table and the census (either may be empty); the movies shown are read again.
    pub fn load_bindings(&mut self, exe: &str, census: &str) {
        let mut b = Bindings::default();
        let r = (|| {
            if !exe.trim().is_empty() {
                b.read_exe(exe.trim())?;
            }
            if !census.trim().is_empty() {
                b.read_census(census.trim())?;
            }
            Ok::<(), aptview::ViewError>(())
        })();
        match r {
            Ok(()) => {
                self.bindings = Some(b);
                let (a, o) = (
                    self.view.as_ref().map(|v| v.label.clone()),
                    self.other.as_ref().map(|v| v.label.clone()),
                );
                if let Some(a) = a {
                    self.open(&a);
                }
                if let Some(o) = o {
                    self.open_other(&o);
                }
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// The panel's JSON: the movie (with the selected frame's display list), and Compare's.
    #[must_use]
    pub fn json(&self) -> serde_json::Value {
        let a = self.view.as_ref().map(|v| v.to_json(Some(self.frame)));
        match (&self.other, &self.diff) {
            (Some(b), Some(d)) => serde_json::json!({ "a": a, "b": b.to_json(Some(self.frame)), "diff": d }),
            _ => a.unwrap_or(serde_json::Value::Null),
        }
    }

    /// The panel's contents.
    pub fn ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        self.open_bar(ui, p);
        if let Some(e) = &self.error {
            ui.colored_label(p.status_error, e);
        }
        let Some(v) = self.view.take() else {
            ui.add_space(8.0);
            ui.colored_label(
                p.ink_muted,
                "Open a menu or HUD movie: a .res, a .apt (its .const beside it), <bundle.fbrb>:<name> or a name \
                 from the main menu bundle. PC and Xbox 360 movies both read.",
            );
            return;
        };
        ui.horizontal_wrapped(|ui| {
            for (t, name, help) in Tab::ALL {
                if ui.selectable_label(self.tab == t, name).on_hover_text(help).clicked() {
                    self.tab = t;
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("apt panel")
            .auto_shrink([false, false])
            .show(ui, |ui| match self.tab {
                Tab::Overview => overview(ui, p, &v),
                Tab::Timeline => self.timeline_tab(ui, p, &v),
                Tab::Characters => self.characters_tab(ui, p, &v),
                Tab::Code => self.code_tab(ui, p, &v),
                Tab::Engine => Self::engine_tab(ui, p, &v),
                Tab::Strings => self.strings_tab(ui, p, &v),
                Tab::Compare => self.compare_tab(ui, p),
            });
        self.view = Some(v);
    }

    fn open_bar(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let rows = [
            (
                "Movie",
                "Open",
                "A menu .res, a .apt, <bundle.fbrb>:<name> or a main menu name",
            ),
            (
                "Compare with",
                "Compare",
                "A second movie: the Xbox 360 original, or the movie before a patch",
            ),
            (
                "BFBC2Game.exe",
                "",
                "The PC exe: each engine name is checked against its name table",
            ),
            (
                "Census",
                "Load",
                "XBM34-0's trace.json: names battlefield-opfor's host answers",
            ),
        ];
        let mut clicked = None;
        egui::Grid::new("apt open").num_columns(3).show(ui, |ui| {
            for (k, ((label, button, help), input)) in rows.iter().zip(self.inputs.iter_mut()).enumerate() {
                ui.label(*label).on_hover_text(*help);
                ui.add(egui::TextEdit::singleline(input).desired_width(420.0))
                    .on_hover_text(*help);
                if !button.is_empty() && ui.button(*button).clicked() {
                    clicked = Some(k);
                }
                ui.end_row();
            }
        });
        let [movie, other, exe, census] = self.inputs.clone();
        match clicked {
            Some(0) => self.open(&movie),
            Some(1) => self.open_other(&other),
            Some(_) => self.load_bindings(&exe, &census),
            None => {}
        }
        if let Some(b) = &self.bindings {
            ui.colored_label(
                p.ink_muted,
                format!(
                    "Engine names checked against {} ({} names){}",
                    b.exe.as_deref().unwrap_or("no exe"),
                    b.table.len(),
                    b.census_file
                        .as_ref()
                        .map_or(String::new(), |c| format!(" and the census {c}"))
                ),
            );
        }
    }

    fn timeline_tab(&mut self, ui: &mut egui::Ui, p: &Palette, v: &View) {
        help(
            ui,
            p,
            "Pick a timeline and a frame: the stage shows every object placed at that frame (frames 0 to \
                     the selected one applied in order). Shapes are drawn from the movie's geometry; images, text \
                     fields and sprites as outlines with their names.",
        );
        self.timeline = self.timeline.min(v.timelines.len().saturating_sub(1));
        let Some(t) = v.timelines.get(self.timeline) else {
            return;
        };
        ui.horizontal(|ui| {
            egui::ComboBox::from_label("Timeline")
                .selected_text(&t.title)
                .show_ui(ui, |ui| {
                    for (k, tl) in v.timelines.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.timeline,
                            k,
                            format!("{} ({} frames)", tl.title, tl.frames.len()),
                        );
                    }
                });
            let last = t.frames.len().saturating_sub(1);
            self.frame = self.frame.min(last);
            ui.add(egui::Slider::new(&mut self.frame, 0..=last).text("Frame"));
            ui.checkbox(&mut self.outlines, "Outlines only");
        });
        let labels: Vec<(usize, &String)> = t
            .frames
            .iter()
            .flat_map(|f| f.labels.iter().map(move |l| (f.index, l)))
            .collect();
        if !labels.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Labels:");
                for (f, l) in labels {
                    if ui.small_button(format!("{l} ({f})")).clicked() {
                        self.frame = f;
                    }
                }
            });
        }
        let dl = v.display_list(self.timeline, self.frame);
        stage::draw(ui, p, v, &dl, self.outlines);
        ui.label(RichText::new(format!("Display list at frame {} ({} objects)", self.frame, dl.len())).strong());
        egui::Grid::new("apt dl").striped(true).num_columns(5).show(ui, |ui| {
            for h in ["Depth", "Character", "Name", "Position", "Since frame"] {
                ui.label(RichText::new(h).color(p.ink_muted));
            }
            ui.end_row();
            for o in &dl {
                ui.monospace(o.depth.to_string());
                let kind = u32::try_from(o.character)
                    .ok()
                    .and_then(|c| v.character(c))
                    .map_or("?", |c| c.kind);
                if ui.link(format!("{} ({kind})", o.character)).clicked() {
                    self.character = u32::try_from(o.character).ok();
                    self.tab = Tab::Characters;
                }
                ui.label(o.name.as_deref().unwrap_or(""));
                ui.monospace(format!("{:.1}, {:.1}", o.x, o.y));
                ui.monospace(o.since.to_string());
                ui.end_row();
            }
        });
        if let Some(f) = t.frames.get(self.frame) {
            ui.label(RichText::new(format!("Items of frame {}", f.index)).strong());
            for it in &f.items {
                let line = match it {
                    Item::Action { code } => format!("action: the stream at {code:#x}"),
                    Item::Label { name, .. } => format!("label \"{name}\""),
                    Item::Place {
                        flags,
                        depth,
                        character,
                        name,
                        x,
                        y,
                        ..
                    } => format!(
                        "{} depth {depth}{} at {x:.1}, {y:.1}{} (flags {flags:#x})",
                        if flags & 1 != 0 { "move" } else { "place" },
                        if flags & 2 != 0 {
                            format!(" character {character}")
                        } else {
                            String::new()
                        },
                        name.as_ref().map_or(String::new(), |n| format!(" as \"{n}\""))
                    ),
                    Item::Remove { depth } => format!("remove depth {depth}"),
                    Item::Background { colour } => format!("background colour {colour:#010x}"),
                    Item::InitAction { sprite, code } => {
                        format!("init action of sprite {sprite}: the stream at {code:#x}")
                    }
                    Item::Unknown { kind, at } => format!("an item of unknown type {kind} at {at:#x}"),
                };
                let code = match it {
                    Item::Action { code } | Item::InitAction { code, .. } => Some(*code),
                    _ => None,
                };
                if let Some(c) = code {
                    if ui.link(line).on_hover_text("Show this stream's disassembly").clicked() {
                        self.stream = v.streams.iter().position(|s| s.start == c).unwrap_or(0);
                        self.tab = Tab::Code;
                    }
                } else {
                    ui.monospace(line);
                }
            }
        }
    }

    fn characters_tab(&mut self, ui: &mut egui::Ui, p: &Palette, v: &View) {
        help(
            ui,
            p,
            "Every character of the movie's table. An image's pixels are an entry of the menu's texture \
                     atlas (its texture id); a sprite has its own timeline.",
        );
        ui.columns(2, |cols| {
            let [l, r] = cols else { return };
            egui::ScrollArea::vertical()
                .id_salt("apt chars")
                .max_height(520.0)
                .show(l, |ui| {
                    for c in &v.characters {
                        let sel = self.character == Some(c.id);
                        if ui.selectable_label(sel, format!("{:>4}  {}", c.id, c.kind)).clicked() {
                            self.character = Some(c.id);
                        }
                    }
                });
            let Some(c) = self.character.and_then(|id| v.character(id)) else {
                r.colored_label(p.ink_muted, "Pick a character.");
                return;
            };
            r.label(RichText::new(format!("Character {} - {} at {:#x}", c.id, c.kind, c.at)).strong());
            match &c.detail {
                Detail::Shape { bounds, parts } => {
                    r.label(format!("Bounds {bounds:?}; {} geometry part(s)", parts.len()));
                    for g in parts {
                        r.monospace(format!(
                            "{} x{} colour {:#010x}{}",
                            g.kind,
                            g.count,
                            g.colour,
                            g.image.map_or(String::new(), |i| format!(" image {i}"))
                        ));
                    }
                    stage::draw_character(r, p, v, c.id);
                }
                Detail::Text {
                    bounds,
                    font,
                    initial,
                    variable,
                    ..
                } => {
                    r.label(format!("Text field: bounds {bounds:?}, font {font}"));
                    r.label(format!("Initial text: {}", initial.as_deref().unwrap_or("(none)")));
                    r.label(format!("Variable: {}", variable.as_deref().unwrap_or("(none)")));
                }
                Detail::Font { name, glyphs } => {
                    r.label(format!("Font \"{}\", {glyphs} glyph(s)", name.as_deref().unwrap_or("")));
                }
                Detail::Sprite { frames } => {
                    r.label(format!("Sprite of {frames} frame(s)"));
                    if r.button("Show its timeline").clicked() {
                        self.timeline = v.timelines.iter().position(|t| t.owner == c.id).unwrap_or(0);
                        self.frame = 0;
                        self.tab = Tab::Timeline;
                    }
                }
                Detail::Image { texture } => {
                    r.label(format!(
                        "Image: texture {texture} of the menu's atlas (atlas_meta.dbx TextureFile)"
                    ));
                }
                Detail::Sound { id } => {
                    r.label(format!("Sound {id}"));
                }
                Detail::Movie { frames } => {
                    r.label(format!("The movie itself, {frames} frame(s)"));
                }
                Detail::StaticText { bounds, records } => {
                    r.label(format!("Static text: bounds {bounds:?}, {records} record(s)"));
                }
                Detail::Other { kind } => {
                    r.label(format!(
                        "Type {kind}: not shown (buttons, morphs and videos are not in BFBC2's movies)"
                    ));
                }
            }
        });
    }

    fn code_tab(&mut self, ui: &mut egui::Ui, p: &Palette, v: &View) {
        help(
            ui,
            p,
            "Every action stream disassembled. DefineFunction2 shows its register count and flags: a \
                     movie converted from the Xbox 360 with the two exchanged (spec APT-CODE-8) runs its functions \
                     with the wrong registers on the PC.",
        );
        if v.fn2_exchanged.1 > 0 {
            let (x, n) = v.fn2_exchanged;
            let c = if x * 10 >= n * 9 { p.status_error } else { p.ink_muted };
            ui.colored_label(c, format!("{x} of {n} DefineFunction2 headers read exchanged"));
        }
        egui::CollapsingHeader::new(format!("Functions ({})", v.functions.len()))
            .default_open(false)
            .show(ui, |ui| {
                egui::Grid::new("apt fns").striped(true).num_columns(5).show(ui, |ui| {
                    for h in ["Name", "Parameters", "Registers", "Flags", "Size"] {
                        ui.label(RichText::new(h).color(p.ink_muted));
                    }
                    ui.end_row();
                    for f in &v.functions {
                        if ui.link(&f.name).clicked() {
                            self.stream = v.streams.iter().position(|s| s.start == f.body).unwrap_or(0);
                        }
                        ui.monospace(f.params.join(", "));
                        let regs = f.registers.map_or("-".to_owned(), |r| r.to_string());
                        let flags = f
                            .flags
                            .map_or("-".to_owned(), |x| format!("{x:#06x} {}", fn2_flag_names(x).join(" ")));
                        if f.exchanged {
                            ui.colored_label(p.status_warn, regs)
                                .on_hover_text("Register count above the flags: the two read exchanged (APT-CODE-8)");
                            ui.colored_label(p.status_warn, flags);
                        } else {
                            ui.monospace(regs);
                            ui.monospace(flags);
                        }
                        ui.monospace(format!("{} B, {} ins", f.size, f.instructions));
                        ui.end_row();
                    }
                });
            });
        egui::CollapsingHeader::new(format!(
            "Constants ({}) and pools ({})",
            v.constants.len(),
            v.pools.len()
        ))
        .default_open(false)
        .show(ui, |ui| {
            for (k, c) in v.constants.iter().enumerate().take(4000) {
                ui.monospace(format!("{k:>5}  {c}"));
            }
            for pl in &v.pools {
                ui.monospace(format!("pool at {:#x}: {}", pl.at, pl.constants.join(", ")));
            }
        });
        if v.streams.is_empty() {
            return;
        }
        self.stream = self.stream.min(v.streams.len() - 1);
        let Some(s) = v.streams.get(self.stream) else { return };
        let name = |s: &aptview::Stream| match &s.kind {
            StreamKind::FrameAction { owner, frame } => {
                format!("{:#x} frame {frame} of {}", s.start, owner_name(*owner))
            }
            StreamKind::InitAction { sprite, .. } => format!("{:#x} init action of sprite {sprite}", s.start),
            StreamKind::ClipEvent { depth, frame, owner } => {
                format!(
                    "{:#x} clip event, depth {depth}, frame {frame} of {}",
                    s.start,
                    owner_name(*owner)
                )
            }
            StreamKind::Function { name } => format!("{:#x} function {name}", s.start),
            StreamKind::Other => format!("{:#x}", s.start),
        };
        ui.horizontal(|ui| {
            egui::ComboBox::from_label("Stream")
                .selected_text(name(s))
                .width(420.0)
                .show_ui(ui, |ui| {
                    for (k, s) in v.streams.iter().enumerate() {
                        ui.selectable_value(&mut self.stream, k, name(s));
                    }
                });
            ui.label("Find");
            ui.text_edit_singleline(&mut self.filter);
        });
        let want = self.filter.to_lowercase();
        for i in &s.instructions {
            let line = format!("{:06X}  {} {}", i.at, i.name, i.arg);
            if !want.is_empty() && !line.to_lowercase().contains(&want) {
                continue;
            }
            if let Some(f) = i.defines.and_then(|k| v.functions.get(k)) {
                let head = format!(
                    "{line}  {}({}){}",
                    f.name,
                    f.params.join(", "),
                    f.registers.map_or(String::new(), |r| format!(
                        "  registers={r} flags={:#06x}",
                        f.flags.unwrap_or(0)
                    ))
                );
                if ui
                    .link(RichText::new(head).monospace())
                    .on_hover_text("Show the function's body")
                    .clicked()
                {
                    self.stream = v.streams.iter().position(|x| x.start == f.body).unwrap_or(self.stream);
                }
            } else {
                ui.monospace(line);
            }
        }
    }

    fn engine_tab(ui: &mut egui::Ui, p: &Palette, v: &View) {
        help(
            ui,
            p,
            "The names the movie asks of the game. With BFBC2Game.exe and the census given above, each is \
                     flagged: registered (the PC exe answers it), host (battlefield-opfor's host answers it) or \
                     unbound (nothing answers it: reading an unbound extern can crash the game).",
        );
        egui::Grid::new("apt engine")
            .striped(true)
            .num_columns(5)
            .show(ui, |ui| {
                for h in ["Kind", "Name", "Uses", "On the PC", "Census"] {
                    ui.label(RichText::new(h).color(p.ink_muted));
                }
                ui.end_row();
                for e in &v.engine {
                    ui.label(e.kind).on_hover_text(aptview::kind_help(e.kind));
                    ui.monospace(&e.name);
                    ui.monospace(format!(
                        "{}{}",
                        e.uses.len(),
                        e.handler.as_ref().map_or(String::new(), |h| format!(" ({h})"))
                    ));
                    let c = match e.binding.verdict {
                        Verdict::Registered => p.status_ok,
                        Verdict::HostFed => p.status_info,
                        Verdict::NoGetterCase => p.status_warn,
                        Verdict::Unbound => p.status_error,
                        Verdict::NotChecked => p.ink_muted,
                    };
                    let extra = e.binding.id.map_or(String::new(), |i| format!(" (id {i:#x})"));
                    ui.colored_label(c, format!("{}{extra}", e.binding.verdict.words()))
                        .on_hover_text(e.binding.getter_case.as_deref().unwrap_or("no getter case read"));
                    let census: Vec<String> = e
                        .binding
                        .census
                        .iter()
                        .map(|r| format!("{} {}: {}", r.era, r.movie, r.side))
                        .collect();
                    ui.label(census.join("; ")).on_hover_text(
                        e.binding
                            .census
                            .iter()
                            .map(|r| r.notes.as_str())
                            .collect::<Vec<_>>()
                            .join("\n"),
                    );
                    ui.end_row();
                }
            });
    }

    fn strings_tab(&mut self, ui: &mut egui::Ui, p: &Palette, v: &View) {
        help(
            ui,
            p,
            "The movie's texts with their use counts. ID_ texts are localization keys (the game shows \
                     their translation). Platform checks are where the movie compares extern.platform with \
                     \"Xenon\", \"Ps3\" or \"Win32\".",
        );
        for c in &v.platform_checks {
            ui.colored_label(
                p.status_info,
                format!(
                    "platform check at {:#x}: \"{}\"{}{}",
                    c.at,
                    c.value,
                    if c.reads_platform { " (reads platform)" } else { "" },
                    c.compare.as_ref().map_or(String::new(), |x| format!(", {x}"))
                ),
            );
        }
        ui.horizontal(|ui| {
            ui.label("Find");
            ui.text_edit_singleline(&mut self.filter);
        });
        let want = self.filter.to_lowercase();
        egui::Grid::new("apt strings")
            .striped(true)
            .num_columns(3)
            .show(ui, |ui| {
                for h in ["Text", "Uses", "Localization"] {
                    ui.label(RichText::new(h).color(p.ink_muted));
                }
                ui.end_row();
                for s in v
                    .strings
                    .iter()
                    .filter(|s| want.is_empty() || s.text.to_lowercase().contains(&want))
                    .take(5000)
                {
                    ui.monospace(&s.text);
                    ui.monospace(s.uses.to_string());
                    if s.loc_key {
                        ui.colored_label(p.accent_text, s.loc_text.as_deref().unwrap_or("key"));
                    } else {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
    }

    fn compare_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        help(
            ui,
            p,
            "Open a second movie above (Compare with): the Xbox 360 original of a converted movie, or the \
                     movie before a patch. Functions match by name, engine names by kind and name, labels by \
                     timeline, strings by text.",
        );
        let (Some(b), Some(d)) = (&self.other, &self.diff) else {
            ui.colored_label(p.ink_muted, "No second movie open.");
            return;
        };
        ui.label(format!("{}  vs  {}: {} difference(s)", d.a, b.label, d.len()));
        for (part, rows) in [
            ("Header", &d.header),
            ("Functions", &d.functions),
            ("Engine names", &d.engine),
            ("Frame labels", &d.labels),
            ("Strings", &d.strings),
        ] {
            egui::CollapsingHeader::new(format!("{part} ({})", rows.len()))
                .default_open(!rows.is_empty() && rows.len() < 50)
                .show(ui, |ui| {
                    for c in rows {
                        let (col, tag) = match c.kind {
                            ChangeKind::Added => (p.view_diff_added, "+"),
                            ChangeKind::Removed => (p.view_diff_removed, "-"),
                            ChangeKind::Changed => (p.view_diff_changed, "~"),
                        };
                        ui.colored_label(
                            col,
                            format!(
                                "{tag} {}: {}  ->  {}",
                                c.key,
                                c.a.as_deref().unwrap_or("-"),
                                c.b.as_deref().unwrap_or("-")
                            ),
                        );
                    }
                });
        }
    }
}

fn owner_name(o: u32) -> String {
    if o == 0 {
        "the movie".into()
    } else {
        format!("sprite {o}")
    }
}

fn help(ui: &mut egui::Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).color(p.ink_muted).text_style(TextStyle::Small));
    ui.add_space(4.0);
}

fn overview(ui: &mut egui::Ui, p: &Palette, v: &View) {
    help(
        ui,
        p,
        "The movie at a glance. Warnings name anything the panel found wrong in it.",
    );
    egui::Grid::new("apt head").num_columns(2).show(ui, |ui| {
        let rows = [
            ("Movie", v.name.clone()),
            ("From", v.label.clone()),
            ("Platform", v.platform.to_owned()),
            ("Stage", format!("{} x {} pixels", v.width, v.height)),
            ("Frame time", format!("{} ms", v.ms_per_frame)),
            ("Frames", v.timelines.first().map_or(0, |t| t.frames.len()).to_string()),
            ("Characters", v.characters.len().to_string()),
            ("Sprites", v.timelines.len().saturating_sub(1).to_string()),
            ("Functions", v.functions.len().to_string()),
            ("Engine names", v.engine.len().to_string()),
            ("Strings", v.strings.len().to_string()),
        ];
        for (k, val) in rows {
            ui.label(RichText::new(k).color(p.ink_muted));
            ui.label(val);
            ui.end_row();
        }
    });
    for n in &v.notes {
        let c: Color32 = if n.level == "warning" {
            p.status_warn
        } else {
            p.status_info
        };
        ui.colored_label(c, &n.text);
    }
    if !v.imports.is_empty() {
        ui.label(RichText::new(format!("Imports ({})", v.imports.len())).strong());
        for i in &v.imports {
            ui.monospace(format!("{} :: {} -> character {}", i.movie, i.name, i.character));
        }
    }
    if !v.exports.is_empty() {
        ui.label(RichText::new(format!("Exports ({})", v.exports.len())).strong());
        for e in &v.exports {
            ui.monospace(format!("{} = character {}", e.name, e.character));
        }
    }
}

#[cfg(test)]
mod tests;
