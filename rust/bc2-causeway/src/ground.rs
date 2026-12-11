//! The terrain's ground cover (undergrowth: grass, ferns, litter) as the game draws it, for causeway's `GCOV` chunk
//! (round BOT-18a; causeway docs/06-format.md 6.3.10). No causeway types: [`crate::scene`] maps the result.
//!
//! What the game does, and what is read here:
//!
//! - **Types** (VEG-UG-2 / -5): each patch shader of the level's `VisualTerrain` (`Terrains/<T>/<T>.Visual.res`)
//!   carries one group of undergrowth types per layer that grows undergrowth; a type is a mesh and 12 numbers
//!   (`Density`, `Variation`, `MinMask`, `MaxMask`, `MinScale` x / y, `MaxScale` x / y, `MinMaskScaleFactor` x / y,
//!   `WindScale`, `ViewDistance`). Its height is the mesh's LOD0 bounds top (`<mesh>.res`, MSET-LOD-1) times the mean
//!   y scale (the y scale scales the instance's height and depth, x its width: VEG-UG-7).
//! - **Where** (the `UgMaskShaders/<layers>` pixel shader, read from its Dx11 bytecode in round BOT-18a): per pixel the
//!   shader walks the layers from the last named (top) down; each layer above the bottom one takes
//!   `w = rest x mask` of the weight still left and leaves `rest x (1 - mask)`; the bottom layer takes
//!   `overlay(rest, mask)` (`2 x rest x mask` below `rest` 0.5, else `1 - 2 x (1 - rest) x (1 - mask)`). A tiled
//!   layer's mask is its mask-atlas tile (+ 1e-6), the tile slot its rank among the shader's tiled layers in name
//!   order (TEDIT-VT-2), the tile spanning `flag` x `flag` patch cells (TERR-VT-7); the `Destruction` layer's mask is
//!   the dynamic (crater) mask, empty on a fresh level; rule layers compute theirs from altitude or slope with
//!   constants compiled into each shader: a shader with undergrowth on a rule layer (Battlefield 1943's grass), or
//!   whose layers do not resolve, is run instead ([`crate::ugmask`], round CONC-ALL; what still cannot run:
//!   [`GroundReport::rule_layer_types`], [`GroundReport::unrun_shaders`]). Output channel k
//!   is the k-th layer with undergrowth in name order, which is the k-th group.
//! - **Instances** (VEG-UG-7): a type keeps a sample with probability `m = clamp((w - MinMask) / (MaxMask -
//!   MinMask), 0, 1)` (a width of 1 when the two are equal), on a grid of `Density` samples per metre per axis.
//!
//! The raster is 1 m cells over the scene's box. Per cell the type with the most cover (height x coverage x m)
//! is kept, its `m` as the cell's weight. Coverage at full density is `1 - exp(-Density^2 x footprint)`, the
//! footprint the LOD0 bounds' width x depth at the mean scales (how much of the ground the instances fill seen from
//! above). The render setting scales (`Undergrowth` low / medium / high: SET-INI, VEG-UG-8) are the bot host's.

use std::collections::BTreeMap;

use bc2_formats::visual_terrain::{PatchShader, UgMesh, VisualTerrain};

use crate::ugmask::UgPrograms;

/// Raster cell value: no ground cover.
pub const NONE: u8 = 0xFF;
/// Raster cell size, metres.
pub const CELL_M: f64 = 1.0;
/// The most ground-cover layers a raster can name (`0xFF` is "none").
pub const MAX_LAYERS: usize = 255;

/// A mesh set's LOD0 bounds (min x, y, z, max x, y, z), MSET-HDR-1 / MSET-LOD-1.
#[must_use]
#[allow(clippy::many_single_char_names, reason = "the format's and the shader's short names")]
pub fn mesh_bounds(d: &[u8]) -> Option<[f32; 6]> {
    let mut o = 5usize; // a u32, z u8
    let cstr = |o: &mut usize| -> Option<()> {
        let n = d.get(*o..)?.iter().position(|&b| b == 0)?;
        *o += n + 1;
        Some(())
    };
    cstr(&mut o)?; // LOD settings
    let lods = u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?);
    o += 4;
    if lods == 0 {
        return None;
    }
    let (n, s) = (usize::from(*d.get(o + 1)?), usize::from(*d.get(o + 2)?));
    o += 3;
    for _ in 0..s {
        for _ in 0..=n {
            cstr(&mut o)?;
        }
    }
    let mut b = [0f32; 6];
    for (k, v) in b.iter_mut().enumerate() {
        *v = f32::from_le_bytes(d.get(o + 4 * k..o + 4 * k + 4)?.try_into().ok()?);
    }
    b.iter().all(|v| v.is_finite()).then_some(b)
}

/// An undergrowth type's 12 numbers (VEG-UG-5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UgValues {
    /// Samples per metre along each axis.
    pub density: f32,
    /// `MinMask`.
    pub min_mask: f32,
    /// `MaxMask`.
    pub max_mask: f32,
    /// `MinScale` (x, y).
    pub min_scale: [f32; 2],
    /// `MaxScale` (x, y).
    pub max_scale: [f32; 2],
    /// `ViewDistance`, metres at scale 1.0.
    pub view_distance: f32,
}

impl UgValues {
    /// The entry's numbers.
    #[must_use]
    pub fn of(m: &UgMesh) -> Self {
        let f = |k: usize| {
            m.values
                .get(4 * k..4 * k + 4)
                .and_then(|b| b.try_into().ok())
                .map_or(0.0, f32::from_le_bytes)
        };
        Self {
            density: f(0),
            min_mask: f(2),
            max_mask: f(3),
            min_scale: [f(4), f(5)],
            max_scale: [f(6), f(7)],
            view_distance: f(11),
        }
    }

    /// The share of samples a mask weight `w` keeps (VEG-UG-7): `clamp((w - MinMask) / (MaxMask - MinMask))`, a
    /// width of 1 when the two are equal.
    #[must_use]
    pub fn keep(&self, w: f32) -> f32 {
        let span = self.max_mask - self.min_mask;
        let f = if span > 0.0 { 1.0 / span } else { 1.0 };
        ((w - self.min_mask) * f).clamp(0.0, 1.0)
    }
}

/// One ground-cover layer of the output: an undergrowth type's size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CoverType {
    /// Grass top above the ground, metres.
    pub height: f32,
    /// Coverage at full density, 0..=1.
    pub coverage: f32,
    /// `ViewDistance`, metres.
    pub view_distance: f32,
}

impl CoverType {
    /// A type's size from its numbers and its mesh's LOD0 bounds.
    #[must_use]
    pub fn of(v: &UgValues, bounds: &[f32; 6]) -> Self {
        let sx = f32::midpoint(v.min_scale[0], v.max_scale[0]);
        let sy = f32::midpoint(v.min_scale[1], v.max_scale[1]);
        let height = (bounds[4].max(0.0) * sy).max(0.0);
        let foot = ((bounds[3] - bounds[0]) * sx).abs() * ((bounds[5] - bounds[2]) * sy).abs();
        let coverage = 1.0 - (-(v.density * v.density) * foot).exp();
        Self {
            height,
            coverage: coverage.clamp(0.0, 1.0),
            view_distance: v.view_distance.max(0.0),
        }
    }

    /// Cover at keep share `m`.
    #[must_use]
    pub fn cover(&self, m: f32) -> f32 {
        self.height * self.coverage * m
    }
}

/// How a patch shader's layer gets its mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    /// A mask-atlas tile, in this tile slot.
    Tiled(usize),
    /// The dynamic (destruction) mask: empty on a fresh level.
    Dynamic,
    /// Computed from altitude or slope by constants in the shader (the layer walk gives mask 0 above the bottom, 1 at
    /// it; a shader with undergrowth on such a layer is run instead: [`crate::ugmask`]).
    Rule,
}

/// A patch shader's layers, bottom first, and which of them grow undergrowth (their group).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderLayers {
    /// Layer names, in the name's order (bottom first).
    pub names: Vec<String>,
    /// Their kinds.
    pub kinds: Vec<LayerKind>,
    /// Per layer, its undergrowth group.
    pub group: Vec<Option<usize>>,
}

/// Every split of `t` into `l` runs of tokens joined by `_`.
fn splits(t: &[&str], l: usize, cur: &mut Vec<String>, all: &mut Vec<Vec<String>>) {
    if l <= 1 {
        cur.push(t.join("_"));
        all.push(cur.clone());
        cur.pop();
        return;
    }
    for i in 1..=t.len().saturating_sub(l - 1) {
        cur.push(t.get(..i).unwrap_or_default().join("_"));
        splits(t.get(i..).unwrap_or_default(), l - 1, cur, all);
        cur.pop();
    }
}

/// A level tag (`MP09`, `mp03`, `MP007`: one to three letters, then digits).
fn is_tag(t: &str) -> bool {
    let d = t.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let letters = t.len() - d.len();
    (1..=3).contains(&letters) && !d.is_empty() && d.chars().all(|c| c.is_ascii_digit())
}

/// A name's tokens with DICE's naming habits glued back: a level tag ([`is_tag`]) joins
/// the token after it, a one-letter suffix (`_m`, `_P`) the token before it (`MP09_FlatDirt_P` is one layer).
#[must_use]
pub fn glued(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut carry: Option<String> = None;
    for t in name.split('_') {
        if let Some(c) = carry.take() {
            out.push(format!("{c}_{t}"));
            continue;
        }
        if t.len() == 1
            && let Some(last) = out.last_mut()
        {
            last.push('_');
            last.push_str(t);
            continue;
        }
        if is_tag(t) {
            carry = Some(t.to_owned());
        } else {
            out.push(t.to_owned());
        }
    }
    out.extend(carry);
    out
}

/// Each patch shader name (after its last `/`) split into its `layers` layer names, as
/// `bc2_levelwrite::terrainpaint::segment` splits them (kept in step), seeded with the names whose [`glued`] tokens
/// number the layers (DICE's `MP09_GrassDefault_Destruction` has no other unambiguous split): a name of as many
/// tokens as layers splits at every `_`; the others take the one split that names at most one layer not seen yet,
/// repeated until nothing more splits. `None` for a name no split settles.
#[must_use]
pub fn segment(names: &[(String, usize)]) -> Vec<Option<Vec<String>>> {
    let toks: Vec<Vec<&str>> = names.iter().map(|(n, _)| n.split('_').collect()).collect();
    let mut out: Vec<Option<Vec<String>>> = names
        .iter()
        .map(|(n, l)| Some(glued(n)).filter(|g| g.len() == *l && *l > 0))
        .collect();
    let mut vocab: std::collections::BTreeSet<String> = out.iter().flatten().flatten().cloned().collect();
    loop {
        let mut progress = false;
        for (k, (_, l)) in names.iter().enumerate() {
            let Some(t) = toks.get(k) else { continue };
            if out.get(k).is_none_or(Option::is_some) || *l == 0 || t.len() < *l || t.len() > 24 {
                continue;
            }
            let mut all = Vec::new();
            splits(t, *l, &mut Vec::new(), &mut all);
            let mut scored: Vec<(usize, Vec<String>)> = all
                .into_iter()
                .map(|a| (a.iter().filter(|x| !vocab.contains(*x)).count(), a))
                .collect();
            scored.sort();
            let Some((best, first)) = scored.first().cloned() else {
                continue;
            };
            let ties = scored.iter().filter(|s| s.0 == best).count();
            if ties == 1 && (best <= 1 || scored.len() == 1) {
                vocab.extend(first.iter().cloned());
                if let Some(slot) = out.get_mut(k) {
                    *slot = Some(first);
                }
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
    out
}

/// Whether a layer name is the dynamic (destruction) layer: `Destruction`, `MP007_Destruction`, `MP_002`'s `dest`,
/// `MP_004`'s `mp04_dst` (any case, after a level tag).
fn is_dynamic(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    let last = match l.split_once('_') {
        // a level tag, or Battlefield 1943's two-letter map prefix (`GC_Destr`, `Wake_Destr`: round CONC-ALL)
        Some((t, rest)) if is_tag(t) || (1..=4).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphabetic()) => {
            rest
        }
        _ => l.as_str(),
    };
    matches!(last, "destruction" | "destr" | "dest" | "dst")
}

/// The layers of every patch shader (`None` where the name does not split or the counts do not fit), and which
/// layers grow undergrowth: a layer is a rule layer when a rule-only shader (no tiled mask) names it above its
/// bottom, the dynamic layer is never tiled, and a shader's bottom layer is drawn without a mask (as a rule layer)
/// when its other layers already give the tiled count; the layers with
/// undergrowth are found from the shaders' group counts (a shader has one group per such layer: zero groups mark
/// all its layers bare, as many groups as layers all of them growing; the rest follow by elimination).
#[must_use]
pub fn shader_layers(shaders: &[PatchShader]) -> Vec<Option<ShaderLayers>> {
    let names: Vec<(String, usize)> = shaders
        .iter()
        .map(|s| {
            (
                s.name.rsplit('/').next().unwrap_or_default().to_owned(),
                s.layers as usize,
            )
        })
        .collect();
    let segs = segment(&names);
    // rule layers: those a rule-only shader names above its bottom (a bottom layer may be drawn without a mask in
    // one shader and tiled in another: MP_002's `MP02_Flatdirt_P`); the dynamic layer is never tiled
    let mut rule: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for (s, seg) in shaders.iter().zip(&segs) {
        if let Some(seg) = seg
            && s.tiled == 0
        {
            rule.extend(seg.iter().skip(1).filter(|l| !is_dynamic(l)).cloned());
        }
    }
    // which layers grow undergrowth: the dynamic layer never does; unit propagation over the group counts, then
    // the one assignment of the rest that fits every count and gives each layer the same meshes everywhere
    let mut grows: BTreeMap<String, bool> = segs
        .iter()
        .flatten()
        .flatten()
        .filter(|l| is_dynamic(l))
        .map(|l| (l.clone(), false))
        .collect();
    loop {
        let mut progress = false;
        for (s, seg) in shaders.iter().zip(&segs) {
            let Some(seg) = seg else { continue };
            let known_yes = seg.iter().filter(|l| grows.get(*l) == Some(&true)).count();
            let unknown: Vec<&String> = seg.iter().filter(|l| !grows.contains_key(*l)).collect();
            if unknown.is_empty() {
                continue;
            }
            let need = s.groups.len().saturating_sub(known_yes);
            let set = if need == 0 {
                Some(false)
            } else if need == unknown.len() {
                Some(true)
            } else {
                None
            };
            if let Some(v) = set {
                for l in unknown {
                    grows.insert(l.clone(), v);
                }
                progress = true;
            }
        }
        if !progress {
            break;
        }
    }
    settle_by_content(shaders, &segs, &mut grows);
    shaders
        .iter()
        .zip(segs)
        .map(|(s, seg)| {
            let seg = seg?;
            // the shader's tiled layers: the others, but for an untiled bottom when there is one more of them
            let free = seg.iter().filter(|l| !is_dynamic(l) && !rule.contains(*l)).count();
            let bottom_untiled = match free.checked_sub(s.tiled as usize) {
                Some(0) => false,
                Some(1) if seg.first().is_some_and(|l| !is_dynamic(l) && !rule.contains(l)) => true,
                _ => return None,
            };
            let mut slot = 0usize;
            let kinds: Vec<LayerKind> = seg
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    if is_dynamic(l) {
                        LayerKind::Dynamic
                    } else if rule.contains(l) || (i == 0 && bottom_untiled) {
                        LayerKind::Rule
                    } else {
                        slot += 1;
                        LayerKind::Tiled(slot - 1)
                    }
                })
                .collect();
            let mut g = 0usize;
            let mut group = Vec::with_capacity(seg.len());
            for l in &seg {
                match grows.get(l) {
                    Some(true) => {
                        group.push(Some(g));
                        g += 1;
                    }
                    Some(false) => group.push(None),
                    None => return None,
                }
            }
            (g == s.groups.len()).then_some(ShaderLayers {
                names: seg,
                kinds,
                group,
            })
        })
        .collect()
}

/// The layers [`shader_layers`]' count propagation left open, settled when exactly one assignment (at most 12
/// layers open) fits every shader's group count and gives each growing layer one mesh list in every shader.
fn settle_by_content(shaders: &[PatchShader], segs: &[Option<Vec<String>>], grows: &mut BTreeMap<String, bool>) {
    let open: Vec<String> = segs
        .iter()
        .flatten()
        .flatten()
        .filter(|l| !grows.contains_key(*l))
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if open.is_empty() || open.len() > 12 {
        return;
    }
    let mut fits: Vec<u32> = Vec::new();
    for bits in 0u32..(1 << open.len()) {
        let g = |l: &String| {
            grows
                .get(l)
                .copied()
                .unwrap_or_else(|| open.iter().position(|o| o == l).is_some_and(|k| bits >> k & 1 == 1))
        };
        let mut meshes: BTreeMap<&String, Vec<&str>> = BTreeMap::new();
        let ok = shaders.iter().zip(segs).all(|(s, seg)| {
            let Some(seg) = seg else { return true };
            let growing: Vec<&String> = seg.iter().filter(|l| g(l)).collect();
            growing.len() == s.groups.len()
                && growing.iter().zip(&s.groups).all(|(l, grp)| {
                    let m: Vec<&str> = grp.iter().map(|e| e.mesh.as_str()).collect();
                    meshes.entry(l).or_insert_with(|| m.clone()) == &m
                })
        });
        if ok {
            fits.push(bits);
        }
    }
    if let [bits] = fits[..] {
        for (k, l) in open.into_iter().enumerate() {
            grows.insert(l, bits >> k & 1 == 1);
        }
    }
}

/// The weight each layer's undergrowth gets from the layers' masks (bottom first), as the `UgMaskShaders` pixel
/// shader computes it: top down, `rest x mask` per layer above the bottom, `overlay(rest, mask)` at the bottom.
#[must_use]
pub fn layer_weights(masks: &[f32]) -> Vec<f32> {
    let mut w = vec![0.0f32; masks.len()];
    let mut rest = 1.0f32;
    for k in (1..masks.len()).rev() {
        let m = masks.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        if let Some(x) = w.get_mut(k) {
            *x = rest * m;
        }
        rest *= 1.0 - m;
    }
    if let (Some(x), Some(&m)) = (w.first_mut(), masks.first()) {
        let m = m.clamp(0.0, 1.0);
        *x = if rest < 0.5 {
            2.0 * rest * m
        } else {
            1.0 - 2.0 * (1.0 - rest) * (1.0 - m)
        };
    }
    w
}

/// The mask-tile atlas (an L8 texture) and a patch map's layout words.
#[derive(Debug, Clone)]
pub struct Atlas<'a> {
    texels: &'a [u8],
    width: usize,
    height: usize,
    stride: usize,
    tile: usize,
    border: usize,
    per_row: usize,
}

impl<'a> Atlas<'a> {
    /// The atlas resource and a patch map's header (tile size, border, tiles per row - 1 ...); `None` when it is not
    /// an L8 PC texture of the size it says.
    #[must_use]
    pub fn of(bytes: &'a [u8], header: [u32; 5]) -> Option<Self> {
        let h = bc2_formats::itexture::Header::read(bytes)?;
        if h.format != bc2_formats::itexture::Format::L8.code() {
            return None;
        }
        let (width, height) = (h.width as usize, h.height as usize);
        // L8 rows are padded to 4 bytes
        let stride = width.next_multiple_of(4);
        let texels = bytes.get(bc2_formats::itexture::HEADER..bc2_formats::itexture::HEADER + stride * height)?;
        let [tile, border, per_row, ..] = header.map(|v| v as usize);
        (tile > 2 * border && per_row > 0).then_some(Self {
            texels,
            width,
            height,
            stride,
            tile,
            border,
            per_row,
        })
    }

    /// Tile `t`'s mask at (`u`, `v`) in `[0, 1]` of its inside, bilinear over its texels (the border included, as
    /// the shader samples it).
    #[must_use]
    #[allow(clippy::many_single_char_names, reason = "the format's and the shader's short names")]
    pub fn sample(&self, t: usize, u: f64, v: f64) -> f32 {
        let span = (self.tile - 2 * self.border) as f64;
        let (col, row) = (t % self.per_row, t / self.per_row);
        let x = (col * self.tile + self.border) as f64 + u * span - 0.5;
        let y = (row * self.tile + self.border) as f64 + v * span - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = ((x - x0) as f32, (y - y0) as f32);
        let lo_x = col * self.tile;
        let lo_y = row * self.tile;
        let px = |xx: f64, yy: f64| -> f32 {
            let xi = (xx.max(0.0) as usize)
                .clamp(lo_x, lo_x + self.tile - 1)
                .min(self.width - 1);
            let yi = (yy.max(0.0) as usize)
                .clamp(lo_y, lo_y + self.tile - 1)
                .min(self.height - 1);
            f32::from(self.texels.get(yi * self.stride + xi).copied().unwrap_or(0)) / 255.0
        };
        let a = px(x0, y0) * (1.0 - fx) + px(x0 + 1.0, y0) * fx;
        let b = px(x0, y0 + 1.0) * (1.0 - fx) + px(x0 + 1.0, y0 + 1.0) * fx;
        a * (1.0 - fy) + b * fy
    }

    /// Tile `t`'s point (`u`, `v`) in `[0, 1]` of its inside as an atlas uv (what the `UgMaskShaders` vertex shader
    /// hands the pixel shader).
    #[must_use]
    pub fn uv(&self, t: usize, u: f64, v: f64) -> [f32; 2] {
        let span = (self.tile - 2 * self.border) as f64;
        let (col, row) = (t % self.per_row, t / self.per_row);
        [
            (((col * self.tile + self.border) as f64 + u * span) / self.width as f64) as f32,
            (((row * self.tile + self.border) as f64 + v * span) / self.height as f64) as f32,
        ]
    }

    /// The atlas at a uv, bilinear, clamped at its edges.
    #[must_use]
    #[allow(clippy::many_single_char_names, reason = "the shader's texture-space short names")]
    pub fn sample_uv(&self, u: f32, v: f32) -> f32 {
        let x = f64::from(u) * self.width as f64 - 0.5;
        let y = f64::from(v) * self.height as f64 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = ((x - x0) as f32, (y - y0) as f32);
        let px = |xx: f64, yy: f64| -> f32 {
            let xi = (xx.max(0.0) as usize).min(self.width - 1);
            let yi = (yy.max(0.0) as usize).min(self.height - 1);
            f32::from(self.texels.get(yi * self.stride + xi).copied().unwrap_or(0)) / 255.0
        };
        let a = px(x0, y0) * (1.0 - fx) + px(x0 + 1.0, y0) * fx;
        let b = px(x0, y0 + 1.0) * (1.0 - fx) + px(x0 + 1.0, y0 + 1.0) * fx;
        a * (1.0 - fy) + b * fy
    }
}

/// The heightfield as the `UgMaskShaders` pixel shader samples it (`texture_heightmap`, normalised, bilinear) and
/// its `heightmapPixelSizeAndAspect` (one texel in uv; the height range over the sample spacing).
struct HeightTex<'a> {
    hf: &'a bc2_formats::terrain::Heightfield,
    n: usize,
    cell: f64,
}

impl HeightTex<'_> {
    fn uv(&self, x: f64, z: f64) -> [f32; 2] {
        let n = self.n as f64;
        [
            (((x - f64::from(self.hf.min[0])) / self.cell + 0.5) / n) as f32,
            (((z - f64::from(self.hf.min[2])) / self.cell + 0.5) / n) as f32,
        ]
    }

    fn pixel_size(&self) -> [f32; 4] {
        let range = f64::from(self.hf.max[1]) - f64::from(self.hf.min[1]);
        [(1.0 / self.n as f64) as f32, (range / self.cell) as f32, 0.0, 0.0]
    }

    /// `heightmapScaleAndOffsetXZ`: uv = world x, z x scale + offset.
    fn scale_offset(&self) -> [f32; 4] {
        let k = 1.0 / (self.cell * self.n as f64);
        let o = 0.5 / self.n as f64;
        [
            k as f32,
            k as f32,
            (o - f64::from(self.hf.min[0]) * k) as f32,
            (o - f64::from(self.hf.min[2]) * k) as f32,
        ]
    }

    /// `heightmapWorldScaleY`: the height range (Wake's sea-floor rule, `h x 1000 - 213.5`, is in metres).
    fn world_scale_y(&self) -> [f32; 4] {
        [
            (f64::from(self.hf.max[1]) - f64::from(self.hf.min[1])) as f32,
            self.hf.min[1],
            0.0,
            0.0,
        ]
    }

    #[allow(clippy::many_single_char_names, reason = "the shader's texture-space short names")]
    fn sample(&self, u: f32, v: f32) -> f32 {
        let n = self.n;
        let x = f64::from(u) * n as f64 - 0.5;
        let y = f64::from(v) * n as f64 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = ((x - x0) as f32, (y - y0) as f32);
        let px = |xx: f64, yy: f64| -> f32 {
            let xi = (xx.max(0.0) as usize).min(n - 1);
            let yi = (yy.max(0.0) as usize).min(n - 1);
            f32::from(self.hf.raw.get(yi * n + xi).copied().unwrap_or(0)) / 65535.0
        };
        let a = px(x0, y0) * (1.0 - fx) + px(x0 + 1.0, y0) * fx;
        let b = px(x0, y0 + 1.0) * (1.0 - fx) + px(x0 + 1.0, y0 + 1.0) * fx;
        a * (1.0 - fy) + b * fy
    }
}

/// A raster of ground cover over the ground (Frostbite x, z).
#[derive(Debug, Clone, PartialEq)]
pub struct Raster {
    /// Corner of cell (0, 0): (x, z).
    pub origin: [f64; 2],
    /// Cells along x.
    pub width: usize,
    /// Cells along z.
    pub height: usize,
    /// Per cell (rows along z): (type index or [`NONE`], weight 0-255).
    pub cells: Vec<(u8, u8)>,
}

/// What [`ground_cover`] found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GroundReport {
    /// Distinct undergrowth types with a readable mesh.
    pub types: usize,
    /// Types whose mesh was not found or not read (left out), by mesh name.
    pub missing_meshes: Vec<String>,
    /// Patch shaders whose layers could not be resolved (their cells left bare).
    pub unresolved_shaders: usize,
    /// Undergrowth types growing on a rule layer above the bottom (altitude / slope rules are not read: left out).
    pub rule_layer_types: Vec<String>,
    /// Raster cells with ground cover.
    pub cells: usize,
    /// Of them with a type at least 0.3 m tall.
    pub tall_cells: usize,
    /// Patch maps (terrain blocks) read.
    pub blocks: usize,
    /// No mask atlas: tiled layers read as empty.
    pub no_atlas: bool,
    /// Patch shaders whose weights came from running their `UgMaskShaders` pixel shader (round CONC-ALL: those
    /// with undergrowth on a rule layer, or whose layers do not resolve).
    pub run_shaders: usize,
    /// Patch shaders that needed their pixel shader run but could not: `<entry>: <why>`.
    pub unrun_shaders: Vec<String>,
}

impl GroundReport {
    /// Why [`ground_cover`] found no cell with ground cover (round CONC-ALL), most basic cause first.
    #[must_use]
    pub fn empty_reason(&self, vt: &VisualTerrain) -> String {
        let named = vt.shaders.iter().filter(|s| !s.groups.is_empty()).count();
        if named == 0 {
            "the visual terrain names no undergrowth (no patch shader has an undergrowth group)".into()
        } else if self.blocks == 0 {
            "the visual terrain has no patch map".into()
        } else if self.types == 0 && !self.missing_meshes.is_empty() {
            format!(
                "no undergrowth mesh found ({} named: {})",
                self.missing_meshes.len(),
                self.missing_meshes.join(" ")
            )
        } else if self.types == 0 {
            format!(
                "every undergrowth type is on a rule layer whose UgMaskShaders pixel shader did not run ({})",
                self.unrun_shaders.join("; ")
            )
        } else if self.unresolved_shaders >= named {
            "no patch shader with undergrowth resolves into layers".into()
        } else if self.no_atlas {
            "no mask-tile atlas: every tiled layer reads empty".into()
        } else {
            "no cell inside the box keeps undergrowth (layer weights below every type's MinMask)".into()
        }
    }
}

/// One undergrowth group's entries: per mesh its cover type and numbers (`None`: left out).
type GroupEntries = Vec<Option<(usize, UgValues)>>;

/// The ground cover of a visual terrain inside `bx` (Frostbite min x, min z, max x, max z): the types (one per
/// distinct size) and one raster per terrain block that has any. `mesh` gives a mesh name's LOD0 bounds.
#[must_use]
#[allow(clippy::too_many_lines)]
#[allow(clippy::many_single_char_names, reason = "the format's and the shader's short names")]
pub fn ground_cover(
    vt: &VisualTerrain,
    atlas: Option<&[u8]>,
    mesh: &dyn Fn(&str) -> Option<[f32; 6]>,
    bx: [f64; 4],
    run: Option<(&UgPrograms, &bc2_formats::terrain::Heightfield)>,
) -> (Vec<CoverType>, Vec<Raster>, GroundReport) {
    let mut rep = GroundReport {
        no_atlas: atlas.is_none(),
        ..GroundReport::default()
    };
    let layers = shader_layers(&vt.shaders);
    rep.unresolved_shaders = vt
        .shaders
        .iter()
        .zip(&layers)
        .filter(|(s, l)| !s.groups.is_empty() && l.is_none())
        .count();
    // the patch shaders whose weights come from running their UgMaskShaders pixel shader (round CONC-ALL): those
    // with a group on a rule layer above the bottom, or whose layers do not resolve (`BC2_CAUSEWAY_UGMASK=all`:
    // every one, to check the interpreter against the layer walk)
    let all = std::env::var("BC2_CAUSEWAY_UGMASK").is_ok_and(|v| v == "all");
    let mut programs: Vec<Option<&crate::ugmask::Program>> = vec![None; vt.shaders.len()];
    for (si, (s, sl)) in vt.shaders.iter().zip(&layers).enumerate() {
        if s.groups.is_empty() {
            continue;
        }
        let needs = all
            || sl.as_ref().is_none_or(|sl| {
                sl.group
                    .iter()
                    .enumerate()
                    .any(|(li, g)| g.is_some() && li > 0 && sl.kinds.get(li) == Some(&LayerKind::Rule))
            });
        if !needs {
            continue;
        }
        let key = s.undergrowth.to_ascii_lowercase();
        let found = run.and_then(|(p, _)| p.programs.get(&key));
        if let Some(slot) = programs.get_mut(si) {
            *slot = found;
        }
        if found.is_none() && (sl.is_some() || run.is_some()) {
            let why = match run {
                None => "no shader database or heightfield".to_owned(),
                Some((p, _)) => p
                    .unsupported
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| "not in the database".into()),
            };
            rep.unrun_shaders.push(format!("{}: {why}", s.undergrowth));
        }
    }
    rep.run_shaders = programs.iter().filter(|p| p.is_some()).count();
    let tex = run.and_then(|(_, hf)| {
        let n = hf.size as usize;
        (n >= 2 && hf.raw.len() >= n * n).then(|| HeightTex {
            hf,
            n,
            cell: hf.cell().0,
        })
    });
    // the types: per shader, per group, per entry -> index into `types` (None: no mesh, or past the cap)
    let mut types: Vec<CoverType> = Vec::new();
    let mut bounds_of: BTreeMap<String, Option<[f32; 6]>> = BTreeMap::new();
    let mut missing: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut rule_types: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut entry: Vec<Vec<GroupEntries>> = Vec::with_capacity(vt.shaders.len());
    for (si, (s, sl)) in vt.shaders.iter().zip(&layers).enumerate() {
        let ran = programs.get(si).is_some_and(Option::is_some);
        let mut per_group = Vec::with_capacity(s.groups.len());
        for (gi, g) in s.groups.iter().enumerate() {
            let on_rule = !ran
                && sl.as_ref().is_some_and(|sl| {
                    sl.group
                        .iter()
                        .enumerate()
                        .any(|(li, gg)| *gg == Some(gi) && li > 0 && sl.kinds.get(li) == Some(&LayerKind::Rule))
                });
            let mut per_entry = Vec::with_capacity(g.len());
            for m in g {
                let key = m.mesh.to_ascii_lowercase();
                let b = *bounds_of.entry(key.clone()).or_insert_with(|| mesh(&m.mesh));
                let Some(b) = b else {
                    missing.insert(m.mesh.clone());
                    per_entry.push(None);
                    continue;
                };
                if on_rule {
                    rule_types.insert(m.mesh.clone());
                    per_entry.push(None);
                    continue;
                }
                let v = UgValues::of(m);
                let t = CoverType::of(&v, &b);
                let k = types.iter().position(|x| *x == t).or_else(|| {
                    (types.len() < MAX_LAYERS).then(|| {
                        types.push(t);
                        types.len() - 1
                    })
                });
                per_entry.push(k.map(|k| (k, v)));
            }
            per_group.push(per_entry);
        }
        entry.push(per_group);
    }
    rep.types = types.len();
    rep.missing_meshes = missing.into_iter().collect();
    rep.rule_layer_types = rule_types.into_iter().collect();

    let mut rasters = Vec::new();
    for map in &vt.maps {
        let w = map.header[4] as usize;
        if w == 0 || map.shader_side == 0 {
            continue;
        }
        rep.blocks += 1;
        let (mx0, mz0, mx1, mz1) = (
            f64::from(map.bounds[0]),
            f64::from(map.bounds[2]),
            f64::from(map.bounds[3]),
            f64::from(map.bounds[5]),
        );
        let (x0, z0) = (
            (bx[0].max(mx0) / CELL_M).floor() * CELL_M,
            (bx[1].max(mz0) / CELL_M).floor() * CELL_M,
        );
        let (x1, z1) = (
            (bx[2].min(mx1) / CELL_M).ceil() * CELL_M,
            (bx[3].min(mz1) / CELL_M).ceil() * CELL_M,
        );
        if x1 <= x0 || z1 <= z0 {
            continue;
        }
        // the block's shaders with undergrowth at all
        if !map
            .shader
            .iter()
            .any(|&s| entry.get(usize::from(s)).is_some_and(|g| !g.is_empty()))
        {
            continue;
        }
        let at = atlas.and_then(|a| Atlas::of(a, map.header));
        let (cw, ch) = ((mx1 - mx0) / w as f64, (mz1 - mz0) / w as f64);
        let ratio = (map.shader_side as usize / w).max(1);
        let (rw, rh) = (
            ((x1 - x0) / CELL_M).round() as usize,
            ((z1 - z0) / CELL_M).round() as usize,
        );
        let mut cells = vec![(NONE, 0u8); rw * rh];
        let mut any = false;
        for j in 0..rh {
            let z = z0 + (j as f64 + 0.5) * CELL_M;
            let fz = (z - mz0) / ch;
            if fz < 0.0 || fz >= w as f64 {
                continue;
            }
            let pz = fz.floor() as usize;
            for i in 0..rw {
                let x = x0 + (i as f64 + 0.5) * CELL_M;
                let fx = (x - mx0) / cw;
                if fx < 0.0 || fx >= w as f64 {
                    continue;
                }
                let px = fx.floor() as usize;
                let si = map
                    .shader
                    .get(pz * ratio * map.shader_side as usize + px * ratio)
                    .map_or(usize::MAX, |&s| usize::from(s));
                let Some(groups) = entry.get(si) else {
                    continue;
                };
                if groups.is_empty() {
                    continue;
                }
                let tiles = map.tiles.get(pz * w + px).copied().unwrap_or_default();
                let flags = map.flags.get(pz * w + px).copied().unwrap_or_default();
                let tile_uv = |slot: usize| -> Option<(usize, f64, f64)> {
                    let (&t, &f) = (tiles.get(slot)?, flags.get(slot)?);
                    let f = usize::from(f.max(1));
                    let u = ((px % f) as f64 + fx.fract()) / f as f64;
                    let v = ((pz % f) as f64 + fz.fract()) / f as f64;
                    Some((usize::from(t), u, v))
                };
                // per group, its weight
                let gw: Vec<f32> = if let (Some(Some(prog)), Some(ht)) = (programs.get(si), &tex) {
                    let mut mask_uv = [0.0f32; 4];
                    if let Some(a) = &at {
                        for slot in 0..2 {
                            if let Some((t, u, v)) = tile_uv(slot) {
                                let [mu, mv] = a.uv(t, u, v);
                                mask_uv[2 * slot] = mu;
                                mask_uv[2 * slot + 1] = mv;
                            }
                        }
                    }
                    let height = |u: f32, v: f32| ht.sample(u, v);
                    let mask = |u: f32, v: f32| at.as_ref().map_or(0.0, |a| a.sample_uv(u, v));
                    let out = prog.run(&crate::ugmask::Pixel {
                        mask_uv,
                        height_uv: ht.uv(x, z),
                        pixel_size: ht.pixel_size(),
                        scale_offset: ht.scale_offset(),
                        world_scale_y: ht.world_scale_y(),
                        height: &height,
                        mask: &mask,
                    });
                    (0..groups.len())
                        .map(|g| out.get(g / 4).and_then(|o| o.get(g % 4)).copied().unwrap_or(0.0))
                        .collect()
                } else {
                    let Some(Some(sl)) = layers.get(si) else {
                        continue;
                    };
                    let masks: Vec<f32> = sl
                        .kinds
                        .iter()
                        .enumerate()
                        .map(|(li, k)| match k {
                            LayerKind::Tiled(slot) => {
                                let (Some(a), Some((t, u, v))) = (&at, tile_uv(*slot)) else {
                                    return 0.0;
                                };
                                (a.sample(t, u, v) + 1e-6).min(1.0)
                            }
                            LayerKind::Dynamic => 0.0,
                            LayerKind::Rule => {
                                if li == 0 {
                                    1.0
                                } else {
                                    0.0
                                }
                            }
                        })
                        .collect();
                    let lw = layer_weights(&masks);
                    let mut gw = vec![0.0f32; groups.len()];
                    for (li, g) in sl.group.iter().enumerate() {
                        if let (Some(g), Some(&wl)) = (g, lw.get(li))
                            && let Some(x) = gw.get_mut(*g)
                        {
                            *x = wl;
                        }
                    }
                    gw
                };
                let mut best: Option<(f32, usize, f32)> = None;
                for (g, &wl) in gw.iter().enumerate() {
                    if wl <= 0.0 {
                        continue;
                    }
                    for (k, v) in groups.get(g).into_iter().flatten().flatten() {
                        let m = v.keep(wl);
                        let c = types.get(*k).map_or(0.0, |t| t.cover(m));
                        if c > 0.0 && best.is_none_or(|b| c > b.0) {
                            best = Some((c, *k, m));
                        }
                    }
                }
                if let Some((_, k, m)) = best {
                    let wt = (m * 255.0).round().clamp(1.0, 255.0) as u8;
                    if let Some(c) = cells.get_mut(j * rw + i) {
                        *c = (k as u8, wt);
                    }
                    rep.cells += 1;
                    if types.get(k).is_some_and(|t| t.height >= 0.3) {
                        rep.tall_cells += 1;
                    }
                    any = true;
                }
            }
        }
        if any {
            rasters.push(Raster {
                origin: [x0, z0],
                width: rw,
                height: rh,
                cells,
            });
        }
    }
    (types, rasters, rep)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::float_cmp)]
mod tests {
    use super::*;
    use bc2_formats::visual_terrain::PatchMap;

    fn ug(mesh: &str, vals: [f32; 12]) -> UgMesh {
        let mut values = [0u8; 48];
        for (k, v) in vals.iter().enumerate() {
            values[4 * k..4 * k + 4].copy_from_slice(&v.to_le_bytes());
        }
        UgMesh {
            mesh: mesh.into(),
            asset: String::new(),
            shader: String::new(),
            values,
            tail: [1, 0],
        }
    }

    // DICE's MP_005 dry grass entry: Density 1, MinMask 0.95, MaxMask 1, scale y 1.6 - 1.85, ViewDistance 55
    const GRASS: [f32; 12] = [1.0, 1.0, 0.95, 1.0, 1.0, 1.6, 1.0, 1.85, 1.0, 1.0, 0.1, 55.0];
    // DICE's MP_005 grass mesh LOD0 bounds (mp05_DryGrass_Mesh.res)
    const GRASS_BOUNDS: [f32; 6] = [-0.298, -0.0017, -0.163, 0.332, 0.4077, 0.161];

    fn shader(name: &str, layers: u32, tiled: u32, groups: Vec<Vec<UgMesh>>) -> PatchShader {
        PatchShader {
            name: format!("Terrains/T/T/PatchMaskShaders/{name}"),
            undergrowth: if groups.is_empty() {
                String::new()
            } else {
                format!("Terrains/T/T/UgMaskShaders/{name}")
            },
            layers,
            tiled,
            groups,
        }
    }

    #[test]
    fn mesh_bounds_reads_lod0() {
        let mut d = 42u32.to_le_bytes().to_vec();
        d.push(0);
        d.extend(b"Systems/Mesh/DefaultMeshLodSettings\0");
        d.extend(1u32.to_le_bytes());
        d.extend([0, 1, 1]);
        d.extend(b"T/Undergrowth/g_Mesh/GUID\0T/Undergrowth/Shaders/g\0");
        for v in GRASS_BOUNDS {
            d.extend(v.to_le_bytes());
        }
        d.extend([0u8; 9]);
        assert_eq!(mesh_bounds(&d), Some(GRASS_BOUNDS));
        assert_eq!(mesh_bounds(&d[..20]), None);
    }

    #[test]
    fn dice_dry_grass_is_0_7_m_tall_and_drawn_where_its_layer_is_pure() {
        let v = UgValues::of(&ug("g", GRASS));
        let t = CoverType::of(&v, &GRASS_BOUNDS);
        // BOT-17's DICE table: MP_005 dry grass 0.65 - 0.75 m, d 1.0, vd 55
        assert!((t.height - 0.704).abs() < 0.01, "{}", t.height);
        assert_eq!(t.view_distance, 55.0);
        assert!(t.coverage > 0.2 && t.coverage < 0.6, "{}", t.coverage);
        // MinMask 0.95 / MaxMask 1: a near step at 0.95
        assert_eq!(v.keep(0.9), 0.0);
        assert!((v.keep(0.975) - 0.5).abs() < 1e-3);
        assert_eq!(v.keep(1.0), 1.0);
        // equal MinMask and MaxMask: a ramp of width 1
        let mut e = v;
        e.max_mask = e.min_mask;
        assert!((e.keep(1.0) - 0.05).abs() < 1e-6);
    }

    #[test]
    fn layer_weights_follow_the_ug_mask_shader() {
        // Dirtfloor_DryGrass_Destruction (MP_005's Dx11 UgMaskShaders): destruction empty, DryGrass mask 0.6,
        // Dirtfloor mask 0.5 at the bottom (overlay)
        let w = layer_weights(&[0.5, 0.6, 0.0]);
        assert!((w[2] - 0.0).abs() < 1e-6);
        assert!((w[1] - 0.6).abs() < 1e-6);
        // rest 0.4 < 0.5: 2 x 0.4 x 0.5
        assert!((w[0] - 0.4).abs() < 1e-6);
        // rest >= 0.5: 1 - 2 (1 - rest)(1 - mask)
        let w = layer_weights(&[0.5, 0.2, 0.0]);
        assert!((w[0] - (1.0 - 2.0 * 0.2 * 0.5)).abs() < 1e-6);
        // a full top layer leaves nothing below
        let w = layer_weights(&[1.0, 1.0]);
        assert_eq!(w, vec![0.0, 1.0]);
    }

    #[test]
    fn layers_kinds_and_groups_resolve_from_the_shader_set() {
        let g = || vec![ug("g", GRASS)];
        let shaders = vec![
            shader("Dunes_Destruction", 2, 0, vec![]),
            shader("Dunes_Seafloor_Destruction", 3, 0, vec![vec![ug("r", GRASS)]]),
            shader("Dunes_DryGrass_Destruction", 3, 1, vec![g()]),
            shader("Asphalt_DryGrass_Destruction", 3, 2, vec![g()]),
            shader(
                "Dunes_Seafloor_DryGrass_Destruction",
                4,
                1,
                vec![vec![ug("r", GRASS)], g()],
            ),
        ];
        let l = shader_layers(&shaders);
        let s = l[4].as_ref().unwrap();
        assert_eq!(s.names, vec!["Dunes", "Seafloor", "DryGrass", "Destruction"]);
        assert_eq!(
            s.kinds,
            vec![
                LayerKind::Rule,
                LayerKind::Rule,
                LayerKind::Tiled(0),
                LayerKind::Dynamic
            ]
        );
        assert_eq!(s.group, vec![None, Some(0), Some(1), None]);
        let a = l[3].as_ref().unwrap();
        assert_eq!(a.kinds[..2], [LayerKind::Tiled(0), LayerKind::Tiled(1)]);
        assert_eq!(a.group, vec![None, Some(0), None]);
    }

    #[test]
    fn dice_layer_names_split_with_their_level_tags_and_suffixes() {
        assert_eq!(
            glued("MP09_GrassDefault_MP09_FlatDirt_P_Destruction"),
            vec!["MP09_GrassDefault", "MP09_FlatDirt_P", "Destruction"]
        );
        assert_eq!(
            glued("MP007_Snow_MP007_Cliff_m_MP007_Destruction"),
            vec!["MP007_Snow", "MP007_Cliff_m", "MP007_Destruction"]
        );
        assert_eq!(
            glued("mp04_grass_mp04_rockClose_mp04_dst"),
            vec!["mp04_grass", "mp04_rockClose", "mp04_dst"]
        );
        // a word with digits is no level tag
        assert_eq!(
            glued("MP02_Grassdefault_MP02_cliff02_P_dest"),
            vec!["MP02_Grassdefault", "MP02_cliff02_P", "dest"]
        );
        assert!(is_dynamic("MP007_Destruction") && is_dynamic("dest") && is_dynamic("mp04_dst"));
        assert!(!is_dynamic("mp03_desert"));
        assert!(is_dynamic("GC_Destr") && is_dynamic("Wake_Destr") && !is_dynamic("GC_Sand"));
        // MP_002: a layer drawn alone without a mask is tiled where it lies above another; `dest` is dynamic
        let g = || vec![ug("g", GRASS)];
        let shaders = vec![
            shader("MP02_Grassdefault", 1, 0, vec![]),
            shader("MP02_Flatdirt_P", 1, 0, vec![]),
            shader("MP02_Grassdefault_MP02_GrassP", 2, 1, vec![g()]),
            shader("MP02_Grassdefault_MP02_cliff02_P", 2, 0, vec![]),
            shader("MP02_Grassdefault_MP02_Flatdirt_P", 2, 1, vec![]),
            shader("MP02_Flatdirt_P_dest", 2, 1, vec![]),
            shader("MP02_GrassP_MP02_cliff02_P_dest", 3, 1, vec![g()]),
        ];
        let l = shader_layers(&shaders);
        assert!(l.iter().all(Option::is_some));
        assert_eq!(l[4].as_ref().unwrap().kinds, vec![LayerKind::Rule, LayerKind::Tiled(0)]);
        assert_eq!(
            l[5].as_ref().unwrap().kinds,
            vec![LayerKind::Tiled(0), LayerKind::Dynamic]
        );
        let s = l[6].as_ref().unwrap();
        assert_eq!(s.kinds, vec![LayerKind::Tiled(0), LayerKind::Rule, LayerKind::Dynamic]);
        assert_eq!(s.group, vec![Some(0), None, None]);
    }

    fn l8_atlas(side: usize, fill: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        let mut d = vec![0u8; bc2_formats::itexture::HEADER];
        d[..4].copy_from_slice(&3u32.to_le_bytes());
        d[8..12].copy_from_slice(&bc2_formats::itexture::Format::L8.code().to_le_bytes());
        d[16..20].copy_from_slice(&(side as u32).to_le_bytes());
        d[20..24].copy_from_slice(&(side as u32).to_le_bytes());
        d[24..28].copy_from_slice(&1u32.to_le_bytes());
        for y in 0..side {
            for x in 0..side.next_multiple_of(4) {
                d.push(fill(x, y));
            }
        }
        d
    }

    #[test]
    fn a_painted_grass_tile_grows_grass_cells_only_where_painted() {
        // one 64 m block of 4 x 4 cells of 16 m; cells (0, 0) and (1, 0) draw Dunes_DryGrass_Destruction, the rest
        // Dunes_Destruction; one 66 px tile spans 2 x 2 cells, its left half (x < 32 px: x < 16 m) full grass
        let shaders = vec![
            shader("Dunes_Destruction", 2, 0, vec![]),
            shader("Dunes_DryGrass_Destruction", 3, 1, vec![vec![ug("g", GRASS)]]),
        ];
        let mut map = PatchMap::rule_only(
            [0.0, 0.0, 0.0, 64.0, 100.0, 64.0],
            [66, 1, 1, 1],
            4,
            0,
            "T/hf",
            "T/atlas",
        );
        for c in [0usize, 1] {
            map.shader[c] = 1;
            map.tiles[c] = [0, 0, 0, 0];
            map.flags[c] = [2, 0, 0, 0];
        }
        let atlas = l8_atlas(66, |x, _| if x <= 32 { 255 } else { 0 });
        let vt = VisualTerrain {
            roads: vec![VisualTerrain::EMPTY_ROADS.to_vec(); 2],
            shaders,
            maps: vec![map],
        };
        let mesh = |_: &str| Some(GRASS_BOUNDS);
        let (types, rasters, rep) = ground_cover(&vt, Some(&atlas), &mesh, [0.0, 0.0, 64.0, 64.0], None);
        assert_eq!(types.len(), 1);
        assert_eq!(rasters.len(), 1);
        let r = &rasters[0];
        assert_eq!((r.width, r.height, r.origin), (64, 64, [0.0, 0.0]));
        // grass on x < ~16 m, z < 16 m (cell 0 is the tile's left half); nothing on cell 1 (the right half) or above
        assert_eq!(r.cells[5 * 64 + 5], (0, 255));
        assert_eq!(r.cells[5 * 64 + 20].0, NONE);
        assert_eq!(r.cells[20 * 64 + 5].0, NONE);
        assert!(rep.cells > 200 && rep.cells < 16 * 17, "{}", rep.cells);
        assert_eq!(rep.tall_cells, rep.cells);
        // no atlas: tiled masks read empty, nothing grows
        let (_, none, rep) = ground_cover(&vt, None, &mesh, [0.0, 0.0, 64.0, 64.0], None);
        assert!(none.is_empty() && rep.no_atlas);
        // a missing mesh leaves its type out
        let (t, r, rep) = ground_cover(&vt, Some(&atlas), &|_| None, [0.0, 0.0, 64.0, 64.0], None);
        assert!(t.is_empty() && r.is_empty());
        assert_eq!(rep.missing_meshes, vec!["g".to_owned()]);
    }
}
