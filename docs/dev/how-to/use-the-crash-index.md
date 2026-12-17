---
title: Use the crash index
type: how-to
audience: developer
status: current
owner: tools
last-reviewed: 2026-12-17
---
# Use the crash index

Use this page after a live run that crashed, and before you diagnose a crash. The crash index groups every live-run
crash by module, faulting address and exception code. You find out whether the crash is already known and which
task or round owns it. If it is known, you add your occurrence instead of starting a new investigation.

## Before you start

- A built `bc2tools` (see [build and test](../tutorials/build-and-test.md)).
- The rounds folder (`_rounds`) with the live runs' evidence: session folders with host logs, `session.json`,
  minidumps (`*.dmp`) and results files. `bc2tools` finds it from the working folder. Otherwise pass
  `--rounds <dir>` or set `BFBC2_ROUNDS`.

## Steps

1. **Keep the evidence in the round's folder.** Leave the host log (or its crash slice), the session's
   `session.json` and the dumps under `_rounds\<round>\`, preferably in `sessions\<session>\`. The index points at
   these files by path and hash. It never copies, moves or deletes them.
2. **Rescan:**

   ```powershell
   bc2tools crashes scan
   ```

   It reads every live run under the rounds folder and rewrites `_rounds\crashes\index.json` and `index.md`. A
   rescan takes a few seconds, and unchanged dumps are not hashed again. The scan skips the round named in
   `LIVE.lock` while its live run is in progress. Pass `--include-locked` to read that round too.
3. **Find your crash:**

   ```powershell
   bc2tools crashes list
   bc2tools crashes show 0x006C4802
   ```

   `list` prints the fatal groups, with the most sessions first. Add `--all` to include the first-chance-only
   groups. `show` takes a group id (`frostbite.bin!0x006C4802:C0000005`) or an address. It prints the group's
   status, its tasks and rounds, the top of the stack, the hook nearest the fault, and every occurrence with its
   evidence paths. Add `--json` to either command for machine-readable output.
4. **Act on the status:**
   - `tracked`, `fix-in-train`, `known`: someone already owns it. Name the group id in your results.json and don't
     open a new investigation.
   - `done-task`, `recurred-after-done`, `regressed`: the crash was fixed, or a finished task named it, and it
     came back. Report it against that task.
   - `follow-on`: the line repeats an earlier crash of the same run. Look at that crash's group instead.
   - `parked`: the crash is in a game outside the current release scope. `status_before_park` keeps the status it
     had before.
   - `open`: it is new. Diagnose it (agent_rules.md, "Diagnose every hang or crash").
5. **Record what you learn** in `_rounds\crashes\known.json`. This is the only hand-kept file. The scan reads it
   and never writes it:

   ```json
   {"groups": [
     {"id": "frostbite.bin!0x006C4802:C0000005", "status": "fix-in-train", "fix": "EXIT-CRASH-FIX",
      "rounds": ["EXIT-CRASH-RE"], "diagnosis": "one line", "fixed_on": "2026-12-18"}
   ]}
   ```

   Use `"address": "0x..."` instead of `id` to match every code at that game-image address. A group whose status
   is `fixed` and that is seen after `fixed_on` reads `regressed`. Rescan after you edit the file.

## How groups are formed

- **Evidence:**
  - the host's `CRASH code=... eip=...` lines in `*.log` files, `session.json`'s `crash_lines` and any JSON string;
  - the exception stream of each minidump;
  - results files' `crash_eip` and `crash: {code, eip}` records.
- **Group key:**
  - an address inside the game image (`frostbite.bin`, 0x00400000-0x01D20000) is kept absolute;
  - a DLL address becomes module plus offset, so a relocated DLL still groups;
  - an unnamed DLL address takes a base that other evidence showed.
- **Events and occurrences:**
  - one crash seen in several copies is one event: a host line is identified by its text (the registers make it
    unique), a dump by its SHA-1;
  - an occurrence is one session's events of one group;
  - a crash line that follows another one in the same log is marked `follow_on`. This is the engine's re-raise
    after the first fault, not a crash of its own.
- **Dump kinds:** `fc*.dmp` files are procdump's first-chance dumps. The fault they show may have been handled, so a
  group with only those is listed under "first-chance faults only".
- **Status without a `known.json` entry:** it comes from the suite's task registry (`--suite <dir>`, else
  `BFBC2_SUITE`, else `bfbc2-tool-suite` beside the rounds folder):
  - `tracked`: an open task names the address;
  - `done-task`: only finished tasks name it;
  - `recurred-after-done`: only finished tasks name it, and the crash was seen after the latest one's `done` date;
  - `open`: no task names it.
- **Other links:** `mentioned_in` lists the other rounds whose JSON files name the address.

## If something goes wrong

- **`no rounds folder`:** run from inside the rounds folder or a checkout beside it, or pass `--rounds`.
- **`run bc2tools crashes scan first`:** `list` and `show` read `index.json`. Run `scan` once.
- **A dump counted under `dumps_without_exception`:** it is a hang or manual dump with no exception stream. It
  isn't grouped. Read it with a debugger.
