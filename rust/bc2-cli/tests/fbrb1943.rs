//! Round BF43-READER-RS: `bfbc2 fbrb1943` (the BF1943 bundle tool, `fbrb1943.py`'s command line in Rust) on
//! synthetic bundles, `bfbc2 bf1943import` from an empty source index (a fresh machine), and - game tier - the Rust
//! reader against the Python reader's own index of the user's BF1943 copy.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "integration test"
)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use bc2_formats::bf1943::{Bundle, READER_SHA1, check};

fn bfbc2() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_bfbc2"));
    // no registry copy of BF1943 is protected in these runs unless a test names one
    c.env("BF1943_XENON", std::env::temp_dir().join("bc2-fbrb1943-no-game"));
    c
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).replace("\r\n", "\n")
}

fn run(args: &[&str]) -> Output {
    bfbc2().args(args).output().unwrap()
}

fn gz(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// A version-2 bundle of `entries` (name, type, bytes); `shuffle`: the first two entries' offsets swapped (the
/// game's own `build_overlay-00` layout).
fn bundle(entries: &[(&str, &str, &[u8])], compressed: bool, shuffle: bool) -> Vec<u8> {
    let mut strings = Vec::new();
    let (mut payload, mut rows) = (Vec::new(), Vec::new());
    for (name, kind, data) in entries {
        let n = strings.len() as u32;
        strings.extend(name.as_bytes());
        strings.push(0);
        let k = strings.len() as u32;
        strings.extend(kind.as_bytes());
        strings.push(0);
        rows.push([n, 7, payload.len() as u32, data.len() as u32, data.len() as u32, k]);
        payload.extend_from_slice(data);
    }
    if shuffle && rows.len() > 1 {
        let (a, b) = (rows[0][2], rows[1][2]);
        rows[0][2] = b;
        rows[1][2] = a;
    }
    let mut dir = 2u32.to_be_bytes().to_vec();
    dir.extend((strings.len() as u32).to_be_bytes());
    dir.extend(&strings);
    dir.extend((rows.len() as u32).to_be_bytes());
    for r in rows {
        for v in r {
            dir.extend(v.to_be_bytes());
        }
    }
    dir.push(u8::from(compressed));
    dir.extend((payload.len() as u32).to_be_bytes());
    let zdir = gz(&dir);
    let mut raw = b"FbRB".to_vec();
    raw.extend((zdir.len() as u32).to_be_bytes());
    raw.extend(zdir);
    raw.extend(if compressed { gz(&payload) } else { payload });
    raw
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bc2-fbrb1943-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

const ENTRIES: &[(&str, &str, &[u8])] = &[
    ("levels/x/one.res", "XenonTexture", b"first entry"),
    ("Two.dbx", "<non-resource>", b"{2}"),
    ("empty", "RawFileData", b""),
];

#[test]
fn list_info_extract_replace() {
    let d = temp("cli");
    let path = d.join("b.fbrb");
    std::fs::write(&path, bundle(ENTRIES, true, false)).unwrap();
    let p = s(&path);

    let o = run(&["fbrb1943", "list", &p]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(
        text(&o.stdout),
        "        11  XenonTexture              levels/x/one.res\n         3  <non-resource>            Two.dbx\n         0  \
         RawFileData               empty\n"
    );
    let o = run(&["fbrb1943", "list", &p, "TWO"]);
    assert_eq!(text(&o.stdout), "         3  <non-resource>            Two.dbx\n");

    let o = run(&["fbrb1943", "info", &p]);
    let raw_len = std::fs::metadata(&path).unwrap().len();
    assert_eq!(
        text(&o.stdout),
        format!(
            "b.fbrb: 3 entries, payload 14 bytes (gzip), file {raw_len} bytes\n      1  XenonTexture\n      1  \
             <non-resource>\n      1  RawFileData\n"
        )
    );

    // extract: the files, and the manifest as json.dumps(indent=1) writes it
    let out = d.join("out");
    let o = run(&["fbrb1943", "extract", &p, &s(&out)]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(text(&o.stdout), format!("extracted 3 entries into {}\n", s(&out)));
    assert_eq!(
        std::fs::read(out.join("levels").join("x").join("one.res")).unwrap(),
        b"first entry"
    );
    assert_eq!(std::fs::read(out.join("Two.dbx")).unwrap(), b"{2}");
    assert_eq!(std::fs::read(out.join("empty")).unwrap(), b"");
    let manifest = std::fs::read_to_string(out.join("fbrb.manifest.json")).unwrap();
    assert!(!manifest.contains('\r'));
    assert!(manifest.starts_with("{\n \"bundle\": \""), "{manifest}");
    assert!(
        manifest.contains(
            "\"entries\": [\n  {\n   \"name\": \"levels/x/one.res\",\n   \"type\": \"XenonTexture\",\n   \"flags\": 7,\n   \
             \"size\": 11,\n   \"sha256\": \""
        ),
        "{manifest}"
    );
    // a filtered extract
    let out2 = d.join("out2");
    let o = run(&["fbrb1943", "extract", &p, &s(&out2), "dbx"]);
    assert_eq!(text(&o.stdout), format!("extracted 1 entries into {}\n", s(&out2)));

    // replace: the copy reads back with the new bytes; the directory and payload otherwise kept
    let new = d.join("new.bin");
    std::fs::write(&new, b"replaced, longer bytes").unwrap();
    let copy = d.join("copy.fbrb");
    let spec = format!("Two.dbx={}", s(&new));
    let o = run(&["fbrb1943", "replace", &p, &s(&copy), &spec]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(text(&o.stdout), format!("wrote {}: 1 entries replaced\n", s(&copy)));
    let b = Bundle::parse(&std::fs::read(&copy).unwrap()).unwrap();
    assert_eq!(b.data("Two.dbx").unwrap(), b"replaced, longer bytes");
    assert_eq!(b.data("levels/x/one.res").unwrap(), b"first entry");
    assert_eq!(b.entries[2].offset, 33);

    // refusals: over the input, a name not in the bundle, a spec without a file, a damaged bundle, usage
    let o = run(&["fbrb1943", "replace", &p, &p, &spec]);
    assert!(!o.status.success());
    assert!(
        text(&o.stderr).contains("would overwrite the input bundle"),
        "{}",
        text(&o.stderr)
    );
    let o = run(&[
        "fbrb1943",
        "replace",
        &p,
        &s(&d.join("c2.fbrb")),
        &format!("nope={}", s(&new)),
    ]);
    assert!(text(&o.stderr).contains("not in the bundle"), "{}", text(&o.stderr));
    let o = run(&["fbrb1943", "replace", &p, &s(&d.join("c2.fbrb")), "Two.dbx"]);
    assert!(
        text(&o.stderr).contains("expected <entry name>=<file>"),
        "{}",
        text(&o.stderr)
    );
    std::fs::write(d.join("cut.fbrb"), b"FbRB\0\0").unwrap();
    let o = run(&["fbrb1943", "info", &s(&d.join("cut.fbrb"))]);
    assert!(
        text(&o.stderr).contains("cut inside its 8-byte header"),
        "{}",
        text(&o.stderr)
    );
    let o = run(&["fbrb1943", "nonsense"]);
    assert_eq!(o.status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn refuses_collisions_and_game_copies() {
    let d = temp("refuse");
    // two entries equal but for case: extract and replace refuse
    let twins = d.join("twins.fbrb");
    std::fs::write(
        &twins,
        bundle(&[("A.res", "t", b"1"), ("a.res", "t", b"2")], false, false),
    )
    .unwrap();
    let o = run(&["fbrb1943", "extract", &s(&twins), &s(&d.join("o"))]);
    assert!(
        text(&o.stderr).contains("would be one file on this system"),
        "{}",
        text(&o.stderr)
    );
    assert!(!d.join("o").exists());
    std::fs::write(d.join("r.bin"), b"r").unwrap();
    let o = run(&[
        "fbrb1943",
        "replace",
        &s(&twins),
        &s(&d.join("t2.fbrb")),
        &format!("a.res={}", s(&d.join("r.bin"))),
    ]);
    assert!(
        text(&o.stderr).contains("names 2 entries of the bundle"),
        "{}",
        text(&o.stderr)
    );
    // a file where another entry's folder goes; an entry named as the manifest; a name leaving the folder
    for (entries, why) in [
        (
            vec![("x", "t", b"1".as_slice()), ("x/y", "t", b"2".as_slice())],
            "needs a folder",
        ),
        (
            vec![("fbrb.manifest.json", "t", b"1".as_slice())],
            "the manifest's name",
        ),
        (vec![("../up", "t", b"1".as_slice())], "leaves the output folder"),
    ] {
        let b = d.join("c.fbrb");
        std::fs::write(&b, bundle(&entries, false, false)).unwrap();
        let o = run(&["fbrb1943", "extract", &s(&b), &s(&d.join("o"))]);
        assert!(text(&o.stderr).contains(why), "{why}: {}", text(&o.stderr));
    }

    // a game copy (config.zz, levels\levels-common-00.fbrb, build_overlay-00.fbrb in the game's layout): its own
    // bundles are never written into it, nor into the registry's copy
    let game = d.join("xenon");
    std::fs::create_dir_all(game.join("levels")).unwrap();
    std::fs::write(game.join("config.zz"), b"").unwrap();
    std::fs::write(
        game.join("levels").join("levels-common-00.fbrb"),
        bundle(ENTRIES, false, false),
    )
    .unwrap();
    std::fs::write(game.join("build_overlay-00.fbrb"), bundle(ENTRIES, false, true)).unwrap();
    let inside = game.join("levels").join("levels-common-00.fbrb");
    let o = run(&["fbrb1943", "extract", &s(&inside), &s(&game.join("ex"))]);
    assert!(
        text(&o.stderr).contains("which the tools only read"),
        "{}",
        text(&o.stderr)
    );
    let o = run(&[
        "fbrb1943",
        "replace",
        &s(&inside),
        &s(&game.join("levels").join("x.fbrb")),
        "empty=nul",
    ]);
    assert!(
        text(&o.stderr).contains("which the tools only read"),
        "{}",
        text(&o.stderr)
    );
    // the same game folder as the registry's copy, from a bundle elsewhere
    let other = d.join("other.fbrb");
    std::fs::write(&other, bundle(ENTRIES, false, false)).unwrap();
    let o = bfbc2()
        .env("BF1943_XENON", &game)
        .args(["fbrb1943", "extract", &s(&other), &s(&game.join("ex2"))])
        .output()
        .unwrap();
    assert!(
        text(&o.stderr).contains("which the tools only read"),
        "{}",
        text(&o.stderr)
    );
    // a mod folder laid out as the game but without the game's build_overlay layout is not protected
    let modf = d.join("mod");
    std::fs::create_dir_all(modf.join("levels")).unwrap();
    std::fs::write(modf.join("config.zz"), b"").unwrap();
    std::fs::write(
        modf.join("levels").join("levels-common-00.fbrb"),
        bundle(ENTRIES, false, false),
    )
    .unwrap();
    std::fs::write(modf.join("build_overlay-00.fbrb"), bundle(ENTRIES, false, false)).unwrap();
    let o = run(&[
        "fbrb1943",
        "extract",
        &s(&modf.join("levels").join("levels-common-00.fbrb")),
        &s(&modf.join("ex")),
    ]);
    assert!(o.status.success(), "{}", text(&o.stderr));

    // a junction inside the output folder leading out of it is not written through
    #[cfg(windows)]
    {
        let out = d.join("jout");
        let away = d.join("away");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(&away).unwrap();
        let st = Command::new("cmd")
            .args(["/c", "mklink", "/J", &s(&out.join("levels")), &s(&away)])
            .output()
            .unwrap();
        if st.status.success() {
            let b = d.join("j.fbrb");
            std::fs::write(&b, bundle(ENTRIES, false, false)).unwrap();
            let o = run(&["fbrb1943", "extract", &s(&b), &s(&out)]);
            assert!(
                text(&o.stderr).contains("through a link or junction"),
                "{}",
                text(&o.stderr)
            );
            assert!(std::fs::read_dir(&away).unwrap().next().is_none());
            std::fs::remove_dir(out.join("levels")).unwrap(); // the junction only
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// The bug round BF43-SUITE-RETIRE found: on a fresh machine (no source index) `bf1943import` stopped at "retired in
/// round PX4" where the index had to be written. Now the open writes it in Rust.
#[test]
fn bf1943import_from_an_empty_index() {
    let d = temp("import");
    let src = d.join("xenon");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a-00.fbrb"), bundle(ENTRIES, true, false)).unwrap();
    let ix = d.join("index");
    let list = |ix: &Path| {
        bfbc2()
            .env("BF1943_SOURCE_INDEX", ix)
            .args(["bf1943import", "list", "--source", &s(&src)])
            .output()
            .unwrap()
    };
    let o = list(&ix);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert!(!text(&o.stderr).contains("retired"), "{}", text(&o.stderr));
    assert!(
        text(&o.stdout).contains("levels/x/one.res  [a-00.fbrb]  -> texture to PC"),
        "{}",
        text(&o.stdout)
    );
    // the index (beside it only the cache budget's own stamps)
    let written: Vec<_> = std::fs::read_dir(&ix)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    assert_eq!(written.len(), 1, "{written:?}");
    // the second run reads the index
    let o2 = list(&ix);
    assert_eq!(text(&o2.stdout), text(&o.stdout));
    let _ = std::fs::remove_dir_all(&d);
}

/// Game tier: the user's BF1943 copy (the data registry's `extracted\bf1943\dist\xenon`, or `BF1943_XENON`), read
/// only. The Rust reader against the Python reader's own verdicts - the `bf1943source` index the Python wrote
/// (stamped with `fbrb1943.py`'s SHA-1) - and every bundle it takes written back by `Bundle::build` with nothing
/// replaced: the same directory and payload, byte for byte.
#[test]
#[ignore = "game tier: reads every bundle of the user's BF1943 copy (round BF43-READER-RS)"]
fn python_index_parity_on_the_users_copy() {
    let suite = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let folder = std::env::var("BF1943_XENON")
        .ok()
        .filter(|v| !v.is_empty())
        .map_or_else(
            || {
                let mut p = bc2_gamefs::dataroot::data_root(&suite);
                for d in bc2_gamefs::dataroot::BF1943_XENON {
                    p.push(d);
                }
                p
            },
            PathBuf::from,
        );
    let folder = std::path::absolute(&folder).unwrap();
    assert!(folder.is_dir(), "no BF1943 copy at {}", folder.display());
    let folder_nc = folder.to_string_lossy().replace('/', "\\").to_lowercase();
    let mut h = sha1_smol::Sha1::new();
    h.update(folder_nc.as_bytes());
    let key = h.digest().to_string();
    // BF1943_PYTHON_INDEX: a Python index written for another copy of the same bundles (the data moved since the
    // Python's last run); each row's size is checked against the file read here
    let pkl = std::env::var("BF1943_PYTHON_INDEX")
        .ok()
        .filter(|v| !v.is_empty())
        .map_or_else(
            || {
                let local = std::env::var("LOCALAPPDATA").unwrap();
                Path::new(&local)
                    .join("bfbc2-tool-suite")
                    .join("cache")
                    .join("bf1943source")
                    .join(format!("{}.pkl", &key[..20]))
            },
            PathBuf::from,
        );
    let v = bc2_pyrt::pickle::loads(&std::fs::read(&pkl).expect("the Python's index of this copy")).unwrap();
    assert_eq!(
        v.get("reader").and_then(|r| r.as_str().map(str::to_owned)).as_deref(),
        Some(READER_SHA1)
    );
    let (mut same, mut refused, mut rebuilt) = (0, 0, 0);
    for (k, row) in v.get("bundles").unwrap().items() {
        let rel = k.as_str().unwrap().to_owned();
        let f = row.elements();
        let path = folder.join(rel.replace('/', "\\"));
        let raw = std::fs::read(&path).unwrap();
        assert_eq!(
            f[0].as_int(),
            Some(raw.len() as i64),
            "{rel}: changed since the Python's index"
        );
        let got = check(&raw);
        if matches!(f[2], bc2_pyrt::pickle::Value::None) {
            assert!(got.is_none(), "{rel}: the Python refused it, the Rust takes it");
            refused += 1;
            continue;
        }
        let c = got.unwrap_or_else(|| panic!("{rel}: the Python takes it, the Rust refuses it"));
        let want: Vec<(String, String, i64, i64, i64)> = f[2]
            .elements()
            .iter()
            .map(|e| {
                let st = |n: &str| e.get(n).and_then(|x| x.as_str().map(str::to_owned)).unwrap();
                let it = |n: &str| e.get(n).and_then(|x| x.as_int()).unwrap();
                (st("name"), st("type"), it("flags"), it("offset"), it("size"))
            })
            .collect();
        let have: Vec<(String, String, i64, i64, i64)> = c
            .entries
            .iter()
            .map(|e| {
                (
                    e.name.clone(),
                    e.kind.clone(),
                    e.flags.into(),
                    e.offset.into(),
                    e.size.into(),
                )
            })
            .collect();
        assert_eq!(have, want, "{rel}: entries");
        assert_eq!(
            matches!(f[3], bc2_pyrt::pickle::Value::Bool(true)),
            c.compressed,
            "{rel}"
        );
        assert_eq!(f[4].as_int(), Some(c.payload_at as i64), "{rel}");
        assert_eq!(f[5].as_int(), Some(c.payload_len as i64), "{rel}");
        same += 1;
        let b = Bundle::parse(&raw).unwrap();
        let back = b.build(&std::collections::BTreeMap::new()).unwrap();
        assert!(
            back.directory == b.directory && back.payload == b.payload,
            "{rel}: rebuilt"
        );
        let again = Bundle::parse(&back.bundle).unwrap();
        assert!(
            again.entries == b.entries && again.payload == b.payload,
            "{rel}: rebuilt bundle reads back"
        );
        rebuilt += 1;
    }
    eprintln!(
        "BF43-READER-RS parity: {same} bundles taken as the Python took them, {refused} refused as it refused them, {rebuilt} rebuilt byte for byte"
    );
    assert!(same > 0);
}
