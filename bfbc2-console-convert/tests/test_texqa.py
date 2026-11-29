r"""texqa.py, the converted-texture QA (quick tier: synthetic textures, no game data).

- decoding: a DXT1 / DXT5 / BC3 normal-map (19 / 20) texture texwrite writes decodes back to its picture; DXT1's 1-bit alpha, DXT3's
  explicit alpha, L8 with DICE's padded rows, BGRA8 and RGBA16F (NaN found);
- the Xbox side: a PC texture tiled into the console's layout (the test's own encoder, checked against
  texture.convert) decodes to exactly the PC texture's levels, a packed mip tail included;
- the checks: a texture equal to its source passes with no error; flipped, mirrored, channel-swapped, all black, a
  level that is not its parent's mip, a normal map with the sRGB bit, a normal map's x / y swapped against DICE's copy - each
  flagged, with its cause; DICE's copy twice the size with flags bit 1 is reported as DICE's known difference; a grime
  repaint (.orig beside it) is intentional;
- inputs: loose textures recognised by their header, unpacked bundles by their manifest (on-demand wrapped entries
  unwrapped), .orig picked up; the cache: a second run analyses nothing;
- the baseline: a new error flag and a PSNR drop are regressions, an unchanged run is not;
- DICE's copies (round QW2): from a stand-in game copy with an install ledger, a held bundle read as the ledger's
  original, an added one left out, a backup suffix used only where no owner holds the bundle.

  python test_texqa.py
"""
import json
import os
import struct
import sys
import tempfile

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
_ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
if _ROOT not in sys.path:
    sys.path.insert(0, _ROOT)
import suite_paths  # noqa: E402

suite_paths.use('console-convert', 'model-tools', 'core')
import texqa  # noqa: E402
import texture  # noqa: E402
import texwrite  # noqa: E402

FAILED: list[str] = []


def check(ok: bool, what: str) -> None:
    print(f'{"ok  " if ok else "FAIL"} {what}', flush=True)
    if not ok:
        FAILED.append(what)


def picture(w: int = 64, h: int = 64, seed: int = 1) -> np.ndarray:
    """A smooth colour picture with a feature in one corner (so flips and swaps show)."""
    y, x = np.mgrid[0:h, 0:w]
    rng = np.random.default_rng(seed)
    img = np.stack([x * 255 // max(w - 1, 1), y * 255 // max(h - 1, 1), (x + y) * 127 // max(w + h - 2, 1)], -1)
    img[: h // 4, : w // 4] = [250, 30, 30]
    img = img + rng.integers(0, 6, img.shape)
    return np.clip(img, 0, 255).astype(np.uint8)


def to_xbox(pc: bytes) -> bytes:
    """A PC ITexture (2D) tiled into the console's XenonTexture layout: texture.layout's storage, texture.tiled's
    block order, 16-bit words swapped, a big-endian header with the layout's size."""
    ver, typ, fmt, flags, w, h, depth, mips = struct.unpack_from('<8I', pc, 0)
    bpb, edge, _ = texture.FORMATS[fmt]
    log_bpp = {1: 0, 2: 1, 8: 3, 16: 4}[bpb]
    where, size = texture.layout(w, h, mips, fmt, 1)
    data = bytearray(size)
    for s, m, lw, lh, lev in texture.levels(pc):
        start, pitch, ox, oy = where[s][m]
        lbw, lbh = max((lw + edge - 1) // edge, 1), max((lh + edge - 1) // edge, 1)
        for y in range(lbh):
            for x in range(lbw):
                dst = start + texture.tiled(x + ox, y + oy, pitch, log_bpp) * bpb
                data[dst:dst + bpb] = lev[(y * lbw + x) * bpb:(y * lbw + x + 1) * bpb]
    if bpb > 1:
        data[0::2], data[1::2] = data[1::2], data[0::2]
    return struct.pack('>8I', ver, typ, fmt, flags, w, h, depth, mips) + struct.pack('>15I', size, *[0] * 14) + bytes(data)


def normal_bc3(img2: np.ndarray, flags: int = 0) -> bytes:
    """A normal map of format 20 as the game creates it (BC3: x in alpha, y in the colour block's green; round NRM-BC3)
    from a two-channel picture: the DXT5 encoder's file with its format code changed."""
    rgba = np.zeros(img2.shape[:2] + (4,), np.uint8)
    rgba[..., 1] = img2[..., 1]
    rgba[..., 3] = img2[..., 0]
    pc = bytearray(texwrite.texture(rgba, 'dxt5'))
    pc[8:12] = struct.pack('<I', 20)
    pc[12:16] = struct.pack('<I', flags)
    return bytes(pc)


def errors_of(row: dict) -> set[str]:
    return {f['code'] for f in row['flags'] if f['severity'] == texqa.ERROR}


def test_decode() -> None:
    img = picture()
    t = texqa.read_pc(texwrite.texture(img))
    a0 = t.level(0)
    check(a0 is not None and texqa.psnr(a0[..., :3].astype(float), img.astype(float)) > 30 and t.mips == 7,
          'DXT1 decodes to its picture, every level present')
    rgba = np.concatenate([img, np.tile(np.arange(64, dtype=np.uint8)[None, :, None] * 4, (64, 1, 1))], 2)
    t5 = texqa.read_pc(texwrite.texture(rgba, 'dxt5', mips=False))
    a5 = t5.level(0)
    check(a5 is not None and np.abs(a5[..., 3].astype(int) - rgba[..., 3]).max() <= 6, 'DXT5 alpha decodes')
    # DXT1 1-bit alpha: colour 0 <= colour 1, index 3 transparent
    blk = bytes([0, 0, 255, 255]) + bytes([0xFF] * 4)
    lv, _ = texqa.decode_level(blk, 4, 4, 0)
    check(int(lv[..., 3].max()) == 0, "DXT1's three-colour mode index 3 is transparent")
    # DXT3 explicit alpha
    blk3 = bytes([0x10, 0x32, 0x54, 0x76, 0x98, 0xBA, 0xDC, 0xFE]) + bytes([0xFF, 0xFF, 0, 0, 0, 0, 0, 0])
    lv3, _ = texqa.decode_level(blk3, 4, 4, 1)
    check(lv3[..., 3].ravel().tolist() == [k * 17 for k in range(16)], 'DXT3 explicit alpha (4 bits, x 17)')
    # L8 rows padded to 4 bytes (a 2 x 2 level is 8 bytes)
    lv8, _ = texqa.decode_level(bytes([1, 2, 0, 0, 3, 4, 0, 0]), 2, 2, 10)
    check(lv8[..., 0].tolist() == [[1, 2], [3, 4]], "L8's padded rows")
    lvb, _ = texqa.decode_level(bytes([10, 20, 30, 40]), 1, 1, 9)
    check(lvb[0, 0].tolist() == [30, 20, 10, 40], 'BGRA8 read as RGBA')
    # formats 19 / 20 are BC3 as the game makes them: x from alpha as red, y from the colour block's green (NRM-BC3)
    yy, xx = np.mgrid[0:16, 0:16]
    two = np.stack([xx * 16, yy * 16], -1).astype(np.uint8)
    for fmt in (19, 20):
        pc = bytearray(normal_bc3(two))
        pc[8:12] = struct.pack('<I', fmt)
        got = texqa.read_pc(bytes(pc)).level(0)
        check(np.abs(got[..., 0].astype(int) - two[..., 0]).max() <= 4 and
              np.abs(got[..., 1].astype(int) - two[..., 1]).max() <= 6, f'format {fmt}: x from alpha, y from green')
    half = np.array([[0.5, float('nan'), 1.0, 1.0]], '<f2').tobytes()
    lvh, f = texqa.decode_level(half, 1, 1, 13)
    t13 = texqa.Tex(13, 0, 0, 1, 1, 1, [(0, 0, lvh)], [f] if f is not None else [])
    check(any(c.startswith('degenerate: NaN') for c, _ in texqa.degenerate(t13)), 'RGBA16F: a NaN found')


def test_xbox() -> None:
    for w, h, kind in ((64, 64, 'color'), (256, 64, 'color'), (32, 32, 'dxt5'), (8, 8, 'color')):
        img = picture(w, h)
        pc = texwrite.texture(np.concatenate([img, np.full((h, w, 1), 200, np.uint8)], 2) if kind == 'dxt5' else img, kind)
        xb = to_xbox(pc)
        check(texture.convert(xb) == pc, f'{w} x {h} {kind}: the test encoder is texture.convert\'s inverse')
        a, b = texqa.read_xbox(xb), texqa.read_pc(pc)
        same = len(a.levels) == len(b.levels) and all(np.array_equal(x[2], y[2]) for x, y in zip(a.levels, b.levels))
        check(same, f'{w} x {h} {kind}: the Xbox copy decodes to the PC levels exactly ({len(a.levels)} levels)')


def test_checks() -> None:
    img = picture()
    pc = texwrite.texture(img)
    xb = to_xbox(pc)
    row = texqa.analyse('objects/x/x_d.res', pc, xb)
    check(not errors_of(row) and row['identical_source'] and row['psnr_source'] == float('inf'),
          f'equal to its source: no error, identical ({errors_of(row)})')
    row = texqa.analyse('objects/x/x_d.res', texwrite.texture(img[::-1].copy()), xb)
    check('orientation' in errors_of(row) and any('flipped vertically' in f['detail'] for f in row['flags']),
          'flipped vertically: an orientation error')
    row = texqa.analyse('objects/x/x_d.res', texwrite.texture(img[:, ::-1].copy()), xb)
    check('orientation' in errors_of(row) and any('mirrored' in f['detail'] for f in row['flags']), 'mirrored')
    row = texqa.analyse('objects/x/x_d.res', texwrite.texture(img[..., ::-1].copy()), xb)
    check('swizzle' in errors_of(row), 'red and blue swapped: a swizzle error')
    black = texwrite.texture(np.zeros_like(img))
    row = texqa.analyse('objects/x/x_d.res', black, xb)
    f = [x for x in row['flags'] if x['code'] == 'degenerate: all black']
    check(bool(f) and f[0]['cause'] == 'converter', 'all black (the source is not): degenerate, the converter')
    row = texqa.analyse('objects/x/x_d.res', black, to_xbox(black))
    f = [x for x in row['flags'] if x['code'] == 'degenerate: all black']
    check(bool(f) and f[0]['cause'] == 'source', 'all black like its source: the source')
    # a level that is not its parent's mip
    lv = texture.levels(pc)
    noise = texwrite.dxt1(np.random.default_rng(3).integers(0, 255, (32, 32, 3)).astype(np.uint8))
    broken = pc[:texqa.HEADER] + lv[0][4] + noise + b''.join(x[4] for x in lv[2:])
    row = texqa.analyse('objects/x/x_d.res', broken, xb)
    check('mips: level not its parent' in errors_of(row), 'level 1 replaced by noise: the mip chain error')
    # aspect
    row = texqa.analyse('objects/x/x_d.res', texwrite.texture(picture(64, 32)), xb)
    check('aspect' in errors_of(row), 'another aspect than the source')
    # normal map with the sRGB bit
    nrm = bytearray(texwrite.texture(np.full((16, 16, 3), [128, 128, 255], np.uint8), 'normal'))
    nrm[12:16] = struct.pack('<I', 1)
    row = texqa.analyse('objects/x/x_nm.res', bytes(nrm))
    check('srgb: normal map with the sRGB bit' in errors_of(row), 'a normal map with the sRGB bit')
    # a DXT1 normal map with z in red
    bad = texwrite.texture(np.full((16, 16, 3), [255, 128, 128], np.uint8), 'normal')
    row = texqa.analyse('objects/x/x_nm.res', bad)
    check('normal: z not in blue' in errors_of(row), 'a DXT1 normal map with z in red')
    # a normal map: swapped channels against DICE's copy
    y, x = np.mgrid[0:64, 0:64]
    two = np.stack([128 + (x - 32) * 2, 128 + (y - 32) // 2], -1).clip(0, 255)
    ours = normal_bc3(two)
    row = texqa.analyse('objects/x/x_nm.res', ours, dice_res=normal_bc3(two[..., ::-1].copy()))
    check('swizzle vs DICE' in errors_of(row), "normal x / y swapped against DICE's copy")
    row = texqa.analyse('levels/wake/emittertexturenormals.res', ours)
    check('normal' not in row, 'a merged emitter atlas (a composite): no normal-map statistics')
    row = texqa.analyse('objects/x/x_nm.res', ours, dice_res=ours)
    check(row['dice'].get('identical') and not errors_of(row), "a normal map equal to DICE's copy")
    stock = texwrite.texture(img[::-1].copy())
    row = texqa.analyse('objects/x/x_d.res', stock, xb, dice_res=stock)
    check(not errors_of(row) and any(f['code'] == 'stock copy: orientation' and f['cause'] == 'dice' for f in row['flags']),
          "DICE's own copy unlike the console source: DICE's difference, no error")
    # DICE's copy twice the size with flags bit 1
    big = bytearray(texwrite.texture(picture(128, 128)))
    big[12:16] = struct.pack('<I', 3)
    row = texqa.analyse('objects/x/x_d.res', pc, xb, bytes(big))
    known = [x for x in row['flags'] if x['code'] == 'dice: known difference']
    check(bool(known) and 'flags bit 1' in known[0]['detail'] and known[0]['cause'] == 'dice',
          "DICE's copy twice the size with flags bit 1: DICE's known difference")
    # a grime repaint: .orig equals the source
    dirty = texwrite.texture(np.clip(img.astype(int) - np.random.default_rng(5).integers(0, 60, img.shape), 0, 255).astype(np.uint8))
    row = texqa.analyse('objects/x/x_d.res', dirty, xb, orig_res=pc)
    check(any(f['code'] == 'repaint (grime.py)' and f['cause'] == 'intentional' for f in row['flags'])
          and not errors_of(row), 'a grime repaint (.orig = the source): intentional, no error')


def test_inputs_cache_baseline() -> None:
    img = picture()
    pc = texwrite.texture(img)
    with tempfile.TemporaryDirectory() as tmp:
        build = os.path.join(tmp, 'build')
        os.makedirs(os.path.join(build, 'objects', 'x'))
        open(os.path.join(build, 'objects', 'x', 'x_d.res'), 'wb').write(pc)
        open(os.path.join(build, 'objects', 'x', 'x_d.res.orig'), 'wb').write(pc)
        open(os.path.join(build, 'objects', 'x', 'mesh.res'), 'wb').write(b'not a texture' * 20)
        stage = os.path.join(tmp, 'stage', 'awards')
        os.makedirs(os.path.join(stage, 'img'))
        open(os.path.join(stage, 'img', 'a.res'), 'wb').write(texwrite.wrapped(pc))
        open(os.path.join(stage, 'img', 'b.res'), 'wb').write(pc)
        open(os.path.join(stage, 'fbrb.manifest'), 'w').write(
            '# fbrb.manifest\nimg/a.res|ITexture|00010000|1|1\nimg/b.res|MeshData|00010000|1|1\n')
        items = texqa.find([build, os.path.join(tmp, 'stage')])
        names = sorted(i.name for i in items)
        check(names == ['img/a.res', 'objects/x/x_d.res'], f'inputs: the loose texture and the manifest\'s ITexture ({names})')
        check(any(i.orig for i in items), '.orig picked up')
        src_dir = os.path.join(tmp, 'xbox', 'objects', 'x')
        os.makedirs(src_dir)
        open(os.path.join(src_dir, 'x_d.res'), 'wb').write(to_xbox(pc))
        src = texqa.LooseSource(os.path.join(tmp, 'xbox'))
        cache = os.path.join(tmp, 'cache')
        logs: list[str] = []
        rows = texqa.run([build], sources=[src], cache=cache, log=logs.append)
        check(rows[0].get('identical_source') is True and rows[0]['source_name'] == 'objects/x/x_d.res',
              'the source found by name (the build folder dropped), identical')
        logs.clear()
        texqa.run([build], sources=[src], cache=cache, log=logs.append)
        check(any(x.endswith(' textures: 0 analysed, 1 unchanged (cache)') for x in logs),
              f'the second run analyses nothing ({logs})')
        rows_w = texqa.run([os.path.join(tmp, 'stage')], cache=None, log=logs.append)
        check(len(rows_w) == 1 and not errors_of(rows_w[0]), 'a wrapped on-demand texture reads')
        base = json.loads(json.dumps(texqa._num(texqa.baseline_of(rows))))
        check(not texqa.regressions(rows, base), 'the same rows: no regression')
        open(os.path.join(build, 'objects', 'x', 'x_d.res'), 'wb').write(texwrite.texture(img[::-1].copy()))
        os.remove(os.path.join(build, 'objects', 'x', 'x_d.res.orig'))
        rows2 = texqa.run([build], sources=[src], cache=cache, log=logs.append)
        reg = texqa.regressions(rows2, base)
        check(any('orientation' in r for r in reg) and any('psnr_source' in r for r in reg),
              f'a flipped rebuild: new error flag and PSNR drop are regressions ({reg})')
        out = texqa.text_report(rows2, reg)
        check('orientation' in out and 'regressions against the baseline: ' in out, 'the text report lists them')
        sh = texqa.sheets(rows2, os.path.join(tmp, 'sheets'), [src], None, 4)
        check(len(sh) == 1 and os.path.getsize(sh[0]) > 1000, 'a contact sheet of the worst')


def test_bad_entries() -> None:
    """One bad manifest ITexture entry is its own 'unreadable' row, not the run's end; a bundle DICE's index cannot
    read is reported and the incomplete index is not cached."""
    pc = texwrite.texture(picture())
    with tempfile.TemporaryDirectory() as tmp:
        stage = os.path.join(tmp, 'b')
        os.makedirs(os.path.join(stage, 'img'))
        open(os.path.join(stage, 'fbrb.manifest'), 'w').write('img/a.res|ITexture|00010000|1\nimg/b.res|ITexture|00010000|1\n')
        open(os.path.join(stage, 'img', 'a.res'), 'wb').write(struct.pack('<8I', 3, 0, 0, 1, 4, 4, 0, 0) + bytes(60))
        open(os.path.join(stage, 'img', 'b.res'), 'wb').write(pc)
        try:
            rows = {r['name']: r for r in texqa.run([tmp], cache=None, log=lambda m: None)}
            ok = 'unreadable' in errors_of(rows['img/a.res']) and not errors_of(rows['img/b.res'])
            got = str(list(rows))
        except Exception as e:                              # noqa: BLE001 - the defect: the run aborted
            ok, got = False, f'aborted: {type(e).__name__}: {e}'
        check(ok, f'a texture with no mip levels: its row unreadable, the next one still analysed ({got})')

        bad = os.path.join(tmp, 'locked.fbrb')
        open(bad, 'wb').write(b'not a bundle')
        cache = os.path.join(tmp, 'cache')
        fake = type(sys)('meshview')
        fake._bundles = lambda opfor: [('x', bad)]          # type: ignore[attr-defined]
        real = sys.modules.get('meshview')
        sys.modules['meshview'] = fake
        try:
            dice = texqa.Dice(tmp, cache)
        finally:
            if real is not None:
                sys.modules['meshview'] = real
            else:
                del sys.modules['meshview']
        cached = os.path.isdir(cache) and any(n.startswith('dice_textures_') for n in os.listdir(cache))
        check(len(dice.problems) == 1 and not cached, f'DICE\'s index: an unreadable bundle recorded, the index not '
              f'cached ({dice.problems}, cached {cached})')
        logs: list[str] = []
        texqa.run([stage], dice=dice, cache=None, log=logs.append)
        check(any('unreadable' in x for x in logs), 'the run reports DICE\'s unreadable bundles')


def test_dice_ledger() -> None:
    """Round QW2 (DF2's texqa.Dice had no test): DICE's copies from a stand-in game copy with an install ledger. A
    bundle an install holds is read as it was before any install (the ledger's original); a bundle an install added
    where there was none is left out; a bundle no ledger owner holds is read from its backup suffix when there is one,
    else as it is; the index cached and read back gives the same answers."""
    suite_paths.use('core')
    from bfbc2core import fbrb, gameledger

    def bundle(name: str, data: bytes) -> bytes:
        return fbrb.build([(name, 'ITexture', data), ('other/mesh', 'MeshSet', b'm' * 8)])
    with tempfile.TemporaryDirectory() as opfor:
        game = os.path.join(opfor, 'game')
        dist = os.path.join(game, 'Dist', 'win32')
        files = {'Dist/win32/levels/mp_001/level-00.fbrb': bundle('textures/held_d', b'DICE held'),
                 'Dist/win32/async-00.fbrb': bundle('textures/plain_d', b'DICE plain'),
                 'Package/x/ui-00.fbrb': bundle('textures/suffix_d', b'patched by an old installer'),
                 'Package/x/ui-00.fbrb.opfor-wake-orig': bundle('textures/suffix_d', b'DICE suffix')}
        for rel, data in files.items():
            os.makedirs(os.path.dirname(os.path.join(game, rel)), exist_ok=True)
            with open(os.path.join(game, rel), 'wb') as f:
                f.write(data)
        gameledger.Ledger(game).install('test:qw2', {
            'Dist/win32/levels/mp_001/level-00.fbrb': bundle('textures/held_d', b'an install changed it'),
            'Dist/win32/levels/mp_001/added-00.fbrb': bundle('textures/added_d', b'an install added it')})
        installed = fbrb.read(os.path.join(dist, 'levels', 'mp_001', 'level-00.fbrb'),
                              ['textures/held_d'])['textures/held_d']
        cache = os.path.join(opfor, 'cache')
        got = []
        for run in ('built', 'from its cache'):
            dice = texqa.Dice(opfor, cache, originals=('.opfor-wake-orig',))
            reads = {k: dice.data(k) for k in sorted(dice.entries)}
            got.append(reads)
            check(installed == b'an install changed it' and reads.get('textures/held_d') == b'DICE held',
                  f'DICE\'s index {run}: a bundle an install holds read as the ledger\'s original ({reads})')
            check('textures/added_d' not in reads, f'DICE\'s index {run}: a bundle an install added is left out')
            check(reads.get('textures/suffix_d') == b'DICE suffix' and reads.get('textures/plain_d') == b'DICE plain',
                  f'DICE\'s index {run}: a bundle no owner holds read from its backup suffix, else as it is')
            check(not dice.problems, f'DICE\'s index {run}: no problems ({dice.problems})')
        check(any(n.startswith('dice_textures_') for n in os.listdir(cache)) and got[0] == got[1],
              'DICE\'s index cached, and the cached index gives the same textures')
        many = texqa.Dice(opfor, cache).read_many(['textures/held_d', 'textures/plain_d'])
        check(many == {'textures/held_d': b'DICE held', 'textures/plain_d': b'DICE plain'},
              f'read_many reads the ledger\'s original too ({many})')


def main() -> int:
    test_decode()
    test_xbox()
    test_checks()
    test_inputs_cache_baseline()
    test_bad_entries()
    test_dice_ledger()
    print('all passed' if not FAILED else f'{len(FAILED)} check(s) failed')
    return 1 if FAILED else 0


if __name__ == '__main__':
    sys.exit(main())
