Round CONC-ALL: every causeway bake carries its concealment layer.

### Fixed

- `bc2-causeway` ground cover on the Package levels (the `bc1_*`, `mp_sp_*` maps and the Package modes of the `mp_*`
  levels): their bundles are deltas over the registry's targets, so the visual terrain, the mask-tile atlas and the
  undergrowth meshes are now read through the level's terrain and level stacks (`bc2_scene::levelprep::Stack`), as
  the game resolves them, not from the level's own bundle unpack alone. `BC2_CAUSEWAY_GROUND_FROM=unpack` gives the
  old reading for comparison.
- `bc2-causeway` ground cover on rule layers (Battlefield 1943's grass: Guadalcanal's `CG_Grass1`, Wake's
  `Wake_Grass`): the patch shader's `UgMaskShaders` pixel shader is read from the level's `Shaders/Dx9_Single.res`
  and run per cell (`src/ugmask.rs`, a shader model 3 interpreter over the heightfield and the mask-tile atlas), so
  the slope rule compiled into it gives the weight. Shaders whose layers all resolve keep the layer walk
  (`BC2_CAUSEWAY_UGMASK=all` runs every shader, to compare). `GC_Destr` / `Wake_Destr` are destruction layers.

### Changed

- The scene's META `ground_cover` line is always written: `none: <why>; ...` when the scene has no ground cover, so
  causeway's empty `CONC` says why; it also names where each input came from. `bc2tools causeway scene --json` gains
  `ground_cover.none`.
- `bc2tools causeway bake` fails when the written `.cwnav` is a stale bake (no `CONC`).
- `bc2-causeway` pins causeway 261123d (`.cwnav` 1.6: `CONC` in every file; the planner's island crossings).
