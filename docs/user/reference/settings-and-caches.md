---
title: Settings and caches
type: reference
audience: modder
status: current
owner: data
last-reviewed: 2026-12-12
---
# Settings and caches

This page lists the suite's settings file, the environment variables the tools read, the caches with their caps, and
the log folder's limits. The values come from the code of the tools' shared library (settings, data root, cache
budget) and of `bc2tools` (logs).

## Settings file
`%APPDATA%\bfbc2-tool-suite\settings.json`, or the file named by `BFBC2_SETTINGS`. `bc2tools settings` writes it. In the example, `<game>` is
your BFBC2 folder and `<data>` the data root; in the file each backslash is written twice.

```json
{
  "format": "bfbc2-settings/1",
  "game_folder": "<game>",
  "data_root": "<data>"
}
```

| Key | Type | Default | What it does |
|---|---|---|---|
| `format` | text | | must be `bfbc2-settings/1`; another value is refused, never overwritten |
| `game_folder` | folder or `null` | not set | the game the installs write into; set with `bc2tools settings game-folder <folder>` |
| `data_root` | folder | not set | the data root; set it by editing the file. `bc2tools settings` keeps it on every save. |

## Environment variables
| Variable | Default | What it does |
|---|---|---|
| `BFBC2_DATA` | not set | the data root; comes before the setting |
| `BFBC2_SETTINGS` | not set | another settings file |
| `BFO_ROOT` | not set | the install folder the tools read when no `--root` is given |
| `BC2TOOLS_EXE` | not set | the `bc2tools.exe` that `bfbc2.exe` forwards to |
| `BFBC2_EXE` | not set | the `bfbc2.exe` the map editor runs to prepare levels |
| `BC2_CAUSEWAY_EXE` | not set | the program `bc2tools causeway` runs |
| `BFBC2_WORKERS` | all cores | the number of worker threads |
| `BFBC2_CACHE_TOTAL_GB` | 20 | the cap of all caches together, in GiB |

## Shared caches
In `%LOCALAPPDATA%\bfbc2-tool-suite\cache\<name>`. A cache's folder variable names another folder; `0` or `off` turns
the cache off. The cap variable is a number of the unit shown.

| Name | Holds | Folder variable | Cap variable | Default cap |
|---|---|---|---|---|
| `hlsl` | compiled shaders | `BFBC2_HLSL_CACHE` | `BFBC2_HLSL_CACHE_MB` | 1024 MiB |
| `fbrb` | bundle payloads, decompressed once | `BFBC2_FBRB_CACHE` | `BFBC2_FBRB_CACHE_GB` | 16 GiB |
| `collision` | each level folder's collision index | `BFBC2_COLLISION_CACHE` | `BFBC2_COLLISION_CACHE_MB` | 256 MiB |
| `effectport` | the effect index of a game copy | `BFBC2_EFFECTPORT_CACHE` | `BFBC2_EFFECTPORT_CACHE_MB` | 256 MiB |
| `culltree` | reference levels' cull tree rows | `BFBC2_CULLTREE_CACHE` | `BFBC2_CULLTREE_CACHE_MB` | 2048 MiB |
| `bf1943source` | the index of a BF1943 copy's bundles | `BF1943_SOURCE_INDEX` | `BF1943_SOURCE_INDEX_MB` | 64 MiB |
| `shadercover` | each level's shader database coverage | `BFBC2_SHADERCOVER_CACHE` | `BFBC2_SHADERCOVER_CACHE_MB` | 64 MiB |
| `renderqa` | the render check's data | `BFBC2_RENDERQA_CACHE` | `BFBC2_RENDERQA_CACHE_MB` | 64 MiB |

Only bundles of at least `BFBC2_FBRB_CACHE_MIN_MB` (default 8 MiB) of compressed data go to the `fbrb` disk cache.
`BFBC2_FBRB_MEMORY_MB` (default 128 MiB) caps the bundle data each process keeps in memory.

## Project caches
In the root's work folder: for your game install, the prepared-levels folder in the data root (see
[the data root](../explanation/data-root.md)).

| Name | Folder below the work folder | Cap variable | Default cap |
|---|---|---|---|
| `editor` | `editor\levels` (the map editor's copies of Package levels) | `BFBC2_EDITOR_CACHE_MB` | 2048 MiB |
| `meshview` | `tools_out` (the mesh index) | `BFBC2_MESHVIEW_CACHE_MB` | 256 MiB |
| `dbxcatalogue` | `tools_out` (the DBX catalogue) | `BFBC2_DBXCATALOGUE_CACHE_MB` | 256 MiB |
| `navstudio` | `navstudio\cache` | `BFBC2_NAVSTUDIO_CACHE_MB` | 2048 MiB |
| `harness` | `harness\cache` | `BFBC2_HARNESS_CACHE_MB` | 3072 MiB |
| `navwater` | `navwater\cache` | `BFBC2_NAVWATER_CACHE_MB` | 1024 MiB |

## How the caches behave
- A cache is only a cache: a missing, damaged or stale entry is made again, never an error. You can delete any cache
  folder at any time.
- Each cache is pruned to its cap by the tool that writes it, at most every 15 minutes, least recently used first.
- All caches together stay under `BFBC2_CACHE_TOTAL_GB`.
- `bc2tools caches` lists, prunes and clears them; see [`bc2tools` commands](bc2tools-commands.md#caches).

## Logs
In `%LOCALAPPDATA%\bfbc2-tool-suite\logs`, one file per tool and day: `<tool>-<date>.log`.

| Limit | Variable | Default |
|---|---|---|
| one file; past it the day goes on in `<tool>-<date>.1.log`, `.2.log` ... | `BFBC2_LOG_FILE_MB` | 20 MiB |
| one tool's logs | `BFBC2_LOG_TOOL_MB` | 100 MiB |
| all logs | `BFBC2_LOGS_MB` | 200 MiB |
| the archives of pruned logs | `BFBC2_LOG_ARCHIVE_MB` | 1024 MiB |

Each tool keeps its 20 newest days, within the caps. A log written in the last 10 minutes is never pruned. Pruned
logs are zipped first into `%LOCALAPPDATA%\bfbc2-tool-suite\logs-archive\`; the oldest archive goes first.

## Install ledger
`<game>\opfor\ledger` records every file an install of an exported level wrote, and what was there before.
`bc2tools gameledger` reads it, and `bc2tools doctor` checks it.

## See also
- [The data root](../explanation/data-root.md)
- [Read the logs](../how-to/read-logs.md)
