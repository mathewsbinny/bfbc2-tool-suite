//! Two movies side by side (the panel's Compare): the Xbox 360 movie and its PC conversion, DICE's movie and a
//! patched copy. Identical functions cancel out wherever they are, the rest pair by name in order; engine names by
//! kind and name, frame labels by timeline and name, strings by text.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{Function, View};

/// Added, removed or changed.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Only in the second movie.
    Added,
    /// Only in the first movie.
    Removed,
    /// In both, different.
    Changed,
}

/// One difference.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Change {
    /// What changed.
    pub kind: ChangeKind,
    /// The thing's key (a function's name, `extern platform`, `movie: label`, a string).
    pub key: String,
    /// The first movie's side, in words.
    pub a: Option<String>,
    /// The second movie's side, in words.
    pub b: Option<String>,
}

/// The differences of two movies.
#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
pub struct Diff {
    /// The first movie.
    pub a: String,
    /// The second movie.
    pub b: String,
    /// Header differences (size, frame count, byte order, character count).
    pub header: Vec<Change>,
    /// Function differences.
    pub functions: Vec<Change>,
    /// Engine name differences.
    pub engine: Vec<Change>,
    /// Frame label differences.
    pub labels: Vec<Change>,
    /// String differences.
    pub strings: Vec<Change>,
}

impl Diff {
    /// No difference at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.header.is_empty()
            && self.functions.is_empty()
            && self.engine.is_empty()
            && self.labels.is_empty()
            && self.strings.is_empty()
    }

    /// The number of differences.
    #[must_use]
    pub fn len(&self) -> usize {
        self.header.len() + self.functions.len() + self.engine.len() + self.labels.len() + self.strings.len()
    }
}

fn compare(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> Vec<Change> {
    let mut out = Vec::new();
    for (k, va) in a {
        match b.get(k) {
            None => out.push(Change {
                kind: ChangeKind::Removed,
                key: k.clone(),
                a: Some(va.clone()),
                b: None,
            }),
            Some(vb) if vb != va => out.push(Change {
                kind: ChangeKind::Changed,
                key: k.clone(),
                a: Some(va.clone()),
                b: Some(vb.clone()),
            }),
            Some(_) => {}
        }
    }
    for (k, vb) in b {
        if !a.contains_key(k) {
            out.push(Change {
                kind: ChangeKind::Added,
                key: k.clone(),
                a: None,
                b: Some(vb.clone()),
            });
        }
    }
    out
}

fn header(v: &View) -> BTreeMap<String, String> {
    let frames = v.timelines.first().map_or(0, |t| t.frames.len());
    [
        ("platform", v.platform.to_owned()),
        ("stage size", format!("{} x {}", v.width, v.height)),
        ("frames", frames.to_string()),
        ("characters", v.characters.len().to_string()),
        ("sprites", v.timelines.len().saturating_sub(1).to_string()),
        ("functions", v.functions.len().to_string()),
        ("constants", v.constants.len().to_string()),
        ("imports", v.imports.len().to_string()),
        ("exports", v.exports.len().to_string()),
    ]
    .into_iter()
    .map(|(k, s)| (k.to_owned(), s))
    .collect()
}

fn describe(f: &Function) -> String {
    let regs = match (f.registers, f.flags) {
        (Some(r), Some(fl)) => format!(", {r} registers, flags {fl:#06x}"),
        _ => String::new(),
    };
    format!(
        "{}({}){regs}, {} instructions, code {:016x}",
        f.opcode,
        f.params.join(", "),
        f.instructions,
        f.code_hash
    )
}

/// Functions: the same function (name and description) on both sides cancels out, wherever it is; the rest pair
/// by name in order (changed), the unpaired are added or removed. Anonymous functions are matched the same way, so
/// a function inserted before others does not shift them.
fn functions(a: &View, b: &View) -> Vec<Change> {
    let side = |v: &View| -> BTreeMap<String, Vec<String>> {
        let mut m: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for f in &v.functions {
            m.entry(f.name.clone()).or_default().push(describe(f));
        }
        m
    };
    let (mut sa, mut sb) = (side(a), side(b));
    for (name, la) in &mut sa {
        let Some(lb) = sb.get_mut(name) else { continue };
        la.retain(|d| {
            if let Some(k) = lb.iter().position(|x| x == d) {
                lb.remove(k);
                false
            } else {
                true
            }
        });
    }
    let mut out = Vec::new();
    let names: std::collections::BTreeSet<String> = sa.keys().chain(sb.keys()).cloned().collect();
    for name in names {
        let (la, lb) = (
            sa.remove(&name).unwrap_or_default(),
            sb.remove(&name).unwrap_or_default(),
        );
        let n = la.len().max(lb.len());
        for k in 0..n {
            let key = if n == 1 {
                name.clone()
            } else {
                format!("{name} #{}", k + 1)
            };
            let (x, y) = (la.get(k).cloned(), lb.get(k).cloned());
            let kind = match (&x, &y) {
                (Some(_), Some(_)) => ChangeKind::Changed,
                (Some(_), None) => ChangeKind::Removed,
                _ => ChangeKind::Added,
            };
            out.push(Change { kind, key, a: x, b: y });
        }
    }
    out
}

fn engine(v: &View) -> BTreeMap<String, String> {
    v.engine
        .iter()
        .map(|e| {
            let h = e.handler.as_ref().map_or(String::new(), |h| format!(", handler {h}"));
            (format!("{} {}", e.kind, e.name), format!("{} use(s){h}", e.uses.len()))
        })
        .collect()
}

fn labels(v: &View) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for t in &v.timelines {
        for f in &t.frames {
            for l in &f.labels {
                out.insert(format!("{}: {l}", t.title), format!("frame {}", f.index));
            }
        }
    }
    out
}

fn strings(v: &View) -> BTreeMap<String, String> {
    v.strings
        .iter()
        .map(|s| (s.text.clone(), format!("{} use(s)", s.uses)))
        .collect()
}

/// The differences of `a` and `b`.
#[must_use]
pub fn diff(a: &View, b: &View) -> Diff {
    Diff {
        a: a.label.clone(),
        b: b.label.clone(),
        header: compare(&header(a), &header(b)),
        functions: functions(a, b),
        engine: compare(&engine(a), &engine(b)),
        labels: compare(&labels(a), &labels(b)),
        strings: compare(&strings(a), &strings(b)),
    }
}
