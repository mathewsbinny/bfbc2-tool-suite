//! Battlefield 1943's Xbox 360 bundles as `bf1943import.Source` opens them (round O5, for `bf1943import`'s command
//! line, texqa's and xdiff's BF1943 sources and the parity tools): the bundles under the folder in `os.walk`'s order,
//! each checked as `fbrb1943.Bundle` checks a whole file (the bundles it refuses left out), the entries by lower-case
//! name (the first bundle holding a name wins), an entry's bytes from its bundle's payload.
//!
//! **The reader** is the suite's one BF1943 bundle reader, `bc2_formats::bf1943` (round PR1b-1-rest; no Python or
//! reference file read at run time since round BF43-READER-RS).
//!
//! **The index** (`%LOCALAPPDATA%\bfbc2-tool-suite\cache\bf1943source\<sha1 of the folder>.json`, round
//! BF43-READER-RS; the Python's `.pkl` before): a valid index's rows stand for the bundles it names unchanged (size
//! and modification time), so an open reads only the bundles that changed. It is stamped with
//! [`bc2_formats::bf1943::READER_ID`] and [`INDEX_VERSION`]; another stamp, or a damaged file, is read again. The
//! open writes it whenever it checked a bundle or a bundle went (a cache: a write that fails is ignored). With
//! `BF1943_SOURCE_INDEX=0` no index is read or written. `BF1943_SOURCE_WHOLE=1`: every read decompresses the whole
//! payload (the reference reads; no restart points).

#![allow(clippy::indexing_slicing, reason = "the folder key's 40 hex digits")]

use std::collections::{BTreeMap, HashMap};
use std::io::Read as _;

use serde::{Deserialize, Serialize};

use crate::pyos;
use crate::pyos::files as fsx;
use crate::pyproc::{Fail, PyErr, PyResult};

pub use bc2_formats::bf1943::{Entry, READER_ID, check};

/// The index's layout version (2: JSON, round BF43-READER-RS; 1 was the Python's pickle).
pub const INDEX_VERSION: i64 = 2;

/// `Bf1943ImportError(message)`, with its class's `what_to_do`.
pub fn import_error(message: impl Into<String>) -> Fail {
    let mut e = PyErr::new("Bf1943ImportError", message);
    e.what_to_do = Some(
        "Check the names with \"list\", the --source folder (BF1943's extracted dist\\xenon) and --out; bfbc2 \
         bf1943import --help shows the commands."
            .to_owned(),
    );
    Fail::Err(e)
}

/// What `Source` keeps of a bundle (`_BundleInfo`).
#[derive(Debug, Clone)]
pub struct Bundle {
    pub path: String,
    pub entries: Vec<Entry>,
    pub compressed: bool,
    pub payload_at: u64,
    pub payload_len: u64,
    /// The file's size and modification time (ns) at the open.
    pub size: u64,
    pub mtime_ns: i128,
}

/// `bf1943import.Source(folder)`.
pub struct Source {
    pub folder: String,
    /// rel -> bundle, in the order opened
    pub bundles: Vec<(String, Bundle)>,
    /// lower-case name -> (bundle index, entry index)
    pub entries: HashMap<String, (usize, usize)>,
    /// `BF1943_SOURCE_WHOLE`: each read decompresses the whole payload.
    whole: bool,
}

/// `bf1943import.default_source()` (`paths.bf1943_xenon`): `BF1943_XENON`, else
/// `<data root>\extracted\bf1943\dist\xenon` (`bc2_gamefs::dataroot`; DP1-rest retired the old fallback).
pub fn default_source(suite: &str, _py: &mut crate::pyproc::Py) -> String {
    if let Ok(v) = std::env::var("BF1943_XENON")
        && !v.is_empty()
    {
        return v;
    }
    let root = bc2_gamefs::dataroot::data_root(std::path::Path::new(suite));
    bc2_pyrt::py::join(&root.to_string_lossy(), &bc2_gamefs::dataroot::BF1943_XENON)
}

/// The index's folder (`bf1943import.index_dir()`): `BF1943_SOURCE_INDEX` (`0` / `off`: none), else the suite's
/// cache root's `bf1943source`.
fn index_dir() -> Option<String> {
    let v = std::env::var("BF1943_SOURCE_INDEX").unwrap_or_default();
    if v == "0" || v.to_lowercase() == "off" {
        return None;
    }
    if !v.is_empty() {
        return Some(v);
    }
    let base = std::env::var("LOCALAPPDATA")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(crate::pylog::home_dir);
    Some(bc2_pyrt::py::join(
        &base,
        &["bfbc2-tool-suite", "cache", "bf1943source"],
    ))
}

/// The index file: its stamp and a row per bundle (by its path under the folder, `/`-separated).
#[derive(Debug, Serialize, Deserialize)]
struct IndexFile {
    version: i64,
    reader: String,
    folder: String,
    bundles: BTreeMap<String, Row>,
}

/// An index row: the file's size and modification time when checked, and the verdict (`entries` `None`: refused).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Row {
    size: i64,
    mtime_ns: i64,
    entries: Option<Vec<IndexEntry>>,
    compressed: bool,
    payload_at: u64,
    payload_len: u64,
}

/// An entry as the index keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct IndexEntry {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    flags: u32,
    offset: u32,
    size: u32,
}

impl From<&Entry> for IndexEntry {
    fn from(e: &Entry) -> Self {
        Self {
            name: e.name.clone(),
            kind: e.kind.clone(),
            flags: e.flags,
            offset: e.offset,
            size: e.size,
        }
    }
}

impl From<IndexEntry> for Entry {
    fn from(e: IndexEntry) -> Self {
        Self {
            name: e.name,
            kind: e.kind,
            flags: e.flags,
            offset: e.offset,
            size: e.size,
        }
    }
}

/// The rows of a valid index for `folder_nc`, or None (missing, damaged, another version, reader or folder).
fn load_index(p: &str, folder_nc: &str) -> Option<BTreeMap<String, Row>> {
    let data = std::fs::read(p).ok()?;
    let v: IndexFile = serde_json::from_slice(&data).ok()?;
    (v.version == INDEX_VERSION && v.reader == READER_ID && v.folder == folder_nc).then_some(v.bundles)
}

/// The index written (beside its name, then moved over it) and its cache folder kept within its budget. A cache:
/// a write that fails leaves the next open to check the bundles again.
fn save_index(p: &str, folder_nc: &str, bundles: BTreeMap<String, Row>) {
    let file = IndexFile {
        version: INDEX_VERSION,
        reader: READER_ID.to_owned(),
        folder: folder_nc.to_owned(),
        bundles,
    };
    let Ok(text) = serde_json::to_vec(&file) else { return };
    let path = std::path::Path::new(p);
    let Some(dir) = path.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    if bc2_gamefs::atomic::write_rebuildable(path, &[&text]).is_ok()
        && let Some(spec) = bc2_gamefs::budget::spec("bf1943source")
    {
        let _ = bc2_gamefs::budget::maybe_prune(spec, &dir.to_string_lossy(), None);
    }
}

impl Source {
    /// `Source(folder)`: the bundles under `folder`, each read through the index when it is unchanged, else checked
    /// (and the index written).
    pub fn open(folder: &str) -> PyResult<Self> {
        Self::open_in(folder, index_dir().as_deref())
    }

    /// [`Source::open`] with the index kept in `index_dir` (`None`: no index read or written).
    #[allow(
        clippy::too_many_lines,
        reason = "the reference's open in its order: walk, index, check, index written"
    )]
    pub fn open_in(folder: &str, index_dir: Option<&str>) -> PyResult<Self> {
        if !pyos::isdir(folder) {
            return Err(import_error(format!(
                "no BF1943 source folder at {folder} (pass --source: the extracted dist\\xenon folder)"
            )));
        }
        let abs = pyos::abspath(folder)?;
        // the bundle files in os.walk's order, each folder's files sorted
        let mut files: Vec<(String, String)> = Vec::new();
        for (dp, _dirs, mut fs) in pyos::walk(&abs)? {
            fs.sort();
            for f in fs {
                #[allow(
                    clippy::case_sensitive_file_extension_comparisons,
                    reason = "Python's f.endswith('.fbrb') is case-sensitive: an .FBRB file is not a bundle to it"
                )]
                let bundle = f.ends_with(".fbrb");
                if bundle {
                    let path = pyos::join2(&dp, &f)?;
                    let rel = pyos::relpath(&path, &abs)?.replace('\\', "/");
                    files.push((rel, path));
                }
            }
        }
        let folder_nc = pyos::normcase(&abs);
        let index_path = index_dir.map(|d| {
            let key = pyos::sha1_hex(folder_nc.as_bytes());
            bc2_pyrt::py::join(d, &[&format!("{}.json", &key[..20])])
        });
        let index = index_path.as_deref().and_then(|p| load_index(p, &folder_nc));
        if let (Some(p), Some(_)) = (&index_path, &index) {
            // caches.touch(p): marked used unless within the last minute
            if let Ok(st) = fsx::stat(p)
                && fsx::now() - st.mtime >= 60.0
            {
                let _ = fsx::utime_now(p);
            }
        }
        let had_index = index.is_some();
        let index = index.unwrap_or_default();
        let mut fresh: BTreeMap<String, Row> = BTreeMap::new();
        let mut checked = false;
        let mut src = Self {
            folder: abs.clone(),
            bundles: Vec::new(),
            entries: HashMap::new(),
            whole: std::env::var("BF1943_SOURCE_WHOLE").is_ok_and(|v| !v.is_empty() && v != "0"),
        };
        for (rel, path) in &files {
            let st = fsx::stat(path).ok();
            let stamp = st.map(|s| {
                (
                    i64::try_from(s.size).unwrap_or(-1),
                    i64::try_from(s.mtime_ns).unwrap_or(-1),
                )
            });
            let row = match (stamp, index.get(rel)) {
                (Some((size, mtime)), Some(row)) if row.size == size && row.mtime_ns == mtime => row.clone(),
                _ => {
                    checked = true;
                    let raw = std::fs::read(path).map_err(|e| import_error(format!("{path}: {e}")))?;
                    let (size, mtime_ns) = stamp.unwrap_or((-1, -1));
                    match check(&raw) {
                        Some(c) => Row {
                            size,
                            mtime_ns,
                            entries: Some(c.entries.iter().map(IndexEntry::from).collect()),
                            compressed: c.compressed,
                            payload_at: c.payload_at,
                            payload_len: c.payload_len,
                        },
                        None => Row {
                            size,
                            mtime_ns,
                            entries: None,
                            compressed: false,
                            payload_at: 0,
                            payload_len: 0,
                        },
                    }
                }
            };
            if st.is_some() {
                fresh.insert(rel.clone(), row.clone());
            }
            let Some(entries) = row.entries else { continue };
            let entries: Vec<Entry> = entries.into_iter().map(Entry::from).collect();
            let bi = src.bundles.len();
            for (ei, e) in entries.iter().enumerate() {
                src.entries.entry(e.name.to_lowercase()).or_insert((bi, ei));
            }
            src.bundles.push((
                rel.clone(),
                Bundle {
                    path: path.clone(),
                    entries,
                    compressed: row.compressed,
                    payload_at: row.payload_at,
                    payload_len: row.payload_len,
                    size: u64::try_from(row.size).unwrap_or(0),
                    mtime_ns: i128::from(row.mtime_ns),
                },
            ));
        }
        if src.entries.is_empty() {
            return Err(import_error(format!("{folder}: no BF1943 bundles in it")));
        }
        // the index written when it is missing or no longer says what the folder holds
        if let Some(p) = &index_path
            && (!had_index || checked || fresh.len() != index.len() || fresh.keys().any(|k| !index.contains_key(k)))
        {
            save_index(p, &folder_nc, fresh);
        }
        Ok(src)
    }

    /// `Source.find(filters)`: the lower-case names holding every filter, sorted.
    pub fn find(&self, filters: &[String]) -> Vec<String> {
        let fl: Vec<String> = filters.iter().map(|f| f.to_lowercase().replace('\\', "/")).collect();
        let mut out: Vec<String> = self
            .entries
            .keys()
            .filter(|k| fl.iter().all(|f| k.contains(f.as_str())))
            .cloned()
            .collect();
        out.sort();
        out
    }

    /// The bundle and entry of a lower-case name.
    pub fn entry(&self, key: &str) -> Option<(&str, &Entry)> {
        let &(bi, ei) = self.entries.get(key)?;
        let (rel, b) = self.bundles.get(bi)?;
        Some((rel.as_str(), b.entries.get(ei)?))
    }

    /// `Source.data(key)`: the entry's bytes (a compressed payload's through the process's restart points,
    /// `bc2_formats::bf1943`, kept on disk beside the index; with `BF1943_SOURCE_WHOLE` the whole payload
    /// decompressed). None where the read fails (the file changed or cannot be read).
    pub fn data(&self, key: &str) -> Option<Vec<u8>> {
        let &(bi, ei) = self.entries.get(key)?;
        let (_, b) = self.bundles.get(bi)?;
        let e = b.entries.get(ei)?;
        let st = fsx::stat(&b.path).ok()?;
        if st.size != b.size || st.mtime_ns != b.mtime_ns {
            return None;
        }
        if !b.compressed {
            let mut f = std::fs::File::open(&b.path).ok()?;
            std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(b.payload_at + u64::from(e.offset))).ok()?;
            let mut out = Vec::new();
            f.take(u64::from(e.size)).read_to_end(&mut out).ok()?;
            return (out.len() == e.size as usize).then_some(out);
        }
        if self.whole {
            // the reference's read: the whole payload decompressed (`gzip.decompress`), then the entry's slice
            let mut f = std::fs::File::open(&b.path).ok()?;
            std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(b.payload_at)).ok()?;
            let mut body = Vec::new();
            f.read_to_end(&mut body).ok()?;
            let payload = bc2_formats::bf1943::gunzip(&body)?;
            if payload.len() as u64 != b.payload_len {
                return None;
            }
            let lo = e.offset as usize;
            return payload.get(lo..lo + e.size as usize).map(<[u8]>::to_vec);
        }
        let r = bc2_formats::bf1943::PayloadRef {
            path: b.path.clone().into(),
            size: b.size,
            mtime_ns: b.mtime_ns,
            payload_at: b.payload_at,
            payload_len: b.payload_len,
        };
        let store = index_dir().map(|d| bc2_gamefs::points::Folder(d.into()));
        bc2_formats::bf1943::global()
            .read(
                &r,
                u64::from(e.offset),
                u64::from(e.size),
                store.as_ref().map(|s| s as &dyn bc2_formats::bf1943::PointsStore),
                bc2_formats::bf1943::Budgets::from_env(),
            )
            .ok()
            .map(|(d, _)| d)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    /// A version-2 bundle of `entries` (type `res`), its payload gzip or stored.
    pub(crate) fn bundle(entries: &[(&str, &[u8])], compressed: bool) -> Vec<u8> {
        let mut strings = b"res\0".to_vec();
        let (mut payload, mut rows) = (Vec::new(), Vec::new());
        for (name, data) in entries {
            rows.push((strings.len() as u32, payload.len() as u32, data.len() as u32));
            strings.extend(name.as_bytes());
            strings.push(0);
            payload.extend_from_slice(data);
        }
        let mut dir = 2u32.to_be_bytes().to_vec();
        dir.extend((strings.len() as u32).to_be_bytes());
        dir.extend(&strings);
        dir.extend((rows.len() as u32).to_be_bytes());
        for (name, offset, size) in rows {
            for v in [name, 0, offset, size, size, 0] {
                dir.extend(v.to_be_bytes());
            }
        }
        dir.push(u8::from(compressed));
        dir.extend((payload.len() as u32).to_be_bytes());
        let zdir = gz(&dir);
        let mut raw = b"FbRB".to_vec();
        raw.extend((zdir.len() as u32).to_be_bytes());
        raw.extend(zdir);
        raw.extend(if compressed { gz(&payload) } else { payload });
        raw
    }

    /// Round BF43-READER-RS: an open from an empty index folder (a fresh machine) writes the index in Rust and reads
    /// through it next time; a changed bundle is checked again; the old pickle's Python hand-off is gone.
    #[test]
    fn open_from_an_empty_index() {
        let base = std::env::temp_dir().join(format!("bc2-bf1943src-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (src_dir, ix_dir) = (base.join("xenon"), base.join("index"));
        std::fs::create_dir_all(src_dir.join("levels")).unwrap();
        std::fs::write(
            src_dir.join("a-00.fbrb"),
            bundle(&[("A/One", b"hello"), ("b", b"xyz")], true),
        )
        .unwrap();
        std::fs::write(
            src_dir.join("levels").join("c-00.fbrb"),
            bundle(&[("a/one", b"later"), ("c", b"!")], false),
        )
        .unwrap();
        std::fs::write(src_dir.join("bad-00.fbrb"), b"FbRB\0\0\0\x09cut").unwrap();
        let folder = src_dir.to_string_lossy().into_owned();
        let ix = ix_dir.to_string_lossy().into_owned();
        let s = Source::open_in(&folder, Some(&ix)).unwrap();
        assert_eq!(s.find(&[]), ["a/one", "b", "c"]);
        assert_eq!(s.data("a/one").unwrap(), b"hello");
        assert_eq!(s.data("c").unwrap(), b"!");
        let files: Vec<_> = std::fs::read_dir(&ix_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .filter(|n| n.to_string_lossy().ends_with(".json"))
            .collect();
        assert_eq!(files.len(), 1); // beside it only the cache budget's stamps
        let index_file = ix_dir.join(&files[0]);
        let v: IndexFile = serde_json::from_slice(&std::fs::read(&index_file).unwrap()).unwrap();
        assert_eq!(
            (v.version, v.reader.as_str(), v.bundles.len()),
            (INDEX_VERSION, READER_ID, 3)
        );
        assert!(v.bundles["bad-00.fbrb"].entries.is_none());
        // read through the index: unchanged, not rewritten
        let before = std::fs::read(&index_file).unwrap();
        let s2 = Source::open_in(&folder, Some(&ix)).unwrap();
        assert_eq!(s2.find(&[]), s.find(&[]));
        assert_eq!(std::fs::read(&index_file).unwrap(), before);
        // a bundle gone: the index rewritten without it
        std::fs::remove_file(src_dir.join("bad-00.fbrb")).unwrap();
        let _ = Source::open_in(&folder, Some(&ix)).unwrap();
        let v: IndexFile = serde_json::from_slice(&std::fs::read(&index_file).unwrap()).unwrap();
        assert_eq!(v.bundles.len(), 2);
        // an index of another reader is read again
        let mut stale = v;
        stale.reader = "another reader".to_owned();
        std::fs::write(&index_file, serde_json::to_vec(&stale).unwrap()).unwrap();
        let _ = Source::open_in(&folder, Some(&ix)).unwrap();
        let v: IndexFile = serde_json::from_slice(&std::fs::read(&index_file).unwrap()).unwrap();
        assert_eq!(v.reader, READER_ID);
        // no index at all
        assert_eq!(Source::open_in(&folder, None).unwrap().find(&["c".to_owned()]), ["c"]);
        let _ = std::fs::remove_dir_all(&base);
    }
}
