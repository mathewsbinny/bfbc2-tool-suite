//! The data architecture (round DA0, `docs/DATA_ARCHITECTURE.md`): one data root outside every repository, with
//! fixed categories, a registry of what each data set is, and the tools that check, plan and carry out the move to it.
//!
//! ```text
//! <data root>\                         BFBC2_DATA, else settings.json "data_root", else <projects>\_data
//!   registry.json                      the machine's registry (added to and overriding the built-in one)
//!   manifests\<set>.json               each set's verification manifest (bfbc2-data-manifest/1)
//!   sources\ extracted\ work\ staging\ installs\ private\ archive\
//!   journal\<plan>.jsonl               bfbc2 data apply's journal (resumable)
//! ```
//!
//! | module | what |
//! |---|---|
//! | [`registry`] | the registry format, the data root and the resolver ([`registry::data_path`]) |
//! | [`fsx`] | the file-system pieces: walks that never follow a link, junctions, hard links, file identities |
//! | [`manifest`] | verification manifests: written, read (also the BF1943 extraction's), checked sampled or in full |
//! | [`doctor`] | `bfbc2 data doctor`: what is where, what verifies, what is duplicated, stale, dangerous or orphaned |
//! | [`plan`] | `bfbc2 data plan`: today's layout to the design, as moves, links and deletes (writes the plan only) |
//! | [`apply`] | `bfbc2 data apply`: a reviewed plan carried out, guarded and resumable, with a journal |
//!
//! Paths shown to people are anonymised ([`anonymise`]): the user's profile folder reads `%USERPROFILE%`.

pub mod apply;
#[cfg(test)]
mod apply_tests;
pub mod doctor;
pub mod fsx;
pub mod manifest;
pub mod plan;
pub mod registry;

use std::path::Path;

/// A path as shown in a report: the user's profile folder (`USERPROFILE`) replaced by `%USERPROFILE%`, compared
/// without regard to case; other paths as they are.
#[must_use]
pub fn anonymise(p: &Path) -> String {
    anonymise_str(&p.display().to_string())
}

/// [`anonymise`] on text (any number of paths in it).
#[must_use]
pub fn anonymise_str(s: &str) -> String {
    let s = s.strip_prefix(r"\\?\").unwrap_or(s);
    let Some(home) = std::env::var_os("USERPROFILE").filter(|v| v.len() > 3) else {
        return s.to_string();
    };
    let home = home.to_string_lossy().trim_end_matches(['\\', '/']).to_string();
    let lower = s.to_lowercase();
    let hl = home.to_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(off) = lower.get(i..).and_then(|t| t.find(&hl)) {
        out.push_str(s.get(i..i + off).unwrap_or_default());
        out.push_str("%USERPROFILE%");
        i += off + hl.len();
    }
    out.push_str(s.get(i..).unwrap_or_default());
    out
}

/// A byte count for people: `12.3 GB` (powers of 1,000, as Explorer's properties and the JS0 scan give them).
#[must_use]
pub fn size_text(n: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if n < 1000 {
        return format!("{n} B");
    }
    #[allow(clippy::cast_precision_loss, reason = "a size for people")]
    let mut v = n as f64 / 1000.0;
    let mut u = 0;
    while v >= 1000.0 && u + 1 < UNITS.len() {
        v /= 1000.0;
        u += 1;
    }
    format!("{v:.1} {}", UNITS.get(u).unwrap_or(&"TB"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_explorer_gives_them() {
        assert_eq!(size_text(999), "999 B");
        assert_eq!(size_text(12_650_000_000), "12.7 GB");
        assert_eq!(size_text(1_500_000), "1.5 MB");
    }

    #[test]
    fn the_profile_folder_is_anonymised() {
        let Some(home) = std::env::var_os("USERPROFILE") else {
            return;
        };
        let p = Path::new(&home).join("AppData").join("x");
        let a = anonymise(&p);
        assert!(a.starts_with("%USERPROFILE%"), "{a}");
        assert!(!a.to_lowercase().contains(&home.to_string_lossy().to_lowercase()));
    }
}
