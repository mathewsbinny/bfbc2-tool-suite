//! Round RQ-DX9: the Direct3D 9Ex backend against the Direct3D 11 one.
//!
//! - `synthetic_draws_match_dx11` (quick tier, no game data): one HLSL program compiled for `vs_3_0` / `ps_3_0` and
//!   for `vs_4_0` / `ps_4_0`, its constants laid out by name from each shader's own reflection (the Dx9 constant table,
//!   the DXBC `RDEF`), drawn on both devices: the same pixels covered (the half-pixel move of a Dx9 frame) and the same
//!   colour; and the Dx9 shadow map at s0 reads lit (1).
//! - `mp_005_objects_agree_across_apis` (game tier): DICE's own `MP_005` entries drawn from the level's Dx9, Dx10 and
//!   Dx11 databases in renderqa's three views; every view within the stated tolerance (`rust/BENCHMARKS.md`, RQ-DX9).
//!
//! Skipped (with a note) without a Direct3D 9Ex / 11 device, or without Project OPFOR BFBC2's prepared `MP_005`.
#![cfg(windows)]
#![allow(unsafe_code, reason = "D3DCompile through the windows crate")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::naive_bytecount,
    missing_docs
)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use bc2_render::d3d::Device;
use bc2_render::d3d9::{Device9, HALF_PIXEL};
use bc2_render::frame::{DrawCall, Frame, cbuffer};
use bc2_render::material::{Db, Element, TextureFiles, USAGE_TEXCOORD, prepare};
use bc2_render::qa::{self, Api, Renderer};
use bc2_render::{dxbc, weather};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::core::PCSTR;

const HLSL: &str = r"
float4x4 worldViewProjMatrix;
float4 constants[2];
#ifdef SM3
#define POS POSITION
#define OUT COLOR0
sampler2D sampler_shadowMap : register(s0);
#else
#define POS SV_Position
#define OUT SV_Target
#endif
float4 vs(float4 p : TEXCOORD0) : POS { return mul(worldViewProjMatrix, p); }
float4 ps() : OUT { return constants[1]; }
#ifdef SM3
float4 shadow() : OUT { return tex2Dproj(sampler_shadowMap, float4(0.5, 0.5, 0.5, 1.0)); }
#endif
";

fn compile(entry: &str, target: &str, sm3: bool) -> Vec<u8> {
    let src = if sm3 {
        format!("#define SM3 1\n{HLSL}")
    } else {
        HLSL.to_owned()
    };
    let (e, t) = (format!("{entry}\0"), format!("{target}\0"));
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source, entry and target strings outlive the call; out pointers are locals
    let r = unsafe {
        D3DCompile(
            src.as_ptr().cast(),
            src.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(e.as_ptr()),
            PCSTR(t.as_ptr()),
            0,
            0,
            &raw mut code,
            Some(&raw mut errors),
        )
    };
    if let Err(err) = r {
        let msg = errors.map_or_else(String::new, |b| {
            // SAFETY: the blob's own pointer and size
            let s = unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()) };
            String::from_utf8_lossy(s).into_owned()
        });
        panic!("{entry} {target}: {err} {msg}");
    }
    let b = code.unwrap();
    // SAFETY: as above
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize()) }.to_vec()
}

fn draw(vs: Vec<u8>, ps: Vec<u8>, format: u32, colour: [f32; 4]) -> DrawCall {
    let mut values: weather::Values = HashMap::new();
    values.insert(
        "worldViewProjMatrix".into(),
        vec![
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    );
    let (rv, rp) = (dxbc::reflect(&vs), dxbc::reflect(&ps));
    // the material's second register inside the pixel shader's own `constants` (c1 on Dx9, whose table lists what the
    // shader reads; register 5 in Dx10's `$Globals`, which lays out every global)
    let base = rp.var("constants").map_or(0, |v| v.offset / 16);
    let material = [(u8::try_from(base + 1).unwrap(), colour)];
    // a triangle with corners off the pixel grid: coverage shows where each API puts its pixel centres
    let tri: [[f32; 3]; 3] = [[-0.71, -0.63, 0.5], [0.57, 0.81, 0.5], [0.93, -0.47, 0.5]];
    let vertices: Vec<u8> = tri.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    DrawCall {
        cb_vs: cbuffer(&rv, &values, &material, None, &[]),
        cb_ps: cbuffer(&rp, &values, &material, None, &[]),
        vs: Arc::new(vs),
        ps: Arc::new(ps),
        elements: vec![Element {
            semantic: 0,
            format,
            slot: 0,
            offset: 0,
            instance: 0,
            usage: USAGE_TEXCOORD,
        }],
        vertices: Arc::new(vertices),
        vertex_offset: 0,
        stride: 12,
        indices: Arc::new([0u16, 1, 2].iter().flat_map(|v| v.to_le_bytes()).collect()),
        wide: false,
        index_count: 3,
        first_index: 0,
        samplers: Vec::new(),
        vs_samplers: Vec::new(),
        textures: Vec::new(),
        vs_textures: Vec::new(),
        state: None,
        class: 1,
    }
}

/// The half-pixel move of a Dx9 frame applied to clip-space vertices (as `frame::draw_calls_offset` moves the matrix).
fn moved(mut d: DrawCall, size: u32) -> DrawCall {
    let v: Vec<f32> = d
        .vertices
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    let out: Vec<u8> = v
        .chunks(3)
        .flat_map(|p| {
            let x = p[0] + (HALF_PIXEL[0] / f64::from(size)) as f32;
            let y = p[1] + (HALF_PIXEL[1] / f64::from(size)) as f32;
            [x, y, p[2]]
        })
        .flat_map(f32::to_le_bytes)
        .collect();
    d.vertices = Arc::new(out);
    d
}

// spec: RNDR-DX9-1 RNDR-DX9-2 RNDR-DX9-6
#[test]
fn synthetic_draws_match_dx11() {
    let _gate = crate::gate();
    let (mut d11, mut d9) = match (Device::new(false), Device9::new()) {
        (Ok(a), Ok(b)) => (a, b),
        (a, b) => {
            println!("skipped: no device ({:?} / {:?})", a.err(), b.err());
            return;
        }
    };
    let size = 64;
    let colour = [0.25, 0.5, 0.75, 1.0];
    let frame = |d: DrawCall| Frame {
        width: size,
        height: size,
        clear: [0.0; 4],
        draws: vec![d],
        ..Frame::default()
    };
    let none = HashMap::new();
    let files = TextureFiles::new();
    let a = d11
        .render(
            &frame(draw(
                compile("vs", "vs_4_0", false),
                compile("ps", "ps_4_0", false),
                6,
                colour,
            )),
            &files,
            &none,
        )
        .unwrap();
    let b = d9
        .render(
            &frame(moved(
                draw(compile("vs", "vs_3_0", true), compile("ps", "ps_3_0", true), 2, colour),
                size,
            )),
            &files,
            &none,
        )
        .unwrap();
    let covered = |r: &bc2_render::frame::Rendered| r.classes.iter().filter(|&&c| c == 1).count();
    println!("dx11 covers {}, dx9 {} ({})", covered(&a), covered(&b), d9.adapter);
    assert!(covered(&a) > 500);
    assert_eq!(a.classes, b.classes, "the same pixels covered");
    for (i, c) in a.classes.iter().enumerate() {
        if *c == 1 {
            for k in 0..4 {
                assert!((a.hdr[4 * i + k] - colour[k]).abs() < 1e-6);
                assert!((b.hdr[4 * i + k] - colour[k]).abs() < 1e-6, "dx9 colour at {i}");
            }
        }
    }
    // the shadow map at s0 reads lit
    let s = d9
        .render(
            &frame(moved(
                draw(
                    compile("vs", "vs_3_0", true),
                    compile("shadow", "ps_3_0", true),
                    2,
                    colour,
                ),
                size,
            )),
            &files,
            &none,
        )
        .unwrap();
    let i = s.classes.iter().position(|&c| c == 1).unwrap();
    println!(
        "shadow tap {:?} ({} shadow map)",
        &s.hdr[4 * i..4 * i + 4],
        if d9.hardware_shadow { "D24X8" } else { "R32F" }
    );
    assert!((s.hdr[4 * i] - 1.0).abs() < 1e-3, "lit");
}

fn opfor() -> Option<PathBuf> {
    let env = std::env::var_os("OPFOR_ROOT").map(PathBuf::from);
    let up = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|d| d.join("project-opfor-bfbc2"))
        .collect::<Vec<_>>();
    env.into_iter()
        .chain(up)
        .chain([PathBuf::from(r"C:\Programming\Projects\project-opfor-bfbc2")])
        .find(|d| d.join("work").join("levels").join("mp_005").join("pkg").is_dir())
}

/// The `MP_005` entries the round's proof draws on every API (rust/BENCHMARKS.md, RQ-DX9).
pub const MP005_MESHES: [&str; 5] = [
    "Objects/Buildings/IND_Warehouse/IND_Warehouse_Mesh",
    "Objects/Vehicles/Land/Cobra/Cobra_Mesh",
    "Objects/Weapons/Stationary/RU_aa_ZU23/Zu23_Mesh",
    "Terrains/MP_005/Props/Cactus/Cactus_01_Mesh",
    "Terrains/MP_005/Props/mp05_RockFormation01_Mesh",
];

/// The cross-API tolerance of DICE's own entries: every view's SSIM against Dx11 at least this.
pub const SSIM: f64 = 0.995;
/// ... and its coverage overlap at least this.
pub const IOU: f64 = 0.995;

// spec: RNDR-DX9-5 RNDR-DX9-7
#[test]
#[ignore = "game tier: MP_005 drawn on three APIs; run_tests.py game runs it (tests/test_rust.py run --game)"]
fn mp_005_objects_agree_across_apis() {
    let _gate = crate::gate();
    let Some(root) = opfor() else {
        println!("skipped: MP_005 is not prepared in Project OPFOR BFBC2");
        return;
    };
    let files = bc2_render::files::Files::new(&bc2_render::files::level_folders(&root, "mp_005"));
    let w = weather::read(&files, "weather/r_mp005").unwrap();
    let (values, post) = weather::light(&w, weather::NOON_DIR);
    let mut shots: HashMap<Api, Vec<Vec<qa::View>>> = HashMap::new();
    for api in [Api::Dx11, Api::Dx10, Api::Dx9] {
        let mut dev = match Renderer::new(api, false) {
            Ok(d) => d,
            Err(e) => {
                println!("skipped: {e}");
                return;
            }
        };
        let db = Db::parse_api(&files.read(&api.database("mp_005")).unwrap(), api.number()).unwrap();
        let mut cache = TextureFiles::new();
        let mut list = Vec::new();
        for m in MP005_MESHES {
            let p = prepare(&files, &db, m, "Textures/Sky/Sky_Beach_Generic_RGBA16f", &mut cache);
            if p.draws.is_empty() {
                println!("{m}: nothing to draw on {} ({:?})", api.name(), p.notes);
            }
            list.push(
                qa::shoot(
                    &mut dev,
                    api,
                    &[p],
                    &qa::VIEWS,
                    256,
                    &values,
                    &post,
                    &cache,
                    &HashMap::new(),
                )
                .unwrap(),
            );
        }
        shots.insert(api, list);
    }
    for api in [Api::Dx10, Api::Dx9] {
        for (k, m) in MP005_MESHES.iter().enumerate() {
            for (a, b) in shots[&Api::Dx11][k].iter().zip(&shots[&api][k]) {
                let d = qa::compare(a, b, 256);
                println!("{} {m} {}: {d:?}", api.name(), a.name);
                assert!(a.draws > 0 && b.draws > 0, "{m}: drawn on both");
                assert!(d.ssim >= SSIM && d.iou >= IOU, "{} {m} {}: {d:?}", api.name(), a.name);
            }
        }
    }
}
