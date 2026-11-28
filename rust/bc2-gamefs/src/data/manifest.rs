//! Verification manifests (`bfbc2-data-manifest/1`): every file of a data set with its size and SHA-256, so a set can
//! be checked after a move and rebuilt and compared. Any JSON object with a `files` list of `{path, size, sha256}` is
//! read - the BF1943 extraction's `extraction-manifest.json` (2026-11-27) is one.
//!
//! ```text
//! {"format": "bfbc2-data-manifest/1", "set": "bf1943", "files": [{"path": "dist/xenon/config.zz", "sha256": "...", "size": 44690}]}
//! ```
//!
//! A check ([`verify`]) always compares every file's presence and size; [`Depth::Sampled`] hashes an even spread of
//! the files (and the set's largest), [`Depth::Full`] hashes them all. A single-file set's manifest has one entry
//! whose path is the file's name.

use std::fs;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::fsx;

/// The manifest format the suite writes.
pub const FORMAT: &str = "bfbc2-data-manifest/1";

/// One file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// `/`-separated, relative to the set's folder (a single-file set: the file's name).
    pub path: String,
    /// Bytes.
    pub size: u64,
    /// Lower-case hex SHA-256.
    pub sha256: String,
}

/// A manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Its format (absent in older manifests).
    #[serde(default)]
    pub format: Option<String>,
    /// The set it is of.
    #[serde(default)]
    pub set: Option<String>,
    /// The files, sorted by path when written.
    pub files: Vec<Entry>,
}

impl Manifest {
    /// Read from a file.
    ///
    /// # Errors
    /// Unreadable, or not a manifest.
    pub fn load(p: &Path) -> Result<Self, String> {
        let t = fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        serde_json::from_slice(&t).map_err(|e| format!("{}: not a manifest ({e})", p.display()))
    }

    /// Written atomically (sorted keys, files by path).
    ///
    /// # Errors
    /// The write failed.
    pub fn save(&self, p: &Path) -> Result<(), String> {
        let mut m = self.clone();
        m.files.sort_by(|a, b| a.path.cmp(&b.path));
        let v = serde_json::to_value(&m).map_err(|e| e.to_string())?;
        let mut text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
        text.push('\n');
        if let Some(d) = p.parent() {
            fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        crate::atomic::write(p, &[text.as_bytes()]).map_err(|e| format!("{}: {e}", p.display()))
    }

    /// Total bytes listed.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// How deep a check goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// Every size, and this many files hashed (an even spread plus the largest).
    Sampled(usize),
    /// Every file hashed.
    Full,
}

/// What a check found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Check {
    /// Files listed.
    pub listed: usize,
    /// Files hashed.
    pub hashed: usize,
    /// Listed files not there.
    pub missing: Vec<String>,
    /// Listed files of another size.
    pub resized: Vec<String>,
    /// Hashed files whose hash differs.
    pub changed: Vec<String>,
}

impl Check {
    /// Whether everything checked matched.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.missing.is_empty() && self.resized.is_empty() && self.changed.is_empty()
    }

    /// One line: `ok: 81 files, 12 hashed` or the first problems.
    #[must_use]
    pub fn summary(&self) -> String {
        if self.ok() {
            return format!("verifies ({} files, {} hashed)", self.listed, self.hashed);
        }
        let mut parts = Vec::new();
        for (what, v) in [
            ("missing", &self.missing),
            ("resized", &self.resized),
            ("changed", &self.changed),
        ] {
            if !v.is_empty() {
                parts.push(format!(
                    "{} {what} (first: {})",
                    v.len(),
                    v.first().map_or("", String::as_str)
                ));
            }
        }
        format!("FAILS: {} of {} files", parts.join(", "), self.listed)
    }
}

/// The SHA-256 of a file, streamed.
///
/// # Errors
/// Unreadable.
pub fn hash(p: &Path) -> std::io::Result<String> {
    crate::sha256::file(&p.display().to_string())
}

/// Where an entry is: inside `root` for a folder set, `root` itself for a single-file set.
fn entry_path(root: &Path, e: &Entry, single: bool) -> PathBuf {
    if single {
        root.to_path_buf()
    } else {
        fsx::join_rel(root, &e.path)
    }
}

/// Which entries a check hashes: all, or an even spread of `n` plus the largest.
fn sample(m: &Manifest, depth: Depth) -> Vec<usize> {
    let n = m.files.len();
    match depth {
        Depth::Full => (0..n).collect(),
        Depth::Sampled(k) if k == 0 || n == 0 => Vec::new(),
        Depth::Sampled(k) => {
            let mut idx: Vec<usize> = (0..k.min(n)).map(|i| i * n / k.min(n)).collect();
            if let Some((big, _)) = m.files.iter().enumerate().max_by_key(|(_, f)| f.size) {
                idx.push(big);
            }
            idx.sort_unstable();
            idx.dedup();
            idx
        }
    }
}

/// Checks `root` against the manifest.
#[must_use]
pub fn verify(root: &Path, m: &Manifest, depth: Depth, single: bool) -> Check {
    let mut c = Check {
        listed: m.files.len(),
        ..Check::default()
    };
    for e in &m.files {
        match fs::metadata(entry_path(root, e, single)) {
            Err(_) => c.missing.push(e.path.clone()),
            Ok(md) if md.len() != e.size => c.resized.push(e.path.clone()),
            Ok(_) => {}
        }
    }
    let pick: Vec<&Entry> = sample(m, depth)
        .into_iter()
        .filter_map(|i| m.files.get(i))
        .filter(|e| !c.missing.contains(&e.path) && !c.resized.contains(&e.path))
        .collect();
    c.hashed = pick.len();
    let mut changed: Vec<String> = pick
        .par_iter()
        .filter(|e| hash(&entry_path(root, e, single)).map_or(true, |h| !h.eq_ignore_ascii_case(&e.sha256)))
        .map(|e| e.path.clone())
        .collect();
    changed.sort();
    c.changed = changed;
    c
}

/// A manifest of everything under `root` (a file: one entry, its name), hashed in parallel.
///
/// # Errors
/// A file could not be read.
pub fn build(root: &Path, set: &str) -> Result<Manifest, String> {
    let list: Vec<(String, u64)> = if root.is_file() {
        let name = root.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
        vec![(name, fs::metadata(root).map_or(0, |m| m.len()))]
    } else {
        fsx::files(root)
    };
    let single = root.is_file();
    let files: Result<Vec<Entry>, String> = list
        .into_par_iter()
        .map(|(path, size)| {
            let p = if single {
                root.to_path_buf()
            } else {
                fsx::join_rel(root, &path)
            };
            hash(&p)
                .map(|sha256| Entry { path, size, sha256 })
                .map_err(|e| format!("{}: {e}", p.display()))
        })
        .collect();
    let mut files = files?;
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Manifest {
        format: Some(FORMAT.into()),
        set: Some(set.into()),
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_checks_sizes_always_and_hashes_by_depth() {
        let d = std::env::temp_dir().join(format!("bc2-manifest-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        for i in 0..20u8 {
            let p = d.join(format!("sub{}", i % 3)).join(format!("f{i:02}.bin"));
            fs::create_dir_all(p.parent().unwrap_or(&d)).ok();
            fs::write(&p, vec![i; 100 + usize::from(i)]).ok();
        }
        let m = build(&d, "t").unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(m.files.len(), 20);
        assert!(verify(&d, &m, Depth::Full, false).ok());
        let s = verify(&d, &m, Depth::Sampled(4), false);
        assert!(s.ok() && s.hashed >= 4 && s.hashed <= 5, "{s:?}");
        // same size, other bytes: only a hash sees it
        fs::write(d.join("sub0").join("f00.bin"), vec![9u8; 100]).ok();
        assert_eq!(
            verify(&d, &m, Depth::Full, false).changed,
            vec!["sub0/f00.bin".to_string()]
        );
        fs::remove_file(d.join("sub1").join("f01.bin")).ok();
        fs::write(d.join("sub2").join("f02.bin"), b"x").ok();
        let c = verify(&d, &m, Depth::Sampled(0), false);
        assert_eq!((c.missing.len(), c.resized.len(), c.hashed), (1, 1, 0));
        assert!(c.summary().starts_with("FAILS"));
        let mp = d.join("m.json");
        m.save(&mp).ok();
        assert_eq!(Manifest::load(&mp).ok(), Some(m));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_extraction_manifest_shape_reads() {
        let t = br#"{"source_sha256_before":"x","output":"C:\\x","files":[{"path":"a/b","size":3,"sha256":"ab","verified_blocks":1}]}"#;
        let m: Manifest = serde_json::from_slice(t).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(m.files.first().map(|f| f.path.as_str()), Some("a/b"));
    }
}
