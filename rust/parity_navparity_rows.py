r"""Round OR16's parity run: navparity.run_level's row from the Rust core (bc2_native.navkit_parity_row) against the
Python measures (the reference), level by level, on the levels and candidates of a saved run; with a second run name,
also the rows bfbc2.exe navparity run saved under it (rust/BENCHMARKS.md "OR16").

  python rust\parity_navparity_rows.py [<saved run, default regression_last> [<bfbc2.exe's run> [<levels,...>]]]

Exit code 1 when a row differs (the differing keys are printed).
"""
import json
import os
import sys
import time

suite = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
args = sys.argv[1:]
sys.path.insert(0, os.path.join(suite, 'bfbc2-auto-navkit', 'tools'))
sys.path.insert(0, suite)
import navnative  # noqa: E402
import navparity  # noqa: E402

root = navparity.opfor_root(None)
base = args[0] if args else 'regression_last'
cli_run = args[1] if len(args) > 1 and args[1] else None
only = args[2].split(',') if len(args) > 2 else None
targets = [(r['level'], r['candidate']) for r in json.load(open(navparity.save_path(root, base)))['levels']]
if only:
    targets = [t for t in targets if t[0] in only]
real_core = navnative.core


def no_row(name):
    return None if name == 'navkit_parity_row' else real_core(name)


cli = {}
if cli_run:
    cli = {r['level']: r for r in json.load(open(navparity.save_path(root, cli_run)))['levels']}
bad = 0
tp = tr = 0.0
for lv, cand in targets:
    navnative.core = no_row
    t0 = time.time()
    ref = navparity.run_level(root, lv, cand, lambda *a: None)
    t1 = time.time()
    navnative.core = real_core
    assert real_core('navkit_parity_row') is not None, 'the core has no navkit_parity_row'
    got = navparity.run_level(root, lv, cand, lambda *a: None)
    t2 = time.time()
    tp += t1 - t0
    tr += t2 - t1
    a, b = json.dumps(ref, indent=1), json.dumps(got, indent=1)
    same = a == b
    cli_same = None
    if lv in cli:
        cli_same = json.dumps(cli[lv], indent=1) == a
    print(f'{lv:10s} python {t1 - t0:6.2f} s  rust {t2 - t1:6.2f} s  row {"identical" if same else "DIFFERS"}'
          + ('' if cli_same is None else f'  cli {"identical" if cli_same else "DIFFERS"}'), flush=True)
    if not same or cli_same is False:
        bad += 1
        other = got if not same else cli[lv]
        for k in ref:
            if json.dumps(ref.get(k)) != json.dumps(other.get(k)):
                print(f'    {k}: python {ref.get(k)!r}  other {other.get(k)!r}')
        for k in other:
            if k not in ref:
                print(f'    {k}: only in the other')
        if list(ref) != list(other):
            print('    key order differs')
print(f'{len(targets)} levels, {bad} differ; python {tp:.1f} s, rust {tr:.1f} s')
sys.exit(1 if bad else 0)
