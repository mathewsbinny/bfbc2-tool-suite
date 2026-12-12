---
title: "tools/exedb: the decompiled database of BFBC2Game.exe (`bc2tools exedb`)"
type: readme
audience: developer
status: current
owner: tools
last-reviewed: 2026-12-12
---
# tools/exedb: the decompiled database of BFBC2Game.exe (`bc2tools exedb`)

Round DC0 (2026-11-27). A Ghidra database of `BFBC2Game.exe` (PC, build 795745, 32-bit x86, 19,322,816 bytes),
with the spec's types and names applied, every function decompiled to pseudo-C, and an index to query it.

**The database is private and EA-derived.** It lives outside every repo, in `BFBC2_DECOMP_DB` when set, else the
first `battlefield-decomp-work\bfbc2-decomp\` in the folder holding the suite or any folder above it
(`bfbc2core.paths.decomp_root`; `bfbc2-decomp-private` until round DOC1): the
Ghidra project, the pseudo-C, the index. That folder is the private git repository (no remote, ever):
the database folders stay untracked by its .gitignore, and `opfor-research\` holds Project OPFOR BFBC2's
decompiler-derived research (moved there in round DOC1; the spec cites it as `private:`). `bc2tools exedb run` writes
into no other git checkout.
Only the scripts in this folder are committed. Never copy pseudo-C, strings or Ghidra output into a repo; cite
**addresses** and rule ids instead (spec/README.md, "The decompiled database").

## Looking things up (`bc2tools exedb`)

```
bc2tools exedb 0x5B33C0            the function containing the address: facts, then its pseudo-C
bc2tools exedb Session::setState   a function by name (also by its Ghidra name)
bc2tools exedb --info 5B33C0       facts only: range, signature, class, callers, callees, strings, citing rules
bc2tools exedb --callers 5B33C0    callers (--callees: callees), one per line
bc2tools exedb --name Soldier      functions whose name or class contains the text
bc2tools exedb --string GameSettings   functions referencing a string containing the text
bc2tools exedb --rule AI-START-2   the addresses a spec rule cites and their functions
bc2tools exedb --stats             the database's counts (functions, coverage, gaps)
bc2tools exedb --unconfirmed       the functions nothing confirms (below)
```

Addresses are hex, with or without `0x`. `--db <folder>` picks another database; `--limit N` caps the lists;
`--all` puts the unconfirmed functions back among callers and callees.

## How each function was found

Each function carries `found` and, when doubtful, `confirmed` (`--info` prints them):

| found | What | Doubtful |
|---|---|---|
| `analysis` | Ghidra's auto-analysis, or a vtable slot (ApplyTypes.java) | only inside the `--skip` range |
| `orphan` | code analysis had disassembled but put in no function (DiscoverFunctions.java) | no |
| `prologue` | never-disassembled bytes after padding that start like an MSVC prologue (DiscoverFunctions.java) | yes |

The `--skip` range, 0x0124F000 - 0x012BFFFF, is set apart because analysis disassembled much of it out of bytes
that do not read as ordinary compiled code. Its lower part looks like the executable's protection layer. DC0 does
not analyse it further, and no round may: it is copy protection. Its functions are treated as doubtful too.

A doubtful function is **confirmed** when something independent references its entry:

- a call or jump from a trusted function (repeated to a fixed point) or from disassembled code;
- a data reference, or an aligned data word that holds its address (a vtable or RTTI slot, a function pointer);
- an export.

An unconfirmed function stays in the database with its pseudo-C. `--callers` / `--callees` leave it out unless you
pass `--all`, and lists mark it "(unconfirmed)". `rust/BENCHMARKS.md` "DC0" has the counts and a hand-checked
sample.

## Names in the database

- **Functions** keep Ghidra's `FUN_<address>` unless something names them: the exe's exports (`Apt*`), MSVC RTTI
  (Kynapse, `Kaim::`), Frostbite's reflection (below), or the spec / OPFOR names (`[DC0]` comments).
- **Classes**: a function sits in a class when it is in exactly one class's vtable (or in several, of which one is
  the ancestor of the rest by typeinfo.json's parents), or when it stores only that class's vtable (constructors,
  destructors). Vtables come from MSVC RTTI and from the reflection's `getType` (`mov eax, <class info>; ret`, in
  every reflected class's vtable; RTTI-REG-1, RTTI-FAC-1).
- **Types**: each typeinfo.json record is a structure (members at their offsets) or enum; a class's functions are
  `__thiscall` with `this` typed as its structure.
- **Spec names**: a declared name (`Class::method`, backticked, a table row, a constant) renames the function;
  words picked from a sentence give `spec_<words>`. Every cited address carries a `[DC0]` comment naming its rules
  and sources.

## Building or refreshing it (`bc2tools exedb run`)

Needs Ghidra 12.1.4 (`BFBC2_GHIDRA`, default `C:\Tools\ghidra_12.1.4_PUBLIC`) and a JDK (`JAVA_HOME`). The exe is only
read; the script refuses a database folder inside a git checkout.

```
bc2tools exedb run all --heap 7G --threads 4     import + analyse (about 25 min), plan, apply, discover,
                                                            confirm, export, index
bc2tools exedb run plan                          names (exedb extract-names) + type plan (exedb gen-types)
bc2tools exedb run apply                         ApplyTypes.java, ApplyNames.java (saved into the project)
bc2tools exedb run discover                      DiscoverFunctions.java (saved): orphan code, prologues
bc2tools exedb run confirm                       ConfirmFunctions.java: index\provenance.jsonl
bc2tools exedb run export --threads 4            ExportDb.java: pseudo-C + raw index + measure.json
bc2tools exedb run export --range 01250000-FFFFFFFF --timeout 4    a part again (64 KiB boundaries;
                                                            its functions_<FIRST>.jsonl wins over the whole run's)
bc2tools exedb run measure                       measure.json and gaps.jsonl only
bc2tools exedb run index                         the index: index\decomp.sqlite
```

After a spec change, `plan`, `apply`, `export`, `index` bring the names up to date (apply is safe to repeat;
discover is not: run it once, on the analysed project). DC0's own build ran the export in two ranges,
`00400000-0124FFFF` at 90 s per function and `01250000-FFFFFFFF` at 4 s: the doubtful range above times the
decompiler out.

| File | Does |
|---|---|
| `bc2tools exedb extract-names` | every exe address the spec (`spec/**/*.md`, with its rule id), the crash reader's symbols, OPFOR's research notes, battlefield-opfor's hook tables (and the retired OPFOR's with `--opfor <extracted copy>`), and an older Ghidra project name; names, conflicts |
| `bc2tools exedb gen-types` | `spec/typeinfo.json` as a Ghidra type plan (structures, enums, arrays) |
| `ghidra_scripts/ApplyTypes.java` | classes from RTTI and the reflection, functions into classes, the types |
| `ghidra_scripts/ApplyNames.java` | the names and `[DC0]` comments; where each address landed |
| `ghidra_scripts/ExportDb.java` | the pseudo-C (`pseudo\XXXX.c`, one file per 64 KiB), `index\functions.jsonl`, `index\measure.json` and `index\gaps.jsonl` (regions outside functions, unresolved jumps; threads 0: measure only) |
| `ghidra_scripts/DiscoverFunctions.java` | functions from orphan code and from prologues; `index\discovered.jsonl` |
| `ghidra_scripts/ConfirmFunctions.java` | how each function was found, the doubtful ones' references; `index\provenance.jsonl` |
| `ghidra_scripts/ExportSymbols.java` | the user and imported names of any Ghidra project, as JSON lines |
| `bc2tools exedb index` | `index\decomp.sqlite` (functions, calls, strings, cites, meta) |
| `bc2tools exedb <addr|name>` | the lookup |

The private folder's layout: `ghidra\` (the project `BFBC2`), `pseudo\`, `index\` (decomp.sqlite, names.json,
names_applied.jsonl, types_plan.json, types_report.json, discovered.jsonl, provenance.jsonl, measure.json, gaps.jsonl), `logs\`, `README.md`.

Rulings: decompile everything, Kynapse included (the clean-room rule was removed 2026-11-27). Never analyse or work
around the FLEXnet licence check (`Kaim::CMapBuilder`'s gate) or any copy protection, and never run the licence-locked
generator.
