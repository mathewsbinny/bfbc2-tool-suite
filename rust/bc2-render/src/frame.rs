//! A frame: the camera, the engine constants each shader is given (`renderqa.cbuffer`: engine values by name, the
//! material's constants by register inside the shader's own `constants` array) and the draw list in the renderer's
//! order (`renderqa.draw_order`: opaque, then alpha-tested, then blended back to front).
//!
//! Matrices are row by row for column vectors (`clip = M * p`), as the harness writes them into `$Globals`.

use std::sync::Arc;

use crate::dxbc::Reflection;
use crate::material::{BLENDED, Draw, Element, Prepared, RenderState, identity_bones};
use crate::post::Pass;
use crate::weather::Values;

/// A 4 x 4 matrix, row by row.
pub type Mat = [f64; 16];

/// The identity.
pub const IDENTITY: Mat = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// `a * b`.
#[must_use]
pub fn mul(a: &Mat, b: &Mat) -> Mat {
    let mut out = [0.0; 16];
    for (k, o) in out.iter_mut().enumerate() {
        let (r, c) = (k / 4, k % 4);
        *o = (0..4)
            .map(|i| a.get(r * 4 + i).copied().unwrap_or(0.0) * b.get(i * 4 + c).copied().unwrap_or(0.0))
            .sum();
    }
    out
}

/// An entity's stored transform (rows right, up, forward, translation: a row vector times it) as a matrix for column
/// vectors (its transpose). Only the 4 x 3 part is the transform: the fourth value of each stored row is padding
/// (often DICE's uninitialised -431602080), so the bottom row is (0, 0, 0, 1).
#[must_use]
pub fn from_rows(m: &[f64; 16]) -> Mat {
    let mut out = [0.0; 16];
    for (k, o) in out.iter_mut().enumerate().take(12) {
        *o = m.get((k % 4) * 4 + k / 4).copied().unwrap_or(0.0);
    }
    out[15] = 1.0;
    out
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: [f64; 3]) -> [f64; 3] {
    let l = dot(a, a).sqrt().max(1e-12);
    a.map(|v| v / l)
}

/// A perspective camera as the game's: view space x right, y up, z forward; Direct3D depth 0 at near, 1 at far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Where it is.
    pub eye: [f64; 3],
    /// Right.
    pub right: [f64; 3],
    /// Up.
    pub up: [f64; 3],
    /// Forward (where it looks).
    pub forward: [f64; 3],
    /// Vertical field of view, radians.
    pub fov: f64,
    /// Width / height.
    pub aspect: f64,
    /// Near plane.
    pub near: f64,
    /// Far plane.
    pub far: f64,
}

impl Camera {
    /// Looking from `eye` at `target` (`renderqa.look`; right = forward x up).
    #[must_use]
    pub fn look(eye: [f64; 3], target: [f64; 3], fov: f64, near: f64, far: f64, aspect: f64) -> Self {
        let forward = norm(sub(target, eye));
        let right = norm(cross(forward, [0.0, 1.0, 0.0]));
        let up = cross(right, forward);
        Self {
            eye,
            right,
            up,
            forward,
            fov,
            aspect,
            near,
            far,
        }
    }

    /// The harness's orbit around bounds (`renderqa.camera`): azimuth 0 looks at the front (from +z), elevation up
    /// from the horizon; 45 degrees, near / far from the bounds' radius.
    #[must_use]
    pub fn orbit(lo: [f32; 3], hi: [f32; 3], azimuth: f64, elevation: f64) -> Self {
        let lo = lo.map(f64::from);
        let hi = hi.map(f64::from);
        let centre = [
            f64::midpoint(lo[0], hi[0]),
            f64::midpoint(lo[1], hi[1]),
            f64::midpoint(lo[2], hi[2]),
        ];
        let d = sub(hi, lo);
        let radius = (dot(d, d).sqrt() / 2.0).max(0.05);
        let (az, el) = (azimuth.to_radians(), elevation.to_radians());
        let dir = [el.cos() * az.sin(), el.sin(), el.cos() * az.cos()];
        let eye = [
            centre[0] + radius * 2.4 * dir[0],
            centre[1] + radius * 2.4 * dir[1],
            centre[2] + radius * 2.4 * dir[2],
        ];
        Self::look(eye, centre, 45f64.to_radians(), radius * 0.05, radius * 10.0, 1.0)
    }

    /// The view matrix (rows right, up, forward; then the eye moved to the origin).
    #[must_use]
    pub fn view(&self) -> Mat {
        let (r, u, f, e) = (self.right, self.up, self.forward, self.eye);
        [
            r[0],
            r[1],
            r[2],
            -dot(r, e),
            u[0],
            u[1],
            u[2],
            -dot(u, e),
            f[0],
            f[1],
            f[2],
            -dot(f, e),
            0.0,
            0.0,
            0.0,
            1.0,
        ]
    }

    /// The projection (`renderqa.look`, with the aspect).
    #[must_use]
    pub fn projection(&self) -> Mat {
        let t = 1.0 / (self.fov / 2.0).tan();
        let (n, f) = (self.near, self.far);
        let mut p = [0.0; 16];
        p[0] = t / self.aspect.max(1e-6);
        p[5] = t;
        p[10] = f / (f - n);
        p[11] = -n * f / (f - n);
        p[14] = 1.0;
        p
    }

    /// Projection times view.
    #[must_use]
    pub fn view_proj(&self) -> Mat {
        mul(&self.projection(), &self.view())
    }
}

fn floats(m: &Mat) -> Vec<f32> {
    m.iter().map(|&v| v as f32).collect()
}

/// The registers `[first, end)` of a shader's `$Globals` that hold its material (RNDR-DRAW-8, round R5e): the shader's
/// own `constants` array (every DICE program's: the block header's window is the same registers), else `block`, the
/// window its parameter block's header gives ([`bc2_formats::shaderdb::query::block_registers`]): OPFOR's translated
/// BF1943 water reads its material in `waterMaterial`.
#[must_use]
pub fn material_window(r: &Reflection, block: Option<[u8; 2]>) -> Option<(usize, usize)> {
    r.var("constants")
        .map(|v| (v.offset as usize / 16, (v.offset + v.size) as usize / 16))
        .or_else(|| block.map(|[a, b]| (usize::from(a), usize::from(b))))
}

/// A shader's `$Globals` (`renderqa.cbuffer` / `strip_cbuffer`): engine values by name; the material's constants by
/// register, only inside the shader's material registers ([`material_window`]; `block`: its block header's); then
/// `extra` at their registers (the engine-named block constants of a terrain shader).
#[must_use]
pub fn cbuffer(
    r: &Reflection,
    values: &Values,
    material: &[(u8, [f32; 4])],
    block: Option<[u8; 2]>,
    extra: &[(u8, [f32; 4])],
) -> Vec<u8> {
    let mut buf = vec![0f32; r.globals_size() / 4];
    let constants = material_window(r, block);
    for v in &r.globals {
        let Some(x) = values.get(&v.name) else { continue };
        let at = v.offset as usize / 4;
        for (d, s) in buf.iter_mut().skip(at).take(v.size as usize / 4).zip(x) {
            *d = *s;
        }
    }
    let mut put = |reg: u8, vals: &[f32; 4]| {
        for (d, s) in buf.iter_mut().skip(usize::from(reg) * 4).take(4).zip(vals) {
            *d = *s;
        }
    };
    if let Some((lo, hi)) = constants {
        for (reg, vals) in material {
            if (lo..hi).contains(&usize::from(*reg)) {
                put(*reg, vals);
            }
        }
    }
    for (reg, vals) in extra {
        put(*reg, vals);
    }
    buf.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// One draw call of a frame.
#[derive(Debug, Clone)]
pub struct DrawCall {
    /// Vertex shader code.
    pub vs: Arc<Vec<u8>>,
    /// Pixel shader code.
    pub ps: Arc<Vec<u8>>,
    /// Input layout: stream 0, and stream 1 for an instanced program (its per-instance world rows).
    pub elements: Vec<Element>,
    /// An instanced program's one instance (stream 1, [`instance_data`]): its data and stride; `None` for the rest.
    pub instance: Option<(Arc<Vec<u8>>, u32)>,
    /// Vertex data.
    pub vertices: Arc<Vec<u8>>,
    /// Where the draw's vertices start.
    pub vertex_offset: u32,
    /// Bytes per vertex.
    pub stride: u32,
    /// Index data.
    pub indices: Arc<Vec<u8>>,
    /// 32-bit indices.
    pub wide: bool,
    /// Indices drawn.
    pub index_count: u32,
    /// First index.
    pub first_index: u32,
    /// The vertex shader's `$Globals`.
    pub cb_vs: Vec<u8>,
    /// The pixel shader's `$Globals`.
    pub cb_ps: Vec<u8>,
    /// Pixel shader samplers: (register, `D3D11_SAMPLER_DESC`).
    pub samplers: Vec<(u32, Vec<u8>)>,
    /// Vertex shader samplers (else the pixel shader's).
    pub vs_samplers: Vec<(u32, Vec<u8>)>,
    /// Pixel shader textures: (t slot, texture key).
    pub textures: Vec<(u32, String)>,
    /// Vertex shader textures (else the pixel shader's).
    pub vs_textures: Vec<(u32, String)>,
    /// The program's render state.
    pub state: Option<RenderState>,
    /// The draw class (the order; the coverage stencil).
    pub class: u8,
}

/// A frame: its size, clear colour and draw calls in order, and the engine's passes around them.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The clear colour (HDR).
    pub clear: [f32; 4],
    /// The draws.
    pub draws: Vec<DrawCall>,
    /// The scene's linear depth (`DepthBuffer`), made before the first draw that reads its output.
    pub depth_pass: Option<Pass>,
    /// The post-process after the draws; the last pass's output (RGBA8) is read back as [`Rendered::ldr`].
    pub post: Vec<Pass>,
}

/// A prepared mesh placed in the world.
#[derive(Debug, Clone)]
pub struct Instance {
    /// The mesh.
    pub prepared: Arc<Prepared>,
    /// Its world matrix.
    pub world: Mat,
}

/// The engine's per-draw values: bones (`renderqa.bone_values`). A bone-transformed (kind 1) or skinned (4) program
/// takes the instance's placement from its bones alone - DICE's vertex shaders for them place a vertex with
/// `boneMatrices[index]` and then `viewProjMatrix`, no `worldMatrix` (an Overgrowth tree's reads only its translation,
/// for the wind's phase) - so each bone is the world matrix times the bone at rest (the harness drew one mesh at the
/// origin, where the two are the same).
fn bone_values(d: &Draw, world: &Mat, v: &mut Values) {
    let rows: Vec<[f32; 4]> = if d.kind == 9 {
        vec![[1.0; 4]; 180] // a destructible composite: boneMatrices[i].x > 0 shows part i
    } else {
        let rest = d.bones.clone().unwrap_or_else(identity_bones);
        if matches!(d.kind, 1 | 4) && *world != IDENTITY {
            placed_bones(&rest, world)
        } else {
            rest
        }
    };
    let flat: Vec<f32> = rows.iter().flatten().copied().collect();
    v.insert("boneMatrices".into(), flat.clone());
    v.insert("boneVectors".into(), flat);
}

/// Bones at rest (3 rows of a 3 x 4 `[R | t]` each) placed by a world matrix: `W * B` per bone, its first three rows.
#[must_use]
pub fn placed_bones(rest: &[[f32; 4]], world: &Mat) -> Vec<[f32; 4]> {
    let w = |r: usize, c: usize| world.get(r * 4 + c).copied().unwrap_or(0.0);
    rest.chunks(3)
        .flat_map(|b| {
            let bone = |r: usize, c: usize| f64::from(b.get(r).and_then(|row| row.get(c)).copied().unwrap_or(0.0));
            (0..3).map(move |r| {
                [0, 1, 2, 3].map(|c| {
                    let t = if c == 3 { w(r, 3) } else { 0.0 };
                    ((0..3).map(|k| w(r, k) * bone(k, c)).sum::<f64>() + t) as f32
                })
            })
        })
        .collect()
}

/// `DXGI_FORMAT_R32G32B32A32_FLOAT`: instance world rows as floats (the `StreamInstancingFloat` layouts).
const ROW_FLOAT4: u32 = 2;
/// `DXGI_FORMAT_R16G16B16A16_FLOAT`: instance world rows as halves (the `StreamInstancingHalf` layouts; a PC
/// database holds both, BF1943's undergrowth programs one of each).
const ROW_HALF4: u32 = 10;

/// A float as a half (round to nearest; the tiny values a half would hold as subnormals become zero).
fn half(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    if b & 0x7fff_ffff > 0x7f80_0000 {
        return sign | 0x7e00;
    }
    let exp = i64::from((b >> 23) & 0xff) - 127 + 15;
    let man = i64::from(b & 0x7f_ffff) + 0x1000;
    let (exp, man) = if man & 0x80_0000 == 0 { (exp, man) } else { (exp + 1, 0) };
    if exp >= 31 {
        sign | 0x7c00
    } else if exp <= 0 {
        sign
    } else {
        sign | ((exp as u16) << 10) | ((man >> 13) as u16 & 0x3ff)
    }
}

/// An instanced program's one instance (round RX-TOOLS-1, spec SHDB-KEY-1: key byte `0x34`; the engine draws
/// undergrowth and other repeated meshes only with such programs): stream 1's per-instance elements, in offset order,
/// are the instance's world rows 0, 1 and 2 (the `[R | t]` rows, as a bone's), each written at its element's offset
/// as `float4` or `half4`; `(data, stride)`. `None` when the layout has no per-instance element, or one in another
/// format.
#[must_use]
pub fn instance_data(elements: &[Element], world: &Mat) -> Option<(Arc<Vec<u8>>, u32)> {
    let mut rows: Vec<&Element> = elements.iter().filter(|e| e.slot == 1).collect();
    if rows.is_empty() || rows.iter().any(|e| e.format != ROW_FLOAT4 && e.format != ROW_HALF4) {
        return None;
    }
    rows.sort_by_key(|e| e.offset);
    let size = |e: &Element| if e.format == ROW_FLOAT4 { 16 } else { 8 };
    let stride = rows.iter().map(|e| e.offset + size(e)).max()?;
    let mut data = vec![0u8; stride as usize];
    for (r, e) in rows.iter().enumerate().take(3) {
        for c in 0..4 {
            let v = world.get(r * 4 + c).copied().unwrap_or(0.0) as f32;
            if e.format == ROW_FLOAT4 {
                let at = e.offset as usize + c * 4;
                data.get_mut(at..at + 4)?.copy_from_slice(&v.to_le_bytes());
            } else {
                let at = e.offset as usize + c * 2;
                data.get_mut(at..at + 2)?.copy_from_slice(&half(v).to_le_bytes());
            }
        }
    }
    Some((Arc::new(data), stride))
}

/// The draw calls of placed meshes seen by a camera, in the renderer's order: opaque, alpha-tested, then blended
/// farthest first (by each part's centre), the given order among equals.
#[must_use]
pub fn draw_calls(instances: &[Instance], light: &Values, cam: &Camera, size: [u32; 2]) -> Vec<DrawCall> {
    draw_calls_offset(instances, light, cam, size, [0.0, 0.0])
}

/// [`draw_calls`] with the projection moved by `halves` half pixels of `size` (x right, y up; round RQ-DX9, spec
/// RNDR-DX9-2: `d3d9::HALF_PIXEL`, half a pixel left and up, puts Direct3D 9's pixel centres on Direct3D 10's):
/// clip x gains `w * halves.x / width`, clip y `w * halves.y / height`, in every matrix the shaders are given.
#[must_use]
pub fn draw_calls_offset(
    instances: &[Instance],
    light: &Values,
    cam: &Camera,
    size: [u32; 2],
    halves: [f64; 2],
) -> Vec<DrawCall> {
    let mut shift = IDENTITY;
    shift[3] = halves[0] / f64::from(size[0].max(1));
    shift[7] = halves[1] / f64::from(size[1].max(1));
    let vp = mul(&shift, &cam.view_proj());
    let mut base = light.clone();
    base.insert("viewProjMatrix".into(), floats(&vp));
    base.insert("viewMatrix".into(), floats(&cam.view()));
    base.insert(
        "cameraPos".into(),
        vec![cam.eye[0] as f32, cam.eye[1] as f32, cam.eye[2] as f32, 0.0],
    );
    let inv = vec![1.0 / size[0].max(1) as f32, 1.0 / size[1].max(1) as f32, 0.0, 0.0];
    base.insert("invScreenSize".into(), inv.clone());
    base.insert("g_screenSizeInv".into(), inv);
    let depth = crate::water::depth_factors(cam.near, cam.far);
    base.insert("g_depthScaleFactors".into(), depth.to_vec());
    base.insert("g_depthFactors".into(), vec![depth[0], depth[1], depth[0], depth[1]]);
    if let Some(d) = light.get("outdoorLightDir") {
        base.insert("sunDir".into(), d.clone());
    }
    let mut keyed = Vec::new();
    // one map for every draw: the per-instance and per-draw values are written over the last ones
    let mut vals = base;
    for inst in instances {
        vals.insert("worldMatrix".into(), floats(&inst.world));
        vals.insert("worldViewProjMatrix".into(), floats(&mul(&vp, &inst.world)));
        let p = &inst.prepared;
        for d in &p.draws {
            let far = match (d.class, d.centre) {
                (BLENDED, Some(c)) => {
                    let w = &inst.world;
                    let c = [0, 1, 2].map(|r| {
                        (0..3)
                            .map(|k| {
                                w.get(r * 4 + k).copied().unwrap_or(0.0) * f64::from(c.get(k).copied().unwrap_or(0.0))
                            })
                            .sum::<f64>()
                            + w.get(r * 4 + 3).copied().unwrap_or(0.0)
                    });
                    let e = sub(c, cam.eye);
                    dot(e, e).sqrt()
                }
                _ => 0.0,
            };
            bone_values(d, &inst.world, &mut vals);
            // an instanced program is placed by its instance's rows: its `worldMatrix` is the identity, so the
            // placement is applied once whichever of the two the shader multiplies by
            let instance = instance_data(&d.elements, &inst.world);
            if instance.is_some() {
                vals.insert("worldMatrix".into(), floats(&IDENTITY));
                vals.insert("worldViewProjMatrix".into(), floats(&vp));
            }
            let named: Vec<(u8, [f32; 4])> = d
                .named
                .iter()
                .filter_map(|(reg, n)| {
                    let v = vals.get(n)?;
                    Some((*reg, [0, 1, 2, 3].map(|k| v.get(k).copied().unwrap_or(0.0))))
                })
                .collect();
            // the named values after the stored ones: written over them, inside each shader's material registers
            let material: Vec<(u8, [f32; 4])> = d.material.iter().chain(&named).copied().collect();
            let call = DrawCall {
                vs: Arc::clone(&d.vs),
                ps: Arc::clone(&d.ps),
                elements: d.elements.clone(),
                instance,
                vertices: Arc::clone(&p.vertices),
                vertex_offset: d.vertex_offset,
                stride: d.stride,
                indices: Arc::clone(&p.indices),
                wide: p.wide,
                index_count: d.index_count,
                first_index: d.first_index,
                cb_vs: cbuffer(&d.vs_reflect, &vals, &material, None, &d.vs_extra),
                cb_ps: cbuffer(&d.ps_reflect, &vals, &material, d.ps_window, &d.ps_extra),
                samplers: d.samplers.clone(),
                vs_samplers: d.vs_samplers.clone(),
                textures: d.textures.clone(),
                vs_textures: d.vs_textures.clone(),
                state: d.state,
                class: d.class,
            };
            if call.instance.is_some() {
                vals.insert("worldMatrix".into(), floats(&inst.world));
                vals.insert("worldViewProjMatrix".into(), floats(&mul(&vp, &inst.world)));
            }
            keyed.push(((d.class, -far), call));
        }
    }
    // a stable sort keeps the given order among equals
    keyed.sort_by(|a, b| a.0.0.cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)));
    keyed.into_iter().map(|(_, c)| c).collect()
}

/// Whether a world point is hidden behind what a frame drew (round R5d: the editor's labels on the game view): the
/// point projected with the frame's camera onto its depth (`size`, row by row, Direct3D depth), each depth taken back
/// to a view distance; hidden when every pixel of the 3 x 3 around it lies nearer than the point by more than a
/// margin (half a metre, or 2 % of the distance). `None` when the point is behind the camera or off the frame.
#[must_use]
pub fn occluded(cam: &Camera, size: [u32; 2], depth: &[f32], p: [f64; 3]) -> Option<bool> {
    let vp = cam.view_proj();
    let q = [p[0], p[1], p[2], 1.0];
    let row = |r: usize| {
        q.iter()
            .enumerate()
            .map(|(k, c)| vp.get(r * 4 + k).copied().unwrap_or(0.0) * c)
            .sum::<f64>()
    };
    let (x, y, w) = (row(0), row(1), row(3));
    if w <= cam.near {
        return None;
    }
    let (sx, sy) = (
        f64::midpoint(x / w, 1.0) * f64::from(size[0]),
        (1.0 - y / w) * 0.5 * f64::from(size[1]),
    );
    if sx < 0.0 || sy < 0.0 || sx >= f64::from(size[0]) || sy >= f64::from(size[1]) {
        return None;
    }
    let (n, f) = (cam.near, cam.far);
    let q = f / (f - n);
    let dist = |z: f64| if z >= 1.0 { f } else { n * q / (q - z).max(1e-12) };
    let at = w; // the point's view depth (the projection's w is its distance along the view axis)
    let margin = (0.02 * at).max(0.5);
    let (cx, cy) = (sx as i64, sy as i64);
    let mut nearer = 0;
    let mut seen = 0;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (px, py) = (cx + dx, cy + dy);
            if px < 0 || py < 0 || px >= i64::from(size[0]) || py >= i64::from(size[1]) {
                continue;
            }
            let Some(&z) = depth.get(py as usize * size[0] as usize + px as usize) else {
                continue;
            };
            seen += 1;
            if dist(f64::from(z)) < at - margin {
                nearer += 1;
            }
        }
    }
    Some(seen > 0 && nearer == seen)
}

/// A frame drawn and read back.
#[derive(Debug, Clone, Default)]
pub struct Rendered {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// RGBA, 32-bit float, row by row.
    pub hdr: Vec<f32>,
    /// Depth (1: nothing drawn).
    pub depth: Vec<f32>,
    /// The draw class last to keep each pixel (0: nothing drawn).
    pub classes: Vec<u8>,
    /// The post-processed picture (RGBA8), when the frame has a post-process.
    pub ldr: Vec<u8>,
    /// Draw calls made.
    pub draws: usize,
    /// The draws the device refused and left out, one line each (Direct3D 11's `CreateInputLayout` refusing the
    /// vertex shader's inputs; round RX-TOOLS-1): the rest of the frame is drawn.
    pub refused: Vec<String>,
    /// Seconds spent on the post-process passes (their submit; the GPU's time is in `readback`).
    pub post: f64,
    /// Seconds spent making the draw calls (objects made on first use included).
    pub submit: f64,
    /// Seconds spent waiting for the GPU and reading back.
    pub readback: f64,
}

impl Rendered {
    /// Where something was drawn.
    #[must_use]
    pub fn mask(&self) -> Vec<bool> {
        self.classes.iter().map(|&c| c > 0).collect()
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::chunks_exact_to_as_chunks,
    clippy::trivially_copy_pass_by_ref,
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::expect_used
)]
mod tests {
    use super::*;
    use crate::dxbc::Var;

    #[test]
    fn transforms_and_cameras() {
        let a = [
            2.0, 0.0, 0.0, 1.0, 0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        assert_eq!(mul(&IDENTITY, &a), a);
        // a stored transform's translation row becomes the column
        let mut rows = IDENTITY;
        rows[12] = 5.0;
        rows[3] = -431_602_080.0;
        rows[15] = -431_602_080.0;
        let w = from_rows(&rows);
        assert!((w[3] - 5.0).abs() < 1e-12);
        assert_eq!(&w[12..], &[0.0, 0.0, 0.0, 1.0]);
        let cam = Camera::look([0.0, 0.0, -10.0], [0.0; 3], 1.0, 1.0, 100.0, 1.0);
        let vp = cam.view_proj();
        // the target lands at the centre, at depth between 0 and 1
        let p = [0.0, 0.0, 0.0, 1.0];
        let clip: Vec<f64> = (0..4).map(|r| (0..4).map(|c| vp[r * 4 + c] * p[c]).sum()).collect();
        assert!(clip[0].abs() < 1e-9 && clip[1].abs() < 1e-9);
        let z = clip[2] / clip[3];
        assert!(z > 0.0 && z < 1.0);
        // right = forward x up: looking along +z, right is -x (the game's right-handed data)
        assert!((cam.right[0] + 1.0).abs() < 1e-12);
    }

    // spec: RNDR-VIEW-1
    #[test]
    fn a_point_behind_drawn_depth_is_occluded() {
        let cam = Camera::look([0.0, 0.0, -10.0], [0.0; 3], 1.0, 1.0, 100.0, 1.0);
        let size = [9, 9];
        // a wall 5 m from the camera across the whole frame
        let (n, f) = (1.0f64, 100.0f64);
        let wall = (f / (f - n) - n * f / ((f - n) * 5.0)) as f32;
        let depth = vec![wall; 81];
        assert_eq!(occluded(&cam, size, &depth, [0.0, 0.0, 0.0]), Some(true));
        // in front of the wall, or nothing drawn: seen
        assert_eq!(occluded(&cam, size, &depth, [0.0, 0.0, -6.0]), Some(false));
        assert_eq!(occluded(&cam, size, &[1.0; 81], [0.0, 0.0, 0.0]), Some(false));
        // just behind the wall, within the margin: seen
        assert_eq!(occluded(&cam, size, &depth, [0.0, 0.0, -4.7]), Some(false));
        // behind the camera or off the frame
        assert_eq!(occluded(&cam, size, &depth, [0.0, 0.0, -20.0]), None);
        assert_eq!(occluded(&cam, size, &depth, [50.0, 0.0, 0.0]), None);
    }

    #[test]
    fn bones_are_placed_by_the_world_matrix() {
        let mut w = IDENTITY;
        w[3] = 10.0; // translation x
        w[0] = 0.0; // a quarter turn about y: x' = z, z' = -x
        w[2] = 1.0;
        w[8] = -1.0;
        w[10] = 0.0;
        let rest = vec![[1.0, 0.0, 0.0, 2.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
        let b = placed_bones(&rest, &w);
        // the bone's own translation (2, 0, 0) turned to (0, 0, -2), then moved by (10, 0, 0)
        assert_eq!(b[0], [0.0, 0.0, 1.0, 10.0]);
        assert_eq!(b[2], [-1.0, 0.0, 0.0, -2.0]);
    }

    #[test]
    fn cbuffer_places_values_by_name_and_material_by_register() {
        let r = Reflection {
            globals: vec![
                Var {
                    name: "cameraPos".into(),
                    offset: 0,
                    size: 12,
                },
                Var {
                    name: "constants".into(),
                    offset: 32,
                    size: 32,
                },
            ],
            resources: Vec::new(),
        };
        let mut v = Values::new();
        v.insert("cameraPos".into(), vec![1.0, 2.0, 3.0, 9.0]);
        let floats = |b: Vec<u8>| -> Vec<f32> {
            b.chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect()
        };
        let material = [(1, [7.0; 4]), (2, [5.0; 4]), (9, [4.0; 4])];
        // the block's window does not move a shader's own `constants`
        for block in [None, Some([1, 2])] {
            let f = floats(cbuffer(&r, &v, &material, block, &[(1, [6.0; 4])]));
            assert_eq!(f.len(), 16);
            assert_eq!(&f[..4], &[1.0, 2.0, 3.0, 0.0]); // the size cuts the fourth
            assert_eq!(&f[4..8], &[6.0; 4]); // extra at its register
            assert_eq!(&f[8..12], &[5.0; 4]); // material inside constants
        }
    }

    #[test]
    fn a_shader_without_constants_takes_the_material_in_its_block_window() {
        // Wake's water (round R5e): `waterMaterial` at registers 2 - 3, the block header's window [2, 4)
        let r = Reflection {
            globals: vec![
                Var {
                    name: "cameraPos".into(),
                    offset: 0,
                    size: 16,
                },
                Var {
                    name: "waterMaterial".into(),
                    offset: 32,
                    size: 32,
                },
            ],
            resources: Vec::new(),
        };
        let v = Values::new();
        let material = [(0, [9.0; 4]), (3, [5.0; 4])];
        let f: Vec<f32> = cbuffer(&r, &v, &material, Some([2, 4]), &[])
            .chunks_exact(4)
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        assert_eq!(&f[..4], &[0.0; 4]); // outside the window: not written
        assert_eq!(&f[12..16], &[5.0; 4]);
        // no window: nothing of the material written (R5d's black sea)
        let none = cbuffer(&r, &v, &material, None, &[]);
        assert!(none.iter().all(|&b| b == 0));
    }

    /// An instanced program's stream-1 rows are the instance's world rows; a stream-0-only layout has no instance.
    #[test]
    fn an_instanced_layout_gets_the_world_rows() {
        let el = |semantic, format, slot, offset| Element {
            semantic,
            format,
            slot,
            offset,
            instance: u32::from(slot == 1),
            usage: crate::material::USAGE_TEXCOORD,
        };
        let mut world = IDENTITY;
        world[3] = 5.0;
        world[7] = -2.0;
        world[11] = 7.5;
        assert!(instance_data(&[el(0, 6, 0, 0)], &world).is_none());
        // the rows listed out of order: placed by offset
        let layout = [el(0, 6, 0, 0), el(10, 2, 1, 32), el(8, 2, 1, 0), el(9, 2, 1, 16)];
        let (data, stride) = instance_data(&layout, &world).unwrap();
        assert_eq!(stride, 48);
        let f: Vec<f32> = data.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        assert_eq!(f, [1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, -2.0, 0.0, 0.0, 1.0, 7.5]);
        // half rows (stride 24): 5.0 is 0x4500, -2.0 0xc000, 7.5 0x4780
        let halves = [el(4, 10, 1, 0), el(5, 10, 1, 8), el(6, 10, 1, 16)];
        let (data, stride) = instance_data(&halves, &world).unwrap();
        assert_eq!(stride, 24);
        let h: Vec<u16> = data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        assert_eq!(h, [0x3c00, 0, 0, 0x4500, 0, 0x3c00, 0, 0xc000, 0, 0, 0x3c00, 0x4780]);
        // another format is not written
        assert!(instance_data(&[el(8, 6, 1, 0)], &world).is_none());
    }
}
