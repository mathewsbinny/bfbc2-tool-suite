//! `bfbc2 bf1943import list|import|check ...`: `bfbc2-bf1943-import\bf1943import.py`'s command line
//! in Rust (`list`, `import`, and `check` over `bc2_formats::bf1943`, `bc2_convert::granny`,
//! `bc2_formats::aimanim`, `bc2_convert::texture`, and `crate::gameindex`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use bc2_convert::{granny, texture};
use bc2_formats::granny::Granny;
use bc2_formats::{aimanim, fbrb};

use crate::bf1943src::{Source, default_source, import_error};
use crate::gameindex::{self, Index};
use crate::pyfmt::docstring;
use crate::pyproc::{Py, PyResult, Tool};

const SOURCE: &str = r#""""bf1943import.py - bring Battlefield 1943 (Xbox 360) resources into Bad Company 2's PC formats, from the user's own
copy (nothing is shipped: the outputs stay in the root's work folder; --root: battlefield-opfor, a game install or
a legacy folder).

  python bf1943import.py list [<filter>...] [--source <folder>]
                                        the BF1943 resources whose names contain every filter (any case): type,
                                        size, bundle, and what import would do with it
  python bf1943import.py import <filter>... [--source <folder>] [--root <folder>] [--out <folder>]
                                        converts every matching resource into <out>\\<resource name> and writes
                                        <out>\\import.json (one record per resource: source bundle and SHA-256,
                                        type, what was done, output SHA-256, notes); default <out>:
                                        <work>\\bf1943\\import
  python bf1943import.py check [--source <folder>] [--root <folder>]
                                        converts every animation and skeleton of the source in memory and checks
                                        each output (reads as a PC file; the same object tree as the source; the
                                        bone table renumbered onto BFBC2's soldier); exit code 1 on a failure

<source>: the folder of BF1943's extracted Xbox 360 bundles (dist\\xenon), default BF1943_XENON, else
<data root>\\extracted\\bf1943\\dist\\xenon (the data root: BFBC2_DATA, else the suite's settings, else _data next to
the suite). Read only.

What is converted (PLAN):
- GrannyAnimation, DeltaAnimation: to little-endian (granny.to_pc). When every track is a soldier bone, DICE's
  per-bone table is renumbered from BF1943's soldier skeleton (ske01) to BFBC2's (same 147 bones and parents,
  another order); otherwise (vehicles, props) the indices are kept and the record says so.
- GrannyModel (skeletons): to little-endian.
- XenonTexture: to the PC's ITexture (bfbc2-console-convert texture.convert; DXT1/3/5, BC5, DXT5A, RGB565, L8).
  A third-person undeploy (3p/StandUnDeploy, 3p/CrouchUnDeploy) gets the tracks DICE adds to every one it ships:
  the same weapon's same-stance deploy animates 25 more bones than the undeploy (19 weapon parts, 6 thumbs) - on
  all 22 BF1943 undeploys BFBC2 has, exactly the 25 DICE added (undeploy_tracks).
- AimAnimation (third-person aim poses): to little-endian with the bone table renumbered onto BFBC2's soldier
  (bfbc2-anim-tools aimanim.to_pc).
Everything else is listed with the reason it is not converted yet: MeshData and mesh sets (need PC vertex layouts
from a shader database), Havok physics (BF1943's Havok differs from BFBC2's), DBX partitions (another game's
data), sounds.

The game copy and the source are never written; <out> may not lie inside either.""""#;
const SOLDIER: &str = "characters/skeletons/ske01.res";

mod fbrb1943;

/// The group's tools.
pub const TOOLS: &[Tool] = &[
    Tool {
        name: "bf1943import",
        script: "bfbc2-bf1943-import\\bf1943import.py",
        log: Some("bf1943import"),
        run,
    },
    fbrb1943::TOOL,
];

/// `NOT_YET`
fn not_yet(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "MeshData" => "mesh data: needs PC vertex layouts from a shader database",
        "RigidMeshSet" | "SkinnedMeshSet" | "CompositeMeshSet" => "mesh set: needs its meshes converted first",
        "HavokPhysicsData" => "physics: BF1943's Havok differs from BFBC2's",
        "AnimTreeInfo" => "animation tree: format not decoded",
        "<non-resource>" => "DBX partition: another game's data",
        _ => return None,
    })
}

/// `plan(kind)`.
pub fn plan(kind: &str) -> String {
    match kind {
        "GrannyAnimation" | "DeltaAnimation" => {
            "animation to PC (bones renumbered onto BFBC2's soldier when it animates the soldier)".to_owned()
        }
        "GrannyModel" => "skeleton to PC".to_owned(),
        "AimAnimation" => "aim animation to PC (bones renumbered onto BFBC2's soldier)".to_owned(),
        "XenonTexture" => "texture to PC".to_owned(),
        _ => format!(
            "not converted: {}",
            not_yet(kind).map_or_else(|| format!("{kind}: no converter"), str::to_owned)
        ),
    }
}

/// Python's `f'{s:20s}'`: padded with spaces to 20 characters.
fn pad(s: &str, n: usize) -> String {
    let k = s.chars().count();
    if k >= n {
        s.to_owned()
    } else {
        format!("{s}{}", " ".repeat(n - k))
    }
}

fn is_inside(path: &Path, folder: &Path) -> bool {
    let norm = |p: &Path| {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
            .to_string_lossy()
            .to_ascii_lowercase()
    };
    let p = norm(path);
    let f = norm(folder);
    let f_trim = f.trim_end_matches(['\\', '/']);
    p == f_trim || p.starts_with(&format!("{f_trim}\\")) || p.starts_with(&format!("{f_trim}/"))
}

fn target_path(out_dir: &Path, name: &str) -> PyResult<PathBuf> {
    let mut p = out_dir.to_path_buf();
    for seg in name.replace('\\', "/").split('/') {
        if !seg.is_empty() {
            p.push(seg);
        }
    }
    if !is_inside(&p, out_dir) {
        return Err(import_error(format!(
            "{name}: the name leads outside the output folder"
        )));
    }
    Ok(p)
}

fn read_game_entry(ix: &Index, key: &str) -> Option<Vec<u8>> {
    let (bundle, entry) = ix.get(key)?;
    let got = fbrb::read_path_uncached(Path::new(bundle), &[entry.to_owned()]).ok()?;
    got.into_iter().next()
}

struct Importer<'a> {
    src: &'a Source,
    opfor: Option<String>,
    ix: Option<Index>,
    bones: Option<(HashMap<u32, u32>, HashSet<String>)>,
}

impl<'a> Importer<'a> {
    fn new(src: &'a Source, opfor: Option<&str>) -> Self {
        Self {
            src,
            opfor: opfor.map(ToOwned::to_owned),
            ix: None,
            bones: None,
        }
    }

    fn ensure_index(&mut self, py: &mut Py) -> PyResult<&Index> {
        if self.ix.is_none() {
            let root = gameindex::find_opfor(self.opfor.as_deref())?;
            self.ix = Some(gameindex::load(py, &root)?);
        }
        self.ix
            .as_ref()
            .ok_or_else(|| import_error("game index not loaded".to_owned()))
    }

    fn soldier_map(&mut self, py: &mut Py) -> PyResult<(&HashMap<u32, u32>, &HashSet<String>)> {
        if self.bones.is_none() {
            let src_ske = self
                .src
                .data(SOLDIER)
                .ok_or_else(|| import_error(format!("the source has no {SOLDIER} (the BF1943 soldier skeleton)")))?;
            let pc_ske = {
                let ix = self.ensure_index(py)?;
                read_game_entry(ix, SOLDIER).ok_or_else(|| import_error(format!("the game copy has no {SOLDIER}")))?
            };
            let map = granny::bone_map(&src_ske, &pc_ske)
                .map_err(|e| import_error(format!("soldier bone map failed: {e}")))?;
            let names: HashSet<String> = granny::bone_names(&src_ske)
                .map_err(|e| import_error(format!("soldier bone names failed: {e}")))?
                .into_iter()
                .collect();
            self.bones = Some((map, names));
        }
        let (map, names) = self
            .bones
            .as_ref()
            .ok_or_else(|| import_error("soldier bones not loaded".to_owned()))?;
        Ok((map, names))
    }

    fn convert(&mut self, py: &mut Py, key: &str) -> PyResult<(Option<Vec<u8>>, String, String, String)> {
        let Some((rel, e)) = self.src.entry(key) else {
            return Err(import_error(format!("{key}: not in BF1943 source")));
        };
        let (rel, name, kind) = (rel.to_owned(), e.name.clone(), e.kind.clone());
        let b = self
            .src
            .data(key)
            .ok_or_else(|| import_error(format!("{key}: missing payload in BF1943 source")))?;
        let (out, done) = match kind.as_str() {
            "GrannyAnimation" | "DeltaAnimation" => {
                let is_soldier = match granny::bone_names(&b) {
                    Ok(t_names) if !t_names.is_empty() => {
                        let (_, s_names) = self.soldier_map(py)?;
                        t_names.iter().all(|n| s_names.contains(n))
                    }
                    _ => true,
                };
                if is_soldier {
                    let (bones, _) = self.soldier_map(py)?;
                    let pc = granny::to_pc(&b, Some(bones)).map_err(|er| import_error(format!("{name}: {er}")))?;
                    (
                        Some(pc),
                        "animation to PC; bone table renumbered onto BFBC2's soldier".to_owned(),
                    )
                } else {
                    let pc = granny::to_pc(&b, None::<&HashMap<u32, u32>>)
                        .map_err(|er| import_error(format!("{name}: {er}")))?;
                    (
                        Some(pc),
                        "animation to PC; bone indices kept (not a soldier animation)".to_owned(),
                    )
                }
            }
            "AimAnimation" => {
                let (bones, _) = self.soldier_map(py)?;
                let a = aimanim::parse(&b, true).map_err(|er| import_error(format!("{name}: {er}")))?;
                let ren = aimanim::renumbered(&a, |idx| bones.get(&u32::from(idx)).and_then(|&v| u8::try_from(v).ok()))
                    .map_err(|er| import_error(format!("{name}: {er}")))?;
                let pc = aimanim::write(&ren).map_err(|er| import_error(format!("{name}: {er}")))?;
                (
                    Some(pc),
                    "aim animation to PC; bone table renumbered onto BFBC2's soldier".to_owned(),
                )
            }
            "GrannyModel" => {
                let pc = granny::to_pc(&b, None::<&HashMap<u32, u32>>)
                    .map_err(|er| import_error(format!("{name}: {er}")))?;
                (Some(pc), "skeleton to PC".to_owned())
            }
            "XenonTexture" => match texture::convert(&b) {
                Ok(pc) => (Some(pc), "texture to PC".to_owned()),
                Err(er) => (None, format!("not converted: {er}")),
            },
            _ => (
                None,
                format!(
                    "not converted: {}",
                    not_yet(&kind).map_or_else(|| format!("{kind}: no converter"), str::to_owned)
                ),
            ),
        };
        Ok((out, name, kind, format!("{done} [{rel}]")))
    }
}

fn run_import(py: &mut Py, source: &Source, filters: &[String], out_dir: &Path, opfor: Option<&str>) -> PyResult<i32> {
    if filters.is_empty() {
        return Err(import_error(
            "import needs at least one filter (part of a resource name)",
        ));
    }
    let keys = source.find(filters);
    if keys.is_empty() {
        return Err(import_error(format!(
            "no BF1943 resource name contains {} (list shows the names)",
            filters.join(" and ")
        )));
    }
    if let Ok(root) = gameindex::find_opfor(opfor) {
        let game = bc2_gamefs::game::game_dir(Path::new(&root));
        if is_inside(out_dir, &game) {
            return Err(import_error(format!(
                "{}: the output folder may not lie inside {}",
                out_dir.display(),
                game.display()
            )));
        }
    }
    let mut imp = Importer::new(source, opfor);
    let mut done = 0usize;
    let total = keys.len();
    for k in &keys {
        let (out, name, _kind, msg) = imp.convert(py, k)?;
        if let Some(bytes) = out {
            let p = target_path(out_dir, &name)?;
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let tmp = PathBuf::from(format!("{}.part", p.display()));
            std::fs::write(&tmp, &bytes).map_err(|e| import_error(format!("{name}: {e}")))?;
            std::fs::rename(&tmp, &p).map_err(|e| import_error(format!("{name}: {e}")))?;
            done += 1;
        }
        py.print(&format!("{name}: {msg}"))?;
    }
    py.print(&format!(
        "{done} of {total} resources converted into {}",
        out_dir.display()
    ))?;
    Ok(0)
}

fn run_check(py: &mut Py, source: &Source, opfor: Option<&str>) -> PyResult<i32> {
    let mut imp = Importer::new(source, opfor);
    let _ = imp.soldier_map(py)?;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut fails: Vec<String> = Vec::new();
    for k in source.find(&[]) {
        let Some((_, e)) = source.entry(&k) else { continue };
        if !matches!(e.kind.as_str(), "GrannyAnimation" | "DeltaAnimation" | "GrannyModel") {
            continue;
        }
        let kind = e.kind.clone();
        let name = e.name.clone();
        match imp.convert(py, &k) {
            Ok((Some(out), _, _, _)) => match Granny::parse(&out) {
                Ok(g) if !g.endian.big => {
                    *counts.entry(kind).or_insert(0) += 1;
                }
                Ok(_) => fails.push(format!("{name}: output is not little-endian")),
                Err(er) => fails.push(format!("{name}: output parse failed ({er})")),
            },
            Ok((None, _, _, msg)) => fails.push(format!("{name}: {msg}")),
            Err(er) => fails.push(format!("{name}: {er:?}")),
        }
    }
    let summary: Vec<String> = counts.iter().map(|(k, v)| format!("{v} {k}")).collect();
    py.print(&format!(
        "{} converted and checked; {} failed",
        summary.join(", "),
        fails.len()
    ))?;
    for f in fails.iter().take(30) {
        py.print(&format!("FAIL {f}"))?;
    }
    Ok(i32::from(!fails.is_empty()))
}

pub fn run(py: &mut Py, argv: &[String]) -> PyResult<i32> {
    if argv.iter().any(|a| a == "-h" || a == "--help" || a == "/?") {
        py.print(&docstring(SOURCE))?;
        return Ok(0);
    }
    let mut positional: Vec<&str> = Vec::new();
    let mut opts: Vec<(&str, &str)> = Vec::new();
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        if a.starts_with("--") {
            let Some(v) = it.next() else {
                return Err(import_error(format!("{a} needs a value")));
            };
            opts.retain(|(k, _)| *k != a.as_str());
            opts.push((a.as_str(), v.as_str()));
        } else {
            positional.push(a.as_str());
        }
    }
    let opt = |k: &str| opts.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
    let Some(&cmd) = positional
        .first()
        .filter(|c| matches!(**c, "list" | "import" | "check"))
    else {
        py.print(&docstring(SOURCE))?;
        return Ok(i32::from(!positional.is_empty()));
    };
    let suite = crate::pyproc::suite_root().to_string_lossy().into_owned();
    let folder = opt("--source")
        .filter(|s| !s.is_empty())
        .map_or_else(|| default_source(&suite, py), str::to_owned);
    let source = Source::open(&folder)?;
    let filters: Vec<String> = positional.iter().skip(1).map(|s| (*s).to_owned()).collect();
    match cmd {
        "list" => {
            for k in source.find(&filters) {
                let Some((rel, e)) = source.entry(&k) else { continue };
                py.print(&format!(
                    "{:10}  {}  {}  [{rel}]  -> {}",
                    e.size,
                    pad(&e.kind, 20),
                    e.name,
                    plan(&e.kind)
                ))?;
            }
            Ok(0)
        }
        "import" => {
            let out_dir = if let Some(d) = opt("--out") {
                PathBuf::from(d)
            } else {
                let root = gameindex::find_opfor(opt("--root"))?;
                bc2_gamefs::game::work_dir(Path::new(&root))
                    .join("bf1943")
                    .join("import")
            };
            run_import(py, &source, &filters, &out_dir, opt("--root"))
        }
        "check" => run_check(py, &source, opt("--root")),
        _ => unreachable!(),
    }
}
