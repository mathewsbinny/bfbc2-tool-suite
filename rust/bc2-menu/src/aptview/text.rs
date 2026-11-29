//! The movie's strings for the viewer: the `.const` strings and the operand strings with their use counts, which
//! are localization keys (and their texts through a [`LocFile`]), and the platform compares the console movies make
//! (`extern.platform == "Xenon"` / `"Ps3"`).

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::View;
use crate::loc::LocFile;

/// One string of the movie.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct StringUse {
    /// The text.
    pub text: String,
    /// How many instructions push or name it.
    pub uses: usize,
    /// It is in the `.const` table (else an operand string of the `.apt`).
    pub constant: bool,
    /// A localization key: it looks like one (`ID_...`), or the language file given holds a text for it.
    pub loc_key: bool,
    /// The key's text in the language file given (`None`: not given or not found).
    pub loc_text: Option<String>,
}

/// A compare of the platform name.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PlatformCheck {
    /// The stream.
    pub stream: i64,
    /// The instruction that pushes the platform name.
    pub at: i64,
    /// The name compared (`Xenon`, `Ps3`, `Win32` ...).
    pub value: String,
    /// A `platform` member or extern is read next to it.
    pub reads_platform: bool,
    /// The compare instruction next to it.
    pub compare: Option<String>,
}

/// The platform names the console and PC movies compare with.
pub const PLATFORMS: [&str; 10] = [
    "Ps3", "PS3", "ps3", "Xenon", "xenon", "Win32", "win32", "PC", "X360", "Xbox360",
];

/// How far from the pushed name the platform read and the compare are looked for (instructions).
const WINDOW: usize = 8;

/// A localization key: `ID_` and capitals, digits, underscores (also `WIN32_ID_...`, `$ID_...`).
#[must_use]
pub fn is_loc_key(s: &str) -> bool {
    let s = s.strip_prefix('$').unwrap_or(s);
    let s = s.strip_prefix(crate::loc::PC_PREFIX).unwrap_or(s);
    s.strip_prefix("ID_").is_some_and(|r| {
        !r.is_empty()
            && r.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    })
}

fn unquote(s: &str) -> Option<&str> {
    s.strip_prefix('"')?.strip_suffix('"')
}

/// The strings and platform parts of the view.
pub(super) fn fill(v: &mut View, uses: Option<&HashMap<String, usize>>, loc: Option<&LocFile>) {
    let mut all: BTreeMap<String, (usize, bool)> = BTreeMap::new();
    for c in &v.constants {
        if let Some(t) = unquote(c) {
            all.entry(t.to_owned()).or_insert((0, true));
        }
    }
    for (k, n) in uses.into_iter().flatten() {
        if let Some(t) = unquote(k) {
            all.entry(t.to_owned()).or_insert((0, false)).0 += n;
        }
    }
    let mut missing = 0usize;
    for (text, (n, constant)) in all {
        let pattern = is_loc_key(&text);
        let k = text.trim_start_matches('$');
        // with a language file, any identifier-like text it holds a translation for is a key too (BFBC2's PC
        // movies name their texts BUTTON_OK, ...; the file keeps hashes only, spec LOC-HDR-1)
        let ident = k.len() >= 3 && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let loc_text = if pattern || ident {
            loc.and_then(|l| l.lookup(k).ok().flatten()).map(|x| x.2)
        } else {
            None
        };
        missing += usize::from(pattern && loc.is_some() && loc_text.is_none());
        v.strings.push(StringUse {
            loc_key: pattern || loc_text.is_some(),
            text,
            uses: n,
            constant,
            loc_text,
        });
    }
    if missing > 0 {
        v.note(
            "warning",
            format!("{missing} ID_ localization key(s) are not in the language file given"),
        );
    }
    for s in &v.streams {
        let ins = &s.instructions;
        for (k, i) in ins.iter().enumerate() {
            let Some(value) = PLATFORMS.iter().find(|p| {
                i.arg
                    .split(", ")
                    .any(|a| a.split("   [list").next() == Some(&format!("\"{p}\"")[..]))
            }) else {
                continue;
            };
            let lo = k.saturating_sub(WINDOW);
            let near = ins.get(lo..(k + WINDOW + 1).min(ins.len())).unwrap_or_default();
            let reads_platform = near
                .iter()
                .any(|n| n.arg.contains("\"platform\"") || n.arg.contains("platform\","));
            let compare = near
                .iter()
                .filter(|n| n.at > i.at)
                .find(|n| n.name.contains("Equals"))
                .map(|n| format!("{} at {:#x}", n.name, n.at));
            v.platform_checks.push(PlatformCheck {
                stream: s.start,
                at: i.at,
                value: (*value).to_owned(),
                reads_platform,
                compare,
            });
        }
    }
}
