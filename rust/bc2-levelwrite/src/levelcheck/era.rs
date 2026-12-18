//! What the PC game knows (round AV-P18): the classes `BFBC2Game.exe` registers (`spec/typeinfo.json`, build 795745),
//! so a console-port class the PC executable lacks is found before the load; and the patch-site table
//! (`spec/engine/patch_sites/*.toml`), so a crash site OPFOR's host guards is named beside the finding.

use std::collections::HashMap;
use std::sync::OnceLock;

/// The executable's type records (`spec/typeinfo.json`).
const TYPEINFO: &str = include_str!("../../../../spec/typeinfo.json");

/// The patch-site tables a level's data can meet (the level fixes, the console and WW2 ports, the host's core and
/// OPFOR's module).
const SITES: [&str; 10] = [
    include_str!("../../../../spec/engine/patch_sites/levelfix_vo.toml"),
    include_str!("../../../../spec/engine/patch_sites/levelfix_bfo.toml"),
    include_str!("../../../../spec/engine/patch_sites/levelfix_havok.toml"),
    include_str!("../../../../spec/engine/patch_sites/levelfix_net.toml"),
    include_str!("../../../../spec/engine/patch_sites/levelfix_render_ui.toml"),
    include_str!("../../../../spec/engine/patch_sites/levelfix_trie.toml"),
    include_str!("../../../../spec/engine/patch_sites/onslaught.toml"),
    include_str!("../../../../spec/engine/patch_sites/ww2.toml"),
    include_str!("../../../../spec/engine/patch_sites/host_core.toml"),
    include_str!("../../../../spec/engine/patch_sites/opfor_dll.toml"),
];

/// How the PC executable knows a class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassKind {
    /// A registered data class: the loader can create it.
    DataClass,
    /// A value type (a struct inside an instance): the loader cannot create one as an instance (0x0049EA77).
    ValueType,
    /// Another kind of record (a runtime class, an enumeration): never in DICE's PC data as an instance.
    Other,
}

fn classes() -> &'static HashMap<String, ClassKind> {
    static T: OnceLock<HashMap<String, ClassKind>> = OnceLock::new();
    T.get_or_init(|| {
        let v: serde_json::Value = serde_json::from_str(TYPEINFO).unwrap_or_default();
        let mut out = HashMap::new();
        if let Some(r) = v.get("records").and_then(|r| r.as_object()) {
            for (name, rec) in r {
                let reg = rec.get("registered").and_then(|x| x.as_str()).unwrap_or_default();
                let kind = match reg {
                    "data class" => ClassKind::DataClass,
                    "value type" => ClassKind::ValueType,
                    _ => ClassKind::Other,
                };
                out.insert(name.clone(), kind);
            }
        }
        out
    })
}

/// How the PC executable knows an instance's type (`Entity.LevelData`: its module left off); `None`: it does not
/// know the class at all.
#[must_use]
pub fn class_kind(instance_type: &str) -> Option<ClassKind> {
    let name = instance_type.rsplit('.').next().unwrap_or(instance_type);
    classes().get(name).copied()
}

/// One applied site of the patch-site table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// The site's id (`lf.vo.ref_obj_bp2`).
    pub id: String,
    /// Its address.
    pub address: u32,
    /// The era it is installed for (`all`, `bfbc1`, `console`, `bf1943`).
    pub era: String,
    /// The specification rules it rests on.
    pub rules: Vec<String>,
    /// What it does, in the table's words.
    pub purpose: String,
}

fn text_value(line: &str) -> Option<String> {
    let v = line.split_once('=')?.1.trim();
    Some(v.trim_matches('"').to_owned())
}

/// The table's applied sites (`status = "applied"`, the developer-only ones left out).
#[must_use]
pub fn sites() -> &'static [Site] {
    static T: OnceLock<Vec<Site>> = OnceLock::new();
    T.get_or_init(|| {
        let mut out = Vec::new();
        for table in SITES {
            let mut cur: Option<(Site, bool)> = None;
            let mut in_rules = false;
            let flush = |cur: &mut Option<(Site, bool)>, out: &mut Vec<Site>| {
                if let Some((s, applied)) = cur.take()
                    && applied
                    && s.era != "dev"
                {
                    out.push(s);
                }
            };
            for raw in table.lines() {
                let line = raw.trim();
                if line == "[[site]]" {
                    flush(&mut cur, &mut out);
                    cur = Some((
                        Site {
                            id: String::new(),
                            address: 0,
                            era: String::new(),
                            rules: Vec::new(),
                            purpose: String::new(),
                        },
                        false,
                    ));
                    in_rules = false;
                    continue;
                }
                let Some((s, applied)) = cur.as_mut() else { continue };
                if in_rules {
                    if line.starts_with(']') {
                        in_rules = false;
                    } else {
                        s.rules.push(line.trim_end_matches(',').trim_matches('"').to_owned());
                    }
                    continue;
                }
                let name = line.split('=').next().unwrap_or_default().trim();
                match name {
                    "id" => s.id = text_value(line).unwrap_or_default(),
                    "address" => {
                        let v = text_value(line).unwrap_or_default();
                        s.address = u32::from_str_radix(v.trim_start_matches("0x"), 16).unwrap_or(0);
                    }
                    "era" => s.era = text_value(line).unwrap_or_default(),
                    "status" => *applied = text_value(line).as_deref() == Some("applied"),
                    "purpose" => s.purpose = text_value(line).unwrap_or_default(),
                    "rules" => {
                        let v = line.split_once('=').map_or("", |x| x.1).trim();
                        if v == "[" {
                            in_rules = true;
                        } else {
                            s.rules.extend(
                                v.trim_matches(['[', ']'])
                                    .split(',')
                                    .map(|x| x.trim().trim_matches('"').to_owned())
                                    .filter(|x| !x.is_empty()),
                            );
                        }
                    }
                    _ => {}
                }
            }
            flush(&mut cur, &mut out);
        }
        out
    })
}

/// Whether a site installed for `site_era` runs for a level of `era` (`bfbc2`, `vietnam`, `bfbc1`, `onslaught`,
/// `bf1943`).
#[must_use]
pub fn era_applies(site_era: &str, era: &str) -> bool {
    match site_era {
        "all" => true,
        "console" => era == "onslaught",
        other => other == era,
    }
}

/// The applied sites guarding a crash: those resting on one of `rules`, or naming the crash address in their purpose,
/// installed for the level's era. As `id at 0x... (era)`.
#[must_use]
pub fn guards(rules: &[&str], crash: Option<u32>, era: &str) -> Vec<String> {
    let addr = crash.map(|a| format!("0x{a:X}"));
    let mut out: Vec<String> = sites()
        .iter()
        .filter(|s| era_applies(&s.era, era))
        .filter(|s| {
            s.rules.iter().any(|r| rules.contains(&r.as_str()))
                || addr
                    .as_ref()
                    .is_some_and(|a| s.purpose.to_ascii_uppercase().contains(&a.to_ascii_uppercase()))
        })
        .map(|s| format!("{} at 0x{:08X} ({})", s.id, s.address, s.era))
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: LVCHK-ERA-1
    #[test]
    fn the_pc_registry_knows_its_classes() {
        assert_eq!(class_kind("Entity.LevelData"), Some(ClassKind::DataClass));
        assert_eq!(class_kind("LevelDescription"), Some(ClassKind::ValueType));
        assert_eq!(class_kind("Entity.NoSuchClassAnywhere"), None);
    }

    // spec: LVCHK-ERA-2
    #[test]
    fn guarded_sites_follow_the_era() {
        assert!(sites().iter().any(|s| s.id == "lf.render.render_param_guard"));
        let bc1 = guards(&["SHDB-LVL-1"], None, "bfbc1");
        assert!(
            bc1.iter().any(|g| g.starts_with("lf.render.render_param_guard ")),
            "{bc1:?}"
        );
        let bc2 = guards(&["SHDB-LVL-1"], None, "bfbc2");
        assert!(
            !bc2.iter().any(|g| g.starts_with("lf.render.render_param_guard ")),
            "{bc2:?}"
        );
        // a guard battlefield-opfor retired guards nothing (PATCH-TABLE-SYNC: lf.vo.ref_obj_bp2, bfo 2ce86a9)
        assert!(!sites().iter().any(|s| s.id == "lf.vo.ref_obj_bp2"));
        let bc1 = guards(&["CSUM-CHK-3"], Some(0x006E_FCA4), "bfbc1");
        assert!(!bc1.iter().any(|g| g.starts_with("lf.vo.ref_obj_bp2 ")), "{bc1:?}");
        // the sites bfo added by hand are named too (levelfix_bfo.toml)
        let added = guards(&["MOD-FIX-2"], None, "bfbc1");
        assert!(
            added.iter().any(|g| g.starts_with("lf.vo.sp_state_table_guard ")),
            "{added:?}"
        );
    }
}
