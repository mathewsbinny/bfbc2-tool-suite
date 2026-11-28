r"""The patch-site table (spec/engine/patch_sites/*.toml; spec/engine/module.md MOD-SITE-1 - MOD-SITE-4): every address
battlefield-opfor's host (and Project OPFOR BFBC2's module) changes in BFBC2Game.exe build 795745, checked against the
executable, the private decompiled database (DC0) and the host's source. Read only.

    python spec\probes\patch_sites.py --check [--exe <file>] [--db <folder>] [--bfo <folder>]
    python spec\probes\patch_sites.py --summary
    python spec\probes\patch_sites.py --rust <out.rs>     a Rust module of the applied sites (MOD-SITE-4)

--check always checks the table itself (MOD-SITE-1: fields, values, ids, rules, declared overlaps). With the
executable (--exe, BFBC2_EXE, the OPFOR game copy, or battlefield-opfor's engine\frostbite.bin beside the suite) it
also compares every record's original bytes and every import slot (MOD-SITE-2); with DC0's index (--db,
BFBC2_DECOMP_DB, or bfbc2-decomp-private beside or above the suite) every containing-function boundary (MOD-SITE-3);
with battlefield-opfor's checkout (--bfo only: its lines move with every host edit) that each record's code
location exists and names the address (MOD-SITE-4). A missing input is reported and its checks skipped, so the quick tier runs without the game.
The table holds addresses and plain-language facts only: never decompiled code (tools/decomp/README.md).
"""
from __future__ import annotations

import argparse
import json
import os
import re
import sqlite3
import struct
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

SUITE = Path(__file__).resolve().parents[2]
TABLE = SUITE / 'spec' / 'engine' / 'patch_sites'
RULES = SUITE / 'spec' / 'rules'

IMAGE_LO, IMAGE_HI = 0x00400000, 0x01D13000
KINDS = ('detour', 'guard', 'byte_patch', 'call_redirect', 'iat', 'vtable_slot', 'data_write', 'probe', 'scanner',
         'engine_call')
# kinds that write the image: their ranges must not overlap unless both records declare it
# kinds whose address is code: DC0's function containing it is checked
CODE_KINDS = ('detour', 'guard', 'byte_patch', 'call_redirect', 'probe', 'engine_call')
WRITES = ('detour', 'guard', 'byte_patch', 'call_redirect', 'iat', 'vtable_slot', 'data_write', 'probe')
FAMILIES = ('network', 'userdata', 'era-menus', 'levelfix', 'persistence', 'input', 'ww2', 'onslaught', 'probes',
            'host-core')
STATUSES = ('applied', 'inert', 'opfor-only', 'planned', 'retired')
ERAS = ('all', 'console', 'bfbc1', 'bf1943', 'dev')
VERDICTS = ('keep', 'fix', 'move', 'replace', 'retire', 'port', 'superseded', 'not-needed', 'dev-only')
CONFIDENCE = ('high', 'medium', 'low')
ROOTS = ('data', 'engine', 'n/a', 'unknown')
DC0 = ('confirmed', 'unconfirmed', 'none')
REQUIRED = ('id', 'kind', 'family', 'status', 'era', 'purpose', 'rules', 'verdict', 'confidence', 'audited')
STR_FIELDS = ('id', 'kind', 'family', 'status', 'era', 'purpose', 'verdict', 'confidence', 'audited', 'where', 'import',
              'original', 'original_note', 'patch', 'convention', 'preserve', 'callers', 'gate', 'code', 'opfor',
              'root_cause', 'converter_fix', 'better_hook', 'needed', 'added', 'trail', 'function_name', 'dc0',
              'dc0_decompile')
LIST_FIELDS = ('rules', 'issues', 'overlaps', 'addresses', 'changed')
INT_FIELDS = ('address', 'length', 'function', 'function_size', 'holds')
BOOL_FIELDS = ('at_start', 'code_literal')
KNOWN = set(STR_FIELDS) | set(LIST_FIELDS) | set(INT_FIELDS) | set(BOOL_FIELDS)
ID = re.compile(r'^[a-z0-9]+(\.[a-z0-9_-]+)+$')
HEX = re.compile(r'^[0-9A-F]{2}( [0-9A-F]{2})*$')
AUTO_NAME = re.compile(r'\b(FUN|DAT|LAB)_[0-9a-fA-F]{6,8}\b|\bparam_\d+\b|\bundefined\d*\b')
CODE = re.compile(r'^(crates/[\w./-]+\.rs|src/[\w./-]+\.(?:cpp|h)):(\d+)(?:-(\d+))?')


@dataclass
class Report:
    problems: list[str] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)
    counts: dict[str, int] = field(default_factory=dict)

    def add(self, key: str, n: int = 1) -> None:
        self.counts[key] = self.counts.get(key, 0) + n


# ------------------------------------------------------------------------------------------------ the table

def load(folder: Path = TABLE) -> list[dict[str, Any]]:
    """Every record of every table file, with `_file` set to the file's name."""
    out: list[dict[str, Any]] = []
    for p in sorted(folder.glob('*.toml')):
        with open(p, 'rb') as f:
            data = tomllib.load(f)
        for s in data.get('site', []):
            s['_file'] = p.name
            out.append(s)
    return out


def rule_ids(rules: Path = RULES) -> set[str]:
    out: set[str] = set()
    for p in rules.rglob('*.json'):
        with open(p, encoding='utf-8') as f:
            out |= {str(r['id']) for r in json.load(f)['rules']}
    return out


def addresses(s: dict[str, Any]) -> list[int]:
    """The exe addresses a record covers: `addresses` (one record for several identical sites) or `address`."""
    if s.get('addresses'):
        return [int(a) for a in s['addresses']]
    return [int(s['address'])] if 'address' in s else []


def check_schema(sites: list[dict[str, Any]], rules: set[str], r: Report) -> None:
    """MOD-SITE-1: every record well formed, ids unique, rules defined, write ranges disjoint unless declared."""
    seen: dict[str, str] = {}
    for s in sites:
        where = f'{s.get("_file")}: {s.get("id", "?")}'
        for k in REQUIRED:
            if k not in s:
                r.problems.append(f'{where}: no {k}')
        for k, v in s.items():
            if k == '_file':
                continue
            if k not in KNOWN:
                r.problems.append(f'{where}: unknown field {k}')
            elif k in STR_FIELDS and not isinstance(v, str):
                r.problems.append(f'{where}: {k} is not a string')
            elif k in LIST_FIELDS and not isinstance(v, list):
                r.problems.append(f'{where}: {k} is not a list')
            elif k in INT_FIELDS and (not isinstance(v, int) or isinstance(v, bool)):
                r.problems.append(f'{where}: {k} is not an integer')
            elif k in BOOL_FIELDS and not isinstance(v, bool):
                r.problems.append(f'{where}: {k} is not true / false')
            if isinstance(v, str) and AUTO_NAME.search(v):
                r.problems.append(f'{where}: {k} holds a decompiler auto-name ({AUTO_NAME.search(v).group(0)})')  # type: ignore[union-attr]
        i = str(s.get('id', ''))
        if not ID.match(i):
            r.problems.append(f'{where}: id "{i}" is not <prefix>.<name> in lower case')
        if i in seen:
            r.problems.append(f'{where}: id already in {seen[i]}')
        seen[i] = str(s.get('_file'))
        for k, allowed in (('kind', KINDS), ('family', FAMILIES), ('status', STATUSES), ('era', ERAS),
                           ('verdict', VERDICTS), ('confidence', CONFIDENCE), ('root_cause', ROOTS), ('dc0', DC0)):
            if k in s and s[k] not in allowed:
                r.problems.append(f'{where}: {k} "{s[k]}" is not one of {", ".join(allowed)}')
        if 'address' not in s and 'addresses' not in s and 'where' not in s:
            r.problems.append(f'{where}: no address, addresses or where')
        for a in addresses(s):
            if s.get('kind') != 'iat' and not IMAGE_LO <= a < IMAGE_HI:
                r.problems.append(f'{where}: 0x{a:08X} is outside the image 0x{IMAGE_LO:08X} - 0x{IMAGE_HI:08X}')
        if 'original' in s:
            if not HEX.match(str(s['original'])):
                r.problems.append(f'{where}: original is not upper-case hex bytes separated by spaces')
            elif 'length' in s and len(str(s['original']).split()) != s['length']:
                r.problems.append(f'{where}: length {s["length"]} but {len(str(s["original"]).split())} original bytes')
        for rule in s.get('rules', []):
            if rule not in rules:
                r.problems.append(f'{where}: rule {rule} is defined nowhere')
        if s.get('status') in ('applied', 'inert') and not s.get('code'):
            r.problems.append(f'{where}: an {s["status"]} record needs its code location')
        if 'function' in s and 'address' in s and 'at_start' in s and s['at_start'] != (s['function'] == s['address']):
            r.problems.append(f'{where}: at_start disagrees with function / address')
        r.add(f'status {s.get("status")}')
        r.add(f'verdict {s.get("verdict")}')
    ids = set(seen)
    for s in sites:
        for o in s.get('overlaps', []):
            if o not in ids:
                r.problems.append(f'{s["_file"]}: {s["id"]}: overlaps names no record {o}')
    check_overlaps(sites, r)


def check_overlaps(sites: list[dict[str, Any]], r: Report) -> None:
    spans: list[tuple[int, int, dict[str, Any]]] = []
    for s in sites:
        if s.get('status') != 'applied' or s.get('kind') not in WRITES or s.get('kind') == 'iat':
            continue
        n = int(s.get('length') or 1)
        spans.extend((a, a + n, s) for a in addresses(s))
    spans.sort(key=lambda t: t[0])
    for i, (lo, hi, s) in enumerate(spans):
        for lo2, _hi2, s2 in spans[i + 1:]:
            if lo2 >= hi:
                break
            if s2 is s:
                continue
            if s2['id'] in s.get('overlaps', []) and s['id'] in s2.get('overlaps', []):
                r.notes.append(f'declared overlap: {s["id"]} 0x{lo:08X} and {s2["id"]} 0x{lo2:08X}')
                r.add('declared overlaps')
            else:
                r.problems.append(f'{s["id"]} (0x{lo:08X} + {hi - lo}) overlaps {s2["id"]} (0x{lo2:08X}); '
                                  'declare it in both records\' overlaps, or fix the site')


# ------------------------------------------------------------------------------------------------ the executable

class Image:
    """A PE32 file as mapped: sections and the import slots (minimal reader, no dependency)."""

    def __init__(self, data: bytes) -> None:
        self.data = data
        pe = struct.unpack_from('<I', data, 0x3C)[0]
        if data[pe:pe + 4] != b'PE\0\0':
            raise ValueError('not a PE file')
        nsec = struct.unpack_from('<H', data, pe + 6)[0]
        opt = pe + 24
        if struct.unpack_from('<H', data, opt)[0] != 0x10B:
            raise ValueError('not PE32')
        self.base = struct.unpack_from('<I', data, opt + 28)[0]
        osize = struct.unpack_from('<H', data, pe + 20)[0]
        imp_rva = struct.unpack_from('<I', data, opt + 96 + 8)[0]
        self.sections: list[tuple[int, int, int, int]] = []   # rva, virtual size, raw offset, raw size
        sec = opt + osize
        for k in range(nsec):
            o = sec + 40 * k
            vsize, rva, rsize, raw = struct.unpack_from('<IIII', data, o + 8)
            self.sections.append((rva, max(vsize, rsize), raw, rsize))
        self.imports: dict[int, str] = {}     # IAT slot VA -> 'dll!name' or 'dll!#ordinal' (dll lower case)
        if imp_rva:
            self._imports(imp_rva)

    def off(self, rva: int) -> int | None:
        for srva, size, raw, rsize in self.sections:
            if srva <= rva < srva + size:
                d = rva - srva
                return raw + d if d < rsize else None
        return None

    def read(self, va: int, n: int) -> bytes | None:
        """n bytes at va as the loader maps them (a section's tail past its raw data reads as zeros)."""
        rva = va - self.base
        for srva, size, raw, rsize in self.sections:
            if srva <= rva and rva + n <= srva + size:
                d = rva - srva
                got = self.data[raw + d:raw + min(d + n, rsize)] if d < rsize else b''
                return got + bytes(n - len(got))
        return None

    def cstr(self, rva: int) -> str:
        o = self.off(rva)
        if o is None:
            return ''
        e = self.data.index(b'\0', o)
        return self.data[o:e].decode('ascii', 'replace')

    def _imports(self, rva: int) -> None:
        o = self.off(rva)
        while o is not None:
            ilt, _ts, _fw, name, iat = struct.unpack_from('<IIIII', self.data, o)
            if not (ilt or name or iat):
                break
            dll = self.cstr(name).lower()
            look = self.off(ilt or iat)
            k = 0
            while look is not None:
                v = struct.unpack_from('<I', self.data, look + 4 * k)[0]
                if not v:
                    break
                label = f'#{v & 0xFFFF}' if v & 0x80000000 else self.cstr(v + 2)
                self.imports[self.base + iat + 4 * k] = f'{dll}!{label}'
                k += 1
            o += 20


def import_name(text: str) -> tuple[str, str] | None:
    """('ws2_32.dll', 'connect') from a record's `import` ('WS2_32!connect (by name)', 'KERNEL32.dll!CreateFileA')."""
    m = re.match(r'\s*([A-Za-z0-9_]+)(?:\.dll)?[^!]*!\s*([A-Za-z0-9_@?]+|#\d+)', text)
    if not m:
        return None
    return m.group(1).lower() + '.dll', m.group(2)


def check_exe(sites: list[dict[str, Any]], img: Image, r: Report) -> None:
    """MOD-SITE-2: every record's original bytes at each of its addresses; import slots hold what they name."""
    for s in sites:
        where = f'{s["_file"]}: {s["id"]}'
        if s.get('kind') == 'iat':
            want = import_name(str(s.get('import', '')))
            if 'address' in s and want:
                got = img.imports.get(int(s['address']))
                if got is None:
                    r.problems.append(f'{where}: 0x{s["address"]:08X} is no import slot of the exe')
                elif got.split('!')[0] != want[0] or (not got.split('!')[1].startswith('#') and got.split('!')[1] != want[1]):
                    r.problems.append(f'{where}: slot 0x{s["address"]:08X} imports {got}, the record says {want[0]}!{want[1]}')
                else:
                    r.add('import slots checked')
            elif want and s.get('where') == 'not imported':
                hit = [va for va, n in img.imports.items() if n.lower() == f'{want[0]}!{want[1]}'.lower()]
                if hit:
                    r.problems.append(f'{where}: says not imported, but slot 0x{hit[0]:08X} imports it')
                else:
                    r.add('absent imports checked')
            continue
        if s.get('kind') == 'vtable_slot' and 'holds' in s and 'address' in s:
            got_b = img.read(int(s['address']), 4)
            held = struct.unpack('<I', got_b)[0] if got_b else None
            if held != s['holds']:
                r.problems.append(f'{where}: slot 0x{s["address"]:08X} holds {held and hex(held)}, the record says 0x{s["holds"]:08X}')
            else:
                r.add('slots checked')
        if 'original' not in s:
            continue
        want_b = bytes.fromhex(str(s['original']))
        for a in addresses(s):
            got_b = img.read(a, len(want_b))
            if got_b != want_b:
                r.problems.append(f'{where}: 0x{a:08X} holds {got_b.hex(" ").upper() if got_b else "nothing"}, '
                                  f'the record says {s["original"]}')
            else:
                r.add('original bytes matched')


# ------------------------------------------------------------------------------------------------ DC0

def check_dc0(sites: list[dict[str, Any]], con: sqlite3.Connection, r: Report) -> None:
    """MOD-SITE-3: each record's containing function is DC0's (start, size, confirmed), or DC0 has none."""
    for s in sites:
        if 'address' not in s or s.get('kind') not in CODE_KINDS:
            continue
        where = f'{s["_file"]}: {s["id"]}'
        a = int(s['address'])
        row = con.execute('SELECT addr, "end", size, confirmed FROM functions WHERE addr <= ? ORDER BY addr DESC LIMIT 1',
                          (a,)).fetchone()
        inside = row if row and row[1] >= a else None
        if 'function' in s:
            if inside is None:
                r.problems.append(f'{where}: DC0 has no function containing 0x{a:08X} (record: 0x{s["function"]:08X})')
            elif inside[0] != s['function']:
                r.problems.append(f'{where}: DC0\'s function is 0x{inside[0]:08X}, the record says 0x{s["function"]:08X}')
            else:
                if 'function_size' in s and inside[2] != s['function_size']:
                    r.problems.append(f'{where}: DC0\'s size is {inside[2]}, the record says {s["function_size"]}')
                if s.get('dc0') in ('confirmed', 'unconfirmed') and bool(inside[3]) != (s['dc0'] == 'confirmed'):
                    r.problems.append(f'{where}: DC0 has it {"confirmed" if inside[3] else "unconfirmed"}, the record says {s["dc0"]}')
                r.add('functions matched')
                if not inside[3]:
                    r.notes.append(f'{s["id"]}: in a function DC0 does not confirm (0x{inside[0]:08X})')
        elif s.get('dc0') == 'none':
            if inside is not None:
                r.problems.append(f'{where}: says DC0 has no function, but 0x{inside[0]:08X} contains 0x{a:08X}')
            else:
                r.add('outside DC0 functions')
                r.notes.append(f'{s["id"]}: 0x{a:08X} is in no DC0 function')


# ------------------------------------------------------------------------------------------------ the host's source

def literal_forms(a: int) -> list[str]:
    h = f'{a:08X}'
    return [f'0x{h}', f'0x{h[:4]}_{h[4:]}', f'0x{a:X}', f'0x{h.lstrip("0")}']


def check_bfo(sites: list[dict[str, Any]], bfo: Path, r: Report) -> None:
    """MOD-SITE-4: each applied record's code location exists in battlefield-opfor and that file names the address."""
    cache: dict[Path, list[str]] = {}
    for s in sites:
        if s.get('status') not in ('applied', 'inert') or not str(s.get('code', '')).startswith('crates/'):
            continue
        where = f'{s["_file"]}: {s["id"]}'
        m = CODE.match(str(s['code']))
        if not m:
            r.problems.append(f'{where}: code "{s["code"]}" is not crates/<path>.rs:<line>')
            continue
        p = bfo / m.group(1)
        if p not in cache:
            cache[p] = p.read_text(encoding='utf-8').splitlines() if p.is_file() else []
        lines = cache[p]
        if not lines:
            r.problems.append(f'{where}: {m.group(1)} is not in {bfo.name}')
            continue
        if int(m.group(3) or m.group(2)) > len(lines):
            r.problems.append(f'{where}: {m.group(1)} has no line {m.group(3) or m.group(2)}')
            continue
        r.add('code locations found')
        if s.get('code_literal') is False or s.get('kind') in ('iat',) or 'address' not in s:
            continue
        text = '\n'.join(lines).upper()
        if any(f.upper() in text for a in addresses(s) for f in literal_forms(a)):
            r.add('addresses named in the code')
        else:
            r.problems.append(f'{where}: {m.group(1)} never names 0x{s["address"]:08X} (set code_literal = false '
                              'when the address is computed)')


# ------------------------------------------------------------------------------------------------ the Rust module

def rust_module(sites: list[dict[str, Any]]) -> str:
    """MOD-SITE-4: the applied exe sites as a Rust table the host checks against its own constants (plan, HK1)."""
    out = ['//! Generated by the BFBC2 tool suite: python spec/probes/patch_sites.py --rust (do not edit).',
           '//! The patch-site table (spec/engine/patch_sites/*.toml): every applied exe site with its original bytes.',
           '', '#[derive(Debug, Clone, Copy)]', 'pub struct Site {', '    pub id: &\'static str,',
           '    pub address: usize,', '    pub original: &\'static [u8],', '    pub function: usize,', '}', '',
           'pub const SITES: &[Site] = &[']
    for s in sorted(sites, key=lambda s: (addresses(s) or [0])[0]):
        if s.get('status') != 'applied' or 'original' not in s:
            continue
        bs = ', '.join(f'0x{b}' for b in str(s['original']).split())
        for a in addresses(s):
            out.append(f'    Site {{ id: "{s["id"]}", address: 0x{a:08X}, original: &[{bs}], '
                       f'function: 0x{int(s.get("function", 0)):08X} }},')
    out.append('];')
    # round HK1c: the applied exe sites whose bytes are only described (`original_note`), so the host's test knows
    # every address it may patch even where it cannot compare bytes
    out += ['', '/// Applied exe sites with no `original` bytes in the table (their bytes are described in words).',
            'pub const OTHER_APPLIED: &[(&str, usize)] = &[']
    for s in sorted(sites, key=lambda s: (addresses(s) or [0])[0]):
        if s.get('status') != 'applied' or 'original' in s or s.get('kind') == 'iat':
            continue
        for a in addresses(s):
            out.append(f'    ("{s["id"]}", 0x{a:08X}),')
    out.append('];')
    return '\n'.join(out) + '\n'


# ------------------------------------------------------------------------------------------------ inputs

def find_exe(given: str) -> Path | None:
    for c in (given, os.environ.get('BFBC2_EXE', '')):
        if c:
            return Path(c) if Path(c).is_file() else None
    try:
        sys.path.insert(0, str(SUITE / 'core'))
        from bfbc2core import paths
        g = paths.find_game_exe()
        if g:
            return Path(g)
    except Exception:  # noqa: BLE001 - no OPFOR checkout: try the next place
        pass
    for up in SUITE.parents:
        p = up / 'battlefield-opfor' / 'engine' / 'frostbite.bin'
        if p.is_file():
            return p
    return None


def find_db(given: str) -> Path | None:
    for c in (given, os.environ.get('BFBC2_DECOMP_DB', '')):
        if c:
            p = Path(c) / 'index' / 'decomp.sqlite'
            return p if p.is_file() else None
    for up in SUITE.parents:
        p = up / 'bfbc2-decomp-private' / 'index' / 'decomp.sqlite'
        if p.is_file():
            return p
    return None


def find_bfo(given: str) -> Path | None:
    """Only the checkout given: its line numbers move with every host edit, so the suite's tiers never pick it up."""
    return Path(given) if given and Path(given).is_dir() else None


def run_checks(sites: list[dict[str, Any]], exe: Path | None, db: Path | None, bfo: Path | None) -> Report:
    r = Report()
    check_schema(sites, rule_ids(), r)
    if exe:
        check_exe(sites, Image(exe.read_bytes()), r)
    else:
        r.notes.append('no executable found: bytes and import slots not checked (--exe)')
    if db:
        con = sqlite3.connect(f'file:{db.as_posix()}?mode=ro', uri=True)
        try:
            check_dc0(sites, con, r)
        finally:
            con.close()
    else:
        r.notes.append('no DC0 index found: function boundaries not checked (--db)')
    if bfo:
        check_bfo(sites, bfo, r)
    else:
        r.notes.append('no battlefield-opfor checkout found: code locations not checked (--bfo)')
    return r


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0], formatter_class=argparse.RawDescriptionHelpFormatter,
                                 epilog=__doc__)
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument('--check', action='store_true')
    g.add_argument('--summary', action='store_true')
    g.add_argument('--rust', default='')
    ap.add_argument('--exe', default='')
    ap.add_argument('--db', default='')
    ap.add_argument('--bfo', default='')
    ap.add_argument('--verbose', action='store_true', help='print the notes too')
    a = ap.parse_args(argv)
    if hasattr(sys.stdout, 'reconfigure'):
        sys.stdout.reconfigure(encoding='utf-8', errors='replace')
    sites = load()
    if a.rust:
        Path(a.rust).write_text(rust_module(sites), encoding='utf-8', newline='\n')
        print(f'ok   {a.rust}: {sum(len(addresses(s)) for s in sites if s.get("status") == "applied" and "original" in s)} sites')
        return 0
    if a.summary:
        from collections import Counter
        for k in ('status', 'family', 'kind', 'verdict', 'era', 'root_cause'):
            c = Counter(str(s.get(k, '-')) for s in sites)
            print(f'{k}: ' + ', '.join(f'{v} {n}' for n, v in c.most_common()))
        print(f'{len(sites)} records, {sum(len(addresses(s)) for s in sites)} addresses')
        return 0
    exe = find_exe(a.exe)
    db = find_db(a.db)
    bfo = find_bfo(a.bfo)
    r = run_checks(sites, exe, db, bfo)
    for n in r.notes if a.verbose else [n for n in r.notes if n.startswith('no ')]:
        print(f'note {n}')
    if r.problems:
        print('\n'.join(r.problems))
        print(f'FAIL {len(r.problems)} problem(s) in the patch-site table')
        return 1
    print(f'ok   {len(sites)} records: ' + ', '.join(f'{v} {k}' for k, v in sorted(r.counts.items())))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
