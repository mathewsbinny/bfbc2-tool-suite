NavKit's builds of multiplayer levels without DICE path data keep their whole sampling box (round NAV-MP1).

### Fixed

- A multiplayer level without DICE path data is no longer cut to its spawns' box grown by 25 m (KYG-RECT-1, verified
  on the campaign levels only): the build keeps its sampling box, the combat areas + 50 m. On the stock MP maps the
  spawns' box had cut walkable ground inside the combat areas off the main network (MP_008: the main island inside
  the combat box 65,061 m2 against 100,854 without the cut, 6 spawn routes lost). Campaign and Onslaught builds are
  unchanged.
- NavKit's prepare, offline sampler and detailed-sector choice read an add-on's shared bundles unpacked beside
  sp_common and mp_common (`mp2_common`, `nam_common`, `ww2_common`: `bc2_navbuild::inputs::common_dirs`), so the
  objects of Cold War, Heavy Metal, the BFBC1 maps, Vietnam and the BF1943 maps get their collision. With only the
  two, nothing changes.

### Added

- `tests/botmeasure/navmp1_baseline.json`: the NavKit baseline of every multiplayer level (73 levels, 86 entries
  with the DICE head-to-heads), in the gate's format with build records (round NAV-MP1).
