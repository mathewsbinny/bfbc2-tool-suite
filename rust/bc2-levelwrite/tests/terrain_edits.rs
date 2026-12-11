//! Round E5 on real data (game tier): the terrain's resources written from strokes, and a sculpted, painted export.
//!
//! - `terrain_resources_written_from_strokes`: on MP_005's and SP_01's terrains, the main height field and the
//!   material map written from their rasters with nothing edited are DICE's bytes; a hill raised and a pit dug (with a
//!   material checkerboard painted) write files that the suite's readers read back (`terrain::parse`,
//!   `MainBlock::decode`, `MaterialMap::decode`) with the tree their heights give, the edited samples over the lower
//!   envelope, the depth map, bounds and names DICE's (`check_heights`, `check_materials`), and every sample and cell
//!   outside the edit unchanged.
//! - `sculpted_export_stages_and_checks`: EX1's canary (Atacama's Rush as Conquest) with a sculpt stroke and a
//!   material stroke in its log (tiles beside the project) is built and checked: `export::check` passes, XVAL-TERR-1
//!   holds for the rest of the terrain bundle and XVAL-TERR-2 for the two rewritten entries, the staged entries are
//!   the strokes' heights and cells; an unedited canary stages the base's terrain bundle byte for byte.
//! - `painted_export_stages_and_checks` (round E5-rest): the same canary with a sculpt, the range widened (500 ->
//!   650 m), a material of the level's grid added, DryGrass painted with that material under it in one stroke, and the
//!   colour / occlusion map shaded: XVAL-TERR-2 and XVAL-TERR-3 pass, the staged height field keeps the sculpted ground
//!   in the wider range, the painted cells draw a DryGrass patch shader, the level bundle holds the shaded map.
//!
//! Reads bfo's game copy (`BFO_ROOT`, or above the suite); writes only into a temporary folder; skipped without a
//! game copy. Nothing here is loaded in game: `spec/transforms/terrain_edit.md` section 5 is the playtest.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::too_many_lines,
    clippy::doc_markdown,
    clippy::many_single_char_names,
    missing_docs
)]

use std::path::PathBuf;

use bc2_formats::terrain;
use bc2_formats::terrain_codec::{MainBlock, MaterialMap};
use bc2_levelwrite::delta::{DirStore, Raster};
use bc2_levelwrite::export::{self, ExportSpec, Game};
use bc2_levelwrite::files::Target;
use bc2_levelwrite::mpconvert::LayerSpec;
use bc2_levelwrite::terrainedit::{check_heights, check_materials, material_raster, write_heights, write_materials};
use bc2_levelwrite::{MapProject, Op, Profile};

/// The game copy (round BFO-DATA7: battlefield-opfor's game with its modules as one flat copy -
/// `bc2_gamefs::game::flat_view` - found as the tools find it: `BFO_ROOT`, or above the suite).
fn game_dir() -> Option<PathBuf> {
    bc2_gamefs::game::test_game_view(std::path::Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// A hill raised (+20 m over a 30 m disc) and a pit dug (-10 m over a 16 m square) on a height raster.
fn sculpt(r: &mut Raster, hf: &terrain::Heightfield) {
    let n = hf.size;
    let per_m = 65535.0 / f64::from(hf.max[1] - hf.min[1]);
    let (cx, cz) = (n / 2 + 40, n / 2 - 30);
    for z in cz - 15..=cz + 15 {
        for x in cx - 15..=cx + 15 {
            let d = f64::from(x as i32 - cx as i32).hypot(f64::from(z as i32 - cz as i32));
            if d <= 15.0 {
                let up = 20.0 * (1.0 - d / 15.0) * per_m;
                r.set(x, z, (f64::from(r.get(x, z)) + up).min(65535.0) as u16);
            }
        }
    }
    for z in n / 2 + 20..n / 2 + 36 {
        for x in n / 2 - 60..n / 2 - 44 {
            r.set(x, z, (f64::from(r.get(x, z)) - 10.0 * per_m).max(0.0) as u16);
        }
    }
}

/// A 4 x 4 m checkerboard of two of the map's materials at its middle.
fn checker(r: &mut Raster, a: u16, b: u16) {
    let w = r.width();
    let c = w / 2;
    let cells = w / 1024 * 4; // cells in 4 m of a 1,024 m terrain; 4 m at 0.5 m / 0.25 m cells either way
    for z in c..c + cells.max(8) {
        for x in c..c + cells.max(8) {
            r.set(x, z, if (x + z) % 2 == 0 { a } else { b });
        }
    }
}

#[test]
#[ignore = "game tier: MP_005's and SP_01's terrains; bc2tools test game runs it"]
// spec: TEDIT-HF-3, TEDIT-MM-1
fn terrain_resources_written_from_strokes() {
    let _gate = crate::gate();
    let Some(dir) = game_dir() else {
        eprintln!("skipped: no game copy");
        return;
    };
    let game = Game::open(&dir).unwrap();
    for (lv, t) in [("mp_005", "mp_005"), ("sp_01", "sp_01")] {
        let hname = format!("terrains/{t}/{t}.heightfield-000.res");
        let mname = format!("terrains/{t}/{t}-materialmap.res");
        let hb = export::base_terrain_file(&game, lv, &hname).unwrap();
        let mb = export::base_terrain_file(&game, lv, &mname).unwrap();
        let hf = terrain::parse(&hb).unwrap();
        let n = hf.size;
        let base = Raster::from_samples(n, n, &hf.raw);
        assert_eq!(
            write_heights(&hb, &base).unwrap(),
            hb,
            "{lv}: nothing edited, DICE's bytes"
        );
        let mut edited = base.clone();
        sculpt(&mut edited, &hf);
        let t0 = std::time::Instant::now();
        let out = write_heights(&hb, &edited).unwrap();
        println!("{lv}: n {n}, written in {:.3} s", t0.elapsed().as_secs_f64());
        assert_eq!(check_heights(&hb, &out), Vec::<String>::new(), "{lv}");
        let back = terrain::parse(&out).unwrap();
        assert_eq!(back.raw, edited.samples(), "{lv}: the stroke's heights");
        let block = MainBlock::decode(&out).unwrap();
        let dice = MainBlock::decode(&hb).unwrap();
        assert_eq!(block.depth, dice.depth, "{lv}: the depth map kept");
        // the envelope only lowered, and only near the edit
        let mut changed = 0;
        for (a, b) in block.envelope.iter().flatten().zip(dice.envelope.iter().flatten()) {
            assert!(a <= b, "{lv}: an envelope vertex raised");
            changed += usize::from(a != b);
        }
        println!(
            "{lv}: {changed} envelope vertices lowered; under share {:.4} (DICE's {:.4})",
            block.under_share(),
            dice.under_share()
        );
        // the material map: a checkerboard of its first two materials
        let m = MaterialMap::decode(&mb).unwrap();
        let cells = material_raster(&m);
        assert_eq!(
            write_materials(&mb, &cells).unwrap(),
            mb,
            "{lv}: nothing painted, DICE's bytes"
        );
        let mut painted = cells.clone();
        checker(&mut painted, 0, 1.min(m.names.len() as u16 - 1));
        let out = write_materials(&mb, &painted).unwrap();
        assert_eq!(check_materials(&mb, &out), Vec::<String>::new(), "{lv}");
        let back = MaterialMap::decode(&out).unwrap();
        let want: Vec<u8> = painted.samples().iter().map(|&v| v as u8).collect();
        assert!(back.cells == want, "{lv}: the painted cells");
        println!("{lv}: material map {} cells, {} names, painted", m.width, m.names.len());
    }
}

#[test]
#[ignore = "game tier: a sculpted export of MP_005 with its path data sampled on the stage (needs bin\\bfbc2.exe and \
            MP_005 prepared for NavKit); bc2tools test game runs it"]
// spec: TEDIT-NAV-1
fn sculpted_path_data_end_to_end() {
    let _gate = crate::gate();
    let Some(dir) = game_dir() else {
        eprintln!("skipped: no game copy");
        return;
    };
    let opfor = dir.parent().unwrap().to_path_buf();
    if !opfor
        .join("work")
        .join("navkit")
        .join("mp_005")
        .join("navkit.json")
        .is_file()
    {
        eprintln!("skipped: MP_005 is not prepared for NavKit");
        return;
    }
    let game = Game::open(&dir).unwrap();
    let tmp = std::env::temp_dir().join(format!("bc2_e5r_path_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let project_file = tmp.join("PathData.mapedit.json");
    let tiles = DirStore::of(&project_file);
    let base = export::level_partition(&game, "mp_005").unwrap();
    let mut p = MapProject::new("E5-rest path data", "mp_005", "levels/MP_005", &base, Profile::Bfbc2);
    let c = export::choose_mode(&game, &p, Profile::Bfbc2, "conquest", None).unwrap();
    p.push(Op::SetMode { to: Box::new(c) }, "target");
    let plain = p.clone();
    let w = bc2_levelwrite::write::LevelWriter::parse(&base).unwrap();
    let hname = export::heightfield_name(&w).unwrap();
    let hb = export::base_terrain_file(&game, "mp_005", &hname).unwrap();
    let hf = terrain::parse(&hb).unwrap();
    let before = Raster::from_samples(hf.size, hf.size, &hf.raw);
    let mut after = before.clone();
    sculpt(&mut after, &hf);
    let dt = bc2_levelwrite::delta::stroke(&before, &after, &tiles).unwrap();
    p.push(
        Op::Stroke {
            target: Target::Terrain { file: hname.clone() },
            size: [hf.size, hf.size],
            tiles: dt,
            also: Vec::new(),
        },
        "Raise",
    );
    p.save(&project_file).unwrap();
    let spec = ExportSpec {
        format: export::FORMAT.into(),
        version: export::VERSION,
        level: "MAPEDIT_E5R_PATH".into(),
        folder: String::new(),
        title: "E5-rest path data".into(),
        mode: "Conquest".into(),
        layer: LayerSpec {
            donor: p.mode().unwrap().donor.clone(),
            bases: Vec::new(),
            flags: Vec::new(),
            combat_area: String::new(),
        },
        profile: Profile::Bfbc2,
        identity: None,
        path_data: true,
    };
    let stage = tmp.join("stage");
    let t = std::time::Instant::now();
    let rec = export::build(&game, &p, &project_file.display().to_string(), &spec, &stage).unwrap();
    println!("built with its path data in {:.1} s", t.elapsed().as_secs_f64());
    let pd = rec.path_data.as_ref().unwrap();
    println!("path data: {} ({} files)", pd.source, pd.files.len());
    for f in &pd.files {
        println!("  {} {} bytes", f.path, f.size);
    }
    assert!(pd.source.contains("offline sampler on the stage"), "{}", pd.source);
    let r = export::check(&game, &stage).unwrap();
    for (ok, l) in r
        .checks
        .iter()
        .filter(|c| c.1.contains("path data") || c.1.starts_with("terrain"))
    {
        println!("{} {l}", if *ok { "ok    " } else { "FAILED" });
    }
    // the same Conquest layer without the sculpt, its path data the base's samples built: what fails there is the
    // layer's, not the sculpt's
    let plain_stage = tmp.join("plain");
    let t = std::time::Instant::now();
    let plain_spec = ExportSpec {
        level: "MAPEDIT_E5R_PLAIN".into(),
        ..spec.clone()
    };
    let prec = export::build(&game, &plain, "plain", &plain_spec, &plain_stage).unwrap();
    println!(
        "unsculpted: built in {:.1} s, path data {}",
        t.elapsed().as_secs_f64(),
        prec.path_data.as_ref().map_or("none", |d| d.source.as_str())
    );
    let pr = export::check(&game, &plain_stage).unwrap();
    let failed =
        |r: &export::CheckReport| -> Vec<String> { r.lines().filter(|l| !l.1).map(|l| l.0.to_owned()).collect() };
    for (ok, l) in pr.checks.iter().filter(|c| !c.0) {
        println!("unsculpted: {} {l}", if *ok { "ok    " } else { "FAILED" });
    }
    let (sculpted, unsculpted) = (failed(&r), failed(&pr));
    println!("failed rules: sculpted {sculpted:?}, unsculpted {unsculpted:?}");
    assert!(
        sculpted.iter().all(|c| unsculpted.contains(c)),
        "the sculpt fails a rule the layer passes without it: {:#?}",
        r.checks.iter().filter(|c| !c.0).collect::<Vec<_>>()
    );
    assert!(
        r.checks
            .iter()
            .filter(|c| c.1.contains("pathdata.hpd: the path data recorded"))
            .all(|c| c.0),
        "the staged path data reads"
    );
    let _ = std::fs::remove_dir_all(&tmp);
    // the stage sampler's tree (about 1 GB, plain folders the sampler made)
    let _ = std::fs::remove_dir_all(bc2_levelwrite::pathdata::stage_tree(&opfor, "MAPEDIT_E5R_PATH"));
}
