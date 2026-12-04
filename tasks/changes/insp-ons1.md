The map editor's ONS_MP_004 reference follows the console Onslaught port again (round INSP-ONS1).

### Changed

- `bc2-editor`'s `inspector_parity` compares ONS_MP_004 again. Its old recording (7,100 entities) was Napisal's PC
  Onslaught level: the Linux server's MP_004 gameplay plus his hand-placed layer. The game copy now holds the console
  Onslaught port (OR13, 6,575 entities: DICE's Xbox ONS_MP_004 gameplay on the Linux server level). The reference
  (`tests/data/inspector_ons_mp_004.json.gz`, `inspector_props_ons_mp_004.json.gz`) is re-recorded from the editor's
  load of the port. The skip for onslaught-module levels is removed.

### Added

- `inspector_parity::record_reference_from_the_editor` (ignored; `BC2_RECORD_INSPECTOR=<level>`): writes a level's
  outliner and property-tree references from the editor's own load, in the retired Map Inspector's format.
