Round CRASH-GROUP-1 (the live runs' crash index, offline).

### Added
- `bc2tools crashes scan|list|show`: the live runs' crashes grouped by module, faulting address and exception code (host crash lines, minidump exception streams, results files' crash records), with first / last seen, sessions, rounds, the registry tasks naming the address, known fixes from `known.json` and evidence pointers by path and SHA-1; written to `_rounds/crashes/index.json` and `index.md`. How-to: `docs/dev/how-to/use-the-crash-index.md`.
