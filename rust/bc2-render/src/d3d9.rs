//! The Direct3D 9 device (Direct3D 9Ex, round RQ-DX9) that draws a [`Frame`] of a level's Dx9 database - DICE's
//! shader model 3 programs - and reads it back, as [`crate::d3d::Device`] draws Dx10 / 11's (spec RNDR-DX9-2..4).
//!
//! - **Target:** a 32-bit float colour render target (`A32B32G32R32F`) and a `D24S8` depth-stencil buffer, on a
//!   hidden window's device (no swap chain is shown or presented). Each draw writes its draw class into the stencil
//!   where it keeps a pixel; after the draws a fixed-function quad per class copies the stencil into an `A8R8G8B8`
//!   target, read back as [`Rendered::classes`]. Depth is not read back ([`Rendered::depth`] is empty).
//! - **Constants:** a draw's `cb_vs` / `cb_ps` are its shaders' `c` register files ([`crate::dx9::reflect`]: a
//!   variable at register x 16), uploaded from `c0` (at most 256 vertex, 224 pixel registers).
//! - **Inputs:** the vertex declaration is the draw's elements (`D3DVERTEXELEMENT9`: stream, offset, `D3DDECLTYPE`,
//!   usage, usage index).
//! - **Samplers:** every stage first takes Direct3D 11's default sampler (trilinear, clamp: what an unset Dx10 / 11
//!   sampler is), then s0 the shadow map's (linear, clamp) and s1 trilinear anisotropic wrap, as the Dx11 device's
//!   defaults, then the program's own states ([`sampler_states`]). A texture stored with header flag bit 0 is read
//!   with `D3DSAMP_SRGBTEXTURE` (the Dx11 device's `_SRGB` views).
//! - **Shadow map:** s0 holds a 1 x 1 hardware shadow map (`D24X8` depth texture, cleared to depth 1: every `texldp`
//!   tap compares lit), or where the adapter cannot sample depth formats a 1 x 1 `R32F` of 1.0 (lit either way).
//! - **States:** the program's render state as on Dx11 ([`crate::material::RenderState`]: blend factors and ops are
//!   the same numbers in both APIs; culling with counter-clockwise front faces), and on Dx9 the alpha test the state
//!   word asks for (bit 0x10, reference byte +0x14, `GREATER`; alpha to coverage, which Direct3D 9 has not, as alpha
//!   test at 0.5) - Dx9 has no alpha test baked into its pixel shaders (SHDB-RS-2 is Dx10 / 11's).
//!
//! Rasterization follows Direct3D 9's pixel centres (half a pixel from Direct3D 10's); the caller moves the
//! projection by half a pixel ([`crate::frame::draw_calls_offset`], [`HALF_PIXEL`]) so that both APIs cover the same
//! pixels.
#![allow(
    unsafe_code,
    reason = "Direct3D 9 through the windows crate: every call is a foreign call"
)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::Graphics::Direct3D9::{
    D3D_SDK_VERSION, D3DADAPTER_IDENTIFIER9, D3DCUBEMAP_FACES, D3DDEVTYPE, D3DFORMAT, D3DLOCKED_RECT,
    D3DMULTISAMPLE_TYPE, D3DPOOL, D3DPRESENT_PARAMETERS, D3DPRIMITIVETYPE, D3DRENDERSTATETYPE, D3DRESOURCETYPE,
    D3DSAMPLERSTATETYPE, D3DSWAPEFFECT, D3DTEXTURESTAGESTATETYPE, D3DVERTEXELEMENT9, D3DVIEWPORT9, Direct3DCreate9Ex,
    IDirect3D9Ex, IDirect3DBaseTexture9, IDirect3DDevice9Ex, IDirect3DIndexBuffer9, IDirect3DPixelShader9,
    IDirect3DSurface9, IDirect3DVertexBuffer9, IDirect3DVertexDeclaration9, IDirect3DVertexShader9,
};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP};
use windows::core::{Interface, w};

use crate::error::RenderError;
use crate::frame::{DrawCall, Frame, Rendered};
use crate::material::{Element, TextureFiles};
use crate::terrain::RawTexture;
use crate::{f32_at, u32_at};

/// The clip-space move that puts Direct3D 9's pixel centres where Direct3D 10's are, in half pixels: x half a pixel
/// left, y half a pixel up ([`crate::frame::draw_calls_offset`] scales it by the target's size).
pub const HALF_PIXEL: [f64; 2] = [-1.0, 1.0];

// Direct3D 9's numbers (d3d9types.h), named where used
const FMT_A8R8G8B8: u32 = 21;
const FMT_L8: u32 = 50;
const FMT_D24S8: u32 = 75;
const FMT_D24X8: u32 = 77;
const FMT_L16: u32 = 81;
const FMT_A16B16G16R16F: u32 = 113;
const FMT_R32F: u32 = 114;
const FMT_A32B32G32R32F: u32 = 116;
const FMT_A8B8G8R8: u32 = 32;
const fn fourcc(c: [u8; 4]) -> u32 {
    u32::from_le_bytes(c)
}
const FMT_DXT1: u32 = fourcc(*b"DXT1");
const FMT_DXT3: u32 = fourcc(*b"DXT3");
const FMT_DXT5: u32 = fourcc(*b"DXT5");

const POOL_DEFAULT: i32 = 0;
const POOL_SYSTEMMEM: i32 = 2;
const USAGE_DEPTHSTENCIL: u32 = 2;
const USAGE_WRITEONLY: u32 = 8;

const RS_ZENABLE: i32 = 7;
const RS_ZWRITEENABLE: i32 = 14;
const RS_ALPHATESTENABLE: i32 = 15;
const RS_SRCBLEND: i32 = 19;
const RS_DESTBLEND: i32 = 20;
const RS_CULLMODE: i32 = 22;
const RS_ZFUNC: i32 = 23;
const RS_ALPHAREF: i32 = 24;
const RS_ALPHAFUNC: i32 = 25;
const RS_ALPHABLENDENABLE: i32 = 27;
const RS_FOGENABLE: i32 = 28;
const RS_STENCILENABLE: i32 = 52;
const RS_STENCILFAIL: i32 = 53;
const RS_STENCILZFAIL: i32 = 54;
const RS_STENCILPASS: i32 = 55;
const RS_STENCILFUNC: i32 = 56;
const RS_STENCILREF: i32 = 57;
const RS_STENCILMASK: i32 = 58;
const RS_STENCILWRITEMASK: i32 = 59;
const RS_LIGHTING: i32 = 137;
const RS_COLORWRITEENABLE: i32 = 168;
const RS_BLENDOP: i32 = 171;
const RS_SRGBWRITEENABLE: i32 = 194;
const RS_SEPARATEALPHABLENDENABLE: i32 = 206;
const RS_SRCBLENDALPHA: i32 = 207;
const RS_DESTBLENDALPHA: i32 = 208;
const RS_BLENDOPALPHA: i32 = 209;

const CMP_EQUAL: u32 = 3;
const CMP_LESSEQUAL: u32 = 4;
const CMP_GREATER: u32 = 5;
const CMP_ALWAYS: u32 = 8;
const STENCILOP_KEEP: u32 = 1;
const STENCILOP_REPLACE: u32 = 3;
const CULL_NONE: u32 = 1;
const CULL_CW: u32 = 2;

const SAMP_ADDRESSU: i32 = 1;
const SAMP_ADDRESSV: i32 = 2;
const SAMP_ADDRESSW: i32 = 3;
const SAMP_BORDERCOLOR: i32 = 4;
const SAMP_MAGFILTER: i32 = 5;
const SAMP_MINFILTER: i32 = 6;
const SAMP_MIPFILTER: i32 = 7;
const SAMP_MIPMAPLODBIAS: i32 = 8;
const SAMP_MAXMIPLEVEL: i32 = 9;
const SAMP_MAXANISOTROPY: i32 = 10;
const SAMP_SRGBTEXTURE: i32 = 11;
const TEXF_POINT: u32 = 1;
const TEXF_LINEAR: u32 = 2;
const TEXF_ANISOTROPIC: u32 = 3;
const TADDRESS_WRAP: u32 = 1;
const TADDRESS_CLAMP: u32 = 3;
/// `D3DVERTEXTEXTURESAMPLER0`.
const VERTEX_SAMPLER0: u32 = 257;

/// The vertex shader's float registers (`vs_3_0`).
const VS_REGISTERS: usize = 256;
/// The pixel shader's float registers (`ps_3_0`).
const PS_REGISTERS: usize = 224;

fn err(what: &str) -> impl Fn(windows::core::Error) -> RenderError + '_ {
    move |e| RenderError::Device(format!("{what}: {e}"))
}

fn some<T>(v: Option<T>, what: &str) -> Result<T, RenderError> {
    v.ok_or_else(|| RenderError::Device(format!("{what}: nothing returned")))
}

/// A sampler's Direct3D 9 states: address u / v / w, border colour (ARGB), mag / min / mip filter, LOD bias (its
/// `f32` bits), most detailed mip, anisotropy.
pub type SamplerState9 = [u32; 10];

/// Direct3D 11's default sampler (trilinear, clamp, border white): an unset Dx10 / 11 sampler.
pub const DEFAULT_SAMPLER: SamplerState9 = [
    TADDRESS_CLAMP,
    TADDRESS_CLAMP,
    TADDRESS_CLAMP,
    0xffff_ffff,
    TEXF_LINEAR,
    TEXF_LINEAR,
    TEXF_LINEAR,
    0,
    0,
    1,
];

/// A program's stored sampler state as Direct3D 9 sampler states (spec RNDR-DX9-3).
///
/// - A Dx9 record ([`crate::dx9::sampler_states`], 7 bytes): min, mag and mip filters and the u / v / w address
///   modes as stored (Direct3D 9's own numbers), border white, no LOD bias, every mip, anisotropy 1 (none is
///   stored; DICE's Dx11 records say 1 too).
/// - A `D3D11_SAMPLER_DESC` (52 bytes): the filter's min / mag / mip bits (`0x10` / `0x04` / `0x01`, anisotropic
///   `0x40`; the comparison bit `0x80` dropped - Direct3D 9 compares in the depth texture itself), the address modes
///   (the same numbers in both APIs), the border colour, LOD bias, `MinLOD` as the most detailed mip and the
///   anisotropy.
#[must_use]
pub fn sampler_states(desc: &[u8]) -> SamplerState9 {
    if desc.len() == crate::dx9::SAMPLER_RECORD {
        let b = |k: usize| u32::from(desc.get(k).copied().unwrap_or(0));
        let filter = |v: u32| if (1..=3).contains(&v) { v } else { TEXF_POINT };
        let address = |v: u32| if (1..=5).contains(&v) { v } else { TADDRESS_CLAMP };
        return [
            address(b(3)),
            address(b(4)),
            address(b(5)),
            0xffff_ffff,
            filter(b(1)),
            filter(b(0)),
            if b(2) <= 2 { b(2) } else { TEXF_LINEAR },
            0,
            0,
            1,
        ];
    }
    let f = u32_at(desc, 0);
    let aniso = f & 0x40 != 0;
    let pick = |bit: u32| if f & bit != 0 { TEXF_LINEAR } else { TEXF_POINT };
    let address = |k: usize| match u32_at(desc, 4 + 4 * k) {
        a @ 1..=5 => a,
        _ => TADDRESS_CLAMP,
    };
    let c = |k: usize| (f32_at(desc, 28 + 4 * k).clamp(0.0, 1.0) * 255.0).round() as u32;
    let border = (c(3) << 24) | (c(0) << 16) | (c(1) << 8) | c(2);
    let min_lod = f32_at(desc, 44);
    [
        address(0),
        address(1),
        address(2),
        border,
        if aniso { TEXF_LINEAR } else { pick(0x04) },
        if aniso { TEXF_ANISOTROPIC } else { pick(0x10) },
        if aniso { TEXF_LINEAR } else { pick(0x01) },
        f32_at(desc, 16).to_bits(),
        if min_lod.is_finite() && min_lod > 0.0 {
            min_lod as u32
        } else {
            0
        },
        u32_at(desc, 20).clamp(1, 16),
    ]
}

/// The blend / alpha test / depth / culling render states of a draw (`D3DRENDERSTATETYPE`, value), as Dx11's
/// [`crate::material::RenderState`] maps to Direct3D 9 (module docs).
#[must_use]
pub fn render_states(state: Option<&crate::material::RenderState>, class: u8) -> Vec<(i32, u32)> {
    let mut out = vec![
        (RS_ZFUNC, CMP_LESSEQUAL),
        (RS_STENCILENABLE, 1),
        (RS_STENCILFUNC, CMP_ALWAYS),
        (RS_STENCILPASS, STENCILOP_REPLACE),
        (RS_STENCILFAIL, STENCILOP_KEEP),
        (RS_STENCILZFAIL, STENCILOP_KEEP),
        (RS_STENCILREF, u32::from(class)),
        (RS_STENCILMASK, 0xff),
        (RS_STENCILWRITEMASK, 0xff),
        (RS_COLORWRITEENABLE, 0xf),
    ];
    match state {
        None => out.extend([
            (RS_ZENABLE, 1),
            (RS_ZWRITEENABLE, 1),
            (RS_ALPHABLENDENABLE, 0),
            (RS_SEPARATEALPHABLENDENABLE, 0),
            (RS_ALPHATESTENABLE, 0),
            (RS_CULLMODE, CULL_NONE),
        ]),
        Some(st) => {
            let [(cs, cd, co), (a_s, ad, ao)] = st.factors();
            let test = st.alpha_test || st.alpha_to_coverage;
            let reference = if st.alpha_test { st.alpha_ref } else { 127 };
            out.extend([
                (RS_ZENABLE, u32::from(st.depth_test)),
                (RS_ZWRITEENABLE, u32::from(st.depth_write)),
                (RS_ALPHABLENDENABLE, u32::from(st.blend())),
                (RS_SRCBLEND, cs),
                (RS_DESTBLEND, cd),
                (RS_BLENDOP, co),
                (RS_SEPARATEALPHABLENDENABLE, u32::from(st.blend())),
                (RS_SRCBLENDALPHA, a_s),
                (RS_DESTBLENDALPHA, ad),
                (RS_BLENDOPALPHA, ao),
                (RS_ALPHATESTENABLE, u32::from(test)),
                (RS_ALPHAREF, reference),
                (RS_ALPHAFUNC, CMP_GREATER),
                // front faces counter-clockwise (the Dx11 device's FrontCounterClockwise): back faces are clockwise
                (RS_CULLMODE, if st.two_sided { CULL_NONE } else { CULL_CW }),
            ]);
        }
    }
    out
}

/// The hidden window the device is made on, destroyed last.
struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: the window this process made in `Device9::new`
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct Target {
    size: [u32; 2],
    rt: IDirect3DSurface9,
    ds: IDirect3DSurface9,
    read: IDirect3DSurface9,
    class_rt: IDirect3DSurface9,
    class_read: IDirect3DSurface9,
}

/// A texture on the device and whether it is read as sRGB.
#[derive(Clone)]
struct Tex {
    base: IDirect3DBaseTexture9,
    srgb: bool,
}

/// A cached vertex or index buffer.
enum Buffer {
    Vertex(IDirect3DVertexBuffer9),
    Index(IDirect3DIndexBuffer9),
}

/// A cached buffer and the data it was made from (kept alive: no other data takes its address while it is cached).
type Kept = (Buffer, Arc<Vec<u8>>);

/// The Direct3D 9Ex device and everything it keeps (module docs). Fields drop in order: the device before its window.
pub struct Device9 {
    dev: IDirect3DDevice9Ex,
    _d3d: IDirect3D9Ex,
    /// The adapter's description.
    pub adapter: String,
    /// The shadow map is a hardware depth texture (else an `R32F` of 1.0).
    pub hardware_shadow: bool,
    shadow: IDirect3DBaseTexture9,
    vs: HashMap<Vec<u8>, IDirect3DVertexShader9>,
    ps: HashMap<Vec<u8>, IDirect3DPixelShader9>,
    decls: HashMap<Vec<[u32; 6]>, IDirect3DVertexDeclaration9>,
    buffers: HashMap<(usize, usize, bool), Kept>,
    textures: HashMap<String, Option<Tex>>,
    target: Option<Target>,
    _window: Window,
}

impl Device9 {
    /// A Direct3D 9Ex device on the default adapter (hardware vertex processing), on a hidden 1 x 1 window.
    ///
    /// # Errors
    /// Direct3D 9Ex or its device could not be made.
    pub fn new() -> Result<Self, RenderError> {
        // SAFETY: a popup window of the system's STATIC class, never shown; every pointer is a local
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("bc2-render dx9"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(err("CreateWindowExW"))?;
        let window = Window(hwnd);
        // SAFETY: the SDK version of the headers
        let d3d = unsafe { Direct3DCreate9Ex(D3D_SDK_VERSION) }.map_err(err("Direct3DCreate9Ex"))?;
        let mut id = D3DADAPTER_IDENTIFIER9::default();
        // SAFETY: the out structure is a local
        let adapter = if unsafe { d3d.GetAdapterIdentifier(0, 0, &raw mut id) }.is_ok() {
            let b: Vec<u8> = id
                .Description
                .iter()
                .take_while(|&&c| c != 0)
                .map(|&c| c as u8)
                .collect();
            String::from_utf8_lossy(&b).into_owned()
        } else {
            String::new()
        };
        let mut pp = D3DPRESENT_PARAMETERS {
            BackBufferWidth: 1,
            BackBufferHeight: 1,
            BackBufferFormat: D3DFORMAT(FMT_A8R8G8B8),
            BackBufferCount: 1,
            MultiSampleType: D3DMULTISAMPLE_TYPE(0),
            MultiSampleQuality: 0,
            SwapEffect: D3DSWAPEFFECT(1),
            hDeviceWindow: hwnd,
            Windowed: true.into(),
            EnableAutoDepthStencil: false.into(),
            AutoDepthStencilFormat: D3DFORMAT(0),
            Flags: 0,
            FullScreen_RefreshRateInHz: 0,
            PresentationInterval: 0x8000_0000,
        };
        let mut dev = None;
        // SAFETY: the window made above; the parameters and out pointer are locals; windowed: no display mode
        unsafe {
            d3d.CreateDeviceEx(
                0,
                D3DDEVTYPE(1),
                hwnd,
                0x40 | 0x02 | 0x800,
                &raw mut pp,
                std::ptr::null_mut(),
                &raw mut dev,
            )
        }
        .map_err(err("CreateDeviceEx"))?;
        let dev: IDirect3DDevice9Ex = some(dev, "CreateDeviceEx")?;
        // SAFETY: a format query of the default adapter
        let hardware_shadow = unsafe {
            d3d.CheckDeviceFormat(
                0,
                D3DDEVTYPE(1),
                D3DFORMAT(22),
                USAGE_DEPTHSTENCIL,
                D3DRESOURCETYPE(3),
                D3DFORMAT(FMT_D24X8),
            )
        }
        .is_ok();
        let shadow = if hardware_shadow {
            Self::depth_shadow(&dev)?
        } else {
            Self::make_2d(&dev, 1, 1, FMT_R32F, &[(1f32.to_le_bytes().to_vec(), 4, 1)])?
        };
        Ok(Self {
            dev,
            _d3d: d3d,
            adapter,
            hardware_shadow,
            shadow,
            vs: HashMap::new(),
            ps: HashMap::new(),
            decls: HashMap::new(),
            buffers: HashMap::new(),
            textures: HashMap::new(),
            target: None,
            _window: window,
        })
    }

    /// A 1 x 1 `D24X8` depth texture cleared to depth 1.
    fn depth_shadow(dev: &IDirect3DDevice9Ex) -> Result<IDirect3DBaseTexture9, RenderError> {
        let mut t = None;
        // SAFETY: a valid description; out pointers are locals; the clear runs on the texture's own surface with a
        // 1 x 1 colour target, then the device's targets are reset by every render
        unsafe {
            dev.CreateTexture(
                1,
                1,
                1,
                USAGE_DEPTHSTENCIL,
                D3DFORMAT(FMT_D24X8),
                D3DPOOL(POOL_DEFAULT),
                &raw mut t,
                std::ptr::null_mut::<HANDLE>(),
            )
            .map_err(err("CreateTexture (shadow)"))?;
            let t = some(t, "CreateTexture (shadow)")?;
            let s = t.GetSurfaceLevel(0).map_err(err("GetSurfaceLevel (shadow)"))?;
            let mut rt = None;
            dev.CreateRenderTarget(
                1,
                1,
                D3DFORMAT(FMT_A8R8G8B8),
                D3DMULTISAMPLE_TYPE(0),
                0,
                false,
                &raw mut rt,
                std::ptr::null_mut::<HANDLE>(),
            )
            .map_err(err("CreateRenderTarget (shadow)"))?;
            dev.SetRenderTarget(0, &some(rt, "rt")?)
                .map_err(err("SetRenderTarget"))?;
            dev.SetDepthStencilSurface(&s).map_err(err("SetDepthStencilSurface"))?;
            dev.Clear(0, std::ptr::null(), 2, 0, 1.0, 0)
                .map_err(err("Clear (shadow)"))?;
            t.cast().map_err(err("cast"))
        }
    }

    /// A 2D texture in the default pool from its levels (data, row pitch, rows), through a system-memory copy.
    fn make_2d(
        dev: &IDirect3DDevice9Ex,
        w: u32,
        h: u32,
        format: u32,
        levels: &[(Vec<u8>, u32, u32)],
    ) -> Result<IDirect3DBaseTexture9, RenderError> {
        let n = levels.len() as u32;
        let (mut sys, mut def) = (None, None);
        // SAFETY: valid descriptions; each level locked, written row by row within its pitch and the source, unlocked
        unsafe {
            dev.CreateTexture(
                w,
                h,
                n,
                0,
                D3DFORMAT(format),
                D3DPOOL(POOL_SYSTEMMEM),
                &raw mut sys,
                std::ptr::null_mut::<HANDLE>(),
            )
            .map_err(err("CreateTexture (system)"))?;
            let sys = some(sys, "CreateTexture (system)")?;
            for (k, (data, pitch, rows)) in levels.iter().enumerate() {
                let mut r = D3DLOCKED_RECT::default();
                sys.LockRect(k as u32, &raw mut r, std::ptr::null::<RECT>(), 0)
                    .map_err(err("LockRect"))?;
                copy_rows(&r, data, *pitch, *rows);
                sys.UnlockRect(k as u32).map_err(err("UnlockRect"))?;
            }
            dev.CreateTexture(
                w,
                h,
                n,
                0,
                D3DFORMAT(format),
                D3DPOOL(POOL_DEFAULT),
                &raw mut def,
                std::ptr::null_mut::<HANDLE>(),
            )
            .map_err(err("CreateTexture"))?;
            let def = some(def, "CreateTexture")?;
            dev.UpdateTexture(&sys, &def).map_err(err("UpdateTexture"))?;
            def.cast().map_err(err("cast"))
        }
    }

    /// A cube texture in the default pool from its faces' levels (face by face, as stored).
    fn make_cube(
        dev: &IDirect3DDevice9Ex,
        edge: u32,
        mips: u32,
        format: u32,
        levels: &[(Vec<u8>, u32, u32)],
    ) -> Result<IDirect3DBaseTexture9, RenderError> {
        let (mut sys, mut def) = (None, None);
        // SAFETY: as `make_2d`, per face
        unsafe {
            dev.CreateCubeTexture(
                edge,
                mips,
                0,
                D3DFORMAT(format),
                D3DPOOL(POOL_SYSTEMMEM),
                &raw mut sys,
                std::ptr::null_mut::<HANDLE>(),
            )
            .map_err(err("CreateCubeTexture (system)"))?;
            let sys = some(sys, "CreateCubeTexture (system)")?;
            for (k, (data, pitch, rows)) in levels.iter().enumerate() {
                let (face, level) = ((k as u32) / mips, (k as u32) % mips);
                let mut r = D3DLOCKED_RECT::default();
                sys.LockRect(
                    D3DCUBEMAP_FACES(face as i32),
                    level,
                    &raw mut r,
                    std::ptr::null::<RECT>(),
                    0,
                )
                .map_err(err("LockRect (cube)"))?;
                copy_rows(&r, data, *pitch, *rows);
                sys.UnlockRect(D3DCUBEMAP_FACES(face as i32), level)
                    .map_err(err("UnlockRect (cube)"))?;
            }
            dev.CreateCubeTexture(
                edge,
                mips,
                0,
                D3DFORMAT(format),
                D3DPOOL(POOL_DEFAULT),
                &raw mut def,
                std::ptr::null_mut::<HANDLE>(),
            )
            .map_err(err("CreateCubeTexture"))?;
            let def = some(def, "CreateCubeTexture")?;
            dev.UpdateTexture(&sys, &def).map_err(err("UpdateTexture (cube)"))?;
            def.cast().map_err(err("cast"))
        }
    }

    /// A BFBC2 PC texture resource as the game stores it, in the Direct3D 9 formats the Dx9 renderer makes (its
    /// format map at 0x9D6A30: 0 / 18 DXT1, 1 DXT3, 2 / 19 / 20 DXT5, 13 `A16B16G16R16F`, 9 `A8R8G8B8`, 10 `L8`);
    /// sRGB by header flag bit 0; a cube for type 1.
    fn texture_res(&self, d: &[u8]) -> Result<Tex, RenderError> {
        let (typ, fmt, flags, w, h, mips) = (
            u32_at(d, 4),
            u32_at(d, 8),
            u32_at(d, 12),
            u32_at(d, 16),
            u32_at(d, 20),
            u32_at(d, 28),
        );
        let (format, block, bpp) = match fmt {
            0 | 18 => (FMT_DXT1, 8, 0),
            1 => (FMT_DXT3, 16, 0),
            // the Dx9 format map (0x9D6A30): 19 / 20 are DXT5 there too (spec RNDR-DX9-7)
            2 | 19 | 20 => (FMT_DXT5, 16, 0),
            13 => (FMT_A16B16G16R16F, 0, 8),
            9 => (FMT_A8R8G8B8, 0, 4),
            10 => (FMT_L8, 0, 1),
            _ => return Err(RenderError::Device(format!("texture format {fmt} not supported"))),
        };
        if !(1..=15).contains(&mips) || w == 0 || h == 0 {
            return Err(RenderError::Device(format!("{w}x{h}, {mips} mip levels")));
        }
        let cube = typ == 1;
        let faces = if cube { 6 } else { 1 };
        let mut levels = Vec::new();
        let mut pos = 92usize;
        for _ in 0..faces {
            for m in 0..mips {
                let size = u32_at(d, 32 + 4 * m as usize) as usize;
                let (lw, lh) = ((w >> m).max(1), (h >> m).max(1));
                let mut pitch = if block > 0 { lw.div_ceil(4) * block } else { lw * bpp };
                let rows = if block > 0 { lh.div_ceil(4) } else { lh };
                if block == 0 && rows > 0 && size >= (pitch * rows) as usize {
                    pitch = (size / rows as usize) as u32; // L8: rows padded
                }
                let data = d
                    .get(pos..pos + size)
                    .filter(|s| s.len() >= (pitch * rows) as usize)
                    .ok_or_else(|| RenderError::Device(format!("level {m} runs past the data")))?;
                levels.push((data.to_vec(), pitch, rows));
                pos += size;
            }
        }
        let base = if cube {
            Self::make_cube(&self.dev, w, mips, format, &levels)?
        } else {
            Self::make_2d(&self.dev, w, h, format, &levels)?
        };
        Ok(Tex {
            base,
            srgb: flags & 1 != 0,
        })
    }

    /// An engine texture (`R32_FLOAT` / `R32G32B32A32_FLOAT` / `R16_UNORM` / RGBA8) with its mips made by 2 x 2
    /// averages (the Dx11 device's `GenerateMips`) for the float formats.
    fn raw_texture(&self, r: &RawTexture) -> Result<Tex, RenderError> {
        let (format, channels) = match (r.format, r.texel) {
            (41, 4) => (FMT_R32F, 1),
            (2, 16) => (FMT_A32B32G32R32F, 4),
            (56, 2) => (FMT_L16, 0),
            (28, 4) => (FMT_A8B8G8R8, 0),
            _ => {
                return Err(RenderError::Device(format!(
                    "engine texture format {} not supported on Dx9",
                    r.format
                )));
            }
        };
        let mut levels = vec![(r.data.clone(), r.width * r.texel, r.height)];
        if channels > 0 {
            let mut cur: Vec<f32> = r
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect();
            let (mut w, mut h) = (r.width as usize, r.height as usize);
            while w > 1 || h > 1 {
                let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
                let mut next = vec![0f32; nw * nh * channels];
                for y in 0..nh {
                    for x in 0..nw {
                        for c in 0..channels {
                            let at = |xx: usize, yy: usize| {
                                cur.get((yy.min(h - 1) * w + xx.min(w - 1)) * channels + c)
                                    .copied()
                                    .unwrap_or(0.0)
                            };
                            let v = (at(2 * x, 2 * y)
                                + at(2 * x + 1, 2 * y)
                                + at(2 * x, 2 * y + 1)
                                + at(2 * x + 1, 2 * y + 1))
                                / 4.0;
                            if let Some(d) = next.get_mut((y * nw + x) * channels + c) {
                                *d = v;
                            }
                        }
                    }
                }
                levels.push((
                    next.iter().flat_map(|v| v.to_le_bytes()).collect(),
                    (nw * channels * 4) as u32,
                    nh as u32,
                ));
                cur = next;
                (w, h) = (nw, nh);
            }
        }
        Ok(Tex {
            base: Self::make_2d(&self.dev, r.width, r.height, format, &levels)?,
            srgb: false,
        })
    }

    fn texture(&mut self, name: &str, files: &TextureFiles, raw: &HashMap<String, RawTexture>) -> Option<Tex> {
        if !self.textures.contains_key(name) {
            let made = if let Some(r) = raw.get(name) {
                self.raw_texture(r).ok()
            } else {
                files
                    .get(name)
                    .and_then(Option::as_ref)
                    .and_then(|b| self.texture_res(b).ok())
            };
            self.textures.insert(name.to_owned(), made);
        }
        self.textures.get(name).cloned().flatten()
    }

    /// Lets the texture of this name go (made again from its data on next use).
    pub fn forget_texture(&mut self, name: &str) {
        self.textures.remove(name);
    }

    /// Drops the kept buffers and textures.
    pub fn forget(&mut self) {
        self.buffers.clear();
        self.textures.clear();
    }

    fn vertex_buffer(&mut self, data: &Arc<Vec<u8>>) -> Result<IDirect3DVertexBuffer9, RenderError> {
        let key = (Arc::as_ptr(data) as usize, data.len(), false);
        if let Some((Buffer::Vertex(b), _)) = self.buffers.get(&key) {
            return Ok(b.clone());
        }
        let mut b = None;
        // SAFETY: a buffer of the data's length (at least 4), locked whole, written, unlocked
        unsafe {
            self.dev
                .CreateVertexBuffer(
                    data.len().max(4) as u32,
                    USAGE_WRITEONLY,
                    0,
                    D3DPOOL(POOL_DEFAULT),
                    &raw mut b,
                    std::ptr::null_mut::<HANDLE>(),
                )
                .map_err(err("CreateVertexBuffer"))?;
            let b = some(b, "CreateVertexBuffer")?;
            let mut p = std::ptr::null_mut();
            b.Lock(0, 0, &raw mut p, 0).map_err(err("Lock (vertices)"))?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast::<u8>(), data.len());
            b.Unlock().map_err(err("Unlock (vertices)"))?;
            self.buffers.insert(key, (Buffer::Vertex(b.clone()), Arc::clone(data)));
            Ok(b)
        }
    }

    fn index_buffer(&mut self, data: &Arc<Vec<u8>>, wide: bool) -> Result<IDirect3DIndexBuffer9, RenderError> {
        let key = (Arc::as_ptr(data) as usize, data.len(), true);
        if let Some((Buffer::Index(b), _)) = self.buffers.get(&key) {
            return Ok(b.clone());
        }
        let mut b = None;
        // SAFETY: as `vertex_buffer`
        unsafe {
            self.dev
                .CreateIndexBuffer(
                    data.len().max(4) as u32,
                    USAGE_WRITEONLY,
                    D3DFORMAT(if wide { 102 } else { 101 }),
                    D3DPOOL(POOL_DEFAULT),
                    &raw mut b,
                    std::ptr::null_mut::<HANDLE>(),
                )
                .map_err(err("CreateIndexBuffer"))?;
            let b = some(b, "CreateIndexBuffer")?;
            let mut p = std::ptr::null_mut();
            b.Lock(0, 0, &raw mut p, 0).map_err(err("Lock (indices)"))?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), p.cast::<u8>(), data.len());
            b.Unlock().map_err(err("Unlock (indices)"))?;
            self.buffers.insert(key, (Buffer::Index(b.clone()), Arc::clone(data)));
            Ok(b)
        }
    }

    fn shaders(
        &mut self,
        d: &DrawCall,
    ) -> Result<
        (
            IDirect3DVertexShader9,
            IDirect3DPixelShader9,
            IDirect3DVertexDeclaration9,
        ),
        RenderError,
    > {
        let words =
            |code: &[u8]| -> Vec<u32> { code.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect() };
        if !self.vs.contains_key(d.vs.as_slice()) {
            let w = words(&d.vs);
            // SAFETY: the tokens of a whole vs_3_0 program, ending with its end token
            let s = unsafe { self.dev.CreateVertexShader(w.as_ptr()) }.map_err(err("CreateVertexShader"))?;
            self.vs.insert(d.vs.to_vec(), s);
        }
        if !self.ps.contains_key(d.ps.as_slice()) {
            let w = words(&d.ps);
            // SAFETY: as above, ps_3_0
            let s = unsafe { self.dev.CreatePixelShader(w.as_ptr()) }.map_err(err("CreatePixelShader"))?;
            self.ps.insert(d.ps.to_vec(), s);
        }
        let key: Vec<[u32; 6]> = d
            .elements
            .iter()
            .map(|e: &Element| [e.slot, e.offset, e.format, e.usage, e.semantic, e.instance])
            .collect();
        if !self.decls.contains_key(&key) {
            let mut els: Vec<D3DVERTEXELEMENT9> = d
                .elements
                .iter()
                .map(|e| D3DVERTEXELEMENT9 {
                    Stream: e.slot as u16,
                    Offset: e.offset as u16,
                    Type: e.format as u8,
                    Method: 0,
                    Usage: e.usage as u8,
                    UsageIndex: e.semantic as u8,
                })
                .collect();
            els.push(D3DVERTEXELEMENT9 {
                Stream: 0xff,
                Offset: 0,
                Type: 17,
                Method: 0,
                Usage: 0,
                UsageIndex: 0,
            });
            // SAFETY: a list ending with D3DDECL_END
            let decl =
                unsafe { self.dev.CreateVertexDeclaration(els.as_ptr()) }.map_err(err("CreateVertexDeclaration"))?;
            self.decls.insert(key.clone(), decl);
        }
        Ok((
            some(self.vs.get(d.vs.as_slice()).cloned(), "vs")?,
            some(self.ps.get(d.ps.as_slice()).cloned(), "ps")?,
            some(self.decls.get(&key).cloned(), "decl")?,
        ))
    }

    fn make_target(&self, size: [u32; 2]) -> Result<Target, RenderError> {
        let [w, h] = size;
        let rt = |format: u32| -> Result<IDirect3DSurface9, RenderError> {
            let mut s = None;
            // SAFETY: a valid description; the out pointer is a local
            unsafe {
                self.dev.CreateRenderTarget(
                    w,
                    h,
                    D3DFORMAT(format),
                    D3DMULTISAMPLE_TYPE(0),
                    0,
                    false,
                    &raw mut s,
                    std::ptr::null_mut::<HANDLE>(),
                )
            }
            .map_err(err("CreateRenderTarget"))?;
            some(s, "CreateRenderTarget")
        };
        let sys = |format: u32| -> Result<IDirect3DSurface9, RenderError> {
            let mut s = None;
            // SAFETY: as above
            unsafe {
                self.dev.CreateOffscreenPlainSurface(
                    w,
                    h,
                    D3DFORMAT(format),
                    D3DPOOL(POOL_SYSTEMMEM),
                    &raw mut s,
                    std::ptr::null_mut::<HANDLE>(),
                )
            }
            .map_err(err("CreateOffscreenPlainSurface"))?;
            some(s, "CreateOffscreenPlainSurface")
        };
        let mut ds = None;
        // SAFETY: as above
        unsafe {
            self.dev.CreateDepthStencilSurface(
                w,
                h,
                D3DFORMAT(FMT_D24S8),
                D3DMULTISAMPLE_TYPE(0),
                0,
                false,
                &raw mut ds,
                std::ptr::null_mut::<HANDLE>(),
            )
        }
        .map_err(err("CreateDepthStencilSurface"))?;
        Ok(Target {
            size,
            rt: rt(FMT_A32B32G32R32F)?,
            ds: some(ds, "CreateDepthStencilSurface")?,
            read: sys(FMT_A32B32G32R32F)?,
            class_rt: rt(FMT_A8R8G8B8)?,
            class_read: sys(FMT_A8R8G8B8)?,
        })
    }

    fn sampler(&self, stage: u32, s: &SamplerState9, srgb: bool) -> Result<(), RenderError> {
        let states = [
            SAMP_ADDRESSU,
            SAMP_ADDRESSV,
            SAMP_ADDRESSW,
            SAMP_BORDERCOLOR,
            SAMP_MAGFILTER,
            SAMP_MINFILTER,
            SAMP_MIPFILTER,
            SAMP_MIPMAPLODBIAS,
            SAMP_MAXMIPLEVEL,
            SAMP_MAXANISOTROPY,
        ];
        // SAFETY: sampler states of a stage the device has (0 - 15, vertex 257 - 260)
        unsafe {
            for (t, v) in states.iter().zip(s) {
                self.dev
                    .SetSamplerState(stage, D3DSAMPLERSTATETYPE(*t), *v)
                    .map_err(err("SetSamplerState"))?;
            }
            self.dev
                .SetSamplerState(stage, D3DSAMPLERSTATETYPE(SAMP_SRGBTEXTURE), u32::from(srgb))
                .map_err(err("SetSamplerState"))?;
        }
        Ok(())
    }

    /// Draws a frame of Dx9 draws and reads it back (its colour and draw classes; module docs). The frame's post
    /// passes (Dx10 / 11 programs) are not run.
    ///
    /// # Errors
    /// A Direct3D call failed (a shader the device refuses, a lost device).
    pub fn render(
        &mut self,
        frame: &Frame,
        files: &TextureFiles,
        raw: &HashMap<String, RawTexture>,
    ) -> Result<Rendered, RenderError> {
        let t0 = Instant::now();
        let size = [frame.width.max(1), frame.height.max(1)];
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            self.target = Some(self.make_target(size)?);
        }
        let (rt, ds) = {
            let t = some(self.target.as_ref(), "target")?;
            (t.rt.clone(), t.ds.clone())
        };
        let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        let c = frame.clear;
        let clear = (to8(c[3]) << 24) | (to8(c[0]) << 16) | (to8(c[1]) << 8) | to8(c[2]);
        let dev = self.dev.clone();
        let viewport = D3DVIEWPORT9 {
            X: 0,
            Y: 0,
            Width: size[0],
            Height: size[1],
            MinZ: 0.0,
            MaxZ: 1.0,
        };
        // SAFETY: surfaces made by this device; the viewport is a local
        unsafe {
            dev.SetRenderTarget(0, &rt).map_err(err("SetRenderTarget"))?;
            dev.SetDepthStencilSurface(&ds).map_err(err("SetDepthStencilSurface"))?;
            dev.SetViewport(&raw const viewport).map_err(err("SetViewport"))?;
            dev.Clear(0, std::ptr::null(), 1 | 2 | 4, clear, 1.0, 0)
                .map_err(err("Clear"))?;
            dev.BeginScene().map_err(err("BeginScene"))?;
            for (s, v) in [(RS_LIGHTING, 0), (RS_FOGENABLE, 0), (RS_SRGBWRITEENABLE, 0)] {
                dev.SetRenderState(D3DRENDERSTATETYPE(s), v)
                    .map_err(err("SetRenderState"))?;
            }
        }
        let shadow_state: SamplerState9 = [
            TADDRESS_CLAMP,
            TADDRESS_CLAMP,
            TADDRESS_CLAMP,
            0xffff_ffff,
            TEXF_LINEAR,
            TEXF_LINEAR,
            TEXF_POINT,
            0,
            0,
            1,
        ];
        let aniso: SamplerState9 = [
            TADDRESS_WRAP,
            TADDRESS_WRAP,
            TADDRESS_WRAP,
            0xffff_ffff,
            TEXF_LINEAR,
            TEXF_ANISOTROPIC,
            TEXF_LINEAR,
            0,
            0,
            8,
        ];
        let mut drawn = 0;
        let mut refused = Vec::new();
        for d in &frame.draws {
            // an instanced program (stream 1: its world rows) needs the stream frequency the Dx9 device does not set
            if d.elements.iter().any(|e| e.slot != 0) {
                refused.push(format!(
                    "instanced: {} elements on stream 1 (not drawn on Dx9)",
                    d.elements.iter().filter(|e| e.slot != 0).count()
                ));
                continue;
            }
            let stride = d.stride.max(1);
            let vertices = (d.vertices.len() as u32).saturating_sub(d.vertex_offset) / stride;
            if vertices == 0 || d.index_count < 3 {
                continue;
            }
            let (vs, ps, decl) = self.shaders(d)?;
            let vb = self.vertex_buffer(&d.vertices)?;
            let ib = self.index_buffer(&d.indices, d.wide)?;
            let mut stages: [Option<Tex>; 16] = Default::default();
            stages[0] = Some(Tex {
                base: self.shadow.clone(),
                srgb: false,
            });
            for (slot, name) in &d.textures {
                if let Some(s) = stages.get_mut(*slot as usize) {
                    *s = self.texture(name, files, raw);
                }
            }
            let mut vstages: [Option<Tex>; 4] = Default::default();
            for (slot, name) in &d.vs_textures {
                if let Some(s) = vstages.get_mut(*slot as usize) {
                    *s = self.texture(name, files, raw);
                }
            }
            let mut samplers = [DEFAULT_SAMPLER; 16];
            samplers[0] = shadow_state;
            samplers[1] = aniso;
            for (reg, desc) in &d.samplers {
                if let Some(s) = samplers.get_mut(*reg as usize) {
                    *s = sampler_states(desc);
                }
            }
            let mut vsamplers = [DEFAULT_SAMPLER; 4];
            for (reg, desc) in &d.vs_samplers {
                if let Some(s) = vsamplers.get_mut(*reg as usize) {
                    *s = sampler_states(desc);
                }
            }
            for (k, (s, t)) in samplers.iter().zip(&stages).enumerate() {
                self.sampler(k as u32, s, t.as_ref().is_some_and(|t| t.srgb))?;
            }
            for (k, (s, t)) in vsamplers.iter().zip(&vstages).enumerate() {
                self.sampler(VERTEX_SAMPLER0 + k as u32, s, t.as_ref().is_some_and(|t| t.srgb))?;
            }
            let floats = |b: &[u8], max: usize| -> Vec<f32> {
                let mut f: Vec<f32> = b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
                f.truncate(max * 4);
                while !f.len().is_multiple_of(4) {
                    f.push(0.0);
                }
                f
            };
            let (cv, cp) = (floats(&d.cb_vs, VS_REGISTERS), floats(&d.cb_ps, PS_REGISTERS));
            // SAFETY: objects made by this device; the constant arrays hold the counts given
            unsafe {
                dev.SetVertexDeclaration(&decl).map_err(err("SetVertexDeclaration"))?;
                dev.SetVertexShader(&vs).map_err(err("SetVertexShader"))?;
                dev.SetPixelShader(&ps).map_err(err("SetPixelShader"))?;
                if !cv.is_empty() {
                    dev.SetVertexShaderConstantF(0, cv.as_ptr(), (cv.len() / 4) as u32)
                        .map_err(err("SetVertexShaderConstantF"))?;
                }
                if !cp.is_empty() {
                    dev.SetPixelShaderConstantF(0, cp.as_ptr(), (cp.len() / 4) as u32)
                        .map_err(err("SetPixelShaderConstantF"))?;
                }
                for (k, t) in stages.iter().enumerate() {
                    dev.SetTexture(k as u32, t.as_ref().map(|t| &t.base))
                        .map_err(err("SetTexture"))?;
                }
                for (k, t) in vstages.iter().enumerate() {
                    dev.SetTexture(VERTEX_SAMPLER0 + k as u32, t.as_ref().map(|t| &t.base))
                        .map_err(err("SetTexture (vertex)"))?;
                }
                for (s, v) in render_states(d.state.as_ref(), d.class) {
                    dev.SetRenderState(D3DRENDERSTATETYPE(s), v)
                        .map_err(err("SetRenderState"))?;
                }
                dev.SetStreamSource(0, &vb, d.vertex_offset, stride)
                    .map_err(err("SetStreamSource"))?;
                dev.SetIndices(&ib).map_err(err("SetIndices"))?;
                dev.DrawIndexedPrimitive(D3DPRIMITIVETYPE(4), 0, 0, vertices, d.first_index, d.index_count / 3)
                    .map_err(err("DrawIndexedPrimitive"))?;
            }
            drawn += 1;
        }
        let submit = t0.elapsed().as_secs_f64();
        let t1 = Instant::now();
        let classes = self.read_classes(size)?;
        let t = some(self.target.as_ref(), "target")?;
        let (w, h) = (size[0] as usize, size[1] as usize);
        let mut hdr = Vec::with_capacity(w * h * 4);
        // SAFETY: the render target copied to its system-memory twin of the same size and format, locked for reading;
        // rows read within the pitch
        unsafe {
            dev.EndScene().map_err(err("EndScene"))?;
            dev.GetRenderTargetData(&t.rt, &t.read)
                .map_err(err("GetRenderTargetData"))?;
            let mut r = D3DLOCKED_RECT::default();
            t.read
                .LockRect(&raw mut r, std::ptr::null::<RECT>(), 0x10)
                .map_err(err("LockRect (read)"))?;
            let base: *const u8 = r.pBits.cast();
            for y in 0..h {
                let row = std::slice::from_raw_parts(base.add(y * r.Pitch as usize), w * 16);
                hdr.extend(row.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)));
            }
            t.read.UnlockRect().map_err(err("UnlockRect (read)"))?;
        }
        Ok(Rendered {
            width: size[0],
            height: size[1],
            hdr,
            depth: Vec::new(),
            classes,
            ldr: Vec::new(),
            draws: drawn,
            // Direct3D 9 checks a declaration against the shader only as it draws: only instanced draws are refused
            refused,
            post: 0.0,
            submit,
            readback: t1.elapsed().as_secs_f64(),
        })
    }

    /// The stencil's draw classes: per class a fixed-function quad, where the stencil equals it, writing the class into
    /// the class target's red channel; that target read back.
    fn read_classes(&self, size: [u32; 2]) -> Result<Vec<u8>, RenderError> {
        let t = some(self.target.as_ref(), "target")?;
        let dev = &self.dev;
        let (w, h) = (size[0] as f32, size[1] as f32);

        // SAFETY: the class target and the scene's depth-stencil buffer of this device; the quad's vertices are a local
        // array of four
        unsafe {
            dev.SetRenderTarget(0, &t.class_rt)
                .map_err(err("SetRenderTarget (classes)"))?;
            dev.Clear(0, std::ptr::null(), 1, 0, 1.0, 0)
                .map_err(err("Clear (classes)"))?;
            dev.SetVertexShader(None::<&IDirect3DVertexShader9>)
                .map_err(err("SetVertexShader"))?;
            dev.SetPixelShader(None::<&IDirect3DPixelShader9>)
                .map_err(err("SetPixelShader"))?;
            dev.SetFVF(0x004 | 0x040).map_err(err("SetFVF"))?;
            for k in 0..16 {
                dev.SetTexture(k, None::<&IDirect3DBaseTexture9>)
                    .map_err(err("SetTexture"))?;
            }
            for (s, v) in [(1, 2), (2, 0), (4, 2), (5, 0)] {
                dev.SetTextureStageState(0, D3DTEXTURESTAGESTATETYPE(s), v)
                    .map_err(err("SetTextureStageState"))?;
            }
            for (s, v) in [
                (RS_ZENABLE, 0),
                (RS_ZWRITEENABLE, 0),
                (RS_ALPHABLENDENABLE, 0),
                (RS_ALPHATESTENABLE, 0),
                (RS_CULLMODE, CULL_NONE),
                (RS_STENCILENABLE, 1),
                (RS_STENCILFUNC, CMP_EQUAL),
                (RS_STENCILPASS, STENCILOP_KEEP),
                (RS_STENCILWRITEMASK, 0),
                (RS_COLORWRITEENABLE, 0xf),
            ] {
                dev.SetRenderState(D3DRENDERSTATETYPE(s), v)
                    .map_err(err("SetRenderState"))?;
            }
            for class in 1..=3u32 {
                dev.SetRenderState(D3DRENDERSTATETYPE(RS_STENCILREF), class)
                    .map_err(err("SetRenderState"))?;
                let c = 0xff00_0000 | (class << 16);
                let quad = [
                    V {
                        p: [-0.5, -0.5, 0.0, 1.0],
                        c,
                    },
                    V {
                        p: [w - 0.5, -0.5, 0.0, 1.0],
                        c,
                    },
                    V {
                        p: [-0.5, h - 0.5, 0.0, 1.0],
                        c,
                    },
                    V {
                        p: [w - 0.5, h - 0.5, 0.0, 1.0],
                        c,
                    },
                ];
                dev.DrawPrimitiveUP(D3DPRIMITIVETYPE(5), 2, quad.as_ptr().cast(), size_of::<V>() as u32)
                    .map_err(err("DrawPrimitiveUP"))?;
            }
            dev.GetRenderTargetData(&t.class_rt, &t.class_read)
                .map_err(err("GetRenderTargetData (classes)"))?;
            let mut r = D3DLOCKED_RECT::default();
            t.class_read
                .LockRect(&raw mut r, std::ptr::null::<RECT>(), 0x10)
                .map_err(err("LockRect (classes)"))?;
            let base: *const u8 = r.pBits.cast();
            let mut out = Vec::with_capacity((size[0] * size[1]) as usize);
            for y in 0..size[1] as usize {
                let row = std::slice::from_raw_parts(base.add(y * r.Pitch as usize), size[0] as usize * 4);
                out.extend(row.as_chunks::<4>().0.iter().map(|p| p[2]));
            }
            t.class_read.UnlockRect().map_err(err("UnlockRect (classes)"))?;
            Ok(out)
        }
    }
}

/// A pre-transformed vertex with a colour (`D3DFVF_XYZRHW | D3DFVF_DIFFUSE`): the class quads.
#[repr(C)]
#[derive(Clone, Copy)]
struct V {
    p: [f32; 4],
    c: u32,
}

/// Writes `rows` rows of `data` (`pitch` bytes apart) into a locked level, each row cut to the lock's pitch (a
/// source row padded past the level's width - DICE's L8 rows - keeps only what the level holds).
///
/// # Safety
/// `r` is a locked level of at least `rows` rows.
unsafe fn copy_rows(r: &D3DLOCKED_RECT, data: &[u8], pitch: u32, rows: u32) {
    let base: *mut u8 = r.pBits.cast();
    let dst = usize::try_from(r.Pitch).unwrap_or(0);
    let n = (pitch as usize).min(dst);
    for y in 0..rows as usize {
        let at = y * pitch as usize;
        let Some(src) = data.get(at..at + n) else {
            break;
        };
        // SAFETY: the caller's lock holds `rows` rows of `Pitch` bytes; `n` <= `Pitch`
        unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), base.add(y * dst), n) };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    // spec: RNDR-DX9-3
    #[test]
    fn dx11_sampler_descriptions_become_dx9_states() {
        // ANISOTROPIC, wrap / mirror / clamp, bias 0.5, anisotropy 8, border (1, 0, 0, 1), MinLOD 2
        let mut d = Vec::new();
        for v in [0x55u32, 1, 2, 3] {
            d.extend(v.to_le_bytes());
        }
        d.extend(0.5f32.to_le_bytes());
        d.extend(8u32.to_le_bytes());
        d.extend(0u32.to_le_bytes());
        for v in [1.0f32, 0.0, 0.0, 1.0, 2.0, f32::MAX] {
            d.extend(v.to_le_bytes());
        }
        let s = sampler_states(&d);
        assert_eq!(
            s,
            [
                1,
                2,
                3,
                0xffff_0000,
                TEXF_LINEAR,
                TEXF_ANISOTROPIC,
                TEXF_LINEAR,
                0.5f32.to_bits(),
                2,
                8
            ]
        );
        // MIN_LINEAR_MAG_POINT_MIP_LINEAR (0x11) and its comparison twin (0x91): the same states
        let mut p = d.clone();
        p[..4].copy_from_slice(&0x11u32.to_le_bytes());
        let a = sampler_states(&p);
        p[..4].copy_from_slice(&0x91u32.to_le_bytes());
        assert_eq!(a, sampler_states(&p));
        assert_eq!((a[4], a[5], a[6]), (TEXF_POINT, TEXF_LINEAR, TEXF_LINEAR));
        // DICE's Dx9 records (min, mag, mip, u, v, w, flag): a diffuse map's and the bilinear shadow map's
        let s = sampler_states(&[3, 2, 2, 1, 1, 1, 0]);
        assert_eq!(
            (s[0], s[1], s[2], s[4], s[5], s[6]),
            (1, 1, 1, TEXF_LINEAR, TEXF_ANISOTROPIC, TEXF_LINEAR)
        );
        let s = sampler_states(&[2, 2, 1, 3, 3, 1, 0]);
        assert_eq!(
            (s[0], s[2], s[4], s[5], s[6]),
            (3, 1, TEXF_LINEAR, TEXF_LINEAR, TEXF_POINT)
        );
        // the block's 8-byte records (register first) from offset 0x14, their count at 0x1e
        let mut block = vec![0u8; 0x30];
        block[0x14] = 0x20;
        block[0x1e] = 2;
        block[0x20..0x30].copy_from_slice(&[0, 2, 2, 1, 3, 3, 1, 0, 1, 2, 2, 2, 3, 3, 3, 0]);
        let r = crate::dx9::sampler_states(&block);
        assert_eq!(r.len(), 2);
        assert_eq!((r[1].0, r[1].1.as_slice()), (1, &[2u8, 2, 2, 3, 3, 3, 0][..]));
    }

    // spec: RNDR-DX9-4
    #[test]
    fn dx9_states_carry_the_alpha_test_and_counter_clockwise_fronts() {
        let get = |v: &[(i32, u32)], k: i32| v.iter().find(|(s, _)| *s == k).map(|(_, x)| *x);
        let tested = crate::material::RenderState::of(0x190, 0x7f);
        let v = render_states(tested.as_ref(), 2);
        assert_eq!(get(&v, RS_ALPHATESTENABLE), Some(1));
        assert_eq!(get(&v, RS_ALPHAREF), Some(0x7f));
        assert_eq!(get(&v, RS_CULLMODE), Some(CULL_CW));
        assert_eq!(get(&v, RS_STENCILREF), Some(2));
        let glass = crate::material::RenderState::of(0x5c1, 0x7f);
        let v = render_states(glass.as_ref(), 3);
        assert_eq!(get(&v, RS_ALPHABLENDENABLE), Some(1));
        assert_eq!((get(&v, RS_SRCBLEND), get(&v, RS_DESTBLEND)), (Some(2), Some(6)));
        assert_eq!(get(&v, RS_CULLMODE), Some(CULL_NONE));
        let none = render_states(None, 1);
        assert_eq!(get(&none, RS_ZWRITEENABLE), Some(1));
        assert_eq!(get(&none, RS_ALPHATESTENABLE), Some(0));
    }
}
