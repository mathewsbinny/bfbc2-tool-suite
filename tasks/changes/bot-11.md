Round BOT-SQ1 (squad groundwork for BOT-11 / BOT-12, offline; nemesis e85b1e5+, causeway pin, battlefield-opfor).

### Added
- nemesis: the game's squads as squad nodes under one commander per team (any number of teams); the team plan turned into squad orders with a 20 s hysteresis; a human leader's order overrides the plan; only a squad's own leader orders it (B3); a bot leader hands the lead to a joining human (B2); followers weigh the order against survival, combat, kit duty and claimed requests; a per-team request board (one claim per request).
- battlefield-opfor: the MP bots join the game's squads (0x54F430) and get leaders (0x548E60); squad orders are read per member (+0xB8C / +0xB90 / +0xD78); teams 1..4; `[dev] bot_squad_lead_to_human`, `bot_teams`.

### Fixed
- BOT-10: a bot's kit choice stays inside the era's kit set (BF1943 Vanilla: never kit index 3).
- Spec BOT-CTL-1: 0x54F2A0 sets the squad, not the team.
