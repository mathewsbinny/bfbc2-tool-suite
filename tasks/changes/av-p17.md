The asset viewer's Menus & HUD (APT) panel (round AV-P17): any menu or HUD movie, PC or Xbox 360, read-only.

### Added

- `bc2_menu::aptview`: an APT movie (BFBC2 PC; BFBC1 / BF1943 / Onslaught Xbox 360, either byte order) read for
  viewing: the timelines, frame labels and items and a frame's display list; the characters with their `.geo`
  geometry; every action stream disassembled; the functions with their DefineFunction2 register count and flags and
  the exchanged-header check (APT-CODE-8, FIX6's V1); the constant pools; the extern reads and writes, FSCommands
  and events flagged registered / host / unbound against BFBC2Game.exe's name table and XBM34-0's census; the
  strings, localization keys and platform compares; a compare of two movies (functions, engine names, labels,
  strings). Plain-word errors for files that are no movie.
- `bfbc2 aptview <movie> [--compare <movie>] [--exe ...] [--census ...] [--lang ... | --loc ...] [--frame n]
  [--json <out|->]`: the panel's data as a summary or JSON.
- The editor's APT panel (`bc2-editor` `assetview/apt`): Overview, Timeline (a frame scrubber, labels, the stage drawn
  from the movie's geometry), Characters, Code, Engine, Strings and Compare tabs with help text, in the suite's
  design language; a `ViewerPanel` hook for the asset viewer's framework (AV-CORE).
- Spec APT-VIEW-1 (place-object flags are PlaceObject2's), APT-VIEW-2 (the exchanged DefineFunction2 header),
  APT-VIEW-3 (an engine name's status on the PC).

### Changed

- The exe's extern / FSCommand table reader (`aptrefs`' `extern_table` / `getter_cases`) moved into the library,
  `bc2_menu::apttable`; `bfbc2 aptrefs` prints the same.
