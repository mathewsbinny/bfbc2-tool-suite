//! The byte code for the viewer: every action stream disassembled from [`bc2_formats::apt`]'s records, the
//! function definitions with their headers (spec APT-CODE-4), the DefineFunction2 register count and flags and the
//! exchanged-header check (APT-CODE-8, FIX6's V1), the constant pools (APT-CODE-6).

use std::collections::HashMap;

use bc2_formats::apt;
use serde::Serialize;

use super::View;
use super::read::{Bytes, Item};
use crate::common::Movie;

/// Where a stream runs from.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum StreamKind {
    /// A frame action of a timeline.
    FrameAction {
        /// The timeline's owner (0: the movie).
        owner: u32,
        /// The frame.
        frame: usize,
    },
    /// An init action of a sprite.
    InitAction {
        /// The sprite.
        sprite: i32,
        /// The timeline it is placed in.
        owner: u32,
        /// The frame.
        frame: usize,
    },
    /// A clip event of a placed object.
    ClipEvent {
        /// The timeline.
        owner: u32,
        /// The frame.
        frame: usize,
        /// The object's depth.
        depth: i32,
    },
    /// A function body.
    Function {
        /// The function's name (`<anon>` for none).
        name: String,
    },
    /// A stream the timelines do not name (reached through another stream).
    Other,
}

/// One disassembled instruction.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Instr {
    /// Its offset in the `.apt`.
    pub at: i64,
    /// The opcode.
    pub op: u8,
    /// The opcode's name (`EA_` for EA's own).
    pub name: String,
    /// The operand as the disassembly shows it.
    pub arg: String,
    /// A branch's target.
    pub target: Option<i64>,
    /// The function it defines (an index into [`View::functions`]).
    pub defines: Option<usize>,
}

/// An action stream.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Stream {
    /// Its start.
    pub start: i64,
    /// Its limit (a function body's end; the file's end for a top-level stream).
    pub limit: i64,
    /// 0 for a top-level stream, a function body's nesting otherwise.
    pub depth: u32,
    /// Where it runs from.
    pub kind: StreamKind,
    /// Its instructions.
    pub instructions: Vec<Instr>,
}

/// A function definition (DefineFunction 0x9B or DefineFunction2 0x8E).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Function {
    /// The definition's offset.
    pub at: i64,
    /// `DefineFunction` or `DefineFunction2`.
    pub opcode: &'static str,
    /// The name (`<anon>` for none).
    pub name: String,
    /// The parameter names (a DefineFunction2 parameter's register as `rN name`).
    pub params: Vec<String>,
    /// DefineFunction2's register count.
    pub registers: Option<u16>,
    /// DefineFunction2's flags.
    pub flags: Option<u16>,
    /// The flags in words.
    pub flag_names: Vec<&'static str>,
    /// The register count and flags read exchanged (register count > flags: APT-CODE-8).
    pub exchanged: bool,
    /// The body's start.
    pub body: i64,
    /// The body's size in bytes.
    pub size: i32,
    /// The instruction count of its body.
    pub instructions: usize,
    /// The opcodes of its body, hashed (two movies' functions compare by it).
    pub code_hash: u64,
    /// The stream it is defined in.
    pub defined_in: i64,
}

/// A ConstantPool instruction's list.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Pool {
    /// The instruction's offset.
    pub at: i64,
    /// The stream it is in.
    pub stream: i64,
    /// The constants it makes current, as the disassembly shows them.
    pub constants: Vec<String>,
}

/// DefineFunction2's flag bits (Flash's, the same in APT: FIX6 read 0x29 as PreloadThis, SuppressArguments,
/// SuppressSuper).
pub const FN2_FLAGS: [(u16, &str); 9] = [
    (0x0001, "PreloadThis"),
    (0x0002, "SuppressThis"),
    (0x0004, "PreloadArguments"),
    (0x0008, "SuppressArguments"),
    (0x0010, "PreloadSuper"),
    (0x0020, "SuppressSuper"),
    (0x0040, "PreloadRoot"),
    (0x0080, "PreloadParent"),
    (0x0100, "PreloadGlobal"),
];

/// The names of DefineFunction2's flags set in `f`.
#[must_use]
pub fn fn2_flag_names(f: u16) -> Vec<&'static str> {
    FN2_FLAGS.iter().filter(|(b, _)| f & b != 0).map(|&(_, n)| n).collect()
}

/// The share of DefineFunction2 headers that must read exchanged for the movie to be called exchanged (FIX6's
/// rule: DICE's PC movies read the other way, with at most 3 functions each).
const EXCHANGED_SHARE: f64 = 0.9;

fn hash_ops(ops: impl Iterator<Item = u8>) -> u64 {
    // FNV-1a: stable across runs and platforms (two movies are compared by it)
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for o in ops {
        h ^= u64::from(o);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// The streams' origins from the timelines.
fn origins(v: &View) -> HashMap<i64, StreamKind> {
    let mut out = HashMap::new();
    for t in &v.timelines {
        for f in &t.frames {
            for it in &f.items {
                match it {
                    Item::Action { code } => {
                        out.entry(*code).or_insert(StreamKind::FrameAction {
                            owner: t.owner,
                            frame: f.index,
                        });
                    }
                    Item::InitAction { sprite, code } => {
                        out.entry(*code).or_insert(StreamKind::InitAction {
                            sprite: *sprite,
                            owner: t.owner,
                            frame: f.index,
                        });
                    }
                    Item::Place { depth, clip_events, .. } => {
                        for e in clip_events {
                            out.entry(e.code).or_insert(StreamKind::ClipEvent {
                                owner: t.owner,
                                frame: f.index,
                                depth: *depth,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// The function header's fields: (parameters, registers, flags).
fn header(a: &Bytes<'_>, ins: &apt::Instruction) -> (Vec<String>, Option<u16>, Option<u16>) {
    let p = (ins.at + 1 + 3) & !3;
    let n = i64::from(ins.func.as_ref().map_or(0, |f| f.nparams.clamp(0, 256)));
    let mut params = Vec::new();
    if ins.op == 0x8E {
        let (regs, flags) = (a.h(p + 8), a.h(p + 10));
        if let Some(pp) = a.u(p + 12).map(i64::from) {
            for k in 0..n {
                let reg = a.u(pp + 8 * k);
                let name = a.u(pp + 8 * k + 4).and_then(|s| a.s(i64::from(s)));
                params.push(match (reg, name) {
                    (Some(0) | None, Some(n)) => n,
                    (Some(r), Some(n)) => format!("r{r} {n}"),
                    (_, None) => "?".into(),
                });
            }
        }
        (params, regs, flags)
    } else {
        if let Some(pp) = a.u(p + 8).map(i64::from) {
            for k in 0..n {
                params.push(
                    a.u(pp + 4 * k)
                        .and_then(|s| a.s(i64::from(s)))
                        .unwrap_or_else(|| "?".into()),
                );
            }
        }
        (params, None, None)
    }
}

/// What the code scan hands on: the records (for the engine scan) and each string's use count (by the text the
/// disassembly shows: `"text"`).
pub(super) struct Scan {
    pub records: Vec<apt::Record>,
    pub uses: HashMap<String, usize>,
}

/// The constants' texts an instruction pushes or names.
fn strings_of<'a>(i: &'a apt::Instruction, consts: &'a [String]) -> Vec<&'a str> {
    match i.op {
        0x96 => i
            .items
            .iter()
            .flatten()
            .filter_map(|&g| consts.get(g as usize).map(String::as_str))
            .collect(),
        0xA1..=0xA7 | 0xAE..=0xB3 | 0x8B | 0x8C => vec![i.arg.as_str()],
        _ => Vec::new(),
    }
}

/// The code parts of the view (`None` where the byte code could not be read).
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the records: streams, functions, pools, uses"
)]
pub(super) fn fill(v: &mut View, m: &Movie) -> Option<Scan> {
    let decoded = match apt::decode(m.mref(), true) {
        Ok(d) => d,
        Err(e) => {
            v.note(
                "warning",
                format!("the byte code could not be read to its end ({e}): the code and engine tabs are empty"),
            );
            return None;
        }
    };
    let a = Bytes { b: &m.a, big: m.big };
    let origin = origins(v);
    let mut order: Vec<i64> = Vec::new();
    let mut by_start: HashMap<i64, Stream> = HashMap::new();
    let mut fn_names: HashMap<i64, String> = HashMap::new();
    for r in &decoded.records {
        if let Some(f) = &r.ins.func {
            let name = if f.name.is_empty() || f.name == "null" {
                "<anon>".to_owned()
            } else {
                f.name.clone()
            };
            fn_names.insert(f.body, name);
        }
    }
    for r in &decoded.records {
        let s = by_start.entry(r.start).or_insert_with(|| {
            order.push(r.start);
            let kind = origin.get(&r.start).cloned().unwrap_or_else(|| {
                fn_names
                    .get(&r.start)
                    .map_or(StreamKind::Other, |n| StreamKind::Function { name: n.clone() })
            });
            Stream {
                start: r.start,
                limit: r.limit,
                depth: r.depth,
                kind,
                instructions: Vec::new(),
            }
        });
        let i = &r.ins;
        let mut defines = None;
        if let Some(f) = &i.func {
            let (params, registers, flags) = header(&a, i);
            defines = Some(v.functions.len());
            v.functions.push(Function {
                at: i.at,
                opcode: if i.op == 0x8E {
                    "DefineFunction2"
                } else {
                    "DefineFunction"
                },
                name: fn_names.get(&f.body).cloned().unwrap_or_default(),
                params,
                registers,
                flags,
                flag_names: flags.map_or_else(Vec::new, fn2_flag_names),
                exchanged: matches!((registers, flags), (Some(r), Some(f)) if r > f),
                body: f.body,
                size: f.size,
                instructions: 0,
                code_hash: 0,
                defined_in: r.start,
            });
        }
        if i.op == 0x88
            && let Some(items) = &i.items
        {
            v.pools.push(Pool {
                at: i.at,
                stream: r.start,
                constants: items
                    .iter()
                    .map(|&g| m.consts.get(g as usize).cloned().unwrap_or_else(|| format!("#{g}?")))
                    .collect(),
            });
        }
        s.instructions.push(Instr {
            at: i.at,
            op: i.op,
            name: apt::display_name(i.op),
            arg: i.arg.clone(),
            target: i.target,
            defines,
        });
    }
    v.streams = order.into_iter().filter_map(|s| by_start.remove(&s)).collect();
    for f in &mut v.functions {
        if let Some(s) = v.streams.iter().find(|s| s.start == f.body) {
            f.instructions = s.instructions.len();
            f.code_hash = hash_ops(s.instructions.iter().map(|i| i.op));
        }
    }
    let fn2: Vec<&Function> = v.functions.iter().filter(|f| f.registers.is_some()).collect();
    let exchanged = fn2.iter().filter(|f| f.exchanged).count();
    v.fn2_exchanged = (exchanged, fn2.len());
    #[allow(clippy::cast_precision_loss, reason = "function counts")]
    if !fn2.is_empty() && exchanged as f64 >= EXCHANGED_SHARE * fn2.len() as f64 {
        v.note(
            "warning",
            format!(
                "{exchanged} of {} DefineFunction2 headers read with the register count and the flags exchanged: the \
                 movie was converted from the Xbox 360 by a converter that swapped the word as one 32-bit value \
                 (spec APT-CODE-8, FIX6). The PC runtime gives these functions the wrong registers; repair it with \
                 battlefield-opfor's apt-fn2-fix.",
                fn2.len()
            ),
        );
    }
    let mut uses: HashMap<String, usize> = HashMap::new();
    for r in &decoded.records {
        for t in strings_of(&r.ins, &m.consts) {
            if t.starts_with('"') {
                *uses.entry(t.to_owned()).or_default() += 1;
            }
        }
    }
    Some(Scan {
        records: decoded.records,
        uses,
    })
}
