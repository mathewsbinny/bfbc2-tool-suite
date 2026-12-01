//! The data root (round DP1): the one folder holding the data the suite reads and makes outside the repositories -
//! `bfbc2core.paths.data_root`'s twin, the same order and the same answers (round DA0 lays out what goes inside).
//!
//! 1. `BFBC2_DATA`, as it is (unchecked; empty counts as unset);
//! 2. `"data_root"` in the suite's settings file - `BFBC2_SETTINGS`, else `%APPDATA%\bfbc2-tool-suite\settings.json`
//!    (`{"format": "bfbc2-settings/1", ...}`, the file `bfbc2 settings` writes). A missing or unreadable file, one of
//!    another format, or a `data_root` that is not a non-empty string counts as no setting (`bfbc2 settings` is the
//!    place that reports a bad file);
//! 3. `<the folder holding the suite>\_data` (whether it exists or not).
//!
//! Inside it so far: `extracted\bf1943\dist\xenon`, Battlefield 1943's extracted Xbox 360 bundles ([`BF1943_XENON`]).

use std::path::{Path, PathBuf};

use serde_json::Value;

/// The environment variable naming the data root.
pub const DATA_ENV: &str = "BFBC2_DATA";
/// The data root's default folder name, beside the suite.
pub const DATA_DIR: &str = "_data";
/// The environment variable naming another settings file (tests).
pub const SETTINGS_ENV: &str = "BFBC2_SETTINGS";
/// The settings file's `"format"`.
pub const SETTINGS_FORMAT: &str = "bfbc2-settings/1";
/// The settings file's data root key.
pub const DATA_ROOT_KEY: &str = "data_root";
/// Battlefield 1943's extracted bundles inside the data root.
pub const BF1943_XENON: [&str; 4] = ["extracted", "bf1943", "dist", "xenon"];

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The suite's settings file: `BFBC2_SETTINGS`, else `%APPDATA%\bfbc2-tool-suite\settings.json` (None: `APPDATA`
/// unset).
#[must_use]
pub fn settings_file() -> Option<PathBuf> {
    if let Some(v) = env(SETTINGS_ENV) {
        return Some(PathBuf::from(v));
    }
    env("APPDATA").map(|a| PathBuf::from(a).join("bfbc2-tool-suite").join("settings.json"))
}

/// A non-empty string setting from `file`, else None (no file, unreadable, not JSON, another format, the key missing
/// or not a non-empty string).
#[must_use]
pub fn setting_in(file: &Path, key: &str) -> Option<String> {
    let v: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    if v.get("format").and_then(Value::as_str) != Some(SETTINGS_FORMAT) {
        return None;
    }
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// The data root from its three sources, given: `env_data` (`BFBC2_DATA`), the settings file, the suite folder.
#[must_use]
pub fn resolve(env_data: Option<&str>, settings: Option<&Path>, suite: &Path) -> PathBuf {
    if let Some(v) = env_data.filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    if let Some(s) = settings.and_then(|f| setting_in(f, DATA_ROOT_KEY)) {
        return PathBuf::from(s);
    }
    suite.parent().unwrap_or(suite).join(DATA_DIR)
}

/// The data root for the suite in `suite` (the module's order).
#[must_use]
pub fn data_root(suite: &Path) -> PathBuf {
    resolve(env(DATA_ENV).as_deref(), settings_file().as_deref(), suite)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bc2_dataroot_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch folder");
        d
    }

    #[test]
    fn the_order() {
        let d = scratch("order");
        let suite = d.join("Projects").join("bfbc2-tool-suite");
        let file = d.join("settings.json");
        let default = d.join("Projects").join("_data");
        assert_eq!(resolve(None, None, &suite), default, "no settings: beside the suite");
        assert_eq!(resolve(None, Some(&file), &suite), default, "no settings file");
        for bad in [
            &b"{"[..],
            b"[1]",
            br#"{"format": "other/1", "data_root": "X:\\d"}"#,
            br#"{"data_root": "X:\\d"}"#,
            br#"{"format": "bfbc2-settings/1", "data_root": ""}"#,
            br#"{"format": "bfbc2-settings/1", "data_root": 5}"#,
            br#"{"format": "bfbc2-settings/1", "game_folder": "D:\\Games\\BFBC2"}"#,
        ] {
            std::fs::write(&file, bad).expect("settings");
            assert_eq!(
                resolve(None, Some(&file), &suite),
                default,
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
        std::fs::write(
            &file,
            br#"{"format": "bfbc2-settings/1", "game_folder": null, "data_root": "X:\\my data"}"#,
        )
        .expect("settings");
        assert_eq!(
            resolve(None, Some(&file), &suite),
            PathBuf::from("X:\\my data"),
            "the setting"
        );
        assert_eq!(
            resolve(Some("X:\\data"), Some(&file), &suite),
            PathBuf::from("X:\\data"),
            "BFBC2_DATA first"
        );
        assert_eq!(
            resolve(Some(""), Some(&file), &suite),
            PathBuf::from("X:\\my data"),
            "empty BFBC2_DATA unset"
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
