Round BOT-18a: ground cover for the bots' concealment layer (task bot-18, part 1).

### Added

- `bc2-causeway` scene: the terrain's undergrowth as causeway's ground-cover input (`GCOV`): per 1 m cell the
  undergrowth type that hides best and its weight, from the visual terrain's patch shaders (`UgMesh` density, mask
  window, view distance), the mask atlas and each mesh's LOD0 bounds, blended as the game's `UgMaskShaders` blend the
  layers. causeway bakes it into the `.cwnav`'s concealment layer (`CONC`). The scene's META gains a `ground_cover`
  line (types, cells, the layers left out) and `bc2tools causeway scene --json` a `ground_cover` object. Levels
  without undergrowth keep their scene bytes (adapter still `scene-3`).

### Changed

- `bc2-causeway` pins causeway d825101 (was 83a8aad).
