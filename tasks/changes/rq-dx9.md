The offline renderer draws the game's Dx9 (shader model 3) programs as well as Dx10 / 11, and holds the APIs' pictures
against each other (round RQ-DX9).

### Added
- `bfbc2 renderqa render|patches|apicompare ... --api dx9|dx10|dx11`: renderqa's views drawn in Rust on Direct3D 9Ex
  (Dx9) or 11 (Dx10 / 11), from a level's prepared folders or bundles read in place (`--stage <bundle.fbrb>`);
  `apicompare` writes each entry's two APIs and their difference into `<mesh>.png` and SSIM / IoU / PSNR per view
  into `results.json` (exit 1 under `--ssim` / `--iou`); `patches --at x,z|centre` draws a level's terrain patches.
- `bc2-render`: the Direct3D 9Ex device (`d3d9`), the Dx9 shader reader (`dx9`: constant tables, `texkill`,
  `D3DVERTEXELEMENT9` inputs, 8-byte sampler records), Dx9 terrain patches (height stream), `qa` (views, compare).

### Fixed
- Normal maps of texture formats 19 / 20 are read as BC3 (x in alpha, y in green), as the game makes them, in both
  Dx11 harnesses (`bc2-render`, `shaderview.cpp`); they were read as BC5, every normal's x as 1 (spec RNDR-DX9-7).