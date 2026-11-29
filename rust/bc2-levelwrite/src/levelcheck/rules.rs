//! The inspector's rules (round AV-P18, `spec/transforms/levelcheck.md`): each check on a built or installed level,
//! with its default severity, its title, what to do about it in plain words, and the specification rules it rests on
//! (the crash index's rules where the game crashes). A test keeps this table and the spec file the same.

use super::Severity;

/// One rule of the inspector.
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    /// Its code (`LVCHK-REG-1`), the spec heading's.
    pub code: &'static str,
    /// How bad breaking it is, unless the finding says otherwise.
    pub severity: Severity,
    /// Its title (the spec heading's).
    pub title: &'static str,
    /// How to fix it, for a modder.
    pub fix: &'static str,
    /// The specification rules it rests on.
    pub spec: &'static [&'static str],
    /// The crash address the game stops at, where it crashes.
    pub crash: Option<u32>,
}

const fn r(
    code: &'static str,
    severity: Severity,
    title: &'static str,
    fix: &'static str,
    spec: &'static [&'static str],
    crash: Option<u32>,
) -> Rule {
    Rule {
        code,
        severity,
        title,
        fix,
        spec,
        crash,
    }
}

use Severity::{Broken, Crash, Info, Warning};

/// Every rule, in the spec file's order.
pub const RULES: &[Rule] = &[
    r(
        "LVCHK-REG-1",
        Crash,
        "Each of the level's bundles has a package.mft block",
        "Install the level again with the suite's installer (it writes the four blocks), or add a `BundleSource \
         game:levels/<lv>/<kind>-00.fbrb` block per missing kind whose first target is the level's own bundle.",
        &["REG-NEW-1", "CSUM-CHK-1"],
        None,
    ),
    r(
        "LVCHK-REG-2",
        Crash,
        "Every target of the level's blocks exists",
        "Copy the missing bundle into the game copy, or take its target line out of the block (a common bundle of \
         another set: install that set first).",
        &["REG-NEW-1", "CSUM-CHK-2"],
        None,
    ),
    r(
        "LVCHK-REG-3",
        Crash,
        "A new level has a bundleManifest line per bundle",
        "Add `levels/<lv>/<kind>\\t00000000-0000-0000-0000-000000000000\\t1` for each kind to Dist\\win32\\bundleManifest \
         (the suite's installer does).",
        &["REG-BM-3", "CSUM-CHK-1"],
        None,
    ),
    r(
        "LVCHK-REG-4",
        Crash,
        "The server copy registers the level as the client does",
        "Install the level on the server copy too (the same package.mft blocks and bundleManifest lines, the same \
         bundles).",
        &["CSUM-CHK-4", "CSUM-CHK-1"],
        None,
    ),
    r(
        "LVCHK-REG-5",
        Broken,
        "No source is registered twice",
        "Remove the second block of the source from package.mft (an install that ran twice leaves one).",
        &["REG-MFT-3"],
        None,
    ),
    r(
        "LVCHK-BND-1",
        Crash,
        "Each registered kind has its own bundle",
        "Copy the level's missing bundle to Package\\levels\\<lv>\\ (or take the level's registration out until it is \
         there).",
        &["CSUM-CHK-2", "REG-NEW-4"],
        None,
    ),
    r(
        "LVCHK-BND-2",
        Crash,
        "Every bundle opens and every partition parses",
        "Rebuild the bundle with the suite (a damaged or hand-edited bundle); the entries named do not parse as DBX \
         partitions.",
        &["LOAD-PART-1"],
        Some(0x0049_EDF4),
    ),
    r(
        "LVCHK-BND-3",
        Crash,
        "No streamed wave data in the level's bundles",
        "Leave the streaming sound entries (`_waveDataSns_`) out of the level's bundles; they belong to the \
         streaming bundles.",
        &["SND-STRM-1", "LOAD-PART-1"],
        Some(0x0049_EDF4),
    ),
    r(
        "LVCHK-BND-4",
        Crash,
        "The level's sub-files are its own",
        "Copy the other level's material grid and physics files under this level's name with new partition GUIDs \
         (the suite's export does), instead of shipping them under the other level's name.",
        &["LOAD-PART-5"],
        Some(0x006F_2310),
    ),
    r(
        "LVCHK-BND-5",
        Info,
        "The bundles, their entries and sizes",
        "Nothing to fix: what each bundle holds, by resource type. A payload past 4 GiB cannot be stored (the \
         format's 32-bit offsets).",
        &["REG-MFT-4"],
        None,
    ),
    r(
        "LVCHK-REF-1",
        Broken,
        "The level partition is there and named for the level",
        "The level bundle must hold `Levels/<LV>.dbx` with one LevelData whose Name is `Levels/<LV>`; rebuild it with \
         the suite's export.",
        &["LEVEL-DATA-2"],
        None,
    ),
    r(
        "LVCHK-REF-2",
        Crash,
        "Every LevelData.Objects item names an instance",
        "Remove the null or dangling items from LevelData.Objects (the DBX inspector's Level > Fix does), or restore \
         the instance they name.",
        &["LEVEL-OBJ-2", "LOAD-CSUM-1"],
        Some(0x006E_FF8A),
    ),
    r(
        "LVCHK-REF-3",
        Broken,
        "Every local reference names an instance of its partition",
        "Point the references at an instance the partition has (or restore the deleted instance); the DBX \
         inspector's Level > Check lists them.",
        &["REF-RES-5"],
        None,
    ),
    r(
        "LVCHK-REF-4",
        Broken,
        "Every partition the level names is in a bundle it loads",
        "Add the bundle that holds the partition to the level's package.mft block, or copy the partition into the \
         level's bundle (the export's closure does). A partition in no bundle at all is listed as a warning: DICE's \
         own levels name a few editor-only partitions.",
        &["REF-RES-5", "REG-MFT-4"],
        None,
    ),
    r(
        "LVCHK-REF-5",
        Broken,
        "Every cross-partition reference names an instance of its partition",
        "The partition is there but lacks the instance: the level was built against another version of it. Rebuild \
         the level against the game copy it is installed in.",
        &["REF-RES-5"],
        None,
    ),
    r(
        "LVCHK-REF-6",
        Crash,
        "Every placement's blueprint resolves",
        "The level checksum reads each placed object's blueprint: bring the blueprint's partition into a bundle the \
         level loads, or delete the placement.",
        &["CSUM-CHK-3", "LOAD-CSUM-1", "REF-RES-5"],
        Some(0x006E_FCA4),
    ),
    r(
        "LVCHK-MENU-1",
        Crash,
        "The level has its description partition in the startup bundle",
        "Install the level with the suite (it adds `Levels/<LV>_description.dbx` to async\\startup-00.fbrb).",
        &["LEVEL-DESC-1"],
        Some(0x00BD_2D30),
    ),
    r(
        "LVCHK-MENU-2",
        Broken,
        "The menus' level list has the level",
        "Add the two LevelListQuery items `<lv>.dbx` and `<lv>_description.dbx` (the suite's installer does); \
         without them the level is in no menu.",
        &["LEVEL-DESC-1", "REG-NEW-5"],
        None,
    ),
    r(
        "LVCHK-MENU-3",
        Crash,
        "The description's GameMode resolves",
        "Point the description's GameMode at a game mode the startup bundle has (`gamemodes/<mode>`).",
        &["LEVEL-DESC-2"],
        Some(0x0074_EAB3),
    ),
    r(
        "LVCHK-MENU-4",
        Warning,
        "The loading screen and map-list pictures are there",
        "Add the pictures to async\\ondemand_awards-00.fbrb under the description's name key (the export does), or \
         keep the base level's name key; a key that names no picture gives a black loading screen.",
        &["LVL-DESC-2"],
        None,
    ),
    r(
        "LVCHK-MENU-5",
        Warning,
        "The launcher lists the level",
        "Add a section for the level to maps.ini (a mode key whose value is `Levels/<LV>`); the suite's installer \
         does.",
        &["REG-NEW-5"],
        None,
    ),
    r(
        "LVCHK-MENU-6",
        Info,
        "The install ledger records who installed the level",
        "A level the ledger does not record is not removed by an uninstall or repaired by Setup: install it through \
         the suite or Setup.",
        &["REG-NEW-4"],
        None,
    ),
    r(
        "LVCHK-SHD-1",
        Crash,
        "The level has its own shader databases",
        "Ship the level's `levels/<lv>/shaders/dx9 / dx10 / dx11` databases (the export builds them from its base).",
        &["SHDB-LVL-1", "RNDR-DRAW-6"],
        Some(0x0098_BD6E),
    ),
    r(
        "LVCHK-SHD-2",
        Crash,
        "Every mesh entry of the databases has its mesh-part names",
        "Merge the databases again with the suite (round CV1's merger takes each entry's part names).",
        &["SHDB-MRG-2", "RNDR-DRAW-6"],
        Some(0x0098_BD6E),
    ),
    r(
        "LVCHK-SHD-3",
        Warning,
        "Every mesh the level reaches has shader entries",
        "Add the meshes' entries to the level's databases (the export's shader step finds them in the levels that \
         draw them). DICE's own levels lack entries for variants they never draw.",
        &["SHDB-LVL-1", "RNDR-DRAW-6"],
        Some(0x0098_BD6E),
    ),
    r(
        "LVCHK-AI-1",
        Warning,
        "The AI flags agree with the path data the level names",
        "Set PathfindingTypes for a level with HasAI (the game starts no path data otherwise), or HasAI for a level \
         whose bots are the game's.",
        &["LEVEL-DATA-3", "AI-KY-1"],
        None,
    ),
    r(
        "LVCHK-AI-2",
        Broken,
        "Each path-data type has its pathdata.hpd",
        "Build the path data with NavKit and install it to Output\\win32\\ai\\levels\\<lv>\\<type>\\pathdata.hpd.",
        &["HPD-USE-1", "AI-KY-1"],
        None,
    ),
    r(
        "LVCHK-AI-3",
        Crash,
        "The path data reads and its nodes are sorted",
        "Rebuild the path data with the suite's NavKit (it writes each sector's nodes sorted by id).",
        &["HPD-NODE-2", "AI-CRASH-4"],
        Some(0x0040_1090),
    ),
    r(
        "LVCHK-AI-4",
        Broken,
        "The SectorOffsets asset matches the path data",
        "Ship `Levels/<LV>/Precomputed/<type>/SectorOffsets` with the offsets the path data was built on (the suite \
         writes it from the file's own sector ids).",
        &["HPD-USE-2", "AI-KY-1"],
        None,
    ),
    r(
        "LVCHK-AI-5",
        Broken,
        "The path data is this map's",
        "Install the path data built for this level: most of its spawn points are outside the file's sectors.",
        &["HPD-USE-2"],
        None,
    ),
    r(
        "LVCHK-AI-6",
        Broken,
        "A level with flying AI has its aerial height map",
        "Ship Output\\win32\\levels\\<lv>\\AerialHeightmap.res, or clear HasFlyingAI.",
        &["GFILE-AHM-1"],
        None,
    ),
    r(
        "LVCHK-MODE-1",
        Broken,
        "A multiplayer level has its mode's layer",
        "Graft the mode's layer from a stock level of the mode (the map editor's mode choice does); without it a \
         match never starts (session state 14).",
        &["LEVEL-MP-1", "GAME-LAYER-1"],
        None,
    ),
    r(
        "LVCHK-MODE-2",
        Warning,
        "The mode has spawns, objectives and a combat area",
        "Place what the mode lacks (soldier spawns, flags or M-COMs, a combat area) in the map editor.",
        &["LEVEL-MP-1"],
        None,
    ),
    r(
        "LVCHK-MAP-1",
        Warning,
        "The level has its minimap settings",
        "Keep LevelData.MinimapSettings with its texture (the base level's, or one made for the map).",
        &["LEVEL-DATA-1"],
        None,
    ),
    r(
        "LVCHK-SND-1",
        Info,
        "The level's sound: voice-over blocks, ambient sounds and sound states",
        "Nothing to fix unless a reference above fails: what the level's sound is wired to.",
        &["REG-NEW-3"],
        None,
    ),
    r(
        "LVCHK-ERA-1",
        Broken,
        "Every instance is of a class the PC game knows",
        "Convert the console class to its PC counterpart (the console converters' class maps), or leave the \
         instance out; a value type made an instance crashes the loader.",
        &["ENG-TI-1", "ENG-TI-2"],
        None,
    ),
    r(
        "LVCHK-ERA-2",
        Info,
        "A crash site OPFOR's host guards is named",
        "Fix the data anyway: the game without OPFOR's host still crashes there, and the guard hides the defect.",
        &["MOD-FIX-1"],
        None,
    ),
    r(
        "LVCHK-CMP-1",
        Info,
        "Compare: the wiring that differs from the other level",
        "Read each difference: a target, a bundle's entries, a field or a finding one level has and the other does \
         not.",
        &["REG-MFT-4"],
        None,
    ),
];

/// A rule by its code.
#[must_use]
pub fn rule(code: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.code == code)
}
