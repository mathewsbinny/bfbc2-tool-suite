//! The movie's structure for the viewer: header, timelines, frame items, characters and `.geo` geometry (spec
//! APT-MOV-1, APT-CHR-1/2, APT-FRM-1, APT-GEO-1/2), read in either byte order with every pointer checked.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{Note, View, ViewError};
use crate::common::Movie;

/// The character signature after a character's type.
const SIG: u32 = 0x0987_6543;

/// The most vertices one geometry part keeps for drawing (the rest are counted only).
pub const MAX_PART_VERTICES: usize = 30_000;

/// Words of one member in its byte order.
pub(super) struct Bytes<'a> {
    pub b: &'a [u8],
    pub big: bool,
}

impl Bytes<'_> {
    pub fn u(&self, o: i64) -> Option<u32> {
        let w = self.b.get(usize::try_from(o).ok()?..)?.first_chunk::<4>()?;
        Some(if self.big {
            u32::from_be_bytes(*w)
        } else {
            u32::from_le_bytes(*w)
        })
    }
    pub fn h(&self, o: i64) -> Option<u16> {
        let w = self.b.get(usize::try_from(o).ok()?..)?.first_chunk::<2>()?;
        Some(if self.big {
            u16::from_be_bytes(*w)
        } else {
            u16::from_le_bytes(*w)
        })
    }
    pub fn f(&self, o: i64) -> Option<f32> {
        self.u(o).map(f32::from_bits)
    }
    /// The C string at `p` (Latin-1); `None` for 0 or outside.
    pub fn s(&self, p: i64) -> Option<String> {
        if p <= 0 {
            return None;
        }
        let rest = self.b.get(usize::try_from(p).ok()?..)?;
        let e = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
        Some(rest.get(..e)?.iter().map(|&c| char::from(c)).collect())
    }
}

/// An imported character.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Import {
    /// The movie it comes from.
    pub movie: String,
    /// Its export name there.
    pub name: String,
    /// The character id it takes here.
    pub character: u32,
}

/// An exported character.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Export {
    /// The export name.
    pub name: String,
    /// The character id.
    pub character: u32,
}

/// A clip event of a placed object: its flags, key and the stream it runs.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ClipEvent {
    /// The event flags.
    pub flags: u32,
    /// The key code word.
    pub key: u32,
    /// The stream's start.
    pub code: i64,
}

/// One frame item (spec APT-FRM-1).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "item", rename_all = "snake_case")]
pub enum Item {
    /// A frame action: the stream at `code`.
    Action {
        /// The stream's start.
        code: i64,
    },
    /// A frame label.
    Label {
        /// The label.
        name: String,
        /// The flags word.
        flags: u32,
        /// The frame it names.
        frame: i32,
    },
    /// Place (or move) an object at a depth.
    Place {
        /// The item's offset.
        at: i64,
        /// PlaceObject2's flags (APT-VIEW-1).
        flags: u32,
        /// The depth.
        depth: i32,
        /// The character (when the flags say it has one).
        character: i32,
        /// The 2 x 2 matrix (a, b, c, d).
        matrix: [f32; 4],
        /// The translation.
        x: f32,
        /// The translation.
        y: f32,
        /// The colour word.
        colour: u32,
        /// The ratio.
        ratio: f32,
        /// The instance name.
        name: Option<String>,
        /// The clip depth.
        clip_depth: i32,
        /// Clip events.
        clip_events: Vec<ClipEvent>,
    },
    /// Remove the object at a depth.
    Remove {
        /// The depth.
        depth: i32,
    },
    /// The background colour.
    Background {
        /// The colour word.
        colour: u32,
    },
    /// An init action for a sprite.
    InitAction {
        /// The sprite.
        sprite: i32,
        /// The stream's start.
        code: i64,
    },
    /// An item type the format does not know.
    Unknown {
        /// The type word.
        kind: u32,
        /// The item's offset.
        at: i64,
    },
}

/// One frame of a timeline.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Frame {
    /// The frame's number (from 0).
    pub index: usize,
    /// Its labels.
    pub labels: Vec<String>,
    /// Its items, in order.
    pub items: Vec<Item>,
}

/// A timeline: the movie's own (character 0) or a sprite's.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Timeline {
    /// The owner's character id (0: the movie).
    pub owner: u32,
    /// `movie` or `sprite N`.
    pub title: String,
    /// The frames.
    pub frames: Vec<Frame>,
}

/// An object on the stage at a frame.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Placed {
    /// The depth.
    pub depth: i32,
    /// The character.
    pub character: i32,
    /// The 2 x 2 matrix (a, b, c, d).
    pub matrix: [f32; 4],
    /// The translation.
    pub x: f32,
    /// The translation.
    pub y: f32,
    /// The instance name.
    pub name: Option<String>,
    /// The frame it was placed (or last moved) in.
    pub since: usize,
}

/// A `.geo` part (spec APT-GEO-2).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GeoPart {
    /// `solid`, `lines` or `textured`.
    pub kind: &'static str,
    /// ARGB.
    pub colour: u32,
    /// A textured part's image character.
    pub image: Option<u32>,
    /// Triangles (solid, textured) or lines.
    pub count: u32,
    /// The vertices as (x, y) pairs: three per triangle, two per line (at most [`MAX_PART_VERTICES`]).
    pub points: Vec<[f32; 2]>,
}

/// What a character holds (spec APT-CHR-2).
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Detail {
    /// A vector shape.
    Shape {
        /// left, top, right, bottom.
        bounds: [f32; 4],
        /// Its `.geo` parts (empty without a `.geo` or an entry).
        parts: Vec<GeoPart>,
    },
    /// An editable text field.
    Text {
        /// left, top, right, bottom.
        bounds: [f32; 4],
        /// The font character.
        font: u32,
        /// The colour word.
        colour: u32,
        /// The initial text.
        initial: Option<String>,
        /// The variable it shows.
        variable: Option<String>,
    },
    /// A font.
    Font {
        /// Its name.
        name: Option<String>,
        /// Its glyph count.
        glyphs: u32,
    },
    /// A sprite (its timeline is in [`View::timelines`]).
    Sprite {
        /// Its frame count.
        frames: u32,
    },
    /// A sound.
    Sound {
        /// Its id.
        id: u32,
    },
    /// An image: a rectangle of the menu's texture atlas (spec APT-ATL-1).
    Image {
        /// The texture id (the atlas entry's `TextureFile`).
        texture: u32,
    },
    /// The movie itself.
    Movie {
        /// Its frame count.
        frames: u32,
    },
    /// Static text.
    StaticText {
        /// left, top, right, bottom.
        bounds: [f32; 4],
        /// Its text records.
        records: u32,
    },
    /// A type the reader does not show (button, morph, video, ...).
    Other {
        /// The type word.
        kind: u32,
    },
}

/// A character of the table.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Character {
    /// Its id (the table index).
    pub id: u32,
    /// Its kind in words.
    pub kind: &'static str,
    /// Its offset in the `.apt`.
    pub at: i64,
    /// What it holds.
    pub detail: Detail,
}

/// The character type's name (spec APT-CHR-1).
#[must_use]
pub fn kind_name(t: u32) -> &'static str {
    match t {
        1 => "shape",
        2 => "text field",
        3 => "font",
        4 => "button",
        5 => "sprite",
        6 => "sound",
        7 => "image",
        8 => "morph",
        9 => "movie",
        10 => "static text",
        11 => "none",
        12 => "video",
        _ => "unknown",
    }
}

struct Reader<'a> {
    label: &'a str,
    a: Bytes<'a>,
}

impl Reader<'_> {
    fn u(&self, o: i64, what: &str) -> Result<u32, ViewError> {
        self.a.u(o).ok_or_else(|| self.damaged(what, o))
    }
    fn i(&self, o: i64, what: &str) -> Result<i32, ViewError> {
        self.u(o, what).map(|v| v as i32)
    }
    fn f(&self, o: i64, what: &str) -> Result<f32, ViewError> {
        self.u(o, what).map(f32::from_bits)
    }
    fn p(&self, o: i64, what: &str) -> Result<i64, ViewError> {
        self.u(o, what).map(i64::from)
    }
    fn damaged(&self, what: &str, at: i64) -> ViewError {
        ViewError::Damaged {
            label: self.label.to_owned(),
            what: what.to_owned(),
            at,
        }
    }
    /// A count that must fit the file (each element at least `size` bytes).
    fn count(&self, n: u32, size: i64, what: &str, at: i64) -> Result<u32, ViewError> {
        if i64::from(n) * size > self.a.b.len() as i64 {
            return Err(self.damaged(&format!("{what}: {n} entries cannot fit the file"), at));
        }
        Ok(n)
    }
    fn bounds(&self, o: i64) -> Result<[f32; 4], ViewError> {
        Ok([
            self.f(o, "bounds")?,
            self.f(o + 4, "bounds")?,
            self.f(o + 8, "bounds")?,
            self.f(o + 12, "bounds")?,
        ])
    }

    fn timeline(&self, ptr: i64, count: u32, owner: u32) -> Result<Timeline, ViewError> {
        let count = self.count(count, 8, "the frame list", ptr)?;
        let mut frames = Vec::with_capacity(count as usize);
        for fr in 0..i64::from(count) {
            let n = self.u(ptr + 8 * fr, "a frame's item count")?;
            let items = self.p(ptr + 8 * fr + 4, "a frame's item list")?;
            let n = self.count(n, 4, "a frame's items", ptr + 8 * fr)?;
            let mut out = Vec::with_capacity(n as usize);
            let mut labels = Vec::new();
            for k in 0..i64::from(n) {
                let it = self.p(items + 4 * k, "a frame item pointer")?;
                let item = self.item(it)?;
                if let Item::Label { name, .. } = &item {
                    labels.push(name.clone());
                }
                out.push(item);
            }
            frames.push(Frame {
                index: fr as usize,
                labels,
                items: out,
            });
        }
        Ok(Timeline {
            owner,
            title: if owner == 0 {
                "movie".into()
            } else {
                format!("sprite {owner}")
            },
            frames,
        })
    }

    fn item(&self, it: i64) -> Result<Item, ViewError> {
        let t = self.u(it, "a frame item")?;
        Ok(match t {
            1 => Item::Action {
                code: self.p(it + 4, "an action's code")?,
            },
            2 => Item::Label {
                name: self.a.s(self.p(it + 4, "a label's name")?).unwrap_or_default(),
                flags: self.u(it + 8, "a label's flags")?,
                frame: self.i(it + 12, "a label's frame")?,
            },
            3 => {
                let clip = self.p(it + 0x3C, "a placed object's clip actions")?;
                let mut clip_events = Vec::new();
                if clip != 0 && clip < self.a.b.len() as i64 {
                    let cn = self.u(clip, "clip actions")?.min(64);
                    let cpp = self.p(clip + 4, "clip actions")?;
                    for c in 0..i64::from(cn) {
                        let ev = cpp + 12 * c;
                        clip_events.push(ClipEvent {
                            flags: self.u(ev, "a clip event")?,
                            key: self.u(ev + 4, "a clip event")?,
                            code: self.p(ev + 8, "a clip event")?,
                        });
                    }
                }
                let name = self.p(it + 0x34, "a placed object's name")?;
                Item::Place {
                    at: it,
                    flags: self.u(it + 4, "a placed object")?,
                    depth: self.i(it + 8, "a placed object")?,
                    character: self.i(it + 12, "a placed object")?,
                    matrix: [
                        self.f(it + 16, "a placed object's matrix")?,
                        self.f(it + 20, "a placed object's matrix")?,
                        self.f(it + 24, "a placed object's matrix")?,
                        self.f(it + 28, "a placed object's matrix")?,
                    ],
                    x: self.f(it + 0x20, "a placed object's x")?,
                    y: self.f(it + 0x24, "a placed object's y")?,
                    colour: self.u(it + 0x28, "a placed object's colour")?,
                    ratio: self.f(it + 0x30, "a placed object's ratio")?,
                    name: self.a.s(name),
                    clip_depth: self.i(it + 0x38, "a placed object's clip depth")?,
                    clip_events,
                }
            }
            4 => Item::Remove {
                depth: self.i(it + 4, "a removed object")?,
            },
            5 => Item::Background {
                colour: self.u(it + 4, "a background colour")?,
            },
            8 => Item::InitAction {
                sprite: self.i(it + 4, "an init action")?,
                code: self.p(it + 8, "an init action")?,
            },
            kind => Item::Unknown { kind, at: it },
        })
    }

    fn character(&self, cp: i64, t: u32, geo: &BTreeMap<u32, Vec<GeoPart>>) -> Result<Detail, ViewError> {
        Ok(match t {
            1 => Detail::Shape {
                bounds: self.bounds(cp + 8)?,
                parts: geo
                    .get(&self.u(cp + 24, "a shape's geometry id")?)
                    .cloned()
                    .unwrap_or_default(),
            },
            2 => Detail::Text {
                bounds: self.bounds(cp + 8)?,
                font: self.u(cp + 24, "a text field")?,
                colour: self.u(cp + 32, "a text field")?,
                initial: self.a.s(self.p(cp + 52, "a text field's text")?),
                variable: self.a.s(self.p(cp + 56, "a text field's variable")?),
            },
            3 => Detail::Font {
                name: self.a.s(self.p(cp + 8, "a font's name")?),
                glyphs: self.u(cp + 12, "a font's glyphs")?,
            },
            5 => Detail::Sprite {
                frames: self.u(cp + 8, "a sprite")?,
            },
            6 => Detail::Sound {
                id: self.u(cp + 8, "a sound")?,
            },
            7 => Detail::Image {
                texture: self.u(cp + 8, "an image")?,
            },
            9 => Detail::Movie {
                frames: self.u(cp + 8, "the movie")?,
            },
            10 => Detail::StaticText {
                bounds: self.bounds(cp + 8)?,
                records: self.u(cp + 48, "a static text")?,
            },
            kind => Detail::Other { kind },
        })
    }
}

/// The `.geo` member's parts by geometry id; a problem is a note (the shapes are then drawn as their bounds).
fn geometry(g: &Bytes<'_>, notes: &mut Vec<Note>) -> BTreeMap<u32, Vec<GeoPart>> {
    let mut out = BTreeMap::new();
    if !g.b.starts_with(b"Apt PCGL geometry file") {
        notes.push(Note {
            level: "warning",
            text: "the .geo member does not start with \"Apt PCGL geometry file\": shapes are drawn as their bounds"
                .into(),
        });
        return out;
    }
    let bad = |notes: &mut Vec<Note>, at: i64| {
        notes.push(Note {
            level: "warning",
            text: format!("the .geo member is damaged at byte {at:#x}: the shapes after it are drawn as their bounds"),
        });
    };
    let (Some(n), Some(table)) = (g.u(0x18), g.u(0x1C)) else {
        bad(notes, 0x18);
        return out;
    };
    let len = g.b.len() as i64;
    if i64::from(n) * 12 > len {
        bad(notes, 0x18);
        return out;
    }
    for k in 0..i64::from(n) {
        let e = i64::from(table) + 12 * k;
        let (Some(id), Some(pc), Some(pp)) = (g.u(e), g.u(e + 4), g.u(e + 8)) else {
            bad(notes, e);
            return out;
        };
        if i64::from(pc) * 4 > len {
            bad(notes, e);
            return out;
        }
        let mut parts = Vec::new();
        for j in 0..i64::from(pc) {
            let Some(p) = g.u(i64::from(pp) + 4 * j).map(i64::from) else {
                bad(notes, i64::from(pp) + 4 * j);
                return out;
            };
            if p == 0 {
                continue;
            }
            let (Some(kind), Some(count), Some(vp), Some(colour)) = (g.u(p), g.u(p + 4), g.u(p + 8), g.u(p + 12))
            else {
                bad(notes, p);
                return out;
            };
            let (name, per, image) = match kind {
                1 => ("solid", 3, None),
                6 => ("lines", 2, None),
                4 | 5 => ("textured", 3, g.u(p + 80)),
                _ => {
                    notes.push(Note {
                        level: "warning",
                        text: format!("geometry {id}: a part of unknown type {kind} at byte {p:#x} is not drawn"),
                    });
                    continue;
                }
            };
            let want = (count as usize).saturating_mul(per);
            let mut points = Vec::with_capacity(want.min(MAX_PART_VERTICES));
            for v in 0..want.min(MAX_PART_VERTICES) as i64 {
                let o = i64::from(vp) + 8 * v;
                let (Some(x), Some(y)) = (g.f(o), g.f(o + 4)) else {
                    bad(notes, o);
                    break;
                };
                points.push([x, y]);
            }
            parts.push(GeoPart {
                kind: name,
                colour,
                image,
                count,
                points,
            });
        }
        out.insert(id, parts);
    }
    out
}

/// The movie's structure (the code, engine and text parts are filled after).
pub(super) fn read(label: &str, m: &Movie, geo: Option<&[u8]>) -> Result<View, ViewError> {
    let r = Reader {
        label,
        a: Bytes { b: &m.a, big: m.big },
    };
    let mv = m.movie;
    if r.a.u(mv) != Some(9) || r.a.u(mv + 4) != Some(SIG) {
        return Err(ViewError::NotAMovie(format!(
            "{label}: the .const header points at byte {mv:#x} of the .apt, which is not the movie (spec APT-MOV-1)"
        )));
    }
    let mut notes = Vec::new();
    let geo = geo.map_or_else(BTreeMap::new, |g| geometry(&Bytes { b: g, big: m.big }, &mut notes));
    let frames = r.u(mv + 8, "the movie's frame count")?;
    let fptr = r.p(mv + 12, "the movie's frames")?;
    let nchar = r.u(mv + 20, "the character count")?;
    let cptr = r.p(mv + 24, "the character table")?;
    let mut imports = Vec::new();
    let ni = r.count(r.u(mv + 40, "the import count")?, 16, "the imports", mv + 40)?;
    let ip = r.p(mv + 44, "the imports")?;
    for k in 0..i64::from(ni) {
        let e = ip + 16 * k;
        imports.push(Import {
            movie: r.a.s(r.p(e, "an import")?).unwrap_or_default(),
            name: r.a.s(r.p(e + 4, "an import")?).unwrap_or_default(),
            character: r.u(e + 8, "an import")?,
        });
    }
    let mut exports = Vec::new();
    let ne = r.count(r.u(mv + 48, "the export count")?, 8, "the exports", mv + 48)?;
    let ep = r.p(mv + 52, "the exports")?;
    for k in 0..i64::from(ne) {
        let e = ep + 8 * k;
        exports.push(Export {
            name: r.a.s(r.p(e, "an export")?).unwrap_or_default(),
            character: r.u(e + 4, "an export")?,
        });
    }
    let mut timelines = vec![r.timeline(fptr, frames, 0)?];
    let nchar = r.count(nchar, 4, "the character table", mv + 20)?;
    let mut characters = Vec::new();
    for c in 0..nchar {
        let cp = r.p(cptr + 4 * i64::from(c), "the character table")?;
        if cp == 0 || cp + 8 > r.a.b.len() as i64 || r.a.u(cp + 4) != Some(SIG) {
            continue;
        }
        let t = r.u(cp, "a character")?;
        let detail = r.character(cp, t, &geo)?;
        if t == 5 {
            let n = r.u(cp + 8, "a sprite's frame count")?;
            let fp = r.p(cp + 12, "a sprite's frames")?;
            timelines.push(r.timeline(fp, n, c)?);
        }
        characters.push(Character {
            id: c,
            kind: kind_name(t),
            at: cp,
            detail,
        });
    }
    Ok(View {
        label: label.to_owned(),
        name: m.name.clone(),
        platform: if m.big {
            "Xbox 360 (big-endian)"
        } else {
            "PC (little-endian)"
        },
        big_endian: m.big,
        width: r.i(mv + 28, "the width")?,
        height: r.i(mv + 32, "the height")?,
        ms_per_frame: r.u(mv + 36, "the frame time")?,
        imports,
        exports,
        timelines,
        characters,
        constants: m.consts.clone(),
        streams: Vec::new(),
        functions: Vec::new(),
        pools: Vec::new(),
        fn2_exchanged: (0, 0),
        engine: Vec::new(),
        strings: Vec::new(),
        platform_checks: Vec::new(),
        notes,
    })
}

/// PlaceObject2's flags as the PC's movies use them (APT-VIEW-1): move, has character, has matrix.
const MOVE: u32 = 0x01;
const HAS_CHAR: u32 = 0x02;
const HAS_MATRIX: u32 = 0x04;
const HAS_NAME: u32 = 0x20;

/// The display list of `frame` (frames past the end: the last frame's).
pub(super) fn display_list(t: &Timeline, frame: usize) -> Vec<Placed> {
    let mut stage: BTreeMap<i32, Placed> = BTreeMap::new();
    for f in t.frames.iter().take(frame.saturating_add(1)) {
        for it in &f.items {
            match it {
                Item::Place {
                    flags,
                    depth,
                    character,
                    matrix,
                    x,
                    y,
                    name,
                    ..
                } => {
                    let fresh = flags & MOVE == 0 || !stage.contains_key(depth);
                    if fresh {
                        stage.insert(
                            *depth,
                            Placed {
                                depth: *depth,
                                character: *character,
                                matrix: *matrix,
                                x: *x,
                                y: *y,
                                name: name.clone(),
                                since: f.index,
                            },
                        );
                    } else if let Some(p) = stage.get_mut(depth) {
                        if flags & HAS_CHAR != 0 {
                            p.character = *character;
                        }
                        if flags & HAS_MATRIX != 0 {
                            p.matrix = *matrix;
                            p.x = *x;
                            p.y = *y;
                        }
                        if flags & HAS_NAME != 0 {
                            p.name.clone_from(name);
                        }
                        p.since = f.index;
                    }
                }
                Item::Remove { depth } => {
                    stage.remove(depth);
                }
                _ => {}
            }
        }
    }
    stage.into_values().collect()
}
