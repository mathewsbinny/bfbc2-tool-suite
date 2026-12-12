---
title: Read the logs
type: how-to
audience: modder
status: current
owner: tools
last-reviewed: 2026-12-12
---
# Read the logs

Use this page when a `bc2tools` command failed and you want the details, or when you report a problem. You find the
day's log of the tool that failed and the lines of your run in it.

## Before you start
- The name of the tool that failed, for example `dbxedit`, `fbrbtool` or `navkit`.

The `bc2tools` file and level tools keep a log: `dbxedit`, `fbrbtool`, `shaderdb`, `culltree`, `stockmp`, `navkit`
and the other navigation tools, the console readers and the BF1943 importer, among others. The map editor,
`mapexport.exe`, `prepare_level`, `doctor` and `settings` keep none: they print what went wrong in their window or
on the console.

## Steps
1. Open the log folder:

   ```powershell
   explorer "$env:LOCALAPPDATA\bfbc2-tool-suite\logs"
   ```

2. Open the file named `<tool>-<date>.log` for the tool and the day, for example `dbxedit-2026-12-12.log`. A big day
   goes on in numbered parts: `dbxedit-2026-12-12.1.log`, `dbxedit-2026-12-12.2.log` and so on. The highest number
   is the newest.
3. Find your run by its time. A run starts with a line that names the tool and its arguments. For example, a
   `dbxedit` run:

   ```text
   2026-12-12 14:03:51,208 INFO    --- dbxedit started (in process): check mp_005.dbx ---
   2026-12-12 14:03:51,208 ERROR   ...
   ```

   Each line has a time stamp, a level (`INFO`, `WARNING`, `ERROR`) and the message.

## Check that it worked
The lines below your run's start line belong to that run. When a tool fails, the console shows the cause, what to do
and the log file's path, and the log holds the full details.

## If something goes wrong
| Symptom | Cause | Fix |
|---|---|---|
| The folder or the day's file is missing | the tool keeps no log, or it has not run that day | see the list of tools above |
| An older day's log is gone | the folder keeps each tool's 20 newest days, within size caps | look in the archive folder below |

Old logs are not lost. When the folder is pruned, the removed logs are first zipped into
`%LOCALAPPDATA%\bfbc2-tool-suite\logs-archive\`. The caps are in [settings and caches](../reference/settings-and-caches.md).

## Report a problem
Send the log file, together with the output of `bc2tools doctor`. The doctor's report hides your user name and PC
name. A log file holds the paths you passed to the tool, so check it for anything you do not want to share.

## See also
- [Exit codes](../reference/exit-codes.md)
- [Settings and caches](../reference/settings-and-caches.md)
