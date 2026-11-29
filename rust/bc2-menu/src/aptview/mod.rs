//! The asset viewer's "Menus & HUD (APT)" panel, its data (round AV-P17): everything the panel shows of one APT movie
//! (a menu, HUD or loading screen; BFBC2 PC and the Xbox 360 movies of BFBC1, BF1943 and Onslaught, either byte
//! order), read once into a [`View`] that the editor's panel draws and `bfbc2 aptview` writes as JSON.
//!
//! - the header, imports and exports, every timeline (the movie's and each sprite's) with its frames, frame labels
//!   and items, and the display list of any frame ([`View::display_list`]: place / move / remove evaluated as
//!   Flash's PlaceObject2 flags read, spec APT-VIEW-1);
//! - the characters (shapes with their `.geo` geometry, text fields, fonts, sprites, images with their texture id,
//!   static texts, sounds);
//! - the byte code: every action stream disassembled ([`bc2_formats::apt`]'s records), the functions with their
//!   DefineFunction2 header (register count and flags, and whether the two read exchanged: APT-CODE-8, FIX6's V1),
//!   the constant table and the constant pools;
//! - what the movie asks of the engine ([`bc2_formats::aptscan::refs`]: extern reads and writes, FSCommands,
//!   events), each name flagged against the exe's name / id table ([`crate::apttable`]) and XBM34-0's census of the
//!   console movies' services ([`Bindings`]);
//! - the strings, which of them are localization keys (resolved through a [`crate::loc::LocFile`] when one is
//!   given) and the platform compares (`extern.platform == "Xenon"`);
//! - [`diff`]: two movies side by side (Xbox vs PC, before vs after a patch): functions, engine names, labels,
//!   strings.
//!
//! Every problem a modder can meet is a sentence ([`ViewError`] for a file that is no movie; [`View::notes`] for
//! a part that could not be read, the rest of the movie still shown).

#![allow(
    clippy::doc_markdown,
    reason = "opcode, structure and file names as the spec writes them"
)]
#![allow(
    clippy::many_single_char_names,
    reason = "the format's field letters: a, b, c, d, x, y"
)]

mod code;
mod diff;
mod engine;
#[doc(hidden)]
pub mod fixture;
mod read;
mod text;

use serde::Serialize;

pub use code::{Function, Instr, Pool, Stream, StreamKind, fn2_flag_names};
pub use diff::{Change, ChangeKind, Diff, diff};
pub use engine::{Binding, Bindings, CensusRow, EngineName, KINDS, Verdict, kind_help};
pub use read::{Character, ClipEvent, Detail, Export, Frame, GeoPart, Import, Item, Placed, Timeline};
pub use text::{PlatformCheck, StringUse, is_loc_key};

use crate::common::{Members, movie_from_members, resolve};
use crate::error::MenuError;

/// A file the panel cannot show at all, in words.
#[derive(Debug, thiserror::Error)]
pub enum ViewError {
    /// Not an APT movie (no `.apt` / `.const`, wrong signature, a movie offset outside the file).
    #[error("{0}")]
    NotAMovie(String),
    /// The movie's structure points outside its file.
    #[error("{label}: the movie is damaged: {what} (at byte {at:#x} of the .apt)")]
    Damaged {
        /// The movie.
        label: String,
        /// What was being read.
        what: String,
        /// Where.
        at: i64,
    },
    /// The menu tools' own error (a bundle or file not found, unreadable).
    #[error("{0}")]
    Menu(#[from] MenuError),
}

/// A part of the movie the panel could not read, or something a modder should know (the rest is still shown).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Note {
    /// `warning` (something is wrong in the movie) or `info`.
    pub level: &'static str,
    /// The sentence.
    pub text: String,
}

/// Everything the panel shows of one movie.
#[derive(Debug, Clone, Serialize)]
pub struct View {
    /// Where the movie came from (a file, `bundle:entry`).
    pub label: String,
    /// The movie's name (its `.apt` member's).
    pub name: String,
    /// `PC (little-endian)` or `Xbox 360 (big-endian)`.
    pub platform: &'static str,
    /// Big-endian (Xbox 360).
    pub big_endian: bool,
    /// The stage width in pixels.
    pub width: i32,
    /// The stage height in pixels.
    pub height: i32,
    /// Milliseconds per frame.
    pub ms_per_frame: u32,
    /// Characters this movie takes from other movies.
    pub imports: Vec<Import>,
    /// Characters this movie offers to others.
    pub exports: Vec<Export>,
    /// The movie's own timeline first, then each sprite's (by character id).
    pub timelines: Vec<Timeline>,
    /// The character table (empty and imported slots left out).
    pub characters: Vec<Character>,
    /// The `.const` table as the disassembly shows it (`"text"`, `regN`).
    pub constants: Vec<String>,
    /// Every action stream (frame actions, init actions, clip events, function bodies).
    pub streams: Vec<Stream>,
    /// Every function definition.
    pub functions: Vec<Function>,
    /// Every ConstantPool instruction's list.
    pub pools: Vec<Pool>,
    /// DefineFunction2 headers that read exchanged (register count and flags swapped, APT-CODE-8), of all.
    pub fn2_exchanged: (usize, usize),
    /// The names the movie asks of the engine.
    pub engine: Vec<EngineName>,
    /// The movie's strings.
    pub strings: Vec<StringUse>,
    /// Platform compares (`extern.platform == "Xenon"` and the like).
    pub platform_checks: Vec<PlatformCheck>,
    /// What could not be read, and warnings.
    pub notes: Vec<Note>,
}

/// What to read the movie with besides its own bytes.
#[derive(Default)]
pub struct Context<'a> {
    /// The exe's table and the census, for the engine names' status.
    pub bindings: Option<&'a Bindings>,
    /// A language file, for the localization keys' texts.
    pub loc: Option<&'a crate::loc::LocFile>,
}

impl View {
    /// The movie of a resource's members (`.apt`, `.const`, `.geo`).
    ///
    /// # Errors
    /// [`ViewError`] for members that are no APT movie or a movie whose structure points outside its file.
    pub fn from_members(label: &str, members: &Members, cx: &Context<'_>) -> Result<Self, ViewError> {
        let m = movie_from_members(members, label).map_err(|e| match e {
            MenuError::Menu(t) => ViewError::NotAMovie(t),
            MenuError::Reference => ViewError::NotAMovie(format!(
                "{label}: the .const header is damaged (shorter than its 32 bytes)"
            )),
            e => ViewError::Menu(e),
        })?;
        let geo = members
            .items
            .iter()
            .find(|(k, _)| k.to_lowercase().ends_with(".geo"))
            .map(|(_, v)| v.as_slice());
        Self::from_movie(label, &m, geo, cx)
    }

    /// The movie of a [`crate::common::Movie`] and its `.geo`.
    ///
    /// # Errors
    /// [`ViewError::Damaged`] for a movie whose structure points outside its file.
    pub fn from_movie(
        label: &str,
        m: &crate::common::Movie,
        geo: Option<&[u8]>,
        cx: &Context<'_>,
    ) -> Result<Self, ViewError> {
        let mut v = read::read(label, m, geo)?;
        let scan = code::fill(&mut v, m);
        engine::fill(&mut v, scan.as_ref().map(|s| s.records.as_slice()), cx.bindings);
        text::fill(&mut v, scan.as_ref().map(|s| &s.uses), cx.loc);
        Ok(v)
    }

    /// A movie named as the menu tools name one: a `.res`, a `.apt` (its `.const` beside it), `bundle.fbrb:name`,
    /// `pristine:name` or a name from the main menu bundle (`root`: Project OPFOR's folder).
    ///
    /// # Errors
    /// [`ViewError`] for a movie not found or not readable.
    pub fn load(spec: &str, root: Option<&str>, cx: &Context<'_>) -> Result<Self, ViewError> {
        let (label, members) = resolve(spec, root)?;
        Self::from_members(&label, &members, cx)
    }

    /// The display list of a timeline's frame: every object placed at that frame, by depth (frames 0..=`frame`
    /// applied in order; spec APT-VIEW-1).
    #[must_use]
    pub fn display_list(&self, timeline: usize, frame: usize) -> Vec<Placed> {
        self.timelines
            .get(timeline)
            .map_or_else(Vec::new, |t| read::display_list(t, frame))
    }

    /// The character with this id.
    #[must_use]
    pub fn character(&self, id: u32) -> Option<&Character> {
        self.characters
            .binary_search_by_key(&id, |c| c.id)
            .ok()
            .and_then(|i| self.characters.get(i))
    }

    /// The stream starting at `start`.
    #[must_use]
    pub fn stream_at(&self, start: i64) -> Option<&Stream> {
        self.streams.iter().find(|s| s.start == start)
    }

    /// The panel's JSON (the headless dump): the whole view, and with `frame` the display list of that frame of
    /// the movie's own timeline.
    #[must_use]
    pub fn to_json(&self, frame: Option<usize>) -> serde_json::Value {
        let mut v = serde_json::to_value(self).unwrap_or(serde_json::Value::Null);
        if let (Some(f), Some(o)) = (frame, v.as_object_mut()) {
            let dl = serde_json::to_value(self.display_list(0, f)).unwrap_or(serde_json::Value::Null);
            o.insert(
                "display_list".into(),
                serde_json::json!({ "timeline": 0, "frame": f, "objects": dl }),
            );
        }
        v
    }

    fn note(&mut self, level: &'static str, text: impl Into<String>) {
        self.notes.push(Note {
            level,
            text: text.into(),
        });
    }
}

#[cfg(test)]
mod tests;
