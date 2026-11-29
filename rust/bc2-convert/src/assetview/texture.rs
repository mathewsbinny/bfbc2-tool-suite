//! P2, Textures by channel (task AV-P2): a texture's format as the game uses it, its size and mip chain, each colour
//! channel on its own and normal maps as the game reads them, with the checks AUD-CV1 lists for it (TEX-1 .. TEX-7)
//! and the rules they rest on (`spec/formats/texture.md`: TEX-HDR-*, TEX-FMT-1 / 2; `spec/engine/rendering.md`
//! RNDR-DX9-7).
//!
//! Formats 19 and 20 are DXT5 / BC3 normal maps (round AUD-FIX1, TEX-FMT-1): the game samples x from the alpha
//! block and y from the colour block's green, and rebuilds z. An Xbox 360 texture is shown through the suite's
//! converter ([`crate::texture::convert`]: the same blocks untiled), so both platforms are read the PC's way, and a
//! PC texture compared with its Xbox source checks the converter's reproducibility (TEX-4).

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::chunks_exact_to_as_chunks,
    reason = "bounds and texels as x / y / z / a / b; one check after another, top to bottom; counts far below               2^52 as floats; RGBA rows as the decoders give them"
)]

use super::{Check, Platform, Report, Source, State, Table, digits};
use crate::meshview::Image;
use crate::texqa::{Img, decode_level, level_size};

/// The PC header's size (TEX-HDR-1).
const HEADER: usize = 92;

fn le(b: &[u8], i: usize) -> u32 {
    b.get(4 * i..4 * i + 4)
        .and_then(|s| s.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

fn be(b: &[u8], i: usize) -> u32 {
    b.get(4 * i..4 * i + 4)
        .and_then(|s| s.try_into().ok())
        .map_or(0, u32::from_be_bytes)
}

/// A PC `ITexture` (TEX-HDR-1 / 2: version 3, its level sizes covering the file exactly).
#[must_use]
pub fn is_pc_texture(b: &[u8]) -> bool {
    crate::texqa::sized_texture(b, b.len() as u64)
}

/// An Xbox 360 texture (version 3 big-endian, a format the converter reads, its tiled layout inside the file).
#[must_use]
pub fn is_xbox_texture(b: &[u8]) -> bool {
    if b.len() < HEADER || be(b, 0) != 3 {
        return false;
    }
    let (typ, fmt, w, h, mips) = (be(b, 1), be(b, 2), be(b, 4), be(b, 5), be(b, 7));
    if typ > 1 || !(1..=16384).contains(&w) || !(1..=16384).contains(&h) || !(1..=15).contains(&mips) {
        return false;
    }
    crate::texture::format(fmt).is_some()
        && crate::texture::layout(w as usize, h as usize, mips as usize, fmt, if typ == 1 { 6 } else { 1 })
            .is_some_and(|(_, size)| size <= b.len() - HEADER)
}

/// A format code's name and how DICE's game uses it (TEX-FMT-1).
#[must_use]
pub fn format_label(fmt: u32) -> String {
    let s = match fmt {
        0 => "DXT1 / BC1 (colour, 1-bit alpha)",
        18 => "DXT1 / BC1 (format 18: DICE's second DXT1 code)",
        1 => "DXT3 / BC2 (colour, 4-bit alpha)",
        2 => "DXT5 / BC3 (colour and alpha)",
        19 | 20 => "DXT5 / BC3 normal map: x in alpha, y in green, z rebuilt (DXT5 on Dx9, BC3 on Dx10 / 11)",
        3 => "DXT5A: one channel (Xbox 360 only)",
        5 => "RGB565 (Xbox 360 only)",
        9 => "BGRA8 (32-bit)",
        10 => "L8 (one channel)",
        13 => "RGBA16F (four halves)",
        _ => return format!("{fmt}: unknown format"),
    };
    format!("{fmt}: {s}")
}

/// A normal-map format (19, 20).
#[must_use]
pub const fn is_normal_map(fmt: u32) -> bool {
    matches!(fmt, 19 | 20)
}

/// A texture read for the panel: its header, its PC bytes and slice 0's levels decoded as the game reads them.
#[derive(Debug, Clone)]
pub struct Decoded {
    /// Format code.
    pub fmt: u32,
    /// Header flags.
    pub flags: u32,
    /// 0: 2D, 1: cube map.
    pub typ: u32,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
    /// Depth word (0 on PC).
    pub depth: u32,
    /// Mip count.
    pub mips: u32,
    /// The PC bytes (an Xbox 360 texture converted).
    pub pc: Vec<u8>,
    /// An Xbox 360 texture converted to be read.
    pub converted: bool,
    /// Slice 0's levels, RGBA (19 / 20 read as BC3: x in alpha, y in green).
    pub levels: Vec<Img>,
    /// Level sizes that are not TEX-FMT-2's.
    pub size_errors: Vec<String>,
}

/// A source's texture decoded (an Xbox 360 one through the converter).
///
/// # Errors
/// The bytes are no texture, the converter refuses them, or a level does not decode (said in plain words).
pub fn decode(src: &Source) -> Result<Decoded, String> {
    decode_bytes(&src.bytes, src.platform)
}

/// [`decode`] of bytes.
///
/// # Errors
/// As [`decode`].
pub fn decode_bytes(bytes: &[u8], platform: Platform) -> Result<Decoded, String> {
    let (pc, converted) = match platform {
        Platform::Pc => (bytes.to_vec(), false),
        Platform::Xbox => (
            crate::texture::convert(bytes).map_err(|e| format!("the Xbox 360 texture does not convert: {e}"))?,
            true,
        ),
    };
    if pc.len() < HEADER {
        return Err("shorter than a texture header (92 bytes)".into());
    }
    let (typ, fmt, flags, w, h, depth, mips) = (
        le(&pc, 1),
        le(&pc, 2),
        le(&pc, 3),
        le(&pc, 4),
        le(&pc, 5),
        le(&pc, 6),
        le(&pc, 7),
    );
    let ranges = crate::texcheck::levels(&pc).ok_or("its header is cut short or names more than 15 levels")?;
    let mut levels = Vec::new();
    let mut size_errors = Vec::new();
    let read_as = if is_normal_map(fmt) { 2 } else { fmt };
    for (slice, m, lw, lh, range) in ranges {
        if slice != 0 {
            continue;
        }
        let data = pc.get(range).unwrap_or_default();
        let need = level_size(fmt, lw as usize, lh as usize);
        if data.len() != need && !(fmt == 10 && data.len() == (lw * lh) as usize) {
            size_errors.push(format!(
                "level {m} ({lw} x {lh}): {} bytes, format {fmt} needs {need}",
                data.len()
            ));
        }
        match decode_level(data, lw as usize, lh as usize, read_as, None) {
            Ok((img, _)) => levels.push(img),
            Err(crate::texqa::DErr::Qa(e)) => return Err(format!("level {m}: {}", e.0)),
            Err(crate::texqa::DErr::Py) => return Err(format!("level {m}: does not decode")),
        }
    }
    Ok(Decoded {
        fmt,
        flags,
        typ,
        w,
        h,
        depth,
        mips,
        pc,
        converted,
        levels,
        size_errors,
    })
}

/// What a channel view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChannelView {
    /// The colour as decoded (red, green, blue).
    Rgb,
    /// Red alone, as grey.
    Red,
    /// Green alone.
    Green,
    /// Blue alone.
    Blue,
    /// Alpha alone.
    Alpha,
    /// A normal map as the game reads it: x (alpha), y (green), z rebuilt, drawn as RGB = normal / 2 + 0.5.
    Normal,
}

impl ChannelView {
    /// Every view.
    pub const ALL: [Self; 6] = [Self::Rgb, Self::Red, Self::Green, Self::Blue, Self::Alpha, Self::Normal];

    /// The label shown.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rgb => "RGB",
            Self::Red => "R",
            Self::Green => "G",
            Self::Blue => "B",
            Self::Alpha => "A",
            Self::Normal => "Normal (as the game reads it)",
        }
    }
}

/// A normal map texel's (x, y, z) as the game reads it from a BC3-decoded RGBA texel.
#[must_use]
pub fn game_normal(px: &[u8]) -> [f32; 3] {
    let x = f32::from(px.get(3).copied().unwrap_or(0)) / 127.5 - 1.0;
    let y = f32::from(px.get(1).copied().unwrap_or(0)) / 127.5 - 1.0;
    let z = (1.0 - x * x - y * y).max(0.0).sqrt();
    [x, y, z]
}

/// One channel view of a level, as an RGB picture.
#[must_use]
pub fn picture(img: &Img, view: ChannelView) -> Image {
    let mut rgb = Vec::with_capacity(img.w * img.h * 3);
    for px in img.px.chunks_exact(4) {
        let g = |c: usize| px.get(c).copied().unwrap_or(0);
        match view {
            ChannelView::Rgb => rgb.extend([g(0), g(1), g(2)]),
            ChannelView::Red => rgb.extend([g(0); 3]),
            ChannelView::Green => rgb.extend([g(1); 3]),
            ChannelView::Blue => rgb.extend([g(2); 3]),
            ChannelView::Alpha => rgb.extend([g(3); 3]),
            ChannelView::Normal => {
                let n = game_normal(px);
                rgb.extend(n.map(|v| ((v * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8));
            }
        }
    }
    Image {
        w: img.w,
        h: img.h,
        rgb,
    }
}

/// The absolute difference of two levels of the same size (each channel x 4, so small differences show).
#[must_use]
pub fn difference(a: &Img, b: &Img) -> Option<Image> {
    if (a.w, a.h) != (b.w, b.h) {
        return None;
    }
    let mut rgb = Vec::with_capacity(a.w * a.h * 3);
    for (p, q) in a.px.chunks_exact(4).zip(b.px.chunks_exact(4)) {
        for c in 0..3 {
            let d = p.get(c).copied().unwrap_or(0).abs_diff(q.get(c).copied().unwrap_or(0));
            rgb.push(d.saturating_mul(4));
        }
    }
    Some(Image { w: a.w, h: a.h, rgb })
}

/// Peak signal-to-noise ratio (dB) of one channel of two equal-size levels; infinite when equal.
#[must_use]
pub fn psnr(a: &Img, b: &Img, c: usize) -> Option<f64> {
    if (a.w, a.h) != (b.w, b.h) || a.px.is_empty() {
        return None;
    }
    let mut se = 0f64;
    let mut n = 0f64;
    for (p, q) in a.px.chunks_exact(4).zip(b.px.chunks_exact(4)) {
        let d = f64::from(p.get(c).copied().unwrap_or(0)) - f64::from(q.get(c).copied().unwrap_or(0));
        se += d * d;
        n += 1.0;
    }
    let mse = se / n;
    Some(if mse == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0 * 255.0 / mse).log10()
    })
}

/// A level box-filtered to the next level's size (each texel the mean of the 2 x 2 above it).
#[must_use]
pub fn box_down(a: &Img) -> Img {
    let (w, h) = ((a.w / 2).max(1), (a.h / 2).max(1));
    let mut px = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            for c in 0..4 {
                let mut s = 0u32;
                for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let (sy, sx) = ((2 * y + dy).min(a.h - 1), (2 * x + dx).min(a.w - 1));
                    s += u32::from(a.px.get((sy * a.w + sx) * 4 + c).copied().unwrap_or(0));
                }
                if let Some(o) = px.get_mut((y * w + x) * 4 + c) {
                    *o = s.div_ceil(4).min(255) as u8;
                }
            }
        }
    }
    Img { w, h, px }
}

/// Share of a normal map's texels off the unit disk (x^2 + y^2 > 1.05): read as the game reads it (BC3), and read
/// as BC5 (both blocks as alpha blocks), level 0 (AUD-CV1's TEX-2 metric).
#[must_use]
pub fn off_disk(d: &Decoded) -> Option<(f64, f64)> {
    let lv = d.levels.first()?;
    let range = crate::texcheck::levels(&d.pc)?.into_iter().next()?.4;
    let bc5 = decode_level(d.pc.get(range)?, lv.w, lv.h, 19, None).ok()?.0;
    let n = (lv.w * lv.h) as f64;
    let share = |f: &dyn Fn(&[u8]) -> (f32, f32), img: &Img| -> f64 {
        img.px
            .chunks_exact(4)
            .filter(|p| {
                let (x, y) = f(p);
                x * x + y * y > 1.05
            })
            .count() as f64
            / n
    };
    let as_bc3 = share(
        &|p| {
            let v = game_normal(p);
            (v[0], v[1])
        },
        lv,
    );
    let as_bc5 = share(
        &|p| {
            let x = f32::from(p.first().copied().unwrap_or(0)) / 127.5 - 1.0;
            let y = f32::from(p.get(1).copied().unwrap_or(0)) / 127.5 - 1.0;
            (x, y)
        },
        &bc5,
    );
    Some((as_bc3, as_bc5))
}

fn pct(x: f64) -> String {
    format!("{:.3} %", x * 100.0)
}

fn db(x: f64) -> String {
    if x.is_infinite() {
        "identical".into()
    } else {
        format!("{x:.1} dB")
    }
}

/// P2's report for a texture, compared with `against` when given.
#[must_use]
pub fn report(src: &Source, against: Option<&Source>) -> Report {
    let mut r = Report::new(super::PanelId::Textures, src);
    r.against = against.map(|a| a.name.clone());
    let d = match decode(src) {
        Ok(d) => d,
        Err(e) => {
            r.error = Some(format!("{}: {e}", src.name));
            r.checks.push(Check {
                id: "P2-HDR",
                audit: &["TEX-1"],
                rule: "TEX-HDR-1",
                label: "The file reads as a texture",
                state: State::Fail,
                detail: e,
                help: "A texture is its 92-byte header, then each level's data at TEX-FMT-2's sizes.",
            });
            return r;
        }
    };
    facts(&mut r, src, &d);
    checks(&mut r, &d);
    if let Some(a) = against {
        compare(&mut r, &d, a);
    }
    r
}

fn facts(r: &mut Report, src: &Source, d: &Decoded) {
    r.fact(
        "Byte order",
        if d.converted {
            format!("{} - shown through the suite's converter", src.platform.label())
        } else {
            src.platform.label().to_owned()
        },
        "An Xbox 360 texture is tiled and big-endian; the viewer reads it through the converter (TEX-X-1..6).",
    );
    r.fact(
        "Format",
        format_label(d.fmt),
        "The format code and how the game samples it (TEX-FMT-1).",
    );
    r.fact(
        "Type",
        if d.typ == 1 { "cube map (six faces)" } else { "2D" },
        "TEX-HDR-1's type word.",
    );
    r.fact(
        "Size",
        format!("{} x {} texels", d.w, d.h),
        "Width and height of level 0.",
    );
    r.fact(
        "Mip levels",
        format!(
            "{} of a full chain of {}",
            d.mips,
            bc2_formats::itexture::full_chain(d.w, d.h)
        ),
        "Levels stored; a full chain goes down to 1 x 1 (TEX-HDR-3).",
    );
    r.fact(
        "Flags",
        format!("0x{:08X}", d.flags),
        "The header's flags word (TEX-FLAG-1).",
    );
    r.fact(
        "Data",
        format!("{} bytes", digits((d.pc.len() - HEADER) as u64)),
        "Texel bytes after the header (PC).",
    );
    let mut levels = Table {
        title: "Mip levels",
        columns: vec!["Level", "Size", "Bytes", "Box filter of the level above"],
        rows: Vec::new(),
        help: "Each level and how close it is to the level above averaged 2 x 2 (a coherent mip chain is close).",
    };
    for (k, lv) in d.levels.iter().enumerate() {
        let above = k.checked_sub(1).and_then(|j| d.levels.get(j));
        let p = above.and_then(|a| {
            let b = box_down(a);
            (0..3).filter_map(|c| psnr(&b, lv, c)).reduce(f64::min)
        });
        levels.rows.push(vec![
            k.to_string(),
            format!("{} x {}", lv.w, lv.h),
            digits(level_size(d.fmt, lv.w, lv.h) as u64),
            p.map_or_else(|| "-".into(), db),
        ]);
    }
    r.tables.push(levels);
    if let Some(lv) = d.levels.first() {
        let names = ["R", "G", "B", "A"];
        let mut t = Table {
            title: "Channels (level 0)",
            columns: vec!["Channel", "Min", "Max", "Mean"],
            rows: Vec::new(),
            help: "Each channel's range over level 0 as decoded (a normal map's x is its A, y its G).",
        };
        for (c, n) in names.iter().enumerate() {
            let vals = lv.px.chunks_exact(4).filter_map(|p| p.get(c).copied());
            let (mut lo, mut hi, mut sum, mut k) = (255u8, 0u8, 0u64, 0u64);
            for v in vals {
                lo = lo.min(v);
                hi = hi.max(v);
                sum += u64::from(v);
                k += 1;
            }
            t.rows.push(vec![
                (*n).to_owned(),
                lo.to_string(),
                hi.to_string(),
                format!("{:.1}", sum as f64 / k.max(1) as f64),
            ]);
        }
        r.tables.push(t);
    }
}

fn checks(r: &mut Report, d: &Decoded) {
    let mut bad = Vec::new();
    if le(&d.pc, 0) != 3 {
        bad.push(format!("version {} (3 expected)", le(&d.pc, 0)));
    }
    if d.typ > 1 {
        bad.push(format!("type {}", d.typ));
    }
    if d.depth != 0 {
        bad.push(format!("depth {} (0 on PC)", d.depth));
    }
    let chain = bc2_formats::itexture::full_chain(d.w, d.h);
    if d.mips == 0 || d.mips > chain {
        bad.push(format!("{} mip levels of a chain of {chain}", d.mips));
    }
    bad.extend(d.size_errors.iter().cloned());
    if !is_pc_texture(&d.pc) {
        bad.push("the level sizes do not cover the file exactly".into());
    }
    r.checks.push(Check {
        id: "P2-HDR",
        audit: &["TEX-1"],
        rule: "TEX-HDR-2",
        label: "The header is sound: version, type, depth, mip count, level sizes and file length",
        state: State::of(bad.is_empty()),
        detail: if bad.is_empty() {
            format!("{} levels at TEX-FMT-2's sizes, the file's length exact", d.mips)
        } else {
            bad.iter().take(4).cloned().collect::<Vec<_>>().join("; ")
        },
        help: "The game reads each level at the size its format gives; a wrong size shifts every later level.",
    });
    let known = crate::texqa::block(d.fmt).is_some() || crate::texqa::texel(d.fmt).is_some();
    r.checks.push(Check {
        id: "P2-FMT",
        audit: &["TEX-1"],
        rule: "TEX-FMT-1",
        label: "The format is one the PC game reads",
        state: State::of(known && !matches!(d.fmt, 3 | 5)),
        detail: format_label(d.fmt),
        help: "DXT5A (3) and RGB565 (5) are Xbox 360 only: a PC texture must be converted to a PC format.",
    });
    if is_normal_map(d.fmt) {
        let m = off_disk(d);
        r.checks.push(Check {
            id: "P2-NRM",
            audit: &["TEX-2", "TEX-7"],
            rule: "TEX-FMT-1",
            label: "The normal map holds unit normals as the game reads it (BC3: x alpha, y green)",
            // AUD-CV1's bar (5 %); above it, which reading the map was made for decides (DICE's own detail maps
            // reach 8 % as BC3 against 26 % as BC5: made for BC3, a warning)
            state: m.map_or(State::NotRun, |(bc3, bc5)| {
                if bc3 <= 0.05 {
                    State::Pass
                } else if bc3 < bc5 {
                    State::Warn
                } else {
                    State::Fail
                }
            }),
            detail: m.map_or_else(
                || "level 0 does not decode".into(),
                |(bc3, bc5)| {
                    format!(
                        "texels off the unit disk: {} read as BC3 (the game), {} read as BC5",
                        pct(bc3),
                        pct(bc5)
                    )
                },
            ),
            help: "DICE's normal maps are unit normals when read as BC3 (median 0.005 % off the disk). Over 5 % \
                   off the disk is a warning while the map is still closer to unit read as BC3; read better as BC5, \
                   it was written for the other reading and shades wrong in the game (a failure).",
        });
    }
    let mut worst: Option<(usize, f64)> = None;
    for k in 1..d.levels.len() {
        let (Some(a), Some(b)) = (d.levels.get(k - 1), d.levels.get(k)) else {
            continue;
        };
        if b.w < 16 || b.h < 16 {
            break;
        }
        let bx = box_down(a);
        if let Some(p) = (0..3).filter_map(|c| psnr(&bx, b, c)).reduce(f64::min)
            && worst.is_none_or(|w| p < w.1)
        {
            worst = Some((k, p));
        }
    }
    r.checks.push(Check {
        id: "P2-MIP",
        audit: &["TEX-5"],
        rule: "TEX-HDR-3",
        label: "The mip chain is coherent (each level close to the level above averaged)",
        state: match worst {
            None => State::Info,
            Some((_, p)) if p >= 10.0 => State::Pass,
            Some(_) => State::Warn,
        },
        detail: worst.map_or_else(
            || "one level (or none of 16 x 16 or more)".into(),
            |(k, p)| format!("least alike: level {k}, {}", db(p)),
        ),
        help: "A level that differs much from the one above is a different picture (a wrong mip written): the \
               texture changes as the camera moves away.",
    });
}

fn compare(r: &mut Report, d: &Decoded, a: &Source) {
    let o = match decode(a) {
        Ok(o) => o,
        Err(e) => {
            r.checks.push(Check {
                id: "P2-CMP-HDR",
                audit: &["TEX-3"],
                rule: "TEX-HDR-1",
                label: "The header matches the other source's",
                state: State::NotRun,
                detail: format!("{}: {e}", a.name),
                help: "The second source must be the same texture (PC, or the Xbox 360 source).",
            });
            return;
        }
    };
    let mut diff = Vec::new();
    if d.fmt != o.fmt {
        diff.push(format!("format {} vs {}", d.fmt, o.fmt));
    }
    if (d.w, d.h) != (o.w, o.h) {
        diff.push(format!("{} x {} vs {} x {}", d.w, d.h, o.w, o.h));
    }
    if d.mips != o.mips {
        diff.push(format!("{} vs {} mips", d.mips, o.mips));
    }
    if d.flags != o.flags {
        diff.push(format!("flags 0x{:X} vs 0x{:X}", d.flags, o.flags));
    }
    if d.typ != o.typ {
        diff.push("type".into());
    }
    r.checks.push(Check {
        id: "P2-CMP-HDR",
        audit: &["TEX-3"],
        rule: "TEX-HDR-1",
        label: "The header matches the other source's",
        state: State::of(diff.is_empty()),
        detail: if diff.is_empty() {
            "format, flags, size, mips, type".into()
        } else {
            diff.join("; ")
        },
        help: "Format, flags, size and mip count carry over unchanged from console to PC (TEX-HDR-1).",
    });
    let same = d.pc == o.pc;
    let (audit, label, help): (&'static [&'static str], &'static str, &'static str) = if o.converted {
        (
            &["TEX-4"],
            "The file is the converter's output of the Xbox source, byte for byte",
            "The suite's converter run again on the Xbox 360 source must give these exact bytes: a converted \
             texture that differs was written by an older converter or edited by hand (a warning: DICE's own PC \
             copy of an Xbox texture is not the converter's output, and its pixels are checked below).",
        )
    } else {
        (
            &["TEX-3", "MESH-6"],
            "The file is byte-identical to the other PC texture",
            "Not required (content parity is): equal bytes are the strongest proof.",
        )
    };
    r.checks.push(Check {
        id: "P2-CMP-BYTES",
        audit,
        rule: "TEX-X-6",
        label,
        state: if same {
            State::Pass
        } else if o.converted {
            State::Warn
        } else {
            State::Info
        },
        detail: format!(
            "{} vs {} bytes{}",
            digits(d.pc.len() as u64),
            digits(o.pc.len() as u64),
            if same { ", equal" } else { ", different" }
        ),
        help,
    });
    // decoded pixels: the first level of the same size in both
    let pair = d
        .levels
        .iter()
        .find_map(|x| o.levels.iter().find(|y| (y.w, y.h) == (x.w, x.h)).map(|y| (x, y)));
    let (state, detail) = match pair {
        None => (State::NotRun, "no level of the same size in both".to_owned()),
        Some((x, y)) => {
            let names = if is_normal_map(d.fmt) && is_normal_map(o.fmt) {
                [(3, "x (A)"), (1, "y (G)")].to_vec()
            } else {
                [(0, "R"), (1, "G"), (2, "B"), (3, "A")].to_vec()
            };
            let ps: Vec<(&str, f64)> = names
                .iter()
                .filter_map(|&(c, n)| psnr(x, y, c).map(|p| (n, p)))
                .collect();
            let min = ps.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
            (
                if min >= 40.0 {
                    State::Pass
                } else if min >= 30.0 {
                    State::Warn
                } else {
                    State::Fail
                },
                format!(
                    "{} x {}: {}",
                    x.w,
                    x.h,
                    ps.iter()
                        .map(|(n, p)| format!("{n} {}", db(*p)))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )
        }
    };
    r.checks.push(Check {
        id: "P2-CMP-PIXELS",
        audit: &["TEX-3", "TEX-6"],
        rule: "TEX-PC-2",
        label: "The decoded picture matches the other source's, channel by channel",
        state,
        detail,
        help: "Each channel's PSNR on the first level both have at the same size (normal maps: x and y as the game \
               reads them). 40 dB or more is the same picture; below 30 dB it is visibly different.",
    });
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;
    use crate::assetview::{AssetKind, Origin, PanelId, report as panel_report};
    use bc2_formats::itexture::{Format, Picture, encode};

    fn checker(w: usize, h: usize) -> Picture {
        Picture {
            w,
            h,
            rgb: (0..w * h)
                .map(|i| {
                    let (x, y) = (i % w, i / w);
                    [(x * 255 / w.max(1)) as u8, (y * 255 / h.max(1)) as u8, 128]
                })
                .collect(),
        }
    }

    /// A BC3 block whose alpha is `a` and colour green `g` everywhere (end points equal).
    fn bc3_block(a: u8, g6: u16) -> [u8; 16] {
        let c = g6 << 5;
        let mut b = [0u8; 16];
        b[0] = a;
        b[1] = a;
        b[8..10].copy_from_slice(&c.to_le_bytes());
        b[10..12].copy_from_slice(&c.to_le_bytes());
        b
    }

    /// A one-level 8 x 8 normal map of format 19 made of one block repeated.
    fn normal_map(block: [u8; 16]) -> Vec<u8> {
        let mut h = vec![0u8; HEADER];
        for (i, v) in [3u32, 0, 19, 0, 8, 8, 0, 1, 64].iter().enumerate() {
            h[4 * i..4 * i + 4].copy_from_slice(&v.to_le_bytes());
        }
        for _ in 0..4 {
            h.extend(block);
        }
        h
    }

    #[test]
    fn a_dxt1_texture_with_mips_reads_and_checks() {
        let b = encode(&checker(64, 64), Format::Dxt1, 0, true);
        let s = Source::from_bytes("demo/checker.res", Origin::GameCopy, b.clone());
        assert_eq!(s.kind, AssetKind::Texture);
        let r = panel_report(PanelId::Textures, &s, None);
        assert!(r.error.is_none(), "{:?}", r.error);
        assert_eq!(r.check("P2-HDR").unwrap().state, State::Pass, "{:?}", r.check("P2-HDR"));
        assert_eq!(r.check("P2-FMT").unwrap().state, State::Pass);
        assert!(r.check("P2-NRM").is_none());
        assert!(matches!(r.check("P2-MIP").unwrap().state, State::Pass | State::Warn));
        assert_eq!(r.fact_value("Size"), Some("64 x 64 texels"));
        // against itself: identical
        let r = panel_report(PanelId::Textures, &s, Some(&s));
        assert_eq!(r.check("P2-CMP-HDR").unwrap().state, State::Pass);
        assert_eq!(r.check("P2-CMP-BYTES").unwrap().state, State::Pass);
        assert_eq!(r.check("P2-CMP-PIXELS").unwrap().state, State::Pass);
        assert!(r.check("P2-CMP-PIXELS").unwrap().detail.contains("identical"));
        // a damaged level size fails the header check with words
        let mut bad = b;
        bad[32..36].copy_from_slice(&7u32.to_le_bytes());
        let s = Source::from_bytes("bad.res", Origin::GameCopy, bad);
        let r = panel_report(PanelId::Textures, &s, None);
        assert!(r.check("P2-HDR").is_none_or(|c| c.state == State::Fail));
    }

    #[test]
    fn normal_maps_are_read_as_bc3() {
        // x = 0 (alpha 128), y = 0 (green 6-bit 32 -> 130): on the disk read as BC3
        let good = normal_map(bc3_block(128, 32));
        let s = Source::from_bytes("n.res", Origin::GameCopy, good);
        let r = panel_report(PanelId::Textures, &s, None);
        let c = r.check("P2-NRM").unwrap();
        assert_eq!(c.state, State::Pass, "{c:?}");
        assert!(c.detail.contains("0.000 % read as BC3"), "{}", c.detail);
        // x = 1 (alpha 255), y = 1 (green 63): off the disk as the game reads it
        let bad = normal_map(bc3_block(255, 63));
        let r = panel_report(
            PanelId::Textures,
            &Source::from_bytes("n.res", Origin::GameCopy, bad),
            None,
        );
        assert_eq!(r.check("P2-NRM").unwrap().state, State::Fail);
        // the game's view rebuilds z
        let d = decode(&s).unwrap();
        let pic = picture(&d.levels[0], ChannelView::Normal);
        assert!(pic.rgb[2] > 250, "z = 1 drawn white-blue: {:?}", &pic.rgb[..3]);
    }

    #[test]
    fn box_filter_and_psnr() {
        let a = Img {
            w: 2,
            h: 2,
            px: vec![0, 0, 0, 255, 4, 4, 4, 255, 0, 0, 0, 255, 4, 4, 4, 255],
        };
        let b = box_down(&a);
        assert_eq!((b.w, b.h), (1, 1));
        assert_eq!(&b.px[..4], &[2, 2, 2, 255]);
        assert_eq!(psnr(&a, &a, 0), Some(f64::INFINITY));
        assert!(difference(&a, &b).is_none());
    }

    #[test]
    fn junk_is_a_clear_error() {
        let mut s = Source::from_bytes("x.res", Origin::GameCopy, vec![0; 10]);
        s.kind = AssetKind::Texture;
        let r = panel_report(PanelId::Textures, &s, None);
        assert!(r.error.as_deref().unwrap().contains("shorter than a texture header"));
    }
}
