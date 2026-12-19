### Changed
- `bc2-causeway` pins causeway fdae05d (was bb625f4; baker navmesh-5). The infantry class jumps 0.95 m (BFBC2's
  `JumpHeight`), so bakes carry jump links over low walls; no class sets `CLASS_PRONE` (BFBC2 has no prone), so
  prone-only crawlspaces are not walkable.
