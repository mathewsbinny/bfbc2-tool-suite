---
title: Suite documentation
type: readme
audience: modder, developer
status: current
owner: docs
last-reviewed: 2026-12-12
---
# Suite documentation

Every page of the suite's documentation, by reader and by type. Modders start under "Use the suite"; contributors start
under "Develop".

## Use the suite

### Tutorials
- [Get started with the suite](user/tutorials/getting-started.md): build the programs and open a level.
- [Edit your first map](user/tutorials/edit-your-first-map.md): change a stock map and export it as a new level.

### How-to guides
- [Prepare levels](user/how-to/prepare-levels.md)
- [Export a map](user/how-to/export-a-map.md)
- [Read the logs](user/how-to/read-logs.md)

### Reference
- [bc2tools commands](user/reference/bc2tools-commands.md)
- [Map editor](user/reference/map-editor.md)
- [Settings and caches](user/reference/settings-and-caches.md)
- [Exit codes](user/reference/exit-codes.md)

### Explanation
- [The data root](user/explanation/data-root.md): where prepared levels, caches and logs go.

## Develop

### Tutorials
- [Build and test the suite](dev/tutorials/build-and-test.md)

### How-to guides
- [Add a spec rule](dev/how-to/add-a-spec-rule.md)
- [Register a task](dev/how-to/register-a-task.md)
- [Add a CHANGELOG fragment](dev/how-to/add-a-changelog-fragment.md)
- [Use the crash index](dev/how-to/use-the-crash-index.md)

### Reference
- [Retired tools](dev/reference/retired-tools.md)
- [Kynapse navigation data](dev/reference/kynapse-navigation-data.md): DICE's `.hpd` path data.
- Formats, the evidence behind the spec's format chapters:
  [Xbox 360 and PC resource formats](dev/reference/formats/console-convert.md),
  [binary DBX](dev/reference/formats/dbx.md), [shader databases](dev/reference/formats/shaderdb.md),
  [Xenos shaders](dev/reference/formats/xenos.md).
- [DICE's gameplay placement](dev/reference/dice-gameplay-placement/README.md): the study behind the map editor's
  layout warnings.
- The crates: [rust/README.md](../rust/README.md); the decompiled-database tool: [tools/exedb](../tools/exedb/README.md);
  the design system: [design/project](../design/project/README.md).

### Explanation
- [Architecture of the suite](dev/explanation/architecture.md)
- [The data root and its registry](dev/explanation/data-root.md)
- [Map editor architecture](dev/explanation/editor-architecture.md): code and the spec cite its section numbers, so they
  stay.

### Decisions
- [Decision records](decisions/README.md)

## The specification
`spec/` is the normative rule corpus: formats, the engine, the data model and the suite's transforms, each rule with
its DICE evidence. Its index and grammar are [spec/README.md](../spec/README.md); `bc2tools spec --check` checks it.
The format pages above are evidence records the spec cites by line: edit them line-neutrally, or re-line the citations
in the same commit.

## Generated and records
Written by tools or appended only; never edit them by hand.
- `ROADMAP.md` below its marker and `tasks/board.json`: `bc2tools tasks`, from `tasks/registry/`.
- `CHANGELOG.md`: `bc2tools tasks merge`, from the fragments in `tasks/changes/`.
- `spec/rules/`: `bc2tools spec --emit`. `spec/CENSUS.md` and `spec/engine/typeinfo/` are frozen until a Rust
  generator exists.
- `docs/dev/reference/dice-gameplay-placement/distributions.md` and `rules-check.md`: frozen output of retired scripts.
- `rust/BENCHMARKS.md` and `rust/BENCHMARKS_ARCHIVE_1.md`: the measurement and proof log, appended per round.

## Conventions
The pages follow the documentation standard: Diátaxis types, YAML front matter, kebab-case names
(`CONTRIBUTING.md`, "Documentation"). Decompiler-derived research is private and is cited only as `private:...`
(`tools/exedb/README.md`). battlefield-opfor documents the product; the suite cites it as `bfo:docs/...`.
