Round LGPL-NOTICES (the licence notices name the XMA2 decoder bfbc2.exe really links).

### Changed
- The README's "Licence", RELEASING.md and the native release notes name the decoder's source as xenolith's `x360-xma` at tag `v0.3.1` (commit `21e6c93`), not `rust/bc2-xma`.
- Each published `bfbc2.exe` comes with `LGPL-2.1.txt` and `THIRD-PARTY-NOTICES.txt`: the decoder's licence, its source URL, tag and commit (read from `rust/Cargo.lock`), the suite's commit and how to relink. A release without them is published again.

### Removed
- `rust/bc2-xma`, the re-export shim of xenolith's `x360-xma` no crate used (XM-DEDUPE2); the LGPL's text is now `LICENSES/LGPL-2.1.txt`.
