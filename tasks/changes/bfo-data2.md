The data only Project OPFOR had (the navsample recordings, the Onslaught builds, Napisal's backup) is read from the
data root (round BFO-DATA2).

### Changed

- The NavKit tools (navkit, navbuild, navair, navnaval, navvehicle, navwater_mesh, parity rows) read the in-game
  samples from `<root>\work\navsample`, else from the registered `opfor-navsample` set's home, so a battlefield-opfor
  root (which has no `work\navsample`) finds them; `bc2_gamefs::game::samples_dir`.
- The Onslaught console stages read the builds from `<root>\work\onslaught`, else from the registered
  `opfor-onslaught-builds` set's home (`bc2_install::onslaught::builds`).
