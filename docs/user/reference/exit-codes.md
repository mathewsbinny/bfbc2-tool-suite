---
title: Exit codes
type: reference
audience: modder
status: current
owner: tools
last-reviewed: 2026-12-12
---
# Exit codes

This page lists the exit codes of `bc2tools`, `bfbc2.exe`, the map editor and `mapexport.exe`, for scripts that run
them. The codes come from each program's command-line code; a tool's own usage line names any code beyond 0 to 2.

## The common codes
| Code | Meaning |
|---|---|
| 0 | done; for a command that checks, nothing was found |
| 1 | an error, with the cause on standard error; or a check that found problems |
| 2 | wrong arguments: a usage error, an unknown tool or option |

In PowerShell, `$LASTEXITCODE` holds the code after a program ends.

## Codes per program
| Program or command | 0 | 1 | 2 | Other |
|---|---|---|---|---|
| `bc2tools` without a tool, or with an unknown one | | | usage on standard error | |
| `bc2tools doctor` | nothing to fix | something to fix | usage | |
| `bc2tools settings` | done | the settings file is damaged, the folder is not a game, or the write failed | usage | |
| `bc2tools data` | fine | problems found (`doctor`), a step refused or failed (`apply`), or an error | usage | |
| `bc2tools prepare_level` | prepared | failed; with `--all`, at least one level failed | | |
| `bc2tools levelcheck` | playable: no crash, nothing broken | a crash or broken finding (any level, with `--all`) | usage, or no game copy | |
| `bc2tools leveldiff` | no differences | differences | bad input | 3: an unexpected error |
| `bc2tools install mapedit` | done | refused or failed; nothing is half written | usage | |
| `bc2tools project share` | written | refused: the copy would still name a place or a person, the folder is not empty, or the project does not read | usage | |
| `bc2tools gameledger original` | found | no original | | |
| `bc2tools gameledger check` | healthy | needs attention | | |
| `bc2tools terrain generate` | written | refused or failed | usage | |
| `bc2tools fbrbtool` | done | failed | usage | |
| `bc2tools dbxedit` | done | failed; `check` found errors; `roundtrip` found differences | usage | 3: `import` wrote the file, but guessed some field types |
| `bc2tools causeway` | | | the adapter program is not built | otherwise the adapter's own code |
| `bfbc2.exe` | | | | the code of `bc2tools.exe`; 127 when it cannot start `bc2tools.exe` |
| `bfbc2-editor.exe` | closed normally | the window or the screenshot failed | an unknown option, or an option without its value | |
| `mapexport.exe` | done | an error, a usage error, a failed `check` or `names`, or an error found by `validate` | | |

`mapexport.exe` gives 1, not 2, for wrong arguments.

## See also
- [`bc2tools` commands](bc2tools-commands.md)
- [Read the logs](../how-to/read-logs.md)
