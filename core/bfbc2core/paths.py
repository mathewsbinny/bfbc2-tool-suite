r"""Where things are: Project OPFOR BFBC2 and its game copy, the suite, the suite's built tools and the sibling projects.

The one implementation of the suite's path discovery (ARCHITECTURE_AUDIT 4.4, step M1). The old locators stay, with
their names, arguments, return values, exceptions and messages, as thin wrappers over this module:

    navkit.find_opfor / find_tool       given, OPFOR_ROOT, walk up from the suite        NavKitError
    menucommon.find_opfor / find_exe    given, OPFOR_ROOT, walk up from the suite        MenuToolError
    shaderdb.find_opfor                 given, OPFOR_ROOT, beside the suite only         ShaderDbError
    convert.default_exe                 OPFOR_ROOT, beside the suite; needs the exe      FileNotFoundError
    crashreader.find_exe                OPFOR_ROOT, walk up from crash-reader's parent   None
    detailed.opfor_root                 OPFOR_ROOT as given (unchecked), else walk up    GameCopyNotFound
    bf1943import.default_source         BF1943_XENON first, else beside the suite        (no check)
    bf1943import.fbrb1943               beside the suite FIRST, then BF1943_SUITE_FBRB    Bf1943ImportError
    pipeline.Paths, level.load          as navkit.find_opfor                             GameCopyNotFound
    navparity / navvehicle.opfor_root, harness.opfor, run_tests.opfor: wrappers over navkit.find_opfor (NavKitError)

    import os, sys; sys.path.insert(0, r'<suite>\core')
    from bfbc2core import paths
    root = paths.find_opfor()                 # Project OPFOR BFBC2's folder (it has a game\ folder)
    exe = paths.game_exe(root)                # <OPFOR>\game\BFBC2Game.exe
    data = paths.data_root()                  # the one folder the suite's data lives under
    xenon = paths.bf1943_xenon()              # BF1943_XENON, else <data root>\extracted\bf1943\dist\xenon

**The data root** (`data_root`, round DP1; Rust: `bc2_gamefs::dataroot::data_root`): the one folder that holds the
data the suite reads and makes outside the repositories (round DA0 lays out what goes inside it). In order:
1. `BFBC2_DATA`, as it is (unchecked);
2. `"data_root"` in the suite's settings file, `BFBC2_SETTINGS`, else `%APPDATA%\bfbc2-tool-suite\settings.json`
   (`{"format": "bfbc2-settings/1", ...}`, the file `bfbc2 settings` writes). A missing or unreadable file, one of
   another format, or a `data_root` that is not a non-empty string counts as no setting (`bfbc2 settings` is the
   place that reports a bad file);
3. `<the folder holding the suite>\_data` (whether it exists or not).
Inside it so far: `extracted\bf1943\dist\xenon`, Battlefield 1943's extracted Xbox 360 bundles (`bf1943_xenon`).
Not data, so not under it: the BF1943 tool suite's bundle reader (`bf1943-tool-suite\bf1943-fbrb-tool\fbrb1943.py`
beside the suite, else `BF1943_SUITE_FBRB`; `find_sibling`) is code from a sibling repository, a tool path.

**The search orders differ between the old locators, and each one keeps its own** (the differences were found in
M1 and preserved, not unified; a later step can unify them on purpose):
- `walk=True` (navkit, menucommon, crashreader, detailed, pipeline, level): a "project-opfor-bfbc2" folder in the
  starting folder or any folder above it. Starting from the suite root, the first candidate is *inside* the suite,
  the second beside it, then beside each folder further up. crashreader starts one level lower (its parent, the
  harness folder), so its first candidate is inside the harness folder.
- `walk=False` (shaderdb, convert): only the folder beside the suite.
- The given folder and OPFOR_ROOT come first, in that order, when a locator takes them (convert and crashreader
  take no given folder). An empty OPFOR_ROOT counts as unset everywhere. A candidate counts when it has a game\
  folder (`find_opfor`), or game\BFBC2Game.exe (`find_game_exe`: convert and crashreader).
- detailed.py uses OPFOR_ROOT as it is, without checking it has a game\ folder (it reads only work\); it used to
  fall back to a hard-coded C:\Programming\Projects\project-opfor-bfbc2 and now searches.
- The BF1943 folders: default_source (bf1943_xenon) takes BF1943_XENON before the data root's
  extracted\bf1943\dist\xenon (until the data has moved, the retired operation-rising-sun\work\extracted\dist\xenon
  beside the suite when only that one exists, with a notice) and does not check that it exists; fbrb1943 takes the
  folder beside the suite first and BF1943_SUITE_FBRB only after it, and needs fbrb1943.py in it. The tests that
  read BF1943 data keep their own orders (some honour BF1943_XENON, none BF1943_SUITE_FBRB).
- The game-data tests keep theirs too: test_audio / test_soot / test_terrain / test_dbxport take the folder beside
  the suite and ignore OPFOR_ROOT; test_havok / test_texture take OPFOR_ROOT unchecked, else beside;
  test_granny_port / test_mesh_decode take OPFOR_ROOT, else beside, each only with a game\ folder.
- Paths are made absolute with os.path.abspath, never resolved (no realpath): a suite reached through a junction or
  a symbolic link looks beside and above the link, as before.
- The suite never reads OPFOR_TOOLKIT: that is the OPFOR project's name for the folder holding the suite.

Only os, sys and json (the settings file): importable with nothing but core\ on sys.path (the OPFOR project's
scripts import the suite's modules that way).
"""
import json
import os
import sys

OPFOR_DIR = 'project-opfor-bfbc2'          # Project OPFOR BFBC2's folder name, beside the suite
OPFOR_ENV = 'OPFOR_ROOT'                   # names Project OPFOR BFBC2's folder
GAME_DIR = 'game'                          # the game copy, <OPFOR>\game
GAME_EXE = 'BFBC2Game.exe'
BF1943_SUITE = 'bf1943-tool-suite'         # the BF1943 tool suite (its bundle reader: bf1943-fbrb-tool\fbrb1943.py)
BFO_DIR = 'battlefield-opfor'              # battlefield-opfor: its knowledge base (docs\) holds OPFOR's moved documents
BFO_ENV = 'BFBC2_BFO_ROOT'                 # names the battlefield-opfor checkout
# the private decompilation repository (no remote, ever): battlefield-decomp-work holds one per game as siblings
DECOMP_WORK = 'battlefield-decomp-work'
DECOMP_DIR = os.path.join(DECOMP_WORK, 'bfbc2-decomp')
DECOMP_ENV = 'BFBC2_DECOMP_DB'             # names it (tools/decomp's database; OPFOR's private research since DOC1)
DATA_ENV = 'BFBC2_DATA'                    # names the data root (first, unchecked)
DATA_DIR = '_data'                         # the data root's default, beside the suite
SETTINGS_ENV = 'BFBC2_SETTINGS'            # names another settings file (tests)
SETTINGS_FORMAT = 'bfbc2-settings/1'       # the settings file's "format"
DATA_ROOT_KEY = 'data_root'                # the settings file's data root
BF1943_XENON_SUB = ('extracted', 'bf1943', 'dist', 'xenon')   # BF1943's extracted bundles inside the data root
BF1943_ENV = 'BF1943_XENON'                # names the bundles' folder itself (first, unchecked)

SUITE = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))   # core\bfbc2core\paths.py


class PathsError(Exception):
    """Something the suite looks for is not where it looked."""


class GameCopyNotFound(PathsError):
    """No Project OPFOR BFBC2 folder with a game copy. errors.explain recognises it by type."""

    def __init__(self, message: str, looked_in: list[str]) -> None:
        super().__init__(message)
        self.looked_in = looked_in        # every candidate folder, in the order tried


class ToolNotFound(PathsError):
    """A built tool (OPFOR's AptTool.exe; the suite builds none since round GR4) is neither built nor in OPFOR's tools\\ folder."""


def suite_root() -> str:
    """The suite's root folder (the one holding core\\), as this file sees it."""
    return SUITE


def walk_up(start: str, name: str = OPFOR_DIR) -> list[str]:
    """<start>\\<name>, then <each folder above start>\\<name>, up to the drive's root."""
    d = os.path.abspath(start)
    out = [os.path.join(d, name)]
    while os.path.dirname(d) != d:
        d = os.path.dirname(d)
        out.append(os.path.join(d, name))
    return out


def beside(folder: str, name: str) -> str:
    """<the folder that holds folder>\\<name>."""
    return os.path.join(os.path.dirname(folder), name)


def opfor_candidates(given: str | None = None, *, walk: bool = True, start: str | None = None,
                     suite: str | None = None, env: bool = True) -> list[str]:
    """The folders tried for Project OPFOR BFBC2, in order, without empty ones: given, OPFOR_ROOT (env=True), then
    walk=True: start (default: the suite) and every folder above it; walk=False: the folder beside the suite."""
    out = [given, os.environ.get(OPFOR_ENV) if env else None]
    if walk:
        out += walk_up(start or suite or SUITE)
    else:
        out.append(beside(suite or SUITE, OPFOR_DIR))
    return [c for c in out if c]


def find_opfor(given: str | None = None, *, walk: bool = True, start: str | None = None,
               suite: str | None = None) -> str:
    """Project OPFOR BFBC2's folder, absolute: the first candidate (opfor_candidates) with a game\\ folder.
    GameCopyNotFound names every folder tried."""
    looked = opfor_candidates(given, walk=walk, start=start, suite=suite)
    for c in looked:
        if os.path.isdir(os.path.join(c, GAME_DIR)):
            return os.path.abspath(c)
    raise GameCopyNotFound('Project OPFOR BFBC2 not found - pass --opfor <folder> or set OPFOR_ROOT '
                           f'(looked for a game\\ folder in: {", ".join(looked)})', looked)


def game_dir(opfor: str) -> str:
    """The game copy: <OPFOR>\\game."""
    return os.path.join(opfor, GAME_DIR)


def game_exe(opfor: str) -> str:
    """The game copy's executable: <OPFOR>\\game\\BFBC2Game.exe (whether it exists or not)."""
    return os.path.join(opfor, GAME_DIR, GAME_EXE)


def find_game_exe(*, walk: bool = True, start: str | None = None, suite: str | None = None) -> str | None:
    """The first <candidate>\\game\\BFBC2Game.exe that exists, OPFOR_ROOT's first (no given folder), or None. The path
    is joined, not made absolute (a relative OPFOR_ROOT gives a relative path, as the old locators did)."""
    for c in opfor_candidates(None, walk=walk, start=start, suite=suite):
        if os.path.isfile(game_exe(c)):
            return game_exe(c)
    return None


def suite_tool(toolkit_dir: str, exe: str, suite: str | None = None) -> str:
    """A tool the suite builds, where its build puts it: <suite>\\<toolkit_dir>\\<exe> (whether it exists or not)."""
    return os.path.join(suite or SUITE, toolkit_dir, exe)


def find_tool(opfor: str, exe: str, toolkit_dir: str, suite: str | None = None) -> str:
    """A built tool: in the suite (<suite>\\<toolkit_dir>\\<exe>), else OPFOR's tools\\ folder."""
    for p in (suite_tool(toolkit_dir, exe, suite), os.path.join(opfor, 'tools', exe)):
        if os.path.isfile(p):
            return p
    raise ToolNotFound(f'{exe} not found - run build.bat in the toolkit\'s {toolkit_dir} folder')


def sibling(name: str, *sub: str, env: str | None = None, suite: str | None = None) -> str:
    """A project beside the suite: the environment variable env when it is set (as it is, unchecked), else
    <the folder holding the suite>\\<name>\\<sub...> (whether it exists or not)."""
    if env:
        v = os.environ.get(env)
        if v:
            return v
    return os.path.join(os.path.dirname(suite or SUITE), name, *sub)


def bfo_root(suite: str | None = None) -> str:
    """The battlefield-opfor checkout: BFBC2_BFO_ROOT when set (unchecked), else the battlefield-opfor folder beside
    the suite (whether it exists or not). spec/trace.py resolves `bfo:` citations against it (round DOC1)."""
    return sibling(BFO_DIR, env=BFO_ENV, suite=suite)


def decomp_root(suite: str | None = None) -> str:
    r"""The private decompilation repository of BFBC2Game.exe: BFBC2_DECOMP_DB when set (unchecked), else the first
    battlefield-decomp-work\bfbc2-decomp that exists in the folder holding the suite or any folder above it (a round
    worktree in _rounds\<round>\ finds the one in Projects\), else the one beside the suite (whether it exists or
    not). It holds tools/decomp's database (untracked there) and, under opfor-research\, Project OPFOR BFBC2's
    private research (round DOC1): spec/trace.py resolves `private:` citations against it."""
    v = os.environ.get(DECOMP_ENV)
    if v:
        return v
    start = os.path.dirname(os.path.abspath(suite or SUITE))
    for p in walk_up(start, DECOMP_DIR):
        if os.path.isdir(p):
            return p
    return os.path.join(start, DECOMP_DIR)


def find_sibling(name: str, *sub: str, marker: str, env: str | None = None, env_first: bool = False,
                 suite: str | None = None) -> str | None:
    """The first of <beside the suite>\\<name>\\<sub...> and the environment variable env that holds the file marker;
    env_first=False tries the folder beside the suite first (bf1943import.fbrb1943's order). None: neither does."""
    here = os.path.join(os.path.dirname(suite or SUITE), name, *sub)
    there = os.environ.get(env, '') if env else ''
    for p in ((there, here) if env_first else (here, there)):
        if p and os.path.isfile(os.path.join(p, marker)):
            return p
    return None


def settings_file() -> str | None:
    """The suite's settings file: BFBC2_SETTINGS, else %APPDATA%\\bfbc2-tool-suite\\settings.json (None: APPDATA unset)."""
    v = os.environ.get(SETTINGS_ENV)
    if v:
        return v
    appdata = os.environ.get('APPDATA')
    return os.path.join(appdata, 'bfbc2-tool-suite', 'settings.json') if appdata else None


def setting(key: str) -> str | None:
    """A non-empty string setting from the settings file, else None (no file, unreadable, not JSON, another format,
    the key missing or not a non-empty string: no setting - `bfbc2 settings` reports a bad file, path lookups don't)."""
    f = settings_file()
    if not f:
        return None
    try:
        with open(f, 'rb') as fh:
            v = json.loads(fh.read())
    except (OSError, ValueError):
        return None
    if not isinstance(v, dict) or v.get('format') != SETTINGS_FORMAT:
        return None
    s = v.get(key)
    return s if isinstance(s, str) and s else None


def data_root(suite: str | None = None) -> str:
    """The data root (the module's docstring): BFBC2_DATA (as it is), else the settings file's data_root, else
    <the folder holding the suite>\\_data (whether it exists or not)."""
    return os.environ.get(DATA_ENV) or setting(DATA_ROOT_KEY) or os.path.join(os.path.dirname(suite or SUITE), DATA_DIR)


def bf1943_xenon(suite: str | None = None, *, quiet: bool = False) -> str:
    r"""Battlefield 1943's extracted Xbox 360 bundles (dist\xenon): BF1943_XENON when set (as it is, unchecked), else
    <data root>\extracted\bf1943\dist\xenon (whether it exists or not; DP1-rest retired the old fallback)."""
    del quiet
    v = os.environ.get(BF1943_ENV)
    if v:
        return v
    return os.path.join(data_root(suite), *BF1943_XENON_SUB)


def use_folder(folder: str) -> None:
    """A folder outside the suite (a sibling project's) first on sys.path, once: no growth when called again."""
    if folder not in sys.path:
        sys.path.insert(0, folder)
