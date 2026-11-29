### Fixed
- Texture formats 19 / 20 (normal maps) are read as BC3 as the game creates them (x from alpha, y from the colour block's green), not BC5: `texcheck`, `texqa` (Rust and Python) and the emitter atlas's duplicate test. A real DICE PC normal map decodes inside the unit disc.
