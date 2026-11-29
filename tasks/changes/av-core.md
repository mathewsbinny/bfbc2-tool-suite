The asset viewer starts (round AV-CORE): one viewer for every kind of asset, in the map editor's Asset preview, for
the conversion audit and for modders checking their own assets against the stock ones they replace.

### Added

- Map editor, Asset preview: tabs above the preview - Preview, then the asset viewer's panels for the asset's kind
  (built panels in ink, planned ones faint, each with its task on hover). An Open box opens any asset of the game copy
  by name, or a file (your own, a converted one, an Xbox 360 source); a texture in the preview's materials list opens
  with Inspect. Each panel shows plain facts, its checks with their answers (pass, fail, warn, info, not run; the rule
  and audit check on hover) and its tables.
- Asset viewer P1, Geometry & LODs: parts, counts, every part's vertex layout, the part / layout / span / DICE
  strides, the part lists, the bounds from the vertices and the LOD chain from the mesh set; checks for the header,
  the kind word, indices and vertex windows, list topology, layouts present, part stride = layout stride, DICE's
  16-byte stride rule (SHDB-LAY-3), PC formats, the mesh set's record of this LOD and its bounds.
- Asset viewer P2, Textures by channel: format with how the game uses it (19 / 20: BC3 normal maps), header and level
  sizes, mips with their coherence, R / G / B / A views and the normal as the game reads it (x alpha, y green, z
  rebuilt), unit-disk share read as BC3 against BC5.
- Compare mode (P13's skeleton): a second source by name, by file, or the game copy's asset of a file's name (the
  stock asset a mod replaces). P1 compares the part table, the indices (after byte order, width and strips), the
  strides and bytes against a PC twin, the decoded vertices and the mesh sets; P2 the header, the bytes (against an
  Xbox source: the converter's output reproduced, TEX-4) and the decoded channels (PSNR), with the two pictures and
  their difference side by side. The Compare panel gathers the compare checks and puts the facts side by side.
- `bfbc2 assetview <asset> [--panel <p>|all] [--against <asset>] [--layouts <db>] [--json] [--out <file>]`: the same
  panels and checks without the window, as text or JSON (for AUD-CV2's batch audit); `bfbc2 assetview panels` lists
  the panels by kind. Exit code 1 when a check fails.
- Spec rule SHDB-LAY-3: DICE's PC stream-0 stride rule (round AUD-FIX1's measurement).
