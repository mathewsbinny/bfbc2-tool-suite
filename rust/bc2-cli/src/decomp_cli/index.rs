//! Build and query the private decompiled database index (`<db>/index/decomp.bin`).
//! Pure-Rust port of `tools/decomp/build_index.py` and `tools/decomp/decomp.py` (DC0 / DC1).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

const MAGIC: &[u8; 4] = b"BC2D";
const VERSION: u32 = 1;

#[derive(Debug, Clone)]
pub(super) struct FuncRow {
    pub addr: u32,
    pub end: u32,
    pub size: u32,
    pub name: String,
    pub namespace: String,
    pub is_class: bool,
    pub source: String,
    pub signature: String,
    pub convention: String,
    pub signature_source: String,
    pub this_type: String,
    pub thunk: bool,
    pub file: String,
    pub offset: u64,
    pub length: u32,
    pub status: String,
    pub found: String,
    pub doubtful: bool,
    pub confirmed: bool,
    pub evidence: String,
    pub callees: Vec<u32>,
    pub strings: Vec<(u32, String)>,
}

#[derive(Debug, Clone)]
pub(super) struct CiteRow {
    pub addr: u32,
    pub func: Option<u32>,
    pub rule: String,
    pub source: String,
    pub location: String,
    pub name: String,
    pub context: String,
}

#[derive(Debug, Clone)]
pub(super) struct DecompIndex {
    pub functions: Vec<FuncRow>,
    pub cites: Vec<CiteRow>,
    pub meta: BTreeMap<String, String>,
}

// ── Binary encoder / decoder (safe, zero-dependency, fast) ──────────────────

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(8 * 1024 * 1024),
        }
    }

    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    fn str(&mut self, s: &str) {
        self.u32(s.len() as u32);
        self.buf.extend_from_slice(s.as_bytes());
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "decomp index overflow".to_owned())?;
        let slice = self
            .buf
            .get(self.pos..end)
            .ok_or_else(|| "truncated decomp index".to_owned())?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        let b = self.take(1)?;
        b.first()
            .copied()
            .ok_or_else(|| "truncated u8".to_owned())
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        let arr: [u8; 4] = b
            .try_into()
            .map_err(|_| "truncated u32".to_owned())?;
        Ok(u32::from_le_bytes(arr))
    }

    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        let arr: [u8; 8] = b
            .try_into()
            .map_err(|_| "truncated u64".to_owned())?;
        Ok(u64::from_le_bytes(arr))
    }

    fn str(&mut self) -> Result<String, String> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

impl DecompIndex {
    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.buf.extend_from_slice(MAGIC);
        w.u32(VERSION);

        w.u32(self.functions.len() as u32);
        for f in &self.functions {
            w.u32(f.addr);
            w.u32(f.end);
            w.u32(f.size);
            w.str(&f.name);
            w.str(&f.namespace);
            w.u8(u8::from(f.is_class));
            w.str(&f.source);
            w.str(&f.signature);
            w.str(&f.convention);
            w.str(&f.signature_source);
            w.str(&f.this_type);
            w.u8(u8::from(f.thunk));
            w.str(&f.file);
            w.u64(f.offset);
            w.u32(f.length);
            w.str(&f.status);
            w.str(&f.found);
            w.u8(u8::from(f.doubtful));
            w.u8(u8::from(f.confirmed));
            w.str(&f.evidence);
            w.u32(f.callees.len() as u32);
            for &c in &f.callees {
                w.u32(c);
            }
            w.u32(f.strings.len() as u32);
            for (sa, st) in &f.strings {
                w.u32(*sa);
                w.str(st);
            }
        }

        w.u32(self.cites.len() as u32);
        for c in &self.cites {
            w.u32(c.addr);
            match c.func {
                Some(fa) => {
                    w.u8(1);
                    w.u32(fa);
                }
                None => w.u8(0),
            }
            w.str(&c.rule);
            w.str(&c.source);
            w.str(&c.location);
            w.str(&c.name);
            w.str(&c.context);
        }

        w.u32(self.meta.len() as u32);
        for (k, v) in &self.meta {
            w.str(k);
            w.str(v);
        }
        w.buf
    }

    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Reader::new(bytes);
        if r.take(4)? != MAGIC {
            return Err("invalid decomp.bin magic".to_owned());
        }
        let ver = r.u32()?;
        if ver != VERSION {
            return Err(format!("unsupported decomp.bin version {ver}"));
        }

        let n_funcs = r.u32()? as usize;
        let mut functions = Vec::with_capacity(n_funcs);
        for _ in 0..n_funcs {
            let addr = r.u32()?;
            let end = r.u32()?;
            let size = r.u32()?;
            let name = r.str()?;
            let namespace = r.str()?;
            let is_class = r.u8()? != 0;
            let source = r.str()?;
            let signature = r.str()?;
            let convention = r.str()?;
            let signature_source = r.str()?;
            let this_type = r.str()?;
            let thunk = r.u8()? != 0;
            let file = r.str()?;
            let offset = r.u64()?;
            let length = r.u32()?;
            let status = r.str()?;
            let found = r.str()?;
            let doubtful = r.u8()? != 0;
            let confirmed = r.u8()? != 0;
            let evidence = r.str()?;
            let n_callees = r.u32()? as usize;
            let mut callees = Vec::with_capacity(n_callees);
            for _ in 0..n_callees {
                callees.push(r.u32()?);
            }
            let n_strings = r.u32()? as usize;
            let mut strings = Vec::with_capacity(n_strings);
            for _ in 0..n_strings {
                let sa = r.u32()?;
                let st = r.str()?;
                strings.push((sa, st));
            }
            functions.push(FuncRow {
                addr,
                end,
                size,
                name,
                namespace,
                is_class,
                source,
                signature,
                convention,
                signature_source,
                this_type,
                thunk,
                file,
                offset,
                length,
                status,
                found,
                doubtful,
                confirmed,
                evidence,
                callees,
                strings,
            });
        }

        let n_cites = r.u32()? as usize;
        let mut cites = Vec::with_capacity(n_cites);
        for _ in 0..n_cites {
            let addr = r.u32()?;
            let func = if r.u8()? != 0 { Some(r.u32()?) } else { None };
            let rule = r.str()?;
            let source = r.str()?;
            let location = r.str()?;
            let name = r.str()?;
            let context = r.str()?;
            cites.push(CiteRow {
                addr,
                func,
                rule,
                source,
                location,
                name,
                context,
            });
        }

        let n_meta = r.u32()? as usize;
        let mut meta = BTreeMap::new();
        for _ in 0..n_meta {
            let k = r.str()?;
            let v = r.str()?;
            meta.insert(k, v);
        }

        Ok(Self {
            functions,
            cites,
            meta,
        })
    }
}

// ── Index builder (port of build_index.py) ──────────────────────────────────

fn j_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn j_u32(v: &Value, key: &str) -> u32 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0) as u32
}

fn j_u64(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn j_bool(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

struct Prov {
    found: String,
    doubtful: bool,
    confirmed: bool,
    evidence: String,
}

pub(super) fn build_index(db: &Path) -> Result<String, String> {
    let idx = db.join("index");
    let mut paths: Vec<PathBuf> = Vec::new();
    let base_fn = idx.join("functions.jsonl");
    if base_fn.is_file() {
        paths.push(base_fn);
    }
    if let Ok(rd) = fs::read_dir(&idx) {
        let mut extra: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("functions_") && n.ends_with(".jsonl"))
            })
            .collect();
        extra.sort();
        paths.extend(extra);
    }

    let mut rows: BTreeMap<u32, Value> = BTreeMap::new();
    for path in paths {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("functions");
        let first = stem
            .split_once('_')
            .and_then(|(_, hex)| u32::from_str_radix(hex, 16).ok())
            .unwrap_or(0);
        rows.retain(|&a, _| a < first);

        let file = File::open(&path).map_err(|e| format!("open {}: {e}", path.display()))?;
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            let Ok(d) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let addr = j_u32(&d, "addr");
            if addr >= first {
                rows.insert(addr, d);
            }
        }
    }

    let mut prov: BTreeMap<u32, Prov> = BTreeMap::new();
    let prov_path = idx.join("provenance.jsonl");
    if prov_path.is_file()
        && let Ok(f) = File::open(&prov_path)
    {
        for line in BufReader::new(f).lines().map_while(Result::ok) {
            let Ok(d) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let addr = j_u32(&d, "addr");
            let ev = d
                .get("evidence")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            prov.insert(
                addr,
                Prov {
                    found: j_str(&d, "found"),
                    doubtful: j_bool(&d, "doubtful"),
                    confirmed: j_bool(&d, "confirmed"),
                    evidence: ev,
                },
            );
        }
    }

    let mut functions = Vec::with_capacity(rows.len());
    let mut statuses: BTreeMap<String, usize> = BTreeMap::new();
    let mut founds: BTreeMap<String, usize> = BTreeMap::new();
    let mut total_calls = 0usize;
    let mut total_strings = 0usize;

    for (addr, d) in rows {
        let pv = prov.remove(&addr);
        let (found, doubtful, confirmed, evidence) = match pv {
            Some(p) => (p.found, p.doubtful, p.confirmed, p.evidence),
            None => ("analysis".to_owned(), false, true, String::new()),
        };
        let fkey = if !doubtful {
            format!("functions_{found}")
        } else if confirmed {
            format!("functions_{found}_confirmed")
        } else {
            format!("functions_{found}_unconfirmed")
        };
        *founds.entry(fkey).or_insert(0) += 1;

        let status = j_str(&d, "status");
        let st_head = status.split(':').next().unwrap_or("").to_owned();
        *statuses.entry(st_head).or_insert(0) += 1;

        let callees: Vec<u32> = d
            .get("callees")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_u64)
                    .map(|x| x as u32)
                    .collect()
            })
            .unwrap_or_default();
        total_calls += callees.len();

        let strings: Vec<(u32, String)> = d
            .get("strings")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let pair = item.as_array()?;
                        let a = pair.first()?.as_u64()? as u32;
                        let s = pair.get(1)?.as_str()?.to_owned();
                        Some((a, s))
                    })
                    .collect()
            })
            .unwrap_or_default();
        total_strings += strings.len();

        functions.push(FuncRow {
            addr,
            end: j_u32(&d, "end"),
            size: j_u32(&d, "size"),
            name: j_str(&d, "name"),
            namespace: j_str(&d, "namespace"),
            is_class: j_bool(&d, "is_class"),
            source: j_str(&d, "source"),
            signature: j_str(&d, "signature"),
            convention: j_str(&d, "convention"),
            signature_source: j_str(&d, "signature_source"),
            this_type: j_str(&d, "this_type"),
            thunk: j_bool(&d, "thunk"),
            file: j_str(&d, "file"),
            offset: j_u64(&d, "offset"),
            length: j_u32(&d, "length"),
            status,
            found,
            doubtful,
            confirmed,
            evidence,
            callees,
            strings,
        });
    }

    let mut applied: BTreeMap<u32, Option<u32>> = BTreeMap::new();
    let app_path = idx.join("names_applied.jsonl");
    if app_path.is_file()
        && let Ok(f) = File::open(&app_path)
    {
        for line in BufReader::new(f).lines().map_while(Result::ok) {
            if let Ok(d) = serde_json::from_str::<Value>(&line) {
                let addr = j_u32(&d, "addr");
                let func = d.get("function").and_then(Value::as_u64).map(|x| x as u32);
                applied.insert(addr, func);
            }
        }
    }

    let mut cites = Vec::new();
    let names_path = idx.join("names.json");
    if names_path.is_file() {
        let raw = fs::read_to_string(&names_path)
            .map_err(|e| format!("read {}: {e}", names_path.display()))?;
        let doc: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("parse {}: {e}", names_path.display()))?;
        if let Some(arr) = doc.get("entries").and_then(Value::as_array) {
            for e in arr {
                let addr = j_u32(e, "addr");
                let func = applied.get(&addr).copied().flatten();
                if let Some(carr) = e.get("cites").and_then(Value::as_array) {
                    for c in carr {
                        cites.push(CiteRow {
                            addr,
                            func,
                            rule: j_str(c, "rule"),
                            source: j_str(c, "source"),
                            location: j_str(c, "where"),
                            name: j_str(c, "name"),
                            context: j_str(c, "context"),
                        });
                    }
                }
            }
        }
    }

    let mut meta = BTreeMap::new();
    for (k, v) in founds {
        meta.insert(k, v.to_string());
    }
    for (k, v) in statuses {
        meta.insert(format!("decompile_{k}"), v.to_string());
    }
    let meas_path = idx.join("measure.json");
    if meas_path.is_file()
        && let Ok(raw) = fs::read_to_string(&meas_path)
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw)
    {
        for (k, v) in map {
            if !k.starts_with("decompile") {
                meta.insert(k, v.to_string());
            }
        }
    }

    let n_funcs = functions.len();
    let n_cites = cites.len();
    let index = DecompIndex {
        functions,
        cites,
        meta,
    };
    let encoded = index.encode();
    let out = idx.join("decomp.bin");
    let tmp = idx.join("decomp.bin.tmp");
    fs::write(&tmp, encoded).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, &out).map_err(|e| format!("rename {}: {e}", out.display()))?;

    Ok(format!(
        "{{'functions': {n_funcs}, 'calls': {total_calls}, 'strings': {total_strings}, 'cites': {n_cites}}} -> {}",
        out.display()
    ))
}

// ── Query engine (port of decomp.py) ────────────────────────────────────────

pub(super) struct Db {
    root: PathBuf,
    idx: DecompIndex,
}

impl Db {
    pub(super) fn open(root: &Path) -> Result<Self, String> {
        let bin_path = root.join("index").join("decomp.bin");
        if !bin_path.is_file() {
            return Err(format!(
                "no index at {} (build it with: bfbc2 decomp index)",
                bin_path.display()
            ));
        }
        let bytes = fs::read(&bin_path)
            .map_err(|e| format!("read {}: {e}", bin_path.display()))?;
        let idx = DecompIndex::decode(&bytes)?;
        Ok(Self {
            root: root.to_path_buf(),
            idx,
        })
    }

    fn by_addr(&self, addr: u32) -> Option<&FuncRow> {
        self.idx
            .functions
            .binary_search_by_key(&addr, |f| f.addr)
            .ok()
            .and_then(|i| self.idx.functions.get(i))
    }

    fn containing(&self, addr: u32) -> Option<&FuncRow> {
        let pos = self.idx.functions.partition_point(|f| f.addr <= addr);
        if pos == 0 {
            return None;
        }
        let f = self.idx.functions.get(pos - 1)?;
        (f.end >= addr).then_some(f)
    }

    fn by_name(&self, name: &str) -> Vec<&FuncRow> {
        if let Some((ns, short)) = name.rsplit_once("::") {
            self.idx
                .functions
                .iter()
                .filter(|f| f.name == short && f.namespace == ns)
                .collect()
        } else {
            self.idx
                .functions
                .iter()
                .filter(|f| f.name == name)
                .collect()
        }
    }

    fn resolve(&self, key: &str, out: &mut String) -> Option<&FuncRow> {
        let hex_str = key.strip_prefix("0x").or_else(|| key.strip_prefix("0X")).unwrap_or(key);
        let is_hex = (5..=8).contains(&hex_str.len())
            && hex_str.bytes().all(|b| b.is_ascii_hexdigit());
        if is_hex && self.by_name(key).is_empty()
            && let Ok(a) = u32::from_str_radix(hex_str, 16)
        {
            return self.containing(a);
        }
        let fs = self.by_name(key);
        if fs.len() > 1 {
            let addrs: Vec<String> = fs.iter().map(|f| format!("{:08X}", f.addr)).collect();
            let _ = writeln!(
                out,
                "{} functions are named {key}; the first is shown: {}",
                fs.len(),
                addrs.join(", ")
            );
        }
        fs.first().copied()
    }

    fn full_name(f: &FuncRow) -> String {
        if f.namespace.is_empty() {
            f.name.clone()
        } else {
            format!("{}::{}", f.namespace, f.name)
        }
    }

    fn label(&self, addr: u32) -> String {
        match self.by_addr(addr) {
            Some(f) => format!(
                "{addr:08X} {}{}",
                Self::full_name(f),
                if f.confirmed { "" } else { " (unconfirmed)" }
            ),
            None => format!("{addr:08X} ?"),
        }
    }

    fn callers(&self, addr: u32, everything: bool) -> Vec<u32> {
        let mut set = BTreeSet::new();
        for f in &self.idx.functions {
            if (everything || f.confirmed) && f.callees.contains(&addr) {
                set.insert(f.addr);
            }
        }
        set.into_iter().collect()
    }

    fn callees(&self, f: &FuncRow, everything: bool) -> Vec<u32> {
        let mut set = BTreeSet::new();
        for &c in &f.callees {
            if everything || self.by_addr(c).is_none_or(|cf| cf.confirmed) {
                set.insert(c);
            }
        }
        set.into_iter().collect()
    }

    fn pseudo(&self, f: &FuncRow) -> Result<String, String> {
        let p = self.root.join("pseudo").join(&f.file);
        let mut fh = File::open(&p).map_err(|e| format!("open {}: {e}", p.display()))?;
        fh.seek(SeekFrom::Start(f.offset))
            .map_err(|e| format!("seek {}: {e}", p.display()))?;
        let mut buf = vec![0u8; f.length as usize];
        fh.read_exact(&mut buf)
            .map_err(|e| format!("read {}: {e}", p.display()))?;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }

    fn format_info(&self, f: &FuncRow, everything: bool, out: &mut String) {
        let _ = writeln!(
            out,
            "{:08X} - {:08X}  {}  ({} bytes, {}{}{}; decompile: {})",
            f.addr,
            f.end,
            Self::full_name(f),
            f.size,
            f.convention,
            if f.is_class { ", class" } else { "" },
            if f.thunk { ", thunk" } else { "" },
            f.status
        );
        let _ = writeln!(out, "  {}", f.signature);
        if f.found != "analysis" || f.doubtful {
            let tail = if f.doubtful {
                if f.confirmed {
                    format!("; confirmed: {}", f.evidence)
                } else {
                    "; UNCONFIRMED: nothing references it".to_owned()
                }
            } else {
                String::new()
            };
            let _ = writeln!(out, "  found by {}{tail}", f.found);
        }
        if !f.this_type.is_empty() {
            let _ = writeln!(out, "  this: {}", f.this_type);
        }
        let callers = self.callers(f.addr, everything);
        let callees = self.callees(f, everything);
        let c_in: Vec<String> = callers.iter().take(12).map(|&c| self.label(c)).collect();
        let c_out: Vec<String> = callees.iter().take(12).map(|&c| self.label(c)).collect();
        let _ = writeln!(
            out,
            "  callers {}: {}{}",
            callers.len(),
            c_in.join(", "),
            if callers.len() > 12 { " ..." } else { "" }
        );
        let _ = writeln!(
            out,
            "  callees {}: {}{}",
            callees.len(),
            c_out.join(", "),
            if callees.len() > 12 { " ..." } else { "" }
        );
        let mut strs = f.strings.clone();
        strs.sort_by_key(|(sa, _)| *sa);
        for (sa, st) in strs.iter().take(15) {
            let _ = writeln!(out, "  string {sa:08X} {st:?}");
        }
        if strs.len() > 15 {
            let _ = writeln!(out, "  ... {} more strings", strs.len() - 15);
        }
        let mut cites: BTreeSet<(u32, &str, &str)> = BTreeSet::new();
        for c in &self.idx.cites {
            if c.func == Some(f.addr) || c.addr == f.addr {
                cites.insert((c.addr, c.rule.as_str(), c.location.as_str()));
            }
        }
        for (ca, rule, loc) in cites.iter().take(20) {
            let r = if rule.is_empty() { "-" } else { rule };
            let _ = writeln!(out, "  cited {ca:08X} by {r} ({loc})");
        }
        if cites.len() > 20 {
            let _ = writeln!(out, "  ... {} more citations", cites.len() - 20);
        }
    }

    pub(super) fn query(&self, q: &QueryOpts) -> Result<(i32, String), String> {
        let mut out = String::new();
        if q.stats {
            for (k, v) in &self.idx.meta {
                let _ = writeln!(out, "{k}: {v}");
            }
            return Ok((0, out));
        }
        if q.unconfirmed {
            for f in self
                .idx
                .functions
                .iter()
                .filter(|f| !f.confirmed)
                .take(q.limit)
            {
                let _ = writeln!(out, "{:08X} {} ({} bytes, {})", f.addr, f.name, f.size, f.found);
            }
            return Ok((0, out));
        }
        if let Some(part) = &q.name {
            let low = part.to_ascii_lowercase();
            for f in self
                .idx
                .functions
                .iter()
                .filter(|f| {
                    f.name.to_ascii_lowercase().contains(&low)
                        || f.namespace.to_ascii_lowercase().contains(&low)
                })
                .take(q.limit)
            {
                let _ = writeln!(out, "{:08X} {} ({} bytes)", f.addr, Self::full_name(f), f.size);
            }
            return Ok((0, out));
        }
        if let Some(needle) = &q.string {
            let low = needle.to_ascii_lowercase();
            let mut n = 0usize;
            for f in &self.idx.functions {
                for (sa, st) in &f.strings {
                    if st.to_ascii_lowercase().contains(&low) {
                        let _ = writeln!(out, "{}  string {sa:08X} {st:?}", self.label(f.addr));
                        n += 1;
                        if n >= q.limit {
                            return Ok((0, out));
                        }
                    }
                }
            }
            return Ok((0, out));
        }
        if let Some(rule) = &q.rule {
            let mut seen: BTreeSet<(u32, Option<u32>, &str)> = BTreeSet::new();
            for c in &self.idx.cites {
                if c.rule == *rule {
                    seen.insert((c.addr, c.func, c.location.as_str()));
                }
            }
            for (ca, fa, loc) in seen {
                let lbl = fa.map_or_else(|| "(no function)".to_owned(), |a| self.label(a));
                let _ = writeln!(out, "{ca:08X} in {lbl}  ({loc})");
            }
            return Ok((0, out));
        }
        let Some(key) = &q.key else {
            return Ok((2, String::new()));
        };
        let Some(f) = self.resolve(key, &mut out) else {
            let _ = writeln!(out, "no function at or named {key}");
            return Ok((1, out));
        };
        if q.callers || q.callees {
            let list = if q.callers {
                self.callers(f.addr, q.all)
            } else {
                self.callees(f, q.all)
            };
            for c in list {
                let _ = writeln!(out, "{}", self.label(c));
            }
            return Ok((0, out));
        }
        self.format_info(f, q.all, &mut out);
        if !q.info {
            out.push('\n');
            out.push_str(&self.pseudo(f)?);
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
        Ok((0, out))
    }
}

pub(super) struct QueryOpts {
    pub key: Option<String>,
    pub info: bool,
    pub callers: bool,
    pub callees: bool,
    pub name: Option<String>,
    pub string: Option<String>,
    pub rule: Option<String>,
    pub stats: bool,
    pub unconfirmed: bool,
    pub all: bool,
    pub limit: usize,
}
