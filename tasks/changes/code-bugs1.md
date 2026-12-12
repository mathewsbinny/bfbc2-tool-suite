Round CODE-BUGS1 (five code bugs from DOCS-STD1b; battlefield-opfor and the suite).

### Added

- `bc2tools patch-sites --rust <out.rs>` (`bc2-devtools::patch_sites`): the patch-site table's applied exe sites as
  the Rust module battlefield-opfor vendors (`crates/opfor-host/src/patch_sites.rs`), the retired
  `spec/probes/patch_sites.py --rust` output line for line. battlefield-opfor's `tools/regen_patch_sites.ps1` calls it.
