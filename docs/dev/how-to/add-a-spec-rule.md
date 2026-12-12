---
title: Add a spec rule
type: how-to
audience: developer
status: current
owner: spec
last-reviewed: 2026-12-12
---
# Add a spec rule

Use this page when your change implements, tests or finds a fact about a format, the engine, the data model or one
of the suite's transforms. You get a numbered rule in `spec/`, backed by evidence, with the rule index regenerated
and checked.

## Before you start

- A built `bc2tools` (see [build and test](../tutorials/build-and-test.md)).
- The chapter the rule belongs in: `spec/formats/`, `spec/engine/`, `spec/model/` or `spec/transforms/`. The list of
  chapters is in [`spec/README.md`](../../../spec/README.md), section "Contents".
- For a rule that cites bfo or xenolith: their checkouts beside the suite, so the check can see the cited files.

## Steps

1. **Pick the id.** A rule id is `<AREA>-<SECTION>-<n>`: the area is the chapter's topic (`FBRB`, `DBX`, `XMA` ...),
   the section a part of it (`HDR` header, `DEC` decoding ...), and `n` the next free number in that section. Ids
   are never renumbered or reused. A wrong rule is corrected in place or marked **withdrawn**.
2. **Write the heading** at level 3 or 4, as `<ID>: <title>`:

   ```text
   ### FBRB-HDR-2: Header length
   ```

   A heading without an id is commentary, not a rule.
3. **Write the status line** directly below it:

   ```text
   Status: **verified** · Variants: PC, Xbox 360, BF1943
   ```

   The status says how far the rule is proven, and each needs at least one evidence item of its kind:

   | Status | Meaning | Needs at least |
   |---|---|---|
   | `verified` | a test checks it | one `[test: ...]` |
   | `implemented` | a reader or writer relies on it, no test checks it directly | one `[code: ...]` |
   | `observed` | seen on real files or in the executable; no code depends on it | one `[data: ...]` or `[exe: ...]` |
   | `inferred` | reasoned from other facts | one `[inferred: ...]` |

   `Variants:` is optional. Give it only when the rule does not cover every platform or game.
4. **Write the rule** in plain prose: what the files show ("is", "holds") or what the game requires ("must").
   Describe structure, counts and value ranges only, never EA content.
5. **Add the evidence** anywhere in the rule's body, as bracketed items:

   | Item | Points at |
   |---|---|
   | `[test: path::name]` | a Rust test `fn name` in that file |
   | `[code: path:line]` or `[code: path:first-last]` | the code that implements the rule |
   | `[data: ...]` | what was observed on real files, with counts |
   | `[exe: ...]` | a `BFBC2Game.exe` address or function |
   | `[inferred: ...]` | the reasoning |
   | `[doc: path:line]` | a document recording the finding; supporting only, counts toward no status |

   Paths are relative to the suite's root. Prefix `bfo:`, `xenolith:` or `private:` for those checkouts. Line
   numbers are those of your working tree.
6. **Tag the test.** A test can also cite the rule with a comment on its definition line or directly above it:

   ```rust
   // spec: FBRB-HDR-2
   #[test]
   fn read_header_refuses() {
   ```

7. **Regenerate the index.** From `<suite>`:

   ```powershell
   bc2tools spec --emit
   ```

   It rewrites the JSON shard of each changed chapter under `spec/rules/`, at the chapter's path
   (`spec/formats/fbrb.md` to `spec/rules/formats/fbrb.json`). Never edit the shards by hand.
8. **Check.**

   ```powershell
   bc2tools spec --check
   ```

9. Commit the chapter, the shard and the code or test in one commit.

## Check that it worked

`bc2tools spec --check` exits 0. To check the Markdown of one chapter alone, without the index:

```powershell
bc2tools spec --lint spec/formats/fbrb.md
```

`bc2tools spec --coverage` shows the rule counts per status and area, the rules without a test, and the tests that
cite no rule.

## If something goes wrong

| Symptom | Cause | Fix |
|---|---|---|
| a shard differs from what `--emit` writes | the markdown changed after the last emit, or a shard was edited by hand | run `bc2tools spec --emit` again |
| a status is not backed by its evidence | for example `verified` with no `[test: ...]` | add the evidence, or lower the status |
| a cited test or line does not exist | the test was renamed, or the file shrank | repoint the citation; re-check every citation of a file you restructure |
| a `spec: ID` comment names no rule | a typo, or the rule is not written yet | fix the id, or add the rule |
| a rule id in prose is not defined | the prose names a rule that does not exist | define it, or fix the id |

## See also

- [`spec/README.md`](../../../spec/README.md): the full rule format and the traceability index.
- `rust/bc2-devtools/src/spec.rs`: the checker's code and module documentation.
