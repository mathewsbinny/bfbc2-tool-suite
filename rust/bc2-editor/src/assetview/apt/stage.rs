//! The APT panel's stage: a frame's display list drawn schematically - shapes from the movie's `.geo` triangles
//! and lines in their own colours, textured parts tinted (the atlas pixels are not read here), text fields and
//! static texts as their bounds with the initial text, sprites by their first frame, anything else as a marker.

use bc2_menu::aptview::{Detail, Placed, View};
use eframe::egui::{self, Color32, Mesh, Pos2, Shape, Stroke, Vec2};

use crate::theme::Palette;

/// How deep sprites inside sprites are drawn.
const MAX_NESTING: u32 = 6;

/// A 2D affine transform (Flash's: x' = a x + c y + tx, y' = b x + d y + ty).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    /// a, b, c, d.
    pub m: [f32; 4],
    /// The translation.
    pub t: [f32; 2],
}

impl Affine {
    /// A placed object's.
    #[must_use]
    pub fn of(p: &Placed) -> Self {
        Self {
            m: p.matrix,
            t: [p.x, p.y],
        }
    }

    /// `self` after `c` (a point goes through `c` first).
    #[must_use]
    pub fn then(self, c: Self) -> Self {
        let [a, b, cc, d] = self.m;
        let [ca, cb, cc2, cd] = c.m;
        Self {
            m: [a * ca + cc * cb, b * ca + d * cb, a * cc2 + cc * cd, b * cc2 + d * cd],
            t: [
                a * c.t[0] + cc * c.t[1] + self.t[0],
                b * c.t[0] + d * c.t[1] + self.t[1],
            ],
        }
    }

    /// A point.
    #[must_use]
    pub fn apply(self, x: f32, y: f32) -> [f32; 2] {
        let [a, b, c, d] = self.m;
        [a * x + c * y + self.t[0], b * x + d * y + self.t[1]]
    }
}

fn argb(c: u32) -> Color32 {
    let [a, r, g, b] = c.to_be_bytes();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

struct Canvas<'a> {
    painter: egui::Painter,
    origin: Pos2,
    scale: f32,
    p: &'a Palette,
    v: &'a View,
    outlines: bool,
}

impl Canvas<'_> {
    fn pos(&self, xy: [f32; 2]) -> Pos2 {
        self.origin + Vec2::new(xy[0], xy[1]) * self.scale
    }

    fn outline(&self, t: Affine, b: [f32; 4], colour: Color32) {
        let pts = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]
            .map(|[x, y]| self.pos(t.apply(x, y)))
            .to_vec();
        self.painter.add(Shape::closed_line(pts, Stroke::new(1.0, colour)));
    }

    fn marker(&self, t: Affine, colour: Color32) {
        let c = self.pos(t.apply(0.0, 0.0));
        self.painter.circle_stroke(c, 3.0, Stroke::new(1.0, colour));
    }

    fn character(&self, id: i32, t: Affine, depth: u32) {
        let Some(c) = u32::try_from(id).ok().and_then(|id| self.v.character(id)) else {
            self.marker(t, self.p.status_warn);
            return;
        };
        match &c.detail {
            Detail::Shape { bounds, parts } => {
                if self.outlines || parts.is_empty() {
                    self.outline(t, *bounds, self.p.ink_faint);
                    return;
                }
                for g in parts {
                    let colour = if g.kind == "textured" {
                        self.p.accent_subtle
                    } else {
                        argb(g.colour)
                    };
                    if g.kind == "lines" {
                        for [[x0, y0], [x1, y1]] in g.points.as_chunks::<2>().0 {
                            let (a, b) = (self.pos(t.apply(*x0, *y0)), self.pos(t.apply(*x1, *y1)));
                            self.painter.line_segment([a, b], Stroke::new(1.0, colour));
                        }
                        continue;
                    }
                    let mut mesh = Mesh::default();
                    for tri in g.points.as_chunks::<3>().0 {
                        let base = mesh.vertices.len() as u32;
                        for q in tri {
                            mesh.colored_vertex(self.pos(t.apply(q[0], q[1])), colour);
                        }
                        mesh.add_triangle(base, base + 1, base + 2);
                    }
                    self.painter.add(Shape::mesh(mesh));
                    if g.kind == "textured" {
                        self.outline(t, *bounds, self.p.accent);
                    }
                }
            }
            Detail::Text {
                bounds,
                initial,
                variable,
                ..
            } => {
                self.outline(t, *bounds, self.p.status_info);
                let text = initial
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .or(variable.as_deref())
                    .unwrap_or("");
                if !text.is_empty() {
                    self.painter.text(
                        self.pos(t.apply(bounds[0], bounds[1])),
                        egui::Align2::LEFT_TOP,
                        text,
                        egui::FontId::proportional(11.0),
                        self.p.ink_muted,
                    );
                }
            }
            Detail::StaticText { bounds, .. } => self.outline(t, *bounds, self.p.status_info),
            Detail::Sprite { .. } if depth < MAX_NESTING => {
                let Some(k) = self.v.timelines.iter().position(|tl| tl.owner == c.id) else {
                    return;
                };
                for o in self.v.display_list(k, 0) {
                    self.character(o.character, t.then(Affine::of(&o)), depth + 1);
                }
            }
            _ => self.marker(t, self.p.ink_faint),
        }
    }
}

fn canvas<'a>(ui: &mut egui::Ui, p: &'a Palette, v: &'a View, w: f32, h: f32, outlines: bool) -> Canvas<'a> {
    let avail = ui.available_width().clamp(160.0, 960.0);
    let scale = if w > 0.0 { avail / w } else { 1.0 };
    let size = Vec2::new(avail, (h * scale).clamp(60.0, 720.0));
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, p.ground);
    painter.rect_stroke(rect, 0.0, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
    Canvas {
        painter,
        origin: rect.min,
        scale,
        p,
        v,
        outlines,
    }
}

/// The stage at a frame: the display list over the movie's stage size.
pub fn draw(ui: &mut egui::Ui, p: &Palette, v: &View, dl: &[Placed], outlines: bool) {
    #[allow(clippy::cast_precision_loss, reason = "stage sizes in pixels")]
    let c = canvas(ui, p, v, v.width.max(1) as f32, v.height.max(1) as f32, outlines);
    for o in dl {
        c.character(o.character, Affine::of(o), 0);
    }
}

/// One character alone, fitted to its bounds.
pub fn draw_character(ui: &mut egui::Ui, p: &Palette, v: &View, id: u32) {
    let Some(ch) = v.character(id) else { return };
    let b = match &ch.detail {
        Detail::Shape { bounds, .. } | Detail::Text { bounds, .. } | Detail::StaticText { bounds, .. } => *bounds,
        _ => return,
    };
    let (w, h) = ((b[2] - b[0]).max(1.0), (b[3] - b[1]).max(1.0));
    let c = canvas(ui, p, v, w, h, false);
    let t = Affine {
        m: [1.0, 0.0, 0.0, 1.0],
        t: [-b[0], -b[1]],
    };
    c.character(i32::try_from(id).unwrap_or(-1), t, 0);
}
