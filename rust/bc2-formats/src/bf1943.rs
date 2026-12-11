//! Battlefield 1943's Xbox 360 bundles (`.fbrb`, version 2 of the format, big-endian): the one reader and writer of
//! the suite (round PR1b-1-rest; whole in Rust since round BF43-READER-RS), used by `bfbc2 bf1943import`, `fbrb1943`,
//! `texqa`, `xdiff` and the BF1943 parity tools.
//!
//! - [`Bundle`]: `fbrb1943.Bundle(raw)` - a whole bundle read with the reference's checks and its refusal texts
//!   ([`Bundle::parse`]), an entry's bytes ([`Bundle::data`]), and the bundle written back with entries replaced
//!   ([`Bundle::build`], [`gzip_member`]); [`check`] is its verdict without the payload kept, [`foreign_layout`]
//!   the game's own `build_overlay-00.fbrb` layout the reader refuses. [`READER_ID`] names this reader's rules
//!   (it stamps `Source`'s index); [`READER_SHA1`] the reference version they port;
//! - [`gunzip`]: Python's `gzip.decompress` (every member, zero padding between members skipped);
//! - [`Payloads`]: an entry's bytes from a compressed payload through restart points ([`crate::restart`]): the
//!   payload is decompressed once (by any process: the points are kept on disk, by the payload's content), then
//!   any entry costs at most a span (1 MiB) of inflating; the points and the decoded spans of the last reads are
//!   kept in the process within their budgets (`BF1943_RESTARTS_MB`, `BF1943_SOURCE_MEMORY_MB`).
//!
//! A payload is read through points only when it is one plain gzip member as zlib reads it
//! (`zlib.decompressobj(31)`: its trailer checked, nothing after it) decoding to the length the bundle's directory
//! gives; any other is decompressed whole on each read, as `gzip.decompress` reads it (`bf1943import.Source`'s
//! rule). Every span read is checked against the CRC-32 recorded when its points were made
//! ([`crate::restart::decode_span`]): a changed file is refused, never read as other bytes.

#![allow(
    clippy::indexing_slicing,
    reason = "fbrb1943.Bundle's reads: every index after its bound is checked, as the reader checks them"
)]

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::restart::{self, Index, RestartError, Spans};

/// The reference version [`Bundle`] ports: `fbrb1943.py`'s SHA-1 (bf1943-tool-suite e56d878; kept for provenance as
/// `rust/bc2-formats/reference/fbrb1943.py.txt`, never read at run time since round BF43-READER-RS).
pub const READER_SHA1: &str = "ad8238401cd380f834b2b1ae30606a8ca4783db3";
/// This reader's version id: which bundles [`check`] takes and what it makes of them. `Source`'s index is stamped
/// with it (an index of another reader is read again), so it changes whenever [`Bundle::parse`]'s verdict or its
/// entries could change.
pub const READER_ID: &str = "bc2-formats bf1943 reader 1 (fbrb1943.py ad8238401cd3)";
/// The output between a compressed payload's restart points (`bf1943import.SPAN`).
pub const SPAN: u64 = restart::SPAN;
/// The environment variable bounding the process's restart points, MiB (`bf1943import.RESTARTS_ENV`).
pub const RESTARTS_ENV: &str = "BF1943_RESTARTS_MB";
/// Its default.
pub const RESTARTS_MB: f64 = 128.0;
/// The environment variable bounding the decoded spans kept, MiB (`bf1943import.MEMORY_ENV`).
pub const MEMORY_ENV: &str = "BF1943_SOURCE_MEMORY_MB";
/// Its default.
pub const MEMORY_MB: f64 = 128.0;
/// A points file's first bytes.
const POINTS_MAGIC: &[u8; 8] = b"BC2BF43P";

/// A directory entry (`fbrb1943.Bundle.entries`' dicts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The resource's name.
    pub name: String,
    /// Its type.
    pub kind: String,
    /// The entry's flags.
    pub flags: u32,
    /// Where its bytes start in the payload.
    pub offset: u32,
    /// Its length.
    pub size: u32,
}

/// What `fbrb1943.Bundle(raw)` makes of a file it takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// The entries, in the directory's order.
    pub entries: Vec<Entry>,
    /// Whether the payload is gzip.
    pub compressed: bool,
    /// Where the payload starts in the file.
    pub payload_at: u64,
    /// The payload's (decompressed) length.
    pub payload_len: u64,
}

/// `gzip.decompress(data)` (Python 3.13: every member, zero padding between members stripped), or `None` where it
/// raises.
#[must_use]
pub fn gunzip(mut data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        if data.is_empty() {
            return Some(out);
        }
        if data.len() < 2 || data[..2] != [0x1f, 0x8b] {
            return None;
        }
        let head = data.get(..10)?;
        if head[2] != 8 {
            return None;
        }
        let flag = head[3];
        let mut p = 10usize;
        if flag & 4 != 0 {
            let n = usize::from(u16::from_le_bytes(data.get(p..p + 2)?.try_into().ok()?));
            p += 2;
            // _read_exact of the extra field
            data.get(p..p + n)?;
            p += n;
        }
        for bit in [8u8, 16] {
            if flag & bit != 0 {
                let z = data.get(p..)?.iter().position(|&c| c == 0)?;
                p += z + 1;
            }
        }
        if flag & 2 != 0 {
            data.get(p..p + 2)?;
            p += 2;
        }
        let body = data.get(p..)?;
        let mut d = flate2::Decompress::new(false);
        let mut member = Vec::new();
        loop {
            member.reserve(1 << 20);
            let before = d.total_in();
            let st = d
                .decompress_vec(
                    body.get(usize::try_from(before).ok()?..)?,
                    &mut member,
                    flate2::FlushDecompress::None,
                )
                .ok()?;
            if st == flate2::Status::StreamEnd {
                break;
            }
            if d.total_in() == before && member.len() < member.capacity() {
                return None; // the stream ends before its end marker
            }
        }
        let rest = body.get(usize::try_from(d.total_in()).ok()?..)?;
        let tail = rest.get(..8)?;
        let crc = u32::from_le_bytes(tail[..4].try_into().ok()?);
        let len = u32::from_le_bytes(tail[4..8].try_into().ok()?);
        let mut h = flate2::Crc::new();
        h.update(&member);
        if crc != h.sum() || len != (member.len() as u64 & 0xFFFF_FFFF) as u32 {
            return None;
        }
        out.extend_from_slice(&member);
        let after = &rest[8..];
        let skip = after.iter().position(|&c| c != 0).unwrap_or(after.len());
        data = &after[skip..];
    }
}

fn be(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)?.try_into().ok().map(u32::from_be_bytes)
}

/// Why a bundle was refused or could not be rebuilt: the reference's `ValueError` / `KeyError` text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct BundleError(pub String);

fn refused<T>(why: impl Into<String>) -> Result<T, BundleError> {
    Err(BundleError(why.into()))
}

/// A whole bundle in memory (`fbrb1943.Bundle(raw)`): its directory, entries and (decompressed) payload, and what
/// [`Bundle::build`] needs to write it back in the same layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    /// The file's length.
    pub raw_len: u64,
    /// The decompressed directory.
    pub directory: Vec<u8>,
    /// The entries, in the directory's order.
    pub entries: Vec<Entry>,
    /// Whether the payload is gzip.
    pub compressed: bool,
    /// Where the payload starts in the file.
    pub payload_at: u64,
    /// The decompressed payload.
    pub payload: Vec<u8>,
    /// The directory's gzip header (`raw[8:18]`, as many of those bytes as the file has).
    pub dir_header: Vec<u8>,
    /// The payload's gzip header (its first 10 bytes) when it is compressed.
    pub payload_header: Option<Vec<u8>>,
    entries_at: usize,
    tail_at: usize,
}

/// What [`Bundle::build`] writes: the bundle's bytes, its directory and its payload (both decompressed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    /// The whole bundle file.
    pub bundle: Vec<u8>,
    /// The directory, decompressed.
    pub directory: Vec<u8>,
    /// The payload, decompressed.
    pub payload: Vec<u8>,
}

impl Bundle {
    /// `fbrb1943.Bundle(raw)`: the bundle, or the reference's `ValueError` text for a file it refuses (anything but
    /// a whole version-2 bundle whose entries lie contiguous in directory order and cover the payload).
    ///
    /// # Errors
    /// [`BundleError`]: the reason, in the reference's words.
    #[allow(
        clippy::too_many_lines,
        reason = "the reference's constructor, check by check in its order (each refusal its own text)"
    )]
    pub fn parse(raw: &[u8]) -> Result<Self, BundleError> {
        if raw.get(..4) != Some(b"FbRB".as_slice()) {
            return refused("not an FbRB bundle");
        }
        if raw.len() < 8 {
            return refused(format!(
                "damaged bundle: {} bytes, cut inside its 8-byte header",
                raw.len()
            ));
        }
        let cut = be(raw, 4).map_or(0, |c| c as usize);
        if 8 + cut > raw.len() {
            return refused(format!(
                "damaged bundle: a directory of {cut} bytes runs past the end of the file ({} bytes)",
                raw.len()
            ));
        }
        let dir_header = raw[8..raw.len().min(18)].to_vec();
        let Some(dir) = gunzip(&raw[8..8 + cut]) else {
            return refused("damaged bundle: its directory is not whole gzip data");
        };
        if dir.len() < 12 || be(&dir, 0) != Some(2) {
            return refused("unsupported directory version");
        }
        let strlen = be(&dir, 4).map_or(0, |s| s as usize);
        if 12 + strlen > dir.len() {
            return refused(format!(
                "damaged bundle: a string table of {strlen} bytes runs past its directory"
            ));
        }
        let count = be(&dir, 8 + strlen).map_or(0, |c| c as usize);
        let entries_at = 12 + strlen;
        let tail_at = count
            .checked_mul(24)
            .and_then(|n| n.checked_add(entries_at))
            .unwrap_or(usize::MAX);
        if tail_at.checked_add(5) != Some(dir.len()) {
            return refused("unexpected directory length");
        }
        let compressed = dir[tail_at] != 0;
        let body = &raw[8 + cut..];
        let payload_header = compressed.then(|| body[..body.len().min(10)].to_vec());
        let payload = if compressed {
            let Some(p) = gunzip(body) else {
                return refused("damaged bundle: its payload is not whole gzip data");
            };
            p
        } else {
            body.to_vec()
        };
        if be(&dir, tail_at + 1).map(u64::from) != Some(payload.len() as u64) {
            return refused("payload size differs from the directory");
        }
        // cstr: a NUL inside the table (directory.find(0, 8 + offset, entries_at - 4)), ASCII
        let cstr = |offset: u32| -> Result<String, BundleError> {
            let start = 8 + offset as usize;
            let Some(z) = dir
                .get(start..entries_at - 4)
                .and_then(|t| t.iter().position(|&c| c == 0))
            else {
                return refused(format!(
                    "damaged bundle: a name at {offset} of the string table does not end inside it"
                ));
            };
            let s = &dir[start..start + z];
            if !s.is_ascii() {
                return refused(format!(
                    "damaged bundle: the name at {offset} of the string table is not ASCII"
                ));
            }
            Ok(String::from_utf8_lossy(s).into_owned())
        };
        let mut entries = Vec::with_capacity(count);
        let mut repeated = Vec::with_capacity(count);
        for k in 0..count {
            let at = entries_at + 24 * k;
            let w = |i: usize| be(&dir, at + 4 * i).unwrap_or(0);
            let (name, flags, offset, size, size2, kind) = (w(0), w(1), w(2), w(3), w(4), w(5));
            entries.push(Entry {
                name: cstr(name)?,
                kind: cstr(kind)?,
                flags,
                offset,
                size,
            });
            repeated.push(size2);
        }
        let mut pos: u64 = 0;
        for (e, size2) in entries.iter().zip(repeated) {
            if u64::from(e.offset) != pos || e.size != size2 {
                return refused(format!("entry layout differs from the observed convention: {}", e.name));
            }
            pos += u64::from(e.size);
        }
        if pos != payload.len() as u64 {
            return refused("entries do not cover the payload");
        }
        Ok(Self {
            raw_len: raw.len() as u64,
            directory: dir,
            entries,
            compressed,
            payload_at: 8 + cut as u64,
            payload,
            dir_header,
            payload_header,
            entries_at,
            tail_at,
        })
    }

    /// `Bundle.data(name)`: the bytes of the first entry named `name` (exactly), or `None`.
    #[must_use]
    pub fn data(&self, name: &str) -> Option<&[u8]> {
        let e = self.entries.iter().find(|e| e.name == name)?;
        self.entry_data(e)
    }

    /// An entry's bytes in the payload.
    #[must_use]
    pub fn entry_data(&self, e: &Entry) -> Option<&[u8]> {
        let lo = e.offset as usize;
        self.payload.get(lo..lo + e.size as usize)
    }

    /// `Bundle.build(replace)`: the bundle with the entries named in `replace` given new bytes (every entry of such a
    /// name); every other byte of the layout kept (the directory's offsets and sizes and the payload's size rewritten).
    /// With nothing replaced the directory and the (decompressed) payload are the original's byte for byte; a
    /// compressed part's gzip bytes are this encoder's ([`gzip_member`]).
    ///
    /// # Errors
    /// [`BundleError`]: a name not in the bundle (`not in the bundle: [...]`), or a gzip header that is not the
    /// plain one (flag byte 0) this writer reuses.
    pub fn build(&self, replace: &BTreeMap<String, Vec<u8>>) -> Result<Built, BundleError> {
        let missing: Vec<&String> = replace
            .keys()
            .filter(|n| !self.entries.iter().any(|e| &e.name == *n))
            .collect();
        if !missing.is_empty() {
            let list: Vec<String> = missing.iter().map(|n| py_repr(n)).collect();
            return refused(format!("not in the bundle: [{}]", list.join(", ")));
        }
        for (what, header) in [
            ("directory", Some(&self.dir_header)),
            ("payload", self.payload_header.as_ref()),
        ] {
            let Some(h) = header else { continue };
            if h.len() < 10 || h[..3] != [0x1f, 0x8b, 0x08] || h[3] != 0 {
                let flag = h.get(3).map_or_else(|| "-".to_owned(), u8::to_string);
                let hex = h.iter().fold(String::new(), |mut o, b| {
                    let _ = write!(o, "{b:02x}");
                    o
                });
                return refused(format!(
                    "the {what}'s gzip header ({hex}) is not the plain one this tool rebuilds (flag byte {flag}, \
                     not 0); not rebuilt"
                ));
            }
        }
        let mut directory = self.directory.clone();
        let mut payload = Vec::with_capacity(self.payload.len());
        for (k, e) in self.entries.iter().enumerate() {
            let data: &[u8] = match replace.get(&e.name) {
                Some(d) => d,
                None => self.entry_data(e).unwrap_or_default(),
            };
            let at = self.entries_at + 24 * k + 8;
            let pos = payload.len() as u32;
            let len = data.len() as u32;
            directory[at..at + 4].copy_from_slice(&pos.to_be_bytes());
            directory[at + 4..at + 8].copy_from_slice(&len.to_be_bytes());
            directory[at + 8..at + 12].copy_from_slice(&len.to_be_bytes());
            payload.extend_from_slice(data);
        }
        let plen = payload.len() as u32;
        directory[self.tail_at + 1..self.tail_at + 5].copy_from_slice(&plen.to_be_bytes());
        let packed = gzip_member(&directory, &self.dir_header);
        let mut bundle = Vec::with_capacity(8 + packed.len() + payload.len());
        bundle.extend_from_slice(b"FbRB");
        bundle.extend_from_slice(&(packed.len() as u32).to_be_bytes());
        bundle.extend_from_slice(&packed);
        match &self.payload_header {
            Some(h) if self.compressed => bundle.extend_from_slice(&gzip_member(&payload, h)),
            _ => bundle.extend_from_slice(&payload),
        }
        Ok(Built {
            bundle,
            directory,
            payload,
        })
    }
}

/// Python's `repr()` of a name (single quotes unless it holds one and no double quote; `\\` and the quote escaped).
fn py_repr(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(q);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == q => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

/// `fbrb1943.gzip_member(data, template_header)`: one gzip member of `data` with the template's 10-byte header (the
/// mtime, flags and OS byte DICE's tools wrote), raw deflate at level 9, then the CRC-32 and length. The reference
/// used zlib's `memLevel` 9 where this encoder uses its own; the compressed bytes may differ, the content does not
/// (the game reads the decompressed content).
#[must_use]
pub fn gzip_member(data: &[u8], template_header: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut out = template_header.get(..10).unwrap_or(template_header).to_vec();
    let mut enc = flate2::write::DeflateEncoder::new(&mut out, flate2::Compression::new(9));
    // writing into a Vec cannot fail
    let _ = enc.write_all(data);
    let _ = enc.finish();
    let mut h = flate2::Crc::new();
    h.update(data);
    out.extend_from_slice(&h.sum().to_le_bytes());
    out.extend_from_slice(&((data.len() as u64 & 0xFFFF_FFFF) as u32).to_le_bytes());
    out
}

/// `fbrb1943.Bundle(raw)`'s verdict on a whole bundle file: `None` where it raises `ValueError` (the bundle is
/// refused). The payload is decompressed to check it and not kept ([`Bundle::parse`] for the reason and the bytes).
#[must_use]
pub fn check(raw: &[u8]) -> Option<Checked> {
    let b = Bundle::parse(raw).ok()?;
    Some(Checked {
        payload_len: b.payload.len() as u64,
        entries: b.entries,
        compressed: b.compressed,
        payload_at: b.payload_at,
    })
}

/// `fbrb1943.foreign_layout(path)`: whether the file is a version-2 bundle whose directory lists its entries out of
/// the contiguous order every bundle this reader takes has (the game's `build_overlay-00.fbrb` is one); false for
/// anything else, an unreadable file included. Reads the gzip directory only.
#[must_use]
pub fn foreign_layout(path: &std::path::Path) -> bool {
    let Ok(mut f) = File::open(path) else { return false };
    let mut head = [0u8; 8];
    if f.read_exact(&mut head).is_err() || head[..4] != *b"FbRB" {
        return false;
    }
    let cut = u32::from_be_bytes([head[4], head[5], head[6], head[7]]);
    if cut > 1 << 26 {
        return false;
    }
    let mut zdir = Vec::new();
    if (&mut f).take(u64::from(cut)).read_to_end(&mut zdir).is_err() {
        return false;
    }
    let Some(dir) = gunzip(&zdir) else { return false };
    if be(&dir, 0) != Some(2) {
        return false;
    }
    let Some(strlen) = be(&dir, 4).map(|s| s as usize) else {
        return false;
    };
    let Some(count) = be(&dir, 8 + strlen) else {
        return false;
    };
    let mut pos: u64 = 0;
    for k in 0..count as usize {
        let at = 12 + strlen + 24 * k;
        let w = |i: usize| be(&dir, at + 4 * i);
        let (Some(offset), Some(size), Some(size2)) = (w(2), w(3), w(4)) else {
            return false; // struct.error
        };
        if w(5).is_none() {
            return false;
        }
        if u64::from(offset) != pos || size != size2 {
            return true;
        }
        pos += u64::from(size);
    }
    false
}

/// Why a read failed (`bf1943import.Bf1943ImportError`'s cases).
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The bundle cannot be read any more.
    #[error("the BF1943 bundle cannot be read any more ({0})")]
    Io(#[from] io::Error),
    /// The payload no longer decompresses (read whole).
    #[error("the BF1943 bundle's payload no longer decompresses")]
    Damaged,
    /// The payload is not the one the source was opened on.
    #[error("the BF1943 bundle's payload changed after the source was opened")]
    Changed,
}

/// A compressed payload's place: its file and where its payload lies in it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PayloadRef {
    /// The bundle file.
    pub path: PathBuf,
    /// The file's size when the source was opened.
    pub size: u64,
    /// Its modification time (ns) when the source was opened.
    pub mtime_ns: i128,
    /// Where the payload starts.
    pub payload_at: u64,
    /// The payload's decompressed length.
    pub payload_len: u64,
}

/// How a payload is read: through restart points (the deflate data's offset in the file), or whole each time.
#[derive(Debug)]
enum How {
    Points { base: u64, index: Index },
    Whole,
}

/// What one read did (added to `Source.stats` by the Python).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the counts of Source.stats, each 0 or 1 for one read"
)]
pub struct ReadInfo {
    /// The points were made by this read (the payload decompressed start to end).
    pub indexed: bool,
    /// The points were found in the process (made by an earlier read, of any `Source`).
    pub shared: bool,
    /// The points were read from disk.
    pub from_disk: bool,
    /// The payload was decompressed whole (not one plain member).
    pub whole: bool,
    /// Spans decoded.
    pub spans: u64,
    /// Spans found decoded.
    pub hits: u64,
    /// Bytes decompressed.
    pub decompressed_bytes: u64,
}

/// The budgets the process keeps within, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budgets {
    /// Restart points (`BF1943_RESTARTS_MB`).
    pub restarts: u64,
    /// Decoded spans (`BF1943_SOURCE_MEMORY_MB`).
    pub spans: u64,
}

fn mb(name: &str, default: f64) -> u64 {
    let v = std::env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .map_or(Some(default), |v| v.trim().parse::<f64>().ok())
        .unwrap_or(default);
    (v.max(0.0) * f64::from(1u32 << 20)) as u64
}

impl Budgets {
    /// From the environment ([`RESTARTS_ENV`], [`MEMORY_ENV`]), as `bf1943import` reads them (a value that is not
    /// a number is the default).
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            restarts: mb(RESTARTS_ENV, RESTARTS_MB),
            spans: mb(MEMORY_ENV, MEMORY_MB),
        }
    }
}

struct Kept {
    how: Arc<How>,
    cost: u64,
    used: u64,
    key: u64,
}

#[derive(Default)]
struct State {
    kept: HashMap<PayloadRef, Kept>,
    held: u64,
    tick: u64,
    next_key: u64,
    hits: u64,
    misses: u64,
    dropped: u64,
}

/// The process's restart points and decoded spans (`bf1943import.RESTARTS`). Thread-safe: the points are made
/// outside the lock (two threads may both make the same payload's once).
pub struct Payloads {
    state: Mutex<State>,
    spans: Spans,
}

static GLOBAL: OnceLock<Payloads> = OnceLock::new();

/// The process's [`Payloads`].
pub fn global() -> &'static Payloads {
    GLOBAL.get_or_init(|| Payloads {
        state: Mutex::new(State::default()),
        spans: Spans::new(0),
    })
}

/// A payload's identity by content, for its points file: the compressed length, the decompressed length, the gzip
/// trailer (CRC-32 and length, the file's last 8 bytes) and the first 4 KiB of the compressed bytes. Points made from
/// one copy serve every copy of the same bytes, wherever it lies; each span's CRC-32 still checks the bytes read.
fn content_key(f: &mut File, r: &PayloadRef) -> io::Result<Vec<u8>> {
    let len = f.metadata()?.len();
    let body = len.saturating_sub(r.payload_at);
    let mut key = Vec::with_capacity(4096 + 40);
    key.extend(b"bf1943 payload v1");
    key.extend(body.to_le_bytes());
    key.extend(r.payload_len.to_le_bytes());
    key.extend(SPAN.to_le_bytes());
    let mut tail = [0u8; 8];
    if body >= 8 {
        f.seek(SeekFrom::Start(len - 8))?;
        f.read_exact(&mut tail)?;
    }
    key.extend(tail);
    let mut head = vec![0u8; body.min(4096) as usize];
    f.seek(SeekFrom::Start(r.payload_at))?;
    f.read_exact(&mut head)?;
    key.extend(head);
    Ok(key)
}

/// Where a payload's restart points are kept between processes (`bc2_gamefs::points::Folder`: a file per payload,
/// named by its content): the bytes of [`points_bytes`] by the payload's content key. Only a cache: a store that
/// loses or refuses them makes the next read decompress the payload again.
pub trait PointsStore: Sync {
    /// The bytes kept for `key`, if any.
    fn load(&self, key: &[u8]) -> Option<Vec<u8>>;
    /// `bytes` kept for `key`.
    fn save(&self, key: &[u8], bytes: &[u8]);
}

/// The name of the points kept for a payload's content key: the first 24 hex digits of its SHA-1.
#[must_use]
pub fn points_name(key: &[u8]) -> String {
    let mut h = sha1_smol::Sha1::new();
    h.update(key);
    let hex = h.digest().to_string();
    format!("{}.points", hex.get(..24).unwrap_or(&hex))
}

/// A points file's bytes: its magic, the content key, the payload's base and the restart index.
#[must_use]
pub fn points_bytes(key: &[u8], base: u64, index: &Index) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(POINTS_MAGIC);
    b.extend((key.len() as u32).to_le_bytes());
    b.extend(key);
    b.extend(base.to_le_bytes());
    b.extend(index.to_bytes());
    b
}

fn load_points(store: &dyn PointsStore, key: &[u8]) -> Option<(u64, Index)> {
    let data = store.load(key)?;
    let rest = data.strip_prefix(POINTS_MAGIC.as_slice())?;
    let klen = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
    if rest.get(4..4 + klen)? != key {
        return None;
    }
    let base = u64::from_le_bytes(rest.get(4 + klen..12 + klen)?.try_into().ok()?);
    let index = Index::from_bytes(rest.get(12 + klen..)?).ok()?;
    Some((base, index))
}

/// The points of a compressed payload made: `How::Points` when it is one plain gzip member (zlib's rules, nothing
/// after its trailer) of the expected length, else `How::Whole`. The bytes decompressed are returned too.
fn make(f: &mut File, r: &PayloadRef) -> Result<(How, u64), ReadError> {
    let len = f.metadata()?.len();
    f.seek(SeekFrom::Start(r.payload_at))?;
    let mut head = Vec::new();
    (&mut *f).take(1 << 16).read_to_end(&mut head)?;
    let Ok(Some(hlen)) = crate::fbrb::gzip_member_header(&head) else {
        return Ok((How::Whole, 0));
    };
    let base = r.payload_at + hlen as u64;
    f.seek(SeekFrom::Start(base))?;
    let built = match restart::build(
        &mut BufReader::with_capacity(1 << 20, &mut *f),
        SPAN,
        &mut |_: &[u8]| {},
    ) {
        Ok(b) => b,
        Err(RestartError::Io(e)) => return Err(ReadError::Io(e)),
        Err(_) => return Ok((How::Whole, 0)),
    };
    let ix = built.index;
    let made = ix.output_len;
    let trailer_at = base + ix.input_len;
    if trailer_at + 8 != len || ix.output_len != r.payload_len {
        return Ok((How::Whole, made));
    }
    let mut tail = [0u8; 8];
    f.seek(SeekFrom::Start(trailer_at))?;
    f.read_exact(&mut tail)?;
    let crc = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
    let isize = u32::from_le_bytes([tail[4], tail[5], tail[6], tail[7]]);
    if crc != ix.crc || isize != (ix.output_len & 0xFFFF_FFFF) as u32 {
        return Ok((How::Whole, made));
    }
    Ok((How::Points { base, index: ix }, made))
}

impl Payloads {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `[offset, offset + size)` of the compressed payload `r`, through the process's points (made, or read from
    /// `store`, when not kept; `None`: none kept between processes) within `budgets`.
    ///
    /// # Errors
    /// [`ReadError`]: the file cannot be read, its payload no longer decompresses or is not the one opened.
    pub fn read(
        &self,
        r: &PayloadRef,
        offset: u64,
        size: u64,
        store: Option<&dyn PointsStore>,
        budgets: Budgets,
    ) -> Result<(Vec<u8>, ReadInfo), ReadError> {
        let mut info = ReadInfo::default();
        self.spans.set_budget(budgets.spans);
        let mut f = File::open(&r.path)?;
        let found = {
            let mut s = self.state();
            s.tick += 1;
            let tick = s.tick;
            if let Some(k) = s.kept.get_mut(r) {
                k.used = tick;
                let got = (Arc::clone(&k.how), k.key);
                s.hits += 1;
                Some(got)
            } else {
                s.misses += 1;
                None
            }
        };
        let (how, key) = if let Some(got) = found {
            info.shared = true;
            got
        } else {
            let content = content_key(&mut f, r)?;
            let disk = store.and_then(|d| load_points(d, &content));
            let how = if let Some((base, index)) = disk {
                info.from_disk = true;
                How::Points { base, index }
            } else {
                let (how, made) = make(&mut f, r)?;
                info.indexed = true;
                info.decompressed_bytes += made;
                if let (Some(d), How::Points { base, index }) = (store, &how) {
                    d.save(&content, &points_bytes(&content, *base, index));
                }
                how
            };
            self.keep(r, how, budgets.restarts)
        };
        let data = match &*how {
            How::Whole => {
                info.whole = true;
                f.seek(SeekFrom::Start(r.payload_at))?;
                let mut body = Vec::new();
                f.read_to_end(&mut body)?;
                let payload = gunzip(&body).ok_or(ReadError::Damaged)?;
                info.decompressed_bytes += payload.len() as u64;
                if payload.len() as u64 != r.payload_len {
                    return Err(ReadError::Changed);
                }
                let lo = usize::try_from(offset).map_err(|_| ReadError::Changed)?;
                let hi = usize::try_from(offset + size).map_err(|_| ReadError::Changed)?;
                payload.get(lo..hi).ok_or(ReadError::Changed)?.to_vec()
            }
            How::Points { base, index } => {
                if size == 0 {
                    return Ok((Vec::new(), info));
                }
                let (_, _, hits0, dec0, bytes0) = self.spans.stats();
                let got = restart::read(index, &mut f, *base, offset, size, Some((&self.spans, key)));
                let (_, _, hits1, dec1, bytes1) = self.spans.stats();
                // (other threads' reads may fall between: the counts are for the statistics only)
                info.hits += hits1.saturating_sub(hits0);
                info.spans += dec1.saturating_sub(dec0);
                info.decompressed_bytes += bytes1.saturating_sub(bytes0);
                got.map_err(|e| match e {
                    RestartError::Io(e) => ReadError::Io(e),
                    _ => ReadError::Changed,
                })?
            }
        };
        Ok((data, info))
    }

    /// Keeps `how` for `r` (the least recently used dropped beyond `budget`; nothing kept when it alone is more).
    fn keep(&self, r: &PayloadRef, how: How, budget: u64) -> (Arc<How>, u64) {
        let cost = match &how {
            How::Points { index, .. } => 1024 + index.cost(),
            How::Whole => 1024,
        };
        let how = Arc::new(how);
        let mut s = self.state();
        s.next_key += 1;
        let key = s.next_key;
        if let Some(old) = s.kept.remove(r) {
            s.held -= old.cost;
            self.spans.forget(old.key);
        }
        if cost <= budget {
            s.tick += 1;
            let used = s.tick;
            s.kept.insert(
                r.clone(),
                Kept {
                    how: Arc::clone(&how),
                    cost,
                    used,
                    key,
                },
            );
            s.held += cost;
            while s.held > budget && s.kept.len() > 1 {
                let Some(victim) = s.kept.iter().min_by_key(|(_, k)| k.used).map(|(p, _)| p.clone()) else {
                    break;
                };
                if let Some(old) = s.kept.remove(&victim) {
                    s.held -= old.cost;
                    s.dropped += 1;
                    self.spans.forget(old.key);
                }
            }
        }
        (how, key)
    }

    /// (payloads kept, their bytes as costed).
    #[must_use]
    pub fn held(&self) -> (usize, u64) {
        let s = self.state();
        (s.kept.len(), s.held)
    }

    /// (hits, misses, dropped) of the process's points.
    #[must_use]
    pub fn counts(&self) -> (u64, u64, u64) {
        let s = self.state();
        (s.hits, s.misses, s.dropped)
    }

    /// Forgets every payload's points and every decoded span.
    pub fn clear(&self) {
        let mut s = self.state();
        s.kept.clear();
        s.held = 0;
        drop(s);
        self.spans.clear();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::many_single_char_names)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn gz(data: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    #[test]
    fn gzip_as_python() {
        assert_eq!(gunzip(b"").unwrap(), b"");
        let mut two = gz(b"hello ");
        two.extend([0, 0, 0]);
        two.extend(gz(b"world"));
        assert_eq!(gunzip(&two).unwrap(), b"hello world");
        let one = gz(b"abc");
        assert!(gunzip(&one[..one.len() - 3]).is_none());
        let mut bad = one.clone();
        bad.push(1);
        assert!(gunzip(&bad).is_none());
    }

    /// A version-2 bundle of `entries`, its payload gzip (`split`: as two members) or stored.
    fn bundle(entries: &[(&str, &[u8])], compressed: bool, split: bool) -> Vec<u8> {
        let mut strings = Vec::new();
        let mut payload = Vec::new();
        let mut rows = Vec::new();
        let kind_at = {
            let at = strings.len() as u32;
            strings.extend(b"res\0");
            at
        };
        for (name, data) in entries {
            let at = strings.len() as u32;
            strings.extend(name.as_bytes());
            strings.push(0);
            rows.push((at, payload.len() as u32, data.len() as u32));
            payload.extend_from_slice(data);
        }
        let mut dir = Vec::new();
        dir.extend(2u32.to_be_bytes());
        dir.extend((strings.len() as u32 + 4).to_be_bytes());
        dir.extend(&strings);
        dir.extend([0u8; 4]);
        dir.extend((rows.len() as u32).to_be_bytes());
        for (name, offset, size) in &rows {
            for v in [*name, 0, *offset, *size, *size, kind_at] {
                dir.extend(v.to_be_bytes());
            }
        }
        dir.push(u8::from(compressed));
        dir.extend((payload.len() as u32).to_be_bytes());
        let zdir = gz(&dir);
        let mut raw = b"FbRB".to_vec();
        raw.extend((zdir.len() as u32).to_be_bytes());
        raw.extend(zdir);
        if !compressed {
            raw.extend(payload);
        } else if split {
            let half = payload.len() / 2;
            raw.extend(gz(&payload[..half]));
            raw.extend(gz(&payload[half..]));
        } else {
            raw.extend(gz(&payload));
        }
        raw
    }

    fn noise(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed.max(1);
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                b'a' + (x % 19) as u8
            })
            .collect()
    }

    #[test]
    fn reads_through_points_and_whole() {
        /// Points kept in memory: what a second process finds in the store.
        #[derive(Default)]
        struct Kept(Mutex<HashMap<Vec<u8>, Vec<u8>>>);
        impl PointsStore for Kept {
            fn load(&self, key: &[u8]) -> Option<Vec<u8>> {
                self.0.lock().unwrap().get(key).cloned()
            }
            fn save(&self, key: &[u8], bytes: &[u8]) {
                self.0.lock().unwrap().insert(key.to_vec(), bytes.to_vec());
            }
        }
        let kept = Kept::default();
        let store: Option<&dyn PointsStore> = Some(&kept);
        let dir = std::env::temp_dir().join(format!("bc2-bf1943-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let data: Vec<Vec<u8>> = (0..12).map(|i| noise(300_000 + i * 7_000, i as u32 + 1)).collect();
        let entries: Vec<(String, &[u8])> = data
            .iter()
            .enumerate()
            .map(|(i, d)| (format!("e{i}"), d.as_slice()))
            .collect();
        let named: Vec<(&str, &[u8])> = entries.iter().map(|(n, d)| (n.as_str(), *d)).collect();
        for (name, split) in [("one.fbrb", false), ("two.fbrb", true)] {
            let raw = bundle(&named, true, split);
            let c = check(&raw).unwrap();
            assert_eq!(c.entries.len(), 12);
            let path = dir.join(name);
            std::fs::write(&path, &raw).unwrap();
            let r = PayloadRef {
                path: path.clone(),
                size: raw.len() as u64,
                mtime_ns: 0,
                payload_at: c.payload_at,
                payload_len: c.payload_len,
            };
            let p = Payloads {
                state: Mutex::new(State::default()),
                spans: Spans::new(0),
            };
            let budgets = Budgets {
                restarts: 64 << 20,
                spans: 4 << 20,
            };
            for (k, e) in c.entries.iter().enumerate().rev() {
                let (got, info) = p
                    .read(&r, u64::from(e.offset), u64::from(e.size), store, budgets)
                    .unwrap();
                assert_eq!(got, data[k]);
                assert_eq!(info.whole, split);
            }
            // a second process (a new Payloads) reads the points from disk
            let q = Payloads {
                state: Mutex::new(State::default()),
                spans: Spans::new(0),
            };
            let e = &c.entries[5];
            let (got, info) = q.read(&r, u64::from(e.offset), 10, store, budgets).unwrap();
            assert_eq!(got, &data[5][..10]);
            assert_eq!(info.from_disk, !split);
        }
        // a changed byte in the payload: refused
        let raw = bundle(&named, true, false);
        let c = check(&raw).unwrap();
        let mut bad = raw.clone();
        let n = bad.len();
        bad[n - 5000] ^= 0x10;
        let path = dir.join("one.fbrb");
        std::fs::write(&path, &bad).unwrap();
        let r = PayloadRef {
            path,
            size: bad.len() as u64,
            mtime_ns: 1,
            payload_at: c.payload_at,
            payload_len: c.payload_len,
        };
        let p = Payloads {
            state: Mutex::new(State::default()),
            spans: Spans::new(0),
        };
        let e = c.entries.last().unwrap();
        // the points on disk are found by content (the trailer and the first bytes are the same) and the span's
        // CRC-32 refuses the changed bytes
        let got = p.read(&r, u64::from(e.offset), u64::from(e.size), store, Budgets::from_env());
        assert!(got.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn refusal(raw: &[u8]) -> String {
        Bundle::parse(raw).unwrap_err().0
    }

    /// Every `ValueError` of `fbrb1943.Bundle(raw)`, in its words (the gzip ones without Python's exception names).
    #[test]
    fn parse_refuses_as_the_reference() {
        assert_eq!(refusal(b"FbRX0000"), "not an FbRB bundle");
        assert_eq!(
            refusal(b"FbRB\0\0"),
            "damaged bundle: 6 bytes, cut inside its 8-byte header"
        );
        assert_eq!(
            refusal(b"FbRB\0\0\0\x09abc"),
            "damaged bundle: a directory of 9 bytes runs past the end of the file (11 bytes)"
        );
        assert_eq!(
            refusal(b"FbRB\0\0\0\x03abc"),
            "damaged bundle: its directory is not whole gzip data"
        );
        let with_dir = |dir: &[u8], body: &[u8]| {
            let z = gz(dir);
            let mut raw = b"FbRB".to_vec();
            raw.extend((z.len() as u32).to_be_bytes());
            raw.extend(z);
            raw.extend(body);
            raw
        };
        let mut v3 = vec![0, 0, 0, 3];
        v3.extend([0u8; 12]);
        assert_eq!(refusal(&with_dir(&v3, b"")), "unsupported directory version");
        let mut long = vec![0, 0, 0, 2, 0, 0, 1, 0];
        long.extend([0u8; 8]);
        assert_eq!(
            refusal(&with_dir(&long, b"")),
            "damaged bundle: a string table of 256 bytes runs past its directory"
        );
        let good = bundle(&[("a", b"xy"), ("b", b"z")], false, false);
        let c = check(&good).unwrap();
        // the directory one byte longer
        let b = Bundle::parse(&good).unwrap();
        let mut d = b.directory.clone();
        d.push(0);
        assert_eq!(refusal(&with_dir(&d, b"xyz")), "unexpected directory length");
        // the payload one byte short of the directory's size
        assert_eq!(
            refusal(&with_dir(&b.directory, b"xy")),
            "payload size differs from the directory"
        );
        // a compressed payload that is not gzip
        let mut z = b.directory.clone();
        let tail = z.len() - 5;
        z[tail] = 1;
        assert_eq!(
            refusal(&with_dir(&z, b"xyz")),
            "damaged bundle: its payload is not whole gzip data"
        );
        // a name offset past the table; a name that is not ASCII
        let mut d = b.directory.clone();
        let entries_at = b.entries_at;
        d[entries_at..entries_at + 4].copy_from_slice(&999u32.to_be_bytes());
        assert_eq!(
            refusal(&with_dir(&d, b"xyz")),
            "damaged bundle: a name at 999 of the string table does not end inside it"
        );
        let mut d = b.directory.clone();
        let name_at = 8 + d[entries_at..entries_at + 4]
            .iter()
            .fold(0usize, |a, &x| a * 256 + usize::from(x));
        d[name_at] = 0xC9;
        assert_eq!(
            refusal(&with_dir(&d, b"xyz")),
            format!(
                "damaged bundle: the name at {} of the string table is not ASCII",
                name_at - 8
            )
        );
        // size2 differing; entries out of order; entries short of the payload
        let mut d = b.directory.clone();
        d[entries_at + 16..entries_at + 20].copy_from_slice(&3u32.to_be_bytes());
        assert_eq!(
            refusal(&with_dir(&d, b"xyz")),
            "entry layout differs from the observed convention: a"
        );
        assert!(foreign_layout_bytes(&with_dir(&d, b"xyz")));
        let mut d = b.directory.clone();
        let len = d.len();
        d[len - 4..].copy_from_slice(&4u32.to_be_bytes());
        assert_eq!(refusal(&with_dir(&d, b"xyzw")), "entries do not cover the payload");
        assert!(!foreign_layout_bytes(&with_dir(&d, b"xyzw")));
        assert!(!foreign_layout_bytes(b"not a bundle"));
        assert!(!foreign_layout_bytes(&good));
        assert_eq!(c.entries.len(), 2);
    }

    fn foreign_layout_bytes(raw: &[u8]) -> bool {
        let p = std::env::temp_dir().join(format!("bc2-bf1943-foreign-{}-{}.fbrb", std::process::id(), raw.len()));
        std::fs::write(&p, raw).unwrap();
        let got = foreign_layout(&p);
        let _ = std::fs::remove_file(&p);
        got
    }

    /// `Bundle.build`: with nothing replaced the directory and payload come back byte for byte; replaced entries move
    /// the later offsets; the result reads back; unknown names and gzip headers with fields are refused.
    #[test]
    fn build_as_the_reference() {
        for compressed in [false, true] {
            let raw = bundle(&[("a/one", b"hello"), ("B", b""), ("c", b"world!")], compressed, false);
            let b = Bundle::parse(&raw).unwrap();
            assert_eq!(b.data("a/one").unwrap(), b"hello");
            assert_eq!(b.data("c").unwrap(), b"world!");
            assert!(b.data("A/ONE").is_none());
            let same = b.build(&BTreeMap::new()).unwrap();
            assert_eq!(same.directory, b.directory);
            assert_eq!(same.payload, b.payload);
            if !compressed {
                // a stored payload: only the directory's gzip bytes may differ
                assert_eq!(
                    same.bundle[8 + (same.bundle.len() - 8 - b.payload.len())..],
                    b.payload[..]
                );
            }
            let back = Bundle::parse(&same.bundle).unwrap();
            assert_eq!(
                (back.entries.clone(), back.payload.clone()),
                (b.entries.clone(), b.payload.clone())
            );
            assert_eq!(back.dir_header, b.dir_header);
            assert_eq!(back.payload_header, b.payload_header);
            let mut rep = BTreeMap::new();
            rep.insert("a/one".to_owned(), b"HELLO, LONGER".to_vec());
            let out = b.build(&rep).unwrap();
            let r = Bundle::parse(&out.bundle).unwrap();
            assert_eq!(r.data("a/one").unwrap(), b"HELLO, LONGER");
            assert_eq!(r.data("c").unwrap(), b"world!");
            assert_eq!(r.entries[2].offset, 13);
            assert_eq!(r.compressed, compressed);
            rep.insert("zz".to_owned(), Vec::new());
            rep.insert("it's".to_owned(), Vec::new());
            assert_eq!(b.build(&rep).unwrap_err().0, "not in the bundle: [\"it's\", 'zz']");
        }
        let raw = bundle(&[("a", b"x")], false, false);
        let mut b = Bundle::parse(&raw).unwrap();
        b.dir_header[3] = 8;
        let e = b.build(&BTreeMap::new()).unwrap_err().0;
        assert!(
            e.starts_with("the directory's gzip header (1f8b0808") && e.contains("flag byte 8, not 0"),
            "{e}"
        );
    }

    /// The reference kept for provenance is the version [`Bundle`] ports (a line-ending conversion would change it).
    #[test]
    fn reference_copy_is_the_ported_version() {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("reference")
            .join("fbrb1943.py.txt");
        let mut h = sha1_smol::Sha1::new();
        h.update(&std::fs::read(p).unwrap());
        assert_eq!(h.digest().to_string(), READER_SHA1);
    }

    #[test]
    fn gzip_member_keeps_the_template_header() {
        let header = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0x0b];
        let data = noise(70_000, 3);
        let m = gzip_member(&data, &header);
        assert_eq!(m[..10], header);
        assert_eq!(gunzip(&m).unwrap(), data);
        assert_eq!(gunzip(&gzip_member(b"", &header)).unwrap(), b"");
    }
}
