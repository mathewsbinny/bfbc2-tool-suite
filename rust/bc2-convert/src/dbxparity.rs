//! `dbxparitylib.instances` (round PX1): a partition's instances with their fields flattened field by field - nested
//! fields and array items by path, an array's length as `path#len`, a reference as its GUID - for `bfbc2 dbxparity`
//! (`bc2-cli bf1943::dbxparity`) and the module's binding `dbxparity_instances` (Project OPFOR's WW2 QA reads it).

use bc2_formats::dbx::{self, CONTAINER, DbxFile, Element};

use crate::pyfmt::OrderedMap;

/// A field's kind: an element kind's number, `ref` or `len`.
pub type Kind = String;
/// An instance's fields: path -> (kind, value), in `flatten`'s order.
pub type Fields = OrderedMap<String, (Kind, String)>;
/// `instances(data)`: upper-case guid -> (type, or `None` without one; fields).
pub type Instances = OrderedMap<String, (Option<String>, Fields)>;

/// `str.strip()`: Python's whitespace (`str.isspace`: Unicode's, and the separators `\x1c` - `\x1f`).
fn strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
}

/// `flatten(e, path, out)`.
pub fn flatten(f: &DbxFile, e: &Element, path: &str, out: &mut Fields) {
    let kids = e.children();
    let tag = f.tag(e);
    if e.kind == CONTAINER || (matches!(tag, "array" | "complex" | "instance") && !kids.is_empty()) {
        for (i, c) in kids.iter().enumerate() {
            let sub = match f.attr(c, "name") {
                Some(n) => format!("{path}.{n}"),
                None => format!("{path}[{i}]"),
            };
            flatten(f, c, &sub, out);
        }
        if tag == "array" {
            out.insert(format!("{path}#len"), ("len".to_owned(), kids.len().to_string()));
        }
        return;
    }
    if let Some(r) = f.attr(e, "ref") {
        let v = if r == "null" {
            "null".to_owned()
        } else {
            r.rsplit('/').next().unwrap_or("").to_lowercase()
        };
        out.insert(path.to_owned(), ("ref".to_owned(), v));
        return;
    }
    let v = dbx::value(f, e).map_or_else(|_| "?".to_owned(), |v| strip(&v).to_owned());
    out.insert(path.to_owned(), (e.kind.to_string(), v));
}

/// `instances(data)`: Err the message `dbx.parse` (or the tree's partition) raises.
///
/// # Errors
/// The parse error's text, or Python's error where the tree has no partition.
pub fn instances(data: &[u8]) -> Result<Instances, String> {
    let f = dbx::parse(data).map_err(|e| e.to_string())?;
    let Some(p) = f.roots.first() else {
        return Err("list index out of range".to_owned());
    };
    if p.kind != CONTAINER {
        return Err("'NoneType' object is not iterable".to_owned());
    }
    let mut out = Instances::new();
    for inst in f.instances() {
        let mut fields = Fields::new();
        flatten(&f, inst, "", &mut fields);
        let g = f.attr(inst, "guid").unwrap_or("").to_uppercase();
        out.insert(g, (f.attr(inst, "type").map(str::to_owned), fields));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn strips_python_whitespace() {
        assert_eq!(super::strip("\x1c 1.5\u{3000}\n"), "1.5");
    }
}
