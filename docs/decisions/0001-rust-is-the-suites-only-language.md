---
title: 0001. Rust is the suite's only language
type: decision
audience: developer
status: accepted
owner: core
last-reviewed: 2026-12-12
decided: 2026-11-27
---
# 0001. Rust is the suite's only language

## Context
The suite began as Python scripts and C# tools around the game's formats. The Python was slow on whole levels, needed
a runtime and libraries on every machine, and duplicated readers the map editor needed in Rust anyway. On 2026-11-17
the user made Rust the suite's preferred language, and asked that anything Rust makes even slightly faster be ported.
On 2026-11-27 the user set the goal to finish the port and delete all of the suite's Python, with no exceptions.

## Decision
Every tool, converter, check and test of the suite is written in Rust, in the `rust/` Cargo workspace. No Python,
C# or other runtime is needed to build, test or run the suite.

## Consequences
- The binaries are `bc2tools` (with `bfbc2.exe` as its forwarding shim), `bfbc2-editor.exe` and `mapexport.exe`, all
  built with `cargo`.
- A test asserts that the repository holds no Python file.
- Behaviour that Python had is kept only where DICE's data or the game supports it. A Python habit without that
  support is decided against DICE, not copied.
- The format references and the spec still name the retired Python only as `retired:` citations.

## Alternatives considered
- Keep Python for the slow-moving tools: rejected; two runtimes and two copies of every reader.
- A mixed Rust core with Python bindings: built as a step during the port, then retired with the Python.
