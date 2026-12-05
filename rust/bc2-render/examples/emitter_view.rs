//! Emitters drawn as particles with a level's own emitter programs (round RX-REND1, RX-TOOLS-3): an emitter
//! document's template and processors made into a snapshot of particles, each a quad of four vertices in the
//! emitter layout's inputs, drawn with `Systems/Emitter/Shaders/<shader>`'s main-pass program of the level's Dx9, Dx10
//! and Dx11 databases, its constants fed as the PC emitter renderer feeds them (0x00BBF950, 0x00BBE700).
//!
//! `cargo run --release -p bc2-render --example emitter_view -- <level> <out folder> [--db <fbrb>] [--emitter <partition>
//! ...] [--list <word>] [--texture <alpha atlas>] [--normals <normal atlas>] [--shader Simple]
//! [--layout auto|vtex|fragment] [--factor F] [--psid N] [--api dx9,dx10,dx11] [--size WxH] [--name stem] [--depth D]
//! [--dump <partition>] [--shaders <folder>]`
//!
//! - **The layout** (`auto`): the engine draws emitters on `Systems/Emitter/EmitterShaderFragmentVTex` on Dx9 and on
//!   `Systems/Emitter/ShaderFragment` on Dx10 and Dx11 (0x00BC2F50: the `VTex` layout only when the renderer is Dx9).
//!   The program is the entry's first main-pass program (key byte 0x30 = 0) of that layout.
//! - **The particle's vertex-shadow factor** (`--factor`, default 1: lit, not shadowed): the `ShaderFragment` layout
//!   reads it per vertex (`TEXCOORD9`); DICE's Dx9 `VTex` vertex shader reads it from `particleVertexShadowMap` at
//!   `TEXCOORD9` (every texel the factor here) when `g_pixelShaderId` (`--psid`, default 1) is not 0, else takes 1;
//!   DICE's Dx10 / 11 `VTex` programs (in the databases, never drawn) read none.
//! - **Per-template constants** (`boneVectors`, 0x00BBE700): (`EnableAnimation`, fade, `GlobalLocalNormalBlendFactor`,
//!   `AnimationFrameCount`), (`AnimationFrameColumnCount`, `TextureBlendValue`, `EmittableType`, the lighting mode),
//!   (`AlphaAsColorBlendFactor`, the soft-particle factor, `UpdateSizeData.Pivot`), (`TextureOrigin`, `AnimationStep`)
//!   and the normal map's origin and step.
//! - **Not the engine's simulation**: the particles are a deterministic snapshot - ages spread evenly over the
//!   lifetime, spawned at the origin with the spawn speed upwards in a cone, moved by gravity, sized, coloured and
//!   faded by the processors' own values and their polynomial evaluators over the normalised age. Both sides of an
//!   A/B get the very same particles.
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
    clippy::similar_names,
    clippy::float_cmp,
    clippy::chunks_exact_to_as_chunks,
    missing_docs
)]

mod common;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use bc2_formats::shaderdb::query;
use bc2_render::dxbc;
use bc2_render::files::{Files, package_stack_for_opfor};
use bc2_render::frame::{Camera, Frame, IDENTITY, Instance, draw_calls_offset};
use bc2_render::material::{self, Db, Draw, Element, Prepared, RenderState, TextureFiles};
use bc2_render::qa::{self, Api, Renderer};
use bc2_render::terrain::RawTexture;
use bc2_render::weather::{self, Fields, NOON_DIR};

const NEAR: f32 = 0.1;
/// The particle vertex-shadow map's engine-texture name here.
const SHADOW_MAP: &str = "Emitter/ParticleVertexShadowMap";
const FAR: f32 = 1000.0;

/// One XML instance: its type and its fields.
#[derive(Debug, Default, Clone)]
struct Inst {
    ty: String,
    guid: String,
    xml: String,
    f: Fields,
}

fn instances(xml: &str) -> Vec<Inst> {
    xml.split("<instance ")
        .skip(1)
        .map(|b| {
            let head = b.split('>').next().unwrap_or_default();
            let attr = |k: &str| {
                head.find(&format!("{k}=\""))
                    .and_then(|i| head.get(i + k.len() + 2..))
                    .and_then(|r| r.split('"').next())
                    .unwrap_or_default()
                    .to_owned()
            };
            Inst {
                ty: attr("type"),
                guid: attr("guid"),
                xml: b.to_owned(),
                f: weather::fields(b),
            }
        })
        .collect()
}

fn val(f: &Fields, k: &str, d: f32) -> f32 {
    f.get(k).and_then(|v| v.first().copied()).unwrap_or(d)
}

fn vec4(f: &Fields, k: &str, d: [f32; 4]) -> [f32; 4] {
    f.get(k)
        .map_or(d, |v| [0, 1, 2, 3].map(|i| v.get(i).copied().unwrap_or(d[i])))
}

/// The emitter document read: the template, processors by type, and evaluators by the processor they feed.
struct Emitter {
    template: Fields,
    procs: HashMap<String, Inst>,
    /// processor type -> evaluator instance (a polynomial / colour interpolation over the normalised age)
    evals: HashMap<String, Inst>,
    texture_info: Fields,
}

fn short(ty: &str) -> &str {
    ty.rsplit('.').next().unwrap_or(ty)
}

fn read_emitter(xml: &str) -> Emitter {
    let all = instances(xml);
    let by_guid: HashMap<String, &Inst> = all.iter().map(|i| (i.guid.to_lowercase(), i)).collect();
    let mut procs = HashMap::new();
    let mut evals = HashMap::new();
    let mut template = Fields::new();
    let mut texture_info = Fields::new();
    for i in &all {
        let t = short(&i.ty);
        if t == "EmitterTemplateData" {
            template.clone_from(&i.f);
            // the booleans and the emittable type as numbers (`Emitter.EmittableType`: Point 0, Quad 1,
            // ScreenAlignedQuad 2, DirectionAlignedQuad 3, Trail 4, ParticleMesh 6)
            for (name, text) in text_fields(&i.xml) {
                let v = match text.as_str() {
                    "false" | "Point" => 0.0,
                    "true" | "Quad" => 1.0,
                    "ScreenAlignedQuad" => 2.0,
                    "DirectionAlignedQuad" => 3.0,
                    "Trail" => 4.0,
                    "ParticleMesh" => 6.0,
                    _ => continue,
                };
                template.insert(name, vec![v]);
            }
        }
        if t.ends_with("Data")
            && (t.starts_with("Update")
                || t.starts_with("Spawn")
                || t == "GravityData"
                || t == "AirResistanceData"
                || t == "LocalForceData"
                || t == "TurbulanceData")
        {
            if (t == "UpdateTextureCoordsData" || t == "UpdateRotationData")
                && let Some(b) = weather::complex_body(&i.xml, "TextureInfo1")
                && (texture_info.is_empty() || t == "UpdateTextureCoordsData")
            {
                texture_info = weather::fields(b);
            }
            // an evaluator feeding this processor: one whose own reference names it, or that it names as `Pre`
            for (r, _) in refs(&i.xml) {
                if let Some(e) = by_guid.get(&r.to_lowercase())
                    && (short(&e.ty).contains("Polynomial")
                        || short(&e.ty).contains("Random")
                        || short(&e.ty).contains("Constant"))
                {
                    evals.insert(t.to_owned(), (*e).clone());
                }
            }
            procs.insert(t.to_owned(), i.clone());
        }
    }
    // evaluators that point at their processor (`Pre`)
    for i in &all {
        let t = short(&i.ty);
        if t.contains("Polynomial") || t.contains("Random") || t.contains("Constant") {
            for (r, _) in refs(&i.xml) {
                if let Some(p) = by_guid.get(&r.to_lowercase()) {
                    evals.entry(short(&p.ty).to_owned()).or_insert_with(|| i.clone());
                }
            }
        }
    }
    Emitter {
        template,
        procs,
        evals,
        texture_info,
    }
}

/// The `<field name="X">text</field>` pairs of an instance.
fn text_fields(xml: &str) -> Vec<(String, String)> {
    xml.split("<field name=\"")
        .skip(1)
        .filter_map(|r| {
            let (name, rest) = r.split_once("\">")?;
            Some((name.to_owned(), rest.split('<').next()?.to_owned()))
        })
        .collect()
}

/// `ref="x/guid"` or `ref="guid"` -> the guid (last part).
fn refs(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (i, _) in xml.match_indices("ref=\"") {
        let rest = xml.get(i + 5..).unwrap_or_default();
        let Some(end) = rest.find('"') else { continue };
        let r = rest.get(..end).unwrap_or_default();
        out.push((r.rsplit('/').next().unwrap_or(r).to_owned(), r.to_owned()));
    }
    out
}

/// A processor's value at normalised age `t`: its evaluator (a polynomial in `t`, clamped and scaled; a colour
/// interpolation; a random range's middle; a constant's scale), times the processor's own value.
fn eval(e: &Emitter, proc_ty: &str, t: f32, own: f32) -> f32 {
    let Some(ev) = e.evals.get(proc_ty) else { return own };
    let ty = short(&ev.ty);
    let f = &ev.f;
    // the coefficients run from the cube down to the constant: (t^3, t^2, t, 1), as the sky's horizontal ones
    let poly = |c: [f32; 4]| c[0] * t * t * t + c[1] * t * t + c[2] * t + c[3];
    match ty {
        "PolynomialData" => {
            let v = poly(vec4(f, "Coefficients", [0.0, 0.0, 0.0, 1.0]));
            let v = v.clamp(
                val(f, "MinClamp", f32::MIN),
                val(f, "MaxClamp", f32::MAX).max(val(f, "MinClamp", f32::MIN)),
            );
            v * val(f, "ScaleValue", 1.0) * own
        }
        "RandomEvaluatorData" => f32::midpoint(val(f, "Min", 1.0), val(f, "Max", 1.0)) * own,
        "ConstantEvaluatorData" => val(f, "Scale", 1.0) * own,
        _ => own,
    }
}

fn colour(e: &Emitter, t: f32) -> [f32; 3] {
    let own = e
        .procs
        .get("UpdateColorData")
        .map_or([1.0; 4], |p| vec4(&p.f, "Color", [1.0; 4]));
    if let Some(ev) = e
        .evals
        .get("UpdateColorData")
        .filter(|ev| short(&ev.ty) == "PolynomialColorInterpData")
    {
        let c = vec4(&ev.f, "Coefficients", [0.0, 0.0, 1.0, 0.0]);
        let k = (c[0] * t * t * t + c[1] * t * t + c[2] * t + c[3]).clamp(0.0, 1.0);
        let (c0, c1) = (vec4(&ev.f, "Color0", [1.0; 4]), vec4(&ev.f, "Color1", [1.0; 4]));
        return [0, 1, 2].map(|i| (c0[i] + (c1[i] - c0[i]) * k) * own[i]);
    }
    [own[0], own[1], own[2]]
}

/// A particle of the snapshot.
#[derive(Debug, Clone, Copy)]
struct Particle {
    pos: [f32; 3],
    vel: [f32; 3],
    colour: [f32; 3],
    alpha: f32,
    size: [f32; 2],
    rotation: f32,
    frame: f32,
    /// the alpha levels: exponent, min, max (`UpdateAlphaLevelScale` / `Min` / `Max`)
    level: [f32; 3],
}

fn particles(e: &Emitter, count: usize) -> (Vec<Particle>, f32) {
    let p = |k: &str, field: &str, d: f32| e.procs.get(k).map_or(d, |i| val(&i.f, field, d));
    let life = {
        let l = p("UpdateAgeData", "Lifetime", val(&e.template, "Lifetime", 0.0));
        if l > 0.0 { l } else { 2.0 }
    };
    let max = val(&e.template, "MaxCount", count as f32) as usize;
    let n = count.min(max.max(1));
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let gravity = p("GravityData", "Gravity", 0.0);
    let mut out = Vec::new();
    for i in 0..n {
        let age = (i as f32 + 0.5) / n as f32 * life;
        let t = age / life;
        let speed = eval(e, "SpawnSpeedData", 0.0, p("SpawnSpeedData", "Speed", 1.0));
        let (a, r) = (rnd() * std::f32::consts::TAU, rnd() * 0.35);
        let dir = [r * a.cos(), 1.0, r * a.sin()];
        let v0 = dir.map(|d| d * speed);
        let pos = [v0[0] * age, v0[1] * age + 0.5 * gravity * age * age, v0[2] * age];
        let vel = [v0[0], v0[1] + gravity * age, v0[2]];
        let base = eval(e, "SpawnSizeData", 0.0, p("SpawnSizeData", "Size", 1.0));
        let sx = eval(e, "UpdateSizeXData", t, 1.0);
        let sy = if e.evals.contains_key("UpdateSizeYData") {
            eval(e, "UpdateSizeYData", t, 1.0)
        } else {
            sx
        };
        let alpha = if e.procs.contains_key("UpdateTransparencyData") {
            eval(e, "UpdateTransparencyData", t, 1.0).clamp(0.0, 1.0)
        } else {
            1.0 - t
        };
        let rotation =
            (p("SpawnRotationData", "Rotation", 0.0) + p("SpawnRotationSpeedData", "RotationSpeed", 0.0) * age) / 360.0
                + rnd() * 0.0;
        let frames = val(&e.texture_info, "AnimationFrameCount", 1.0).max(1.0);
        let frame = (p("SpawnAnimationData", "AnimationSpeed", 0.0) * age).floor() % frames;
        let level = [
            if e.procs.contains_key("UpdateAlphaLevelScaleData") {
                eval(
                    e,
                    "UpdateAlphaLevelScaleData",
                    t,
                    p("UpdateAlphaLevelScaleData", "Exponent", 1.0),
                )
            } else {
                1.0
            },
            eval(
                e,
                "UpdateAlphaLevelMinData",
                t,
                p("UpdateAlphaLevelMinData", "MinLevel", 0.0),
            ),
            eval(
                e,
                "UpdateAlphaLevelMaxData",
                t,
                p("UpdateAlphaLevelMaxData", "MaxLevel", 1.0),
            ),
        ];
        out.push(Particle {
            level,
            pos,
            vel,
            colour: colour(e, t),
            alpha,
            size: [base * sx, base * sy],
            rotation,
            frame,
        });
    }
    (out, life)
}

/// The per-template vectors (0x00BBE700), five of them.
fn template_vectors(e: &Emitter) -> Vec<[f32; 4]> {
    let t = &e.template;
    let ti = &e.texture_info;
    let tb = e
        .procs
        .get("UpdateTextureCoordsData")
        .map_or(0.0, |p| val(&p.f, "TextureBlendValue", 0.0));
    let ab = val(t, "AmbientLightBlendFactor", 0.0);
    let mut mode = 1.0 - ab;
    let emissive = t.get("Emissive").is_some_and(|v| v.first() == Some(&1.0));
    if emissive {
        mode = -3.0;
    } else if val(t, "VertexPixelLightingBlendFactor", 0.0) == 0.0 || ab == 1.0 {
        mode -= 2.0;
    }
    let mut soft = val(t, "SoftParticlesFadeDistanceMultiplier", 0.0) + 1.0;
    if soft > 1.0 {
        soft *= soft;
    }
    let pivot = e
        .procs
        .get("UpdateSizeData")
        .map_or([0.0; 4], |p| vec4(&p.f, "Pivot", [0.0; 4]));
    let fade = if t
        .get("OverrideScreenAreaCulling")
        .is_some_and(|v| v.first() == Some(&1.0))
    {
        0.0
    } else {
        1.0
    };
    vec![
        [
            val(ti, "EnableAnimation", 0.0),
            fade,
            val(t, "GlobalLocalNormalBlendFactor", 0.0),
            val(ti, "AnimationFrameCount", 1.0),
        ],
        [
            val(ti, "AnimationFrameColumnCount", 1.0),
            tb,
            val(t, "EmittableType", 0.0),
            mode,
        ],
        [val(t, "AlphaAsColorBlendFactor", 0.0), soft, pivot[0], pivot[1]],
        [
            val(ti, "TextureOriginU", 0.0),
            val(ti, "TextureOriginV", 0.0),
            val(ti, "AnimationStepU", 1.0),
            val(ti, "AnimationStepV", 1.0),
        ],
        [
            val(ti, "NmTextureOriginU", 0.0),
            val(ti, "NmTextureOriginV", 0.0),
            val(ti, "NmAnimationStepU", 1.0),
            val(ti, "NmAnimationStepV", 1.0),
        ],
    ]
}

/// The vertex inputs `TEXCOORD0` .. `TEXCOORD9` of one corner of a particle (the emitter vertex shader's reading).
fn inputs(p: &Particle, corner: u32, factor: f32, cam_right: [f32; 3], cam_up: [f32; 3]) -> [[f32; 4]; 10] {
    [
        [p.colour[0], p.colour[1], p.colour[2], 0.0], // colour, template 0
        [0.0, 0.0, 0.0, 0.0],                         // the emitter's centre (the lit normals' origin)
        [0.0; 4],
        [p.frame, p.rotation, p.size[0], p.size[1]],
        [p.alpha, p.level[0], p.level[1], p.level[2]], // alpha, the alpha-level exponent, min, max
        [p.vel[0], p.vel[1], p.vel[2], corner as f32],
        [cam_right[0], cam_right[1], cam_right[2], 1.0],
        [cam_up[0], cam_up[1], cam_up[2], 1.0],
        [p.pos[0], p.pos[1], p.pos[2], 0.0],
        [factor, factor, 0.0, 0.0],
    ]
}

fn f16(v: f32) -> [u8; 2] {
    bc2_render::sky::to_half(v).to_le_bytes()
}

/// One element's bytes in its format (Dx10 / 11: `DXGI_FORMAT`; Dx9: `D3DDECLTYPE`), `None` for one not handled.
fn encode(api: Api, format: u32, v: [f32; 4]) -> Option<Vec<u8>> {
    let fl = |n: usize| v.iter().take(n).flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let hf = |n: usize| v.iter().take(n).flat_map(|x| f16(*x)).collect::<Vec<u8>>();
    let snorm16 = |n: usize| {
        v.iter()
            .take(n)
            .flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())
            .collect::<Vec<u8>>()
    };
    let unorm8 = || {
        v.iter()
            .map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect::<Vec<u8>>()
    };
    Some(if api == Api::Dx9 {
        match format {
            0 => fl(1),
            1 => fl(2),
            2 => fl(3),
            3 => fl(4),
            4 => {
                let b = unorm8();
                vec![b[2], b[1], b[0], b[3]]
            }
            8 => unorm8(),
            9 => snorm16(2),
            10 => snorm16(4),
            15 => hf(2),
            16 => hf(4),
            _ => return None,
        }
    } else {
        match format {
            2 => fl(4),
            6 => fl(3),
            16 => fl(2),
            41 => fl(1),
            10 => hf(4),
            34 => hf(2),
            54 => hf(1),
            28 => unorm8(),
            37 => snorm16(2),
            13 => snorm16(4),
            _ => return None,
        }
    })
}

fn element_size(api: Api, format: u32) -> u32 {
    encode(api, format, [0.0; 4]).map_or(0, |b| b.len() as u32)
}

/// A draw's inputs: the elements, the stride, the vertices and the indices.
type VertexData = (Vec<Element>, u32, Vec<u8>, Vec<u8>);

/// The particles as one interleaved stream in the layout's inputs (every element moved to stream 0), and the quads'
/// indices (0 1 2, 0 2 3 per particle).
fn vertex_data(
    api: Api,
    elements: &[Element],
    ps: &[Particle],
    factor: f32,
    right: [f32; 3],
    up: [f32; 3],
) -> Result<VertexData, String> {
    let mut out_el = Vec::new();
    let mut offset = 0;
    for e in elements {
        let n = element_size(api, e.format);
        if n == 0 {
            return Err(format!(
                "element TEXCOORD{} format {} not handled",
                e.semantic, e.format
            ));
        }
        out_el.push(Element {
            slot: 0,
            offset,
            instance: 0,
            ..*e
        });
        offset += n;
    }
    let stride = offset;
    let mut vb = Vec::new();
    let mut ib = Vec::new();
    for (k, p) in ps.iter().enumerate() {
        for corner in 0..4u32 {
            let inp = inputs(p, corner, factor, right, up);
            for e in elements {
                let v = inp.get(e.semantic as usize).copied().unwrap_or([0.0; 4]);
                vb.extend(encode(api, e.format, v).unwrap());
            }
        }
        let b = (k * 4) as u32;
        for i in [b, b + 1, b + 2, b, b + 2, b + 3] {
            ib.extend(i.to_le_bytes());
        }
    }
    Ok((out_el, stride, vb, ib))
}

/// Which layout a program is drawn on, by its layout key: `EmitterVTex` (d22a4c06..) is `vtex`, `Emitter`
/// (c3c79a3c..) `fragment`. By key, not by `TEXCOORD9`'s format: a translated program may drop the input it reads
/// as 0, and is still the engine's program for that layout.
fn layout_kind(layout: &[u8]) -> &'static str {
    match layout.get(..4) {
        Some([0xd2, 0x2a, 0x4c, 0x06]) => "vtex",
        Some([0xc3, 0xc7, 0x9a, 0x3c]) => "fragment",
        _ => "none",
    }
}

/// `TEXCOORD9`'s format in a program's inputs (the vertex-shadow factor's), if it reads one.
fn factor_format(elements: &[Element]) -> Option<u32> {
    elements.iter().find(|e| e.semantic == 9).map(|e| e.format)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let opfor = common::opfor();
    let (lv, out) = (a[1].to_lowercase(), PathBuf::from(&a[2]));
    let opt = |k: &str| a.iter().position(|s| s == k).and_then(|i| a.get(i + 1)).cloned();
    let many = |k: &str| -> Vec<String> {
        a.iter()
            .enumerate()
            .filter(|(_, s)| *s == k)
            .map(|(i, _)| a[i + 1].clone())
            .collect()
    };
    let size: Vec<u32> = opt("--size")
        .unwrap_or_else(|| "480x480".into())
        .split('x')
        .map(|v| v.parse().unwrap())
        .collect();
    let (w, h) = (size[0], size[1]);
    let stem = opt("--name").unwrap_or_else(|| lv.clone());
    let shader = opt("--shader").unwrap_or_else(|| "Simple".into());
    let want_layout = opt("--layout").unwrap_or_else(|| "auto".into());
    let factor: f32 = opt("--factor").map_or(1.0, |f| f.parse().unwrap());
    let psid: f32 = opt("--psid").map_or(1.0, |f| f.parse().unwrap());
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
    if let Some(word) = opt("--list") {
        let word = word.to_lowercase();
        let mut n: Vec<String> = files
            .names()
            .filter(|n| n.to_lowercase().contains(&word))
            .map(str::to_owned)
            .collect();
        n.sort();
        for x in n {
            println!("{x} {}", files.kind(&x).unwrap_or_default());
        }
        return;
    }
    if let Some(p) = opt("--dump") {
        let x = qa::settle(&files, || files.read(&format!("{p}.dbx"))).unwrap();
        println!("{}", bc2_formats::dbx::to_xml(&x.expect("not found")).unwrap());
        return;
    }
    let partition = qa::settle(&files, || {
        files
            .names()
            .find(|n| n.eq_ignore_ascii_case(&format!("levels/{lv}.dbx")))
            .map(|n| n.trim_end_matches(".dbx").trim_start_matches("levels/").to_owned())
    })
    .unwrap()
    .unwrap_or_else(|| lv.clone());
    let wx = qa::settle(&files, || weather::of_level(&files, &partition))
        .unwrap()
        .unwrap_or_else(|_| weather::neutral());
    let (mut light, post) = weather::light(&wx, NOON_DIR);
    // the emitter renderer's lighting (0x00BBF950): key, top and bottom colours, the ambient terms at 0.4, the key
    // light's travel, the hemisphere up
    let get = |k: &str| light.get(k).cloned().unwrap_or_else(|| vec![0.0; 4]);
    let (key, top, bottom) = (
        get("outdoorLightKeyColor"),
        get("outdoorLightTopColor"),
        get("outdoorLightBottomColor"),
    );
    let dir = get("outdoorLightDir");
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt().max(1e-6);
    let mut named: Vec<(&str, [f32; 4])> = vec![
        ("g_keyColor", [key[0], key[1], key[2], 0.0]),
        ("g_topColor", [top[0], top[1], top[2], 0.0]),
        ("g_bottomColor", [bottom[0], bottom[1], bottom[2], 0.0]),
        (
            "g_ambientLight",
            [0, 1, 2, 3].map(|i| (top.get(i).unwrap_or(&0.0) + bottom.get(i).unwrap_or(&0.0)) * 0.4),
        ),
        ("g_ambientKeyLight", [key[0] * 0.4, key[1] * 0.4, key[2] * 0.4, 0.0]),
        ("g_keyDirection", [-dir[0] / len, -dir[1] / len, -dir[2] / len, 0.0]),
        ("g_hemisphereDirection", [0.0, 1.0, 0.0, 0.0]),
        ("g_projectionScaleRampStart", [0.0; 4]),
        ("g_projectionScaleRampEnd", [1.0; 4]),
        ("g_projectionScaleCullingEnable", [0.0; 4]),
        ("g_keptParticlesAlphaBoost", [0.0; 4]),
        ("deltaTime", [0.0; 4]),
        (
            "g_fadeTransparentParams",
            [
                val(&wx.values, "FadeTransparentStart", 0.0),
                val(&wx.values, "FadeTransparentEnd", 1.0),
                val(&wx.values, "FadeTransparentClamp", 1.0),
                0.0,
            ],
        ),
        // the emitter's flag sum (0x00BBF950: its flags 1, 8, 2, 4 as 4, 8, 2, 1); DICE's Dx9 VTex vertex shader
        // reads the particle vertex-shadow map when its y is not 0, else takes the factor as 1 (`--psid`)
        ("g_pixelShaderId", [psid; 4]),
        ("g_screenSizeInv", [1.0 / w as f32, 1.0 / h as f32, 0.0, 0.0]),
        ("g_emitterConstVectorsPerTempl", [5.0; 4]),
    ];
    let emitters = many("--emitter");
    let mut raw: HashMap<String, RawTexture> = HashMap::new();
    raw.insert(
        bc2_render::water::DEPTH.to_owned(),
        RawTexture {
            width: 1,
            height: 1,
            format: 41,
            texel: 4,
            // the scene behind: the far plane, as the linear depth the PC engine binds (DICE's programs read it as
            // such); `--depth` sets the texel (a device depth, to test a program that unprojects it itself)
            data: opt("--depth")
                .map_or(FAR, |d| d.parse().unwrap())
                .to_le_bytes()
                .to_vec(),
        },
    );
    // the particle vertex-shadow map (Dx9's VTex programs read it at TEXCOORD9): every texel the factor
    raw.insert(
        SHADOW_MAP.to_owned(),
        RawTexture {
            width: 1,
            height: 1,
            format: 41,
            texel: 4,
            data: factor.to_le_bytes().to_vec(),
        },
    );
    let texture = opt("--texture");
    let normals = opt("--normals");
    for t in [&texture, &normals].into_iter().flatten() {
        let head = qa::settle(&files, || {
            material::texture(&files, &mut TextureFiles::new(), t)
                .map(|b| [4usize, 8, 12, 16, 20, 28].map(|o| bc2_render::u32_at(b, o)))
        })
        .unwrap();
        println!("{t}: header (type, format, flags, width, height, mips) {head:?}");
    }
    let mut report = String::new();
    for em in &emitters {
        let Some(b) = qa::settle(&files, || files.read(&format!("{em}.dbx"))).unwrap() else {
            println!("{em}: not found");
            continue;
        };
        let xml = bc2_formats::dbx::to_xml(&b).unwrap();
        let e = read_emitter(&xml);
        let (ps, life) = particles(&e, 40);
        let tv = template_vectors(&e);
        let line = format!(
            "{em}: {} particles over {life:.2} s; processors {:?}; evaluators {:?}; template vectors {tv:?}",
            ps.len(),
            {
                let mut k: Vec<&String> = e.procs.keys().collect();
                k.sort();
                k
            },
            {
                let mut k: Vec<String> = e.evals.iter().map(|(p, i)| format!("{p}<-{}", short(&i.ty))).collect();
                k.sort();
                k
            }
        );
        println!("{line}");
        writeln!(report, "{line}").unwrap();
        // the camera: the particles' bounds from the side
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in &ps {
            for i in 0..3 {
                lo[i] = lo[i].min(p.pos[i] - p.size[0].max(p.size[1]));
                hi[i] = hi[i].max(p.pos[i] + p.size[0].max(p.size[1]));
            }
        }
        let centre = [0, 1, 2].map(|i| f64::from(f32::midpoint(lo[i], hi[i])));
        let radius =
            f64::from(((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt() / 2.0)
                .max(0.5);
        let eye = [
            centre[0] + radius * 1.9,
            centre[1] + radius * 0.4,
            centre[2] + radius * 1.9,
        ];
        let cam = Camera::look(
            eye,
            centre,
            50f64.to_radians(),
            f64::from(NEAR),
            f64::from(FAR),
            f64::from(w) / f64::from(h),
        );
        let right = cam.right.map(|v| v as f32);
        let up = cam.up.map(|v| v as f32);
        let q = FAR / (FAR - NEAR);
        named.push(("g_kz", [q; 4]));
        named.push(("g_kw", [-NEAR * q; 4]));
        // the camera as 0x00BBF950 writes it: the view-projection by columns (`g_parentViewProjTransform*`: the
        // vertex shader takes clip z, w and the screen area from them), the view's inverse by rows, the eye
        let vp = cam.view_proj();
        let col = |j: usize| [0, 1, 2, 3].map(|i| vp[i * 4 + j] as f32);
        let row3 = |v: [f64; 3], w: f32| [v[0] as f32, v[1] as f32, v[2] as f32, w];
        let camera: [(&str, [f32; 4]); 9] = [
            ("g_parentViewProjTransformLeft", col(0)),
            ("g_parentViewProjTransformUp", col(1)),
            ("g_parentViewProjTransformFwd", col(2)),
            ("g_parentViewProjTransformTrans", col(3)),
            ("g_viewInvTransformLeft", row3(cam.right, 0.0)),
            ("g_viewInvTransformUp", row3(cam.up, 0.0)),
            ("g_viewInvTransformFwd", row3(cam.forward, 0.0)),
            ("g_viewInvTransformTrans", row3(cam.eye, 1.0)),
            ("camPos", row3(cam.eye, 1.0)),
        ];
        named.extend(camera);
        for &api in &apis {
            let db_name = api.database(&lv);
            let db: Option<Db> =
                qa::settle(&files, || files.read(&db_name).and_then(|d| qa::database(&d, api).ok())).unwrap();
            let Some(db) = db else {
                println!("{}: no database", api.name());
                continue;
            };
            let entry = format!("Systems/Emitter/Shaders/{shader}");
            let Some(progs) = db.entry_programs(&entry) else {
                println!("{}: {entry} not in the database", api.name());
                continue;
            };
            let kind = match want_layout.as_str() {
                "auto" => {
                    if api == Api::Dx9 {
                        "vtex"
                    } else {
                        "fragment"
                    }
                }
                other => other,
            };
            let mut seen: Vec<(u8, &str, Option<u32>)> = Vec::new();
            for &k in progs {
                let p = &db.programs[k];
                let row = (
                    p.key_byte(0x30),
                    layout_kind(&p.layout()),
                    factor_format(&db.elements(&db.vs[p.vs].tail)),
                );
                if !seen.contains(&row) {
                    seen.push(row);
                }
            }
            println!(
                "{} {entry}: {} programs; (pass key, layout, TEXCOORD9 format) {seen:?}",
                api.name(),
                progs.len()
            );
            let pick = progs.iter().copied().find(|&k| {
                let p = &db.programs[k];
                p.key_byte(0x30) == 0 && layout_kind(&p.layout()) == kind
            });
            let Some(k) = pick else {
                println!("{} {entry}: no main-pass program on the {kind} layout", api.name());
                continue;
            };
            let prog = &db.programs[k];
            let (vs, psh) = (&db.vs[prog.vs], &db.ps[prog.ps]);
            if let Some(dir) = opt("--shaders") {
                std::fs::create_dir_all(&dir).ok();
                let base = format!("{dir}/{stem}_{}_{shader}_{kind}_p{k}", api.name());
                std::fs::write(format!("{base}.vs"), vs.code.as_slice()).unwrap();
                std::fs::write(format!("{base}.ps"), psh.code.as_slice()).unwrap();
            }
            let elements = db.elements(&vs.tail);
            let (el, stride, vb, ib) = match vertex_data(api, &elements, &ps, factor, right, up) {
                Ok(x) => x,
                Err(err) => {
                    println!("{}: {err}", api.name());
                    continue;
                }
            };
            let block = db.param(prog.block2);
            let constants = query::block_constants(block, false);
            let name = |b: &[u8]| b.iter().map(|&c| char::from(c)).collect::<String>();
            let vals: HashMap<&str, [f32; 4]> = named.iter().copied().collect();
            if std::env::var_os("EMITTER_VIEW_NAMES").is_some() {
                for (label, b) in [
                    ("block", block),
                    ("vs", db.param(vs.param)),
                    ("ps", db.param(psh.param)),
                ] {
                    let l: Vec<String> = query::block_constants(b, false)
                        .iter()
                        .map(|c| format!("{}@{}={:?}", name(c.name), c.register, c.values))
                        .collect();
                    println!("{} {label} constants: {}", api.name(), l.join(" "));
                }
            }
            let material: Vec<(u8, [f32; 4])> = constants
                .iter()
                .map(|c| (c.register, vals.get(name(c.name).as_str()).copied().unwrap_or(c.values)))
                .collect();
            let vs_extra: Vec<(u8, [f32; 4])> = query::block_constants(db.param(vs.param), false)
                .iter()
                .filter_map(|c| vals.get(name(c.name).as_str()).map(|v| (c.register, *v)))
                .collect();
            let ps_extra: Vec<(u8, [f32; 4])> = query::block_constants(db.param(psh.param), false)
                .iter()
                .filter_map(|c| vals.get(name(c.name).as_str()).map(|v| (c.register, *v)))
                .collect();
            let engine: HashMap<u32, String> = query::block_engine_textures(block, false)
                .iter()
                .map(|(n, s)| (u32::from(*s), name(n)))
                .collect();
            let ps_reflect = Arc::new(dxbc::reflect(&psh.code));
            let vs_reflect = Arc::new(dxbc::reflect(&vs.code));
            let mut textures = Vec::new();
            let mut cache = TextureFiles::new();
            // textures by point (a Dx9 shader's constant table lists its samplers, not textures)
            for r in ps_reflect
                .resources
                .iter()
                .filter(|r| r.kind == 2 || (api == Api::Dx9 && r.kind == 3))
            {
                if textures.iter().any(|(p, _): &(u32, String)| *p == r.point) {
                    continue;
                }
                // the block's engine name for the point, else the shader's own (a translated program's block names
                // the source's sampler points)
                let n = engine.get(&r.point).cloned().unwrap_or_else(|| {
                    let n = r.name.strip_prefix("texture_").unwrap_or(&r.name);
                    n.strip_prefix("sampler_").unwrap_or(n).to_owned()
                });
                let low = n.to_lowercase();
                let atlas = if low.contains("depthbuffer") {
                    Some(bc2_render::water::DEPTH.to_owned())
                } else if low.contains("basetexture") {
                    texture.clone()
                } else if low.contains("normaltexture") {
                    normals.clone()
                } else {
                    None
                };
                if let Some(t) = atlas
                    && (t == bc2_render::water::DEPTH || material::texture(&files, &mut cache, &t).is_some())
                {
                    textures.push((r.point, t));
                }
            }
            let mut vs_textures = Vec::new();
            for r in vs_reflect
                .resources
                .iter()
                .filter(|r| r.kind == 2 || (api == Api::Dx9 && r.kind == 3))
            {
                if r.name.to_lowercase().contains("particlevertexshadowmap")
                    && !vs_textures.iter().any(|(p, _): &(u32, String)| *p == r.point)
                {
                    vs_textures.push((r.point, SHADOW_MAP.to_owned()));
                }
            }
            let names: Vec<(u32, u32, String)> = ps_reflect
                .resources
                .iter()
                .map(|r| {
                    (
                        r.point,
                        r.kind,
                        engine.get(&r.point).cloned().unwrap_or_else(|| r.name.clone()),
                    )
                })
                .collect();
            println!("{} resources {names:?}", api.name());
            let state = RenderState::of(prog.state.0, prog.state.1);
            let draw = Draw {
                part: em.clone(),
                entry: entry.clone(),
                program: k,
                vs: Arc::clone(&vs.code),
                ps: Arc::clone(&psh.code),
                vs_reflect,
                ps_reflect,
                elements: el,
                vertex_offset: 0,
                stride,
                index_count: (ib.len() / 4) as u32,
                first_index: 0,
                kind: 0,
                bones: Some(tv.clone()),
                material,
                vs_extra,
                ps_extra,
                named: material::engine_named(&constants),
                ps_window: query::block_registers(block),
                textures: textures.clone(),
                vs_textures: vs_textures.clone(),
                samplers: db.samplers(db.param(psh.param)),
                vs_samplers: db.samplers(db.param(vs.param)),
                class: material::draw_class(state.as_ref(), &psh.code),
                state,
                centre: None,
                bounds: None,
            };
            let prepared = Arc::new(Prepared {
                mesh: em.clone(),
                draws: vec![draw],
                notes: Vec::new(),
                vertices: Arc::new(vb),
                indices: Arc::new(ib),
                wide: true,
                bounds: None,
                shader_set: String::new(),
                lods: Vec::new(),
            });
            light.insert("g_screenSizeInv".into(), vec![1.0 / w as f32, 1.0 / h as f32, 0.0, 0.0]);
            let inst = [Instance {
                prepared,
                world: IDENTITY,
            }];
            let frame = Frame {
                width: w,
                height: h,
                clear: [0.0; 4],
                draws: draw_calls_offset(&inst, &light, &cam, [w, h], api.pixel_offset()),
                ..Frame::default()
            };
            let mut dev = Renderer::new(api, false).unwrap();
            let r = match dev.render(&frame, &cache, &raw) {
                Ok(r) => r,
                Err(err) => {
                    println!("{}: render: {err}", api.name());
                    continue;
                }
            };
            let nan = r.hdr.iter().filter(|v| !v.is_finite()).count();
            // the HDR picture as it is (no exposure: the particles' own colour over black), clamped
            let rgba: Vec<u8> = r
                .hdr
                .chunks_exact(4)
                .flat_map(|c| {
                    [c[0], c[1], c[2]]
                        .map(|x| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8)
                        .into_iter()
                        .chain([255])
                })
                .collect();
            let sum: f64 = r.hdr.chunks_exact(4).map(|c| f64::from(c[0] + c[1] + c[2])).sum();
            let tag = format!("{stem}_{}_{}", short_name(em), api.name());
            qa::save_png(&out.join(format!("{tag}.png")), w, h, &rgba).unwrap();
            // the raw HDR for the A/B
            let bytes: Vec<u8> = r.hdr.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(out.join(format!("{tag}.hdr32")), bytes).unwrap();
            let line = format!(
                "{tag}: {entry} program {k} layout {kind} ({:?}) textures {:?} vs textures {vs_textures:?} draws {} refused {:?} NaN {nan} hdr sum {sum:.3} drawn px {}",
                prog.layout(),
                textures,
                r.draws,
                r.refused,
                r.mask().iter().filter(|&&m| m).count()
            );
            let _ = post;
            println!("{line}");
            writeln!(report, "{line}").unwrap();
        }
        named.truncate(named.len() - 11);
    }
    std::fs::write(out.join(format!("{stem}_emitters.txt")), report).unwrap();
}

fn short_name(p: &str) -> String {
    p.rsplit('/').next().unwrap_or(p).to_lowercase()
}
