---
title: Decision records
type: readme
audience: developer
status: current
owner: docs
last-reviewed: 2026-12-12
---
# Decision records

One record per standing decision: the context, the decision, its consequences and the alternatives turned down.
Read the records before you change something they cover. Records are numbered and never renumbered; a decision that
changes gets a new record, and the old one is marked `superseded`.

## Records

| Record | Decision |
|---|---|
| [0001](0001-rust-is-the-suites-only-language.md) | Rust is the suite's only language |
| [0002](0002-mit-licence-with-the-xma-decoder-behind-a-feature.md) | the suite is MIT; the LGPL XMA decoder links only through a feature |
| [0003](0003-retired-tools-are-deleted-and-recorded.md) | retired tools are deleted and recorded once |
| [0004](0004-one-data-root-outside-every-repository.md) | one data root outside every repository |
| [0005](0005-the-map-editor-edits-existing-maps-first.md) | the map editor edits existing maps first, for public modders |
| [0006](0006-stock-maps-are-never-overwritten.md) | stock maps are never overwritten; an edit exports as a new level |
| [0007](0007-a-map-project-holds-data-only.md) | a map project holds data only, never game content |
| [0008](0008-game-modes-are-data.md) | game modes are data, and era and mode are project settings |

battlefield-opfor's records cover the product (`docs/decisions/` in that repository).
