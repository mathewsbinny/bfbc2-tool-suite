//! The terrain's `UgMaskShaders` pixel shaders run on the CPU (round CONC-ALL): the Direct3D 9 shader model 3 tokens
//! of the level's `Shaders/Dx9_Single.res`, read and interpreted, so a layer whose mask is a rule (slope, altitude)
//! compiled into the shader gets the weight the game gives it.
//!
//! The game draws each patch's undergrowth mask with its `UgMaskShaders/<layers>` program: the vertex shader passes
//! the mask tiles' atlas coordinates (`TEXCOORD0`, two tiles per `float4`) and the heightmap coordinates
//! (`TEXCOORD1`); the pixel shader samples `texture_maskTileMap` and `texture_heightmap` with
//! `heightmapPixelSizeAndAspect` (one texel in uv, the height range over the texel spacing) and writes the
//! undergrowth groups' weights, four per colour output (`oC0.x` group 0, `oC0.y` group 1, ...). Battlefield 1943's
//! grass layers are rule layers (Guadalcanal's `CG_Grass1`, Wake's `Wake_Grass`): their weight is the shader's slope
//! rule, which no data file carries.

use std::collections::BTreeMap;

/// A pixel shader input: a `dcl` usage (texcoord) and its index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Input {
    reg: usize,
    usage: u32,
    index: u32,
}

/// What a sampler register reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sampler {
    /// `texture_heightmap`: the heightfield, normalised (0 at its bottom, 1 at its top).
    Heightmap,
    /// `texture_maskTileMap`: the mask-tile atlas.
    MaskTiles,
    /// A destruction mask: empty on a fresh level.
    Empty,
}

/// One instruction.
#[derive(Debug, Clone)]
struct Op {
    code: u32,
    dst: Option<Dst>,
    src: Vec<Src>,
}

#[derive(Debug, Clone, Copy)]
struct Dst {
    kind: u32,
    reg: usize,
    mask: u32,
    sat: bool,
}

#[derive(Debug, Clone, Copy)]
struct Src {
    kind: u32,
    reg: usize,
    swz: [usize; 4],
    modifier: u32,
}

/// A parsed `UgMaskShaders` pixel shader.
#[derive(Debug, Clone)]
pub struct Program {
    ops: Vec<Op>,
    consts: BTreeMap<usize, [f32; 4]>,
    inputs: Vec<Input>,
    samplers: BTreeMap<usize, Sampler>,
    /// The float constants the game sets, by register.
    uniforms: BTreeMap<usize, Uniform>,
    /// Per `if`, `else` op index: the matching `else` (or `endif`) and `endif`.
    jumps: BTreeMap<usize, usize>,
}

/// A float constant the game sets per draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Uniform {
    /// `heightmapPixelSizeAndAspect`.
    PixelSize,
    /// `heightmapScaleAndOffsetXZ`: world x, z to heightmap uv.
    ScaleOffset,
    /// `heightmapWorldScaleY`: the heightfield's height range (normalised height to metres above its bottom).
    WorldScaleY,
    /// The destruction mask's atlas numbers (`dynamicMaskAtlasParams`, `dynamicMaskTileBorderParams`): any value,
    /// the mask being empty on a fresh level.
    Unused,
}

/// What the interpreter needs per pixel.
pub struct Pixel<'a> {
    /// The mask tiles' atlas uv (tile 0 in xy, tile 1 in zw): `TEXCOORD0` of a shader with a mask tile.
    pub mask_uv: [f32; 4],
    /// The heightmap uv: `TEXCOORD1` of a shader with a mask tile, else `TEXCOORD0`.
    pub height_uv: [f32; 2],
    /// `heightmapPixelSizeAndAspect`.
    pub pixel_size: [f32; 4],
    /// `heightmapScaleAndOffsetXZ`.
    pub scale_offset: [f32; 4],
    /// `heightmapWorldScaleY`.
    pub world_scale_y: [f32; 4],
    /// Samples the heightmap (normalised) at a uv.
    pub height: &'a dyn Fn(f32, f32) -> f32,
    /// Samples the mask-tile atlas (0 - 1) at a uv.
    pub mask: &'a dyn Fn(f32, f32) -> f32,
}

// register types
const TEMP: u32 = 0;
const INPUT: u32 = 1;
const CONST: u32 = 2;
const COLOROUT: u32 = 8;
const SAMPLER: u32 = 10;
// opcodes
const MOV: u32 = 1;
const ADD: u32 = 2;
const SUB: u32 = 3;
const MAD: u32 = 4;
const MUL: u32 = 5;
const RCP: u32 = 6;
const RSQ: u32 = 7;
const DP3: u32 = 8;
const DP4: u32 = 9;
const MIN: u32 = 10;
const MAX: u32 = 11;
const SLT: u32 = 12;
const SGE: u32 = 13;
const EXP: u32 = 14;
const LOG: u32 = 15;
const LRP: u32 = 18;
const FRC: u32 = 19;
const DCL: u32 = 31;
const IFC: u32 = 41;
const ELSE: u32 = 42;
const ENDIF: u32 = 43;
const POW: u32 = 32;
const ABS: u32 = 35;
const NRM: u32 = 36;
const TEXLD: u32 = 66;
const DEF: u32 = 81;
const CMP: u32 = 88;
const DP2ADD: u32 = 90;
const NOP: u32 = 0;
const COMMENT: u32 = 0xFFFE;
const END: u32 = 0xFFFF;

fn word(code: &[u8], k: usize) -> Option<u32> {
    let b = code.get(4 * k..4 * k + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn reg_kind(t: u32) -> u32 {
    ((t >> 28) & 7) | ((t >> 8) & 0x18)
}

/// A database shader's code without the flag byte the database puts before Direct3D 9 tokens.
#[must_use]
pub fn tokens(code: &[u8]) -> &[u8] {
    let is9 = |c: &[u8]| word(c, 0).is_some_and(|v| v >> 16 == 0xFFFF && (v >> 8) & 0xff == 3);
    if is9(code) {
        code
    } else {
        code.get(1..).filter(|t| is9(t)).unwrap_or(code)
    }
}

/// The `CTAB` comment's (name, register set, register index): register set 2 is a float constant, 3 a sampler.
fn ctab(code: &[u8]) -> Vec<(String, u16, usize)> {
    let mut out = Vec::new();
    let mut k = 1;
    while let Some(t) = word(code, k) {
        if t & 0xffff != COMMENT {
            break;
        }
        let len = ((t >> 16) & 0x7fff) as usize;
        if word(code, k + 1) == Some(u32::from_le_bytes(*b"CTAB")) {
            let body = code.get(4 * (k + 2)..4 * (k + 1 + len)).unwrap_or_default();
            let u32_at = |o: usize| {
                body.get(o..o + 4)
                    .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            };
            let u16_at = |o: usize| body.get(o..o + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            let (n, at) = (u32_at(12), u32_at(16));
            for c in 0..n {
                let r = at + 20 * c;
                let name_at = u32_at(r);
                let name: String = body
                    .get(name_at..)
                    .unwrap_or_default()
                    .iter()
                    .take_while(|&&b| b != 0)
                    .map(|&b| char::from(b))
                    .collect();
                out.push((name, u16_at(r + 4), usize::from(u16_at(r + 6))));
            }
        }
        k += 1 + len;
    }
    out
}

impl Program {
    /// Reads a pixel shader's tokens; `Err` names what it does not support (an opcode, a register, a constant).
    ///
    /// # Errors
    /// The tokens are not a `ps_3_0`, or use what the interpreter does not run.
    #[allow(clippy::many_single_char_names, reason = "the token format's short names")]
    pub fn parse(code: &[u8]) -> Result<Self, String> {
        let code = tokens(code);
        match word(code, 0) {
            Some(v) if v >> 16 == 0xFFFF && (v >> 8) & 0xff == 3 => {}
            _ => return Err("not a ps_3_0".into()),
        }
        let mut p = Self {
            ops: Vec::new(),
            consts: BTreeMap::new(),
            inputs: Vec::new(),
            samplers: BTreeMap::new(),
            uniforms: BTreeMap::new(),
            jumps: BTreeMap::new(),
        };
        for (name, set, reg) in ctab(code) {
            let uniform = match name.as_str() {
                "heightmapPixelSizeAndAspect" => Some(Uniform::PixelSize),
                "heightmapScaleAndOffsetXZ" => Some(Uniform::ScaleOffset),
                "heightmapWorldScaleY" => Some(Uniform::WorldScaleY),
                "dynamicMaskAtlasParams" | "dynamicMaskTileBorderParams" => Some(Uniform::Unused),
                _ => None,
            };
            match (set, name.as_str()) {
                (2, _) if uniform.is_some() => {
                    if let Some(u) = uniform {
                        p.uniforms.insert(reg, u);
                    }
                }
                (3, "texture_heightmap") => {
                    p.samplers.insert(reg, Sampler::Heightmap);
                }
                (3, "texture_maskTileMap") => {
                    p.samplers.insert(reg, Sampler::MaskTiles);
                }
                // the destruction mask (empty on a fresh level) and the detail texture (`texture_Texture2`, `texture_Texture3`)
                // it is blended with at world x 0.2: with an empty mask the blend gives the mask, 0
                (3, n)
                    if n.to_ascii_lowercase().contains("destr")
                        || n.to_ascii_lowercase().contains("dynamic")
                        || n.strip_prefix("texture_Texture")
                            .is_some_and(|d| d.parse::<u8>().is_ok()) =>
                {
                    p.samplers.insert(reg, Sampler::Empty);
                }
                _ => return Err(format!("constant {name} (set {set})")),
            }
        }
        let mut k = 1;
        let mut open: Vec<usize> = Vec::new();
        while let Some(t) = word(code, k) {
            let op = t & 0xffff;
            if op == END {
                break;
            }
            if op == COMMENT {
                k += 1 + ((t >> 16) & 0x7fff) as usize;
                continue;
            }
            let len = ((t >> 24) & 0xf) as usize;
            if t & (1 << 28) != 0 {
                return Err("a predicated instruction".into());
            }
            let args: Vec<u32> = (1..=len).filter_map(|i| word(code, k + i)).collect();
            if args.len() != len {
                return Err("cut short".into());
            }
            k += 1 + len;
            match op {
                NOP => {}
                IFC => {
                    let cmp = (t >> 16) & 7;
                    if !(1..=6).contains(&cmp) {
                        return Err(format!("if comparison {cmp}"));
                    }
                    let src: Vec<Src> = args.iter().map(|&s| src_of(s)).collect();
                    open.push(p.ops.len());
                    p.ops.push(Op {
                        code: IFC | (cmp << 16),
                        dst: None,
                        src,
                    });
                }
                ELSE | ENDIF => {
                    let Some(at) = open.pop() else {
                        return Err("unbalanced if".into());
                    };
                    p.jumps.insert(at, p.ops.len());
                    if op == ELSE {
                        open.push(p.ops.len());
                    }
                    p.ops.push(Op {
                        code: op,
                        dst: None,
                        src: Vec::new(),
                    });
                }
                DCL => {
                    let (Some(&u), Some(&d)) = (args.first(), args.get(1)) else {
                        return Err("dcl".into());
                    };
                    if reg_kind(d) == INPUT {
                        p.inputs.push(Input {
                            reg: (d & 0x7ff) as usize,
                            usage: u & 0x1f,
                            index: (u >> 16) & 0xf,
                        });
                    }
                }
                DEF => {
                    let reg = (args.first().copied().unwrap_or(0) & 0x7ff) as usize;
                    let v: Vec<f32> = args.iter().skip(1).map(|&w| f32::from_bits(w)).collect();
                    let [x, y, z, w] = v[..] else {
                        return Err("def".into());
                    };
                    p.consts.insert(reg, [x, y, z, w]);
                }
                MOV | ADD | SUB | MAD | MUL | RCP | RSQ | DP3 | DP4 | MIN | MAX | SLT | SGE | EXP | LOG | LRP | FRC
                | POW | ABS | NRM | TEXLD | CMP | DP2ADD => {
                    let Some((&d, rest)) = args.split_first() else {
                        return Err(format!("opcode {op}"));
                    };
                    if d & (1 << 13) != 0 || rest.iter().any(|s| s & (1 << 13) != 0) {
                        return Err("relative addressing".into());
                    }
                    let dst = Dst {
                        kind: reg_kind(d),
                        reg: (d & 0x7ff) as usize,
                        mask: (d >> 16) & 0xf,
                        sat: (d >> 20) & 1 == 1,
                    };
                    if (d >> 24) & 0xf != 0 {
                        return Err("a destination shift".into());
                    }
                    let src: Vec<Src> = rest.iter().map(|&s| src_of(s)).collect();
                    if let Some(s) = src.iter().find(|s| !matches!(s.modifier, 0 | 1 | 11 | 12)) {
                        return Err(format!("source modifier {}", s.modifier));
                    }
                    if let Some(s) = src.iter().find(|s| !matches!(s.kind, TEMP | INPUT | CONST | SAMPLER)) {
                        return Err(format!("source register type {}", s.kind));
                    }
                    if !matches!(dst.kind, TEMP | COLOROUT) {
                        return Err(format!("destination register type {}", dst.kind));
                    }
                    if op == TEXLD {
                        let s = src.get(1).ok_or("texld")?;
                        if !p.samplers.contains_key(&s.reg) {
                            return Err(format!("sampler s{} unnamed", s.reg));
                        }
                    }
                    p.ops.push(Op {
                        code: op,
                        dst: Some(dst),
                        src,
                    });
                }
                _ => return Err(format!("opcode {op}")),
            }
        }
        if !open.is_empty() {
            return Err("unbalanced if".into());
        }
        if let Some(i) = p.inputs.iter().find(|i| i.usage != 5 || i.index > 1) {
            return Err(format!("input v{} usage {} index {}", i.reg, i.usage, i.index));
        }
        if let Some(s) = p
            .ops
            .iter()
            .flat_map(|o| &o.src)
            .find(|s| s.kind == CONST && !p.consts.contains_key(&s.reg) && !p.uniforms.contains_key(&s.reg))
        {
            return Err(format!("constant c{} unset", s.reg));
        }
        Ok(p)
    }

    /// The colour outputs (`oC0` - `oC3`) for one pixel: per undergrowth group `g`, `out[g / 4][g % 4]`.
    #[must_use]
    #[allow(clippy::many_single_char_names, reason = "the shader model's short names")]
    #[allow(
        clippy::float_cmp,
        reason = "the shader's if_eq / if_ne compare exactly, as the GPU does"
    )]
    pub fn run(&self, px: &Pixel<'_>) -> [[f32; 4]; 4] {
        let mut r = [[0.0f32; 4]; 32];
        let mut out = [[0.0f32; 4]; 4];
        let mut v = [[0.0f32; 4]; 16];
        // a shader with a mask tile gets the tiles' uv in TEXCOORD0 and the heightmap's in TEXCOORD1; one without
        // gets the heightmap's in TEXCOORD0 (the vertex shaders' outputs)
        let tiled = self.samplers.values().any(|s| *s == Sampler::MaskTiles);
        let height = [px.height_uv[0], px.height_uv[1], 0.0, 0.0];
        for i in &self.inputs {
            if let Some(x) = v.get_mut(i.reg) {
                *x = if i.index == 0 && tiled { px.mask_uv } else { height };
            }
        }
        let read = |r: &[[f32; 4]; 32], s: &Src| -> [f32; 4] {
            let base = match s.kind {
                TEMP => r.get(s.reg).copied().unwrap_or_default(),
                INPUT => v.get(s.reg).copied().unwrap_or_default(),
                CONST => match self.uniforms.get(&s.reg) {
                    Some(Uniform::PixelSize) => px.pixel_size,
                    Some(Uniform::ScaleOffset) => px.scale_offset,
                    Some(Uniform::WorldScaleY) => px.world_scale_y,
                    Some(Uniform::Unused) => [1.0, 1.0, 0.0, 0.0],
                    None => self.consts.get(&s.reg).copied().unwrap_or_default(),
                },
                _ => [0.0; 4],
            };
            let mut x = s.swz.map(|c| base.get(c).copied().unwrap_or(0.0));
            if matches!(s.modifier, 11 | 12) {
                x = x.map(f32::abs);
            }
            if matches!(s.modifier, 1 | 12) {
                x = x.map(|a| -a);
            }
            x
        };
        let mut pc = 0;
        while let Some(op) = self.ops.get(pc) {
            pc += 1;
            let s: Vec<[f32; 4]> = op.src.iter().map(|s| read(&r, s)).collect();
            match op.code & 0xffff {
                IFC => {
                    let (a, b) = (s.first().map_or(0.0, |x| x[0]), s.get(1).map_or(0.0, |x| x[0]));
                    let take = match op.code >> 16 {
                        1 => a > b,
                        2 => a == b,
                        3 => a >= b,
                        4 => a < b,
                        5 => a != b,
                        _ => a <= b,
                    };
                    if !take {
                        // to the op after the matching else (or at the endif)
                        pc = self.jumps.get(&(pc - 1)).map_or(pc, |&j| j + 1);
                    }
                    continue;
                }
                ELSE => {
                    // the taken branch ends: to the endif
                    pc = self.jumps.get(&(pc - 1)).map_or(pc, |&j| j + 1);
                    continue;
                }
                ENDIF => continue,
                _ => {}
            }
            let a = s.first().copied().unwrap_or_default();
            let b = s.get(1).copied().unwrap_or_default();
            let c = s.get(2).copied().unwrap_or_default();
            let each = |f: &dyn Fn(usize) -> f32| -> [f32; 4] { [f(0), f(1), f(2), f(3)] };
            let dot = |n: usize| (0..n).map(|k| a[k] * b[k]).sum::<f32>();
            let res: [f32; 4] = match op.code {
                MOV => a,
                ADD => each(&|k| a[k] + b[k]),
                SUB => each(&|k| a[k] - b[k]),
                MAD => each(&|k| a[k].mul_add(b[k], c[k])),
                MUL => each(&|k| a[k] * b[k]),
                RCP => [1.0 / a[0]; 4],
                RSQ => [1.0 / a[0].abs().sqrt(); 4],
                DP3 => [dot(3); 4],
                DP4 => [dot(4); 4],
                MIN => each(&|k| a[k].min(b[k])),
                MAX => each(&|k| a[k].max(b[k])),
                SLT => each(&|k| f32::from(u8::from(a[k] < b[k]))),
                SGE => each(&|k| f32::from(u8::from(a[k] >= b[k]))),
                EXP => [a[0].exp2(); 4],
                LOG => [a[0].abs().log2(); 4],
                LRP => each(&|k| a[k].mul_add(b[k] - c[k], c[k])),
                FRC => each(&|k| a[k] - a[k].floor()),
                POW => [a[0].abs().powf(b[0]); 4],
                ABS => a.map(f32::abs),
                NRM => {
                    let l = 1.0 / dot_self3(a).sqrt();
                    [a[0] * l, a[1] * l, a[2] * l, a[3] * l]
                }
                CMP => each(&|k| if a[k] >= 0.0 { b[k] } else { c[k] }),
                DP2ADD => [a[0].mul_add(b[0], a[1] * b[1]) + c[0]; 4],
                TEXLD => {
                    let sampler = op.src.get(1).and_then(|s| self.samplers.get(&s.reg));
                    let t = match sampler {
                        Some(Sampler::Heightmap) => (px.height)(a[0], a[1]),
                        Some(Sampler::MaskTiles) => (px.mask)(a[0], a[1]),
                        _ => 0.0,
                    };
                    let base = [t, t, t, 1.0];
                    op.src.get(1).map_or(base, |s| s.swz.map(|k| base[k]))
                }
                _ => [0.0; 4],
            };
            let Some(d) = op.dst else { continue };
            let dst = match d.kind {
                TEMP => r.get_mut(d.reg),
                _ => out.get_mut(d.reg),
            };
            if let Some(dst) = dst {
                for (k, x) in dst.iter_mut().enumerate() {
                    if d.mask >> k & 1 == 1 {
                        *x = if d.sat { res[k].clamp(0.0, 1.0) } else { res[k] };
                    }
                }
            }
        }
        out
    }
}

fn src_of(s: u32) -> Src {
    Src {
        kind: reg_kind(s),
        reg: (s & 0x7ff) as usize,
        swz: [0, 2, 4, 6].map(|b| ((s >> (16 + b)) & 3) as usize),
        modifier: (s >> 24) & 0xf,
    }
}

fn dot_self3(a: [f32; 4]) -> f32 {
    a[0] * a[0] + a[1] * a[1] + a[2] * a[2]
}

/// The `UgMaskShaders` pixel shaders of a level's Dx9 shader database, by entry name lower case: the parsed ones,
/// and per name what was not supported.
#[derive(Debug, Clone, Default)]
pub struct UgPrograms {
    /// Parsed programs.
    pub programs: BTreeMap<String, Program>,
    /// Entries left out, with why.
    pub unsupported: BTreeMap<String, String>,
}

impl UgPrograms {
    /// Reads the `UgMaskShaders/` entries of a `Dx9_Single.res`.
    ///
    /// # Errors
    /// The database does not parse.
    pub fn of(db: &[u8]) -> Result<Self, String> {
        use bc2_formats::shaderdb;
        let d = shaderdb::parse(db, 9, false).map_err(|e| e.to_string())?;
        let mut out = Self::default();
        let groups: BTreeMap<&[u8], &Vec<u16>> = d.groups.iter().map(|(g, p)| (*g, p)).collect();
        for e in &d.entries {
            let name = String::from_utf8_lossy(&e.name).to_ascii_lowercase();
            if !name.contains("/ugmaskshaders/") {
                continue;
            }
            let ps = groups.get(e.guid).and_then(|ps| {
                ps.iter().find_map(|&k| {
                    let prog = d.programs.get(usize::from(k))?;
                    let [_, ps, ..] = shaderdb::query::program_refs(prog, false)?;
                    d.ps.get(ps as usize)
                })
            });
            match ps.map(|s| Program::parse(s.code)) {
                Some(Ok(p)) => {
                    out.programs.insert(name, p);
                }
                Some(Err(why)) => {
                    out.unsupported.insert(name, why);
                }
                None => {
                    out.unsupported.insert(name, "no pixel shader".into());
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;

    /// Assembles a `ps_3_0` with a hand-made `CTAB`.
    fn asm(body: &[u32]) -> Vec<u8> {
        // CTAB: header 28 bytes, one sampler and the pixel-size constant
        let mut ctab = Vec::new();
        let names = [("heightmapPixelSizeAndAspect", 2u16, 0u16), ("texture_heightmap", 3, 0)];
        let header = 28usize;
        let infos = header;
        let strings = infos + 20 * names.len();
        let mut str_bytes = Vec::new();
        let mut name_at = Vec::new();
        for (n, ..) in &names {
            name_at.push(strings + str_bytes.len());
            str_bytes.extend_from_slice(n.as_bytes());
            str_bytes.push(0);
        }
        for w in [28u32, 0, 0xFFFF_0300, names.len() as u32, infos as u32, 0, 0] {
            ctab.extend_from_slice(&w.to_le_bytes());
        }
        for ((_, set, reg), at) in names.iter().zip(&name_at) {
            ctab.extend_from_slice(&(*at as u32).to_le_bytes());
            ctab.extend_from_slice(&set.to_le_bytes());
            ctab.extend_from_slice(&reg.to_le_bytes());
            ctab.extend_from_slice(&1u16.to_le_bytes());
            ctab.extend_from_slice(&0u16.to_le_bytes());
            ctab.extend_from_slice(&[0; 8]);
        }
        ctab.extend_from_slice(&str_bytes);
        while ctab.len() % 4 != 0 {
            ctab.push(0);
        }
        let mut w = vec![
            0xFFFF_0300u32,
            COMMENT | (((ctab.len() / 4 + 1) as u32) << 16),
            u32::from_le_bytes(*b"CTAB"),
        ];
        w.extend(ctab.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])));
        w.extend_from_slice(body);
        w.push(END);
        let mut b = vec![0x01u8]; // the database's flag byte
        b.extend(w.iter().flat_map(|x| x.to_le_bytes()));
        b
    }

    fn reg(kind: u32, n: u32) -> u32 {
        0x8000_0000 | ((kind & 7) << 28) | ((kind & 0x18) << 8) | n
    }
    fn dst(kind: u32, n: u32, mask: u32, sat: bool) -> u32 {
        reg(kind, n) | (mask << 16) | (u32::from(sat) << 20)
    }
    fn src(kind: u32, n: u32, swz: [u32; 4], m: u32) -> u32 {
        reg(kind, n) | (swz[0] | swz[1] << 2 | swz[2] << 4 | swz[3] << 6) << 16 | (m << 24)
    }
    const XYZW: [u32; 4] = [0, 1, 2, 3];
    const XXXX: [u32; 4] = [0; 4];

    #[test]
    fn a_slope_rule_runs_as_the_shader_computes_it() {
        // ny = 2 rsq(dx^2 + 4) with dx = (h(u+p) - h(u-p)) aspect; oC0.x = 1 - sat((0.9 - ny) 10)
        let def = |r: u32, v: [f32; 4]| {
            let mut w = vec![DEF | (5 << 24), dst(CONST, r, 0xf, false)];
            w.extend(v.map(f32::to_bits));
            w
        };
        let mut body = Vec::new();
        body.extend(def(1, [0.0, 1.0, 4.0, 0.0]));
        body.extend(def(2, [-2.0, 0.9, 10.0, 0.0]));
        body.extend([DCL | (2 << 24), 0x8000_0005 | (1 << 16), dst(INPUT, 1, 0x3, false)]);
        body.extend([DCL | (2 << 24), 0x9000_0000, dst(SAMPLER, 0, 0xf, false)]);
        // r0.xy = v1.xy + c0.x ; r1.xy = v1.xy - c0.x
        body.extend([
            ADD | (3 << 24),
            dst(TEMP, 0, 3, false),
            src(INPUT, 1, XYZW, 0),
            src(CONST, 0, XXXX, 0),
        ]);
        body.extend([
            ADD | (3 << 24),
            dst(TEMP, 1, 3, false),
            src(INPUT, 1, XYZW, 0),
            src(CONST, 0, XXXX, 1),
        ]);
        // r2 = h(r0) ; r3 = h(r1)
        body.extend([
            TEXLD | (3 << 24),
            dst(TEMP, 2, 0xf, false),
            src(TEMP, 0, XYZW, 0),
            src(SAMPLER, 0, XYZW, 0),
        ]);
        body.extend([
            TEXLD | (3 << 24),
            dst(TEMP, 3, 0xf, false),
            src(TEMP, 1, XYZW, 0),
            src(SAMPLER, 0, XYZW, 0),
        ]);
        // r0.x = (r2.x - r3.x) * c0.y ; r0.x = r0.x * r0.x + c1.z ; r0.x = rsq ; r0.x = r0.x * c2.x + c2.y (0.9 - ny)
        body.extend([
            ADD | (3 << 24),
            dst(TEMP, 0, 1, false),
            src(TEMP, 2, XXXX, 0),
            src(TEMP, 3, XXXX, 1),
        ]);
        body.extend([
            MUL | (3 << 24),
            dst(TEMP, 0, 1, false),
            src(TEMP, 0, XXXX, 0),
            src(CONST, 0, [1; 4], 0),
        ]);
        body.extend([
            MAD | (4 << 24),
            dst(TEMP, 0, 1, false),
            src(TEMP, 0, XXXX, 0),
            src(TEMP, 0, XXXX, 0),
            src(CONST, 1, [2; 4], 0),
        ]);
        body.extend([RSQ | (2 << 24), dst(TEMP, 0, 1, false), src(TEMP, 0, XXXX, 11)]);
        body.extend([
            MAD | (4 << 24),
            dst(TEMP, 0, 1, false),
            src(TEMP, 0, XXXX, 0),
            src(CONST, 2, XXXX, 0),
            src(CONST, 2, [1; 4], 0),
        ]);
        body.extend([
            MUL | (3 << 24),
            dst(TEMP, 0, 1, true),
            src(TEMP, 0, XXXX, 0),
            src(CONST, 2, [2; 4], 0),
        ]);
        body.extend([
            ADD | (3 << 24),
            dst(COLOROUT, 0, 1, false),
            src(TEMP, 0, XXXX, 1),
            src(CONST, 1, [1; 4], 0),
        ]);
        let p = Program::parse(&asm(&body)).unwrap();
        let run = |slope: f32| {
            let h = move |u: f32, _v: f32| u * slope;
            let px = Pixel {
                mask_uv: [0.0; 4],
                height_uv: [0.5, 0.5],
                pixel_size: [0.25, 1.0, 0.0, 0.0],
                scale_offset: [0.0; 4],
                world_scale_y: [1.0, 0.0, 0.0, 0.0],
                height: &h,
                mask: &|_, _| 0.0,
            };
            p.run(&px)[0][0]
        };
        // flat: ny = 1, full weight; dx = 2 * 0.25 * slope
        assert_eq!(run(0.0), 1.0);
        // ny = 2 / sqrt(dx^2 + 4) = 0.85 -> weight 0.5
        let dx = (4.0f32 / (0.85 * 0.85) - 4.0).sqrt();
        assert!((run(dx / 0.5) - 0.5).abs() < 1e-4);
        // steep: none
        assert_eq!(run(10.0), 0.0);
    }

    #[test]
    fn if_else_takes_one_branch() {
        // if_lt v1.x, c1.x: oC0.x = 1 else oC0.x = 0.5 (Wake's sea-floor shaders branch like this)
        let mut body = vec![DEF | (5 << 24), dst(CONST, 1, 0xf, false)];
        body.extend([0.5f32, 1.0, 0.0, 0.0].map(f32::to_bits));
        body.extend([DCL | (2 << 24), 0x8000_0005 | (1 << 16), dst(INPUT, 1, 0x3, false)]);
        body.extend([
            IFC | (4 << 16) | (2 << 24),
            src(INPUT, 1, XXXX, 0),
            src(CONST, 1, XXXX, 0),
        ]);
        body.extend([MOV | (2 << 24), dst(COLOROUT, 0, 1, false), src(CONST, 1, [1; 4], 0)]);
        body.extend([ELSE]);
        body.extend([MOV | (2 << 24), dst(COLOROUT, 0, 1, false), src(CONST, 1, XXXX, 0)]);
        body.extend([ENDIF]);
        let p = Program::parse(&asm(&body)).unwrap();
        let at = |u: f32| {
            p.run(&Pixel {
                mask_uv: [0.0; 4],
                height_uv: [u, 0.0],
                pixel_size: [0.0; 4],
                scale_offset: [0.0; 4],
                world_scale_y: [0.0; 4],
                height: &|_, _| 0.0,
                mask: &|_, _| 0.0,
            })[0][0]
        };
        assert_eq!(at(0.25), 1.0);
        assert_eq!(at(0.75), 0.5);
    }

    #[test]
    fn unsupported_opcodes_are_named() {
        let e = Program::parse(&asm(&[0x0000_0041 | (1 << 24), src(TEMP, 0, XYZW, 0)])).unwrap_err();
        assert!(e.contains("opcode 65"), "{e}");
    }
}
