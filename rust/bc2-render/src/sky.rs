//! The sky (round R5d): DICE's `Systems/Weather/Shaders/Surface/EnvironmentMain` drawn on a dome around the camera,
//! as the weather renderer draws it (spec RNDR-SKY-1 to -3).
//!
//! What is from the data (the level's own database, read on `MP_005`, Wake Island and the other levels):
//! - the entry's main-pass programs (key byte 0x30 = 0) come in four variants (key byte 0x37): 3 reads the scene's
//!   linear depth (`DepthBuffer`), the panoramic cloud texture and its alpha, 0 the depth and the texture, 1 the depth
//!   alone, 2 nothing; all with the state `0x481` (blended `SRC_ALPHA` / `INV_SRC_ALPHA`, depth tested, not written,
//!   back faces culled) and one vertex layout: `TEXCOORD0` half4 position at 0, `TEXCOORD1` half4 at 8, `TEXCOORD2`
//!   float4 at 16, `TEXCOORD3` float3 at 32 (44 bytes);
//! - the vertex shader places a unit dome at `0.9 x g_viewDistance.x` through `worldViewProjMatrix` and passes its
//!   world position (`worldMatrix`); the pixel shader takes the view direction from `cameraPos` minus that position:
//!   a cubic horizon gradient in the elevation per channel (`g_horizontalCoefficientsR/G/B`, times
//!   `g_horizontalGainAndMore.x`), a Gaussian halo about the sun (`g_muAndSigma`, a power `.z`, an amount `.y`, the
//!   halo colour times `.w`; the back side's gain `g_haloBleedPowerAndMore.y`; a bleed `.x` with
//!   `g_haloColorAndHaloBleedGain.w`), the haze colour below `g_hazeColorAndHazeFadeMin.w` .. `
//!   g_sunDirectionAndHazeFadeMax.w` of elevation, a Henyey-Greenstein sun disc (`g = 1 - g_mainPassAndMore.z`, colour
//!   `g_sunColorAndGain.xyz` times `.w` squared, only when `g_mainPassAndMore.x > 0.5`), and the panoramic clouds
//!   (azimuth and polar angle into `g_panoramicUVRanges`, times `g_tileFactor.x`, less `g_additiveThreshhold.x`, times
//!   `g_panoramicTransparency.x`); where the scene drew something (`DepthBuffer` taken back to a depth below
//!   0.999999 with `g_depthFactors.zw`) only the haze and horizon colour, no clouds and no sun. Alpha 1.
//! - the values: the weather state's `Sky` (`HorizontalGain`, `HaloAlphaGain`, `HaloAlphaPower`, `HaloGain`,
//!   `HaloBleedPower`, `HaloBackReflectionGain`, `HaloColor`, `HaloBleedGain`, `HazeColor`, `HazeFadeMin` / `Max`,
//!   `Mu`, `Sigma`, `HorizontalCoefficientsR/G/B`), `Sun` (`Color`, `Gain`, `Size`), `Clouds` (its
//!   `PanoramicCloudLayer`: UV ranges, `TileFactor`, `AdditiveThreshhold`, `Trancparency`, `Rotation`), the
//!   settings' `SkydomeEnable` and `PanoramicCloudBlendMode` and the static cloud layer's panoramic textures
//!   ([`crate::weather::Dome`]).
//!
//! **Read by name, not proven** (the capture): which `Sky` field goes in which component (the names above follow the
//! constants' names and the shader's use), the UV ranges from the layer's 0..1 ranges (azimuth `x 2 pi`, the polar
//! angle `(1 - y) x pi / 2`), the dome's tessellation (the engine's own dome mesh is not in the data: a UV sphere
//! here), `g_viewDistance` ([`VIEW_DISTANCE`], the views' far plane) and the sun direction (the light's placeholder,
//! [`crate::weather::NOON_DIR`]).

use std::collections::HashMap;
use std::sync::Arc;

use bc2_formats::shaderdb::query;

use crate::dxbc;
use crate::error::RenderError;
use crate::files::Files;
use crate::material::{self, Db, Draw, Prepared, RenderState, TextureFiles};
use crate::terrain::RawTexture;
use crate::weather::{Fields, Weather};

/// The weather renderer's sky entry.
pub const ENTRY: &str = "Systems/Weather/Shaders/Surface/EnvironmentMain";

/// `g_viewDistance`: the dome stands at 0.9 of it. The views' far plane (the editor's `FAR`, the examples' 4,000 m).
pub const VIEW_DISTANCE: f32 = 4000.0;

/// Whether the views draw the panoramic cloud layer ([`load`]'s `clouds`): not until its composite is proven.
pub const CLOUDS: bool = false;

/// Bytes per dome vertex (the entry's layout).
pub const STRIDE: u32 = 44;

/// Rings from the zenith to the nadir, and segments around, of the dome.
const RINGS: u32 = 24;
const SEGMENTS: u32 = 48;

/// `f32` as IEEE half (round to nearest; the dome's coordinates lie in -1..1).
#[must_use]
pub fn to_half(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let man = b & 0x7f_ffff;
    if exp <= 0 {
        if exp < -10 {
            return sign;
        }
        let m = (man | 0x80_0000) >> (1 - exp);
        return sign | ((m + 0x1000) >> 13) as u16;
    }
    if exp >= 31 {
        return sign | 0x7c00;
    }
    let h = (u32::from(sign) << 16) | ((exp as u32) << 23) | man;
    sign | ((((h >> 13) & 0x7fff) + ((man >> 12) & 1)) as u16)
}

/// The cloud shell's centre (the earth's, 6,374,500 m below the origin) and its two radii (5,500 m and 5,000 m up),
/// as the weather renderer's dome set-up has them (0x00BE2040).
const EARTH_CENTRE_Y: f64 = -6_374_500.0;
const CLOUD_TOP: f64 = 6_380_000.0;
const CLOUD_BOTTOM: f64 = 6_379_500.0;

/// Where the ray from `p` along `dir` leaves the sphere of radius `r` about the earth's centre, as 0x00BE2040 takes
/// the root: `(b - sqrt(D)) / 2`, else `(sqrt(D) - b) / 2` when that is negative; `None` without a hit.
fn shell_hit(p: [f64; 3], dir: [f64; 3], r: f64) -> Option<[f64; 3]> {
    let oc = [p[0], p[1] - EARTH_CENTRE_Y, p[2]];
    let b = 2.0 * (dir[0] * oc[0] + dir[1] * oc[1] + dir[2] * oc[2]);
    let d = b * b - 4.0 * (oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2] - r * r);
    if d < 0.0 {
        return None;
    }
    let mut t = (d.sqrt() - b) * -0.5;
    if t < 0.0 {
        t = (d.sqrt() - b) * 0.5;
    }
    Some([p[0] + t * dir[0], p[1] + t * dir[1], p[2] + t * dir[2]])
}

/// A unit sphere seen from inside (counter-clockwise on screen from its centre), in the entry's 44-byte layout as the
/// weather renderer fills its own dome (0x00BE2040): half4 (position, the cloud shell's thickness along the view ray
/// between 5,000 m and 5,500 m), half3 (minus the earth's normal where the ray meets the shell's top) and a pad,
/// then floats (hit x, z), (hit x, z), (hit x, y, z) of that point. DICE's programs read the position alone;
/// BF1943's translated volumetric programs read the rest. Vertices and 32-bit indices.
#[must_use]
pub fn dome() -> (Vec<u8>, Vec<u8>) {
    let mut vb = Vec::new();
    for r in 0..=RINGS {
        let polar = std::f32::consts::PI * r as f32 / RINGS as f32;
        for s in 0..=SEGMENTS {
            let az = std::f32::consts::TAU * s as f32 / SEGMENTS as f32;
            let p = [polar.sin() * az.cos(), polar.cos(), polar.sin() * az.sin()];
            let pd = p.map(f64::from);
            let len = (pd[0] * pd[0] + pd[1] * pd[1] + pd[2] * pd[2]).sqrt().max(1e-12);
            let dir = pd.map(|v| v / len);
            let top = shell_hit(pd, dir, CLOUD_TOP);
            let thickness = match (top, shell_hit(pd, dir, CLOUD_BOTTOM)) {
                (Some(a), Some(b)) => ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt(),
                _ => 0.0,
            };
            let hit = top.unwrap_or([0.0; 3]);
            let normal = top.map_or([0.0, -1.0, 0.0], |h| {
                [
                    -h[0] / CLOUD_TOP,
                    -(h[1] - EARTH_CENTRE_Y) / CLOUD_TOP,
                    -h[2] / CLOUD_TOP,
                ]
            });
            for c in [p[0], p[1], p[2], thickness as f32] {
                vb.extend(to_half(c).to_le_bytes());
            }
            for c in normal {
                vb.extend(to_half(c as f32).to_le_bytes());
            }
            vb.extend([0, 0]);
            for c in [hit[0], hit[2], hit[0], hit[2], hit[0], hit[1], hit[2]] {
                vb.extend((c as f32).to_le_bytes());
            }
        }
    }
    let row = SEGMENTS + 1;
    let mut ib = Vec::new();
    for r in 0..RINGS {
        for s in 0..SEGMENTS {
            let a = r * row + s;
            for i in [a, a + row, a + 1, a + 1, a + row, a + row + 1] {
                ib.extend(i.to_le_bytes());
            }
        }
    }
    (vb, ib)
}

fn first(f: &Fields, k: &str, default: f32) -> f32 {
    f.get(k).and_then(|v| v.first().copied()).unwrap_or(default)
}

fn four(f: &Fields, k: &str) -> [f32; 4] {
    let v = f.get(k);
    [0, 1, 2, 3].map(|i| v.and_then(|v| v.get(i).copied()).unwrap_or(0.0))
}

/// The camera values the weather renderer folds into the sky's constants (0x00BDDA10): the near and far planes, and
/// the volumetric cloud texture's size (`g_invVolTextureSizeAndScale`; `None`: no texture, written as 1 x 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyView {
    /// The camera's near plane.
    pub near: f32,
    /// The camera's far plane.
    pub far: f32,
    /// `g_volTexture`'s width and height.
    pub volume_size: Option<[u32; 2]>,
}

impl Default for SkyView {
    fn default() -> Self {
        Self {
            near: 0.5,
            far: VIEW_DISTANCE,
            volume_size: None,
        }
    }
}

/// The entry's constants by name for a weather state, as the PC weather renderer writes them in its main pass
/// (spec RNDR-SKY-2, round RX-REND1: 0x00BE33C0 resolves the 36 names, 0x00BDDA10 writes each every frame through
/// 0x005BB850 from the state's `DynamicSkyData`, `DynamicSunData` and `DynamicCloudLayerData`, by field offset):
///
/// - `g_mainPassAndMore` (1, 0, `Sun.Size`, `VolumetricCloudsEnable`), `g_sunColorAndGain` (`Sun.Color`, `Gain`);
/// - `g_horizontalGainAndMore` (`HorizontalGain`, `HaloAlphaGain`, `HaloAlphaPower`, `HaloGain`), `g_muAndSigma`
///   (`Mu`, `Sigma`), `g_horizontalCoefficientsR/G/B`, `g_haloColorAndHaloBleedGain` (`HaloColor`,
///   `HaloBleedGain`), `g_haloBleedPowerAndMore` (`HaloBleedPower`, `HaloBackReflectionGain`, 0, 0),
///   `g_hazeColorAndHazeFadeMin` (`HazeColor`, `HazeFadeMin`), `g_sunDirectionAndHazeFadeMax` (the sun's
///   direction, `HazeFadeMax`);
/// - the cloud layer: `g_cloudMasks` (`LinearMaskMin`, `LinearMaskMax`, `LinearMaskRotation` x 2 pi,
///   `DistanceFadeRatio`), `g_uv01Offset`, `g_uv23Offset`, `g_uv23Tiling` (1, 1, 1, 1);
/// - the volumetric plane: `g_invVolTextureSizeAndScale` (1 / width, 1 / height, `ParallaxScale`, 0),
///   `g_ambientColorDenseAndGlowSize`, `g_ambientColorThin` (with `WrapAmount`), `g_shadingConstants` (`Ka`, `Kd`,
///   `Kg`, `Ksc`), `g_alphaLevels` (`LevelLow`, `LevelHigh`, `LevelMid`, `Krim`), `g_gradient`, `g_uv01Tiling` (1, 1,
///   `VolumetricLayerTiling`), `g_minSamplesAndMore` (`MinSamples`, `MaxSamples`, `NormalMipBias`,
///   `NormalWrapBias`);
/// - the panoramic layer: `g_panoramicUVRanges` (`PanoramicUVMinX`, `MaxX`, `MinY`, `MaxY`, each x 2 pi),
///   `g_tileFactor`, `g_additiveThreshhold`, `g_panoramicTransparency` (each in all four), `g_panoramicRotation`
///   (`Rotation` / 360 x 2 pi in all four);
/// - the state: `g_viewDistance` (near + (min(far, `ViewDistance`) - near) x `Zmin` in all four), `g_zFadeParams`
///   (`Zmax`, `Zmin`, 0, 0), `g_depthFactors` (near, far, far / (far - near), -far near / (far - near)).
///
/// `towards`: towards the sun (the engine writes the sun's direction; the views use the light's placeholder,
/// RNDR-WTHR-4), its negation written.
#[must_use]
pub fn values(w: &Weather, towards: [f32; 3], view: SkyView) -> HashMap<&'static str, [f32; 4]> {
    let (sky, sun, clouds, vol, pano, st) = (
        &w.sky,
        &w.sun,
        &w.clouds,
        &w.cloud_volume,
        &w.cloud_panoramic,
        &w.values,
    );
    let len = towards.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
    let d = towards.map(|v| -v / len);
    let tau = std::f32::consts::TAU;
    let all = |v: f32| [v; 4];
    let xyz_w = |a: [f32; 4], w: f32| [a[0], a[1], a[2], w];
    let mut v = HashMap::new();
    v.insert(
        "g_mainPassAndMore",
        [
            1.0,
            0.0,
            first(sun, "Size", 0.01),
            if w.dome.volumetric == Some(true) { 1.0 } else { 0.0 },
        ],
    );
    v.insert("g_sunColorAndGain", xyz_w(four(sun, "Color"), first(sun, "Gain", 1.0)));
    v.insert(
        "g_horizontalGainAndMore",
        [
            first(sky, "HorizontalGain", 1.0),
            first(sky, "HaloAlphaGain", 1.0),
            first(sky, "HaloAlphaPower", 1.0),
            first(sky, "HaloGain", 1.0),
        ],
    );
    let (mu, sigma) = (four(sky, "Mu"), four(sky, "Sigma"));
    v.insert("g_muAndSigma", [mu[0], mu[1], sigma[0], sigma[1]]);
    v.insert("g_horizontalCoefficientsR", four(sky, "HorizontalCoefficientsR"));
    v.insert("g_horizontalCoefficientsG", four(sky, "HorizontalCoefficientsG"));
    v.insert("g_horizontalCoefficientsB", four(sky, "HorizontalCoefficientsB"));
    v.insert(
        "g_haloColorAndHaloBleedGain",
        xyz_w(four(sky, "HaloColor"), first(sky, "HaloBleedGain", 0.0)),
    );
    v.insert(
        "g_haloBleedPowerAndMore",
        [
            first(sky, "HaloBleedPower", 1.0),
            first(sky, "HaloBackReflectionGain", 1.0),
            0.0,
            0.0,
        ],
    );
    v.insert(
        "g_hazeColorAndHazeFadeMin",
        xyz_w(four(sky, "HazeColor"), first(sky, "HazeFadeMin", 0.0)),
    );
    v.insert(
        "g_sunDirectionAndHazeFadeMax",
        [d[0], d[1], d[2], first(sky, "HazeFadeMax", 0.0)],
    );
    // the cloud layer (DynamicCloudLayerData)
    v.insert(
        "g_cloudMasks",
        [
            first(clouds, "LinearMaskMin", 0.0),
            first(clouds, "LinearMaskMax", 0.0),
            first(clouds, "LinearMaskRotation", 0.0) * tau,
            first(clouds, "DistanceFadeRatio", 0.0),
        ],
    );
    v.insert("g_uv01Offset", four(clouds, "UV01Offset"));
    v.insert("g_uv23Offset", four(clouds, "UV23Offset"));
    v.insert("g_uv23Tiling", all(1.0));
    // its volumetric plane (DynamicCloudVolumeLayerData)
    let [vw, vh] = view.volume_size.unwrap_or([1, 1]).map(|s| s.max(1) as f32);
    v.insert(
        "g_invVolTextureSizeAndScale",
        [1.0 / vw, 1.0 / vh, first(vol, "ParallaxScale", 0.0), 0.0],
    );
    v.insert(
        "g_ambientColorDenseAndGlowSize",
        xyz_w(four(vol, "AmbientColorDense"), first(vol, "GlowSize", 0.0)),
    );
    v.insert(
        "g_ambientColorThin",
        xyz_w(four(vol, "AmbientColorThin"), first(vol, "WrapAmount", 0.0)),
    );
    v.insert(
        "g_shadingConstants",
        [
            first(vol, "Ka", 0.0),
            first(vol, "Kd", 0.0),
            first(vol, "Kg", 0.0),
            first(vol, "Ksc", 0.0),
        ],
    );
    v.insert(
        "g_alphaLevels",
        [
            first(vol, "LevelLow", 0.0),
            first(vol, "LevelHigh", 0.0),
            first(vol, "LevelMid", 0.0),
            first(vol, "Krim", 0.0),
        ],
    );
    v.insert("g_gradient", four(vol, "Gradient"));
    let tiling = four(vol, "VolumetricLayerTiling");
    v.insert("g_uv01Tiling", [1.0, 1.0, tiling[0], tiling[1]]);
    v.insert(
        "g_minSamplesAndMore",
        [
            first(vol, "MinSamples", 0.0),
            first(vol, "MaxSamples", 0.0),
            first(vol, "NormalMipBias", 0.0),
            first(vol, "NormalWrapBias", 0.0),
        ],
    );
    // the panoramic layer (DynamicPanoramicCloudLayerData)
    v.insert(
        "g_panoramicUVRanges",
        [
            first(pano, "PanoramicUVMinX", 0.0) * tau,
            first(pano, "PanoramicUVMaxX", 0.0) * tau,
            first(pano, "PanoramicUVMinY", 0.0) * tau,
            first(pano, "PanoramicUVMaxY", 0.0) * tau,
        ],
    );
    v.insert("g_tileFactor", all(first(pano, "TileFactor", 0.0)));
    v.insert("g_additiveThreshhold", all(first(pano, "AdditiveThreshhold", 0.0)));
    v.insert("g_panoramicTransparency", all(first(pano, "Trancparency", 0.0)));
    v.insert("g_panoramicRotation", all(first(pano, "Rotation", 0.0) / 360.0 * tau));
    // the state (WeatherSystemState) and the camera
    let (n, f) = (view.near, view.far);
    let zmin = first(st, "Zmin", 1.0);
    let reach = f.min(first(st, "ViewDistance", f));
    v.insert("g_viewDistance", all((1.0 - zmin) * n + reach * zmin));
    v.insert("g_zFadeParams", [first(st, "Zmax", 1.0), zmin, 0.0, 0.0]);
    let q = f / (f - n).max(1e-6);
    v.insert("g_depthFactors", [n, f, q, -n * q]);
    v
}
/// The variant (key byte 0x37) for what the dome has: the panoramic texture and its alpha (3), the texture (0), or
/// neither (1: the depth alone).
#[must_use]
pub fn variant(texture: bool, alpha: bool) -> u8 {
    match (texture, alpha) {
        (true, true) => 3,
        (true, false) => 0,
        _ => 1,
    }
}

/// The engine's Henyey-Greenstein LUT (`g_henyeyGreensteinDotLUT`), made at 0x00BE33C0: 1,024 x 128.
pub const HG_LUT: &str = "Weather/HenyeyGreensteinDotLUT";
/// The engine's elliptic Gaussian LUT (`g_gaussian2dEllipticLUT`), made at 0x00BE33C0: 256 x 256.
pub const GAUSS_LUT: &str = "Weather/Gaussian2DEllipticLUT";

/// A value as the engine stores it in its 16-bit float LUTs (rounded to a half and back).
fn as_half(v: f32) -> f32 {
    crate::half(to_half(v))
}

/// The weather renderer's two LUTs as the engine fills them at 0x00BE33C0 (spec RNDR-SKY-4), each value rounded to
/// a half as its 16-bit float texture holds it, here as `R32_FLOAT` engine textures:
/// - [`HG_LUT`], 1,024 wide and 128 high: texel (j, i) is `(1 - g^2)^2 / (4 pi (1 + g^2 - 2 g c)^1.5)` with
///   `g = i / 128`, `c = j / 1,024`;
/// - [`GAUSS_LUT`], 256 x 256: texel (j, i) is `exp(-(x^2 / (2 s^2) + y^2 / (2 s^2))) / (2 pi s s)` with
///   `x = j / 256 x 2 - 1`, `y = i / 256 x 2 - 1`, `s = 0.5`.
#[must_use]
pub fn luts() -> HashMap<String, RawTexture> {
    let pi4 = 4.0 * std::f32::consts::PI;
    let (hw, hh) = (1024u32, 128u32);
    let mut hg = Vec::with_capacity((hw * hh * 4) as usize);
    for i in 0..hh {
        let g = i as f32 / hh as f32;
        for j in 0..hw {
            let c = j as f32 / hw as f32;
            let v = (1.0 - g * g).powf(2.0) / ((g * g + 1.0 - 2.0 * g * c).powf(1.5) * pi4);
            hg.extend(as_half(v).to_le_bytes());
        }
    }
    let n = 256u32;
    let s = 0.5f32;
    let mut ga = Vec::with_capacity((n * n * 4) as usize);
    for i in 0..n {
        let y = i as f32 / n as f32 * 2.0 - 1.0;
        for j in 0..n {
            let x = j as f32 / n as f32 * 2.0 - 1.0;
            let e = x.abs().powf(2.0) / (s.powf(2.0) * 2.0) + y.abs().powf(2.0) / (s.powf(2.0) * 2.0);
            let v = (-e).exp() / (s * std::f32::consts::TAU * s);
            ga.extend(as_half(v).to_le_bytes());
        }
    }
    let raw = |width, height, data| RawTexture {
        width,
        height,
        format: 41,
        texel: 4,
        data,
    };
    HashMap::from([
        (HG_LUT.to_owned(), raw(hw, hh, hg)),
        (GAUSS_LUT.to_owned(), raw(n, n, ga)),
    ])
}

/// The sky dome of a level, ready to draw ([`load_view`] for the default camera: [`SkyView`]).
///
/// # Errors
/// As [`load_view`].
pub fn load(
    files: &Files,
    db: &Db,
    w: &Weather,
    towards: [f32; 3],
    clouds: bool,
    cache: &mut TextureFiles,
) -> Result<Prepared, RenderError> {
    load_view(files, db, w, towards, clouds, SkyView::default(), cache)
}

/// The sky dome of a level, ready to draw (one draw, its centre none: [`crate::live::Key::Sky`] follows the camera),
/// its constants as the engine writes them ([`values`]) and its engine textures: `DepthBuffer`, the panoramic layer's
/// texture and alpha, the volumetric plane's `g_volTexture` and the two LUTs ([`luts`]: the caller hands them to the
/// device as engine textures by [`HG_LUT`] / [`GAUSS_LUT`]).
///
/// The main-pass program (key byte 0x30 = 0) drawn is the one whose engine textures are all at hand and that reads
/// the most of them (DICE's variants, key byte 0x37: 3 with the panoramic texture and its alpha, 0 with the texture,
/// 1 the depth alone; BF1943's translated programs: the volumetric one when the settings' `VolumetricCloudsEnable`
/// holds and the texture reads). `clouds`: offer the panoramic layer (DICE's variants 3 / 0). Off in the views
/// ([`CLOUDS`]) until RNDR-SKY-3 is settled.
///
/// # Errors
/// The settings turn the dome off, or the database has no main-pass program of the entry.
pub fn load_view(
    files: &Files,
    db: &Db,
    w: &Weather,
    towards: [f32; 3],
    clouds: bool,
    view: SkyView,
    cache: &mut TextureFiles,
) -> Result<Prepared, RenderError> {
    if w.dome.enabled == Some(false) {
        return Err(RenderError::Data(
            "the weather's settings turn the sky dome off (SkydomeEnable false)".into(),
        ));
    }
    let progs = db
        .entry_programs(ENTRY)
        .ok_or_else(|| RenderError::Data(format!("{ENTRY}: not in the database")))?;
    let has = |name: &Option<String>, cache: &mut TextureFiles| {
        name.as_ref()
            .filter(|n| material::texture(files, cache, n).is_some())
            .cloned()
    };
    let panoramic = if clouds { has(&w.dome.panoramic, cache) } else { None };
    let alpha = if panoramic.is_some() && w.dome.blend_mode.contains("Alpha") {
        has(&w.dome.panoramic_alpha, cache)
    } else {
        None
    };
    let volume = if w.dome.volumetric == Some(true) {
        has(&w.dome.volume, cache)
    } else {
        None
    };
    let volume_size = volume.as_ref().and_then(|n| {
        let b = material::texture(files, cache, n)?;
        Some([crate::u32_at(b, 16), crate::u32_at(b, 20)])
    });
    let name = |b: &[u8]| b.iter().map(|&c| char::from(c)).collect::<String>();
    // an engine texture by the name the block gives it: the key it is drawn with, `None` when not at hand
    let source = |n: &str| -> Option<String> {
        match n {
            "DepthBuffer" => Some(crate::water::DEPTH.to_owned()),
            "g_panoramicTexture" => panoramic.clone(),
            "g_panoramicAlpha" => alpha.clone(),
            "g_volTexture" => volume.clone(),
            "g_henyeyGreensteinDotLUT" => Some(HG_LUT.to_owned()),
            "g_gaussian2dEllipticLUT" => Some(GAUSS_LUT.to_owned()),
            _ => None,
        }
    };
    // per main-pass program: the textures its pixel shader reads, by point (`None`: one is not at hand)
    let reads = |k: usize| -> Option<Vec<(u32, String)>> {
        let prog = db.programs.get(k)?;
        let ps = db.ps.get(prog.ps)?;
        let engine: HashMap<u32, String> = query::block_engine_textures(db.param(prog.block2), false)
            .iter()
            .map(|(n, s)| (u32::from(*s), name(n)))
            .collect();
        dxbc::reflect(&ps.code)
            .resources
            .iter()
            .filter(|r| r.kind == 2)
            // the block's engine name for the point, else the shader's own (`texture_<name>`): a translated
            // program's block names its textures by the source's sampler points, not the compiled ones
            .map(|r| {
                let n = engine
                    .get(&r.point)
                    .cloned()
                    .unwrap_or_else(|| r.name.strip_prefix("texture_").unwrap_or(&r.name).to_owned());
                source(&n).map(|key| (r.point, key))
            })
            .collect()
    };
    let main: Vec<usize> = progs
        .iter()
        .copied()
        .filter(|&k| db.programs.get(k).is_some_and(|p| p.key_byte(0x30) == 0))
        .collect();
    let want = variant(panoramic.is_some(), alpha.is_some());
    let (k, textures) = main
        .iter()
        .filter_map(|&k| reads(k).map(|t| (k, t)))
        // the most textures, then DICE's variant for what is at hand, then the database's order
        .max_by_key(|(k, t)| {
            let dice = db.programs.get(*k).is_some_and(|p| p.key_byte(0x37) == want);
            (t.len(), dice, std::cmp::Reverse(*k))
        })
        .ok_or_else(|| RenderError::Data(format!("{ENTRY}: no main-pass program")))?;
    let prog = db.programs.get(k).ok_or(RenderError::Data("program".into()))?;
    let (vs, ps) = (
        db.vs.get(prog.vs).ok_or(RenderError::Data("vs".into()))?,
        db.ps.get(prog.ps).ok_or(RenderError::Data("ps".into()))?,
    );
    let block = db.param(prog.block2);
    let state = RenderState::of(prog.state.0, prog.state.1);
    let ps_reflect = Arc::new(dxbc::reflect(&ps.code));
    let vs_reflect = Arc::new(dxbc::reflect(&vs.code));
    let vals = values(w, towards, SkyView { volume_size, ..view });
    let constants = query::block_constants(block, false);
    // the stored values with the engine's written over them by name
    let material: Vec<(u8, [f32; 4])> = constants
        .iter()
        .map(|c| (c.register, vals.get(name(c.name).as_str()).copied().unwrap_or(c.values)))
        .collect();
    // the vertex shader's own block: g_viewDistance (the dome's radius over 0.9) and the cloud masks
    let vs_extra = query::block_constants(db.param(vs.param), false)
        .iter()
        .filter_map(|c| vals.get(name(c.name).as_str()).map(|v| (c.register, *v)))
        .collect();
    let (vertices, indices) = dome();
    let draw = Draw {
        part: "sky".to_owned(),
        entry: ENTRY.to_owned(),
        program: k,
        vs: Arc::clone(&vs.code),
        ps: Arc::clone(&ps.code),
        vs_reflect,
        ps_reflect,
        elements: db.elements(&vs.tail).into_iter().filter(|e| e.slot == 0).collect(),
        vertex_offset: 0,
        stride: STRIDE,
        index_count: (indices.len() / 4) as u32,
        first_index: 0,
        kind: 0,
        bones: None,
        material,
        vs_extra,
        ps_extra: Vec::new(),
        named: material::engine_named(&constants),
        ps_window: query::block_registers(block),
        textures,
        vs_textures: Vec::new(),
        samplers: db.samplers(db.param(ps.param)),
        vs_samplers: Vec::new(),
        class: material::draw_class(state.as_ref(), &ps.code),
        state,
        centre: None,
        bounds: None,
    };
    let mut notes = Vec::new();
    if w.dome.volumetric == Some(true) && w.dome.volume.is_some() && volume.is_none() {
        notes.push("sky: the volumetric cloud texture is not readable".to_owned());
    }
    if clouds && w.dome.panoramic.is_some() && panoramic.is_none() {
        notes.push("sky: the panoramic cloud texture is not readable; drawn without clouds".to_owned());
    }
    Ok(Prepared {
        mesh: ENTRY.to_owned(),
        draws: vec![draw],
        notes,
        vertices: Arc::new(vertices),
        indices: Arc::new(indices),
        wide: true,
        bounds: None,
        shader_set: String::new(),
        lods: Vec::new(),
    })
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::expect_used
)]
mod tests {
    use super::*;

    #[test]
    fn halves_round_trip() {
        for v in [0.0f32, 1.0, -1.0, 0.5, 0.333_333, -0.6, 0.999] {
            let back = crate::half(to_half(v));
            assert!((back - v).abs() <= v.abs() * 1e-3 + 1e-6, "{v} -> {back}");
        }
    }

    #[test]
    fn the_dome_is_a_closed_unit_sphere() {
        let (vb, ib) = dome();
        let n = vb.len() / STRIDE as usize;
        assert_eq!(n, ((RINGS + 1) * (SEGMENTS + 1)) as usize);
        assert_eq!(ib.len() / 4, (RINGS * SEGMENTS * 6) as usize);
        for v in 0..n {
            let h = |k: usize| crate::half(u16::from_le_bytes([vb[v * 44 + 2 * k], vb[v * 44 + 2 * k + 1]]));
            let r = (h(0) * h(0) + h(1) * h(1) + h(2) * h(2)).sqrt();
            assert!((r - 1.0).abs() < 2e-3, "vertex {v}: radius {r}");
        }
        // the zenith: the shell 500 m thick straight up, its top 5,500 m above the origin, the normal down
        let h = |k: usize| crate::half(u16::from_le_bytes([vb[2 * k], vb[2 * k + 1]]));
        let f = |o: usize| f32::from_le_bytes([vb[o], vb[o + 1], vb[o + 2], vb[o + 3]]);
        assert!((h(3) - 500.0).abs() < 1.0, "thickness {}", h(3));
        assert!((h(5) + 1.0).abs() < 1e-3);
        assert!((f(36) - 5500.0).abs() < 1.0, "hit y {}", f(36));
        assert!(f(32).abs() < 1e-3 && f(40).abs() < 1e-3);
    }

    // spec: RNDR-SKY-2
    #[test]
    fn values_follow_the_engine_feed_by_field() {
        let mut w = Weather::default();
        w.sky.insert("HorizontalGain".into(), vec![2.0]);
        w.sky.insert("HazeColor".into(), vec![0.25, 0.5, 0.75]);
        w.sky.insert("HazeFadeMin".into(), vec![-0.25]);
        w.sky
            .insert("HorizontalCoefficientsB".into(), vec![0.0, 0.0, -0.1, 0.3]);
        w.sun.insert("Size".into(), vec![0.007]);
        w.clouds.insert("LinearMaskRotation".into(), vec![0.5]);
        w.clouds.insert("UV01Offset".into(), vec![0.1, 0.2, 0.3, 0.4]);
        w.cloud_panoramic.insert("PanoramicUVMaxY".into(), vec![0.3]);
        w.cloud_panoramic.insert("Rotation".into(), vec![90.0]);
        w.cloud_volume.insert("Ka".into(), vec![0.6]);
        w.cloud_volume.insert("AmbientColorDense".into(), vec![0.1, 0.2, 0.3]);
        w.cloud_volume.insert("GlowSize".into(), vec![4.0]);
        w.cloud_volume.insert("VolumetricLayerTiling".into(), vec![3.0, 5.0]);
        w.values.insert("Zmin".into(), vec![0.5]);
        w.values.insert("Zmax".into(), vec![0.9]);
        w.values.insert("ViewDistance".into(), vec![1000.0]);
        w.dome.volumetric = Some(true);
        let view = SkyView {
            near: 1.0,
            far: 2000.0,
            volume_size: Some([256, 128]),
        };
        let v = values(&w, [0.0, 2.0, 0.0], view);
        assert_eq!(v["g_horizontalGainAndMore"][0], 2.0);
        assert_eq!(v["g_hazeColorAndHazeFadeMin"], [0.25, 0.5, 0.75, -0.25]);
        assert_eq!(v["g_horizontalCoefficientsB"], [0.0, 0.0, -0.1, 0.3]);
        assert_eq!(v["g_sunDirectionAndHazeFadeMax"][1], -1.0);
        assert_eq!(v["g_mainPassAndMore"], [1.0, 0.0, 0.007, 1.0]);
        let tau = std::f32::consts::TAU;
        assert_eq!(v["g_panoramicUVRanges"], [0.0, 0.0, 0.0, 0.3 * tau]);
        assert!((v["g_panoramicRotation"][3] - tau / 4.0).abs() < 1e-6);
        assert!((v["g_cloudMasks"][2] - 0.5 * tau).abs() < 1e-6);
        assert_eq!(v["g_uv01Offset"], [0.1, 0.2, 0.3, 0.4]);
        assert_eq!(v["g_uv01Tiling"], [1.0, 1.0, 3.0, 5.0]);
        assert_eq!(v["g_ambientColorDenseAndGlowSize"], [0.1, 0.2, 0.3, 4.0]);
        assert_eq!(v["g_shadingConstants"][0], 0.6);
        assert_eq!(v["g_invVolTextureSizeAndScale"][..2], [1.0 / 256.0, 1.0 / 128.0]);
        // near + (min(far, ViewDistance) - near) x Zmin
        assert_eq!(v["g_viewDistance"], [500.5; 4]);
        assert_eq!(v["g_zFadeParams"], [0.9, 0.5, 0.0, 0.0]);
        assert_eq!(v["g_depthFactors"][..2], [1.0, 2000.0]);
        assert_eq!(variant(true, true), 3);
        assert_eq!(variant(true, false), 0);
        assert_eq!(variant(false, false), 1);
    }

    // spec: RNDR-SKY-4
    #[test]
    fn the_luts_are_the_engines() {
        let l = luts();
        let hg = &l[HG_LUT];
        assert_eq!((hg.width, hg.height, hg.data.len()), (1024, 128, 1024 * 128 * 4));
        let at = |t: &RawTexture, x: usize, y: usize| {
            let k = (y * t.width as usize + x) * 4;
            f32::from_le_bytes([t.data[k], t.data[k + 1], t.data[k + 2], t.data[k + 3]])
        };
        // g = 0: isotropic, 1 / (4 pi)
        assert!((at(hg, 500, 0) - 1.0 / (4.0 * std::f32::consts::PI)).abs() < 1e-4);
        // g = 0.5, c = 0.5: (0.75^2) / (4 pi 0.75^1.5)
        let want = 0.5625 / (4.0 * std::f32::consts::PI * 0.75f32.powf(1.5));
        assert!((at(hg, 512, 64) - want).abs() < 1e-3 * want);
        let g = &l[GAUSS_LUT];
        assert_eq!((g.width, g.height), (256, 256));
        // the centre texel (x = y = 0): 1 / (2 pi 0.25)
        assert!((at(g, 128, 128) - 2.0 / std::f32::consts::PI).abs() < 2e-3);
        assert!(at(g, 0, 0) < at(g, 64, 64));
    }
}
