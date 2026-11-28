r"""The data registry and resolver (round DA0, docs\DATA_ARCHITECTURE.md): where each data set is. The Python twin of
the Rust `bc2_gamefs::data::registry` (`bfbc2 data where <kind> <name>`); both read one built-in registry,
data_registry.json beside this file, and the machine's <data root>\registry.json over it.

    from bfbc2core import datareg
    datareg.data_root()                         BFBC2_DATA, else settings.json data_root, else <projects>\_data
    datareg.data_path('extracted', 'bf1943')    the set's home when it exists, else its first legacy path that
                                                exists (today's layout, until the move), else its home
    datareg.locate('bfbc1-iso')                 (path, 'home' | 'legacy' | 'in-place' | 'missing')

The projects folder: the first folder at or above the suite that holds _data; else the first that holds one of the
projects and is neither _rounds nor a round's folder in it (a round's worktree resolves like the main checkout).

Round DP1 adds paths.data_root(); once it is merged, data_root() here and there must give the same answer (the
order is the same: BFBC2_DATA, the settings' data_root, <projects>\_data).

Only os, sys and json: importable with nothing but core\ on sys.path.
"""
from __future__ import annotations

import json
import os
from typing import Any

FORMAT = 'bfbc2-data-registry/1'
DATA_ENV = 'BFBC2_DATA'
SETTINGS_ENV = 'BFBC2_SETTINGS'
DATA_DIR = '_data'
ROUNDS_DIR = '_rounds'
PROJECTS = ('bfbc2-tool-suite', 'project-opfor-bfbc2', 'battlefield-opfor', 'xenolith')
KINDS = ('sources', 'extracted', 'work', 'staging', 'installs', 'private', 'archive')
BUILTIN = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'data_registry.json')
SUITE = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


class DataRegistryError(Exception):
    """A registry that is not one, or a data set it does not have."""


def _ancestors(start: str) -> list[str]:
    d = os.path.abspath(start)
    out = [d]
    while os.path.dirname(d) != d:
        d = os.path.dirname(d)
        out.append(d)
    return out


def projects_from(start: str) -> str | None:
    """The projects folder at or above start (see the module's rules), or None."""
    anc = _ancestors(start)
    for d in anc:
        if os.path.isdir(os.path.join(d, DATA_DIR)):
            return d
    for d in anc:
        name = os.path.basename(d).lower()
        parent = os.path.basename(os.path.dirname(d)).lower()
        if name != ROUNDS_DIR and parent != ROUNDS_DIR and any(os.path.exists(os.path.join(d, p, '.git')) for p in PROJECTS):
            return d
    return None


def projects_root() -> str | None:
    """The projects folder from the suite's checkout, else from the working folder."""
    return projects_from(SUITE) or projects_from(os.getcwd())


def settings_file() -> str | None:
    """BFBC2_SETTINGS, else %APPDATA%\\bfbc2-tool-suite\\settings.json."""
    v = os.environ.get(SETTINGS_ENV)
    if v:
        return v
    a = os.environ.get('APPDATA')
    return os.path.join(a, 'bfbc2-tool-suite', 'settings.json') if a else None


def settings_data_root() -> str | None:
    """The settings file's data_root, or None."""
    f = settings_file()
    try:
        with open(f or '', encoding='utf-8') as h:
            v = json.load(h).get('data_root')
    except (OSError, ValueError, AttributeError):
        return None
    return v if isinstance(v, str) and v else None


def data_root(given: str | None = None, projects: str | None = None) -> tuple[str, str]:
    """(the data root, where it came from: 'given' | 'env' | 'settings' | 'default')."""
    if given:
        return given, 'given'
    v = os.environ.get(DATA_ENV)
    if v:
        return v, 'env'
    s = settings_data_root()
    if s:
        return s, 'settings'
    p = projects or projects_root()
    if not p:
        raise DataRegistryError('no data root: set BFBC2_DATA, or data_root in the suite\'s settings, or run from '
                                'inside the projects folder')
    return os.path.join(p, DATA_DIR), 'default'


class Registry:
    """The built-in registry with the machine's over it, resolved against a data root and projects folder."""

    def __init__(self, root: str, projects: str, texts: list[tuple[str, str]] | None = None) -> None:
        self.root, self.projects = root, projects
        self.categories: dict[str, str] = {}
        self.sets: dict[str, dict[str, Any]] = {}
        self.private_roots: list[str] = []
        self.scope: list[str] = []          # the projects folder's folders the doctor walks
        if texts is None:
            with open(BUILTIN, encoding='utf-8') as f:
                texts = [(f.read(), 'the built-in registry')]
            own = os.path.join(root, 'registry.json')
            if os.path.isfile(own):
                with open(own, encoding='utf-8') as f:
                    texts.append((f.read(), own))
        for text, what in texts:
            self.overlay(text, what)

    def overlay(self, text: str, what: str) -> None:
        try:
            raw = json.loads(text)
        except ValueError as e:
            raise DataRegistryError(f'{what}: not a data registry ({e})') from e
        if not isinstance(raw, dict) or raw.get('format') != FORMAT:
            raise DataRegistryError(f'{what}: format is not {FORMAT}')
        self.categories.update(raw.get('categories', {}))
        for p in raw.get('scope', []):
            if p not in self.scope:
                self.scope.append(p)
        for p in raw.get('private_roots', []):
            if p not in self.private_roots:
                self.private_roots.append(p)
        for s in raw.get('sets', []):
            s = dict(s)
            s['moves'] = s.pop('move', True)
            if s.get('kind') not in KINDS:
                raise DataRegistryError(f'{what}: set {s.get("name")} has kind {s.get("kind")!r}, not one of {", ".join(KINDS)}')
            name = s.get('name') or ''
            if not name or any(c in name for c in '/\\:'):
                raise DataRegistryError(f'{what}: {name!r} is not a set name')
            if '..' in s.get('path', '').split('/'):
                raise DataRegistryError(f'{what}: set {name} leaves its category')
            if s['moves'] and not s.get('path'):
                raise DataRegistryError(f'{what}: set {name} moves but has no home path')
            self.sets[name] = s

    def expand(self, p: str) -> str:
        drive = os.environ.get('SYSTEMDRIVE') or 'C:'
        t = p.replace('{projects}', self.projects).replace('{data}', self.root).replace('{drive}', drive)
        return t.replace('/', os.sep)

    def home(self, s: dict[str, Any]) -> str | None:
        if not s['moves']:
            return None
        return os.path.join(self.root, s['kind'], *[x for x in s['path'].split('/') if x])

    def legacy(self, s: dict[str, Any]) -> list[str]:
        return [self.expand(x) for x in s.get('legacy', [])]

    def locate_set(self, s: dict[str, Any]) -> tuple[str, str]:
        legacy = self.legacy(s)
        home = self.home(s)
        if home is None:
            path = next((p for p in legacy if os.path.exists(p)), legacy[0] if legacy else '')
            return path, ('in-place' if path and os.path.exists(path) else 'missing')
        if os.path.exists(home):
            return home, 'home'
        for p in legacy:
            if os.path.exists(p):
                return p, 'legacy'
        return home, 'missing'

    def get(self, kind: str, name: str) -> dict[str, Any]:
        s = self.sets.get(name)
        if s is None:
            raise DataRegistryError(f'no data set {kind}/{name} in the registry')
        if s['kind'] != kind:
            raise DataRegistryError(f'data set {name} is {s["kind"]}, not {kind}')
        return s

    def data_path(self, kind: str, name: str) -> str:
        return self.locate_set(self.get(kind, name))[0]

    def private_paths(self) -> list[str]:
        out = [self.expand(r) for r in self.private_roots]
        out += [self.locate_set(s)[0] for s in self.sets.values() if s.get('private')]
        return sorted({p for p in out if p and os.path.exists(p)})


_cache: dict[tuple[str, str], Registry] = {}


def registry(root: str | None = None, projects: str | None = None) -> Registry:
    """This machine's registry (cached per data root and projects folder)."""
    proj = projects or projects_root()
    r, _ = data_root(root, proj)
    proj = proj or os.path.dirname(r)
    key = (r, proj)
    if key not in _cache:
        _cache[key] = Registry(r, proj)
    return _cache[key]


def data_path(kind: str, name: str) -> str:
    """Where a registered data set is (see the module's rules)."""
    return registry().data_path(kind, name)


def locate(name: str) -> tuple[str, str]:
    """(path, how) of a registered data set by name."""
    reg = registry()
    s = reg.sets.get(name)
    if s is None:
        raise DataRegistryError(f'no data set {name} in the registry')
    return reg.locate_set(s)
