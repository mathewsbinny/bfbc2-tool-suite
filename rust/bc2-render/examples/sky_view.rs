//! A level's sky alone (round RX-REND1, spec RNDR-SKY-1 to -4): `Systems/Weather/Shaders/Surface/EnvironmentMain`
//! from the level's own Dx9, Dx10 and Dx11 databases on its dome, its constants and engine textures fed as the PC
//! weather renderer feeds them (`bc2_render::sky::load_view`), one picture per view and API, the APIs compared.
//!
//! `cargo run --release -p bc2-render --example sky_view -- <level> <out folder> [--db <fbrb>] [--api dx9,dx10,dx11]
//! [--size WxH] [--name stem] [--clouds] [--view yaw,pitch ...] [--mesh <mesh>] [--dump <partition>]
//! [--shaders <folder>]`
//!
//! The level is read from its bundles in place as the root's registry stacks them (`--db`: a bundle of rebuilt shader
//! databases found first). Views: yaw in degrees about +y from +z towards +x, pitch up from the horizon; the default
//! three look towards the sun's azimuth (pitch 15), away from it (pitch 15) and up (pitch 70). `--dump` prints a
//! partition's XML (the weather's, to read its fields). `--mesh`: a sky mesh the level places (BF1943's
//! `objects/beach_objects/skydome/skydome_mesh`) drawn about the eye under the sky, with the level's programs.
#![allow(
    clippy::print_stdout,
    clippy::too_many_lines,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    missing_docs
)]

mod common;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use bc2_render::files::{Files, package_stack_for_opfor};
use bc2_render::frame::{Camera, Frame, IDENTITY, Instance, draw_calls_offset};
use bc2_render::qa::{self, Api, Renderer, View};
use bc2_render::sky::{self, SkyView};
use bc2_render::terrain::RawTexture;
use bc2_render::weather::{self, NOON_DIR};

const NEAR: f32 = 0.5;
const FAR: f32 = 4000.0;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let opfor = common::opfor();
    let (lv, out) = (a[1].to_lowercase(), PathBuf::from(&a[2]));
    let opt = |k: &str| a.iter().position(|s| s == k).and_then(|i| a.get(i + 1)).cloned();
    let size: Vec<u32> = opt("--size")
        .unwrap_or_else(|| "640x360".into())
        .split('x')
        .map(|v| v.parse().unwrap())
        .collect();
    let (w, h) = (size[0], size[1]);
    let stem = opt("--name").unwrap_or_else(|| lv.clone());
    let clouds = a.iter().any(|s| s == "--clouds");
    let apis: Vec<Api> = opt("--api")
        .unwrap_or_else(|| "dx9,dx10,dx11".into())
        .split(',')
        .map(|s| Api::parse(s).unwrap())
        .collect();
    std::fs::create_dir_all(&out).ok();
    let mut stack = package_stack_for_opfor(&opfor, &lv).expect("the level is not in the root's registry");
    if let Some(db) = opt("--db") {
        stack.insert(0, PathBuf::from(db));
    }
    let files = Files::bundles(&stack).unwrap();
    if let Some(p) = opt("--dump") {
        let x = qa::settle(&files, || files.read(&format!("{p}.dbx"))).unwrap();
        println!("{}", bc2_formats::dbx::to_xml(&x.expect("not found")).unwrap());
        return;
    }
    // the level partition's name as its bundles hold it
    let partition = qa::settle(&files, || {
        files
            .names()
            .find(|n| n.eq_ignore_ascii_case(&format!("levels/{lv}.dbx")))
            .map(|n| n.trim_end_matches(".dbx").trim_start_matches("levels/").to_owned())
    })
    .unwrap()
    .unwrap_or_else(|| lv.clone());
    let w8 = qa::settle(&files, || weather::of_level(&files, &partition)).unwrap();
    let wx = match w8 {
        Ok(x) => x,
        Err(e) => {
            println!("weather: {e}");
            return;
        }
    };
    println!("weather state {}", wx.state);
    println!(
        "  dome: enabled {:?} blend {:?} panoramic {:?} volumetric {:?} volume {:?}",
        wx.dome.enabled, wx.dome.blend_mode, wx.dome.panoramic, wx.dome.volumetric, wx.dome.volume
    );
    let keys = |f: &weather::Fields| {
        let mut k: Vec<String> = f.iter().map(|(k, v)| format!("{k}={v:?}")).collect();
        k.sort();
        k.join(" ")
    };
    println!("  cloud_volume: {}", keys(&wx.cloud_volume));
    println!("  cloud_panoramic: {}", keys(&wx.cloud_panoramic));
    println!("  sky: {}", keys(&wx.sky));
    println!("  sun: {}", keys(&wx.sun));
    println!("  clouds: {}", keys(&wx.clouds));
    println!("  state: {}", keys(&wx.values));
    let (light, post) = weather::light(&wx, NOON_DIR);
    // the default views: towards the sun's azimuth, away from it, up
    let sun_yaw = NOON_DIR[0].atan2(NOON_DIR[2]).to_degrees();
    let mut views: Vec<(f64, f64)> = a
        .iter()
        .enumerate()
        .filter(|(_, s)| *s == "--view")
        .map(|(i, _)| {
            let v: Vec<f64> = a[i + 1].split(',').map(|x| x.parse().unwrap()).collect();
            (v[0], v[1])
        })
        .collect();
    if views.is_empty() {
        views = vec![
            (f64::from(sun_yaw), 15.0),
            (f64::from(sun_yaw) + 180.0, 15.0),
            (f64::from(sun_yaw), 70.0),
        ];
    }
    let mut raw: HashMap<String, RawTexture> = sky::luts();
    // the scene drew nothing: the unprojected depth is the far plane everywhere (`psUnprojectDepthBuffer` of 1)
    raw.insert(
        bc2_render::water::DEPTH.to_owned(),
        RawTexture {
            width: 1,
            height: 1,
            format: 41,
            texel: 4,
            data: FAR.to_le_bytes().to_vec(),
        },
    );
    let mut report = String::new();
    let mut shots: Vec<(Api, Vec<View>)> = Vec::new();
    for &api in &apis {
        let db_name = api.database(&lv);
        let loaded = qa::settle(&files, || {
            let data = files.read(&db_name)?;
            let db = qa::database(&data, api).ok()?;
            let mut cache = bc2_render::material::TextureFiles::new();
            let view = SkyView {
                near: NEAR,
                far: FAR,
                volume_size: None,
            };
            let p = sky::load_view(&files, &db, &wx, NOON_DIR, clouds, view, &mut cache);
            let m = opt("--mesh").map(|m| bc2_render::material::prepare(&files, &db, &m, "", &mut cache));
            Some((p, m, cache))
        })
        .unwrap();
        let Some((prepared, mesh, cache)) = loaded else {
            println!("{}: no database {db_name}", api.name());
            continue;
        };
        let prepared = match prepared {
            Ok(p) => p,
            Err(e) => {
                println!("{}: sky: {e}", api.name());
                continue;
            }
        };
        let d = &prepared.draws[0];
        println!(
            "{}: program {} textures {:?} notes {:?}",
            api.name(),
            d.program,
            d.textures,
            prepared.notes
        );
        if let Some(dir) = opt("--shaders") {
            std::fs::create_dir_all(&dir).ok();
            let base = format!("{dir}/{stem}_{}_sky_p{}", api.name(), d.program);
            std::fs::write(format!("{base}.vs"), d.vs.as_slice()).unwrap();
            std::fs::write(format!("{base}.ps"), d.ps.as_slice()).unwrap();
        }
        if let Some(m) = &mesh {
            println!(
                "{}: mesh {} draws {} notes {:?}",
                api.name(),
                m.mesh,
                m.draws.len(),
                m.notes
            );
        }
        let mesh = mesh.map(Arc::new);
        let prepared = Arc::new(prepared);
        let mut dev = Renderer::new(api, false).unwrap();
        let mut got = Vec::new();
        for (vi, &(yaw, pitch)) in views.iter().enumerate() {
            let (y, p) = (yaw.to_radians(), pitch.to_radians());
            let eye = [0.0, 50.0, 0.0];
            let dir = [p.cos() * y.sin(), p.sin(), p.cos() * y.cos()];
            let target = [eye[0] + dir[0], eye[1] + dir[1], eye[2] + dir[2]];
            let cam = Camera::look(
                eye,
                target,
                70f64.to_radians(),
                f64::from(NEAR),
                f64::from(FAR),
                f64::from(w) / f64::from(h),
            );
            let mut world = IDENTITY;
            world[3] = eye[0];
            world[7] = eye[1];
            world[11] = eye[2];
            let mut inst = Vec::new();
            if let Some(m) = &mesh {
                inst.push(Instance {
                    prepared: Arc::clone(m),
                    world,
                });
            }
            inst.push(Instance {
                prepared: Arc::clone(&prepared),
                world,
            });
            let frame = Frame {
                width: w,
                height: h,
                clear: [0.0; 4],
                draws: draw_calls_offset(&inst, &light, &cam, [w, h], api.pixel_offset()),
                ..Frame::default()
            };
            let r = dev.render(&frame, &cache, &raw).unwrap();
            let mask = r.mask();
            let nan = r.hdr.iter().filter(|v| !v.is_finite()).count();
            let (rgba, exposure) = bc2_render::tonemap::tonemap(&r.hdr, &mask, &post, qa::BACKGROUND);
            let px = (w * h) as usize;
            let drawn = mask.iter().filter(|&&m| m).count();
            let mean = |row0: usize, row1: usize| {
                let mut s = [0f64; 3];
                let mut n = 0f64;
                for y in row0..row1 {
                    for x in 0..w as usize {
                        let k = (y * w as usize + x) * 4;
                        for c in 0..3 {
                            s[c] += f64::from(rgba[k + c]);
                        }
                        n += 1.0;
                    }
                }
                s.map(|v| (v / n.max(1.0)).round())
            };
            let hh = h as usize;
            let line = format!(
                "{} {} view {vi} (yaw {yaw:.0}, pitch {pitch:.0}): drawn {:.1} %, NaN {nan}, exposure {exposure:.3}, mean rgb top {:?} middle {:?} bottom {:?}",
                stem,
                api.name(),
                100.0 * drawn as f64 / px as f64,
                mean(0, hh / 6),
                mean(hh * 5 / 12, hh * 7 / 12),
                mean(hh * 5 / 6, hh),
            );
            println!("{line}");
            writeln!(report, "{line}").unwrap();
            let png = out.join(format!("{stem}_{}_v{vi}.png", api.name()));
            qa::save_png(&png, w, h, &rgba).unwrap();
            got.push(View {
                name: format!("v{vi}"),
                rgba,
                mask,
                exposure,
                draws: r.draws,
                refused: r.refused,
            });
        }
        shots.push((api, got));
    }
    // the APIs against Dx11
    if let Some((_, base)) = shots.iter().find(|(a, _)| *a == Api::Dx11) {
        for (api, got) in shots.iter().filter(|(a, _)| *a != Api::Dx11) {
            for (x, y) in got.iter().zip(base) {
                let d = qa::compare(x, y, w as usize);
                let line = format!(
                    "{stem} {} vs dx11 {}: mae {:.2} max {} differing {:.4} psnr {:.1} ssim {:.4}",
                    api.name(),
                    x.name,
                    d.mae,
                    d.max,
                    d.differing,
                    d.psnr,
                    d.ssim
                );
                println!("{line}");
                writeln!(report, "{line}").unwrap();
            }
        }
    }
    std::fs::write(out.join(format!("{stem}_sky.txt")), report).unwrap();
}
