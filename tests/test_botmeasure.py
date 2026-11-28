r"""The bot navigation gate (`bfbc2 botmeasure`, round BOT-MEAS1, spec/transforms/botmeasure.md, BOTM-*).

  python tests\test_botmeasure.py            quick: the synthetic level (bfbc2 botmeasure fixture) measured and
                                             gated: its stored baseline passes, NavKit's file cut in two fails
  python tests\test_botmeasure.py --game     game: round BOT0's 19 levels and its two head-to-heads against DICE's
                                             path data on Project OPFOR BFBC2's work folder, gated against the
                                             stored baseline (tests\botmeasure\bot0_baseline.json)
  ... --exe <bfbc2.exe>                      the binary to run (default: the checkout's bin\bfbc2.exe)

The measuring is bfbc2.exe's alone (bc2_navbuild::botmeasure); this only runs it and reads its answers. Without the
binary, or (--game) without the OPFOR folder, the last line says skipped.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
SUITE = os.path.dirname(HERE)
DATA = os.path.join(HERE, 'botmeasure')
if SUITE not in sys.path:
    sys.path.insert(0, SUITE)
import suite_paths  # noqa: E402

suite_paths.use('core')
from bfbc2core import native  # noqa: E402


class Checks:
    def __init__(self) -> None:
        self.failed = 0

    def check(self, ok: object, what: str, detail: str = '') -> None:
        self.failed += not ok
        print(f'{"ok  " if ok else "FAIL"} {what}' + (f'  ({detail})' if detail and not ok else ''))


def botmeasure(exe: str, *args: str) -> tuple[int, str]:
    r = subprocess.run([exe, 'botmeasure', *args], capture_output=True, text=True, errors='replace')
    return r.returncode, r.stdout + r.stderr


# spec: BOTM-GATE-1, BOTM-GATE-2
def quick(c: Checks, exe: str) -> None:
    tmp = tempfile.mkdtemp(prefix='botmeasure-')
    # the fixture's folder has a fixed name: the reports name a file by its folder and its own name
    work = os.path.join(tmp, 'synthetic')
    try:
        code, text = botmeasure(exe, 'fixture', work)
        c.check(code == 0 and os.path.isfile(os.path.join(work, 'synthetic.hpd')), 'fixture: the synthetic level written', text)
        base = os.path.join(DATA, 'synthetic_baseline.json')
        out = os.path.join(work, 'results.json')
        code, text = botmeasure(exe, 'run', os.path.join(DATA, 'synthetic_plan.json'), '--root', work, '--out', out,
                                '--baseline', base, '--require-all')
        c.check(code == 0 and 'gate: 2 files compared, 0 losses' in text, 'run: the synthetic level passes its baseline', text)
        with open(out, encoding='utf-8') as f:
            res = json.load(f)
        with open(base, encoding='utf-8') as f:
            stored = json.load(f)
        c.check(res['levels'] == stored['levels'], 'run: the results are the stored baseline exactly')
        s = res['levels']['synthetic']['mesh']['navkit']['spawn_to_objective']
        c.check((s['pairs'], s['found'], s['len_median_m'], s['detour_median']) == (7, 3, 20.0, 0.784),
                'the routes: 3 of 7 found, median 20 m, detour 0.784', str(s))
        code, text = botmeasure(exe, 'run', os.path.join(DATA, 'synthetic_cut_plan.json'), '--root', work, '--out',
                                os.path.join(work, 'cut.json'), '--baseline', base)
        c.check(code == 1 and 'LOSS synthetic navkit: spawn_to_objective.found_pct 42.86 -> 14.29' in text
                and 'LOSS synthetic dice' not in text, 'run: NavKit\'s file cut in two fails the gate, DICE\'s does not', text)
        c.check('against dice: routes -2' in text, 'parity: the cut file two routes behind DICE\'s', text)
        code, text = botmeasure(exe, 'gate', base, os.path.join(work, 'cut.json'))
        c.check(code == 1 and 'FAILED' in text, 'gate: the same answer from the two files', text)
        code, text = botmeasure(exe, 'run', os.path.join(DATA, 'synthetic_plan.json'), '--root',
                                os.path.join(work, 'nothing'), '--require-all')
        c.check(code == 1 and 'skipped synthetic' in text, 'run: a level without its files fails --require-all', text)
        code, text = botmeasure(exe, 'measure', '--name', 'x')
        c.check(code == 2, 'measure: a usage error is exit code 2', text)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


# spec: BOTM-PAR-2
def game(c: Checks, exe: str) -> bool:
    suite_paths.use('navkit')
    import navkit
    root = navkit.find_opfor(None)
    if not root or not os.path.isdir(os.path.join(root, 'work', 'navkit_offline')):
        print('skipped: no Project OPFOR BFBC2 work folder with the offline NavKit builds')
        return False
    work = tempfile.mkdtemp(prefix='botmeasure-game-')
    try:
        out = os.path.join(work, 'bot0.json')
        code, text = botmeasure(exe, 'run', os.path.join(DATA, 'bot0_plan.json'), '--root', root, '--out', out,
                                '--baseline', os.path.join(DATA, 'bot0_baseline.json'), '--require-all')
        print(text)
        c.check(code == 0 and 'gate: 25 files compared, 0 losses' in text, "BOT0's levels pass their baseline", text[-2000:])
        with open(out, encoding='utf-8') as f:
            lv = json.load(f)['levels']
        rush = lv['mp_002_rush']
        dice, ours = rush['mesh']['dice_ons_mp_002'], rush['mesh']['navkit_regress_ons_mp_002']
        c.check((ours['spawn_to_objective']['found'], ours['spawn_to_objective']['pairs']) == (80, 80)
                and rush['parity']['navkit_regress_ons_mp_002']['len_median_pct'] == 1.1,
                'Valparaiso Rush: NavKit 80/80 at +1 % against DICE', json.dumps(rush['parity']))
        c.check(dice['objective_to_next_stage']['found'] == 16 and ours['objective_to_next_stage']['found'] == 16,
                'Valparaiso Rush: 16/16 stage advances on both')
        cq = lv['mp_005_conquest']
        c.check(cq['mesh']['navkit_offline']['spawn_to_objective']['found'] == 48
                and cq['parity']['navkit_offline']['len_median_pct'] == 6.0
                and cq['parity']['navkit_offline']['walkable_area_pct'] == 31.5,
                'Atacama Conquest: 48/48 at +6 %, walkable area +32 %', json.dumps(cq['parity']))
    finally:
        shutil.rmtree(work, ignore_errors=True)
    return True


def main() -> int:
    argv = sys.argv[1:]
    # --exe <bfbc2.exe>: a binary built elsewhere (a round's cargo build folder) instead of the checkout's bin\
    exe = argv[argv.index('--exe') + 1] if '--exe' in argv[:-1] else native.cli_exe()
    if exe is None:
        print('skipped: bfbc2.exe is not built from this checkout (python rust\\build_native.py)')
        return 0
    c = Checks()
    if '--game' in sys.argv[1:]:
        if not game(c, exe):
            return 0
    else:
        quick(c, exe)
    print(f'{"passed" if not c.failed else f"{c.failed} FAILED"}: bfbc2 botmeasure')
    return 1 if c.failed else 0


if __name__ == '__main__':
    sys.exit(main())
