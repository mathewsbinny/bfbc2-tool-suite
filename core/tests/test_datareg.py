r"""bfbc2core.datareg on a stand-in folder tree (quick tier, no game data): the data root, the projects folder, where
each registered data set is, and the Rust twin's answers (`bfbc2 data where`) when the binary is built.

- the data root: BFBC2_DATA before the settings' data_root before <projects>\_data;
- the projects folder from a round's worktree (_rounds\<round>\bfbc2-tool-suite) is the main checkout's;
- a set at home, at a legacy path, missing; a set registered in place; the machine's registry over the built-in;
- bad registries refused in words; the private paths (battlefield-decomp-work and the private sets);
- the built-in registry's scratch list is caches.WORK_KINDS' 'scratch' entries;
- caches.opfor_work: OPFOR's work\ until the data has moved home;
- the Rust `bfbc2 data where` gives the same path for every set (skipped without the binary).

  python core\tests\test_datareg.py [<bfbc2.exe>]     (the binary: else the one built from this checkout, if any)
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile

_ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
if _ROOT not in sys.path:
    sys.path.insert(0, _ROOT)
import suite_paths  # noqa: E402

suite_paths.use('core')
from bfbc2core import caches, datareg  # noqa: E402

ENVS = (datareg.DATA_ENV, datareg.SETTINGS_ENV)
FAILS: list[str] = []


def check(cond: bool, what: str) -> None:
    print(('ok   ' if cond else 'FAIL ') + what)
    if not cond:
        FAILS.append(what)


def mkdirs(*parts: str) -> str:
    p = os.path.join(*parts)
    os.makedirs(p, exist_ok=True)
    return p


def main() -> int:
    saved = {k: os.environ.pop(k, None) for k in ENVS}
    tmp = tempfile.mkdtemp(prefix='bc2-datareg-')
    try:
        projects = mkdirs(tmp, 'Projects')
        mkdirs(projects, 'bfbc2-tool-suite', '.git')
        wt = mkdirs(projects, '_rounds', 'r1', 'bfbc2-tool-suite', 'core')
        check(datareg.projects_from(wt) == projects, 'a round worktree resolves to the projects folder')
        # the data root's order
        settings = os.path.join(tmp, 'settings.json')
        os.environ[datareg.SETTINGS_ENV] = settings
        check(datareg.data_root(projects=projects) == (os.path.join(projects, '_data'), 'default'), 'default root')
        with open(settings, 'w', encoding='utf-8') as f:
            json.dump({'format': 'bfbc2-settings/1', 'data_root': os.path.join(tmp, 'D')}, f)
        check(datareg.data_root(projects=projects) == (os.path.join(tmp, 'D'), 'settings'), 'settings data_root')
        os.environ[datareg.DATA_ENV] = os.path.join(tmp, 'E')
        check(datareg.data_root(projects=projects) == (os.path.join(tmp, 'E'), 'env'), 'BFBC2_DATA first')
        check(datareg.data_root('G', projects) == ('G', 'given'), 'a given root before all')
        os.environ.pop(datareg.DATA_ENV)
        os.environ.pop(datareg.SETTINGS_ENV)
        # locating sets
        root = os.path.join(projects, '_data')
        reg = datareg.Registry(root, projects)
        check(len(reg.sets) >= 15 and all(k in reg.categories for k in datareg.KINDS), 'the built-in registry reads')
        check(reg.locate_set(reg.get('extracted', 'bf1943')) == (os.path.join(root, 'extracted', 'bf1943'), 'missing'),
              'missing: its home')
        old = mkdirs(projects, 'operation-rising-sun', 'work', 'extracted')
        check(reg.data_path('extracted', 'bf1943') == old, 'legacy: today\'s folder')
        home = mkdirs(root, 'extracted', 'bf1943')
        check(reg.locate_set(reg.get('extracted', 'bf1943')) == (home, 'home'), 'home once there')
        dec = mkdirs(projects, 'bfbc2-decomp-private')
        check(reg.locate_set(reg.get('private', 'bfbc2-decomp')) == (dec, 'in-place'), 'in place: the old name')
        new = mkdirs(projects, 'battlefield-decomp-work', 'bfbc2-decomp')
        check(reg.data_path('private', 'bfbc2-decomp') == new, 'in place: battlefield-decomp-work first')
        check(os.path.join(projects, 'battlefield-decomp-work') in reg.private_paths(), 'the private root is private')
        for kind, name in (('sources', 'bf1943'), ('nowhere', 'x')):
            try:
                reg.get(kind, name)
                check(False, f'{kind}/{name} refused')
            except datareg.DataRegistryError:
                check(True, f'{kind}/{name} refused')
        # the machine's registry over the built-in one; bad ones refused
        with open(os.path.join(root, 'registry.json'), 'w', encoding='utf-8') as f:
            json.dump({'format': datareg.FORMAT, 'sets': [{'name': 'mine', 'kind': 'work', 'path': 'mine'}]}, f)
        check('mine' in datareg.Registry(root, projects).sets, 'the machine registry adds sets')
        for text in ('{"format": "x"}', '{"format": "bfbc2-data-registry/1", "sets": [{"name": "a", "kind": "c"}]}',
                     '{"format": "bfbc2-data-registry/1", "sets": [{"name": "a", "kind": "work"}]}'):
            try:
                datareg.Registry(root, projects, [(text, 't')])
                check(False, f'refused: {text}')
            except datareg.DataRegistryError:
                check(True, f'refused: {text[:40]}')
        # the scratch list is caches.WORK_KINDS'
        scratch = sorted(k for k, v in caches.WORK_KINDS.items() if v == 'scratch')
        check(sorted(reg.sets['opfor-work'].get('scratch', [])) == scratch, 'scratch list = WORK_KINDS scratch')
        # caches.opfor_work follows the move of the main checkout's work\ only
        opfor = mkdirs(projects, 'project-opfor-bfbc2')
        os.environ[datareg.DATA_ENV] = root
        datareg._cache.clear()
        saved_projects = datareg.projects_root
        datareg.projects_root = lambda: projects
        try:
            check(caches.opfor_work(opfor) == os.path.join(opfor, 'work'), 'opfor_work: work\\ before the move')
            moved = mkdirs(root, 'work', 'opfor-bfbc2')
            check(caches.opfor_work(opfor) == moved, 'opfor_work: the data root after the move')
            other = mkdirs(projects, '_rounds', 'r1', 'project-opfor-bfbc2')
            check(caches.opfor_work(other) == os.path.join(other, 'work'), 'opfor_work: a worktree keeps its own')
        finally:
            datareg.projects_root = saved_projects
            os.environ.pop(datareg.DATA_ENV)
            datareg._cache.clear()
        # the Rust twin
        exe: str | None = sys.argv[1] if len(sys.argv) > 1 else None     # a bfbc2.exe given by hand
        if exe is None:
            try:
                from bfbc2core import native
                exe = native.cli_exe()
            except (ImportError, OSError):     # no module, no binary: skipped
                exe = None
        if exe is None:
            print('skip the Rust twin (bfbc2.exe not built from this checkout)')
        else:
            reg = datareg.Registry(root, projects)
            for name, s in sorted(reg.sets.items()):
                r = subprocess.run([exe, 'data', 'where', s['kind'], name, '--data-root', root, '--projects', projects],
                                   capture_output=True, text=True, check=False)
                check(r.returncode == 0 and r.stdout.strip() == reg.data_path(s['kind'], name),
                      f'Rust data where {s["kind"]}/{name}')
    finally:
        for k, v in saved.items():
            if v is not None:
                os.environ[k] = v
            else:
                os.environ.pop(k, None)
        shutil.rmtree(tmp, ignore_errors=True)
    print(f'{len(FAILS)} failed' if FAILS else 'all passed')
    return 1 if FAILS else 0


if __name__ == '__main__':
    sys.exit(main())
