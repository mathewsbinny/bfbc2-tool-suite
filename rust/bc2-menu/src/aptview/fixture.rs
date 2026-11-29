//! A synthetic APT movie for tests (the panel's, the editor's): no game data, either byte order (round AV-P17).

#![allow(clippy::cast_possible_truncation, reason = "a small synthetic file")]

use crate::common::Members;

/// A member being written: words in one byte order.
struct W {
    b: Vec<u8>,
    big: bool,
}

impl W {
    fn new(big: bool, head: &[u8]) -> Self {
        let mut w = Self { b: head.to_vec(), big };
        w.align();
        w
    }
    fn at(&self) -> u32 {
        self.b.len() as u32
    }
    fn align(&mut self) {
        while !self.b.len().is_multiple_of(4) {
            self.b.push(0);
        }
    }
    fn u(&mut self, v: u32) -> u32 {
        let at = self.at();
        self.b.extend(if self.big { v.to_be_bytes() } else { v.to_le_bytes() });
        at
    }
    fn h(&mut self, v: u16) {
        self.b.extend(if self.big { v.to_be_bytes() } else { v.to_le_bytes() });
    }
    fn f(&mut self, v: f32) {
        self.u(v.to_bits());
    }
    fn s(&mut self, t: &str) -> u32 {
        let at = self.at();
        self.b.extend(t.as_bytes());
        self.b.push(0);
        self.align();
        at
    }
    fn set(&mut self, o: u32, v: u32) {
        let o = o as usize;
        let w = if self.big { v.to_be_bytes() } else { v.to_le_bytes() };
        if let Some(d) = self.b.get_mut(o..o + 4) {
            d.copy_from_slice(&w);
        }
    }
    /// An opcode with an aligned P string operand.
    fn op_s(&mut self, op: u8, p: u32) {
        self.b.push(op);
        self.align();
        self.u(p);
    }
}

const SIGW: u32 = 0x0987_6543;

/// The synthetic movie: two frames (a label, a shape placed then moved, an action), a shape with geometry, an
/// image, one DefineFunction2 (2 registers, flags 0x29; `exchanged`: the two u16s swapped as FIX6 found them), an
/// extern.platform read compared with "Xenon", an FSCommand, a localization key.
#[must_use]
#[allow(clippy::too_many_lines, reason = "the movie written word by word")]
pub fn movie(big: bool, exchanged: bool) -> Members {
    let mut a = W::new(big, b"Apt Data:74\x1a");
    // strings first
    let s_label = a.s("start");
    let s_inst = a.s("title_mc");
    let s_extern = a.s("extern");
    let s_platform = a.s("platform");
    let s_xenon = a.s("Xenon");
    let s_fs = a.s("FSCommand:quit");
    let s_func = a.s("onPress");
    let s_export = a.s("Root");
    // the action stream: DefineFunction2 onPress() { Return }, extern.platform == "Xenon", FSCommand:quit, End
    let code = a.at();
    a.b.push(0x8E);
    a.align();
    a.u(s_func);
    a.u(0);
    let (regs, flags) = if exchanged { (0x29, 2) } else { (2, 0x29) };
    a.h(regs);
    a.h(flags);
    a.u(0);
    a.u(1);
    a.u(0x9876_5432);
    a.u(0x1234_5678);
    a.b.push(0x3E);
    a.op_s(0xA4, s_extern);
    a.op_s(0xA1, s_platform);
    a.b.push(0x4E);
    a.op_s(0xA1, s_xenon);
    a.b.push(0x49);
    a.b.push(0x17);
    a.op_s(0xA1, s_fs);
    a.b.push(0x17);
    a.b.push(0x00);
    a.align();
    // frame items
    let label = a.u(2);
    a.u(s_label);
    a.u(0);
    a.u(0);
    let place = |a: &mut W, flags: u32, x: f32, name: u32| {
        let at = a.u(3);
        a.u(flags);
        a.u(1);
        a.u(1);
        for m in [1.0, 0.0, 0.0, 1.0] {
            a.f(m);
        }
        a.f(x);
        a.f(20.0);
        a.u(0xFFFF_FFFF);
        a.u(0);
        a.f(0.0);
        a.u(name);
        a.u(0);
        a.u(0);
        at
    };
    let p0 = place(&mut a, 0x26, 10.0, s_inst);
    let p1 = place(&mut a, 0x05, 50.0, 0);
    let action = a.u(1);
    a.u(code);
    let items0 = a.u(label);
    a.u(p0);
    a.u(action);
    let items1 = a.u(p1);
    let frames = a.u(3);
    a.u(items0);
    a.u(1);
    a.u(items1);
    // characters
    let shape = a.u(1);
    a.u(SIGW);
    for v in [0.0, 0.0, 100.0, 40.0] {
        a.f(v);
    }
    a.u(1);
    let image = a.u(7);
    a.u(SIGW);
    a.u(2);
    let exports = a.u(s_export);
    a.u(0);
    let table = a.at();
    for _ in 0..3 {
        a.u(0);
    }
    let mv = a.u(9);
    a.u(SIGW);
    a.u(2);
    a.u(frames);
    a.u(0);
    a.u(3);
    a.u(table);
    a.u(640);
    a.u(480);
    a.u(33);
    a.u(0);
    a.u(0);
    a.u(1);
    a.u(exports);
    a.u(0);
    a.set(table, mv);
    a.set(table + 4, shape);
    a.set(table + 8, image);
    // .const: header, 2 entries, the string
    let mut c = W::new(big, b"Apt constant file\x1a\0\0");
    c.u(mv);
    c.u(2);
    c.u(32);
    c.u(1);
    let sp = c.u(0);
    c.u(4);
    c.u(1);
    let key = c.s("ID_M_TITLE");
    c.set(sp, key);
    // .geo: one solid triangle for geometry 1
    let mut g = W::new(big, b"Apt PCGL geometry file\x1a\0");
    g.u(1);
    let tp = g.u(0);
    let entry = g.u(1);
    g.u(1);
    let pl = g.u(0);
    let list = g.u(0);
    let part = g.u(1);
    g.u(1);
    let vp = g.u(0);
    g.u(0xFFFF_0000);
    let verts = g.at();
    for v in [0.0, 0.0, 100.0, 0.0, 0.0, 40.0] {
        g.f(v);
    }
    g.set(tp, entry);
    g.set(pl, list);
    g.set(list, part);
    g.set(vp, verts);
    let mut m = Members::default();
    m.insert("synthetic.apt".into(), a.b);
    m.insert("synthetic.const".into(), c.b);
    m.insert("synthetic.geo".into(), g.b);
    m
}
