//! What the movie asks of the engine ([`bc2_formats::aptscan::refs`], spec APT-LOAD-3), each name flagged against
//! the exe's name / id table ([`crate::apttable`], as `bfbc2 aptrefs table` reads it) and XBM34-0's census of the
//! console movies' services (`trace.json`: which side answers each name on the PC).

use std::collections::HashMap;

use bc2_formats::{apt::Record, aptscan};
use serde::Serialize;

use super::{View, ViewError};
use crate::apttable::{Cases, GETTERS, Table, extern_table, getter_cases};
use crate::common::PeImage;

/// One row of XBM34-0's census for a name.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CensusRow {
    /// `bfbc1`, `bf1943`, `onslaught`.
    pub era: String,
    /// The movie the census found it in.
    pub movie: String,
    /// `extern`, `command`, `event`, ...
    pub kind: String,
    /// Who answers it on the PC: `pc_native`, `host_fed` (battlefield-opfor's host), `none`.
    pub side: String,
    /// The PC site the census names.
    pub pc_site: String,
    /// The census's note.
    pub notes: String,
}

/// The exe's table and the census, loaded once for many movies.
#[derive(Debug, Clone, Default)]
pub struct Bindings {
    /// The exe read (its path), if any.
    pub exe: Option<String>,
    /// The exe's name -> id table.
    pub table: Table,
    /// The getters' cases (build 795745 only).
    pub cases: Cases,
    /// The census file read, if any.
    pub census_file: Option<String>,
    /// Census rows by name.
    pub census: HashMap<String, Vec<CensusRow>>,
}

impl Bindings {
    /// The exe's table read from BFBC2Game.exe.
    ///
    /// # Errors
    /// [`ViewError::Menu`] for an exe not found, not a 32-bit program, or without the table.
    pub fn read_exe(&mut self, path: &str) -> Result<(), ViewError> {
        self.read_exe_bytes(path, crate::error::read_file(path)?)
    }

    /// The same of bytes already read (`path` names them).
    ///
    /// # Errors
    /// As [`Bindings::read_exe`].
    pub fn read_exe_bytes(&mut self, path: &str, b: Vec<u8>) -> Result<(), ViewError> {
        self.read_image(&PeImage::from_bytes(path, b)?)
    }

    /// The same of an exe already open.
    ///
    /// # Errors
    /// As [`Bindings::read_exe`].
    pub fn read_image(&mut self, img: &PeImage) -> Result<(), ViewError> {
        self.table = extern_table(img)?;
        self.cases = getter_cases(img)?;
        self.exe = Some(img.path.clone());
        Ok(())
    }

    /// XBM34-0's census (`trace.json` or `trace_movies.json`: its `services` or `calls` rows).
    ///
    /// # Errors
    /// [`ViewError::NotAMovie`]-style words for a file that is no census.
    pub fn read_census(&mut self, path: &str) -> Result<(), ViewError> {
        let text = crate::error::read_text(path)?;
        self.read_census_text(path, &text)
    }

    /// The same of the file's text.
    ///
    /// # Errors
    /// As [`Bindings::read_census`].
    pub fn read_census_text(&mut self, path: &str, text: &str) -> Result<(), ViewError> {
        let bad = || {
            ViewError::NotAMovie(format!(
                "{path} is not XBM34-0's census (no \"services\" or \"calls\" rows)"
            ))
        };
        let doc: serde_json::Value = serde_json::from_str(text).map_err(|_| bad())?;
        let rows = doc
            .get("services")
            .or_else(|| doc.get("calls"))
            .and_then(|r| r.as_array())
            .ok_or_else(bad)?;
        let s = |r: &serde_json::Value, k: &str| r.get(k).and_then(|v| v.as_str()).unwrap_or("").to_owned();
        for r in rows {
            let name = s(r, "name");
            if name.is_empty() {
                continue;
            }
            self.census.entry(name).or_default().push(CensusRow {
                era: s(r, "era"),
                movie: s(r, "movie"),
                kind: s(r, "kind"),
                side: s(r, "side"),
                pc_site: s(r, "pc_site"),
                notes: s(r, "notes"),
            });
        }
        self.census_file = Some(path.to_owned());
        Ok(())
    }

    fn id(&self, name: &str) -> Option<i64> {
        self.table.iter().find(|(n, _, _)| n == name).map(|(_, i, _)| *i)
    }
}

/// How the PC answers a name.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// In the exe's name table (an extern with a getter case, or an FSCommand the engine knows).
    Registered,
    /// In the table, but no getter case answers it (build 795745's menu and generic getters read).
    NoGetterCase,
    /// The census says battlefield-opfor's host answers it (the PC exe does not).
    HostFed,
    /// Not in the exe's table and nothing answers it on the PC: reading it can crash (APT-LOAD-3).
    Unbound,
    /// No exe table or census given.
    NotChecked,
}

impl Verdict {
    /// The verdict in words.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::Registered => "registered on the PC",
            Self::NoGetterCase => "in the PC's table, no getter case",
            Self::HostFed => "answered by the host (not the PC exe)",
            Self::Unbound => "unbound on the PC",
            Self::NotChecked => "not checked (no exe or census given)",
        }
    }
}

/// A name's status on the PC.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Binding {
    /// The verdict.
    pub verdict: Verdict,
    /// The exe's id.
    pub id: Option<i64>,
    /// The getter case (`menu 0x...` / `generic 0x...`).
    pub getter_case: Option<String>,
    /// The census rows.
    pub census: Vec<CensusRow>,
}

/// A name the movie asks of the engine.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EngineName {
    /// `extern` (a read), `extern_param` (a read with a parameter), `extern_write`, `fscommand`, `event`.
    pub kind: &'static str,
    /// The name.
    pub name: String,
    /// The instructions that use it.
    pub uses: Vec<i64>,
    /// An event handler's parameter count.
    pub params: Option<i64>,
    /// An event's handler.
    pub handler: Option<String>,
    /// Its status on the PC.
    pub binding: Binding,
}

/// The kinds of [`aptscan::REF_KINDS`] as the panel names them.
pub const KINDS: [&str; 5] = ["extern", "extern_param", "extern_write", "fscommand", "event"];

/// What a kind means, for the panel's help text.
#[must_use]
pub fn kind_help(kind: &str) -> &'static str {
    match kind {
        "extern" => "the movie reads extern.<name>: the engine's getter answers it by the name's id",
        "extern_param" => "the movie reads extern.<name> with a parameter",
        "extern_write" => "the movie writes extern.<name>",
        "fscommand" => "the movie sends this FSCommand to the engine",
        "event" => "the engine sends this event; the movie's handler runs",
        _ => "",
    }
}

fn binding(kind: &str, name: &str, b: Option<&Bindings>) -> Binding {
    let Some(b) = b else {
        return Binding {
            verdict: Verdict::NotChecked,
            id: None,
            getter_case: None,
            census: Vec::new(),
        };
    };
    let census = b.census.get(name).cloned().unwrap_or_default();
    let id = b.id(name);
    let mut getter_case = None;
    if kind.starts_with("extern")
        && let Some(i) = id
    {
        for (key, _, _) in GETTERS {
            if let Some(t) = b.cases.get(&key).and_then(|c| c.get(&i)) {
                getter_case = Some(format!("{key} {t:#x}"));
                break;
            }
        }
    }
    let host = census.iter().any(|c| c.side.starts_with("host_fed"));
    let native = census.iter().any(|c| c.side.starts_with("pc_native"));
    let none = census.iter().any(|c| c.side == "none");
    let verdict = if b.exe.is_some() && id.is_some() {
        if kind == "extern" && getter_case.is_none() && !b.cases.is_empty() && !native {
            Verdict::NoGetterCase
        } else {
            Verdict::Registered
        }
    } else if host {
        Verdict::HostFed
    } else if native {
        Verdict::Registered
    } else if (b.exe.is_some() && kind != "event") || none {
        Verdict::Unbound
    } else {
        Verdict::NotChecked
    };
    Binding {
        verdict,
        id,
        getter_case,
        census,
    }
}

/// The engine part of the view.
pub(super) fn fill(v: &mut View, records: Option<&[Record]>, b: Option<&Bindings>) {
    let Some(records) = records else { return };
    let Ok(refs) = aptscan::refs(records) else {
        v.note(
            "warning",
            "the engine names could not be read (a push-byte operand that is no number); the Engine tab is empty",
        );
        return;
    };
    for (k, names) in refs.iter().enumerate() {
        let kind = KINDS.get(k).copied().unwrap_or("extern");
        for (name, uses) in &names.items {
            let ev = uses.iter().find_map(|u| u.event.clone());
            v.engine.push(EngineName {
                kind,
                name: name.clone(),
                uses: uses.iter().map(|u| u.at).collect(),
                params: ev.as_ref().and_then(|e| e.0),
                handler: ev.map(|e| e.1),
                binding: binding(kind, name, b),
            });
        }
    }
    let unbound: Vec<&str> = v
        .engine
        .iter()
        .filter(|e| e.binding.verdict == Verdict::Unbound && e.kind.starts_with("extern"))
        .map(|e| e.name.as_str())
        .collect();
    if !unbound.is_empty() {
        let text = format!(
            "{} extern name(s) are unbound on the PC (not in the exe's name table, no host answers them): {}. A read \
             of one gives undefined, and a movie that uses the value can crash the game (spec APT-LOAD-3); DICE's \
             own PC movies keep a few on paths the PC never runs",
            unbound.len(),
            unbound.join(", ")
        );
        v.note("warning", text);
    }
}
