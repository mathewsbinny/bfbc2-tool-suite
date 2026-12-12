---
title: Retired tools
type: reference
audience: developer
status: current
owner: tools
last-reviewed: 2026-12-12
---
# Retired tools

Every tool the suite retired, with what replaced it and the last commit that still has it
([ADR 0003](../../decisions/0003-retired-tools-are-deleted-and-recorded.md)). Get a retired file back with
`git show <commit>:<path>`. Python retired inside a living tool is recorded in `rust/BENCHMARKS.md` and the CHANGELOG,
not here.

## Retiring a tool

1. Prove the replacement gives the same answers on recorded data, and record the proof in `rust/BENCHMARKS.md`.
2. Grep the suite, battlefield-opfor, the tests and the docs for the tool's files, folder and command; repoint each
   mention.
3. Delete the files. The last commit with them is the parent of the commit that deletes them; check it with
   `git cat-file -e <commit>:<path>`.
4. Add a row below and a CHANGELOG **Removed** entry.

## Retired tools

Newest first.

| Tool | Retired | Replaced by | Last commit with it |
|---|---|---|---|
| `rust/bc2-xma` (a re-export shim of xenolith's `x360-xma` since round XM4, with its example, README and LICENSE) | 2026-12-12 | xenolith's `x360-xma` (tag `v0.3.1`), which `bc2-convert`'s `xma` feature links; the LGPL-2.1 text moved to `LICENSES/LGPL-2.1.txt` | `9aac273c` |
| The sibling repository `project-opfor-bfbc2` (Project OPFOR BFBC2) | 2026-12-11 | battlefield-opfor and xenolith; the spec reads its pinned `opfor@5d0feba` citations from an archived mirror in the data root | `5d0feba` (its own main) |
| `hpdview.py` and `bfbc2.exe hpdview` | 2026-11-28 | the map editor's navmesh view (`bfbc2-editor.exe <level> --navmesh`) | `7bc21794` |
| the shader cover index's Python and its pickles; `retexture`'s Python | 2026-11-23 | `bc2_convert::shaderlevels`; `bc2_formats::shaderdb::merge::retexture` | `4534f26` |
| `dbxparity.py` | 2026-11-22 | `bc2tools dbxparity` | `0434c22` |
| `portparity.py` | 2026-11-22 | `bc2tools portparity` | `0434c22` |
| `shaderdb.Merger` (Python) | 2026-11-22 | `bc2_formats::shaderdb::merge::Merger` | `8ce3cd9` |
| DbxEditGUI.exe (C#) | 2026-11-21 | the map editor's DBX inspector (`bfbc2-editor.exe --dbx <file>`) | `851d94a` |
| the mesh viewer's browser page (`meshview.py`) | 2026-11-21 | the map editor's asset preview; `bc2_convert::meshview` | `0badebd` |
| `aptrefs.py` | 2026-11-21 | `bc2tools aptrefs` | `f826078` |
| `xiso.py` | 2026-11-21 | `bc2tools xiso` | `f826078` |
| `culltree.py` | 2026-11-21 | `bc2tools culltree` | `f826078` |
| `stockmp.py` | 2026-11-21 | `bc2tools stockmp` | `f826078` |
| `crashreader.py` | 2026-11-21 | `bc2tools crashreader` | `f826078` |
| the Python 3D view and level picker (`viewer.py`, `pick.py`) | 2026-11-21 | nothing; the map editor had replaced their users | `2bd770a` |
| LevelDiff.exe (C#) | 2026-11-20 | `bc2tools leveldiff` and the map editor's Diff panel | `b7deae6` |
| the placeholder folders for the AI behaviour simulator, bot AI debugger and tactical map authoring tool | 2026-11-20 | planned map editor workspaces (tasks in the registry) | `5484ffd` |
| the `bfbc2-map-inspector` folder | 2026-11-20 | the map editor | `5484ffd` |
| Navigation Studio | 2026-11-20 | the map editor's AI workspace and navmesh view | `a0a1379` |
| Map Inspector | 2026-11-20 | the map editor | `e5a20f5` |
| `graphstats.py` | 2026-11-20 | `bc2tools graphstats` | `6a7dd68` |
| the editor's `prepare_level.py` | 2026-11-20 | `bc2tools prepare_level` | `6a7dd68` |
| FbrbTool.exe (C#) | 2026-11-18 | `bc2tools fbrbtool` | `f10522d` |
| DbxEdit.exe's command line (C#) | 2026-11-18 | `bc2tools dbxedit` | `f10522d` |
| `bench_dbxedit.py`, `bench_fbrbtool.py` | 2026-11-18 | nothing; the programs they timed were retired | `f10522d` |
| DbxTool (C#) | 2026-10-16 | DbxEdit's `xml` command | `f379a5f` |
