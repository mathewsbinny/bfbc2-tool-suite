//! Text helpers shared by the tools: files read as Python's text mode reads them (UTF-8, universal newlines),
//! Python's whitespace splitting, `repr` of a string and a small JSON writer with `json.dumps`' layout.

use std::fmt::Write as _;
use std::path::Path;

/// A file's text as `open(path, encoding='utf-8').read()` gives it: `\r\n` and a lone `\r` read as `\n`.
///
/// # Errors
/// The file cannot be read or is not UTF-8.
pub fn read_text(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    let s = String::from_utf8(bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(universal_newlines(s))
}

/// As [`read_text`], with undecodable bytes replaced (`errors='replace'`).
///
/// # Errors
/// The file cannot be read.
pub fn read_text_lossy(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(universal_newlines(String::from_utf8_lossy(&bytes).into_owned()))
}

fn universal_newlines(s: String) -> String {
    if s.contains('\r') {
        s.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        s
    }
}

/// Write `text` as is (`newline='\n'`).
///
/// # Errors
/// The file cannot be written.
pub fn write_text(path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text.as_bytes())
}

/// `str.isspace()` for one character.
#[must_use]
pub fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `s.split()`: the words between runs of Python whitespace.
#[must_use]
pub fn split_ws(s: &str) -> Vec<&str> {
    s.split(py_space).filter(|w| !w.is_empty()).collect()
}

/// `s.strip()`.
#[must_use]
pub fn strip(s: &str) -> &str {
    s.trim_matches(py_space)
}

/// `s.splitlines()`.
#[must_use]
pub fn splitlines(s: &str) -> Vec<&str> {
    bc2_pyrt::py::splitlines(s)
}

/// `repr(s)` of a str.
#[must_use]
pub fn repr(s: &str) -> String {
    bc2_pyrt::fmt::str_repr(s)
}

/// `repr(x)` of a float.
#[must_use]
pub fn float_repr(x: f64) -> String {
    bc2_pyrt::fmt::float_repr(x)
}

/// `f'{x:g}'`.
#[must_use]
pub fn float_g(x: f64) -> String {
    bc2_pyrt::fmt::float_g(x)
}

/// A JSON value with its object keys in a chosen order (`json.dumps` of a dict keeps insertion order).
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    /// `null`
    Null,
    /// `true` / `false`
    Bool(bool),
    /// an integer
    Int(i64),
    /// a float (written as Python's `repr`)
    Float(f64),
    /// a string
    Str(String),
    /// a list
    Arr(Vec<Json>),
    /// an object, keys in insertion order
    Obj(Vec<(String, Json)>),
}

impl Json {
    /// A string value.
    #[must_use]
    pub fn s(v: &str) -> Json {
        Json::Str(v.to_owned())
    }

    /// The value as `serde_json` holds it (for comparisons that ignore key order).
    #[must_use]
    pub fn to_serde(&self) -> serde_json::Value {
        match self {
            Json::Null => serde_json::Value::Null,
            Json::Bool(b) => serde_json::Value::Bool(*b),
            Json::Int(i) => serde_json::Value::from(*i),
            Json::Float(f) => {
                serde_json::Number::from_f64(*f).map_or(serde_json::Value::Null, serde_json::Value::Number)
            }
            Json::Str(s) => serde_json::Value::String(s.clone()),
            Json::Arr(v) => serde_json::Value::Array(v.iter().map(Json::to_serde).collect()),
            Json::Obj(v) => serde_json::Value::Object(v.iter().map(|(k, x)| (k.clone(), x.to_serde())).collect()),
        }
    }
}

/// `json.dumps(v, indent=indent, ensure_ascii=ensure_ascii, sort_keys=sort_keys)` (indent given: `,` and `: `).
#[must_use]
pub fn dumps(v: &Json, indent: usize, ensure_ascii: bool, sort_keys: bool) -> String {
    let mut out = String::new();
    dump_into(v, indent, ensure_ascii, sort_keys, 0, &mut out);
    out
}

fn newline(indent: usize, level: usize, out: &mut String) {
    out.push('\n');
    for _ in 0..indent * level {
        out.push(' ');
    }
}

fn dump_into(v: &Json, indent: usize, ascii: bool, sort: bool, level: usize, out: &mut String) {
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Json::Float(f) => {
            if f.is_nan() {
                out.push_str("NaN");
            } else if f.is_infinite() {
                out.push_str(if *f > 0.0 { "Infinity" } else { "-Infinity" });
            } else {
                out.push_str(&float_repr(*f));
            }
        }
        Json::Str(s) => json_str(s, ascii, out),
        Json::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(indent, level + 1, out);
                dump_into(x, indent, ascii, sort, level + 1, out);
            }
            newline(indent, level, out);
            out.push(']');
        }
        Json::Obj(items) => {
            if items.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut refs: Vec<&(String, Json)> = items.iter().collect();
            if sort {
                refs.sort_by(|a, b| a.0.cmp(&b.0));
            }
            out.push('{');
            for (i, (k, x)) in refs.into_iter().map(|p| (&p.0, &p.1)).enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(indent, level + 1, out);
                json_str(k, ascii, out);
                out.push_str(": ");
                dump_into(x, indent, ascii, sort, level + 1, out);
            }
            newline(indent, level, out);
            out.push('}');
        }
    }
}

fn json_str(s: &str, ascii: bool, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (ascii && (c as u32) > 0x7E) => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{u:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `os.path.relpath(p, base)` with `/` separators, for paths under `base` (anything else is returned whole).
#[must_use]
pub fn rel(p: &Path, base: &Path) -> String {
    p.strip_prefix(base).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn dumps_has_python_layout() {
        let v = Json::Obj(vec![
            ("b".into(), Json::Arr(vec![])),
            (
                "a".into(),
                Json::Arr(vec![Json::Int(1), Json::Float(1.5), Json::s("é\u{1}")]),
            ),
            ("c".into(), Json::Obj(vec![])),
        ]);
        assert_eq!(
            dumps(&v, 0, false, true),
            "{\n\"a\": [\n1,\n1.5,\n\"é\\u0001\"\n],\n\"b\": [],\n\"c\": {}\n}"
        );
        assert_eq!(
            dumps(&Json::Arr(vec![Json::s("é")]), 1, true, false),
            "[\n \"\\u00e9\"\n]"
        );
    }

    #[test]
    fn whitespace_is_pythons() {
        assert_eq!(split_ws(" a\u{1c}b \t c\u{a0}"), vec!["a", "b", "c"]);
        assert_eq!(strip("\u{1f} x "), "x");
    }
}
