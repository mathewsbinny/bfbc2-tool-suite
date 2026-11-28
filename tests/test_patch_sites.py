r"""The patch-site table's probe (spec/probes/patch_sites.py, round HK0) on synthetic input, and the real table's own
checks (MOD-SITE-1). No game, no private database: a made-up PE32 image, a made-up DC0 index and a made-up
battlefield-opfor source tree.

  python tests\test_patch_sites.py
"""
from __future__ import annotations

import importlib.util
import sqlite3
import struct
import sys
import tempfile
from pathlib import Path
from types import ModuleType
from typing import Any

SUITE = Path(__file__).resolve().parents[1]


def probe() -> ModuleType:
    spec = importlib.util.spec_from_file_location('spec_probe_patch_sites', SUITE / 'spec' / 'probes' / 'patch_sites.py')
    assert spec is not None and spec.loader is not None
    m = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = m
    spec.loader.exec_module(m)
    return m


ps = probe()
BASE = 0x400000
TEXT_RVA = 0x1000      # .text: 0x401000, 0x200 raw bytes, 0x400 mapped (the tail reads as zeros)
IDATA_RVA = 0x2000     # .idata: one import descriptor, ws2_32.dll: connect by name, #23 by ordinal


def image() -> bytes:
    """A two-section PE32 image: code bytes at 0x401000 and 0x401010, a vtable slot at 0x401020, two import slots."""
    e_lfanew = 0x40
    opt_size = 0xE0
    sec_tab = e_lfanew + 24 + opt_size
    text_raw, idata_raw = 0x200, 0x400
    data = bytearray(0x600)
    struct.pack_into('<2sH', data, 0, b'MZ', 0)
    struct.pack_into('<I', data, 0x3C, e_lfanew)
    data[e_lfanew:e_lfanew + 4] = b'PE\0\0'
    struct.pack_into('<HHIIIHH', data, e_lfanew + 4, 0x14C, 2, 0, 0, 0, opt_size, 0x102)
    opt = e_lfanew + 24
    struct.pack_into('<H', data, opt, 0x10B)
    struct.pack_into('<I', data, opt + 28, BASE)
    struct.pack_into('<II', data, opt + 104, IDATA_RVA, 40)
    struct.pack_into('<8sIIII', data, sec_tab, b'.text', 0x400, TEXT_RVA, 0x200, text_raw)
    struct.pack_into('<8sIIII', data, sec_tab + 40, b'.idata', 0x200, IDATA_RVA, 0x200, idata_raw)
    data[text_raw:text_raw + 6] = bytes.fromhex('83EC24C60424')               # 0x401000
    data[text_raw + 0x10:text_raw + 0x14] = bytes.fromhex('83F80473')         # 0x401010
    struct.pack_into('<I', data, text_raw + 0x20, 0x401000)                   # 0x401020: a slot holding 0x401000
    # .idata: descriptor at 0x2000 (ILT 0x2040, name 0x2080, IAT 0x2060), then a null descriptor
    struct.pack_into('<IIIII', data, idata_raw, IDATA_RVA + 0x40, 0, 0, IDATA_RVA + 0x80, IDATA_RVA + 0x60)
    for base in (0x40, 0x60):
        struct.pack_into('<II', data, idata_raw + base, IDATA_RVA + 0xA0, 0x80000000 | 23)
    data[idata_raw + 0x80:idata_raw + 0x8B] = b'WS2_32.dll\0'
    data[idata_raw + 0xA2:idata_raw + 0xAA] = b'connect\0'
    return bytes(data)


def rec(**kw: Any) -> dict[str, Any]:
    r: dict[str, Any] = {'id': 'lf.test.a', 'kind': 'guard', 'family': 'levelfix', 'status': 'applied', 'era': 'all',
                         'purpose': 'a test site', 'rules': [], 'verdict': 'keep', 'confidence': 'high',
                         'audited': '2026-11-27 HK0', 'code': 'crates/opfor-host/src/a.rs:1', '_file': 't.toml',
                         'address': 0x401000, 'length': 6, 'original': '83 EC 24 C6 04 24'}
    r.update(kw)
    return {k: v for k, v in r.items() if v is not None}


def schema(sites: list[dict[str, Any]], rules: set[str] | None = None) -> list[str]:
    r = ps.Report()
    ps.check_schema(sites, rules or set(), r)
    return r.problems


# spec: MOD-SITE-1
def test_real_table() -> None:
    sites = ps.load()
    assert len(sites) > 400, len(sites)
    problems = schema(sites, ps.rule_ids())
    assert not problems, problems[:10]


# spec: MOD-SITE-1
def test_schema() -> None:
    assert not schema([rec()])
    assert any('id already' in p for p in schema([rec(), rec()]))
    assert any('kind "hook"' in p for p in schema([rec(kind='hook')]))
    assert any('upper-case hex' in p for p in schema([rec(original='83 ec')]))
    assert any('length 5' in p for p in schema([rec(length=5)]))
    assert any('defined nowhere' in p for p in schema([rec(rules=['NOPE-X-1'])]))
    assert not schema([rec(rules=['MOD-FIX-1'])], {'MOD-FIX-1'})
    assert any('auto-name' in p for p in schema([rec(purpose='calls FUN_00401000')]))
    assert any('outside the image' in p for p in schema([rec(address=0x100)]))
    assert any('code location' in p for p in schema([rec(code=None)]))
    assert any('no address' in p for p in schema([rec(address=None, original=None, length=None)]))
    assert any('unknown field' in p for p in schema([rec(colour='red')]))


# spec: MOD-SITE-1
def test_overlaps() -> None:
    a = rec(id='lf.test.a')
    b = rec(id='lf.test.b', address=0x401004, length=2, original='24 00')
    assert any('overlaps lf.test.b' in p for p in schema([a, b]))
    a['overlaps'], b['overlaps'] = ['lf.test.b'], ['lf.test.a']
    r = ps.Report()
    ps.check_schema([a, b], set(), r)
    assert not r.problems and r.counts.get('declared overlaps') == 1, (r.problems, r.counts)
    c = rec(id='lf.test.c', address=0x401006, length=2, original='00 00')       # adjacent, not overlapping
    assert not schema([rec(), c])
    assert not schema([rec(), rec(id='lf.test.d', status='opfor-only')])        # only applied sites can clash


# spec: MOD-SITE-2
def test_exe() -> None:
    img = ps.Image(image())
    assert img.read(0x401000, 2) == b'\x83\xec' and img.read(0x401300, 4) == bytes(4)   # mapped tail: zeros
    assert img.imports == {0x402060: 'ws2_32.dll!connect', 0x402064: 'ws2_32.dll!#23'}, img.imports
    r = ps.Report()
    sites = [rec(),
             rec(id='lf.test.many', addresses=[0x401010, 0x401010], address=None, length=4, original='83 F8 04 73'),
             rec(id='lf.test.bad', address=0x401010, length=4, original='83 F8 00 73'),
             rec(id='net.test.ok', kind='iat', address=0x402060, original=None, length=4, **{'import': 'WS2_32!connect'}),
             rec(id='net.test.ord', kind='iat', address=0x402064, original=None, length=4, **{'import': 'ws2_32!socket'}),
             rec(id='net.test.wrong', kind='iat', address=0x402060, original=None, length=4, **{'import': 'ws2_32!bind'}),
             rec(id='net.test.absent', kind='iat', address=None, original=None, length=None, where='not imported',
                 **{'import': 'ws2_32!bind'}),
             rec(id='net.test.present', kind='iat', address=None, original=None, length=None, where='not imported',
                 **{'import': 'ws2_32!connect'}),
             rec(id='era.test.slot', kind='vtable_slot', address=0x401020, original=None, length=4, holds=0x401000),
             rec(id='era.test.slot2', kind='vtable_slot', address=0x401020, original=None, length=4, holds=0x401004)]
    ps.check_exe(sites, img, r)
    bad = sorted(p.split(': ')[1] for p in r.problems)
    assert bad == ['era.test.slot2', 'lf.test.bad', 'net.test.present', 'net.test.wrong'], r.problems
    assert r.counts['original bytes matched'] == 3 and r.counts['import slots checked'] == 2, r.counts
    assert r.counts['slots checked'] == 1 and r.counts['absent imports checked'] == 1, r.counts


# spec: MOD-SITE-3
def test_dc0() -> None:
    con = sqlite3.connect(':memory:')
    con.execute('CREATE TABLE functions(addr INTEGER, "end" INTEGER, size INTEGER, confirmed INTEGER)')
    con.executemany('INSERT INTO functions VALUES (?, ?, ?, ?)', [(0x401000, 0x40100F, 16, 1), (0x401100, 0x4011FF, 256, 0)])
    sites = [rec(function=0x401000, function_size=16, at_start=True, dc0='confirmed'),
             rec(id='lf.test.size', function=0x401000, function_size=15, at_start=True),
             rec(id='lf.test.start', address=0x401004, length=2, original='24 00', function=0x401002, at_start=False),
             rec(id='lf.test.unconf', address=0x401100, function=0x401100, dc0='confirmed'),
             rec(id='lf.test.none', address=0x401050, dc0='none'),
             rec(id='lf.test.notnone', address=0x401008, dc0='none'),
             rec(id='lf.test.gap', address=0x401050, function=0x401000),
             rec(id='era.test.slot', kind='vtable_slot', address=0x401050)]
    r = ps.Report()
    ps.check_dc0(sites, con, r)
    bad = sorted(p.split(': ')[1] for p in r.problems)
    assert bad == ['lf.test.gap', 'lf.test.notnone', 'lf.test.size', 'lf.test.start', 'lf.test.unconf'], r.problems
    assert r.counts == {'functions matched': 3, 'outside DC0 functions': 1}, r.counts


# spec: MOD-SITE-4
def test_bfo() -> None:
    with tempfile.TemporaryDirectory() as t:
        src = Path(t) / 'crates' / 'opfor-host' / 'src'
        src.mkdir(parents=True)
        (src / 'a.rs').write_text('const VO_WALK: usize = 0x0040_1000;\nconst X: usize = 0x401010;\n', encoding='utf-8')
        sites = [rec(), rec(id='lf.test.b', address=0x401010, length=4, original='83 F8 04 73'),
                 rec(id='lf.test.c', address=0x401020, length=4, original='00 00 40 00'),
                 rec(id='lf.test.d', address=0x401020, length=4, original='00 00 40 00', code_literal=False),
                 rec(id='lf.test.e', code='crates/opfor-host/src/a.rs:9'),
                 rec(id='lf.test.f', code='crates/opfor-host/src/missing.rs:1')]
        r = ps.Report()
        ps.check_bfo(sites, Path(t), r)
        bad = sorted(p.split(': ')[1] for p in r.problems)
        assert bad == ['lf.test.c', 'lf.test.e', 'lf.test.f'], r.problems
        assert r.counts['addresses named in the code'] == 2, r.counts


# spec: MOD-SITE-4
def test_rust_module() -> None:
    out = ps.rust_module([rec(function=0x401000), rec(id='lf.test.x', status='opfor-only'),
                          rec(id='lf.test.m', addresses=[0x401010, 0x401014], address=None, length=4, original='83 F8 04 73')])
    assert 'Site { id: "lf.test.a", address: 0x00401000, original: &[0x83, 0xEC, 0x24, 0xC6, 0x04, 0x24], ' \
           'function: 0x00401000 },' in out, out
    assert out.count('lf.test.m') == 2 and 'lf.test.x' not in out, out
    # HK1c: an applied site described only in words is listed by address
    out2 = ps.rust_module([rec(id='lf.test.n', original=None, original_note='push imm at +18')])
    assert '("lf.test.n", 0x00401000),' in out2 and 'Site { id: "lf.test.n"' not in out2, out2


def main() -> int:
    failed = 0
    for t in (test_real_table, test_schema, test_overlaps, test_exe, test_dc0, test_bfo, test_rust_module):
        try:
            t()
            print(f'ok   {t.__name__}')
        except AssertionError as e:
            failed += 1
            print(f'FAIL {t.__name__}: {e}')
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
