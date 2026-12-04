//! `renderqa`'s drawing on any of BFBC2's PC renderers (round RQ-DX9, spec RNDR-DX9-5): meshes drawn with a
//! level's Dx9, Dx10 or Dx11 database in `renderqa.py`'s three views (three-quarter, front, top), the frame tonemapped
//! as the harness does (its light, exposure, filmic curve and background), and two APIs' pictures of the same entry
//! and view held against each other ([`compare`]: the share of pixels that differ, mean and largest difference, PSNR,
//! SSIM, coverage overlap).
//!
//! Dx9 draws on the Direct3D 9Ex device ([`crate::d3d9::Device9`]); Dx10 and Dx11 on the Direct3D 11 device (a
//! feature-level 11 device runs the Dx10 database's shader model 4 programs as DICE's Dx10 renderer does). A Dx9 frame's
//! projection is moved half a pixel ([`crate::d3d9::HALF_PIXEL`]) so that both APIs sample the same pixel centres.

use std::collections::HashMap;
use std::sync::Arc;

use crate::error::RenderError;
use crate::frame::{Camera, Frame, IDENTITY, Instance, draw_calls_offset};
use crate::material::{Db, Prepared};
use crate::terrain::RawTexture;
use crate::weather::{Post, Values};

/// A PC renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Api {
    /// Direct3D 9 (shader model 3: `Dx9_Single.res`).
    Dx9,
    /// Direct3D 10 (`Dx10_Single.res`).
    Dx10,
    /// Direct3D 11 (`Dx11_Single.res`).
    Dx11,
}

impl Api {
    /// `dx9`, `dx10` or `dx11` (any case).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "dx9" | "9" => Some(Self::Dx9),
            "dx10" | "10" => Some(Self::Dx10),
            "dx11" | "11" => Some(Self::Dx11),
            _ => None,
        }
    }

    /// 9, 10 or 11.
    #[must_use]
    pub const fn number(self) -> u32 {
        match self {
            Self::Dx9 => 9,
            Self::Dx10 => 10,
            Self::Dx11 => 11,
        }
    }

    /// `dx9`, `dx10`, `dx11`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Dx9 => "dx9",
            Self::Dx10 => "dx10",
            Self::Dx11 => "dx11",
        }
    }

    /// The level database's resource name (`levels/<lv>/shaders/dx<N>_single.res`).
    #[must_use]
    pub fn database(self, level: &str) -> String {
        format!("levels/{}/shaders/dx{}_single.res", level.to_lowercase(), self.number())
    }

    /// The projection's move for this API's pixel centres, in half pixels ([`draw_calls_offset`]).
    #[must_use]
    pub const fn pixel_offset(self) -> [f64; 2] {
        match self {
            #[cfg(windows)]
            Self::Dx9 => crate::d3d9::HALF_PIXEL,
            _ => [0.0, 0.0],
        }
    }
}

/// `renderqa.VIEWS`: (name, azimuth, elevation) of the mesh views.
pub const VIEWS: [(&str, f64, f64); 3] = [("threequarter", 45.0, 28.0), ("front", 0.0, 8.0), ("top", 0.0, 89.0)];

/// `renderqa.STRIP_VIEWS`: the terrain's views (from above, at three-quarters).
pub const PATCH_VIEWS: [(&str, f64, f64); 2] = [("top", 0.0, 89.0), ("threequarter", 45.0, 35.0)];

/// A level's terrain patches within `radius` patches of the one under (`x`, `z`), prepared for `api`'s programs
/// ([`crate::terrain::Terrain::patch`]: the terrain was loaded with that API's database).
#[must_use]
pub fn patches_around(t: &crate::terrain::Terrain, x: f64, z: f64, radius: usize, _api: Api) -> Vec<Prepared> {
    let Some((px, pz)) = t.patch_at(x, z) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for j in pz.saturating_sub(radius)..=pz + radius {
        for i in px.saturating_sub(radius)..=px + radius {
            if let Some(p) = t.patch(i, j) {
                out.push(p);
            }
        }
    }
    out
}

/// `renderqa.BACKGROUND` (0.32, 0.36, 0.42) x 255, rounded.
pub const BACKGROUND: [u8; 3] = [82, 92, 107];

/// `renderqa._safe`: a mesh name as a file name (runs of other characters as `_`, the last 120 characters).
#[must_use]
pub fn safe(mesh: &str) -> String {
    let mut out = String::new();
    let mut run = false;
    for c in mesh.trim_matches('/').chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
            out.push(c);
            run = false;
        } else if !run {
            out.push('_');
            run = true;
        }
    }
    let n = out.chars().count();
    out.chars().skip(n.saturating_sub(120)).collect()
}

/// A device for an API.
#[cfg(windows)]
pub enum Renderer {
    /// Direct3D 11 (Dx10 and Dx11 databases).
    D3d11(Box<crate::d3d::Device>),
    /// Direct3D 9Ex.
    D3d9(Box<crate::d3d9::Device9>),
}

#[cfg(windows)]
impl Renderer {
    /// The device that draws `api`'s programs (`warp`: Direct3D 11 on the software rasterizer; Direct3D 9 has none).
    ///
    /// # Errors
    /// The device could not be made.
    pub fn new(api: Api, warp: bool) -> Result<Self, RenderError> {
        Ok(match api {
            Api::Dx9 => Self::D3d9(Box::new(crate::d3d9::Device9::new()?)),
            Api::Dx10 | Api::Dx11 => Self::D3d11(Box::new(crate::d3d::Device::new(warp)?)),
        })
    }

    /// Draws a frame and reads it back (no post passes).
    ///
    /// # Errors
    /// A device call failed.
    pub fn render(
        &mut self,
        frame: &Frame,
        files: &crate::material::TextureFiles,
        raw: &HashMap<String, RawTexture>,
    ) -> Result<crate::frame::Rendered, RenderError> {
        match self {
            Self::D3d11(d) => d.render(frame, files, raw),
            Self::D3d9(d) => d.render(frame, files, raw),
        }
    }

    /// What draws: the adapter (Direct3D 9) or WARP / GPU.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::D3d11(d) => (if d.warp { "Direct3D 11 (WARP)" } else { "Direct3D 11" }).to_owned(),
            Self::D3d9(d) => format!(
                "Direct3D 9Ex on {} ({} shadow map)",
                d.adapter,
                if d.hardware_shadow { "D24X8" } else { "R32F" }
            ),
        }
    }
}

/// One view of a shot: its tonemapped picture (RGBA8, the background behind what was not drawn), what was drawn and
/// the exposure.
#[derive(Debug, Clone, Default)]
pub struct View {
    /// `threequarter`, `front`, `top` ...
    pub name: String,
    /// RGBA8, row by row.
    pub rgba: Vec<u8>,
    /// Drawn pixels.
    pub mask: Vec<bool>,
    /// The tonemap's exposure.
    pub exposure: f32,
    /// Draw calls made.
    pub draws: usize,
    /// The draws the device refused and left out ([`crate::frame::Rendered::refused`], round RX-TOOLS-1).
    pub refused: Vec<String>,
}

/// A thing drawn in its views on one API.
#[derive(Debug, Clone, Default)]
pub struct Shot {
    /// The mesh (or the patches' name).
    pub name: String,
    /// The views, in [`VIEWS`] order (or the caller's).
    pub views: Vec<View>,
    /// Picture size (square).
    pub size: u32,
    /// What preparing it found.
    pub notes: Vec<String>,
}

/// The views of prepared meshes placed at the origin: an orbit around their bounds per `(name, azimuth, elevation)`.
///
/// # Errors
/// A device call failed.
#[cfg(windows)]
#[allow(clippy::too_many_arguments, reason = "a shot's inputs")]
#[allow(clippy::implicit_hasher, reason = "the renderer's own engine-texture map")]
pub fn shoot(
    dev: &mut Renderer,
    api: Api,
    prepared: &[Prepared],
    views: &[(&str, f64, f64)],
    size: u32,
    light: &Values,
    post: &Post,
    textures: &crate::material::TextureFiles,
    raw: &HashMap<String, RawTexture>,
) -> Result<Vec<View>, RenderError> {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for (l, h) in prepared.iter().filter_map(|p| p.bounds) {
        for (((a, b), x), y) in lo.iter_mut().zip(hi.iter_mut()).zip(l).zip(h) {
            *a = a.min(x);
            *b = b.max(y);
        }
    }
    if lo.first() > hi.first() {
        (lo, hi) = ([-1.0; 3], [1.0; 3]);
    }
    let instances: Vec<Instance> = prepared
        .iter()
        .map(|p| Instance {
            prepared: Arc::new(p.clone()),
            world: IDENTITY,
        })
        .collect();
    let mut out = Vec::new();
    for (name, az, el) in views {
        let cam = Camera::orbit(lo, hi, *az, *el);
        out.push(shoot_camera(
            dev, api, &instances, &cam, name, size, light, post, textures, raw,
        )?);
    }
    Ok(out)
}

/// One view of placed instances from a camera.
///
/// # Errors
/// A device call failed.
#[cfg(windows)]
#[allow(clippy::too_many_arguments, reason = "a view's inputs")]
#[allow(clippy::implicit_hasher, reason = "the renderer's own engine-texture map")]
pub fn shoot_camera(
    dev: &mut Renderer,
    api: Api,
    instances: &[Instance],
    cam: &Camera,
    name: &str,
    size: u32,
    light: &Values,
    post: &Post,
    textures: &crate::material::TextureFiles,
    raw: &HashMap<String, RawTexture>,
) -> Result<View, RenderError> {
    let frame = Frame {
        width: size,
        height: size,
        clear: [0.0; 4],
        draws: draw_calls_offset(instances, light, cam, [size, size], api.pixel_offset()),
        ..Frame::default()
    };
    let r = dev.render(&frame, textures, raw)?;
    let mask = r.mask();
    let (rgba, exposure) = crate::tonemap::tonemap(&r.hdr, &mask, post, BACKGROUND);
    Ok(View {
        name: (*name).to_owned(),
        rgba,
        mask,
        exposure,
        draws: r.draws,
        refused: r.refused,
    })
}

/// How two pictures of the same view differ (8-bit RGB, over the whole picture).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Diff {
    /// Mean absolute difference, 0 - 255, over the channels of pixels either picture drew.
    pub mae: f64,
    /// The largest channel difference.
    pub max: u8,
    /// The share of drawn pixels whose largest channel difference is over 8 (of 255).
    pub differing: f64,
    /// PSNR (dB) over the drawn pixels (`inf`: the same).
    pub psnr: f64,
    /// Mean SSIM of the luminance over 8 x 8 windows (step 4) that hold a drawn pixel.
    pub ssim: f64,
    /// Coverage overlap: drawn in both / drawn in either (1: the same, or nothing drawn).
    pub iou: f64,
}

fn masked(v: &View, i: usize) -> bool {
    v.mask.get(i).copied().unwrap_or(false)
}

fn luma(p: &[u8]) -> f64 {
    let g = |k: usize| f64::from(p.get(k).copied().unwrap_or(0));
    0.299 * g(0) + 0.587 * g(1) + 0.114 * g(2)
}

/// Two views' difference ([`Diff`]); `w` the pictures' width.
#[must_use]
pub fn compare(a: &View, b: &View, w: usize) -> Diff {
    let n = a.mask.len().min(b.mask.len());
    let (mut both, mut either) = (0usize, 0usize);
    let (mut sum, mut sq, mut max, mut over) = (0f64, 0f64, 0u8, 0usize);
    for i in 0..n {
        let (ma, mb) = (masked(a, i), masked(b, i));
        if !(ma || mb) {
            continue;
        }
        either += 1;
        if ma && mb {
            both += 1;
        }
        let mut worst = 0u8;
        for k in 0..3 {
            let (x, y) = (
                a.rgba.get(4 * i + k).copied().unwrap_or(0),
                b.rgba.get(4 * i + k).copied().unwrap_or(0),
            );
            let d = x.abs_diff(y);
            worst = worst.max(d);
            sum += f64::from(d);
            sq += f64::from(d) * f64::from(d);
        }
        max = max.max(worst);
        if worst > 8 {
            over += 1;
        }
    }
    let px = either.max(1) as f64;
    let mse = sq / (3.0 * px);
    let h = n / w.max(1);
    let (c1, c2) = ((0.01f64 * 255.0).powi(2), (0.03f64 * 255.0).powi(2));
    let (mut total, mut windows) = (0f64, 0usize);
    let mut y = 0;
    while y + 8 <= h {
        let mut x = 0;
        while x + 8 <= w {
            let at = |yy: usize, xx: usize| (y + yy) * w + x + xx;
            let drawn = (0..8).any(|yy| (0..8).any(|xx| masked(a, at(yy, xx)) || masked(b, at(yy, xx))));
            if drawn {
                let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0f64, 0f64, 0f64, 0f64, 0f64);
                for yy in 0..8 {
                    for xx in 0..8 {
                        let i = at(yy, xx);
                        let (la, lb) = (
                            luma(a.rgba.get(4 * i..4 * i + 3).unwrap_or_default()),
                            luma(b.rgba.get(4 * i..4 * i + 3).unwrap_or_default()),
                        );
                        sa += la;
                        sb += lb;
                        saa += la * la;
                        sbb += lb * lb;
                        sab += la * lb;
                    }
                }
                let m = 64.0;
                let (ma, mb) = (sa / m, sb / m);
                let (va, vb, cov) = (saa / m - ma * ma, sbb / m - mb * mb, sab / m - ma * mb);
                total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
                windows += 1;
            }
            x += 4;
        }
        y += 4;
    }
    Diff {
        mae: sum / (3.0 * px),
        max,
        differing: over as f64 / px,
        psnr: if mse > 0.0 {
            10.0 * (255.0f64 * 255.0 / mse).log10()
        } else {
            f64::INFINITY
        },
        ssim: if windows > 0 { total / windows as f64 } else { 1.0 },
        iou: if either > 0 { both as f64 / either as f64 } else { 1.0 },
    }
}

/// `renderqa.diff_image` on 8-bit pictures: black where equal; red where `b` is brighter, blue where darker (4 x the
/// mean channel difference); where only one drew, green (only `a`) or magenta (only `b`).
#[must_use]
pub fn diff_image(a: &View, b: &View) -> Vec<u8> {
    let n = a.mask.len().min(b.mask.len());
    let mut out = vec![0u8; 4 * n];
    for i in 0..n {
        let Some(o) = out
            .get_mut(4 * i..4 * i + 4)
            .and_then(|s| <&mut [u8; 4]>::try_from(s).ok())
        else {
            continue;
        };
        o[3] = 255;
        match (masked(a, i), masked(b, i)) {
            (true, true) => {
                let pa = a.rgba.get(4 * i..4 * i + 3).unwrap_or_default();
                let pb = b.rgba.get(4 * i..4 * i + 3).unwrap_or_default();
                let d: f64 = pa.iter().zip(pb).map(|(x, y)| f64::from(x.abs_diff(*y))).sum::<f64>() / 3.0;
                let v = (d * 4.0).min(255.0) as u8;
                if luma(pb) >= luma(pa) {
                    o[0] = v;
                } else {
                    o[2] = v;
                }
            }
            (true, false) => o[1] = 200,
            (false, true) => {
                o[0] = 200;
                o[2] = 200;
            }
            (false, false) => {}
        }
    }
    out
}

/// Pictures of `size` x `size` side by side (rows of tiles: `rows[r][c]`) as one RGBA8 picture: (width, height,
/// pixels).
#[must_use]
pub fn sheet(rows: &[Vec<&[u8]>], size: u32) -> (u32, u32, Vec<u8>) {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let (w, h) = (size as usize * cols, size as usize * rows.len());
    let mut out = vec![0u8; 4 * w * h];
    let s = size as usize;
    for (r, row) in rows.iter().enumerate() {
        for (c, tile) in row.iter().enumerate() {
            for y in 0..s {
                let src = tile.get(4 * y * s..4 * (y + 1) * s).unwrap_or_default();
                let at = 4 * ((r * s + y) * w + c * s);
                if let Some(d) = out.get_mut(at..at + src.len()) {
                    d.copy_from_slice(src);
                }
            }
        }
    }
    (w as u32, h as u32, out)
}

/// Writes RGBA8 as a PNG.
///
/// # Errors
/// The file cannot be written.
pub fn save_png(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), RenderError> {
    let file = std::fs::File::create(path).map_err(|e| RenderError::Data(format!("{}: {e}", path.display())))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut wr| wr.write_image_data(rgba))
        .map_err(|e| RenderError::Data(format!("{}: {e}", path.display())))
}

/// Runs `f` until it asks the files for nothing more: with bundles read in place ([`crate::files::Files::bundles`]) a
/// read answers `None` for a name not fetched yet, so each round fetches what the last one missed and runs again (at
/// most 8 rounds); with unpacked folders it runs once.
///
/// # Errors
/// A bundle could not be read.
pub fn settle<T>(files: &crate::files::Files, mut f: impl FnMut() -> T) -> Result<T, RenderError> {
    let mut out = f();
    for _ in 0..8 {
        let missed = files.missed();
        if missed.is_empty() || files.fetch(&missed)? == 0 {
            break;
        }
        out = f();
    }
    Ok(out)
}

/// A database read for `api` (its layout: Dx9 or Dx10 / 11).
///
/// # Errors
/// The data does not read in that layout.
pub fn database(data: &[u8], api: Api) -> Result<Db, RenderError> {
    Db::parse_api(data, api.number())
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn names_and_apis() {
        assert_eq!(
            safe("/Objects/Buildings/IND Warehouse//Mesh/"),
            "Objects_Buildings_IND_Warehouse_Mesh"
        );
        assert_eq!(Api::parse("DX9"), Some(Api::Dx9));
        assert_eq!(Api::Dx10.database("MP_005"), "levels/mp_005/shaders/dx10_single.res");
        assert_eq!(Api::parse("dx12"), None);
    }

    // spec: RNDR-DX9-5
    #[test]
    fn the_same_pictures_compare_equal_and_a_shift_does_not() {
        let w = 16;
        let mut rgba = vec![0u8; 4 * w * w];
        let mut mask = vec![false; w * w];
        for y in 0..w {
            for x in 4..12 {
                let i = y * w + x;
                mask[i] = true;
                rgba[4 * i] = (x * 20) as u8;
                rgba[4 * i + 1] = 100;
                rgba[4 * i + 2] = (y * 10) as u8;
            }
        }
        let a = View {
            rgba: rgba.clone(),
            mask: mask.clone(),
            ..View::default()
        };
        let d = compare(&a, &a, w);
        assert_eq!((d.mae, d.max, d.iou, d.ssim), (0.0, 0, 1.0, 1.0));
        assert!(d.psnr.is_infinite());
        // one column more drawn in b
        let mut b = a.clone();
        for y in 0..w {
            let i = y * w + 12;
            b.mask[i] = true;
            b.rgba[4 * i + 1] = 100;
        }
        let d = compare(&a, &b, w);
        assert!(d.iou < 1.0 && d.max == 100 && d.ssim < 1.0, "{d:?}");
        let img = diff_image(&a, &b);
        assert_eq!(&img[4 * 12..4 * 12 + 4], &[200, 0, 200, 255]);
        let (sw, sh, s) = sheet(&[vec![&a.rgba[..], &b.rgba[..]]], w as u32);
        assert_eq!((sw, sh, s.len()), (32, 16, 32 * 16 * 4));
    }
}
