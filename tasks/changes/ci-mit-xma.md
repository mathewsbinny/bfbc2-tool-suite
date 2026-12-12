Round CI-MIT-XMA (the MIT-only check aimed at the decoder bfbc2.exe really links).

### Fixed
- checks.yml's mit-only job looked for `bc2-xma`, which no crate has linked since TEST-PRUNE2 (bc2-convert's `xma` feature links xenolith's `x360-xma`). It now checks `x360-xma` by name and every linked crate's declared licence: the MIT-only bfbc2.exe links no GPL-family licence without a non-GPL alternative, and the default one links `x360-xma` (LGPL-2.1-or-later) and no other.

### Added
- `rust/bc2-cli/tests/licence_mit_only.rs`: the same rule in `cargo test` (`cargo tree` with and without the `xma` feature).
