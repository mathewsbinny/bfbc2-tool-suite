The renderer draws the sky as the PC weather renderer feeds it, and emitters as particles with a level's own
emitter programs (round RX-REND1: RX-BF43-12, RX-TOOLS-3).

### Added

- `bc2_render::sky::values` writes all of `EnvironmentMain`'s constants the way the engine's main pass does
  (0x00BDDA10), by field: the sky, sun and cloud layer, the volumetric plane, the panoramic layer's UV ranges in
  radians, `g_viewDistance`, `g_zFadeParams` and `g_depthFactors` from the camera (`SkyView`). `sky::load_view`
  binds the engine textures (`DepthBuffer`, the panoramic texture and alpha, `g_volTexture`) and the engine's two
  LUTs (`sky::luts`: the Henyey-Greenstein and elliptic Gaussian tables made at 0x00BE33C0), so BF1943's translated
  volumetric sky programs draw; the level view hands the LUTs to the device (spec RNDR-SKY-2, RNDR-SKY-4).
- `examples/sky_view.rs`: a level's sky alone on Dx9, Dx10 and Dx11, three views, the APIs compared.
- `examples/emitter_view.rs`: an emitter template drawn as a snapshot of particles with the level's
  `Systems/Emitter/Shaders/*` programs on the layout the engine picks per API (0x00BC2F50: VTex on Dx9,
  ShaderFragment on Dx10 / 11), its template vectors and globals fed as 0x00BBE700 / 0x00BBF950 do, with a
  `--factor` for the vertex-shadow input (the A/B of the VTex ruling), the camera's columns and inverse view that
  the soft edge needs (0x00BBF950), programs picked by layout key, `--depth` for the bound depth (spec RNDR-EMIT-1).
- The sky dome carries the engine's cloud-shell attributes (0x00BE2040): the shell's thickness, the earth's normal
  and the top hit's coordinates in `TEXCOORD1` - `TEXCOORD3`, which BF1943's translated programs read
  (RNDR-SKY-1). `sky_view --mesh` draws a level's skydome mesh in front of the sky; `--shaders` dumps the programs.
- `sky::load_view` names a translated program's textures by its reflection names when the block's engine-name map
  (which names DICE's points) has none.

### Fixed

- `weather::read_system` reads every part of the state before it fails on one, so bundles read in place fetch them
  in one round: the sky's partition was left unread when the rounds ran out and the sky drew black but for the
  sun's halo.
