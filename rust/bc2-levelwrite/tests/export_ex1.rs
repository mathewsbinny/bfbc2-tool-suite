//! Round EX1's proofs on real data (`docs/dev/explanation/editor-architecture.md` 3.12, "The level's names"): every
//! name of an export edited and checked together, and landing consistently.
//!
//! - The rules against the game copy: a stock level's id, another project's install, an id holding `_NAME` (the black
//!   loading screen), a localisation key or loading picture the game already has, a folder that is not the id, a
//!   server-browser name another map has, a letter a language cannot show - each refused by the build in words.
//! - An E3d canary (Atacama's Rush made a BFBC2 Conquest level, `examples/e3d_matrix.rs`'s `atacama_rush`) built under
//!   new names: the id in its partition, description, the menus' list items, every `package.mft` block and
//!   `bundleManifest` line, its folder; the server-browser name in `stage.json` (maps.ini's row and the browser's
//!   `OPFOR - <name> (<mode>)`); the on-screen name in every language of a patched copy of the overlay, French and
//!   Russian with their own letters; `mapexport check` passing its names lines.
//!
//! Reads bfo's game copy (`BFO_ROOT`, or above the suite); writes only into a temporary folder; skipped without a
//! game copy.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::print_stderr,
    clippy::print_stdout,
    clippy::too_many_lines,
    clippy::many_single_char_names
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use bc2_levelwrite::export::{self, ExportSpec, Game, Identity};
use bc2_levelwrite::mpconvert::LayerSpec;
use bc2_levelwrite::names::{self, LangText, Languages, Taken};
use bc2_levelwrite::{MapProject, Op, Profile};

/// The game copy (round BFO-DATA7: battlefield-opfor's game with its modules as one flat copy -
/// `bc2_gamefs::game::flat_view` - found as the tools find it: `BFO_ROOT`, or above the suite).
fn game_dir() -> Option<PathBuf> {
    bc2_gamefs::game::test_game_view(std::path::Path::new(env!("CARGO_MANIFEST_DIR")))
}

/// The canary project: `MP_005GR` with the BFBC2 Conquest target.
fn canary(game: &Game) -> MapProject {
    let base = export::level_partition(game, "mp_005gr").unwrap();
    let mut p = MapProject::new("EX1 names", "mp_005gr", "levels/MP_005GR", &base, Profile::Bfbc2);
    let c = export::choose_mode(game, &p, Profile::Bfbc2, "Conquest", None).unwrap();
    p.push(Op::SetMode { to: Box::new(c) }, "target");
    p
}

fn spec_of(p: &MapProject, id: &str, browser: &str) -> ExportSpec {
    let mut languages = BTreeMap::new();
    languages.insert(
        "french".to_owned(),
        LangText {
            name: "D\u{c9}SERT RENOMM\u{c9}".into(),
            description: String::new(),
        },
    );
    languages.insert(
        "russian".to_owned(),
        LangText {
            name: "\u{41f}\u{423}\u{421}\u{422}\u{42b}\u{41d}\u{42f}".into(),
            description: "\u{41d}\u{41e}\u{412}\u{410}\u{42f}".into(),
        },
    );
    ExportSpec {
        format: export::FORMAT.into(),
        version: export::VERSION,
        level: id.into(),
        folder: String::new(),
        title: browser.into(),
        mode: "conquest".into(),
        layer: LayerSpec {
            donor: p.mode().unwrap().donor.clone(),
            bases: Vec::new(),
            flags: Vec::new(),
            combat_area: String::new(),
        },
        profile: Profile::Bfbc2,
        identity: Some(Identity {
            name: "ATACAMA RENAMED".into(),
            description: "Round EX1: every name of the level".into(),
            picture: String::new(),
            languages,
        }),
        path_data: false,
    }
}

/// The rules, against the game copy (nothing is built).
#[test]
#[ignore = "game tier: every level's names; bc2tools test game runs it"]
fn names_are_checked_against_the_game_copy() {
    let _gate = crate::gate();
    let Some(dir) = game_dir() else {
        eprintln!("skipped: no game copy");
        return;
    };
    let game = Game::open(&dir).unwrap();
    let taken = Taken::read(&game);
    let langs = Languages::read(&game);
    assert!(taken.levels.contains_key("mp_005") && taken.levels.contains_key("sp_01"));
    assert!(
        taken.browser.contains_key("atacama desert"),
        "{:?}",
        taken.browser.keys().take(5).collect::<Vec<_>>()
    );
    assert_eq!(
        langs.names(),
        [
            "english", "french", "german", "italian", "japanese", "polish", "russian", "spanish"
        ]
    );
    assert_eq!(langs.text_of("MP_005_NAME"), Some("ATACAMA DESERT"));
    let p = canary(&game);
    let check = |s: &ExportSpec| {
        names::check(&s.names(), Some(&p.id), "Conquest", Some(&taken), Some(&langs))
            .into_iter()
            .map(|x| x.message)
            .collect::<Vec<_>>()
    };
    let good = spec_of(&p, "MAPEDIT_EX1_RENAMED", "Atacama renamed (EX1)");
    assert_eq!(check(&good), Vec::<String>::new());
    let with = |id: &str, browser: &str| check(&spec_of(&p, id, browser));
    let has = |v: &[String], part: &str| v.iter().any(|m| m.contains(part));
    // a stock level, the black loading screen, a stock text and picture
    assert!(has(&with("MP_005", "x y"), "a level of the game copy"));
    assert!(has(&with("MAPEDIT_NAME_X", "x y"), "black loading screen"));
    let heavy = with("SP_05_A", "x y");
    assert!(
        has(&heavy, "SP_05_A_NAME is already a text of the game (\"HEAVY METAL\")"),
        "{heavy:?}"
    );
    assert!(has(&heavy, "loading picture called sp_05_a"), "{heavy:?}");
    // the server browser: a stock map's name, a long one
    assert!(has(&with("MAPEDIT_X", "Atacama Desert"), "already lists a map called"));
    assert!(has(&with("MAPEDIT_X", &"x".repeat(160)), "cut at 159"));
    // the folder
    let mut s = good.clone();
    s.folder = "elsewhere".into();
    assert!(has(&check(&s), "the level id in lower case (mapedit_ex1_renamed)"));
    // a letter the language has none for (Japanese has no Cyrillic in its table: a Russian default name)
    let mut s = good.clone();
    s.identity.as_mut().unwrap().name = "\u{416}\u{416}".into();
    let v = check(&s);
    assert!(has(&v, "which the game's English texts have no letter for"), "{v:?}");
    // the build refuses what the check refuses, in words
    let tmp = std::env::temp_dir().join(format!("bc2_ex1_refused_{}", std::process::id()));
    let e = export::build(&game, &p, "test", &spec_of(&p, "MAPEDIT_NAME_X", "x y"), &tmp).unwrap_err();
    assert!(e.to_string().contains("black loading screen"), "{e}");
    assert!(!tmp.exists(), "nothing staged");
}
