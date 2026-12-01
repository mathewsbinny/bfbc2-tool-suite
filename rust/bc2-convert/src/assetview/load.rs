//! Reading an asset for the viewer: from the game copy by name ([`from_index`], the mesh viewer's index: the first
//! stock bundle holding it, and every level's Dx9 shader database for the vertex layouts), or from a file
//! ([`from_file`]: a modder's own, a converted one, or an Xbox 360 source), with what its panels need beside it (a
//! mesh's vertex layouts and mesh set).

use std::path::Path;

use super::{AssetKind, Origin, Source};
use crate::meshview::{Index, clean};

/// The game copy's entry an asset name names: as given, a mesh's LOD 0 (its mesh set is read beside it), or with `.res` / `.dbx`.
#[must_use]
pub fn resolve(ix: &Index, name: &str) -> Option<String> {
    let n = name.trim().replace('\\', "/");
    let base = clean(&n);
    [
        n.clone(),
        format!("{base}_lod0_data.res"),
        format!("{n}.res"),
        format!("{n}.dbx"),
    ]
    .into_iter()
    .find(|c| ix.locate(c).is_some())
}

/// A mesh's base name and level of detail from its `MeshData` name (`<mesh>_lod<N>_data.res`).
#[must_use]
pub fn mesh_base(name: &str) -> (String, usize) {
    let lod = super::geometry::lod_of_name(name).unwrap_or(0);
    (clean(name), lod)
}

fn part_names(src: &Source) -> Vec<String> {
    let big = src.platform == super::Platform::Xbox;
    bc2_formats::meshdata::parse_mesh(&src.bytes, big).map_or_default(|m| {
        m.parts
            .iter()
            .map(|p| p.name.iter().map(|&c| char::from(c)).collect())
            .collect()
    })
}

/// An asset of the game copy by name.
///
/// # Errors
/// No stock bundle holds it, or its bundle does not read.
pub fn from_index(ix: &Index, name: &str) -> Result<Source, String> {
    let entry = resolve(ix, name).ok_or_else(|| {
        format!(
            "{name}: not in the game copy's bundles (the index covers the stock game; `bfbc2 meshview find <text>` \
             lists mesh names)"
        )
    })?;
    let spelled = ix.locate(&entry).map_or_else(|| entry.clone(), |(_, n)| n.to_owned());
    let bytes = ix
        .read(&entry)
        .ok_or_else(|| format!("{spelled}: its bundle does not read"))?;
    let mut src = Source::from_bytes(&spelled, Origin::GameCopy, bytes);
    if src.kind == AssetKind::Mesh {
        let (base, lod) = mesh_base(&spelled);
        for part in part_names(&src) {
            if let Some(rec) = ix.layout(&format!("{base}_lod{lod}/{part}/standard")) {
                src.layouts.push((part.to_lowercase(), rec.to_vec()));
            }
        }
        if src.layouts.is_empty() {
            src.notes
                .push("no vertex layout for its parts in any level's shader database".into());
        }
        src.companion = ix.read(&format!("{base}.res"));
        if src.companion.is_none() {
            src.notes
                .push(format!("{base}.res (its mesh set) is not in the game copy"));
        }
    }
    Ok(src)
}

/// The vertex layouts a shader database file names for a mesh's parts (SHDB-LAY-1; PC or Xbox 360), each part's
/// `standard` technique preferred, then its level of detail's.
#[must_use]
pub fn layouts_from_database(db: &[u8], parts: &[String], lod: Option<usize>) -> Vec<(String, Vec<u8>)> {
    let all = crate::meshconv::console_layouts(db);
    let mut out = Vec::new();
    for part in parts {
        let p = part.to_lowercase();
        let lod_tag = lod.map(|l| format!("_lod{l}/"));
        let named = |k: &[u8]| -> Option<String> {
            let k = String::from_utf8_lossy(k).into_owned();
            k.contains(&format!("/{p}/")).then_some(k)
        };
        let mut best: Option<(u8, &Vec<u8>)> = None;
        for (k, rec) in &all {
            let Some(k) = named(k) else { continue };
            let score = u8::from(k.ends_with("/standard")) * 2
                + u8::from(lod_tag.as_ref().is_some_and(|t| k.contains(t.as_str())));
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, rec));
            }
        }
        if let Some((_, rec)) = best {
            out.push((p, rec.clone()));
        }
    }
    out
}

/// An asset from a file. A mesh's mesh set is read from `<mesh>.res` beside it when there is one, and its vertex
/// layouts from `database` (a level's shader database file) when given.
///
/// # Errors
/// The file does not read, or is empty.
pub fn from_file(path: &Path, database: Option<&Path>) -> Result<Source, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: cannot be read ({e})", path.display()))?;
    if bytes.is_empty() {
        return Err(format!("{}: the file is empty", path.display()));
    }
    let name = path.to_string_lossy().replace('\\', "/");
    let mut src = Source::from_bytes(&name, Origin::File(path.to_path_buf()), bytes);
    if src.kind == AssetKind::Mesh {
        let file = path.file_name().map_or_default(|f| f.to_string_lossy().into_owned());
        let (base, lod) = mesh_base(&file);
        let set = path.with_file_name(format!("{}.res", base.rsplit('/').next().unwrap_or(&base)));
        if set != path && set.is_file() {
            src.companion = std::fs::read(&set).ok();
        }
        match database {
            Some(db) => {
                let d = std::fs::read(db).map_err(|e| format!("{}: cannot be read ({e})", db.display()))?;
                let d = super::unwrap_res(&d);
                let has_lod = super::geometry::lod_of_name(&file).map(|_| lod);
                src.layouts = layouts_from_database(d, &part_names(&src), has_lod);
                if src.layouts.is_empty() {
                    src.notes.push(format!(
                        "{}: names no vertex layout for this mesh's parts",
                        db.display()
                    ));
                }
            }
            None => src.notes.push(
                "a loose mesh file: its vertex layouts are in its level's shader database (give it to check them)"
                    .into(),
            ),
        }
    }
    Ok(src)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;
    use crate::assetview::geometry::tests::{layout, mesh};
    use crate::assetview::{PanelId, State, report};

    #[test]
    fn a_loose_mesh_takes_its_set_and_database_from_beside_it() {
        let dir = std::env::temp_dir().join(format!("bc2_assetview_load_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let f = dir.join("crate_lod0_data.res");
        std::fs::write(&f, mesh(16, &p, &[[0, 1, 2]], false)).unwrap();
        // a database with one mesh part name and its layout record (name, NUL, GUID; elsewhere GUID + body)
        let guid = [7u8; 16];
        let mut db = b"\0\0\0\0objects/crate_lod0/body/standard\0".to_vec();
        db.extend(guid);
        db.extend([0u8; 32]);
        db.extend(guid);
        db.extend(layout(16));
        let dbf = dir.join("level.shaderdb");
        std::fs::write(&dbf, &db).unwrap();
        let s = from_file(&f, Some(&dbf)).unwrap();
        assert_eq!(s.kind, AssetKind::Mesh);
        assert_eq!(s.layouts.len(), 1, "{:?}", s.notes);
        let r = report(PanelId::Geometry, &s, None);
        assert_eq!(r.check("P1-STRIDE-DICE").unwrap().state, State::Pass);
        assert_eq!(r.check("P1-SET").unwrap().state, State::NotRun);
        // errors in words
        assert!(
            from_file(&dir.join("missing.res"), None)
                .unwrap_err()
                .contains("cannot be read")
        );
        std::fs::write(dir.join("empty.res"), b"").unwrap();
        assert!(from_file(&dir.join("empty.res"), None).unwrap_err().contains("empty"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
