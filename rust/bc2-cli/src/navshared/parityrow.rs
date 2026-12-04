//! `navparity.run_level(root, lv, candidate)`'s row without its log line (round OR16's
//! `bc2_navbuild::navparity::level_row` with the row's first keys), shared by `bfbc2 navparity run` (navtools) and the
//! harness's parity test (round PX1). `Fail::Python` where the Python decides: no DICE file, a converted partition or
//! terrain that does not read, a mesh or value the core refuses.

use bc2_navbuild::pyjson::Value as NValue;

use crate::pyos;
use crate::pyproc::{Fail, PyResult};

/// `navparity.LEVELS`: NavKit's 13 campaign levels.
pub const LEVELS: [&str; 13] = [
    "sp_01", "sp_02", "sp_03", "sp_04", "sp_003_b", "sp_004_b", "sp_005", "sp_005_b", "sp_006", "sp_007", "sp_008",
    "sp_008_b", "sp_009",
];
/// `navparity.ONSLAUGHT`: the Onslaught maps with DICE path data.
pub const ONSLAUGHT: [&str; 2] = ["ons_mp_002", "ons_mp_004"];

/// `navparity.level_xml(root, lv)`: the converted level partition (`None`: the Python raises its error).
pub fn level_xml(root: &str, lv: &str) -> PyResult<Option<String>> {
    let want = format!("{lv}.xml");
    for sub in ["dist", "pkg"] {
        let d = pyos::join(&bc2_navbuild::inputs::work_of(&root), &["levels", lv, sub, "levels"])?;
        let Ok(names) = pyos::listdir(&d) else {
            continue;
        };
        for f in names {
            if f.to_lowercase() == want {
                return Ok(Some(pyos::join2(&d, &f)?));
            }
        }
    }
    Ok(None)
}

/// `navparity.terrain_bounds(root, lv)`: (minX, minZ, maxX, maxZ) of the level's height field, or None; `Err`: a
/// height field that does not read (the Python raises).
pub fn terrain_bounds(root: &str, lv: &str) -> PyResult<Option<[f64; 4]>> {
    let d = pyos::join(&bc2_navbuild::inputs::work_of(&root), &["levels", lv, "terrain"])?;
    for (r, _dirs, files) in pyos::walk(&d)? {
        for f in files {
            if f.to_lowercase().ends_with(".heightfield-000.res") {
                let data = pyos::read(&pyos::join2(&r, &f)?)?;
                let hf = bc2_formats::terrain::parse(&data).map_err(|_| Fail::Python)?;
                return Ok(Some([
                    f64::from(hf.min[0]),
                    f64::from(hf.min[2]),
                    f64::from(hf.max[0]),
                    f64::from(hf.max[2]),
                ]));
            }
        }
    }
    Ok(None)
}

/// `navparity.pathdata_of(root, lv)`: the infantry path data installed in the game copy.
pub fn pathdata_of(root: &str, lv: &str) -> PyResult<String> {
    pyos::join(
        &bc2_navbuild::inputs::game_of(&root),
        &[
            "Output",
            "win32",
            "ai",
            "levels",
            lv,
            "infantry",
            "pathdata.hpd",
        ],
    )
}

/// `navparity.reference_of(root, lv)`: DICE's path data of the level (the earliest kept original), or None.
pub fn reference_of(root: &str, lv: &str) -> PyResult<Option<String>> {
    crate::navshared::original_file(&pathdata_of(root, lv)?)
}

/// The row of `navparity.run_level(root, lv, candidate)`: `level`, `candidate`, `candidate_sha1`, `reference_clip`,
/// then `level_row`'s measures.
pub fn row(root: &str, lv: &str, candidate: &str) -> PyResult<Vec<(String, NValue)>> {
    use bc2_navbuild::navparity;
    let reference = reference_of(root, lv)?.ok_or(Fail::Python)?;
    let xml = level_xml(root, lv)?.ok_or(Fail::Python)?;
    let clip = terrain_bounds(root, lv)?;
    let samples = [format!("{lv}_navkit.bin"), format!("{lv}_full.bin")]
        .iter()
        .map(|n| pyos::join(&bc2_navbuild::inputs::work_of(&root), &["navsample", n]))
        .collect::<PyResult<Vec<String>>>()?
        .into_iter()
        .find(|p| pyos::isfile(p));
    let samples = match samples {
        Some(p) => Some(
            bc2_navbuild::walk::Samples::load(std::path::Path::new(&p))
                .map_err(|_| Fail::Python)?
                .0,
        ),
        None => None,
    };
    let (rb, cb) = (pyos::read(&reference)?, pyos::read(candidate)?);
    let rf = bc2_formats::hpd::parse(&rb).map_err(|_| Fail::Python)?;
    let cf = bc2_formats::hpd::parse(&cb).map_err(|_| Fail::Python)?;
    let points = navparity::order_points(&navparity::universal_text(&pyos::read(&xml)?)).ok_or(Fail::Python)?;
    let measured = navparity::level_row(&navparity::LevelInputs {
        reference: &rf,
        candidate: &cf,
        points: &points,
        clip,
        samples: samples.as_ref(),
    })
    .ok_or(Fail::Python)?;
    let mut row: Vec<(String, NValue)> = vec![
        ("level".to_owned(), NValue::Str(lv.to_owned())),
        ("candidate".to_owned(), NValue::Str(candidate.to_owned())),
        ("candidate_sha1".to_owned(), NValue::Str(pyos::sha1_hex(&cb))),
        (
            "reference_clip".to_owned(),
            clip.map_or(NValue::Null, |c| NValue::floats(&c)),
        ),
    ];
    row.extend(measured);
    Ok(row)
}
