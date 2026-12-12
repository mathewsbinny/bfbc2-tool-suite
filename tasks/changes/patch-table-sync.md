Round PATCH-TABLE-SYNC (the patch-site table against battlefield-opfor's vendored copy).

### Added

- `bc2tools patch-sites --check [--bfo <checkout>] [--strict]`: the retired probe's table checks (MOD-SITE-1) and,
  with battlefield-opfor's checkout, that its vendored `patch_sites.rs` is exactly the table's (MOD-SITE-4); CI's
  checks job runs it against bfo's main.
- `spec/engine/patch_sites/levelfix_bfo.toml`: the 21 level-fix sites bfo's host applies that the table never
  recorded (not yet audited).

### Changed

- The patch-site table: 256 records bfo retired by hand are `retired` with the reason (`retired`, `superseded_by`);
  `lf.ui.movie_part_probe` holds a `pending` note and stays out of the generated module until a decision.
- levelcheck names the guards bfo still applies (levelfix_bfo.toml in, the retired ones out).
