Round WW2-BOT0: the design for bots on the WW2 (Pacific War) levels, with no code changes.

### Added
- Registry: WW2-BOT0 and 15 rounds under WW2-NAV / VEH-AI, about 49.5 agent-hours: WW2-NAV1, WW2-AIKITS, WW2-SEA1,
  WW2-AIR1, WW2-GND1, WW2-PLAN1, BOTM-MM1, WW2-DRIVE1, WW2-FLIGHT1, WW2-RE1, WW2-CRADLE1, WW2-BOTS1, WW2-LIVE1,
  WW2-LEARN1 and WW2-KYBOAT. They cover boat and air side-file worlds, Kynapse vehicle worlds for the ground vehicles,
  the multimodal planner, the run-time followers, the decision layer and the measurement gate. The rounds sit in the
  `later` lane after the BFBC2 bots core, except WW2-KYBOAT, which stays on hold. The user's decisions are recorded on
  the tasks.
- Registry: WW2-CRADLE1 is a defect: a bot driver cannot release a landing craft from its carrier cradle.
