The shader-database merge takes the mesh-part names of every entry it takes (round CV1, spec SHDB-MRG-2): the root
cause of the Onslaught road-sign crash on Isla Inocentes (0x98BD6E, OPFOR's C1).

### Fixed

- `bc2_formats::shaderdb::merge`: an entry taken by a need that names the entry itself (`mesh/shader`) now brings its
  mesh's part names (before: the entry and none of its part names, so the drawn part had no vertex layout); a base's
  mesh entries left without part names that way get them from the donor; `finish` refuses a taken mesh entry whose
  mesh has no part name in the merged file (no DICE database has one).
- Onslaught stage 7 (`bc2_install::onslaught::shaders`) also needs every mesh the level reaches through references
  (the shader audit's closure): ONS_MP_004's 40 km/h and stop signs and their Banger meshes are merged (10 entries,
  56 mesh-part names) with the other placed objects that had no entry.
- The Onslaught shader audit reads a partition with no XML from its DBX, counts a pair covered only when its mesh has
  part names, and no longer skips the 40 km/h sign.
