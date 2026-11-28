//! The file-system pieces the data tools share. Nothing here follows a link: a junction or symbolic link is listed
//! with its target and never entered, counted or deleted through (the `s$lv` near-miss of 2026-11-27: a folder of 91
//! junctions into the main game copy, where a delete that followed them would have emptied it).
//!
//! On Windows `FileType::is_symlink` is true for junctions too (name-surrogate reparse points), which is what
//! [`is_link`] relies on.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Whether this entry is a junction or a symbolic link (never followed).
#[must_use]
pub fn is_link(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
}

/// A link's target, without the `\\?\` prefix (None: not a link, or unreadable).
#[must_use]
pub fn link_target(p: &Path) -> Option<PathBuf> {
    let t = fs::read_link(p).ok()?;
    let s = t.display().to_string();
    Some(PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)))
}

/// One link found by a walk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// Where the link is.
    pub at: PathBuf,
    /// What it points to (None: unreadable).
    pub target: Option<PathBuf>,
    /// Whether the target exists.
    pub alive: bool,
}

/// What a walk found.
#[derive(Debug, Clone, Default)]
pub struct Walk {
    /// Bytes in files (links not followed).
    pub bytes: u64,
    /// Files.
    pub files: u64,
    /// The links inside.
    pub links: Vec<Link>,
    /// The newest modification time of any file or folder.
    pub newest: Option<SystemTime>,
    /// (bytes, files, newest) of each folder down to the depth asked (the root is depth 0).
    pub folders: BTreeMap<PathBuf, (u64, u64, Option<SystemTime>)>,
    /// Folders that could not be read.
    pub unreadable: Vec<PathBuf>,
}

/// (bytes, files, newest) of a folder.
type Totals = (u64, u64, Option<SystemTime>);

fn newer(a: Option<SystemTime>, b: Option<SystemTime>) -> Option<SystemTime> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, None) => x,
        (None, y) => y,
    }
}

/// Walks `root` without following links, keeping per-folder totals down to `depth`; `skip` names folders whose
/// insides are not walked (listed with 0 bytes). The top-level folders are walked in parallel.
#[must_use]
pub fn walk(root: &Path, depth: usize, skip: &(dyn Fn(&Path) -> bool + Sync)) -> Walk {
    let mut w = Walk::default();
    if is_link(root) {
        w.links.push(Link {
            at: root.to_path_buf(),
            target: link_target(root),
            alive: root.exists(),
        });
        return w;
    }
    let md = fs::symlink_metadata(root);
    match md {
        Ok(m) if m.is_file() => {
            w.bytes = m.len();
            w.files = 1;
            w.newest = m.modified().ok();
            return w;
        }
        Ok(_) => {}
        Err(_) => return w,
    }
    let (b, f, n) = walk_dir(root, 0, depth, skip, &mut w);
    w.folders.insert(root.to_path_buf(), (b, f, n));
    w.bytes = b;
    w.files = f;
    w.newest = n;
    w
}

fn walk_dir(
    d: &Path,
    level: usize,
    depth: usize,
    skip: &(dyn Fn(&Path) -> bool + Sync),
    w: &mut Walk,
) -> (u64, u64, Option<SystemTime>) {
    let Ok(rd) = fs::read_dir(d) else {
        w.unreadable.push(d.to_path_buf());
        return (0, 0, None);
    };
    let mut entries: Vec<fs::DirEntry> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    let mut dirs = Vec::new();
    let (mut bytes, mut files) = (0u64, 0u64);
    let mut newest = fs::symlink_metadata(d).ok().and_then(|m| m.modified().ok());
    for e in entries {
        let Ok(ft) = e.file_type() else { continue };
        let p = e.path();
        if ft.is_symlink() {
            w.links.push(Link {
                target: link_target(&p),
                alive: p.exists(),
                at: p,
            });
        } else if ft.is_dir() {
            dirs.push(p);
        } else if let Ok(m) = e.metadata() {
            bytes += m.len();
            files += 1;
            newest = newer(newest, m.modified().ok());
        }
    }
    let results: Vec<(PathBuf, Walk, Totals)> = if level == 0 {
        use rayon::prelude::*;
        dirs.into_par_iter()
            .map(|p| {
                let mut sub = Walk::default();
                let t = if skip(&p) {
                    (0, 0, None)
                } else {
                    walk_dir(&p, level + 1, depth, skip, &mut sub)
                };
                (p, sub, t)
            })
            .collect()
    } else {
        dirs.into_iter()
            .map(|p| {
                let mut sub = Walk::default();
                let t = if skip(&p) {
                    (0, 0, None)
                } else {
                    walk_dir(&p, level + 1, depth, skip, &mut sub)
                };
                (p, sub, t)
            })
            .collect()
    };
    for (p, sub, (b, f, n)) in results {
        bytes += b;
        files += f;
        newest = newer(newest, n);
        w.links.extend(sub.links);
        w.unreadable.extend(sub.unreadable);
        w.folders.extend(sub.folders);
        if level < depth {
            w.folders.insert(p, (b, f, n));
        }
    }
    (bytes, files, newest)
}

/// Every file under `root` (relative `/`-separated path, size), links not followed, sorted by path.
#[must_use]
pub fn files(root: &Path) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.filter_map(Result::ok) {
            let Ok(ft) = e.file_type() else { continue };
            let p = e.path();
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(p);
            } else if let Ok(m) = e.metadata() {
                out.push((rel(root, &p), m.len()));
            }
        }
    }
    out.sort();
    out
}

/// `p` relative to `root`, `/`-separated.
#[must_use]
pub fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// A `/`-separated relative path joined onto `root`.
#[must_use]
pub fn join_rel(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for part in rel.split('/').filter(|s| !s.is_empty()) {
        p.push(part);
    }
    p
}

/// Whether `p` is `under` or inside it (compared without regard to case and separators, never resolved).
#[must_use]
pub fn is_under(p: &Path, under: &Path) -> bool {
    let norm = |x: &Path| {
        let s = x.display().to_string().replace('/', "\\").to_lowercase();
        s.strip_prefix(r"\\?\").unwrap_or(&s).trim_end_matches('\\').to_string()
    };
    let (a, b) = (norm(p), norm(under));
    a == b || a.starts_with(&(b + "\\"))
}

/// A directory junction at `at` pointing to `target` (`mklink /J`: no privilege needed, same machine).
///
/// # Errors
/// `at` exists, or mklink failed.
pub fn make_junction(at: &Path, target: &Path) -> io::Result<()> {
    if fs::symlink_metadata(at).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} exists", at.display()),
        ));
    }
    let out = std::process::Command::new("cmd")
        .arg("/c")
        .arg("mklink")
        .arg("/J")
        .arg(at)
        .arg(target)
        .output()?;
    if !out.status.success() || !is_link(at) {
        return Err(io::Error::other(format!(
            "mklink /J {} {}: {}",
            at.display(),
            target.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

/// Removes a link itself (a junction, or a symbolic link to a folder or a file), never what it points to.
///
/// # Errors
/// It is not a link, or the removal failed.
pub fn remove_link(p: &Path) -> io::Result<()> {
    if !is_link(p) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a link", p.display()),
        ));
    }
    fs::remove_dir(p).or_else(|_| fs::remove_file(p))
}

/// Deletes a tree that holds no links (refused if it holds any: remove them first, [`remove_link`]).
///
/// # Errors
/// A link inside, or the deletion failed.
pub fn remove_tree(p: &Path) -> io::Result<()> {
    if is_link(p) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is a link: remove_link it", p.display()),
        ));
    }
    if p.is_file() {
        return fs::remove_file(p);
    }
    let w = walk(p, 0, &|_| false);
    if let Some(l) = w.links.first() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{} holds the link {}: remove its links first",
                p.display(),
                l.at.display()
            ),
        ));
    }
    fs::remove_dir_all(p)
}

/// A file's identity: (volume serial, file index, number of links). Two paths with the same volume and index are one
/// file (hard links). None: not on Windows, or unreadable.
#[must_use]
pub fn file_id(p: &Path) -> Option<(u32, u64, u32)> {
    #[cfg(windows)]
    {
        win::file_id(p)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::MetadataExt as _;
        let m = fs::metadata(p).ok()?;
        Some((m.dev() as u32, m.ino(), m.nlink() as u32))
    }
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "one Win32 call on an open file's handle, into a struct of the right size"
)]
mod win {
    use std::os::windows::io::AsRawHandle as _;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};

    pub fn file_id(p: &Path) -> Option<(u32, u64, u32)> {
        let f = std::fs::File::open(p).ok()?;
        // SAFETY: an all-zero BY_HANDLE_FILE_INFORMATION is valid (plain integers).
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the handle is the open file's, alive for the call; the struct is the call's out-parameter.
        let ok = unsafe { GetFileInformationByHandle(f.as_raw_handle(), &raw mut info) } != 0;
        ok.then(|| {
            (
                info.dwVolumeSerialNumber,
                (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
                info.nNumberOfLinks,
            )
        })
    }
}

/// Replaces `path` by a hard link to `to` (made beside it, then moved over it: a cut-short replace leaves `path` as
/// it was and at most a stray `*.link-tmp`).
///
/// # Errors
/// The link or the move failed.
pub fn replace_with_hardlink(path: &Path, to: &Path) -> io::Result<()> {
    let tmp = path.with_extension(format!(
        "{}link-tmp",
        path.extension().map_or_default(|e| format!("{}.", e.to_string_lossy()))
    ));
    let _ = fs::remove_file(&tmp);
    fs::hard_link(to, &tmp)?;
    crate::atomic::replace(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bc2-fsx-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).ok();
        d
    }

    #[test]
    fn walks_never_follow_junctions_and_deletes_refuse_them() {
        let d = tmp("walk");
        let precious = d.join("game");
        fs::create_dir_all(precious.join("Package")).ok();
        fs::write(precious.join("Package").join("a.fbrb"), vec![7u8; 1000]).ok();
        let scratch = d.join("scratch");
        fs::create_dir_all(scratch.join("sub")).ok();
        fs::write(scratch.join("sub").join("b.txt"), b"hello").ok();
        if make_junction(&scratch.join("sub").join("game"), &precious).is_err() {
            if cfg!(windows) {
                unreachable!("mklink /J failed on Windows")
            }
            return;
        }
        let w = walk(&scratch, 2, &|_| false);
        assert_eq!((w.bytes, w.files), (5, 1));
        assert_eq!(w.links.len(), 1);
        assert!(
            w.links
                .first()
                .is_some_and(|l| l.alive && l.target.as_deref().is_some_and(|t| is_under(t, &precious)))
        );
        assert!(remove_tree(&scratch).is_err(), "a tree holding a junction is refused");
        assert!(precious.join("Package").join("a.fbrb").is_file());
        remove_link(&scratch.join("sub").join("game")).ok();
        assert!(
            precious.join("Package").join("a.fbrb").is_file(),
            "removing the link left its target"
        );
        remove_tree(&scratch).ok();
        assert!(!scratch.exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn hard_links_share_an_identity() {
        let d = tmp("hard");
        let (a, b) = (d.join("a.bin"), d.join("b.bin"));
        fs::write(&a, b"same").ok();
        fs::write(&b, b"same").ok();
        assert_ne!(file_id(&a).map(|i| i.1), file_id(&b).map(|i| i.1));
        replace_with_hardlink(&b, &a).ok();
        assert_eq!(file_id(&a).map(|i| (i.0, i.1)), file_id(&b).map(|i| (i.0, i.1)));
        assert_eq!(file_id(&a).map(|i| i.2), Some(2));
        assert_eq!(fs::read(&b).ok().as_deref(), Some(&b"same"[..]));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn under_is_by_name_not_by_prefix() {
        assert!(is_under(Path::new(r"C:\a\b\c"), Path::new(r"c:\A\b")));
        assert!(is_under(Path::new(r"C:\a\b"), Path::new(r"C:\a\b\")));
        assert!(!is_under(Path::new(r"C:\a\bc"), Path::new(r"C:\a\b")));
        assert_eq!(rel(Path::new(r"C:\a"), Path::new(r"C:\a\b\c.txt")), "b/c.txt");
    }
}
