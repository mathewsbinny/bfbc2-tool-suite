Rounds BF43-SUITE-RETIRE and BF43-READER-RS (REPO-04): the suite no longer needs bf1943-tool-suite beside it, and its BF1943 bundle reader is Rust alone.

### Added
- `bfbc2 fbrb1943 list|info|extract|replace`: the BF1943 tool suite's bundle tool in Rust (`bc2_formats::bf1943::Bundle`: the reader's checks and refusal texts, an entry's bytes, a bundle written back with entries replaced). The same listing, summary, extracted files and `fbrb.manifest.json`; never written into a BF1943 game copy, through a link or junction out of the output folder, or over the input.

### Changed
- `fbrb1943.py` is kept only for provenance as `rust/bc2-formats/reference/fbrb1943.py.txt` (bytes and SHA-1 unchanged, MIT credit in `PROVENANCE.txt`); nothing reads it at run time and `BF1943_SUITE_FBRB` is no longer read.
- The BF1943 source index (`bf1943source` cache) is written by the Rust as `<key>.json` (version 2, stamped with the reader's Rust version id `READER_ID`); the Python's `.pkl` files are no longer read and age out of the cache.
- `BF1943_SOURCE_WHOLE=1` reads each entry by decompressing the whole payload in Rust (it handed off to the retired Python).

### Fixed
- On a fresh machine (no source index yet), or after a bundle changed, `bf1943import`, `texqa`, `xdiff` and the BF1943 parity tools stopped with the "retired in round PX4" error where the index had to be written; the open now writes it.
