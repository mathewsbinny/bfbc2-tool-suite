---
title: 0004. One data root outside every repository
type: decision
audience: developer
status: accepted
owner: data
last-reviewed: 2026-12-12
decided: 2026-11-27
---
# 0004. One data root outside every repository

## Context
The suite, battlefield-opfor and xenolith work on tens of gigabytes of game copies, extractions, prepared levels and
scratch. Inside each repository that data mixed irreplaceable inputs with caches, was duplicated per project, and made
each consumer hard-code another repository's folders.

## Decision
All such data lives under one data root outside every repository, in fixed categories with one rule each, listed in
one registry and found through one resolver (`bc2_gamefs::data`). The root is `BFBC2_DATA`, else the settings file's
`data_root`, else `<projects>\_data`.

## Consequences
- Tools never compute a sibling repository's data path; they ask the resolver.
- `bc2tools data` checks and reorganises the root.
- The explanation is [the data root and its registry](../dev/explanation/data-root.md).

## Alternatives considered
- A `work` folder per repository: the state before; rejected for the three problems above.
