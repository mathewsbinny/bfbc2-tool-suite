//! Turn `spec/typeinfo.json` into a Ghidra type plan (`index/types_plan.json`) for `ApplyTypes.java`.
//! Port of `tools/decomp/gen_types.py` (DC0 / DC1).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

const REF_ARRAY_SIZE: u64 = 20;
const VALUE_ARRAY_SIZE: u64 = 16;

#[derive(Debug, Clone, Serialize)]
struct FieldType {
    kind: &'static str,
    name: String,
}

#[derive(Debug, Clone, Serialize)]
struct MemberPlan {
    name: String,
    offset: u64,
    #[serde(rename = "type")]
    ty: FieldType,
}

#[derive(Debug, Clone, Serialize)]
struct TypeEntry {
    name: String,
    kind: &'static str,
    size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    module: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    members: Option<Vec<MemberPlan>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<Vec<(String, i64)>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct TypePlan {
    about: &'static str,
    count: usize,
    types: Vec<TypeEntry>,
}

fn prim_builtin(name: &str) -> Option<&'static str> {
    match name {
        "Boolean" => Some("bool"),
        "Int8" => Some("sbyte"),
        "Uint8" => Some("byte"),
        "Int16" => Some("short"),
        "Uint16" => Some("ushort"),
        "Int32" => Some("int"),
        "Uint32" => Some("uint"),
        "Int64" => Some("longlong"),
        "Uint64" => Some("ulonglong"),
        "Float32" => Some("float"),
        "Float64" => Some("double"),
        _ => None,
    }
}

fn special_struct(name: &str) -> Option<&'static str> {
    match name {
        "String" | "FileRef" => Some("String"),
        "Guid" => Some("Guid"),
        _ => None,
    }
}

fn field_type(
    ty_name: &str,
    recs: &BTreeMap<String, &Value>,
    arrays: &mut BTreeMap<String, TypeEntry>,
) -> Result<FieldType, String> {
    if let Some(el) = ty_name.strip_suffix("[]") {
        let is_ref = recs
            .get(el)
            .and_then(|v| v.get("kind"))
            .and_then(Value::as_str)
            == Some("class");
        let name = if is_ref {
            format!("RefArray<{el}>")
        } else {
            format!("Array<{el}>")
        };
        arrays.entry(name.clone()).or_insert_with(|| TypeEntry {
            name: name.clone(),
            kind: "struct",
            size: if is_ref {
                REF_ARRAY_SIZE
            } else {
                VALUE_ARRAY_SIZE
            },
            module: None,
            members: Some(Vec::new()),
            values: None,
            parent: None,
            note: Some(format!("array of {el}")),
        });
        return Ok(FieldType {
            kind: "struct",
            name,
        });
    }
    if let Some(builtin) = prim_builtin(ty_name) {
        return Ok(FieldType {
            kind: "builtin",
            name: builtin.to_owned(),
        });
    }
    if let Some(spec) = special_struct(ty_name) {
        return Ok(FieldType {
            kind: "struct",
            name: spec.to_owned(),
        });
    }
    let rec = recs
        .get(ty_name)
        .ok_or_else(|| format!("unknown typeinfo record {ty_name:?}"))?;
    let kind = rec
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("value type");
    let fk = match kind {
        "enumeration" => "enum",
        "class" => "pointer",
        _ => "struct",
    };
    Ok(FieldType {
        kind: fk,
        name: ty_name.to_owned(),
    })
}

fn visit(
    name: &str,
    embeds: &BTreeMap<String, BTreeSet<String>>,
    seen: &mut BTreeSet<String>,
    order: &mut Vec<String>,
) {
    if !seen.insert(name.to_owned()) {
        return;
    }
    if let Some(deps) = embeds.get(name) {
        for dep in deps {
            visit(dep, embeds, seen, order);
        }
    }
    order.push(name.to_owned());
}

pub(super) fn build_plan(records: &serde_json::Map<String, Value>) -> Result<TypePlan, String> {
    let recs: BTreeMap<String, &Value> = records.iter().map(|(k, v)| (k.clone(), v)).collect();
    let mut arrays: BTreeMap<String, TypeEntry> = BTreeMap::new();
    let mut types: BTreeMap<String, TypeEntry> = BTreeMap::new();

    types.insert(
        "String".to_owned(),
        TypeEntry {
            name: "String".to_owned(),
            kind: "struct",
            size: 12,
            module: None,
            members: Some(vec![
                MemberPlan {
                    name: "begin".to_owned(),
                    offset: 0,
                    ty: FieldType {
                        kind: "builtin",
                        name: "char *".to_owned(),
                    },
                },
                MemberPlan {
                    name: "end".to_owned(),
                    offset: 4,
                    ty: FieldType {
                        kind: "builtin",
                        name: "char *".to_owned(),
                    },
                },
                MemberPlan {
                    name: "capacity".to_owned(),
                    offset: 8,
                    ty: FieldType {
                        kind: "builtin",
                        name: "char *".to_owned(),
                    },
                },
            ]),
            values: None,
            parent: None,
            note: Some("String / FileRef: an eastl string".to_owned()),
        },
    );
    types.insert(
        "Guid".to_owned(),
        TypeEntry {
            name: "Guid".to_owned(),
            kind: "struct",
            size: 16,
            module: None,
            members: Some(Vec::new()),
            values: None,
            parent: None,
            note: Some("Guid".to_owned()),
        },
    );

    let mut embeds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for (name, rec) in &recs {
        let kind = rec.get("kind").and_then(Value::as_str).unwrap_or("");
        let size = rec.get("size").and_then(Value::as_u64).unwrap_or(0);
        let module = rec
            .get("module")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);

        if kind == "enumeration" {
            let mut vals = Vec::new();
            if let Some(arr) = rec.get("values").and_then(Value::as_array) {
                for item in arr {
                    if let Some(pair) = item.as_array()
                        && let (Some(v), Some(n)) = (
                            pair.first().and_then(Value::as_str),
                            pair.get(1).and_then(Value::as_i64),
                        )
                    {
                        vals.push((v.to_owned(), n));
                    }
                }
            }
            types.insert(
                name.clone(),
                TypeEntry {
                    name: name.clone(),
                    kind: "enum",
                    size,
                    module,
                    members: None,
                    values: Some(vals),
                    parent: None,
                    note: None,
                },
            );
            continue;
        }

        if kind != "class" && kind != "value type" {
            continue;
        }

        let mut members = Vec::new();
        let mut deps = BTreeSet::new();
        let parent_raw = rec.get("parent").and_then(Value::as_str);
        if let Some(parent) = parent_raw
            && let Some(prec) = recs.get(parent)
            && prec.get("size").and_then(Value::as_u64).unwrap_or(u64::MAX) <= size
            && prec.get("kind").and_then(Value::as_str) == Some("class")
        {
            members.push(MemberPlan {
                name: format!("super_{parent}"),
                offset: 0,
                ty: FieldType {
                    kind: "struct",
                    name: parent.to_owned(),
                },
            });
            deps.insert(parent.to_owned());
        }

        let mut fields: Vec<(String, String, u64)> = Vec::new();
        if let Some(arr) = rec.get("fields").and_then(Value::as_array) {
            for item in arr {
                if let Some(triple) = item.as_array()
                    && let (Some(fname), Some(ftype), Some(off)) = (
                        triple.first().and_then(Value::as_str),
                        triple.get(1).and_then(Value::as_str),
                        triple.get(2).and_then(Value::as_u64),
                    )
                {
                    fields.push((fname.to_owned(), ftype.to_owned(), off));
                }
            }
        }
        fields.sort_by_key(|f| f.2);

        for (fname, ftype, off) in fields {
            let ft = field_type(&ftype, &recs, &mut arrays)?;
            if ft.kind == "struct" {
                deps.insert(ft.name.clone());
            }
            members.push(MemberPlan {
                name: fname,
                offset: off,
                ty: ft,
            });
        }

        let parent_clean = parent_raw
            .filter(|p| recs.contains_key(*p) && *p != name.as_str())
            .map(ToOwned::to_owned);
        let mod_str = module.as_deref().unwrap_or("");
        let note = match parent_raw {
            Some(p) if !p.is_empty() => format!("{kind} {name} ({mod_str}), parent {p}"),
            _ => format!("{kind} {name} ({mod_str})"),
        };

        types.insert(
            name.clone(),
            TypeEntry {
                name: name.clone(),
                kind: "struct",
                size,
                module,
                members: Some(members),
                values: None,
                parent: parent_clean,
                note: Some(note),
            },
        );
        embeds.insert(name.clone(), deps);
    }

    for (k, v) in arrays {
        types.insert(k, v);
    }

    let mut order = Vec::with_capacity(types.len());
    let mut seen = BTreeSet::new();
    for name in types.keys() {
        visit(name, &embeds, &mut seen, &mut order);
    }

    let ordered: Vec<TypeEntry> = order
        .into_iter()
        .filter_map(|n| types.remove(&n))
        .collect();
    Ok(TypePlan {
        about: "Ghidra type plan from spec/typeinfo.json (bfbc2 decomp gen-types); facts only.",
        count: ordered.len(),
        types: ordered,
    })
}

pub(super) fn run_gen_types(typeinfo_path: &Path, out_path: &Path) -> Result<String, String> {
    let raw = fs::read_to_string(typeinfo_path)
        .map_err(|e| format!("read {}: {e}", typeinfo_path.display()))?;
    let doc: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("parse {}: {e}", typeinfo_path.display()))?;
    let records = doc
        .get("records")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("missing 'records' object in {}", typeinfo_path.display()))?;
    let plan = build_plan(records)?;
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(&plan)
        .map_err(|e| format!("serialize type plan: {e}"))?;
    fs::write(out_path, json).map_err(|e| format!("write {}: {e}", out_path.display()))?;

    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for t in &plan.types {
        *kinds.entry(t.kind).or_insert(0) += 1;
    }
    Ok(format!("{} types {kinds:?} -> {}", plan.count, out_path.display()))
}
