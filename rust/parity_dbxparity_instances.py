r"""Round PX1's parity of `dbxparitylib.instances`: the retired Python flattening (on bfbc2core.dbx's tree, taken from
git at the commit before PX1) against the Rust core's (bc2_native.dbxparity_instances, bc2_convert::dbxparity) on
every .dbx file under the folders given.

  python rust\parity_dbxparity_instances.py <folder> [<folder> ...] [--base <commit>] [--limit N]

Per file: both answers as Python values (the same dict, key order included), or the same failure (both raise).
Prints the files, instances and fields compared, the first differences, and both times. Exit code 0 when all agree.
"""
import os
import subprocess
import sys
import time
import types
from typing import Any

HERE = os.path.dirname(os.path.abspath(__file__))
SUITE = os.path.dirname(HERE)
BASE = 'f207b66d'      # round OR16's commit, the last with the Python flatten


def old_module(base: str) -> types.ModuleType:
    src = subprocess.run(['git', '-C', SUITE, 'show', f'{base}:bfbc2-bf1943-import/dbxparitylib.py'],
                         capture_output=True, check=True).stdout.decode('utf-8')
    m = types.ModuleType('dbxparitylib_old')
    m.__file__ = os.path.join(SUITE, 'bfbc2-bf1943-import', 'dbxparitylib.py')
    exec(compile(src, m.__file__, 'exec'), m.__dict__)  # noqa: S102 - the suite's own file from its history
    return m


def ordered(d: Any) -> Any:
    """A value with its dicts' key order made part of it."""
    if isinstance(d, dict):
        return [(k, ordered(v)) for k, v in d.items()]
    if isinstance(d, tuple):
        return tuple(ordered(v) for v in d)
    return d


def main(argv: list[str]) -> int:
    args = argv[1:]
    base = args[args.index('--base') + 1] if '--base' in args else BASE
    limit = int(args[args.index('--limit') + 1]) if '--limit' in args else None
    folders = [a for i, a in enumerate(args) if not a.startswith('--') and (i == 0 or args[i - 1] not in ('--base', '--limit'))]
    sys.path.insert(0, SUITE)
    old = old_module(base)
    sys.path.insert(0, os.path.join(SUITE, 'core'))
    from bfbc2core import native
    core = native.require('parity', 'dbxparity_instances')
    files = sorted(os.path.join(r, f) for d in folders for r, _, fs in os.walk(d) for f in fs if f.lower().endswith('.dbx'))
    if limit:
        files = files[:limit]
    n_inst = n_fields = bad = both_fail = 0
    tp = tr = 0.0
    for p in files:
        data = open(p, 'rb').read()
        t = time.perf_counter()
        try:
            a: Any = old.instances(data)
        except Exception as e:  # noqa: BLE001 - the Python's failure, compared with the core's
            a = ('raises', type(e).__name__)
        tp += time.perf_counter() - t
        t = time.perf_counter()
        try:
            b: Any = core.dbxparity_instances(data)
        except ValueError as e:
            b = ('raises', 'ValueError', str(e))
        tr += time.perf_counter() - t
        if isinstance(a, tuple) and isinstance(b, tuple):
            both_fail += 1
            continue
        if ordered(a) != ordered(b):
            bad += 1
            if bad <= 5:
                print(f'DIFFERENT {p}')
                if isinstance(a, dict) and isinstance(b, dict):
                    for g in a:
                        if ordered(a.get(g)) != ordered(b.get(g)):
                            print(f'  {g}: {str(a.get(g))[:300]}\n  vs {str(b.get(g))[:300]}')
                            break
                else:
                    print(f'  {str(a)[:200]}\n  vs {str(b)[:200]}')
            continue
        n_inst += len(a)
        n_fields += sum(len(f) for _, f in a.values())
    print(f'{len(files)} files: {len(files) - bad - both_fail} identical ({n_inst} instances, {n_fields} fields), '
          f'{both_fail} refused by both, {bad} different')
    print(f'times: Python {tp:.1f} s, Rust {tr:.1f} s')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv))
