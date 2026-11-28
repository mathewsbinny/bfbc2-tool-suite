NavKit's optional OPFOR features (round NAV-FEAT, the bots priority track): ladder links for multiplayer bots, a
report of every floor of buildings and towers with the cause of each one bots cannot reach, building interiors and
doorways measured, and doorway and breach links for OPFOR's bot layer. A DICE-parity (campaign) build takes none of
them.

### Added
- `bfbc2 navkit build <level> --features <f>` (also `all` and `apply`): `off` (the default), `report`, `opfor`, or a
  list of `ladders=off|legacy|side|graph`, `all-ground`, `doors`, `breaches`, `report` (`spec/transforms/navkit.md`
  XNAV-FEAT-1); `dice` leaves NavKit's ladder edges out (DICE-like campaign files, XNAV-LAD-1).
- Ladder links as route edges in the path data and records in `<level>.traversal.json` (format `bfbc2-traversal`
  version 2: the ends, their route nodes and islands, the direction to face, the ladder's box), BF1943's NavKit's
  "every piece of ground at each end" rule ported (XNAV-LAD-2, XNAV-LAD-3).
- `<level>.navfeat.json`: floors found, accessible and reached (on foot and with ladder links), multi-floor
  structures fully connected, interior area on the main route network, closed interiors, doors open / two islands /
  without ground, and each unreached floor's cause - ladder only, a walkability rule, the roof rule, step height,
  sampling gap, missing stair link, a wall, no access (XNAV-FLOOR-1, XNAV-FLOOR-2).
- Doorway links where a door's two sides are two route islands, and conditional breach links (`condition`: the
  destructible object, `event: destroyed`) from closed interiors of destructible buildings, in the side file
  (XNAV-DOOR-2, XNAV-DOOR-3).
- `rust/bc2-navbuild/examples/navfeat_level.rs`: the same build and report on a level prepared in BF1943's NavKit
  layout (Wake Island).
