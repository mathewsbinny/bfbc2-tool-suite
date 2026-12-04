The specification no longer needs a Project OPFOR BFBC2 checkout: its 407 `opfor:` citations (in 30 spec files)
name either battlefield-opfor's copy of the same code or a fixed OPFOR commit.

### Added

- `bc2tools spec`: the pinned citation form `opfor@<commit>:path` (`[code: opfor@5d0feba23202:src/dll/gear.cpp:12]`),
  read from OPFOR's repository with `git cat-file` at that commit (`BFBC2_OPFOR_ROOT`, else beside the suite); without
  the repository `--check` counts these citations and skips them, as it does `private:`. A unit test covers it.

### Changed

- Spec: 17 citations of OPFOR's menu patches and of module hooks battlefield-opfor's Rust host carries over (the same
  address, bytes and behaviour: offline scoring, the Pacific minimap and award stings, the main-menu dispatcher, the
  multiplayer-maps builder, the reference-reader and texture-binding guards, the offline identity, `force_ai`,
  `sector_offsets`, the kill probe) re-cited at `bfo:`; the other 390 pinned to OPFOR commit 5d0feba23202. No rule's
  status changed.
- `bc2tools spec`: the unpinned `opfor:` form (OPFOR's working tree) is now refused.
