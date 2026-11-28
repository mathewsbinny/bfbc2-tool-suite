r"""Round PX1's parity of NavKit's regression run: `navregress.py` (the Python run, its builds through bc2_native)
against `bfbc2.exe navregress` (the run in Rust), on the same levels of Project OPFOR BFBC2's work folder, with the
sectors' build clock fixed on both sides (the Python's time.localtime, BFBC2_NAVKIT_CLOCK for bfbc2.exe).

  python rust\parity_navregress.py <opfor> <scratch folder> <level>[,<level>...] [--reference <run>]

Each side runs `--levels <levels>` against the reference run (default "regression"); both write where a regression
run writes (OPFOR's work\navkit\regress\<lv>.hpd and work\navkit\parity\regression_last.json), so those files are
copied aside first and put back afterwards. Compared: every path-data file byte for byte, the printed lines (the
seconds and durations blanked, the only values that depend on the clock), the saved run value for value (seconds and
date apart). Prints both wall times. Exit code 0 when everything is identical.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import time
from typing import Any

HERE = os.path.dirname(os.path.abspath(__file__))
SUITE = os.path.dirname(HERE)
CLOCK = (2026, 11, 17, 12, 0, 0)
TIMED = ('seconds', 'date')


def blank(text: str) -> list[str]:
    """The printed lines with the clock's values blanked."""
    out = []
    for line in text.replace('\r\n', '\n').split('\n'):
        line = re.sub(r'\b\d+ h \d\d min\b|\b\d+ min\b|\b\d+ s\b', 'T', line)
        line = re.sub(r'run \d+ % done', 'run N % done', line)
        line = re.sub(r'\(\d+(\.\d+)? s\)', '(T)', line)
        out.append(line)
    return out


def python_side(opfor: str, levels: str, reference: str) -> None:
    """The Python run in this process (child mode), its build clock fixed."""
    sys.path.insert(0, SUITE)
    import suite_paths
    suite_paths.use('core', 'navkit-tools')
    import navregress
    fixed = time.struct_time((*CLOCK, 1, 321, 0))
    time.localtime = lambda *a: fixed  # type: ignore[assignment]
    sys.exit(navregress.main(['navregress.py', '--levels', levels, '--reference', reference, '--opfor', opfor]))


def stash(opfor: str, levels: list[str], dest: str) -> list[tuple[str, str]]:
    """Copies the files a run rewrites into dest: (original, copy)."""
    files = [os.path.join(opfor, 'work', 'navkit', 'regress', f'{lv}.hpd') for lv in levels]
    files.append(os.path.join(opfor, 'work', 'navkit', 'parity', 'regression_last.json'))
    os.makedirs(dest, exist_ok=True)
    kept = []
    for f in files:
        if os.path.isfile(f):
            c = os.path.join(dest, os.path.basename(f))
            shutil.copy2(f, c)
            kept.append((f, c))
    return kept


def collect(opfor: str, levels: list[str], dest: str) -> None:
    os.makedirs(dest, exist_ok=True)
    for lv in levels:
        p = os.path.join(opfor, 'work', 'navkit', 'regress', f'{lv}.hpd')
        if os.path.isfile(p):
            shutil.copy2(p, os.path.join(dest, f'{lv}.hpd'))
    shutil.copy2(os.path.join(opfor, 'work', 'navkit', 'parity', 'regression_last.json'),
                 os.path.join(dest, 'regression_last.json'))


def run(cmd: list[str], env: dict[str, str]) -> tuple[int, str, float]:
    t = time.perf_counter()
    r = subprocess.run(cmd, capture_output=True, env=env)
    return r.returncode, r.stdout.decode('utf-8', 'replace') + r.stderr.decode('utf-8', 'replace'), \
        time.perf_counter() - t


def rows(path: str) -> list[dict[str, Any]]:
    return [{k: v for k, v in r.items() if k not in TIMED} for r in json.load(open(path))['levels']]


def main(argv: list[str]) -> int:
    if len(argv) > 1 and argv[1] == '--child':
        python_side(argv[2], argv[3], argv[4])
    opfor, scratch, levels = argv[1], argv[2], argv[3]
    reference = argv[argv.index('--reference') + 1] if '--reference' in argv else 'regression'
    lvs = levels.split(',')
    sys.path.insert(0, os.path.join(SUITE, 'core'))
    from bfbc2core import native
    exe = native.cli_exe()
    if exe is None:
        print('bfbc2.exe is not built from this checkout (python rust\\build_native.py)')
        return 2
    kept = stash(opfor, lvs, os.path.join(scratch, 'kept'))
    env = dict(os.environ, BFBC2_CLI_TRACE=os.path.join(scratch, 'trace.txt'),
               BFBC2_NAVKIT_CLOCK=','.join(str(v) for v in CLOCK), PYTHONUNBUFFERED='1')
    try:
        pc, pout, pt = run([sys.executable, os.path.abspath(__file__), '--child', opfor, levels, reference], env)
        collect(opfor, lvs, os.path.join(scratch, 'py'))
        rc, rout, rt = run([exe, 'navregress', '--levels', levels, '--reference', reference, '--opfor', opfor], env)
        collect(opfor, lvs, os.path.join(scratch, 'rs'))
    finally:
        for f, c in kept:
            shutil.copy2(c, f)
    open(os.path.join(scratch, 'py_out.txt'), 'w', encoding='utf-8').write(pout)
    open(os.path.join(scratch, 'rs_out.txt'), 'w', encoding='utf-8').write(rout)
    same = pc == rc
    print(f'exit codes: Python {pc}, Rust {rc}')
    for lv in lvs:
        a = os.path.join(scratch, 'py', f'{lv}.hpd')
        b = os.path.join(scratch, 'rs', f'{lv}.hpd')
        ok = os.path.isfile(a) and os.path.isfile(b) and open(a, 'rb').read() == open(b, 'rb').read()
        same &= ok
        print(f'  {lv}: path data {"identical" if ok else "DIFFERENT"} ({os.path.getsize(b) if os.path.isfile(b) else 0} bytes)')
    la, lb = blank(pout), blank(rout)
    lines_ok = la == lb
    same &= lines_ok
    print(f'  printed lines: {"identical" if lines_ok else "DIFFERENT"} ({len(lb)} lines)')
    if not lines_ok:
        for n, (x, y) in enumerate(zip(la, lb)):
            if x != y:
                print(f'    first difference, line {n + 1}:\n      Python {x!r}\n      Rust   {y!r}')
                break
        else:
            print(f'    {len(la)} lines against {len(lb)}')
    ra = rows(os.path.join(scratch, 'py', 'regression_last.json'))
    rb = rows(os.path.join(scratch, 'rs', 'regression_last.json'))
    same &= ra == rb
    print(f'  saved run: {"identical" if ra == rb else "DIFFERENT"} ({len(rb)} rows, seconds and date apart)')
    print(f'  times: Python {pt:.1f} s, Rust {rt:.1f} s')
    trace = open(env['BFBC2_CLI_TRACE']).read() if os.path.isfile(env['BFBC2_CLI_TRACE']) else ''
    print(f'  bfbc2.exe answered: {trace.strip().splitlines()[-1] if trace.strip() else "(no trace)"}')
    return 0 if same else 1


if __name__ == '__main__':
    sys.exit(main(sys.argv))
