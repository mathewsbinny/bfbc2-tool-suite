# tests/goldens: the recorded answers of the retired Python tests

The suite's Python tools and their tests were deleted in PX2-PX7 (2026-12-01) and the clean-up of 2026-12-02. Their
recorded answers (goldens, replays, answer sets) were salvaged from git history on 2026-12-03 and kept here as data
only. The Python code that wrote and read them stays retired.

- One folder per tool they came from (`console-convert/`, `shader-tools/`, `auto-navkit/`, `core/` ...); `suite/` holds
  the suite's own top-level test answers (the `f3_` / `f4_` series).
- [manifest.json](manifest.json): every file, the path it was deleted from and the commit that deleted it (each file
  is byte-identical to its last committed version: `git show <commit>^:<path>`).
- `*_game.json` / `*_game_N.json` were recorded from the user's game copy; the others are synthetic.

**What they are for:** reference answers when a Rust test is written for the same behaviour, especially the tools that
lost their tests with the Python. The answers record what the retired Python produced, not DICE's ground truth; where
the Rust port departs from them on DICE's evidence, the Rust answer wins and the departure is recorded (the PY1 rule;
spec SHDB-MRG-3 is an example). No Rust test reads them yet.
