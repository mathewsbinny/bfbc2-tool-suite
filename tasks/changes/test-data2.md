Round SUITE-NIGHT (the game tier; xenolith).

### Added
- `bc2tools test game` also runs battlefield-opfor's own game tier (`tools/game_tier.ps1` in the game copy) and xenolith's bundle round trip (`frostbite-core`, release) on the retail BFBC2's `menu` and `mp_005` bundles, from a xenolith checkout beside the suite (`XENOLITH_ROOT` names another). Tests that find no data are counted on the result line (`game tier: SKIPPED: <why>`); `--strict` makes them fail.
- xenolith: the bundle round trip test needs no variable on a machine with BFBC2 installed: `FROSTBITE_ROUNDTRIP_DIRS`, else the retail install's `menu` and `mp_005` folders (`BFBC2_RETAIL`, else the default install folder); without data it prints `game tier: SKIPPED: <why>` (`XENOLITH_GAME_TIER_STRICT=1` fails instead).
