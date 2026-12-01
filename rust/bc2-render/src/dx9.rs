//! What a compiled Direct3D 9 shader (shader model 3 tokens, the code of a level's `Dx9_Single.res`) declares, read
//! into the same [`Reflection`] the Dx10 / 11 path reads from DXBC (round RQ-DX9, spec RNDR-DX9-1): the constant
//! table (`CTAB` comment) gives each float constant's `c` registers - a variable at `offset` = register x 16, so that
//! [`crate::frame::cbuffer`] lays the engine's values and the material out as the `c` register file the device
//! uploads (`SetVertexShaderConstantF` / `SetPixelShaderConstantF` from `c0`) - and each sampler's `s` register, as a
//! texture resource (`texture_<name>` for DICE's `sampler_<name>`, the Dx10 / 11 programs' names) and a sampler. The
//! instruction stream gives whether the pixel shader kills pixels (`texkill`).
//!
//! The database stores each Dx9 shader as one flag byte (bit 0: made only with a device capability, SHDB-SH-1) and
//! the tokens; [`tokens`] takes the flag byte off. A vertex shader's input is a `D3DVERTEXELEMENT9` list
//! ([`vertex_elements`]).

use crate::dxbc::{Reflection, Resource, Var};
use crate::material::Element;
use crate::{cstr_at, u32_at};

/// `vs_3_0`'s version token.
pub const VS_3_0: u32 = 0xFFFE_0300;
/// `ps_3_0`'s version token.
pub const PS_3_0: u32 = 0xFFFF_0300;

/// `D3DXRS_FLOAT4`.
const SET_FLOAT4: u16 = 2;
/// `D3DXRS_SAMPLER`.
const SET_SAMPLER: u16 = 3;
/// `D3DXPT_SAMPLERCUBE`.
const TYPE_SAMPLER_CUBE: u16 = 14;
/// `D3DSIO_TEXKILL`.
const OP_TEXKILL: u32 = 0x41;
/// `D3DSIO_COMMENT`.
const OP_COMMENT: u32 = 0xFFFE;
/// `D3DSIO_END`.
const OP_END: u32 = 0xFFFF;

/// Whether code is Direct3D 9 shader model 2 / 3 tokens (a `vs_` / `ps_` version token first), not DXBC.
#[must_use]
pub fn is_d3d9(code: &[u8]) -> bool {
    let v = u32_at(code, 0);
    code.len() >= 8 && (v >> 16 == 0xFFFE || v >> 16 == 0xFFFF) && (2..=3).contains(&((v >> 8) & 0xff))
}

/// A database shader's code without its flag byte: the tokens (a code that is tokens already is given back whole).
#[must_use]
pub fn tokens(code: &[u8]) -> &[u8] {
    if is_d3d9(code) {
        return code;
    }
    match code.get(1..) {
        Some(t) if is_d3d9(t) => t,
        _ => code,
    }
}

/// The `CTAB` comment's body (after its four-character code), or `None`.
fn ctab(code: &[u8]) -> Option<&[u8]> {
    let n = code.len() / 4;
    let mut at = 1;
    while at < n {
        let token = u32_at(code, 4 * at);
        let op = token & 0xffff;
        if op == OP_END {
            return None;
        }
        if op == OP_COMMENT {
            let len = ((token >> 16) & 0x7fff) as usize;
            if u32_at(code, 4 * at + 4) == u32::from_le_bytes(*b"CTAB") {
                return code.get(4 * at + 8..4 * (at + 1 + len));
            }
            at += 1 + len;
            continue;
        }
        return None; // the constant table comes before the first instruction
    }
    None
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b.get(at).copied().unwrap_or(0), b.get(at + 1).copied().unwrap_or(0)])
}

/// One constant of the table: name, register set, first register, registers, type class and type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constant {
    /// Its name.
    pub name: String,
    /// `D3DXREGISTER_SET`: 0 bool, 1 int4, 2 float4, 3 sampler.
    pub set: u16,
    /// First register.
    pub register: u16,
    /// Registers it takes.
    pub count: u16,
    /// `D3DXPARAMETER_CLASS` (2 matrix rows, 3 matrix columns ...).
    pub class: u16,
    /// `D3DXPARAMETER_TYPE` (12 sampler2D, 14 samplerCUBE ...).
    pub ty: u16,
}

/// The constant table's entries (empty without one).
#[must_use]
pub fn constants(code: &[u8]) -> Vec<Constant> {
    let code = tokens(code);
    let Some(t) = ctab(code) else {
        return Vec::new();
    };
    let (n, info) = (u32_at(t, 12) as usize, u32_at(t, 16) as usize);
    (0..n.min(4096))
        .filter_map(|k| {
            let at = info + 20 * k;
            t.get(at..at + 20)?;
            let ty = u32_at(t, at + 12) as usize;
            Some(Constant {
                name: cstr_at(t, u32_at(t, at) as usize),
                set: u16_at(t, at + 4),
                register: u16_at(t, at + 6),
                count: u16_at(t, at + 8),
                class: u16_at(t, ty),
                ty: u16_at(t, ty + 2),
            })
        })
        .collect()
}

/// A Dx9 shader read as [`Reflection`] (module docs): float constants as `$Globals` variables at their `c` registers,
/// samplers as textures (`texture_<name>`, kind 2) and samplers (kind 3) at their `s` registers.
#[must_use]
pub fn reflect(code: &[u8]) -> Reflection {
    let mut out = Reflection::default();
    for c in constants(code) {
        match c.set {
            SET_FLOAT4 => out.globals.push(Var {
                name: c.name,
                offset: u32::from(c.register) * 16,
                size: u32::from(c.count) * 16,
            }),
            SET_SAMPLER => {
                let base = c.name.strip_prefix("sampler_").unwrap_or(&c.name);
                let dim = if c.ty == TYPE_SAMPLER_CUBE { 9 } else { 4 };
                for k in 0..c.count.max(1) {
                    let point = u32::from(c.register + k);
                    out.resources.push(Resource {
                        name: format!("texture_{base}"),
                        kind: 2,
                        point,
                        dim,
                    });
                    out.resources.push(Resource {
                        name: c.name.clone(),
                        kind: 3,
                        point,
                        dim: 0,
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether a shader's instructions include `texkill` (its own alpha test).
#[must_use]
pub fn kills(code: &[u8]) -> bool {
    let code = tokens(code);
    if !is_d3d9(code) {
        return false;
    }
    let n = code.len() / 4;
    let mut at = 1;
    while at < n {
        let token = u32_at(code, 4 * at);
        let op = token & 0xffff;
        if op == OP_END {
            return false;
        }
        if op == OP_COMMENT {
            at += 1 + ((token >> 16) & 0x7fff) as usize;
            continue;
        }
        if op == OP_TEXKILL {
            return true;
        }
        // shader model 2+: the instruction's length in tokens after the opcode, bits 24 - 27
        at += 1 + ((token >> 24) & 0xf) as usize;
    }
    false
}

/// A Dx9 vertex shader's input (the database's `u32` k + k `D3DVERTEXELEMENT9`, ending with `D3DDECL_END`) as
/// [`Element`]s: stream in `slot`, `D3DDECLTYPE` in `format`, `D3DDECLUSAGE` in `usage`, usage index in `semantic`.
#[must_use]
pub fn vertex_elements(tail: &[u8]) -> Vec<Element> {
    let k = u32_at(tail, 0) as usize;
    (0..k.min(64))
        .filter_map(|j| {
            let e = tail.get(4 + 8 * j..12 + 8 * j)?;
            let stream = u16_at(e, 0);
            if stream == 0xff {
                return None; // D3DDECL_END
            }
            Some(Element {
                semantic: u32::from(*e.get(7)?),
                format: u32::from(*e.get(4)?),
                slot: u32::from(stream),
                offset: u32::from(u16_at(e, 2)),
                instance: 0,
                usage: u32::from(*e.get(6)?),
            })
        })
        .collect()
}

/// Bytes of a Dx9 sampler-state record after its register (spec RNDR-DX9-3).
pub const SAMPLER_RECORD: usize = 7;

/// A Dx9 shader's own parameter block's sampler states (spec RNDR-DX9-3): 8-byte records from the block's offset
/// `0x14`, as many as byte `0x1e` says - `u8` register, then `D3DTEXTUREFILTERTYPE` min, mag and mip filters,
/// `D3DTEXTUREADDRESS` u, v and w, and a flag byte (1 only on the shadow map's point-filtered records). Returned as
/// (register, the 7 bytes after it). Dx10 / 11's blocks hold 60-byte `D3D11_SAMPLER_DESC` records instead
/// ([`crate::material::sampler_states`]).
#[must_use]
pub fn sampler_states(block: &[u8]) -> Vec<(u32, Vec<u8>)> {
    if block.len() < 0x20 {
        return Vec::new();
    }
    let start = u32_at(block, 0x14) as usize;
    let n = block.get(0x1e).copied().map_or(0, usize::from);
    (0..n)
        .filter_map(|i| {
            let r = block.get(start + 8 * i..start + 8 * i + 8)?;
            Some((u32::from(*r.first()?), r.get(1..)?.to_vec()))
        })
        .collect()
}

/// `D3DDECLTYPE` sizes in bytes (`FLOAT1` .. `FLOAT16_4`; `UNUSED` 0).
#[must_use]
pub fn decl_size(ty: u32) -> u32 {
    match ty {
        0 | 4 | 5 | 6 | 7 | 8 | 9 | 13 | 14 | 15 => 4,
        1 | 10 | 11 | 12 | 16 => 8,
        2 => 12,
        3 => 16,
        _ => 0,
    }
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation
)]
pub(crate) mod tests {
    use super::*;

    /// A `ps_3_0` with a constant table of `consts` (name, set, register, count, type) and then `body` tokens.
    pub(crate) fn shader(version: u32, consts: &[(&str, u16, u16, u16, u16)], body: &[u32]) -> Vec<u8> {
        // the table: header (28 bytes), constant infos (20 each), type infos (16 each), names
        let mut t = Vec::new();
        let n = consts.len() as u32;
        let info = 28u32;
        let types = info + 20 * n;
        let names = types + 16 * n;
        let mut name_bytes = Vec::new();
        let mut name_at = Vec::new();
        for c in consts {
            name_at.push(names + name_bytes.len() as u32);
            name_bytes.extend(c.0.as_bytes());
            name_bytes.push(0);
        }
        for v in [28, 0, version, n, info, 0, 0] {
            t.extend(u32::to_le_bytes(v));
        }
        for (k, c) in consts.iter().enumerate() {
            t.extend(name_at[k].to_le_bytes());
            for v in [c.1, c.2, c.3, 0] {
                t.extend(v.to_le_bytes());
            }
            t.extend((types + 16 * k as u32).to_le_bytes());
            t.extend(0u32.to_le_bytes());
        }
        for c in consts {
            let class = if c.1 == SET_SAMPLER { 4u16 } else { 1 };
            for v in [class, c.4, 1, 4, 1, 0] {
                t.extend(v.to_le_bytes());
            }
            t.extend(0u32.to_le_bytes());
        }
        t.extend(name_bytes);
        while t.len() % 4 != 0 {
            t.push(0);
        }
        let mut words = vec![version];
        let len = 1 + t.len() / 4;
        words.push(OP_COMMENT | ((len as u32) << 16));
        words.push(u32::from_le_bytes(*b"CTAB"));
        words.extend(t.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)));
        words.extend(body);
        words.push(OP_END);
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    // spec: RNDR-DX9-1
    #[test]
    fn the_constant_table_reads_as_registers_and_samplers() {
        let code = shader(
            PS_3_0,
            &[
                ("cameraPos", SET_FLOAT4, 4, 1, 3),
                ("constants", SET_FLOAT4, 9, 6, 3),
                ("sampler_Texture2", SET_SAMPLER, 2, 1, 12),
                (
                    "sampler_outdoorLightReflectionEnvmap",
                    SET_SAMPLER,
                    5,
                    1,
                    TYPE_SAMPLER_CUBE,
                ),
            ],
            &[],
        );
        // the database's flag byte in front
        let mut stored = vec![0u8];
        stored.extend(&code);
        assert_eq!(tokens(&stored), &code[..]);
        let r = reflect(&stored);
        assert_eq!(
            r.var("cameraPos"),
            Some(&Var {
                name: "cameraPos".into(),
                offset: 64,
                size: 16
            })
        );
        assert_eq!(r.var("constants").map(|v| (v.offset, v.size)), Some((144, 96)));
        assert_eq!(r.globals_size(), 240);
        let tex: Vec<(&str, u32, u32)> = r
            .resources
            .iter()
            .filter(|r| r.kind == 2)
            .map(|r| (r.name.as_str(), r.point, r.dim))
            .collect();
        assert_eq!(
            tex,
            [
                ("texture_Texture2", 2, 4),
                ("texture_outdoorLightReflectionEnvmap", 5, 9)
            ]
        );
        assert!(!kills(&stored));
    }

    // spec: RNDR-DX9-1
    #[test]
    fn texkill_is_found_past_comments_and_instructions() {
        // mov r0, c0 (length 2), texkill r0 (length 1)
        let body = [0x0200_0001, 0x800f_0000, 0xa0e4_0000, 0x0100_0041, 0x800f_0000];
        assert!(kills(&shader(PS_3_0, &[], &body)));
        assert!(!kills(&shader(PS_3_0, &[], &body[..3])));
        assert!(!kills(b"DXBC not d3d9"));
    }

    #[test]
    fn vertex_elements_read_d3dvertexelement9() {
        // POSITION float3 at 0, TEXCOORD1 short2 at 12 on stream 1, then the end
        let mut tail = 3u32.to_le_bytes().to_vec();
        tail.extend([0, 0, 0, 0, 2, 0, 0, 0]);
        tail.extend([1, 0, 12, 0, 6, 0, 5, 1]);
        tail.extend([0xff, 0, 0, 0, 17, 0, 0, 0]);
        let e = vertex_elements(&tail);
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].usage, e[0].format, e[0].offset, e[0].slot), (0, 2, 0, 0));
        assert_eq!(
            (e[1].usage, e[1].semantic, e[1].format, e[1].offset, e[1].slot),
            (5, 1, 6, 12, 1)
        );
        assert_eq!(decl_size(2), 12);
        assert_eq!(decl_size(6), 4);
    }
}
