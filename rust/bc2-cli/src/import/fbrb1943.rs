//! `bfbc2 fbrb1943 list|info|extract|replace`: the BF1943 tool suite's `fbrb1943.py` command line in Rust (round
//! BF43-READER-RS), on `bc2_formats::bf1943::Bundle`. The same outputs (the listing, the summary, the extracted
//! files and `fbrb.manifest.json`, the rebuilt bundle's directory and payload) and the same refusals: never written
//! into a BF1943 game copy (the data registry's copy, `BF1943_XENON`, and the copy the input bundle lies in), never
//! through a link or junction out of the output folder, never over the input, never two entries into one file.
//!
//! Whether a path lies in a folder is decided by name (links followed, case folded) and by file identity (volume
//! and file index) along its folders, so another spelling of the same folder (`\\localhost\C$\...`, `\\?\C:\...`, a
//! junction) is the same folder. Every file is written beside its destination and moved into place, so a hard link
//! already there is replaced, never written through.

use std::collections::BTreeMap;
use std::path::Path;

use bc2_formats::bf1943::{Bundle, Entry, foreign_layout};
use bc2_pyrt::json::{self, Value};

use crate::pyos;
use crate::pyproc::{Fail, Py, PyErr, PyResult, Tool};

/// The group's tool.
pub const TOOL: Tool = Tool {
    name: "fbrb1943",
    script: "bf1943-fbrb-tool\\fbrb1943.py",
    log: Some("fbrb1943"),
    run,
};

const USAGE: &str = "bfbc2 fbrb1943 - read and write BF1943 Xenon FbRB bundles (directory version 2).

Reads a .fbrb bundle; lists or describes its entries, extracts them as files with a manifest, or writes a copy with
entries replaced (bc2_formats::bf1943; the BF1943 tool suite's fbrb1943.py, ported in round BF43-READER-RS).

Layout, as observed in 82 of BF1943's 85 bundles (the reader refuses the other three, whose payload size or entry
layout differs: async/ondemand_awards-00, async/ondemand_sounds-00, build_overlay-00): \"FbRB\", u32 size of the
gzip directory, the gzip directory, then the payload (gzip when the directory's tail flag is 1). The directory is:
u32 version (2), u32 string-table size, the strings, u32 entry count, entries of six u32 (name offset, flags,
payload offset, size, size again, type-name offset), then a flag byte (payload compressed) and u32 payload size.
Entries are contiguous in directory order, without alignment.

replace rewrites only offsets and sizes; with nothing replaced it reproduces the original directory and
(decompressed) payload byte for byte. A compressed bundle's gzip bytes differ, since this encoder is not the one
DICE's tools used; the game reads the decompressed content.

Command line:

  bfbc2 fbrb1943 list <bundle.fbrb> [filter]          entries: size, type, name (filter: part of the name)
  bfbc2 fbrb1943 info <bundle.fbrb>                    counts, sizes, compression
  bfbc2 fbrb1943 extract <bundle.fbrb> <out dir> [filter]
                                                       the entries as files under their names, and
                                                       fbrb.manifest.json (name, type, flags, size, sha256);
                                                       never into the game folder, and never through a link
                                                       or junction to outside <out dir>
  bfbc2 fbrb1943 replace <bundle.fbrb> <out.fbrb> <entry name>=<file> [...]
                                                       a copy with entries replaced (names as listed); never
                                                       written into the game folder or over the input; refused
                                                       when a name to replace is held by two entries (equal, or
                                                       equal but for case), as extract refuses them

The game folders are only read: the data registry's BF1943 copy (BF1943_XENON, else <data root>\\extracted\\bf1943\\
dist\\xenon), and the copy the input bundle lies in (the nearest folder above it holding config.zz,
levels\\levels-common-00.fbrb and a build_overlay-00.fbrb in the game's own layout, which no bundle this tool writes
has). A changed bundle goes elsewhere, for the Xenia kit or a mod folder to use.";

/// The manifest's file name.
const MANIFEST: &str = "fbrb.manifest.json";

fn value_error(msg: impl Into<String>) -> Fail {
    Fail::Err(PyErr::new("ValueError", msg))
}

/// The error of a file the system refused, its words.
fn io_fail(path: &str, e: &std::io::Error) -> Fail {
    match crate::pyproc::os_error(path, e) {
        Fail::Python => Fail::Err(PyErr::new("OSError", format!("{path}: {e}"))),
        f @ Fail::Err(_) => f,
    }
}

/// `os.path.normcase(os.path.abspath(p))`, for comparing names.
fn key(p: &str) -> PyResult<String> {
    Ok(pyos::normcase(&pyos::abspath(p)?))
}

/// Whether the normcased absolute `path` is `folder` or lies in it (`os.path.commonpath([path, folder]) == folder`).
fn under(path: &str, folder: &str) -> bool {
    let f = folder.trim_end_matches('\\');
    path == folder || path == f || path.strip_prefix(f).is_some_and(|r| r.starts_with('\\'))
}

/// `os.path.realpath(path)` normcased: links and junctions followed as far as the path exists, the rest joined as
/// written, case folded (`C:\Game` and `c:\game` are one folder).
fn canonical(path: &str) -> String {
    let Ok(abs) = pyos::abspath(path) else {
        return pyos::normcase(path);
    };
    let mut head = std::path::PathBuf::from(&abs);
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let resolved = loop {
        if let Ok(r) = std::fs::canonicalize(&head) {
            break Some(r);
        }
        match (head.file_name().map(std::ffi::OsStr::to_os_string), head.parent()) {
            (Some(name), Some(parent)) => {
                rest.push(name);
                head = parent.to_path_buf();
            }
            _ => break None,
        }
    };
    let Some(mut out) = resolved else {
        return pyos::normcase(&abs);
    };
    for name in rest.iter().rev() {
        out.push(name);
    }
    let s = out.to_string_lossy().into_owned();
    let s = if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        s.strip_prefix(r"\\?\").map_or_else(|| s.clone(), str::to_owned)
    };
    pyos::normcase(&s)
}

/// (volume serial, file index) of an existing file or folder (links and junctions followed), or None.
#[cfg(windows)]
#[allow(unsafe_code)]
fn identity(path: &str) -> Option<(u64, u64)> {
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
    };
    let f = std::fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(7)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .ok()?;
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // SAFETY: the handle is open for the call (f lives past it); the function fills the structure it is given and
    // returns non-zero only when it did.
    let ok = unsafe { GetFileInformationByHandle(f.as_raw_handle(), info.as_mut_ptr()) };
    if ok == 0 {
        return None;
    }
    // SAFETY: filled by the successful call above.
    let info = unsafe { info.assume_init() };
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    (index != 0).then_some((u64::from(info.dwVolumeSerialNumber), index))
}

/// (device, inode) of an existing file or folder (links followed), or None.
#[cfg(unix)]
fn identity(path: &str) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt as _;
    let m = std::fs::metadata(path).ok()?;
    (m.ino() != 0).then_some((m.dev(), m.ino()))
}

/// Whether `path` is `folder` or lies in it: by name (links followed, case folded), and by file identity along
/// `path`'s resolved folders, so another spelling of the same folder is the same folder.
fn contains(folder: &str, path: &str) -> bool {
    let (rf, rp) = (canonical(folder), canonical(path));
    if under(&rp, &rf) {
        return true;
    }
    let Some(want) = identity(folder) else {
        return false;
    };
    // the resolved path: a junction inside folder leading out of it must not count as in it
    let mut cur = std::path::PathBuf::from(&rp);
    loop {
        if identity(&cur.to_string_lossy()) == Some(want) {
            return true;
        }
        if !cur.pop() {
            return false;
        }
    }
}

/// Whether `a` and `b` name one file: by name (links followed, case folded) or by identity (another spelling, a hard
/// link).
fn same_file(a: &str, b: &str) -> bool {
    if canonical(a) == canonical(b) {
        return true;
    }
    identity(a).is_some_and(|i| Some(i) == identity(b))
}

/// The data registry's BF1943 copy (`bfbc2 bf1943import`'s default source), when it exists.
fn game_folder(py: &mut Py) -> Option<String> {
    let suite = crate::pyproc::suite_root().to_string_lossy().into_owned();
    let g = crate::bf1943src::default_source(&suite, py);
    pyos::isdir(&g).then_some(g)
}

/// Whether `folder` is the root of a BF1943 game copy (`dist\xenon`): `config.zz`, `levels\levels-common-00.fbrb`,
/// and a `build_overlay-00.fbrb` in the game's own layout, which a folder of bundles this tool wrote cannot have.
fn is_game_copy(folder: &Path) -> bool {
    folder.join("config.zz").is_file()
        && folder.join("levels").join("levels-common-00.fbrb").is_file()
        && foreign_layout(&folder.join("build_overlay-00.fbrb"))
}

/// The game copy the input bundle belongs to: the nearest folder above it that is one.
fn own_game_root(bundle: &str) -> Option<String> {
    let c = canonical(bundle);
    let mut folder = Path::new(&c).parent()?.to_path_buf();
    loop {
        if is_game_copy(&folder) {
            return Some(folder.to_string_lossy().into_owned());
        }
        if !folder.pop() {
            return None;
        }
    }
}

/// The game folders the tool only reads: the registry's copy and the input bundle's own.
fn protected(py: &mut Py, bundle: &str) -> Vec<String> {
    game_folder(py).into_iter().chain(own_game_root(bundle)).collect()
}

/// The game folder that holds `path`, if any.
fn in_protected<'a>(game: &'a [String], path: &str) -> Option<&'a str> {
    game.iter().find(|g| contains(g, path)).map(String::as_str)
}

/// `path`, when it resolves (links and junctions followed) inside `out` and outside the game folders.
fn checked(out: &str, path: &str, game: &[String], name: &str) -> PyResult<String> {
    let in_game = in_protected(game, path).is_some();
    if in_game || !contains(out, path) {
        let where_ = if in_game {
            "in the game folder, which the tools only read".to_owned()
        } else {
            format!("outside {out}")
        };
        return Err(value_error(format!(
            "{name} would be written at {}, {where_} (through a link or junction); not written",
            canonical(path)
        )));
    }
    Ok(path.to_owned())
}

/// Where entry `name` goes under `out`; refused when the name would leave it.
fn safe_path(out: &str, name: &str) -> PyResult<String> {
    let slashed = name.replace('\\', "/");
    let parts: Vec<&str> = slashed.split('/').collect();
    let path = pyos::normpath(&pyos::join(out, &parts)?)?;
    let leaves = || value_error(format!("entry name leaves the output folder: {name}"));
    let (Ok(p), Ok(o)) = (key(&path), key(out)) else {
        return Err(leaves());
    };
    if !under(&p, &o) {
        return Err(leaves());
    }
    Ok(path)
}

/// `data` at `dst`: written beside it, then moved into place (an existing `dst` is never opened for writing, so a
/// hard link there loses only its name).
fn write_file(dst: &str, data: &[u8]) -> PyResult<()> {
    bc2_gamefs::atomic::write(Path::new(dst), &[data]).map_err(|e| match e {
        bc2_gamefs::atomic::WriteError::Temp(tmp, e) => io_fail(&tmp.to_string_lossy(), &e),
        bc2_gamefs::atomic::WriteError::Replace(e) => io_fail(dst, &e),
    })
}

/// Where entry `name` is written under `out` (an existing folder), its folders made one at a time: each folder, and
/// then the file, resolved and checked before anything is made in or written through it.
fn extract_target(out: &str, name: &str, game: &[String]) -> PyResult<String> {
    let path = safe_path(out, name)?;
    let rel = pyos::relpath(&pyos::dirname(&path)?, out)?;
    let mut cur = out.to_owned();
    for part in rel.split('\\') {
        if part.is_empty() || part == "." {
            continue;
        }
        cur = checked(out, &pyos::join2(&cur, part)?, game, name)?;
        if !pyos::isdir(&cur) {
            std::fs::create_dir(&cur).map_err(|e| io_fail(&cur, &e))?;
            checked(out, &cur, game, name)?;
        }
    }
    checked(out, &path, game, name)
}

/// The entries extract writes (filtered), refused before anything is written when two would be one file on this
/// system (names equal, or equal but for case), when a file would stand where another entry's folder goes, or when
/// an entry is named as the manifest.
fn extract_plan<'a>(bundle: &'a Bundle, out: &str, flt: &str) -> PyResult<Vec<&'a Entry>> {
    let root = key(out)?;
    let manifest = pyos::join2(&root, MANIFEST)?;
    let mut owner: BTreeMap<String, &str> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut folders: BTreeMap<String, &str> = BTreeMap::new();
    let mut plan = Vec::new();
    for e in &bundle.entries {
        if !e.name.to_lowercase().contains(flt) {
            continue;
        }
        let k = key(&safe_path(out, &e.name)?)?;
        if k == manifest {
            return Err(value_error(format!(
                "entry {} has the manifest's name ({MANIFEST}); nothing was extracted",
                bc2_pyrt::fmt::str_repr(&e.name)
            )));
        }
        if let Some(first) = owner.get(&k) {
            return Err(value_error(format!(
                "entries {} and {} would be one file on this system; nothing was extracted",
                bc2_pyrt::fmt::str_repr(first),
                bc2_pyrt::fmt::str_repr(&e.name)
            )));
        }
        owner.insert(k.clone(), &e.name);
        order.push(k.clone());
        let mut folder = pyos::dirname(&k)?;
        while folder.len() > root.len() {
            folders.entry(folder.clone()).or_insert(&e.name);
            folder = pyos::dirname(&folder)?;
        }
        plan.push(e);
    }
    for k in &order {
        if folders.contains_key(k) || *k == root {
            let first = folders
                .get(k)
                .map_or_else(|| bc2_pyrt::fmt::str_repr("the output"), |n| bc2_pyrt::fmt::str_repr(n));
            return Err(value_error(format!(
                "entry {} would be a file where {first} needs a folder; nothing was extracted",
                bc2_pyrt::fmt::str_repr(owner.get(k).copied().unwrap_or_default())
            )));
        }
    }
    Ok(plan)
}

/// `f'{n:,}'`.
fn commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Python's `f'{s:24s}'`: padded with spaces to `n` characters.
fn pad(s: &str, n: usize) -> String {
    format!("{s}{}", " ".repeat(n.saturating_sub(s.chars().count())))
}

/// The command line: the bundle read whole, then the command.
#[allow(clippy::too_many_lines, reason = "the reference's main(), command by command")]
pub fn run(py: &mut Py, argv: &[String]) -> PyResult<i32> {
    if argv.iter().any(|a| a == "-h" || a == "--help") {
        py.print(USAGE)?;
        return Ok(0);
    }
    let Some(cmd) = argv
        .first()
        .map(String::as_str)
        .filter(|c| matches!(*c, "list" | "info" | "extract" | "replace"))
    else {
        py.print(USAGE)?;
        return Ok(1);
    };
    let Some(path) = argv.get(1) else {
        py.print(USAGE)?;
        return Ok(1);
    };
    if !pyos::isfile(path) {
        return Err(PyErr::file_not_found(path).into());
    }
    let raw = std::fs::read(path).map_err(|e| io_fail(path, &e))?;
    let bundle = Bundle::parse(&raw).map_err(|e| value_error(e.0))?;
    match cmd {
        "list" => {
            let flt = argv.get(2).map_or_else(String::new, |f| f.to_lowercase());
            for e in &bundle.entries {
                if e.name.to_lowercase().contains(&flt) {
                    py.print(&format!("{:10}  {}  {}", e.size, pad(&e.kind, 24), e.name))?;
                }
            }
        }
        "info" => {
            let mut types: Vec<(&str, usize)> = Vec::new();
            for e in &bundle.entries {
                match types.iter_mut().find(|(t, _)| *t == e.kind) {
                    Some((_, n)) => *n += 1,
                    None => types.push((&e.kind, 1)),
                }
            }
            types.sort_by_key(|t| std::cmp::Reverse(t.1));
            py.print(&format!(
                "{}: {} entries, payload {} bytes ({}), file {} bytes",
                pyos::basename(path)?,
                bundle.entries.len(),
                commas(bundle.payload.len() as u64),
                if bundle.compressed { "gzip" } else { "stored" },
                commas(raw.len() as u64)
            ))?;
            for (t, n) in types {
                py.print(&format!("  {n:5}  {t}"))?;
            }
        }
        "extract" => {
            let Some(out) = argv.get(2) else {
                py.print(USAGE)?;
                return Ok(1);
            };
            let flt = argv.get(3).map_or_else(String::new, |f| f.to_lowercase());
            let game = protected(py, path);
            if let Some(g) = in_protected(&game, out) {
                return Err(value_error(format!(
                    "{out} is in the game folder {g}, which the tools only read; extract elsewhere"
                )));
            }
            let plan = extract_plan(&bundle, out, &flt)?; // collisions refused before anything is written
            std::fs::create_dir_all(out).map_err(|e| io_fail(out, &e))?;
            let mut manifest = Vec::new();
            for e in plan {
                let data = bundle.entry_data(e).unwrap_or_default();
                let target = extract_target(out, &e.name, &game)?; // every destination checked before writing
                write_file(&target, data)?;
                manifest.push(Value::dict([
                    ("name", Value::Str(e.name.clone())),
                    ("type", Value::Str(e.kind.clone())),
                    ("flags", Value::Int(i128::from(e.flags))),
                    ("size", Value::Int(data.len() as i128)),
                    ("sha256", Value::Str(pyos::sha256_hex(data))),
                ]));
            }
            let count = manifest.len();
            let text = json::dumps(
                &Value::dict([
                    ("bundle", Value::Str(pyos::abspath(path)?)),
                    ("sha256", Value::Str(pyos::sha256_hex(&raw))),
                    ("entries", Value::List(manifest)),
                ]),
                Some(1),
            );
            let at = checked(out, &pyos::join2(out, MANIFEST)?, &game, MANIFEST)?;
            write_file(&at, text.as_bytes())?; // UTF-8 with \n newlines on every system
            py.print(&format!("extracted {count} entries into {out}"))?;
        }
        "replace" => {
            if argv.len() < 4 {
                py.print(USAGE)?;
                return Ok(1);
            }
            let Some(out) = argv.get(2) else { return Ok(1) };
            if same_file(out, path) {
                return Err(value_error(
                    "the output would overwrite the input bundle; write a copy elsewhere",
                ));
            }
            let game = protected(py, path);
            if let Some(g) = in_protected(&game, out) {
                return Err(value_error(format!(
                    "{out} is in the game folder {g}, which the tools only read; write the bundle elsewhere"
                )));
            }
            let mut replacements: BTreeMap<String, Vec<u8>> = BTreeMap::new();
            for spec in argv.iter().skip(3) {
                let (name, file) = spec.split_once('=').unwrap_or((spec, ""));
                if file.is_empty() {
                    return Err(value_error(format!(
                        "expected <entry name>=<file>, got {}",
                        bc2_pyrt::fmt::str_repr(spec)
                    )));
                }
                let data = std::fs::read(file).map_err(|e| io_fail(file, &e))?;
                replacements.insert(name.to_owned(), data);
            }
            for name in replacements.keys() {
                // extract refuses two entries that would be one file (equal names, or equal but for case): so here
                let same: Vec<String> = bundle
                    .entries
                    .iter()
                    .filter(|e| e.name.to_lowercase() == name.to_lowercase())
                    .map(|e| bc2_pyrt::fmt::str_repr(&e.name))
                    .collect();
                if same.len() > 1 {
                    return Err(value_error(format!(
                        "{} names {} entries of the bundle ({}); which one to replace is not clear, so nothing was \
                         written",
                        bc2_pyrt::fmt::str_repr(name),
                        same.len(),
                        same.join(", ")
                    )));
                }
            }
            let built = bundle.build(&replacements).map_err(|e| value_error(e.0))?;
            write_file(out, &built.bundle)?; // never written through a hard link at out
            py.print(&format!("wrote {out}: {} entries replaced", replacements.len()))?;
        }
        _ => unreachable!(),
    }
    Ok(0)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn number_and_path_helpers() {
        assert_eq!(commas(0), "0");
        assert_eq!(commas(999), "999");
        assert_eq!(commas(1000), "1,000");
        assert_eq!(commas(1_234_567), "1,234,567");
        assert!(under(r"c:\a\b", r"c:\a"));
        assert!(under(r"c:\a", r"c:\a"));
        assert!(!under(r"c:\ab", r"c:\a"));
        assert!(under(r"c:\x", r"c:\"));
        let out = std::env::temp_dir()
            .join("bc2-fbrb1943-safe")
            .to_string_lossy()
            .into_owned();
        assert!(
            safe_path(&out, "a/b.res")
                .unwrap()
                .ends_with(r"bc2-fbrb1943-safe\a\b.res")
        );
        assert!(safe_path(&out, "../x").is_err());
        assert!(safe_path(&out, "a/../../x").is_err());
        // another drive (ntpath.join restarts there); the same drive's "C:" joins as a relative part, as in Python
        assert!(safe_path(&out, "Q:/x").is_err());
    }
}
