//! The few parts of a Windows minidump (`MDMP`) the crash index reads (round CRASH-GROUP-1): the header's time,
//! the exception stream (code, address, thread context), the module list (name, base, size) and, through the
//! memory lists, the words at the faulting thread's stack pointer. Read with seeks, so a full-memory dump costs
//! only the bytes it needs. Layouts: `minidumpapiset.h` (`MINIDUMP_HEADER`, `MINIDUMP_DIRECTORY`,
//! `MINIDUMP_EXCEPTION_STREAM`, `MINIDUMP_MODULE`, `MINIDUMP_MEMORY_DESCRIPTOR[64]`) and `winnt.h`'s x86 `CONTEXT`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MODULE_LIST: u32 = 4;
const MEMORY_LIST: u32 = 5;
const EXCEPTION: u32 = 6;
const MEMORY64_LIST: u32 = 9;
/// `sizeof(CONTEXT)` on x86 (with the extended registers).
const X86_CONTEXT: u32 = 0x2CC;
/// `CONTEXT.Esp` on x86.
const CTX_ESP: u64 = 0xC4;
/// `sizeof(MINIDUMP_MODULE)`.
const MODULE_SIZE: u64 = 108;

/// One loaded module: its file name (no folder), base and size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub base: u64,
    pub size: u64,
}

/// What a dump says about its exception.
#[derive(Debug, Clone, Default)]
pub struct Dump {
    /// `MINIDUMP_HEADER.TimeDateStamp` (a `time_t`).
    pub time: u32,
    /// The exception stream's code and address (None: the dump has no exception stream, e.g. a hang dump).
    pub exception: Option<(u32, u64)>,
    pub thread: u32,
    pub modules: Vec<Module>,
    /// The words at the faulting thread's stack pointer (at most 64), when the dump holds that memory.
    pub stack_words: Vec<u32>,
}

impl Dump {
    /// The module holding `addr`, if the module list has it.
    pub fn module_of(&self, addr: u64) -> Option<&Module> {
        self.modules.iter().find(|m| addr >= m.base && addr - m.base < m.size)
    }
}

struct Reader<R> {
    f: R,
    len: u64,
}

impl<R: Read + Seek> Reader<R> {
    fn bytes(&mut self, at: u64, n: usize) -> Option<Vec<u8>> {
        if at.checked_add(n as u64)? > self.len {
            return None;
        }
        self.f.seek(SeekFrom::Start(at)).ok()?;
        let mut b = vec![0u8; n];
        self.f.read_exact(&mut b).ok()?;
        Some(b)
    }

    fn u32(&mut self, at: u64) -> Option<u32> {
        let b = self.bytes(at, 4)?;
        Some(u32::from_le_bytes(b.try_into().ok()?))
    }

    fn u64(&mut self, at: u64) -> Option<u64> {
        let b = self.bytes(at, 8)?;
        Some(u64::from_le_bytes(b.try_into().ok()?))
    }

    /// A `MINIDUMP_STRING` (UTF-16, its byte length first).
    fn string(&mut self, at: u64) -> Option<String> {
        let n = self.u32(at)?;
        if n > 4096 {
            return None;
        }
        let b = self.bytes(at + 4, n as usize)?;
        let units: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
        Some(String::from_utf16_lossy(&units))
    }
}

/// Reads a minidump file. None: not a minidump (no `MDMP` signature) or a header that does not read.
pub fn read(path: &Path) -> Option<Dump> {
    let f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    parse(f, len)
}

/// Reads a minidump from any seekable source of `len` bytes.
pub fn parse<R: Read + Seek>(f: R, len: u64) -> Option<Dump> {
    let mut r = Reader { f, len };
    if r.bytes(0, 4)? != b"MDMP" {
        return None;
    }
    let streams = r.u32(8)?;
    let dir = u64::from(r.u32(12)?);
    let mut d = Dump {
        time: r.u32(20)?,
        ..Dump::default()
    };
    let mut context = None;
    let mut memory = None;
    let mut memory64 = None;
    for i in 0..u64::from(streams.min(256)) {
        let at = dir + i * 12;
        let (Some(kind), Some(size), Some(rva)) = (r.u32(at), r.u32(at + 4), r.u32(at + 8)) else {
            break;
        };
        let rva = u64::from(rva);
        match kind {
            EXCEPTION if size >= 168 => {
                d.thread = r.u32(rva).unwrap_or(0);
                if let (Some(code), Some(addr)) = (r.u32(rva + 8), r.u64(rva + 24)) {
                    d.exception = Some((code, addr));
                }
                // ThreadContext: MINIDUMP_LOCATION_DESCRIPTOR after the 152-byte MINIDUMP_EXCEPTION
                if let (Some(csize), Some(crva)) = (r.u32(rva + 160), r.u32(rva + 164)) {
                    context = Some((csize, u64::from(crva)));
                }
            }
            MODULE_LIST => {
                let n = u64::from(r.u32(rva).unwrap_or(0).min(4096));
                for m in 0..n {
                    let at = rva + 4 + m * MODULE_SIZE;
                    let (Some(base), Some(size), Some(name_rva)) = (r.u64(at), r.u32(at + 8), r.u32(at + 20)) else {
                        break;
                    };
                    let full = r.string(u64::from(name_rva)).unwrap_or_default();
                    let name = full.rsplit(['\\', '/']).next().unwrap_or_default().to_owned();
                    d.modules.push(Module {
                        name,
                        base,
                        size: u64::from(size),
                    });
                }
            }
            MEMORY_LIST => memory = Some(rva),
            MEMORY64_LIST => memory64 = Some(rva),
            _ => {}
        }
    }
    if let Some((X86_CONTEXT, crva)) = context
        && let Some(esp) = r.u32(crva + CTX_ESP)
    {
        d.stack_words = stack_at(&mut r, u64::from(esp), memory, memory64);
    }
    Some(d)
}

/// Up to 64 words at `esp` from the dump's memory lists.
fn stack_at<R: Read + Seek>(r: &mut Reader<R>, esp: u64, memory: Option<u64>, memory64: Option<u64>) -> Vec<u32> {
    let mut found = None;
    if let Some(rva) = memory {
        let n = u64::from(r.u32(rva).unwrap_or(0).min(65_536));
        for i in 0..n {
            let at = rva + 4 + i * 16;
            let (Some(start), Some(size), Some(data)) = (r.u64(at), r.u32(at + 8), r.u32(at + 12)) else {
                break;
            };
            if esp >= start && esp - start < u64::from(size) {
                found = Some((u64::from(data) + (esp - start), u64::from(size) - (esp - start)));
                break;
            }
        }
    }
    if found.is_none()
        && let Some(rva) = memory64
    {
        let n = r.u64(rva).unwrap_or(0).min(1 << 20);
        let mut data = r.u64(rva + 8).unwrap_or(0);
        for i in 0..n {
            let at = rva + 16 + i * 16;
            let (Some(start), Some(size)) = (r.u64(at), r.u64(at + 8)) else {
                break;
            };
            if esp >= start && esp - start < size {
                found = Some((data + (esp - start), size - (esp - start)));
                break;
            }
            data += size;
        }
    }
    let Some((at, avail)) = found else {
        return Vec::new();
    };
    let n = (avail / 4).min(64) as usize;
    r.bytes(at, n * 4)
        .map_or_default(|b| b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn put32(b: &mut Vec<u8>, at: usize, v: u32) {
        if b.len() < at + 4 {
            b.resize(at + 4, 0);
        }
        b.splice(at..at + 4, v.to_le_bytes());
    }

    fn put64(b: &mut Vec<u8>, at: usize, v: u64) {
        if b.len() < at + 8 {
            b.resize(at + 8, 0);
        }
        b.splice(at..at + 8, v.to_le_bytes());
    }

    /// A synthetic dump: an access violation at 0x006C4802, one module, the stack at esp 0x1000 holding two words.
    fn synthetic() -> Vec<u8> {
        let mut b = b"MDMP".to_vec();
        put32(&mut b, 4, 0xA793);
        put32(&mut b, 8, 3); // streams
        put32(&mut b, 12, 0x20); // directory
        put32(&mut b, 20, 1_765_000_000); // time
        // directory at 0x20: exception @0x100, modules @0x400, memory @0x800
        for (i, (kind, size, rva)) in [
            (EXCEPTION, 168, 0x100),
            (MODULE_LIST, 4 + 108, 0x400),
            (MEMORY_LIST, 4 + 16, 0x800),
        ]
        .into_iter()
        .enumerate()
        {
            put32(&mut b, 0x20 + i * 12, kind);
            put32(&mut b, 0x24 + i * 12, size);
            put32(&mut b, 0x28 + i * 12, rva);
        }
        put32(&mut b, 0x100, 31996); // thread
        put32(&mut b, 0x108, 0xC000_0005);
        put64(&mut b, 0x118, 0x006C_4802);
        put32(&mut b, 0x100 + 160, X86_CONTEXT);
        put32(&mut b, 0x100 + 164, 0x200);
        put32(&mut b, 0x200 + 0xB8, 0x006C_4802); // Eip
        put32(&mut b, 0x200 + CTX_ESP as usize, 0x1000);
        put32(&mut b, 0x200 + X86_CONTEXT as usize - 4, 0);
        put32(&mut b, 0x400, 1);
        put64(&mut b, 0x404, 0x0040_0000);
        put32(&mut b, 0x40C, 0x0192_0000);
        put32(&mut b, 0x418, 0x600); // name rva
        let name: Vec<u8> = "C:\\x\\OPFOREngine.exe"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        put32(&mut b, 0x600, name.len() as u32);
        b.resize(0x604, 0);
        b.extend_from_slice(&name);
        put32(&mut b, 0x800, 1);
        put64(&mut b, 0x804, 0x1000);
        put32(&mut b, 0x80C, 8);
        put32(&mut b, 0x810, 0x900);
        put32(&mut b, 0x900, 0x006C_6608);
        put32(&mut b, 0x904, 0x0061_0B7D);
        b
    }

    #[test]
    fn reads_the_exception_modules_and_stack() {
        let b = synthetic();
        let len = b.len() as u64;
        let d = parse(Cursor::new(b), len).unwrap_or_default();
        assert_eq!(d.exception, Some((0xC000_0005, 0x006C_4802)));
        assert_eq!(d.thread, 31996);
        assert_eq!(d.time, 1_765_000_000);
        assert_eq!(d.modules.first().map(|m| m.name.as_str()), Some("OPFOREngine.exe"));
        assert_eq!(d.module_of(0x006C_4802).map(|m| m.base), Some(0x0040_0000));
        assert_eq!(d.stack_words, vec![0x006C_6608, 0x0061_0B7D]);
    }

    #[test]
    fn refuses_what_is_not_a_minidump() {
        assert!(parse(Cursor::new(b"PK\x03\x04....".to_vec()), 8).is_none());
        // a truncated dump reads what it can
        let mut b = synthetic();
        b.truncate(0x40);
        let len = b.len() as u64;
        let d = parse(Cursor::new(b), len).unwrap_or_default();
        assert_eq!(d.exception, None);
    }
}
