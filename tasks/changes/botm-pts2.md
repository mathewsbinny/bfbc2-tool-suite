### Fixed

- `bfbc2 botmeasure`: a level XML's objectives now include Vietnam's M-COMs (`mp_objective_vietnam_01`) and BFBC1's
  Gold Rush crates (`Objects/Objects/MPobjective/MPobjective`), which were missed; an M-COM is what the game marks
  as one (its events reach the arm / defuse interaction, or an M-COM blueprint in any case), and each gets its Rush
  stage from the level's own stage logic, so Rush stage advances are measured from the level XML too
  (BOTM-PTS-4).

### Added

- `tests/botmeasure/botmpts2_baseline.json`: Vietnam Rush / Squad Rush and BFBC1 Gold Rush measured on their
  M-COMs and crates (round BOTM-PTS2).
- `bfbc2 botmeasure`: on Rush the level XML's spawns get their stage and team from the same stage logic (the spawn
  bases and soldier spawns each stage's counters enable and disable), so each stage's spawns are routed only to that
  stage's M-COMs (BOTM-PTS-4).
