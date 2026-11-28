r"""The suite's on-disk caches in %LOCALAPPDATA%\bfbc2-tool-suite\cache: where each is, how big, a size cap with the
least recently used files deleted first, and a command to see and clear them (round E3p, 2026-11-17).

    python -m bfbc2core.caches                    each cache: folder, size, files, cap (also --list)
    python -m bfbc2core.caches --prune [name...]  delete the least recently used files beyond each cap now (and the
                                                  bundle cache's superseded payloads, round QW1)
    python -m bfbc2core.caches --clear [name...]  delete the cached files (every cache when no name is given)
    python -m bfbc2core.caches --report           every cache (size, cap), the overall budget, the logs, each
                                                  checkout's Rust build folder, Project OPFOR's work\ by kind
    python -m bfbc2core.caches --prune-targets [--yes]   the Rust build folders whose checkout is gone: listed;
                                                  deleted with --yes

(from the suite's core\ folder; or python core\bfbc2core\caches.py ...). Names: hlsl, fbrb, collision, effectport,
culltree, bf1943source (round E3r), shadercover (round S1); the project caches navstudio, harness, navwater, editor
(round G3), meshview (round PR1b-1: work\tools_out\meshview_index.bin; the retired pickle meshview_index.pkl too); logs. Every cache is only a cache: a deleted file is read
or computed again on its next use, never an error, so clearing or pruning is safe while tools run.

The overall budget (round D1, 2026-11-19): besides each cache's own cap, all the caches together - the suite's
(fbrb's payloads included) and the project caches - stay under BFBC2_CACHE_TOTAL_GB (default 20 GiB), the least
recently used entries of any cache deleted first (prune_total, under the cache root's .prune-total.lock). It runs as
the per-cache pruning does, when tools write: maybe_prune (after a cache's own prune) and fbrb.read / read_many (the
Rust core writes the payloads) call maybe_prune_total, at most once per PRUNE_EVERY seconds across processes (the
root's .pruned-total stamp). Nothing is deleted at import time. --prune prunes every cache to its cap, then the total.
The logs are not part of it (their own caps; pruned logs are archived).

Project caches (round E3q): caches the suite's tools keep inside Project OPFOR BFBC2's work\ folder by design -
navdata.load's path-data caches of Navigation Studio (work\navstudio\cache), the test harness (work\harness\cache)
and navwater_mesh (work\navwater\cache). The project folder is found as the tools find it (paths.find_opfor: --opfor,
OPFOR_ROOT, else walking up from the suite); navdata.load prunes the folder it wrote to through prune_project_cache.
--clear without names leaves them (and the logs) alone: name them to clear them.

Logs (round E3q): errors.setup's %LOCALAPPDATA%\bfbc2-tool-suite\logs\<tool>-<date>.log, rolled over within the day
to <tool>-<date>.1.log, .2.log ... once a file reaches BFBC2_LOG_FILE_MB (default 20; nothing renamed, so a file
another process holds is never in the way); prune_logs keeps each tool's 20 newest days, then deletes the oldest files
beyond BFBC2_LOG_TOOL_MB per tool (default 100) and BFBC2_LOGS_MB overall (default 200) - never the current session's
files (keep) nor, for the size caps, a file written in the last LOG_RECENT seconds (a running tool's). The
files a prune removes are zipped into logs-archive\ first (the user's ruling, 2026-11-17; BFBC2_LOG_ARCHIVE_MB).

The helpers the caches use:

    prune(folder, cap, suffixes)  the least recently used entries deleted until the folder's entries fit in cap bytes
    maybe_prune(name, folder)     prune(name's folder) at most once per PRUNE_EVERY seconds (all processes together)
    touch(path)                   marks an entry used now (its modification time: the clock the pruning goes by)
    cap(name)                     the cap in bytes: <ENV>_MB from the environment, else the default

Safe beside readers and writers in other processes. Writers in the suite write a temporary file beside the entry
and rename it over the entry (atomicio, pcbuild, culltree, bc2-formats' atomic::replace): a temporary file
(*.tmp, *.tmp-*) is never deleted unless it is older than STALE_TMP (its writer died). An entry is deleted only
when it still has the size and time the scan saw (one rewritten or touched meanwhile is kept), and a file another
process has open without delete sharing (Windows: a Python reader) is skipped; a reader in the middle of an entry
the Rust core opened keeps reading it. The pruning of a folder runs under a lock between processes
(atomicio.locked, the folder's .prune.lock), so two processes never both delete for the same excess. Only the
cache's own kind of entry (by suffix) is ever deleted: a cache folder pointed at the wrong place by its
environment variable loses nothing else.
"""
from __future__ import annotations

import argparse
import contextlib
import datetime
import os
import re
import sys
import time
from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass, field
from typing import Any

if __package__ in (None, ''):                       # run as a file: python core\bfbc2core\caches.py
    sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    from bfbc2core import atomicio, native, paths
else:
    from . import atomicio, native, paths

MB = 1 << 20
STALE_TMP = 3600.0              # s: a temporary file not written to for this long is a dead writer's
PRUNE_EVERY = 900.0             # s: maybe_prune prunes a folder at most this often
LOCK = '.prune.lock'            # the folder's lock between pruning processes (kept)
STAMP = '.pruned'               # its modification time: the last prune of the folder


@dataclass(frozen=True)
class Spec:
    """One cache: its folder's variable and default name, its entries (by suffix), its cap."""
    name: str
    env: str                    # the folder; '0' (or 'off') turns the cache off
    suffixes: tuple[str, ...]   # the entries: what is counted and pruned
    cap_env: str                # the cap: a number (fractions allowed) of cap_unit bytes
    cap_unit: int
    default_cap: float          # in cap_unit
    what: str
    markers: tuple[str, ...] = ()       # small bookkeeping files: deleted by --clear, by the pruning after MARKER_AGE
    marker_age: float = 30 * 86400.0
    off_without_localappdata: bool = False
    project: tuple[str, ...] = ()       # a project cache: its folder under Project OPFOR BFBC2's folder (env unused)

    def default_folder(self) -> str | None:
        base = os.environ.get('LOCALAPPDATA')
        if not base:
            if self.off_without_localappdata:
                return None
            base = os.path.join(os.path.expanduser('~'), '.cache') if self.name == 'fbrb' else os.path.expanduser('~')
        return os.path.join(base, 'bfbc2-tool-suite', 'cache', self.name)


# As each owner resolves its folder (pcbuild.cache_dir, fbrb's CacheConfig::from_env, collision._default_cache,
# effectport.cache_dir, culltree.cache_folder, bf1943import.index_dir, shaderdb.cover_cache_dir). The fbrb cache is trimmed by the Rust core itself after each payload
# it writes (same rule, same cap); the others are pruned through maybe_prune by the code that writes them.
CACHES: dict[str, Spec] = {s.name: s for s in (
    Spec('hlsl', 'BFBC2_HLSL_CACHE', ('.bin',), 'BFBC2_HLSL_CACHE_MB', MB, 1024,
         'compiled HLSL (pcbuild.compile_hlsl), one file per source, under a folder per compiler DLL',
         off_without_localappdata=True),
    Spec('fbrb', 'BFBC2_FBRB_CACHE', ('.points', '.payload'), 'BFBC2_FBRB_CACHE_GB', 1 << 30, 16,
         "large bundles' restart points by content (fbrb.read; .payload: the retired whole payloads)",
         markers=('.seen',)),
    Spec('collision', 'BFBC2_COLLISION_CACHE', ('.bin',), 'BFBC2_COLLISION_CACHE_MB', MB, 256,
         "each data folder's mesh aliases (collision.index, level.load)"),
    Spec('effectport', 'BFBC2_EFFECTPORT_CACHE', ('.json', '.pkl'), 'BFBC2_EFFECTPORT_CACHE_MB', MB, 256,
         "BFBC2's emitter documents' instance types per game copy (the Rust effectport's emitter index; .pkl: "
         "the retired Python's)"),
    Spec('culltree', 'BFBC2_CULLTREE_CACHE', ('.pkl',), 'BFBC2_CULLTREE_CACHE_MB', MB, 2048,
         "reference levels' cull tree rows (culltree ref_rows)"),
    Spec('bf1943source', 'BF1943_SOURCE_INDEX', ('.pkl', '.points'), 'BF1943_SOURCE_INDEX_MB', MB, 64,
         "BF1943 source folders' checked bundles and their entries, payloads' restart points (bf1943import.Source)"),
    Spec('shadercover', 'BFBC2_SHADERCOVER_CACHE', ('.bin', '.pkl'), 'BFBC2_SHADERCOVER_CACHE_MB', MB, 64,
         "level shader databases' entry-name prefixes (shaderdb.level_coverage / donor_levels; .pkl: the retired "
         "Python index's files, round OR3b)"),
    Spec('renderqa', 'BFBC2_RENDERQA_CACHE', ('.pkl',), 'BFBC2_RENDERQA_CACHE_MB', MB, 64,
         "the stock levels' shader databases indexed for renderqa (renderqa.truth_index)"),
)}

# navdata.load's entries: <key>.npz (the cells) and <key>.navdata.pkl (the whole NavData); temporary <entry>.<pid>.tmp
NAVDATA = ('.navdata.pkl', '.npz')
# the map editor's Package level copies: partitions, resources, their XML and each level's record
EDITOR = ('.dbx', '.res', '.xml', '.json')

# Caches in Project OPFOR BFBC2's work\ folder (studio.py, harness.py cache_dir, navwater_mesh.py): kept there, listed
# and pruned here. A harness run reads every level's entries in turn, so its cap holds a whole run (about 2 GB, 2026-11).
PROJECT_CACHES: dict[str, Spec] = {s.name: s for s in (
    Spec('navstudio', '', NAVDATA, 'BFBC2_NAVSTUDIO_CACHE_MB', MB, 2048,
         "Navigation Studio's path-data loads (navdata.load)", project=('work', 'navstudio', 'cache')),
    Spec('harness', '', NAVDATA, 'BFBC2_HARNESS_CACHE_MB', MB, 3072,
         "the test harness's path-data loads (navdata.load; its bundles\\ entries are not pruned)",
         project=('work', 'harness', 'cache')),
    Spec('navwater', '', NAVDATA, 'BFBC2_NAVWATER_CACHE_MB', MB, 1024,
         "navwater_mesh's path-data loads (navdata.load)", project=('work', 'navwater', 'cache')),
    # the map editor's copies of the levels that live only in game\Package (round G3, rust/bc2-editor/src/package.rs):
    # each level's folder holds what the editor opens from its bundles and editor-level.json, the bundles' sizes and
    # times and every file; a copy with a file missing or a bundle changed is made again on its next opening. The editor
    # keeps the folder under the same cap itself (least recently opened levels first).
    Spec('editor', '', EDITOR, 'BFBC2_EDITOR_CACHE_MB', MB, 2048,
         "the map editor's copies of game\\Package levels (Vietnam, Pacific War ...)",
         project=('work', 'editor', 'levels')),
    # meshview.Index's game-copy index (bfbc2-mesh-viewer/meshview.py, bc2_convert::meshview, the editor's Asset
    # preview, bfbc2.exe meshview): one file, made again (minutes) when it is gone (round PR1b-1, audit AU5 ARC-4);
    # round PR1b-2-rest: bc2_gamefs::meshindex's .bin; the retired pickle (.pkl) left on disk counted and cleared too
    Spec('meshview', '', ('meshview_index.bin', 'meshview_index.pkl'), 'BFBC2_MESHVIEW_CACHE_MB', MB, 256,
         "the mesh viewer's index of the game copy's meshes (meshview.Index)", project=('work', 'tools_out')),
    # round PR1b-1c: the last pickles outside the budget. dbxcatalogue's catalogue of the game copy (one file, made
    # again in minutes; beside meshview's index in tools_out), Project OPFOR's WW2 QA pickles (qa_checks.py: the
    # stock and bundle indexes it reads again run after run, 2.1 GB in 148 files) and its install's indexes
    # (wake_install.py: the BF1943 index, the templates, the database names). Round PR1b-1e: the catalogue's own
    # file (bc2_convert::dbxcatalogue::cache, .bin); the retired pickle (.pkl) left on disk counted and cleared too
    Spec('dbxcatalogue', '', ('dbx_catalogue.bin', 'dbx_catalogue.pkl'), 'BFBC2_DBXCATALOGUE_CACHE_MB', MB, 256,
         "BFBC2's DBX catalogue of the game copy (dbxcatalogue.load)", project=('work', 'tools_out')),
    Spec('ww2qa', '', ('.pkl',), 'BFBC2_WW2QA_CACHE_MB', MB, 4096,
         "Project OPFOR's WW2 QA indexes of the stock and built bundles (qa_checks.py)",
         project=('work', 'ww2', '_qa', 'cache')),
    Spec('ww2install', '', ('install_index.pkl', 'install_templates.pkl', 'install_dbnames.pkl'),
         'BFBC2_WW2INSTALL_CACHE_MB', MB, 256,
         "Project OPFOR's WW2 install indexes (wake_install.py)", project=('work', 'ww2')),
)}


def _spec(name: str) -> Spec:
    return CACHES[name] if name in CACHES else PROJECT_CACHES[name]


def project_root(given: str | None = None) -> str | None:
    """Project OPFOR BFBC2's folder as the tools find it (paths.find_opfor: given, OPFOR_ROOT, walking up from the
    suite), or None."""
    try:
        return paths.find_opfor(given)
    except paths.PathsError:
        return None


def folder(name: str, opfor: str | None = None) -> str | None:
    """The cache's folder as its owner resolves it from the environment; None when it is turned off (or, for a
    project cache, when there is no project folder; opfor: the project folder given)."""
    s = _spec(name)
    if s.project:
        root = project_root(opfor)
        return os.path.join(root, *s.project) if root else None
    v = os.environ.get(s.env, '')
    if v == '0' or v.lower() == 'off':
        return None
    return v or s.default_folder()


def _number(env: str, default: float) -> float:
    try:
        v = float(os.environ.get(env, '').strip())
        if not (v >= 0 and v != float('inf')):
            raise ValueError
    except ValueError:
        v = default
    return v


def cap(name: str) -> int:
    """The cache's cap in bytes: its cap variable (a non-negative number of MiB, GiB for fbrb), else the default."""
    s = _spec(name)
    return int(_number(s.cap_env, s.default_cap) * s.cap_unit)


def project_cache_of(path: str) -> tuple[str, str] | None:
    """(name, folder) of the project cache path is (or lies in): the folder whose last parts are the cache's
    work\\<tool>\\cache, wherever the project is; None for any other path."""
    full = os.path.abspath(path)
    parts = full.split(os.sep)
    low = [os.path.normcase(p) for p in parts]
    for k in range(len(parts), 0, -1):
        for name, s in PROJECT_CACHES.items():
            n = len(s.project)
            if k >= n + 1 and low[k - n:k] == [os.path.normcase(p) for p in s.project]:
                return name, os.sep.join(parts[:k]) or os.sep
    return None


def prune_project_cache(path: str) -> Result | None:
    """maybe_prune of the project cache path is in (navdata.load, after it writes an entry); None when path is in
    none (a temporary folder, a test's) or it did not run. Never raises."""
    try:
        hit = project_cache_of(path)
    except Exception:                               # noqa: BLE001 - pruning never stops the tool using the cache
        return None
    return maybe_prune(hit[0], hit[1]) if hit else None


def is_temp(file_name: str) -> bool:
    """A writer's temporary file (atomicio: x.tmp-<pid>; pcbuild: x.bin.tmp-<pid>-<thread>; culltree, the Rust
    core: x.<...>.tmp)."""
    return file_name.endswith('.tmp') or '.tmp-' in file_name


def touch(path: str, older_than: float = 60.0) -> None:
    """Marks the entry at path used now, unless it was within older_than seconds (saves a write per hit). Never
    raises: an entry that is gone or cannot be touched stays as it is."""
    with contextlib.suppress(OSError):
        if time.time() - os.stat(path).st_mtime >= older_than:
            os.utime(path)


@dataclass
class _File:
    path: str
    size: int
    mtime_ns: int
    used: float                 # the later of its access and modification times


@dataclass
class _Scan:
    entries: list[_File] = field(default_factory=list)
    temps: list[_File] = field(default_factory=list)
    markers: list[_File] = field(default_factory=list)
    other: int = 0              # files of no known kind (never touched)


def _scan(top: str, suffixes: Sequence[str], markers: Sequence[str] = ()) -> _Scan:
    out = _Scan()
    stack = [top]
    while stack:
        d = stack.pop()
        try:
            it = list(os.scandir(d))
        except OSError:
            continue
        for e in it:
            try:
                if e.is_symlink() or (hasattr(e, 'is_junction') and e.is_junction()):
                    continue                        # never followed: a link may point anywhere
                if e.is_dir(follow_symlinks=False):
                    stack.append(e.path)
                    continue
                if e.name.startswith('.') or not e.is_file(follow_symlinks=False):
                    continue                        # the lock and stamp files
                st = e.stat(follow_symlinks=False)
            except OSError:
                continue                            # gone meanwhile
            f = _File(e.path, st.st_size, st.st_mtime_ns, max(st.st_atime, st.st_mtime))
            if is_temp(e.name):
                out.temps.append(f)
            elif e.name.endswith(tuple(suffixes)):
                out.entries.append(f)
            elif markers and e.name.endswith(tuple(markers)):
                out.markers.append(f)
            else:
                out.other += 1
    return out


@dataclass
class Result:
    """What a prune or clear did: the entries left (bytes, files), those deleted, those kept because another
    process had them open or changed them meanwhile, and the stale temporary files and markers deleted."""
    kept_bytes: int = 0
    kept_files: int = 0
    deleted_bytes: int = 0
    deleted_files: int = 0
    busy: int = 0
    stale: int = 0


def _delete_if_unchanged(f: _File, check: bool = True) -> bool | None:
    """Deletes f if it still has the size and time the scan saw (any time when not check): True deleted, False
    kept (in use, or changed), None gone before (nothing to count)."""
    if check:
        try:
            st = os.stat(f.path)
        except FileNotFoundError:
            return None
        except OSError:
            return False
        if st.st_size != f.size or st.st_mtime_ns != f.mtime_ns:
            return False                            # rewritten or touched since the scan: used, kept
    try:
        os.remove(f.path)
    except FileNotFoundError:
        return None
    except OSError:
        return False                                # open in another process without delete sharing
    return True


def _drop_stale(scan: _Scan, now: float, marker_age: float, r: Result) -> None:
    for f, age in [(t, STALE_TMP) for t in scan.temps] + [(m, marker_age) for m in scan.markers]:
        if now - f.mtime_ns / 1e9 > age and _delete_if_unchanged(f):
            r.stale += 1


def superseded_payloads(top: str) -> set[str]:
    """The file names of the bundle cache's payloads in top that no read can use again (round QW1, audit AU2 S1: a
    bundle rewritten or deleted leaves its payload; bc2_formats' fbrb::cache::superseded through the Rust core, which
    writes them). Empty without the module or when it is older than this function."""
    m = native.load()
    find = getattr(m, 'fbrb_cache_superseded', None) if m is not None else None
    if find is None:
        return set()
    return {os.path.basename(p) for p in find(top)}


def _budget(name: str) -> Callable[..., Any] | None:
    """The caches' budget in the Rust core (round PR1b-2: bc2_gamefs::budget, the one implementation, also
    bfbc2.exe's): bc2_native's `name`, or None without the module (or with one older than this function)."""
    m = native.load()
    return getattr(m, name, None) if m is not None else None


def _result(t: Sequence[int]) -> Result:
    return Result(*(int(v) for v in t))


def _prune_unlocked(top: str, cap_bytes: int, suffixes: Sequence[str], markers: Sequence[str],
                    marker_age: float, keep: Iterable[str], superseded: bool = False) -> Result:
    r = Result()
    scan = _scan(top, suffixes, markers)
    _drop_stale(scan, time.time(), marker_age, r)
    keep_set = {os.path.normcase(os.path.abspath(k)) for k in keep}
    total = sum(f.size for f in scan.entries)
    gone = superseded_payloads(top) if superseded else set()
    rest = []
    for f in scan.entries:
        if os.path.basename(f.path) not in gone or os.path.normcase(os.path.abspath(f.path)) in keep_set:
            rest.append(f)
            continue
        done = _delete_if_unchanged(f)
        if done is False:
            r.busy += 1
            rest.append(f)
            continue
        total -= f.size
        if done:
            r.deleted_bytes += f.size
            r.deleted_files += 1
    for f in sorted(rest, key=lambda f: (f.used, f.path)):
        if total <= cap_bytes:
            break
        if os.path.normcase(os.path.abspath(f.path)) in keep_set:
            continue
        done = _delete_if_unchanged(f)
        if done is False:
            r.busy += 1
            continue
        total -= f.size
        if done:
            r.deleted_bytes += f.size
            r.deleted_files += 1
    r.kept_bytes = total
    r.kept_files = len(scan.entries) - r.deleted_files
    return r


def prune(top: str, cap_bytes: int, suffixes: Sequence[str], *, markers: Sequence[str] = (),
          marker_age: float = 30 * 86400.0, keep: Iterable[str] = (), superseded: bool = False) -> Result:
    """Deletes the least recently used entries (files under top ending in one of suffixes; by the later of their
    access and modification times) until the rest fit in cap_bytes, never one named in keep; also temporary files
    older than STALE_TMP and markers older than marker_age. superseded (the bundle cache's folder): its superseded
    payloads first, whatever the cap (superseded_payloads). Under the folder's lock; a missing folder is empty."""
    if not os.path.isdir(top):
        return Result()
    rust = _budget('caches_prune')
    if rust is not None:
        got = rust(top, int(cap_bytes), list(suffixes), list(markers), float(marker_age), [str(k) for k in keep],
                   superseded)
        return _result(got) if got is not None else Result()
    with atomicio.locked(os.path.join(top, LOCK)):
        r = _prune_unlocked(top, cap_bytes, suffixes, markers, marker_age, keep, superseded)
        with contextlib.suppress(OSError):
            with open(os.path.join(top, STAMP), 'wb'):
                pass
            os.utime(os.path.join(top, STAMP))
    return r


_last: dict[str, float] = {}


def maybe_prune(name: str, top: str | None = None, every: float = PRUNE_EVERY) -> Result | None:
    """prune(the cache's folder (or top), cap(name), ...) unless this folder was pruned in the last `every` seconds
    by this or any other process (the folder's .pruned stamp). Never raises (a cache that cannot be pruned is only
    bigger); None when it did not run."""
    try:
        top = top if top is not None else folder(name)
        if not top or not os.path.isdir(top):
            return None
        key = os.path.normcase(os.path.abspath(top))
        now = time.monotonic()
        if now - _last.get(key, -1e18) < every:
            return None
        _last[key] = now
        stamp = os.path.join(top, STAMP)

        def recent() -> bool:
            try:
                return time.time() - os.stat(stamp).st_mtime < every
            except OSError:
                return False
        if recent():
            return None
        s = _spec(name)
        rust = _budget('caches_prune')
        if rust is not None:
            got = rust(top, cap(name), list(s.suffixes), list(s.markers), float(s.marker_age), [], False, every)
            if got is None:                         # another process pruned it while this one waited
                return None
            maybe_prune_total(every=every)
            return _result(got)
        with atomicio.locked(os.path.join(top, LOCK)):
            if recent():                            # another process pruned it while this one waited
                return None
            r = _prune_unlocked(top, cap(name), s.suffixes, s.markers, s.marker_age, ())
            with open(stamp, 'wb'):
                pass
            os.utime(stamp)
    except Exception:                               # noqa: BLE001 - pruning never stops the tool using the cache
        return None
    maybe_prune_total(every=every)                  # then all the caches together to the overall budget
    return r


# ---- the overall budget (round D1)
TOTAL_ENV, TOTAL_GB = 'BFBC2_CACHE_TOTAL_GB', 20.0
TOTAL_LOCK = '.prune-total.lock'
TOTAL_STAMP = '.pruned-total'


def cache_root() -> str:
    """%LOCALAPPDATA%\\bfbc2-tool-suite\\cache (where the overall budget keeps its lock and stamp)."""
    return os.path.join(os.environ.get('LOCALAPPDATA') or os.path.expanduser('~'), 'bfbc2-tool-suite', 'cache')


def total_cap() -> int:
    """The overall budget in bytes: BFBC2_CACHE_TOTAL_GB (GiB, fractions allowed), else 20 GiB."""
    return int(_number(TOTAL_ENV, TOTAL_GB) * (1 << 30))


def members(opfor: str | None = None) -> list[tuple[str, str]]:
    """(name, folder) of every cache the budget counts: the suite's caches that are on, then the project caches
    when the project folder is found; a folder named twice (two variables pointing at one place) counted once."""
    out, seen = [], set()
    for name in [*CACHES, *PROJECT_CACHES]:
        try:
            top = folder(name, opfor)
        except Exception:                           # noqa: BLE001 - a cache that cannot be resolved is not counted
            top = None
        if not top or not os.path.isdir(top):
            continue
        key = os.path.normcase(os.path.abspath(top))
        if key not in seen:
            seen.add(key)
            out.append((name, top))
    return out


def prune_total(cap_bytes: int | None = None, opfor: str | None = None) -> dict[str, Result]:
    """Every cache's entries (members()) together brought under cap_bytes (total_cap() by default), the least
    recently used entries of any cache deleted first, with the per-cache rules (only the cache's own kind of entry,
    unchanged since the scan, not held open). Under the cache root's lock. {name: what it did there}."""
    cap_bytes = total_cap() if cap_bytes is None else cap_bytes
    rust = _budget('caches_prune_total')
    if rust is not None:
        return {n: _result(t) for n, t in rust(int(cap_bytes), project_root(opfor))}
    root = cache_root()
    os.makedirs(root, exist_ok=True)
    out: dict[str, Result] = {}
    with atomicio.locked(os.path.join(root, TOTAL_LOCK)):
        files: list[tuple[_File, str]] = []
        for name, top in members(opfor):
            files += [(f, name) for f in _scan(top, _spec(name).suffixes).entries]
            out[name] = Result()
        total = sum(f.size for f, _n in files)
        for f, name in sorted(files, key=lambda x: (x[0].used, x[0].path)):
            if total <= cap_bytes:
                break
            r = out[name]
            done = _delete_if_unchanged(f)
            if done is False:
                r.busy += 1
                continue
            total -= f.size
            if done:
                r.deleted_bytes += f.size
                r.deleted_files += 1
        for f, name in files:
            if os.path.exists(f.path):
                out[name].kept_bytes += f.size
                out[name].kept_files += 1
        with contextlib.suppress(OSError):
            with open(os.path.join(root, TOTAL_STAMP), 'wb'):
                pass
            os.utime(os.path.join(root, TOTAL_STAMP))
    return out


def maybe_prune_total(every: float = PRUNE_EVERY) -> dict[str, Result] | None:
    """prune_total() unless it ran in the last `every` seconds in this or any other process (the root's
    .pruned-total stamp). Never raises; None when it did not run."""
    try:
        now = time.monotonic()
        if now - _last.get(TOTAL_STAMP, -1e18) < every:
            return None
        _last[TOTAL_STAMP] = now
        stamp = os.path.join(cache_root(), TOTAL_STAMP)
        with contextlib.suppress(OSError):
            if time.time() - os.stat(stamp).st_mtime < every:
                return None
        return prune_total()
    except Exception:                               # noqa: BLE001 - pruning never stops the tool using the cache
        return None


def clear(top: str, suffixes: Sequence[str], markers: Sequence[str] = ()) -> Result:
    """Deletes every entry and marker under top (and stale temporary files; a writer's current one is left), under
    the folder's lock. Files of other kinds are left alone."""
    if not os.path.isdir(top):
        return Result()
    rust = _budget('caches_clear')
    if rust is not None:
        return _result(rust(top, list(suffixes), list(markers)))
    r = Result()
    with atomicio.locked(os.path.join(top, LOCK)):
        scan = _scan(top, suffixes, markers)
        _drop_stale(_Scan(temps=scan.temps), time.time(), 0, r)
        for f in scan.markers:
            _delete_if_unchanged(f, check=False)
        for f in scan.entries:
            done = _delete_if_unchanged(f, check=False)
            if done is False:
                r.busy += 1
                r.kept_bytes += f.size
                r.kept_files += 1
            elif done:
                r.deleted_bytes += f.size
                r.deleted_files += 1
    return r


def usage(top: str | None, suffixes: Sequence[str], markers: Sequence[str] = ()) -> tuple[int, int, int]:
    """(bytes of entries, entries, bytes of everything else the cache keeps: temporary files and markers)."""
    if not top or not os.path.isdir(top):
        return 0, 0, 0
    s = _scan(top, suffixes, markers)
    return (sum(f.size for f in s.entries), len(s.entries),
            sum(f.size for f in s.temps) + sum(f.size for f in s.markers))


def logs_folder() -> str:
    """errors.py's log folder (errors.log_dir, not made here)."""
    return os.path.join(os.environ.get('LOCALAPPDATA') or os.path.expanduser('~'), 'bfbc2-tool-suite', 'logs')


# ---- logs (round E3q)
LOG_KEEP_DAYS = 20              # each tool's newest days kept (errors.py's old rule: its 20 newest files)
LOG_RECENT = 600.0              # s: a log written this recently may be a running tool's: never deleted to fit a cap
LOGS_ENV, LOGS_MB = 'BFBC2_LOGS_MB', 200.0                  # all logs together
LOG_TOOL_ENV, LOG_TOOL_MB = 'BFBC2_LOG_TOOL_MB', 100.0      # one tool's logs
LOG_FILE_ENV, LOG_FILE_MB = 'BFBC2_LOG_FILE_MB', 20.0       # one file, before the day goes on in the next part
LOG_NAME = re.compile(r'^(?P<tool>.+)-(?P<date>\d{4}-\d{2}-\d{2})(?:\.(?P<part>\d+))?\.log$', re.IGNORECASE)


def log_caps() -> tuple[int, int, int]:
    """(all logs, one tool's, one file's) caps in bytes: BFBC2_LOGS_MB, BFBC2_LOG_TOOL_MB, BFBC2_LOG_FILE_MB (MiB,
    fractions allowed), else 200, 100, 20 MiB."""
    return (int(_number(LOGS_ENV, LOGS_MB) * MB), int(_number(LOG_TOOL_ENV, LOG_TOOL_MB) * MB),
            int(_number(LOG_FILE_ENV, LOG_FILE_MB) * MB))


LOG_ARCHIVE_ENV, LOG_ARCHIVE_MB = 'BFBC2_LOG_ARCHIVE_MB', 1024.0   # the archives of pruned logs, all together


def log_archive_folder(top: str) -> str:
    """Where pruned logs are kept, zipped: <logs>-archive beside the log folder (the user's ruling, 2026-11-17: logs
    the caps remove are archived first, not lost)."""
    return os.path.normpath(top) + '-archive'


def _archive_logs(top: str, files: list[_File]) -> str | None:
    """files zipped into a new archive in log_archive_folder(top) (logs-<time>.zip), written beside its name and
    moved in only when complete (atomicio): a crash or an unreadable file leaves no half archive. Returns its path,
    None when there was nothing to keep. The archives over BFBC2_LOG_ARCHIVE_MB (default 1024 MiB) are deleted,
    the oldest first - never the new one."""
    import zipfile
    files = [f for f in files if os.path.isfile(f.path)]
    if not files:
        return None
    folder = log_archive_folder(top)
    os.makedirs(folder, exist_ok=True)
    stamp = datetime.datetime.now().strftime('%Y-%m-%d_%H%M%S')
    path = os.path.join(folder, f'logs-{stamp}.zip')
    n = 1
    while os.path.exists(path):
        n += 1
        path = os.path.join(folder, f'logs-{stamp}-{n}.zip')
    tmp = f'{path}.tmp-{os.getpid()}'
    try:
        with zipfile.ZipFile(tmp, 'w', zipfile.ZIP_DEFLATED, compresslevel=6) as z:
            for f in files:
                z.write(f.path, os.path.basename(f.path))
        with open(tmp, 'rb+') as fh:
            os.fsync(fh.fileno())
        atomicio.replace(tmp, path)
    finally:
        with contextlib.suppress(OSError):
            os.remove(tmp)
    cap = int(_number(LOG_ARCHIVE_ENV, LOG_ARCHIVE_MB) * MB)
    olds = []
    for e in os.scandir(folder):
        if e.name.lower().endswith('.zip') and e.is_file(follow_symlinks=False) and e.path != path:
            st = e.stat(follow_symlinks=False)
            olds.append((st.st_mtime_ns, e.path, st.st_size))
    size = os.path.getsize(path) + sum(s for _t, _p, s in olds)
    for _t, p, s in sorted(olds):
        if size <= cap:
            break
        with contextlib.suppress(OSError):
            os.remove(p)
            size -= s
    return path


def log_part(top: str, tool: str, date: str, part: int) -> str:
    """<top>\\<tool>-<date>.log (part 0), else <tool>-<date>.<part>.log."""
    return os.path.join(top, f'{tool}-{date}.log' if part == 0 else f'{tool}-{date}.{part}.log')


def day_log(top: str, tool: str, date: str | None = None, limit: int | None = None) -> str:
    """The file a tool appends its day's lines to: the day's last part while it is under limit bytes (the per-file
    cap by default), else the next part. Never renames or deletes: another process may hold any of them."""
    date = date or datetime.date.today().isoformat()
    limit = log_caps()[2] if limit is None else limit
    last = 0
    with contextlib.suppress(OSError):
        for n in os.listdir(top):
            m = LOG_NAME.match(n)
            if m and m['tool'] == tool and m['date'] == date:
                last = max(last, int(m['part'] or 0))
    p = log_part(top, tool, date, last)
    try:
        full = os.path.getsize(p) >= max(limit, 1)
    except OSError:
        full = False                                # not there yet: this is the one
    return log_part(top, tool, date, last + 1) if full else p


def _log_files(top: str) -> list[tuple[_File, str, str]]:
    """(file, tool, date) of every log in top (not below it; links and other files left out)."""
    out = []
    with contextlib.suppress(OSError):
        for e in os.scandir(top):
            m = LOG_NAME.match(e.name)
            if not m:
                continue
            try:
                if e.is_symlink() or not e.is_file(follow_symlinks=False):
                    continue
                st = e.stat(follow_symlinks=False)
            except OSError:
                continue
            out.append((_File(e.path, st.st_size, st.st_mtime_ns, st.st_mtime), m['tool'], m['date']))
    return out


def prune_logs(top: str | None = None, keep: Iterable[str] = (), *, caps: tuple[int, int, int] | None = None,
               keep_days: int = LOG_KEEP_DAYS, recent: float = LOG_RECENT) -> Result:
    """The log folder (logs_folder() by default) to its caps: each tool's files of other than its keep_days newest
    days deleted, then the oldest files (by modification time) beyond the per-tool cap, then beyond the overall cap.
    Never a file named in keep (the current session's), never for the caps a file written within `recent` seconds,
    never one another process has open without delete sharing (busy). Under the folder's lock.
    The files chosen are first zipped into a new archive (_archive_logs: log_archive_folder, its own cap) and only
    then deleted; when the archive cannot be written, nothing is deleted (OSError raised)."""
    top = top or logs_folder()
    r = Result()
    if not os.path.isdir(top):
        return r
    total_cap, tool_cap, _ = caps if caps is not None else log_caps()
    keep_set = {os.path.normcase(os.path.abspath(k)) for k in keep}
    now = time.time()
    with atomicio.locked(os.path.join(top, LOCK)):
        files = _log_files(top)
        kept = {os.path.normcase(f.path) for f, _t, _d in files if os.path.normcase(os.path.abspath(f.path)) in keep_set}
        gone: set[str] = set()
        chosen: list[_File] = []

        def drop(f: _File, held: bool) -> bool:
            """Chooses f for deletion unless it is kept (held: also when recent); True when it no longer counts."""
            if os.path.normcase(f.path) in kept or held and now - f.mtime_ns / 1e9 < recent:
                return False
            gone.add(f.path)
            chosen.append(f)
            return True

        by_tool: dict[str, list[tuple[_File, str]]] = {}
        for f, tool, date in files:
            by_tool.setdefault(tool, []).append((f, date))
        for items in by_tool.values():
            days = sorted({d for _f, d in items}, reverse=True)[:keep_days]
            for f, d in items:
                if d not in days:
                    drop(f, held=False)
            left = sorted((f for f, _d in items if f.path not in gone), key=lambda f: (f.mtime_ns, f.path))
            size = sum(f.size for f in left)
            for f in left:
                if size <= tool_cap:
                    break
                if drop(f, held=True):
                    size -= f.size
        left = sorted((f for f, _t, _d in files if f.path not in gone), key=lambda f: (f.mtime_ns, f.path))
        size = sum(f.size for f in left)
        for f in left:
            if size <= total_cap:
                break
            if drop(f, held=True):
                size -= f.size
        # archive first, then delete: a log the caps remove is kept in the archive (never lost)
        if chosen:
            _archive_logs(top, chosen)
        busy = 0
        for f in chosen:
            done = _delete_if_unchanged(f)
            if done is False:                       # held open or written since the scan: kept (and archived)
                busy += 1
                size += f.size
            elif done:
                r.deleted_bytes += f.size
                r.deleted_files += 1
        r.busy = busy
        r.kept_bytes = size
        r.kept_files = len(left) - sum(1 for f in left if f.path in gone) + busy
    return r


def clear_logs(top: str | None = None, keep: Iterable[str] = ()) -> Result:
    """Every log deleted but those written within LOG_RECENT seconds (a running tool's) and those in keep."""
    return prune_logs(top, keep, caps=(0, 0, 0))


def logs_usage(top: str | None = None) -> tuple[int, int]:
    """(bytes, files) of the logs."""
    files = _log_files(top or logs_folder())
    return sum(f.size for f, _t, _d in files), len(files)


def _size(n: int) -> str:
    for unit in ('B', 'KB', 'MB', 'GB'):
        if n < 1024 or unit == 'GB':
            return f'{n:.0f} {unit}' if unit == 'B' else f'{n:.1f} {unit}'
        n /= 1024  # type: ignore[assignment]
    return f'{n} B'


LOGS = 'logs'


# ---- Project OPFOR's work\ by kind (round D1's audit, 2026-11-19): what each top-level folder holds
#   input    read by later steps and not made again from game\ alone (console extracts, the DLL's recordings, staged
#            exports, the Onslaught builds the console stages start from)
#   output   what a step makes for people or for an install (rebuilt by running the step again)
#   cache    made again from game\ when missing (unpacks with a stamp, indexes, the project caches)
#   scratch  a step's working folders: deleted at the step's end since round D1 (--keep keeps them)
#   backup   originals kept to restore or re-patch from (never deleted by a tool)
WORK_KINDS: dict[str, str] = {
    'onslaught': 'input', 'xbox': 'input', 'xbox_dlc': 'input', 'navsample': 'input', 'mapedit': 'input',
    'levels': 'cache', 'harness': 'cache', 'navstudio': 'cache', 'testrun': 'cache', 'tools_out': 'cache',
    'editor': 'cache', 'import': 'cache', 'navkit_stage': 'cache',
    'ww2': 'output', 'navkit': 'output', 'navsample_offline': 'output', 'navkit_offline': 'output', 'navwater': 'output',
    'navvehicle': 'output', 'navbuild': 'output', 'stockmp': 'output', 'bf1943': 'output', 'playtest': 'output',
    'audit': 'output', 'aptgraft': 'output',
    'console_deps': 'scratch', 'console_input': 'scratch', 'console_loading': 'scratch', 'console_loadset': 'scratch',
    'console_mode': 'scratch', 'console_soldiers': 'scratch', 'console_vehicles': 'scratch', 'console_cull': 'scratch',
    'console_markv': 'scratch', 'console_icons': 'scratch', 'console_shaders': 'scratch', 'combat_a': 'scratch',
    'combat_b': 'scratch', 'sectoroff': 'scratch', 'menus': 'scratch',
    'console_hud': 'backup', 'backups': 'backup', 'logs-archive': 'backup',
}
KINDS = ('input', 'output', 'cache', 'scratch', 'backup', 'unknown')


def tree_size(top: str) -> tuple[int, int]:
    """(bytes, files) under top; links and junctions not followed (never counted twice, never outside)."""
    size = n = 0
    stack = [top]
    while stack:
        d = stack.pop()
        try:
            it = list(os.scandir(d))
        except OSError:
            continue
        for e in it:
            try:
                if e.is_symlink() or (hasattr(e, 'is_junction') and e.is_junction()):
                    continue
                if e.is_dir(follow_symlinks=False):
                    stack.append(e.path)
                elif e.is_file(follow_symlinks=False):
                    size += e.stat(follow_symlinks=False).st_size
                    n += 1
            except OSError:
                continue
    return size, n


def opfor_work(root: str) -> str:
    """Project OPFOR's work folder: the data root's work\\opfor-bfbc2 once the data has moved there (round DA0,
    datareg 'opfor-work'; only for the main checkout, the one the registry's legacy path names), else <root>\\work."""
    own = os.path.join(root, 'work')
    try:
        from . import datareg
    except ImportError:            # run as a script without the package: today's layout
        return own
    try:
        path, how = datareg.locate('opfor-work')
        legacy = datareg.registry().legacy(datareg.registry().sets['opfor-work'])
    except (datareg.DataRegistryError, OSError, ValueError, KeyError):     # no data root or registry here
        return own
    mine = any(os.path.normcase(os.path.abspath(own)) == os.path.normcase(os.path.abspath(p)) for p in legacy)
    return path if how == 'home' and mine else own


def work_by_kind(opfor: str | None = None) -> list[tuple[str, str, int, int]]:
    """(folder, kind, bytes, files) of every top-level entry of Project OPFOR's work\\ (WORK_KINDS; 'unknown' when not
    listed), biggest first; [] without a project folder. A junction is listed with 0 bytes (its target is not
    counted)."""
    root = project_root(opfor)
    work = opfor_work(root) if root else None
    if not work or not os.path.isdir(work):
        return []
    out = []
    for e in os.scandir(work):
        kind = WORK_KINDS.get(e.name, 'unknown')
        if e.is_symlink() or (hasattr(e, 'is_junction') and e.is_junction()):
            out.append((e.name, kind, 0, 0))
        elif e.is_dir(follow_symlinks=False):
            out.append((e.name, kind, *tree_size(e.path)))
        else:
            out.append((e.name, kind, e.stat(follow_symlinks=False).st_size, 1))
    return sorted(out, key=lambda r: (-r[2], r[0]))


# ---- the checkouts' Rust build folders (round D1: native.target_dir)
TARGET_RECENT = 86400.0         # s: a build folder written this recently is kept by --prune-targets (a build running)
CARGO_MARKS = ('CACHEDIR.TAG', '.rustc_info.json')     # files cargo writes at a build folder's top (not always both)


def target_folders() -> list[tuple[str, str, bool]]:
    """(name, folder, its checkout exists) of every cargo build folder (CARGO_MARKS: files cargo writes) in the build
    root; the checkout is a folder with a rust\\ folder beside this suite's checkout, named as the build folder or
    ending in -<its name> (a build folder named by hand after a worktree's suffix: rust-targets\\r5c for
    bfbc2-tool-suite-r5c)."""
    root = native.targets_root()
    checkouts = os.path.dirname(native.SUITE)
    names: set[str] = set()
    with contextlib.suppress(OSError):
        names = {e.name.lower() for e in os.scandir(checkouts)
                 if e.is_dir(follow_symlinks=False) and os.path.isdir(os.path.join(e.path, 'rust'))}

    def has_checkout(name: str) -> bool:
        n = name.lower()
        return n in names or any(c.endswith('-' + n) for c in names)
    out = []
    with contextlib.suppress(OSError):
        for e in sorted(os.scandir(root), key=lambda e: e.name.lower()):
            if not e.is_dir(follow_symlinks=False) or e.is_symlink():
                continue
            if not any(os.path.isfile(os.path.join(e.path, n)) for n in CARGO_MARKS):
                continue                            # not a cargo build folder: never touched
            out.append((e.name, e.path, has_checkout(e.name)))
    return out


def _last_write(top: str) -> float:
    """The latest modification time of top, its entries and theirs (two levels: cargo touches its lock and
    fingerprint folders on every build)."""
    t = 0.0
    for d in [top] + [e.path for e in os.scandir(top) if e.is_dir(follow_symlinks=False)]:
        with contextlib.suppress(OSError):
            t = max(t, os.stat(d).st_mtime)
            for e in os.scandir(d):
                with contextlib.suppress(OSError):
                    t = max(t, e.stat(follow_symlinks=False).st_mtime)
    return t


def prune_targets(delete: bool = False, recent: float = TARGET_RECENT) -> list[tuple[str, str, str]]:
    """The build folders whose checkout is gone: (name, folder, what happened: 'orphan' listed, 'deleted', 'kept: in
    use' when written within `recent` seconds, 'kept: <error>'). Deletes them only with delete=True; never a folder
    that is not a cargo build folder, never a link or junction inside one (rmtree does not follow them)."""
    import shutil
    out = []
    for name, top, has_checkout in target_folders():
        if has_checkout:
            continue
        if time.time() - _last_write(top) < recent:
            out.append((name, top, 'kept: written in the last day (a build may be running)'))
            continue
        if not delete:
            out.append((name, top, 'orphan'))
            continue
        try:
            shutil.rmtree(top)
            out.append((name, top, 'deleted'))
        except OSError as e:
            out.append((name, top, f'kept: {e}'))
    return out


def report(opfor: str | None = None, work: bool = True) -> None:
    """--report: the caches with their sizes and caps, the overall budget, the logs, the Rust build folders and
    Project OPFOR's work\\ by kind."""
    total = 0
    print('caches')
    for n in [*CACHES, *PROJECT_CACHES]:
        s, top = _spec(n), folder(n, opfor)
        if top is None:
            print(f'  {n:<13} ' + ('no project folder' if s.project else f'off ({s.env}=0)'))
            continue
        b, files, extra = usage(top, s.suffixes, s.markers)
        total += b + extra
        print(f'  {n:<13} {_size(b + extra):>9} in {files:>6} file(s)   cap {_size(cap(n)):>9}   {top}')
    print(f'  {"all caches":<13} {_size(total):>9}                    budget {_size(total_cap()):>9} ({TOTAL_ENV}, GB)')
    b, files = logs_usage()
    print(f'  {LOGS:<13} {_size(b):>9} in {files:>6} file(s)   cap {_size(log_caps()[0]):>9}   {logs_folder()}')
    print(f'Rust build folders ({native.targets_root()}; this checkout: {native.target_dir()})')
    rows = target_folders()
    for name, top, has in rows:
        size, _n = tree_size(top)
        print(f'  {name:<28} {_size(size):>9}   ' + ('checkout there' if has else 'checkout gone: --prune-targets'))
    if not rows:
        print('  (none)')
    old = os.path.join(native.RUST, 'target')
    if os.path.isdir(old):
        print(f'  this checkout\'s old rust\\target: {_size(tree_size(old)[0])} (README.md, "Where Rust builds": how to '
              'move it)')
    if not work:
        return
    rows2 = work_by_kind(opfor)
    if not rows2:
        print("Project OPFOR's work\\: not found (--opfor, OPFOR_ROOT)")
        return
    print(f"Project OPFOR's work\\ ({os.path.join(project_root(opfor) or '', 'work')}) by kind")
    by: dict[str, int] = {}
    for _name, kind, size, _n in rows2:
        by[kind] = by.get(kind, 0) + size
    for kind in KINDS:
        if kind in by:
            names = [f'{nm} {_size(sz)}' for nm, k, sz, _n in rows2 if k == kind and sz]
            print(f'  {kind:<8} {_size(by[kind]):>9}   ' + ', '.join(names[:12]) + (' ...' if len(names) > 12 else ''))
    print(f'  {"all":<8} {_size(sum(by.values())):>9}')


def _names(given: Sequence[str]) -> list[str]:
    known = [*CACHES, *PROJECT_CACHES, LOGS]
    bad = [n for n in given if n not in known]
    if bad:
        raise SystemExit(f'unknown cache {", ".join(bad)}; the caches are {", ".join(known)}')
    return list(given) or known


def _done(n: str, r: Result) -> str:
    return (f'{n:<11} deleted {r.deleted_files} file(s), {_size(r.deleted_bytes)}; left {r.kept_files} file(s), '
            f'{_size(r.kept_bytes)}' + (f'; {r.busy} in use, kept' if r.busy else '')
            + (f'; {r.stale} stale temporary file(s) or marker(s) deleted' if r.stale else ''))


def main(argv: Sequence[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog='python -m bfbc2core.caches',
                                 description="The suite's on-disk caches, the project caches in Project OPFOR "
                                             "BFBC2's work\\ folder and the logs: list them, prune them to their caps, "
                                             'or clear them.')
    g = ap.add_mutually_exclusive_group()
    g.add_argument('--list', action='store_true', help='each cache: folder, size, files, cap (the default)')
    g.add_argument('--prune', action='store_true', help='delete the least recently used files beyond each cap '
                                                        '(every cache, project cache and the logs when no name)')
    g.add_argument('--clear', action='store_true', help="delete the cached files (every suite cache when no name; "
                                                        'project caches and logs only when named)')
    g.add_argument('--report', action='store_true', help='every cache with its size and cap, the overall budget, the '
                                                         "logs, the Rust build folders, Project OPFOR's work\\ by kind")
    g.add_argument('--prune-targets', action='store_true', help='list the Rust build folders whose checkout is gone '
                                                                '(--yes: delete them)')
    ap.add_argument('--yes', action='store_true', help='with --prune-targets: delete the folders listed')
    ap.add_argument('--no-work', action='store_true', help="with --report: leave out work\\ (its scan takes a while)")
    ap.add_argument('--opfor', metavar='DIR', help='Project OPFOR BFBC2\'s folder (default: as the tools find it)')
    ap.add_argument('names', nargs='*', metavar='name',
                    help=f'caches to act on: {", ".join([*CACHES, *PROJECT_CACHES, LOGS])}')
    a = ap.parse_args(argv)
    names = _names(a.names)
    if a.opfor and not os.path.isdir(os.path.join(a.opfor, paths.GAME_DIR)):
        raise SystemExit(f'--opfor {a.opfor}: no game\\ folder there (not Project OPFOR BFBC2\'s folder)')
    if a.report:
        report(a.opfor, work=not a.no_work)
        return 0
    if a.prune_targets:
        rows = prune_targets(delete=a.yes)
        for name, where, what in rows:
            print(f'{name:<28} {what:<10} {where}')
        if not rows:
            print(f'no build folder without its checkout in {native.targets_root()}')
        elif not a.yes and any(w == 'orphan' for _n, _t, w in rows):
            print('(--yes deletes the orphans)')
        return 0
    if a.clear and not a.names:
        names = list(CACHES)
    if a.prune or a.clear:
        for n in names:
            if n == LOGS:
                print(_done(n, prune_logs() if a.prune else clear_logs()))
                continue
            s, top = _spec(n), folder(n, a.opfor)
            if top is None:
                print(f'{n:<11} ' + ('no project folder (--opfor, OPFOR_ROOT)' if s.project else f'off ({s.env}=0)'))
                continue
            if a.prune:
                r = prune(top, cap(n), s.suffixes, markers=s.markers, marker_age=s.marker_age,
                          superseded=n == 'fbrb')
            else:
                r = clear(top, s.suffixes, s.markers)
            print(_done(n, r))
        if a.prune and not a.names:
            for n, r in prune_total(opfor=a.opfor).items():
                if r.deleted_files or r.busy:
                    print(_done(f'{n} (budget)', r))
            print(f'all caches within the overall budget of {_size(total_cap())} ({TOTAL_ENV})')
        if a.clear and not a.names:
            print(f'(project caches and logs are cleared only by name: {", ".join([*PROJECT_CACHES, LOGS])})')
        return 0
    total = 0
    for n in names:
        if n == LOGS:
            b, files = logs_usage()
            total += b
            all_cap, tool_cap, file_cap = log_caps()
            print(f'{n:<11} {_size(b):>9} in {files:>6} file(s)   cap {_size(all_cap):>9} ({LOGS_ENV}, MB; per tool '
                  f'{_size(tool_cap)} {LOG_TOOL_ENV}, per file {_size(file_cap)} {LOG_FILE_ENV})   {logs_folder()}')
            continue
        s, top = _spec(n), folder(n, a.opfor)
        if top is None:
            print(f'{n:<11} ' + ('no project folder (--opfor, OPFOR_ROOT)' if s.project else f'off ({s.env}=0)'))
            continue
        b, files, extra = usage(top, s.suffixes, s.markers)
        total += b + extra
        unit = 'GB' if s.cap_unit == 1 << 30 else 'MB'
        print(f'{n:<11} {_size(b + extra):>9} in {files:>6} file(s)   cap {_size(cap(n)):>9} ({s.cap_env}, {unit})   '
              f'{top}' + ('   (project cache)' if s.project else ''))
    print(f'{"all":<11} {_size(total):>9}   (the caches\' overall budget: {_size(total_cap())}, {TOTAL_ENV})')
    return 0


if __name__ == '__main__':
    sys.exit(main())
