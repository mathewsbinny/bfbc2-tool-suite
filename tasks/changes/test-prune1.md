The test suite is leaner and faster (round TEST-PRUNE1): the quick tier's test run went from about 327 s to about
174 s on the development PC, and the game tier's Rush sweep runs its levels side by side.

### Changed

- bc2-formats' `robustness`, `dbxedit_robustness`, `fbrb_robustness` and `writers` tests and bc2-shader's
  `forward_jumps` and `robust` tests are gone from the suite: they were byte-identical copies of xenolith's
  frostbite-core and x360-xenos-shader tests over the code the suite re-exports; the specification cites xenolith's.
- The editor's `inspect_parity` test is part of `inspector_parity`: the property trees, references and referrers are
  compared on the same load as the outliner, so each of the four levels is read once.
- The editor's screenshot-only tests (`asset_browser_screenshots`, `g4::screenshots`) are removed.
- The kill-at-every-step tests of the mod manager, `bfbc2 mods` and the map installer run their steps side by side;
  the Port Valdez Rush test leaves the every-stage checks to the game tier's sweep, which runs its levels side by side;
  the vegetation tests make each biome's terrain once.
