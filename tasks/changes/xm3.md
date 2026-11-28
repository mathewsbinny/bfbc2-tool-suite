Round XM3: the suite's proven FbRB, DBX (binary, DbxEdit's XML and import), xml-instance and APT / BIGF readers and
writers now also live in xenolith's `engines/frostbite-core` (moved from `rust/bc2-formats` at commit 13f467a2, with
their tests and DbxEdit's recorded XML fingerprints), replacing xenolith's own rewrites, which corrupted data. The
suite's code is unchanged; it keeps its copy until it depends on xenolith by tag (task XM3B).

### Changed
- `tasks/registry.toml`: XM3 ready to merge (xenolith branch `xm3`, battlefield-opfor branch `xm3`); its follow-ups
  XM3B (the suite on `frostbite-core` by tag), XM3C (the other copied families) and XM3D (battlefield-opfor's BFBC1
  install re-run on the fixed writers) registered.
