---
title: 0003. Retired tools are deleted and recorded once
type: decision
audience: developer
status: accepted
owner: tools
last-reviewed: 2026-12-12
decided: 2026-11-20
---
# 0003. Retired tools are deleted and recorded once

## Context
As the suite moved to one Rust workspace and one map editor, whole tool folders became superseded. Kept in place, they
confused readers and drew edits; placeholder folders for planned tools held nothing but a README.

## Decision
A retired or superseded tool is deleted from the tree, not archived inside it. One table,
[retired tools](../dev/reference/retired-tools.md), records each: what it was, when it retired, what replaced it and
the last commit that has it. No placeholder folders exist for planned tools; a plan is a task in the registry.

## Consequences
- A removal is a release note too: the CHANGELOG lists it, and a merge that removes something releases the next
  minor version (`CONTRIBUTING.md`).
- Retired Python inside a living tool is recorded in `rust/BENCHMARKS.md` and the CHANGELOG, not as a table row.
- Spec citations of a retired file use the `retired:` form and count toward no status.

## Alternatives considered
- An `archive/` folder in the repository: rejected; git history already keeps every file, and the documentation
  standard forbids archive folders under `docs/`.
