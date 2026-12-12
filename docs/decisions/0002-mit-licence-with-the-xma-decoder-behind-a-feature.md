---
title: 0002. The suite is MIT; the LGPL XMA decoder links only through a feature
type: decision
audience: developer, modder
status: accepted
owner: core
last-reviewed: 2026-12-12
decided: 2026-11-22
---
# 0002. The suite is MIT; the LGPL XMA decoder links only through a feature

## Context
Xbox 360 sound is XMA2. The Rust XMA2 decoder follows FFmpeg's C decoder step by step, so it carries FFmpeg's licence,
LGPL-2.1-or-later. On 2026-11-22 the user accepted that licence for the decoder and kept the rest of the suite MIT.

## Decision
The suite's own code is MIT. The decoder (xenolith's `x360-xma`) is linked only through the `xma` Cargo feature:
`bc2-convert`'s `xma` turns on `x360-frostbite/xma`, and `bc2-cli`'s `xma` asks for it. The feature is on by default
for `bfbc2.exe` / `bc2tools`. The map editor and `mapexport.exe` do not link it.

## Consequences
- A default `bc2tools` is MIT code combined with the LGPL decoder. Its complete source is public, so the decoder can be
  changed and the binary rebuilt.
- A build without the `xma` feature is MIT only; an EA-XMA sound then does not convert.
- CI builds `bc2-cli` without `xma` and checks with `cargo tree` that the decoder is not linked.
- `rust/bc2-xma` keeps its own `LICENSE` and README.

## Alternatives considered
- A clean-room MIT decoder: rejected as costly for no practical gain.
- Call an external ffmpeg: rejected; it adds a dependency on every machine.
