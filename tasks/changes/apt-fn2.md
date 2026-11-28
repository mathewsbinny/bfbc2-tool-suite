### Fixed
- xenolith's Xbox-to-PC APT conversion swaps DefineFunction2's register count and flags as two 16-bit fields instead of one 32-bit word, so converted movies no longer have them exchanged (spec rule APT-CODE-8).

### Added
- Patch-site table: lf.ui.sp_f9caa0_guard (0x00F9CAA0, the BF1943 icons_data null-group guard).
