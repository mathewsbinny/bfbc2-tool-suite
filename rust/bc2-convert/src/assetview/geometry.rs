//! P1, Geometry & LODs (task AV-P1): a mesh's parts, counts, vertex layouts and strides, index buffer, bounds and
//! LOD chain, with the checks AUD-CV1 lists for it (MESH-1 .. MESH-5) and the game's rules they rest on
//! (`spec/formats/mesh.md`, `spec/formats/shaderdb.md`: MESH-HDR-*, MESH-PRIM-1, MESH-VTX-1, SHDB-LAY-2, SHDB-LAY-3).
//!
//! Reads with the suite's readers: [`bc2_formats::meshdata`] (`MeshData` and mesh sets, PC and Xbox 360),
//! [`crate::meshconv`] (layout records, vertex decoding). A compare source (the DICE PC twin, the Xbox source, the
//! stock mesh a mod replaces) adds the part table, index, stride, stream and mesh-set comparisons.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::chunks_exact_to_as_chunks,
    reason = "bounds and texels as x / y / z / a / b; one check after another, top to bottom; counts far below               2^52 as floats; RGBA rows as the decoders give them"
)]

use bc2_formats::meshdata::{self, Kind, MeshHeader, MeshSet};

use super::{AssetKind, Check, Platform, Report, Source, State, Table, digits};
use crate::meshconv::{self, Values, Which};

/// The bytes of a layout element's format (MESH-VTX-1); `None` for a format the suite does not know.
#[must_use]
pub const fn format_bytes(f: u8) -> Option<usize> {
    Some(match f {
        0x02 | 0x08 => 8,
        0x03 => 12,
        0x04 => 16,
        0x05 => 2,
        0x06 | 0x0C | 0x0D | 0x2B => 4,
        0x07 => 6,
        _ => return None,
    })
}

/// A layout element format's name (MESH-VTX-1).
#[must_use]
pub fn format_name(f: u8) -> String {
    match f {
        0x02 => "float2".into(),
        0x03 => "float3".into(),
        0x04 => "float4".into(),
        0x05 => "half".into(),
        0x06 => "half2".into(),
        0x07 => "half3".into(),
        0x08 => "half4".into(),
        0x0C => "ubyte4".into(),
        0x0D => "ubyte4 w,z,y,x (Xbox only)".into(),
        0x2B => "11:11:10 normal (Xbox only)".into(),
        _ => format!("0x{f:02X} (unknown)"),
    }
}

/// A layout element usage's name (MESH-VTX-2).
#[must_use]
pub fn usage_name(u: u8) -> String {
    match u {
        0 => "texture coordinate".into(),
        1 => "position".into(),
        2 => "bone indices".into(),
        3 => "bone weights".into(),
        4 => "normal".into(),
        5 => "tangent".into(),
        6 => "binormal".into(),
        7 => "position w".into(),
        _ => format!("usage {u}"),
    }
}

/// DICE's stream-0 stride for a vertex of `span` bytes (SHDB-LAY-3, measured by round AUD-FIX1 over 190 of 190
/// distinct mesh layouts of 326 retail databases): the span rounded up to a multiple of 16 (at least 16) while it is
/// at most 64 bytes, else the span itself.
#[must_use]
pub const fn dice_stride(span: usize) -> usize {
    if span <= 64 {
        let r = span.div_ceil(16) * 16;
        if r < 16 { 16 } else { r }
    } else {
        span
    }
}

/// A layout's elements and stream-0 stride (SHDB-LAY-1).
pub type Layout = (Vec<meshconv::Element>, usize);

/// The bytes stream 0's elements span (the end of the furthest element); `None` when an element's format is
/// unknown.
#[must_use]
pub fn stream0_span(els: &[meshconv::Element]) -> Option<usize> {
    let mut end = 0;
    for &(f, _, off, stream) in els {
        if stream != 0 {
            continue;
        }
        end = end.max(usize::from(off) + format_bytes(f)?);
    }
    Some(end)
}

/// The mesh-set kind of a `MeshData`'s first word (MESH-HDR-2).
#[must_use]
pub const fn kind_of_word(h0: u32) -> Option<Kind> {
    Some(match h0 {
        0 => Kind::Rigid,
        1 => Kind::Skinned,
        2 => Kind::Composite,
        4 => Kind::Tree,
        _ => return None,
    })
}

/// A mesh-set kind's name.
#[must_use]
pub const fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Rigid => "RigidMeshSet (rigid)",
        Kind::Skinned => "SkinnedMeshSet (skinned)",
        Kind::Composite => "CompositeMeshSet (composite: destructible parts)",
        Kind::Tree => "TreeMeshSet (tree)",
    }
}

/// The kind a mesh set's bytes read as (the first that reads to its end), with the set.
#[must_use]
pub fn mesh_set_kind(b: &[u8], big: bool) -> Option<(Kind, MeshSet)> {
    if b.len() < 9 {
        return None;
    }
    [Kind::Rigid, Kind::Composite, Kind::Skinned, Kind::Tree]
        .into_iter()
        .find_map(|k| meshdata::parse_set(b, k, big, None).ok().map(|s| (k, s)))
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| char::from(c)).collect()
}

/// A part's indices as stored (`index_count` words from its first index), in the file's byte order and width.
#[must_use]
pub fn part_indices(b: &[u8], m: &MeshHeader, p: &meshdata::MeshPart, big: bool) -> Option<Vec<u32>> {
    let wide = m.sizes[2] != 0;
    let isz = if wide { 4 } else { 2 };
    let [tri, _, first, _] = p.counts;
    let n = usize::try_from(meshconv::index_count(tri, p.bytes[1])).ok()?;
    let start = m
        .data
        .checked_add(m.sizes[0] as usize)?
        .checked_add((first as usize).checked_mul(isz)?)?;
    let raw = b.get(start..start.checked_add(n.checked_mul(isz)?)?)?;
    Some(
        raw.chunks_exact(isz)
            .map(|c| match (wide, big, c) {
                (true, true, &[a, b2, c2, d]) => u32::from_be_bytes([a, b2, c2, d]),
                (true, false, &[a, b2, c2, d]) => u32::from_le_bytes([a, b2, c2, d]),
                (false, true, &[a, b2]) => u32::from(u16::from_be_bytes([a, b2])),
                (false, false, &[a, b2]) => u32::from(u16::from_le_bytes([a, b2])),
                _ => 0,
            })
            .collect(),
    )
}

/// A part's triangles as a list (a strip unrolled: MESH-PRIM-2).
#[must_use]
pub fn as_list(idx: &[u32], k: u8) -> Vec<u32> {
    if k == meshconv::STRIP {
        let s: Vec<i64> = idx.iter().map(|&i| i64::from(i)).collect();
        meshconv::strip_to_list(&s).into_iter().map(|i| i as u32).collect()
    } else {
        idx.to_vec()
    }
}

/// One decoded stream of a part (`meshconv::decode`'s array by key: `positions`, `normals`, `uvs` ...): values and
/// columns.
#[must_use]
pub fn part_stream(b: &[u8], layout: &[u8], part: usize, big: bool, key: &str) -> Option<(Vec<f32>, usize)> {
    let arrays = meshconv::decode(b, layout, Which::Index(part as i64), big).ok()?;
    let a = arrays.into_iter().find(|a| a.key == key)?;
    match a.data {
        Values::F32(v) => Some((v, a.cols)),
        Values::U8(v) => Some((v.into_iter().map(f32::from).collect(), a.cols)),
        Values::I64(v) => Some((v.into_iter().map(|x| x as f32).collect(), a.cols)),
    }
}

/// The bounds (min x y z, max x y z) of positions (three or more columns).
#[must_use]
pub fn bounds_of(v: &[f32], cols: usize) -> Option<[f32; 6]> {
    if cols < 3 || v.is_empty() {
        return None;
    }
    let mut b = [
        f32::INFINITY,
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for row in v.chunks_exact(cols) {
        for (k, &x) in row.iter().take(3).enumerate() {
            if let Some(lo) = b.get_mut(k) {
                *lo = lo.min(x);
            }
            if let Some(hi) = b.get_mut(k + 3) {
                *hi = hi.max(x);
            }
        }
    }
    Some(b)
}

fn fmt_bounds(b: &[f32; 6]) -> String {
    format!(
        "({:.3}, {:.3}, {:.3}) to ({:.3}, {:.3}, {:.3}); size {:.3} x {:.3} x {:.3} m",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[3] - b[0],
        b[4] - b[1],
        b[5] - b[2]
    )
}

/// The level of detail a `MeshData` name says (`_lod<N>_data`).
#[must_use]
pub fn lod_of_name(name: &str) -> Option<usize> {
    let low = name.to_lowercase();
    let at = low.rfind("_lod")?;
    let rest = low.get(at + 4..)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if !rest.get(digits.len()..)?.starts_with("_data") {
        return None;
    }
    digits.parse().ok()
}

/// What a mesh reads as, for the report and the compare.
struct Read<'a> {
    src: &'a Source,
    big: bool,
    m: MeshHeader,
}

impl Read<'_> {
    fn part_name(&self, i: usize) -> String {
        self.m.parts.get(i).map_or_default(|p| latin1(&p.name))
    }

    fn lists(&self) -> Vec<Option<Vec<u32>>> {
        self.m
            .parts
            .iter()
            .map(|p| part_indices(&self.src.bytes, &self.m, p, self.big).map(|i| as_list(&i, p.bytes[1])))
            .collect()
    }

    fn layout(&self, i: usize) -> Option<&[u8]> {
        self.src.layout(&self.part_name(i))
    }
}

/// P1's report for a mesh or a mesh set, compared with `against` when given.
#[must_use]
pub fn report(src: &Source, against: Option<&Source>) -> Report {
    let mut r = Report::new(super::PanelId::Geometry, src);
    r.against = against.map(|a| a.name.clone());
    if src.kind == AssetKind::MeshSet {
        set_report(&mut r, src, against);
        return r;
    }
    let big = src.platform == Platform::Xbox;
    let Ok(m) = meshdata::parse_mesh(&src.bytes, big) else {
        r.error = Some(format!(
            "{}: does not read as a mesh's level of detail (MeshData): its header's sizes do not cover the file, or it \
             is cut short",
            src.name
        ));
        r.checks.push(Check {
            id: "P1-HDR",
            audit: &["MESH-1"],
            rule: "MESH-HDR-3",
            label: "The file reads as a MeshData",
            state: State::Fail,
            detail: "the header does not parse to the file's end".into(),
            help: "A MeshData is its header, then exactly the vertex and index buffers it names. A file cut short \
                   or with bytes after the index buffer is refused by the game's loader.",
        });
        return r;
    };
    let rd = Read { src, big, m };
    mesh_facts(&mut r, &rd);
    mesh_checks(&mut r, &rd);
    if let Some(set) = src.companion.as_deref() {
        companion_set(&mut r, &rd, set);
    } else {
        r.checks.push(Check {
            id: "P1-SET",
            audit: &["MESH-4"],
            rule: "MESH-HDR-2",
            label: "The mesh set (LOD chain) is found",
            state: State::NotRun,
            detail: "no mesh set beside this level of detail (<mesh>.res in the game copy, or next to the file)".into(),
            help: "The mesh set holds the LOD chain, the shader names and the bounds; put <mesh>.res next to a \
                   loose <mesh>_lod<N>_data.res to check them.",
        });
    }
    if let Some(a) = against {
        compare_mesh(&mut r, &rd, a);
    }
    r
}

fn mesh_facts(r: &mut Report, rd: &Read<'_>) {
    let m = &rd.m;
    let kind = kind_of_word(m.h0).map_or_else(|| format!("unknown word {}", m.h0), |k| kind_name(k).to_owned());
    let triangles: u64 = m.parts.iter().map(|p| u64::from(p.counts[0])).sum();
    let vertices: u64 = m.parts.iter().map(|p| u64::from(p.counts[1])).sum();
    r.fact(
        "Byte order",
        rd.src.platform.label(),
        "PC files are little-endian, Xbox 360 files big-endian.",
    );
    r.fact(
        "Mesh kind",
        kind,
        "The first word of the header: the kind of mesh set this LOD belongs to (MESH-HDR-2).",
    );
    r.fact(
        "Parts",
        digits(m.parts.len() as u64),
        "Each part is drawn with one shader (MESH-PART-1).",
    );
    r.fact("Triangles", digits(triangles), "Primitives drawn over every part.");
    r.fact(
        "Vertices",
        digits(vertices),
        "Vertices of every part's window (shared windows counted per part).",
    );
    r.fact(
        "Vertex buffer",
        format!("{} bytes", digits(u64::from(m.sizes[0]))),
        "Bytes of vertex data.",
    );
    r.fact(
        "Index buffer",
        format!(
            "{} bytes, {}-bit indices",
            digits(u64::from(m.sizes[1])),
            if m.sizes[2] != 0 { 32 } else { 16 }
        ),
        "Bytes of index data and the index width (PC meshes use 16-bit indices).",
    );
    let mut parts = Table {
        title: "Parts",
        columns: vec![
            "Part",
            "Triangles",
            "Vertices",
            "First index",
            "Vertex offset",
            "Stride",
            "Topology",
            "Bones",
        ],
        rows: Vec::new(),
        help: "Each part's counts as the header gives them; topology list (3) or strip (5).",
    };
    let mut layout = Table {
        title: "Vertex layouts",
        columns: vec!["Part", "Element", "Usage", "Format", "Offset", "Stream", "Bytes"],
        rows: Vec::new(),
        help: "Each part's vertex layout from the shader database (SHDB-LAY-1): what every vertex holds and where.",
    };
    let mut streams = Table {
        title: "Strides",
        columns: vec!["Part", "Part stride", "Layout stride", "Stream-0 span", "DICE stride"],
        rows: Vec::new(),
        help: "The bytes per vertex: the part's, its layout's, what its stream-0 elements span and what DICE's \
               rule gives for that span (SHDB-LAY-3).",
    };
    let mut all: Option<[f32; 6]> = None;
    for (i, p) in m.parts.iter().enumerate() {
        let name = latin1(&p.name);
        parts.rows.push(vec![
            name.clone(),
            digits(u64::from(p.counts[0])),
            digits(u64::from(p.counts[1])),
            p.counts[2].to_string(),
            p.counts[3].to_string(),
            p.bytes[0].to_string(),
            match p.bytes[1] {
                3 => "list".into(),
                5 => "strip".into(),
                k => format!("unknown ({k})"),
            },
            p.bones.len().to_string(),
        ]);
        let Some(rec) = rd.layout(i) else { continue };
        let Some((els, stride)) = meshconv::elements(rec) else {
            continue;
        };
        for (k, &(f, u, off, s)) in els.iter().enumerate() {
            layout.rows.push(vec![
                name.clone(),
                k.to_string(),
                usage_name(u),
                format_name(f),
                off.to_string(),
                s.to_string(),
                format_bytes(f).map_or_else(|| "?".into(), |b| b.to_string()),
            ]);
        }
        let span = stream0_span(&els);
        streams.rows.push(vec![
            name.clone(),
            p.bytes[0].to_string(),
            stride.to_string(),
            span.map_or_else(|| "?".into(), |s| s.to_string()),
            span.map_or_else(|| "?".into(), |s| dice_stride(s).to_string()),
        ]);
        if let Some((v, c)) = part_stream(&rd.src.bytes, rec, i, rd.big, "positions")
            && let Some(b) = bounds_of(&v, c)
        {
            all = Some(match all {
                None => b,
                Some(a) => [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].min(b[2]),
                    a[3].max(b[3]),
                    a[4].max(b[4]),
                    a[5].max(b[5]),
                ],
            });
        }
    }
    r.fact(
        "Bounds (from the vertices)",
        all.map_or_else(|| "needs the vertex layouts".into(), |b| fmt_bounds(&b)),
        "The box around every part's decoded positions.",
    );
    let lists = Table {
        title: "Part lists",
        columns: vec!["List", "Parts"],
        rows: m
            .lists
            .iter()
            .enumerate()
            .map(|(k, l)| {
                vec![
                    k.to_string(),
                    l.iter().map(u8::to_string).collect::<Vec<_>>().join(", "),
                ]
            })
            .collect(),
        help: "The header's four lists of part indices (their meaning is an open question: MESH-LIST-1).",
    };
    r.tables.extend([parts, layout, streams, lists]);
}

#[allow(clippy::too_many_lines, reason = "one check after another, top to bottom")]
fn mesh_checks(r: &mut Report, rd: &Read<'_>) {
    let m = &rd.m;
    let pc = rd.src.platform == Platform::Pc;
    r.checks.push(Check {
        id: "P1-HDR",
        audit: &["MESH-1"],
        rule: "MESH-HDR-3",
        label: "The file reads as a MeshData",
        state: State::Pass,
        detail: format!("header, {} parts, the buffers end at the file's end", m.parts.len()),
        help: "A MeshData is its header, then exactly the vertex and index buffers it names.",
    });
    r.checks.push(Check {
        id: "P1-KIND",
        audit: &["MESH-4"],
        rule: "MESH-HDR-2",
        label: "The mesh kind word is a known kind",
        state: State::of(kind_of_word(m.h0).is_some()),
        detail: format!("h0 = {}", m.h0),
        help: "0 rigid, 1 skinned, 2 composite, 4 tree: the kind of the mesh set this LOD belongs to.",
    });
    // indices inside the index buffer, and inside each part's vertex window
    let isz: u64 = if m.sizes[2] != 0 { 4 } else { 2 };
    let total = u64::from(m.sizes[1]) / isz;
    let mut out_ib = Vec::new();
    let mut out_vw = Vec::new();
    let mut out_vb = Vec::new();
    for (i, p) in m.parts.iter().enumerate() {
        let need = u64::from(p.counts[2]) + meshconv::index_count(p.counts[0], p.bytes[1]);
        if need > total {
            out_ib.push(rd.part_name(i));
            continue;
        }
        if let Some(idx) = part_indices(&rd.src.bytes, m, p, rd.big)
            && let Some(&hi) = idx.iter().max()
            && hi >= p.counts[1]
        {
            out_vw.push(format!("{} (index {hi} of {} vertices)", rd.part_name(i), p.counts[1]));
        }
        let end = u64::from(p.counts[3]) + u64::from(p.counts[1]) * u64::from(p.bytes[0]);
        if end > u64::from(m.sizes[0]) {
            out_vb.push(rd.part_name(i));
        }
    }
    let first = |v: &[String]| v.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
    r.checks.push(Check {
        id: "P1-IDX",
        audit: &["MESH-2"],
        rule: "MESH-PART-1",
        label: "Every part's indices lie in the index buffer",
        state: State::of(out_ib.is_empty()),
        detail: if out_ib.is_empty() {
            format!("{} indices in the buffer", digits(total))
        } else {
            format!("{} parts past the end: {}", out_ib.len(), first(&out_ib))
        },
        help: "A part's first index plus its index count must stay inside the index buffer.",
    });
    r.checks.push(Check {
        id: "P1-VTX",
        audit: &["MESH-2"],
        rule: "MESH-PART-1",
        label: "Every index points at a vertex of its part, inside the vertex buffer",
        state: State::of(out_vw.is_empty() && out_vb.is_empty()),
        detail: if out_vw.is_empty() && out_vb.is_empty() {
            "all parts".into()
        } else {
            format!(
                "past the part's vertices: {}; windows past the vertex buffer: {}",
                if out_vw.is_empty() {
                    "none".into()
                } else {
                    first(&out_vw)
                },
                if out_vb.is_empty() {
                    "none".into()
                } else {
                    first(&out_vb)
                }
            )
        },
        help: "Indices count from the part's vertex 0 and must be below its vertex count; the part's window \
               (offset + vertices x stride) must fit in the vertex buffer. Otherwise the game draws garbage or \
               crashes.",
    });
    let strips = m.parts.iter().filter(|p| p.bytes[1] == meshconv::STRIP).count();
    let odd = m.parts.iter().filter(|p| !matches!(p.bytes[1], 3 | 5)).count();
    r.checks.push(Check {
        id: "P1-TOPO",
        audit: &["MESH-1"],
        rule: "MESH-PRIM-1",
        label: "Parts are triangle lists (the PC renderer draws lists only)",
        state: if odd > 0 || (pc && strips > 0) {
            State::Fail
        } else if strips > 0 {
            State::Info
        } else {
            State::Pass
        },
        detail: format!("{} lists, {strips} strips, {odd} unknown", m.parts.len() - strips - odd),
        help: "BFBC2's PC meshes are lists (k = 3) in every part; Xbox 360 / BF1943 strips (k = 5) must be \
               unrolled to lists when converted (MESH-PRIM-2).",
    });
    // layouts
    let named: Vec<usize> = (0..m.parts.len())
        .filter(|&i| !rd.part_name(i).to_lowercase().ends_with("_zonly"))
        .collect();
    let with: Vec<usize> = named.iter().copied().filter(|&i| rd.layout(i).is_some()).collect();
    let missing: Vec<String> = named
        .iter()
        .filter(|i| !with.contains(i))
        .map(|&i| rd.part_name(i))
        .collect();
    r.checks.push(Check {
        id: "P1-LAYOUT",
        audit: &["MESH-3", "MESH-5"],
        rule: "SHDB-LAY-1",
        label: "Every part has a vertex layout in the shader database",
        state: if rd.src.layouts.is_empty() {
            State::NotRun
        } else {
            State::of(missing.is_empty())
        },
        detail: if rd.src.layouts.is_empty() {
            "no shader database read for this mesh (a loose file: give its level's shader database)".into()
        } else if missing.is_empty() {
            format!(
                "{} of {} parts (depth-only _zonly parts not counted)",
                with.len(),
                named.len()
            )
        } else {
            format!("{} parts without one: {}", missing.len(), first(&missing))
        },
        help: "A part's vertex layout is not in the mesh: it is the level shader database's record for \
               <mesh>_lod<N>/<part>/<technique>. A part without one is not drawn.",
    });
    if with.is_empty() {
        for (id, label, rule) in [
            ("P1-STRIDE-PART", "Each part's stride is its layout's", "SHDB-LAY-2"),
            (
                "P1-STRIDE-DICE",
                "Stream-0 strides follow DICE's 16-byte rule",
                "SHDB-LAY-3",
            ),
            ("P1-FORMATS", "Layout formats are PC formats", "MESH-VTX-1"),
        ] {
            r.checks.push(Check {
                id,
                audit: &["MESH-3"],
                rule,
                label,
                state: State::NotRun,
                detail: "needs the parts' vertex layouts".into(),
                help: "Give the mesh's shader database (or read it from the game copy) to check its layouts.",
            });
        }
        return;
    }
    let mut part_bad = Vec::new();
    let mut dice_bad = Vec::new();
    let mut fmt_bad = Vec::new();
    for &i in &with {
        let (Some((els, stride)), Some(p)) = (rd.layout(i).and_then(meshconv::elements), m.parts.get(i)) else {
            continue;
        };
        if usize::from(p.bytes[0]) != stride {
            part_bad.push(format!("{} ({} vs {stride})", rd.part_name(i), p.bytes[0]));
        }
        match stream0_span(&els) {
            Some(span) if dice_stride(span) != stride => {
                dice_bad.push(format!(
                    "{} (span {span}: {stride}, DICE {})",
                    rd.part_name(i),
                    dice_stride(span)
                ));
            }
            None => dice_bad.push(format!("{} (an element of unknown size)", rd.part_name(i))),
            Some(_) => {}
        }
        if let Some(&(f, ..)) = els
            .iter()
            .find(|e| matches!(e.0, 0x0D | 0x2B) || format_bytes(e.0).is_none())
        {
            fmt_bad.push(format!("{} ({})", rd.part_name(i), format_name(f)));
        }
    }
    r.checks.push(Check {
        id: "P1-STRIDE-PART",
        audit: &["MESH-3"],
        rule: "SHDB-LAY-2",
        label: "Each part's stride is its layout's",
        state: State::of(part_bad.is_empty()),
        detail: if part_bad.is_empty() {
            format!("{} parts", with.len())
        } else {
            format!("{} differ: {}", part_bad.len(), first(&part_bad))
        },
        help: "The part record's stride byte and the layout's stream-0 stride must agree, or the game reads \
               every vertex after the first at the wrong place.",
    });
    r.checks.push(Check {
        id: "P1-STRIDE-DICE",
        audit: &["MESH-3"],
        rule: "SHDB-LAY-3",
        label: "Stream-0 strides follow DICE's 16-byte rule",
        state: if pc {
            State::of(dice_bad.is_empty())
        } else {
            State::Info
        },
        detail: if dice_bad.is_empty() {
            format!(
                "{} parts: span rounded up to 16 (at least 16) up to 64 bytes, the span above",
                with.len()
            )
        } else if pc {
            format!("{} differ: {}", dice_bad.len(), first(&dice_bad))
        } else {
            format!(
                "an Xbox 360 mesh packs its vertices (not DICE's PC rule); {} parts would be padded on PC",
                dice_bad.len()
            )
        },
        help: "DICE's PC layouts pad stream 0 to a multiple of 16 bytes (at least 16) while the vertex is at \
               most 64 bytes, and keep larger ones unpadded (190 of 190 retail layouts; round AUD-FIX1). A \
               converted mesh should do the same.",
    });
    r.checks.push(Check {
        id: "P1-FORMATS",
        audit: &["MESH-3"],
        rule: "MESH-VTX-1",
        label: "Layout formats are PC formats",
        state: if pc { State::of(fmt_bad.is_empty()) } else { State::Info },
        detail: if fmt_bad.is_empty() {
            "every element".into()
        } else {
            format!(
                "{} parts with console-only or unknown formats: {}",
                fmt_bad.len(),
                first(&fmt_bad)
            )
        },
        help: "0x0D and 0x2B are Xbox 360 only; a PC layout must hold the PC formats they convert to (half4).",
    });
}

fn companion_set(r: &mut Report, rd: &Read<'_>, set: &[u8]) {
    let kind = kind_of_word(rd.m.h0);
    let parsed = kind
        .and_then(|k| meshdata::parse_set(set, k, rd.big, None).ok().map(|s| (k, s)))
        .or_else(|| mesh_set_kind(set, rd.big));
    let Some((k, s)) = parsed else {
        r.checks.push(Check {
            id: "P1-SET",
            audit: &["MESH-4"],
            rule: "MESH-HDR-2",
            label: "The mesh set (LOD chain) reads",
            state: State::Fail,
            detail: format!(
                "{} bytes do not read as a mesh set of this mesh's kind",
                digits(set.len() as u64)
            ),
            help: "The mesh set beside this LOD should read as a Rigid / Composite / Skinned / Tree mesh set.",
        });
        return;
    };
    lod_table(r, &s);
    let lod = lod_of_name(&rd.src.name);
    // MSET-LOD-2: a LOD's size is its MeshData's vertex bytes + index bytes + 12
    let size = u64::from(rd.m.sizes[0]) + u64::from(rd.m.sizes[1]) + 12;
    let this = lod
        .and_then(|l| s.lods.get(l))
        .or_else(|| s.lods.iter().find(|l| u64::from(l.size) == size));
    r.checks.push(Check {
        id: "P1-SET",
        audit: &["MESH-4"],
        rule: "MSET-LOD-2",
        label: "The mesh set reads and names this level of detail",
        state: State::of(this.is_some_and(|l| u64::from(l.size) == size) && kind.is_none_or(|w| w == k)),
        detail: format!(
            "{}, {} LODs; this LOD's size in the set: {}, the file's vertex + index bytes + 12: {}",
            kind_name(k),
            s.lods.len(),
            this.map_or_else(|| "not found".into(), |l| digits(u64::from(l.size))),
            digits(size)
        ),
        help: "Each LOD of the mesh set records its MeshData's vertex + index bytes + 12 (MSET-LOD-2); a converted \
               or modded LOD whose buffers changed size no longer matches its set.",
    });
    let rec = (0..rd.m.parts.len()).filter_map(|i| {
        let rec = rd.layout(i)?;
        let (v, c) = part_stream(&rd.src.bytes, rec, i, rd.big, "positions")?;
        bounds_of(&v, c)
    });
    let all = rec.reduce(|a, b| {
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[2].min(b[2]),
            a[3].max(b[3]),
            a[4].max(b[4]),
            a[5].max(b[5]),
        ]
    });
    if let (Some(b), Some(l)) = (all, this) {
        // DICE's own set bounds are a few millimetres off its vertices (measured on 120 stock meshes): 0.2 % of the extent
        let extent = (0..3)
            .map(|k| l.bounds.get(k + 3).zip(l.bounds.get(k)).map_or(0.0, |(a, b)| a - b))
            .fold(0f32, f32::max);
        let tol = (extent * 0.002).max(1e-3);
        let (lo, hi) = (b.split_at(3), l.bounds.split_at(3));
        let inside =
            lo.0.iter().zip(hi.0).all(|(x, y)| *x >= y - tol) && lo.1.iter().zip(hi.1).all(|(x, y)| *x <= y + tol);
        r.checks.push(Check {
            id: "P1-BOUNDS",
            audit: &["MESH-4", "MESH-5"],
            rule: "MESH-HDR-1",
            label: "The vertices lie inside the mesh set's LOD bounds",
            state: if inside { State::Pass } else { State::Warn },
            detail: format!("vertices {}; set {}", fmt_bounds(&b), fmt_bounds(&l.bounds)),
            help: "The game culls a mesh by its set's bounds: vertices outside them can vanish at the screen's \
                   edge.",
        });
    }
}

fn lod_table(r: &mut Report, s: &MeshSet) {
    r.fact(
        "LOD settings",
        latin1(&s.lod_settings),
        "The LOD settings asset the set names (the distances its levels switch at).",
    );
    r.tables.push(Table {
        title: "Levels of detail",
        columns: vec![
            "LOD",
            "MeshData bytes",
            "Bounds",
            "Shader sets",
            "Shaders",
            "Parts / bones",
        ],
        rows: s
            .lods
            .iter()
            .enumerate()
            .map(|(i, l)| {
                vec![
                    i.to_string(),
                    digits(u64::from(l.size)),
                    fmt_bounds(&l.bounds),
                    l.sets.iter().map(|(n, _)| latin1(n)).collect::<Vec<_>>().join(", "),
                    l.sets
                        .first()
                        .map_or_default(|(_, sh)| sh.iter().map(|x| latin1(x)).collect::<Vec<_>>().join(", ")),
                    match (&l.parts, &l.bones) {
                        (Some((p, _)), _) => format!("{} parts", p.len()),
                        (_, Some((b, _))) => format!("{} bones", b.len()),
                        _ => String::new(),
                    },
                ]
            })
            .collect(),
        help: "The mesh set's chain: each LOD's MeshData size, bounds and shader names.",
    });
}

fn set_report(r: &mut Report, src: &Source, against: Option<&Source>) {
    let big = src.platform == Platform::Xbox;
    let Some((k, s)) = mesh_set_kind(&src.bytes, big) else {
        r.error = Some(format!("{}: does not read as a mesh set", src.name));
        return;
    };
    r.fact(
        "Byte order",
        src.platform.label(),
        "PC files are little-endian, Xbox 360 files big-endian.",
    );
    r.fact(
        "Mesh set kind",
        kind_name(k),
        "Rigid, composite (destructible parts), skinned or tree.",
    );
    r.fact(
        "Levels of detail",
        s.lods.len().to_string(),
        "How many LODs the chain has.",
    );
    lod_table(r, &s);
    r.checks.push(Check {
        id: "P1-SET",
        audit: &["MESH-4"],
        rule: "MESH-HDR-2",
        label: "The mesh set reads",
        state: State::Pass,
        detail: format!("{}, {} LODs", kind_name(k), s.lods.len()),
        help: "The mesh set holds the LOD chain, shader names and bounds.",
    });
    if let Some(a) = against {
        let other = mesh_set_kind(&a.bytes, a.platform == Platform::Xbox);
        r.checks.push(set_compare(&s, k, other.as_ref()));
    }
}

fn set_compare(s: &MeshSet, k: Kind, other: Option<&(Kind, MeshSet)>) -> Check {
    let (state, detail) = match other {
        None => (State::NotRun, "the other source does not read as a mesh set".to_owned()),
        Some((ok, o)) => {
            let mut diff = Vec::new();
            if *ok != k {
                diff.push(format!("kind {} vs {}", kind_name(k), kind_name(*ok)));
            }
            if s.lods.len() != o.lods.len() {
                diff.push(format!("{} vs {} LODs", s.lods.len(), o.lods.len()));
            }
            if s.lod_settings != o.lod_settings {
                diff.push("LOD settings".into());
            }
            for (i, (a, b)) in s.lods.iter().zip(&o.lods).enumerate() {
                let names = |l: &meshdata::Lod| -> Vec<Vec<Vec<u8>>> { l.sets.iter().map(|x| x.1.clone()).collect() };
                if names(a) != names(b) {
                    diff.push(format!("LOD {i} shader names"));
                }
                if a.bounds.iter().zip(&b.bounds).any(|(x, y)| (x - y).abs() > 1e-3) {
                    diff.push(format!("LOD {i} bounds"));
                }
            }
            (
                State::of(diff.is_empty()),
                if diff.is_empty() {
                    "kind, LOD count, LOD settings, shader names and bounds the same".into()
                } else {
                    diff.join("; ")
                },
            )
        }
    };
    Check {
        id: "P1-CMP-SET",
        audit: &["MESH-4"],
        rule: "MESH-HDR-2",
        label: "The mesh set matches the other source's",
        state,
        detail,
        help: "Kind, LOD count, LOD settings, shader names and bounds against the ground truth.",
    }
}

#[allow(clippy::too_many_lines, reason = "the compare checks, one after another")]
fn compare_mesh(r: &mut Report, rd: &Read<'_>, a: &Source) {
    let abig = a.platform == Platform::Xbox;
    let Ok(am) = meshdata::parse_mesh(&a.bytes, abig) else {
        r.checks.push(Check {
            id: "P1-CMP-PARTS",
            audit: &["MESH-1", "MESH-3"],
            rule: "MESH-HDR-1",
            label: "The part table matches the other source's",
            state: State::NotRun,
            detail: format!("{}: does not read as a MeshData", a.name),
            help: "The second source must be the same mesh's level of detail (PC or Xbox 360).",
        });
        return;
    };
    let ar = Read {
        src: a,
        big: abig,
        m: am,
    };
    let (mine, theirs) = (rd.lists(), ar.lists());
    let mut diff = Vec::new();
    if rd.m.parts.len() != ar.m.parts.len() {
        diff.push(format!("{} vs {} parts", rd.m.parts.len(), ar.m.parts.len()));
    }
    let tri = |l: &Option<Vec<u32>>| l.as_ref().map(|l| l.len() / 3);
    for (i, ((p, q), (x, y))) in
        rd.m.parts
            .iter()
            .zip(&ar.m.parts)
            .zip(mine.iter().zip(&theirs))
            .enumerate()
    {
        let n = rd.part_name(i);
        if p.name != q.name {
            diff.push(format!("part {i}: {n} vs {}", ar.part_name(i)));
            continue;
        }
        if tri(x) != tri(y) {
            diff.push(format!(
                "{n}: {} vs {} triangles",
                tri(x).unwrap_or(0),
                tri(y).unwrap_or(0)
            ));
        }
        if p.counts[1] != q.counts[1] {
            diff.push(format!("{n}: {} vs {} vertices", p.counts[1], q.counts[1]));
        }
        if p.bones != q.bones {
            diff.push(format!("{n}: bone palette"));
        }
    }
    r.checks.push(Check {
        id: "P1-CMP-PARTS",
        audit: &["MESH-1", "MESH-3"],
        rule: "MESH-PART-1",
        label: "The part table matches the other source's",
        state: State::of(diff.is_empty()),
        detail: if diff.is_empty() {
            format!(
                "{} parts: names, triangles (as lists), vertices, bone palettes",
                rd.m.parts.len()
            )
        } else {
            diff.iter().take(6).cloned().collect::<Vec<_>>().join("; ")
        },
        help: "Names, triangle counts (strips counted as the lists they unroll to), vertex counts and bone \
               palettes, part by part.",
    });
    let mut idiff = Vec::new();
    for (i, (x, y)) in mine.iter().zip(&theirs).enumerate() {
        if x != y {
            idiff.push(rd.part_name(i));
        }
    }
    r.checks.push(Check {
        id: "P1-CMP-INDEX",
        audit: &["MESH-2"],
        rule: "MESH-CONV-3",
        label: "The indices match the other source's (after byte order, width and strips)",
        state: State::of(idiff.is_empty() && mine.len() == theirs.len()),
        detail: if idiff.is_empty() {
            format!("{} parts' triangles identical", mine.len().min(theirs.len()))
        } else {
            format!(
                "{} parts differ: {}",
                idiff.len(),
                idiff.iter().take(4).cloned().collect::<Vec<_>>().join(", ")
            )
        },
        help: "Each part's triangles, read in each file's byte order and index width and strips unrolled, must be \
               the same: the converter keeps indices unchanged.",
    });
    // strides against a PC twin
    if a.platform == Platform::Pc {
        let mut sd = Vec::new();
        for (i, (p, q)) in rd.m.parts.iter().zip(&ar.m.parts).enumerate() {
            if p.bytes[0] != q.bytes[0] {
                sd.push(format!("{} ({} vs {})", rd.part_name(i), p.bytes[0], q.bytes[0]));
            }
        }
        r.checks.push(Check {
            id: "P1-CMP-STRIDE",
            audit: &["MESH-3"],
            rule: "SHDB-LAY-3",
            label: "The parts' strides match the PC twin's",
            state: State::of(sd.is_empty()),
            detail: if sd.is_empty() {
                "every part".into()
            } else {
                sd.iter().take(4).cloned().collect::<Vec<_>>().join(", ")
            },
            help: "A converted mesh should lay out its vertices as DICE's PC copy of it does.",
        });
        r.checks.push(Check {
            id: "P1-CMP-BYTES",
            audit: &["MESH-3", "MESH-6"],
            rule: "MESH-WRITE-1",
            label: "The file is byte-identical to the PC twin",
            state: if rd.src.bytes == a.bytes {
                State::Pass
            } else {
                State::Info
            },
            detail: if rd.src.bytes == a.bytes {
                format!("{} bytes", digits(a.bytes.len() as u64))
            } else {
                format!(
                    "{} vs {} bytes",
                    digits(rd.src.bytes.len() as u64),
                    digits(a.bytes.len() as u64)
                )
            },
            help: "Not required (content parity is): equal bytes are the strongest proof.",
        });
    }
    // decoded streams
    let keys = ["positions", "normals", "tangents", "uvs"];
    let mut worst: Vec<(&str, f32)> = Vec::new();
    let mut compared = 0;
    for i in 0..rd.m.parts.len().min(ar.m.parts.len()) {
        let (Some(la), Some(lb)) = (rd.layout(i), ar.layout(i)) else {
            continue;
        };
        compared += 1;
        for k in keys {
            let (Some((va, ca)), Some((vb, cb))) = (
                part_stream(&rd.src.bytes, la, i, rd.big, k),
                part_stream(&a.bytes, lb, i, abig, k),
            ) else {
                continue;
            };
            let cols = ca.min(cb).min(3);
            let rows = (va.len() / ca.max(1)).min(vb.len() / cb.max(1));
            let mut d = 0f32;
            for row in 0..rows {
                for c in 0..cols {
                    let x = va.get(row * ca + c).copied().unwrap_or(0.0);
                    let y = vb.get(row * cb + c).copied().unwrap_or(0.0);
                    d = d.max((x - y).abs());
                }
            }
            match worst.iter_mut().find(|w| w.0 == k) {
                Some(w) => w.1 = w.1.max(d),
                None => worst.push((k, d)),
            }
        }
    }
    let max = worst.iter().map(|w| w.1).fold(0f32, f32::max);
    r.checks.push(Check {
        id: "P1-CMP-STREAMS",
        audit: &["MESH-5"],
        rule: "MESH-CONV-2",
        label: "The decoded vertices match the other source's",
        state: if compared == 0 {
            State::NotRun
        } else if max <= 1e-3 {
            State::Pass
        } else if max <= 1e-2 {
            State::Warn
        } else {
            State::Fail
        },
        detail: if compared == 0 {
            "needs both sources' vertex layouts (give each one's shader database)".into()
        } else {
            format!(
                "{compared} parts; largest difference: {}",
                worst
                    .iter()
                    .map(|(k, d)| format!("{k} {d:.5}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        },
        help: "Positions, normals, tangents and texture coordinates decoded from each file: a conversion only \
               rounds packed values to halves (differences up to about 0.001).",
    });
    if let (Some(x), Some(y)) = (rd.src.companion.as_deref(), a.companion.as_deref())
        && let Some((k, s)) = mesh_set_kind(x, rd.big)
    {
        r.checks.push(set_compare(&s, k, mesh_set_kind(y, abig).as_ref()));
    }
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used, reason = "tests")]
pub(crate) mod tests {
    use super::*;
    use crate::assetview::{Origin, PanelId, report as panel_report};

    /// A one-part rigid `MeshData`: `n` vertices of `stride` bytes (float3 positions at 0), a triangle list.
    pub(crate) fn mesh(stride: u8, positions: &[[f32; 3]], tris: &[[u16; 3]], big: bool) -> Vec<u8> {
        let w32 = |v: u32| if big { v.to_be_bytes() } else { v.to_le_bytes() };
        let w16 = |v: u16| if big { v.to_be_bytes() } else { v.to_le_bytes() };
        let mut b = Vec::new();
        b.extend(w32(0)); // rigid
        b.extend([0, 0, 1]);
        b.extend(b"body\0");
        for v in [tris.len() as u32, positions.len() as u32, 0, 0] {
            b.extend(w32(v));
        }
        b.extend([stride, 3, 0, 0]);
        b.extend(w16(0));
        for _ in 0..4 {
            b.extend(w32(0));
        }
        let mut vb = Vec::new();
        for p in positions {
            let mut row = vec![0u8; usize::from(stride)];
            for (k, x) in p.iter().enumerate() {
                let e = if big { x.to_be_bytes() } else { x.to_le_bytes() };
                row[4 * k..4 * k + 4].copy_from_slice(&e);
            }
            vb.extend(row);
        }
        let ib: Vec<u8> = tris.iter().flatten().flat_map(|&i| w16(i)).collect();
        b.extend(w32(vb.len() as u32));
        b.extend(w32(ib.len() as u32));
        b.extend(w32(0));
        b.extend(vb);
        b.extend(ib);
        b
    }

    /// A layout record body: float3 position at 0 (stream 0) and the given stride.
    pub(crate) fn layout(stride: u8) -> Vec<u8> {
        let mut r = vec![0u8; 0x49];
        r[..4].copy_from_slice(&[0x03, 1, 0, 0]);
        r[64] = 1;
        r[69] = stride;
        r
    }

    fn src(stride: u8, layout_stride: Option<u8>, big: bool) -> Source {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.5]];
        let mut s = Source::from_bytes(
            "demo/box_lod0_data.res",
            Origin::GameCopy,
            mesh(stride, &p, &[[0, 1, 2]], big),
        );
        if let Some(l) = layout_stride {
            s.layouts.push(("body".into(), layout(l)));
        }
        s
    }

    #[test]
    fn dices_stride_rule() {
        // stride_rule.json (AUD-FIX1): 8->16 12->16 20->32 36->48 52->64 64->64 68->68 80->80
        for (span, want) in [
            (0, 16),
            (8, 16),
            (12, 16),
            (16, 16),
            (20, 32),
            (36, 48),
            (52, 64),
            (64, 64),
            (68, 68),
            (80, 80),
        ] {
            assert_eq!(dice_stride(span), want, "{span}");
        }
    }

    #[test]
    fn a_padded_pc_mesh_passes_and_a_packed_one_fails_dices_rule() {
        let s = src(16, Some(16), false);
        assert_eq!(s.kind, AssetKind::Mesh);
        let r = panel_report(PanelId::Geometry, &s, None);
        assert!(r.error.is_none());
        for id in [
            "P1-HDR",
            "P1-KIND",
            "P1-IDX",
            "P1-VTX",
            "P1-TOPO",
            "P1-LAYOUT",
            "P1-STRIDE-PART",
            "P1-STRIDE-DICE",
            "P1-FORMATS",
        ] {
            assert_eq!(r.check(id).unwrap().state, State::Pass, "{id}: {:?}", r.check(id));
        }
        assert!(
            r.fact_value("Bounds (from the vertices)")
                .unwrap()
                .contains("size 1.000 x 2.000 x 0.500")
        );
        // 12 bytes packed: the part and the layout agree, DICE's rule says 16
        let r = panel_report(PanelId::Geometry, &src(12, Some(12), false), None);
        assert_eq!(r.check("P1-STRIDE-PART").unwrap().state, State::Pass);
        assert_eq!(r.check("P1-STRIDE-DICE").unwrap().state, State::Fail);
        // the part and its layout disagree
        let r = panel_report(PanelId::Geometry, &src(16, Some(12), false), None);
        assert_eq!(r.check("P1-STRIDE-PART").unwrap().state, State::Fail);
        // no layouts: not run, said
        let r = panel_report(PanelId::Geometry, &src(16, None, false), None);
        assert_eq!(r.check("P1-LAYOUT").unwrap().state, State::NotRun);
        assert_eq!(r.check("P1-STRIDE-DICE").unwrap().state, State::NotRun);
    }

    #[test]
    fn an_xbox_source_compares_with_its_pc_conversion() {
        let x = src(12, Some(12), true);
        assert_eq!((x.kind, x.platform), (AssetKind::Mesh, Platform::Xbox));
        let pc = src(16, Some(16), false);
        let r = panel_report(PanelId::Geometry, &pc, Some(&x));
        assert_eq!(
            r.check("P1-CMP-PARTS").unwrap().state,
            State::Pass,
            "{:?}",
            r.check("P1-CMP-PARTS")
        );
        assert_eq!(r.check("P1-CMP-INDEX").unwrap().state, State::Pass);
        assert_eq!(
            r.check("P1-CMP-STREAMS").unwrap().state,
            State::Pass,
            "{:?}",
            r.check("P1-CMP-STREAMS")
        );
        assert!(
            r.check("P1-CMP-STRIDE").is_none(),
            "no stride compare against an Xbox source"
        );
        // the Xbox side itself: packed, said as information
        let r = panel_report(PanelId::Geometry, &x, None);
        assert_eq!(r.check("P1-STRIDE-DICE").unwrap().state, State::Info);
        // a moved vertex is found
        let mut moved = src(16, Some(16), false);
        let at = moved.bytes.len() - 6 - 16 + 4; // vertex 2's y
        moved.bytes[at..at + 4].copy_from_slice(&3.0f32.to_le_bytes());
        let r = panel_report(PanelId::Geometry, &moved, Some(&pc));
        assert_eq!(r.check("P1-CMP-STREAMS").unwrap().state, State::Fail);
        assert_eq!(r.check("P1-CMP-STRIDE").unwrap().state, State::Pass);
        assert_eq!(r.check("P1-CMP-BYTES").unwrap().state, State::Info);
    }

    #[test]
    fn a_cut_file_is_a_clear_error() {
        let mut s = src(16, Some(16), false);
        s.bytes.truncate(s.bytes.len() - 1);
        s.kind = AssetKind::Mesh;
        let r = panel_report(PanelId::Geometry, &s, None);
        assert!(r.error.as_deref().unwrap().contains("does not read as a mesh"));
        assert_eq!(r.check("P1-HDR").unwrap().state, State::Fail);
    }

    #[test]
    fn indices_past_the_vertices_fail() {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.5]];
        let s = Source::from_bytes("x_lod0_data.res", Origin::GameCopy, mesh(16, &p, &[[0, 1, 5]], false));
        let r = panel_report(PanelId::Geometry, &s, None);
        assert_eq!(r.check("P1-VTX").unwrap().state, State::Fail);
    }

    #[test]
    fn lod_numbers_from_names() {
        assert_eq!(lod_of_name("a/b_lod2_data.res"), Some(2));
        assert_eq!(lod_of_name("a/b_lod0_data"), Some(0));
        assert_eq!(lod_of_name("a/b.res"), None);
    }
}
