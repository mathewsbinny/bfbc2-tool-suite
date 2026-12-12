Round NAV-BAKE: causeway bakes for the console eras' MP levels (task nav-console-01).

### Fixed

- NavKit's prepare (`prepare_level`, `navkit prepare`) of a battlefield-opfor module level now unpacks the era's own
  common bundles (BF1943's `ww2_common` and `mp_common` overlay, BFBC1's `mp_common` overlay, Vietnam's
  `nam_common`) into `work\navkit\common\<era>\<name>`, in the order the level's stack in `cache\package.mft` loads
  them, and names them in the prepared level's `era_commons.json`. Before, only BFBC2's `sp_common` / `mp_common`
  were searched, so blueprints only an era's common holds lost their collision and destruction parts.
- `bc2-causeway` reads a level's era commons first (`bc2_navbuild::inputs::level_common_dirs`); BFBC2's own levels
  are unchanged.
- A level's terrain is found when its own `terrain-00.fbrb` lacks the height field (`bc2_navbuild::inputs::heightfield_of`):
  the bundle of the level its terrain is named after (mp_001sdm: mp_001's Dist terrain), that level's other modes
  (mp_009sr: mp_009cq's), then the `*_common` bundles beside the level first (BFBC1's terrains in `mp2_common`,
  nam_mp_002r's in `nam_common`). Before, 14 Package-only or rush levels were prepared and baked with no terrain.
