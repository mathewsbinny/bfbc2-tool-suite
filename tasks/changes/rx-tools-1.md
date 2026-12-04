The render-QA tools work on battlefield-opfor's install (round RX-TOOLS-1): its `engine\` and `modules\` levels are
drawn from their bundles in place, with nothing unpacked by hand.

### Added

- `bc2_render::level`: a level of any root ready to draw - its placed things read as the editor reads them (the
  editor's prepared copy made when missing, `levelprep::find_registered`, Dist levels included) and its world loaded
  from the prepared folders or the bundles in place. The examples' and tests' `common` module uses it.
- `bfbc2 renderqa world <level>...`: each level drawn whole on Direct3D 11 from three views, with each view's draws,
  refused draws, coverage and non-finite pixels in `results.json`.
- `bc2_render::weather::of_level`: a level's own weather (its partition's weather entity, else the first that reads
  among the `weather/` partitions it references); renderqa lights a level with it when `--weather` is not given.
- Instanced-only parts (undergrowth) are drawn: their `StreamInstancing*` layout and instanced program, placed once
  by their stream-1 world rows (`frame::instance_data`, float or half rows) with `DrawIndexedInstanced`. The
  Direct3D 9 device refuses them (stream frequency not set).
- The `entry_probe` example lists the mesh parts' layout names holding its substring.

### Changed

- renderqa without `--stage` on a level with no prepared folders reads its bundles in place, as the root's registry
  stacks them (`cache\package.mft` and `modules\`); the shared `navkit\common` folders alone no longer count as
  prepared. `patches` takes the level's own terrain (its TerrainEntityData) when `--terrain` is not given.
- renderqa reads a weather folder by its weather entity when it has no `settings/system` (BF1943's `weather/<level>`).

### Fixed

- A draw whose input layout the Direct3D 11 device refuses is recorded (`Rendered::refused`, renderqa's
  `refused:` notes) and the frame goes on; one refused layout used to abort the whole render.
