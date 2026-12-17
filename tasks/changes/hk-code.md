Round HK-CODE (foundation housekeeping; xenolith, battlefield-opfor).

### Changed
- xenolith: the BF1943 vehicles' and objects' work reports (`<vehicle>.json`, `objects.json`, `twins.json`) are written as the Python rebuild wrote them (`json.dump` indent 1, CRLF, insertion order): `xenolith-port-bf1943` and the app turn on `serde_json`'s `preserve_order`; the install ledger writes its files with sorted keys whatever the feature, so every program writes one form.
- xenolith: the workspace version follows the release tags (0.3.2, the release after v0.3.1); `xenolith contract` reports it.
- xenolith: the install ledger's refusal for Project OPFOR's old install markers points at the new how-to (clear the markers, or run `migrate.py` from a Project OPFOR checkout) instead of a bare `migrate.py` command line.
- battlefield-opfor: every game-data test has a default for its data (the install, the stock BFBC2 folder, the suite's data root) and prints `game tier: SKIPPED: <why>` when the data is nowhere; `tools/game_tier.ps1 -Strict` fails on a skip.
