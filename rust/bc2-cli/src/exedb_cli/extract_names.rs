//! Collect every named `BFBC2Game.exe` address from the spec, crash-reader symbols, private research,
//! hook tables (OPFOR, `battlefield-opfor`, and WW2 DLL), and optional old Ghidra symbols (`index/names.json`).
//! Port of `tools/exedb/extract_names.py` (DC0 / DC1).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde::Serialize;
use serde_json::Value;

const PRECEDENCE: &[&str] = &["spec", "symbols", "research", "hooks", "ghidra"];
const DEFAULT_RANGES: &[(u32, u32)] = &[(0x0040_1000, 0x01D1_2C00)];

const STOP_WORDS: &[&str] = &[
    "a",
    "an",
    "the",
    "its",
    "it",
    "this",
    "that",
    "these",
    "those",
    "of",
    "to",
    "in",
    "on",
    "at",
    "by",
    "for",
    "from",
    "with",
    "and",
    "or",
    "as",
    "is",
    "are",
    "was",
    "be",
    "been",
    "calls",
    "call",
    "called",
    "via",
    "then",
    "than",
    "which",
    "who",
    "when",
    "where",
    "while",
    "into",
    "onto",
    "per",
    "each",
    "every",
    "one",
    "two",
    "three",
    "four",
    "first",
    "second",
    "last",
    "next",
    "same",
    "other",
    "own",
    "their",
    "there",
    "here",
    "also",
    "only",
    "not",
    "no",
    "but",
    "if",
    "so",
    "up",
    "down",
    "out",
    "over",
    "under",
    "after",
    "before",
    "about",
    "see",
    "e.g",
    "eg",
    "i.e",
    "ie",
    "cf",
    "jumps",
    "jump",
    "returns",
    "return",
    "reaches",
    "reached",
    "runs",
    "run",
    "sets",
    "set",
    "reads",
    "read",
    "writes",
    "write",
    "gets",
    "get",
    "takes",
    "take",
    "puts",
    "put",
    "uses",
    "used",
    "use",
    "does",
    "do",
    "done",
    "has",
    "have",
    "had",
    "makes",
    "make",
    "keeps",
    "keep",
    "test",
    "tests",
    "tested",
    "slot",
    "slots",
    "case",
    "cases",
    "function",
    "functions",
    "code",
    "address",
    "addresses",
    "offset",
    "exe",
    "bfbc2game",
    "exits",
    "branch",
    "branches",
    "byte",
    "bytes",
    "dword",
    "word",
    "value",
    "values",
    "field",
    "fields",
    "range",
    "caller",
    "callers",
    "callee",
    "callees",
    "site",
    "sites",
    "instruction",
    "instructions",
    "near",
    "inside",
    "within",
    "between",
    "through",
    "hook",
    "hooked",
    "patch",
    "patched",
];

struct Regexes {
    hex: Regex,
    rule_head: Regex,
    head: Regex,
    qualified_after: Regex,
    qualified_before: Regex,
    qualified_full: Regex,
    ticked_before: Regex,
    bold_before: Regex,
    range_end: Regex,
    strip_hex_off: Regex,
    word: Regex,
    hex_like_word: Regex,
    camel_or_upper: Regex,
    sym_line: Regex,
    const_cpp: Regex,
    const_rs: Regex,
    old_skip: Regex,
    paren: Regex,
    tick_span: Regex,
    seg_split: Regex,
}

fn rx() -> Result<&'static Regexes, String> {
    static CACHE: OnceLock<Result<Regexes, String>> = OnceLock::new();
    let res = CACHE.get_or_init(|| {
        let mk = |pat: &str| Regex::new(pat).map_err(|e| format!("regex {pat}: {e}"));
        Ok(Regexes {
            hex: mk(
                r"(?i)(?:^|[^0-9A-Za-z_])0x(?:00)?([0-9A-Fa-f]{6,8}|[0-9A-Fa-f]{2}_[0-9A-Fa-f]{4})(?:[^0-9A-Za-z_]|$)",
            )?,
            rule_head: mk(r"^#{3,4}\s+([A-Z][A-Z0-9]*(?:-[A-Z0-9]+)*-\d+):")?,
            head: mk(r"^#{1,6}\s")?,
            qualified_after: mk(r"^[`\s)]*`?(~?[A-Za-z_][A-Za-z0-9_<>]*(?:::~?[A-Za-z_][A-Za-z0-9_<>]*)+)`?")?,
            qualified_before: mk(r"`?(~?[A-Za-z_][A-Za-z0-9_<>]*(?:::~?[A-Za-z_][A-Za-z0-9_<>]*)+)`?[`\s(]*$")?,
            qualified_full: mk(r"^~?[A-Za-z_][A-Za-z0-9_<>]*(?:::~?[A-Za-z_][A-Za-z0-9_<>]*)+$")?,
            ticked_before: mk(r"`([A-Za-z_][A-Za-z0-9_]*)`[\s(]*`?$")?,
            bold_before: mk(r"\*\*([^*]{2,60})\*\*([^*]{0,6})$")?,
            range_end: mk(r"(0x[0-9A-Fa-f_]+`?\s*(-|–|to)\s*`?)$")?,
            strip_hex_off: mk(r"0x[0-9A-Fa-f_]+|\bx[0-9A-Fa-f]{2,}\b|\+\S*")?,
            word: mk(r"[A-Za-z][A-Za-z0-9]*")?,
            hex_like_word: mk(r"^x?[0-9A-Fa-f]*[0-9][0-9A-Fa-f]*$")?,
            camel_or_upper: mk(r"[a-z][A-Z]|^[A-Z][a-z]+[A-Z]|^[A-Z]{2,}")?,
            sym_line: mk(r"^([0-9A-Fa-f]{8})\s+([^|]+?)\s*(?:\|\s*(.*))?$")?,
            const_cpp: mk(r"constexpr\s+uintptr_t\s+(k[A-Za-z0-9_]+)\s*=\s*0x([0-9A-Fa-f]{6,8})\s*;\s*(?://\s*(.*))?")?,
            const_rs: mk(r"pub\s+const\s+([A-Z0-9_]+)\s*:\s*usize\s*=\s*0x([0-9A-Fa-f_]{6,11})\s*;")?,
            old_skip: mk(r"RTTI|vftable|meta_ptr|^Ordinal_|^\?|^Rsrc_")?,
            paren: mk(r"\([^)]*\)")?,
            tick_span: mk(r"`[^`]*`")?,
            seg_split: mk(r"[,;:(\[|.=>]|\s-\s|->")?,
        })
    });
    res.as_ref().map_err(Clone::clone)
}

#[derive(Debug, Clone)]
struct Cand {
    source: &'static str,
    name: Option<String>,
    where_: String,
    context: String,
    rule: Option<String>,
    quality: u8,
}

#[derive(Debug, Clone, Serialize)]
struct CiteOut {
    source: &'static str,
    #[serde(rename = "where")]
    where_: String,
    rule: Option<String>,
    name: Option<String>,
    context: String,
}

#[derive(Debug, Clone, Serialize)]
struct EntryOut {
    addr: u32,
    name: Option<String>,
    name_source: Option<&'static str>,
    name_quality: u8,
    rules: Vec<String>,
    sources: Vec<&'static str>,
    cites: Vec<CiteOut>,
    conflict: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct ConflictOut {
    addr: u32,
    chosen: Option<String>,
    source: Option<&'static str>,
    others: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct NamesDoc {
    about: &'static str,
    citations: BTreeMap<&'static str, usize>,
    addresses: usize,
    named: usize,
    conflicts: Vec<ConflictOut>,
    entries: Vec<EntryOut>,
}

fn is_stop(w: &str) -> bool {
    let low = w.to_ascii_lowercase();
    STOP_WORDS.contains(&low.as_str())
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let b0 = *buf.get(off)?;
    let b1 = *buf.get(off.checked_add(1)?)?;
    Some(u16::from_le_bytes([b0, b1]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let b0 = *buf.get(off)?;
    let b1 = *buf.get(off.checked_add(1)?)?;
    let b2 = *buf.get(off.checked_add(2)?)?;
    let b3 = *buf.get(off.checked_add(3)?)?;
    Some(u32::from_le_bytes([b0, b1, b2, b3]))
}

fn image_ranges(exe: Option<&Path>) -> Vec<(u32, u32)> {
    let Some(p) = exe else {
        return DEFAULT_RANGES.to_vec();
    };
    let Ok(data) = fs::read(p) else {
        return DEFAULT_RANGES.to_vec();
    };
    let header = data.get(..4096).unwrap_or(&data);
    let Some(pe) = read_u32_le(header, 0x3C).map(|v| v as usize) else {
        return DEFAULT_RANGES.to_vec();
    };
    let Some(n) = read_u16_le(header, pe.saturating_add(6)).map(usize::from) else {
        return DEFAULT_RANGES.to_vec();
    };
    let Some(opt) = read_u16_le(header, pe.saturating_add(20)).map(usize::from) else {
        return DEFAULT_RANGES.to_vec();
    };
    let Some(base) = read_u32_le(header, pe.saturating_add(24 + 28)) else {
        return DEFAULT_RANGES.to_vec();
    };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let off = pe.saturating_add(24 + opt + 40 * i + 8);
        if let (Some(vs), Some(va)) = (read_u32_le(header, off), read_u32_le(header, off + 4)) {
            out.push((base.wrapping_add(va), base.wrapping_add(va).wrapping_add(vs)));
        }
    }
    if out.is_empty() { DEFAULT_RANGES.to_vec() } else { out }
}

fn in_image(a: u32, ranges: &[(u32, u32)]) -> bool {
    ranges.iter().any(|&(s, e)| a >= s && a < e)
}

fn ident(text: &str, r: &Regexes) -> Option<String> {
    let trimmed = text.trim().trim_matches(|c| matches!(c, '`' | '*' | '"' | '\'')).trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("::") && r.qualified_full.is_match(trimmed) {
        return Some(trimmed.to_owned());
    }
    let cleaned = r.strip_hex_off.replace_all(trimmed, " ");
    let mut words: Vec<&str> = r
        .word
        .find_iter(&cleaned)
        .map(|m| m.as_str())
        .filter(|w| !r.hex_like_word.is_match(w))
        .collect();
    while let Some(first) = words.first()
        && is_stop(first)
    {
        words.remove(0);
    }
    while let Some(last) = words.last()
        && is_stop(last)
    {
        words.pop();
    }
    if words.is_empty() || words.iter().all(|w| is_stop(w)) || words.len() > 6 {
        return None;
    }
    let joined = words.join("_");
    (joined.len() >= 3).then_some(joined)
}

fn plain(n: Option<String>, r: &Regexes) -> Option<String> {
    let s = n?;
    if !s.contains('_') && !r.camel_or_upper.is_match(&s) {
        return None;
    }
    Some(s)
}

fn find_hex_matches(line: &str, r: &Regexes) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < line.len() {
        let Some(slice) = line.get(pos..) else {
            break;
        };
        let Some(caps) = r.hex.captures(slice) else {
            break;
        };
        let Some(g1) = caps.get(1) else {
            break;
        };
        let full_start = pos + g1.start().saturating_sub(2);
        // Find the actual "0x" prefix right before group 1 (accounting for optional "00").
        let prefix_search = line.get(pos..pos + g1.start()).unwrap_or("");
        let ox_rel = prefix_search.rfind("0x").or_else(|| prefix_search.rfind("0X"));
        let start = ox_rel.map_or(full_start, |i| pos + i);
        let end = pos + g1.end();
        out.push((start, end, g1.as_str().to_owned()));
        pos = end;
    }
    out
}

fn name_near(line: &str, start: usize, end: usize, r: &Regexes) -> (Option<String>, u8) {
    let before = line.get(..start).unwrap_or("");
    let after = line.get(end..).unwrap_or("");
    let matched = line.get(start..end).unwrap_or("");

    if let Some(c) = r.qualified_after.captures(after)
        && let Some(m) = c.get(1)
    {
        return (Some(m.as_str().to_owned()), 3);
    }
    if let Some(c) = r.qualified_before.captures(before)
        && let Some(m) = c.get(1)
    {
        return (Some(m.as_str().to_owned()), 3);
    }
    if let Some(c) = r.ticked_before.captures(before)
        && let Some(m) = c.get(1)
        && let Some(id) = ident(m.as_str(), r)
    {
        return (Some(id), 3);
    }
    if line.trim_start().starts_with('|') && line.matches('|').count() >= 3 {
        let cells: Vec<&str> = line.trim().trim_matches('|').split('|').map(str::trim).collect();
        if cells.len() > 1
            && cells
                .get(1)
                .is_some_and(|c| c.trim_start_matches('`').starts_with(matched))
            && find_hex_matches(line, r).len() == 1
            && cells
                .first()
                .is_some_and(|c| !c.contains(',') && c.matches('`').count() <= 2)
        {
            let first_cell = cells.first().copied().unwrap_or("");
            let stripped = r.paren.replace_all(first_cell, "");
            if let Some(n) = plain(ident(&stripped, r), r) {
                return (Some(n), 2);
            }
        }
    }
    if let Some(c) = r.bold_before.captures(before)
        && let (Some(b1), Some(b2)) = (c.get(1), c.get(2))
        && find_hex_matches(b2.as_str(), r).is_empty()
    {
        let stripped = r.paren.replace_all(b1.as_str(), "");
        if let Some(n) = plain(ident(&stripped, r), r) {
            return (Some(n), 2);
        }
    }
    let seg = r.seg_split.split(before).last().unwrap_or("");
    let no_ticks = r.tick_span.replace_all(seg, " ").replace('`', " ");
    let words: Vec<&str> = no_ticks.split_whitespace().collect();
    let tail_start = words.len().saturating_sub(5);
    let tail = words.get(tail_start..).unwrap_or(&[]).join(" ");
    match plain(ident(&tail, r), r) {
        Some(n) => (Some(n), 1),
        None => (None, 0),
    }
}

fn char_floor(s: &str, mut idx: usize) -> usize {
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn char_ceil(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

fn scan_markdown(
    entries: &mut BTreeMap<u32, Vec<Cand>>,
    path: &Path,
    rel: &str,
    source: &'static str,
    ranges: &[(u32, u32)],
    with_rules: bool,
    r: &Regexes,
) -> usize {
    let Ok(raw) = fs::read(path) else {
        return 0;
    };
    let text = String::from_utf8_lossy(&raw);
    let mut n = 0usize;
    let mut rule: Option<String> = None;
    for (idx, line) in text.lines().enumerate() {
        let lineno = idx + 1;
        if let Some(c) = r.rule_head.captures(line)
            && let Some(m) = c.get(1)
        {
            rule = Some(m.as_str().to_owned());
        } else if r.head.is_match(line) {
            rule = None;
        }
        for (start, end, digits) in find_hex_matches(line, r) {
            let clean = digits.replace('_', "");
            let Ok(a) = u32::from_str_radix(&clean, 16) else {
                continue;
            };
            if !in_image(a, ranges) {
                continue;
            }
            let before = line.get(..start).unwrap_or("");
            let (nm, q) = if r.range_end.is_match(before) {
                (None, 0)
            } else {
                name_near(line, start, end, r)
            };
            let lo = char_floor(line, start.saturating_sub(110));
            let hi = char_ceil(line, end.saturating_add(110));
            let ctx = line.get(lo..hi).unwrap_or("").trim().to_owned();
            entries.entry(a).or_default().push(Cand {
                source,
                name: nm,
                where_: format!("{rel}:{lineno}"),
                context: ctx,
                rule: if with_rules { rule.clone() } else { None },
                quality: q,
            });
            n += 1;
        }
    }
    n
}

fn scan_symbols(entries: &mut BTreeMap<u32, Vec<Cand>>, path: &Path, ranges: &[(u32, u32)], r: &Regexes) -> usize {
    let Ok(text) = fs::read_to_string(path) else {
        return 0;
    };
    let mut n = 0usize;
    for (idx, line) in text.lines().enumerate() {
        if line.starts_with('#') {
            continue;
        }
        let Some(c) = r.sym_line.captures(line) else {
            continue;
        };
        let (Some(m1), Some(m2)) = (c.get(1), c.get(2)) else {
            continue;
        };
        let Ok(a) = u32::from_str_radix(m1.as_str(), 16) else {
            continue;
        };
        if !in_image(a, ranges) {
            continue;
        }
        let raw = m2.as_str().trim();
        let nm = if r.qualified_full.is_match(raw) {
            Some(raw.to_owned())
        } else {
            ident(&raw.replace(':', " "), r)
        };
        let ctx = match c.get(3) {
            Some(m3) => format!("{raw} | {}", m3.as_str()),
            None => raw.to_owned(),
        };
        entries.entry(a).or_default().push(Cand {
            source: "symbols",
            name: nm,
            where_: format!("symbols_795745.txt:{}", idx + 1),
            context: ctx,
            rule: None,
            quality: 2,
        });
        n += 1;
    }
    n
}

fn title_camel(raw: &str) -> String {
    let mut out = String::new();
    for part in raw.split('_') {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            for ch in chars {
                out.push(ch.to_ascii_lowercase());
            }
        }
    }
    out
}

fn scan_hooks(
    entries: &mut BTreeMap<u32, Vec<Cand>>,
    path: &Path,
    rel: &str,
    ranges: &[(u32, u32)],
    rx: &Regexes,
) -> usize {
    let Ok(raw) = fs::read(path) else {
        return 0;
    };
    let text = String::from_utf8_lossy(&raw);
    let lines: Vec<&str> = text.lines().collect();
    let mut count = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        for (is_cpp, pat) in [(true, &rx.const_cpp), (false, &rx.const_rs)] {
            let Some(cap) = pat.captures(line) else {
                continue;
            };
            let (Some(m1), Some(m2)) = (cap.get(1), cap.get(2)) else {
                continue;
            };
            let Ok(addr) = u32::from_str_radix(&m2.as_str().replace('_', ""), 16) else {
                continue;
            };
            if !in_image(addr, ranges) {
                continue;
            }
            let raw_name = m1.as_str();
            let nm = if raw_name.starts_with('k') && raw_name.chars().nth(1).is_some_and(char::is_uppercase) {
                raw_name.get(1..).unwrap_or(raw_name).to_owned()
            } else {
                title_camel(raw_name)
            };
            let mut above = Vec::new();
            let mut prev_idx = idx;
            while prev_idx > 0 && above.len() < 3 {
                prev_idx -= 1;
                if let Some(prev) = lines.get(prev_idx) {
                    let trimmed = prev.trim();
                    if trimmed.starts_with("//") {
                        above.push(trimmed.trim_start_matches('/').trim().to_owned());
                    } else {
                        break;
                    }
                }
            }
            above.reverse();
            if is_cpp && let Some(m3) = cap.get(3) {
                above.push(m3.as_str().trim().to_owned());
            }
            let mut ctx = above.join(" ");
            if ctx.len() > 300 {
                let cut = char_floor(&ctx, 300);
                ctx.truncate(cut);
            }
            if ctx.is_empty() {
                raw_name.clone_into(&mut ctx);
            }
            entries.entry(addr).or_default().push(Cand {
                source: "hooks",
                name: Some(nm),
                where_: format!("{rel}:{}", idx + 1),
                context: ctx,
                rule: None,
                quality: 2,
            });
            count += 1;
        }
    }
    count
}

fn scan_old_ghidra(entries: &mut BTreeMap<u32, Vec<Cand>>, path: &Path, ranges: &[(u32, u32)], r: &Regexes) -> usize {
    let Ok(text) = fs::read_to_string(path) else {
        return 0;
    };
    let fname = path
        .file_name()
        .map_or_else(|| "old_symbols.jsonl".to_owned(), |s| s.to_string_lossy().into_owned());
    let mut n = 0usize;
    for (idx, line) in text.lines().enumerate() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(nm) = v.get("name").and_then(Value::as_str) else {
            continue;
        };
        if r.old_skip.is_match(nm) {
            continue;
        }
        let Some(a) = v.get("addr").and_then(Value::as_u64).map(|x| x as u32) else {
            continue;
        };
        if !in_image(a, ranges) {
            continue;
        }
        let mut ctx = v
            .get("comment")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(nm)
            .to_owned();
        if ctx.len() > 300 {
            let cut = char_floor(&ctx, 300);
            ctx.truncate(cut);
        }
        entries.entry(a).or_default().push(Cand {
            source: "ghidra",
            name: Some(nm.to_owned()),
            where_: format!("{fname}:{}", idx + 1),
            context: ctx,
            rule: None,
            quality: 2,
        });
        n += 1;
    }
    n
}

fn norm(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn rank(c: &Cand) -> (u8, i32, u8) {
    let prec_idx = PRECEDENCE
        .iter()
        .position(|&p| p == c.source)
        .unwrap_or(PRECEDENCE.len());
    (u8::from(c.quality >= 2), -(prec_idx as i32), c.quality)
}

fn resolve(addr: u32, cands: &[Cand]) -> EntryOut {
    let best = cands.iter().filter(|c| c.name.is_some()).max_by_key(|c| rank(c));
    let rules: Vec<String> = cands
        .iter()
        .filter_map(|c| c.rule.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let sources: Vec<&'static str> = cands
        .iter()
        .map(|c| c.source)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut others = BTreeSet::new();
    if let Some(b) = best {
        let best_norm = norm(b.name.as_deref().unwrap_or(""));
        for c in cands {
            if let Some(cn) = &c.name
                && c.source != b.source
                && c.quality >= 2
                && norm(cn) != best_norm
            {
                others.insert(cn.clone());
            }
        }
    }
    let cites: Vec<CiteOut> = cands
        .iter()
        .take(12)
        .map(|c| CiteOut {
            source: c.source,
            where_: c.where_.clone(),
            rule: c.rule.clone(),
            name: c.name.clone(),
            context: c.context.clone(),
        })
        .collect();
    EntryOut {
        addr,
        name: best.and_then(|b| b.name.clone()),
        name_source: best.map(|b| b.source),
        name_quality: best.map_or(0, |b| b.quality),
        rules,
        sources,
        cites,
        conflict: others.into_iter().collect(),
    }
}

fn collect_files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_files(&p, ext, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some(ext) {
            out.push(p);
        }
    }
}

/// The hook tables of an extracted copy of the retired Project OPFOR BFBC2: `src\dll\bc2.h`, then its other `.h` /
/// `.cpp` files (cited as `opfor:<path>`).
fn scan_opfor_hooks(entries: &mut BTreeMap<u32, Vec<Cand>>, opfor: &Path, ranges: &[(u32, u32)], r: &Regexes) -> usize {
    let mut n = 0usize;
    let dll = opfor.join("src").join("dll");
    let bc2h = dll.join("bc2.h");
    if bc2h.is_file() {
        n += scan_hooks(entries, &bc2h, "opfor:src/dll/bc2.h", ranges, r);
    }
    if dll.is_dir() {
        let mut dll_files = Vec::new();
        collect_files(&dll, "h", &mut dll_files);
        collect_files(&dll, "cpp", &mut dll_files);
        for p in dll_files {
            if p == bc2h {
                continue;
            }
            let rel = format!(
                "opfor:{}",
                p.strip_prefix(opfor).unwrap_or(&p).to_string_lossy().replace('\\', "/")
            );
            n += scan_hooks(entries, &p, &rel, ranges, r);
        }
    }
    n
}

pub(super) struct ExtractOpts<'a> {
    pub suite: &'a Path,
    /// an extracted copy of the retired Project OPFOR BFBC2 (`--opfor`; its `src\dll` hook tables), else none
    pub opfor: Option<&'a Path>,
    pub bfopfor: &'a Path,
    pub private_db: &'a Path,
    pub old_symbols: Option<&'a Path>,
    pub exe: Option<&'a Path>,
    pub out: &'a Path,
}

#[allow(clippy::too_many_lines, reason = "extract-names pipeline scans all corpus sources")]
pub(super) fn run_extract_names(opts: &ExtractOpts<'_>) -> Result<String, String> {
    let r = rx()?;
    let default_exe = bc2_gamefs::game::find_game_exe(opts.suite, true);
    let ranges = image_ranges(opts.exe.or(default_exe.as_deref()));

    let mut entries: BTreeMap<u32, Vec<Cand>> = BTreeMap::new();
    let mut counts: BTreeMap<&'static str, usize> = BTreeMap::new();

    // 1. spec/**/*.md
    let mut spec_files = Vec::new();
    collect_files(&opts.suite.join("spec"), "md", &mut spec_files);
    let mut spec_n = 0usize;
    for p in spec_files {
        let rel = p
            .strip_prefix(opts.suite)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        spec_n += scan_markdown(&mut entries, &p, &rel, "spec", &ranges, true, r);
    }
    counts.insert("spec", spec_n);

    // 2. symbols_795745.txt
    let syms_path = opts
        .suite
        .join("rust")
        .join("bc2-cli")
        .join("src")
        .join("crash")
        .join("symbols_795745.txt");
    let sym_n = if syms_path.is_file() {
        scan_symbols(&mut entries, &syms_path, &ranges, r)
    } else {
        0
    };
    counts.insert("symbols", sym_n);

    // 3. private research
    let research = opts
        .private_db
        .join("opfor-research")
        .join("research")
        .join("BFBC2_DECOMP_RESEARCH.md");
    let res_n = if research.is_file() {
        scan_markdown(
            &mut entries,
            &research,
            "private:opfor-research/research/BFBC2_DECOMP_RESEARCH.md",
            "research",
            &ranges,
            false,
            r,
        )
    } else {
        0
    };
    counts.insert("research", res_n);

    // 4. hooks: OPFOR bc2.h + WW2 DLL headers/sources (only with --opfor: an extracted copy of the retired project)
    //    + battlefield-opfor crates (*.rs mentioning bc2_795745)
    let mut hooks_n = 0usize;
    if let Some(opfor) = opts.opfor {
        hooks_n += scan_opfor_hooks(&mut entries, opfor, &ranges, r);
    }
    let bfo_crates = opts.bfopfor.join("crates");
    if bfo_crates.is_dir() {
        let mut rs_files = Vec::new();
        collect_files(&bfo_crates, "rs", &mut rs_files);
        for p in rs_files {
            if let Ok(raw) = fs::read(&p) {
                let txt = String::from_utf8_lossy(&raw);
                if txt.contains("bc2_795745") {
                    let rel = format!(
                        "battlefield-opfor:{}",
                        p.strip_prefix(opts.bfopfor)
                            .unwrap_or(&p)
                            .to_string_lossy()
                            .replace('\\', "/")
                    );
                    hooks_n += scan_hooks(&mut entries, &p, &rel, &ranges, r);
                }
            }
        }
    }
    counts.insert("hooks", hooks_n);

    // 5. optional old Ghidra symbols
    let gh_n = opts
        .old_symbols
        .filter(|p| p.is_file())
        .map_or(0, |p| scan_old_ghidra(&mut entries, p, &ranges, r));
    counts.insert("ghidra", gh_n);

    let rows: Vec<EntryOut> = entries.iter().map(|(&addr, cands)| resolve(addr, cands)).collect();
    let named = rows.iter().filter(|r| r.name.is_some()).count();
    let conflicts: Vec<ConflictOut> = rows
        .iter()
        .filter(|r| !r.conflict.is_empty())
        .map(|r| ConflictOut {
            addr: r.addr,
            chosen: r.name.clone(),
            source: r.name_source,
            others: r.conflict.clone(),
        })
        .collect();

    let doc = NamesDoc {
        about: "Named BFBC2Game.exe (PC build 795745) addresses from the spec and Project OPFOR BFBC2; bc2tools exedb extract-names. Facts only; kept beside the private database.",
        citations: counts.clone(),
        addresses: rows.len(),
        named,
        conflicts,
        entries: rows,
    };

    if let Some(parent) = opts.out.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(&doc).map_err(|e| format!("serialize names: {e}"))?;
    fs::write(opts.out, json).map_err(|e| format!("write {}: {e}", opts.out.display()))?;

    Ok(format!(
        "{} addresses ({} named) from {:?}; {} name conflicts -> {}",
        doc.addresses,
        doc.named,
        counts,
        doc.conflicts.len(),
        opts.out.display()
    ))
}
