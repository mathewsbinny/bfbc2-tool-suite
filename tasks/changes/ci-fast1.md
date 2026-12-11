Round CI-FAST1: the same CI checks in less time.

### Changed
- `checks.yml` no longer makes a release build of `bfbc2.exe` only to run `--version`, `bc2tools tasks --check` and `bc2tools spec --check`: it uses the dev-profile binaries `cargo test` builds anyway. The tests link with rust-lld. The per-group clippy loop reads bc2-cli's tool groups from cargo metadata. Every cargo command but fmt runs with `--locked`.
- `native.yml` runs after a successful checks run on a push to `main` (or by hand, for a commit whose checks passed) and only builds and publishes `bfbc2.exe`; it no longer repeats fmt, clippy and the tests.
