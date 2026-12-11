Round BF43-SUITE-RETIRE (first part of REPO-04): the suite no longer needs bf1943-tool-suite beside it.

### Changed
- The BF1943 bundle reader's reference, `fbrb1943.py`, now lives in the suite as `rust/bc2-formats/reference/fbrb1943.py.txt` (bytes and SHA-1 unchanged, no line-ending conversion, MIT credit in `PROVENANCE.txt`; `.py.txt` keeps the suite free of Python files). `bf1943import`, `texqa`, `xdiff` and the BF1943 parity tools find it there; `BF1943_SUITE_FBRB` still overrides it and is now read first.
- A reader of another version now gives a plain error naming the file, not the retired-Python message.
