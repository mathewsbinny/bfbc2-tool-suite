//! P13, Compare (task AV-P13; this round its skeleton): an asset beside a second source - DICE's PC twin, the Xbox
//! source it was converted from, the stock asset a mod replaces, or any other file - and what differs.
//!
//! [`report`] pairs the two (same kind?), runs the asset's own panel with the second source and gathers that panel's
//! compare checks (`P1-CMP-*`, `P2-CMP-*`) in one table; [`summary`] is the side-by-side of two reports' facts the
//! viewer's compare mode shows. The DBX field diff (DBX-1 / DBX-2), pairing by name across the ground-truth folders
//! and the batch over many pairs are AV-P13's later work.

#![allow(
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::cast_precision_loss,
    clippy::chunks_exact_to_as_chunks,
    reason = "bounds and texels as x / y / z / a / b; one check after another, top to bottom; counts far below               2^52 as floats; RGBA rows as the decoders give them"
)]

use super::{AssetKind, Check, PanelId, Platform, Report, Source, State, Table};

/// Where the ground truth lives, for the help text (AUD-CV1's sources).
pub const GROUND_TRUTH: &[(&str, &str)] = &[
    (
        "DICE's PC twin",
        "the same name in the stock game copy (Dist\\win32 and Package bundles)",
    ),
    ("BFBC1 Xbox source", "battlefield-opfor work\\bfbc1\\extracted"),
    ("BF1943 Xbox source", "BF1943 Reborn game\\dist\\xenon"),
    ("Onslaught Xbox source", "Project OPFOR BFBC2 work\\xbox_dlc"),
    (
        "A mod's stock asset",
        "the stock asset of the same name the mod replaces",
    ),
];

/// What the second source is, as ground truth, judged from the pair.
#[must_use]
pub fn pairing(src: &Source, other: &Source) -> &'static str {
    let same_name = src.name.rsplit(['/', '\\']).next().map(str::to_lowercase)
        == other.name.rsplit(['/', '\\']).next().map(str::to_lowercase);
    match (src.platform, other.platform) {
        (Platform::Pc, Platform::Xbox) => "the Xbox 360 source (the conversion's input)",
        (Platform::Xbox, Platform::Pc) => "a PC conversion of this Xbox 360 asset",
        (Platform::Pc, Platform::Pc) if same_name => "a PC asset of the same name (DICE's twin, or the stock asset)",
        (Platform::Pc, Platform::Pc) => "another PC asset",
        (Platform::Xbox, Platform::Xbox) => "another Xbox 360 asset",
    }
}

/// The panel that compares assets of a kind (`None`: not built yet).
#[must_use]
pub const fn compare_panel(kind: AssetKind) -> Option<PanelId> {
    match kind {
        AssetKind::Mesh | AssetKind::MeshSet => Some(PanelId::Geometry),
        AssetKind::Texture => Some(PanelId::Textures),
        _ => None,
    }
}

/// P13's report: the pairing and every compare check of the asset's own panel.
#[must_use]
pub fn report(src: &Source, against: Option<&Source>) -> Report {
    let mut r = Report::new(PanelId::Compare, src);
    r.against = against.map(|a| a.name.clone());
    r.fact(
        "This asset",
        format!("{} ({})", src.name, src.platform.label()),
        "The asset the viewer shows.",
    );
    let Some(a) = against else {
        r.checks.push(Check {
            id: "P13-PAIR",
            audit: &["DBX-1"],
            rule: "",
            label: "A second source to compare with",
            state: State::NotRun,
            detail: "none chosen: pick DICE's PC twin, the Xbox source, the stock asset a mod replaces, or a file"
                .into(),
            help: "Compare mode puts the asset beside its ground truth and checks what differs.",
        });
        return r;
    };
    r.fact(
        "Compared with",
        format!("{} ({})", a.name, a.platform.label()),
        "The second source.",
    );
    r.fact(
        "It is",
        pairing(src, a),
        "What the second source is, judged from the pair.",
    );
    let same_kind = src.kind == a.kind
        || matches!(
            (src.kind, a.kind),
            (
                AssetKind::Mesh | AssetKind::MeshSet,
                AssetKind::Mesh | AssetKind::MeshSet
            )
        );
    r.checks.push(Check {
        id: "P13-PAIR",
        audit: &["DBX-1"],
        rule: "",
        label: "The two sources are the same kind of asset",
        state: State::of(same_kind),
        detail: format!("{} and {}", src.kind.label(), a.kind.label()),
        help: "A texture compares with a texture, a mesh with a mesh: check the second file is the right one.",
    });
    if !same_kind {
        return r;
    }
    let Some(panel) = compare_panel(src.kind) else {
        r.checks.push(Check {
            id: "P13-FIELDS",
            audit: &["DBX-1", "DBX-2"],
            rule: "",
            label: "Field by field compare",
            state: State::NotRun,
            detail: format!(
                "{} compare comes with its panel (AV-P13's DBX field diff and the other panels' rounds)",
                src.kind.label()
            ),
            help: "Each asset kind's compare is its own panel's: built so far for meshes (P1) and textures (P2).",
        });
        return r;
    };
    let own = super::report(panel, src, Some(a));
    let cmp: Vec<&Check> = own.checks.iter().filter(|c| c.id.contains("-CMP-")).collect();
    let failed = cmp.iter().filter(|c| c.state == State::Fail).count();
    r.checks.push(Check {
        id: "P13-SUMMARY",
        audit: &[],
        rule: "",
        label: "The compare checks of the asset's panel",
        state: if cmp.is_empty() {
            State::NotRun
        } else if failed > 0 {
            State::Fail
        } else if cmp.iter().any(|c| c.state == State::Warn) {
            State::Warn
        } else {
            State::Pass
        },
        detail: format!("{}: {} checks, {failed} differ", panel.title(), cmp.len()),
        help: "Every check that holds the asset against the second source, from its own panel.",
    });
    r.tables.push(Table {
        title: "What differs",
        columns: vec!["Check", "What", "Answer", "Found"],
        rows: cmp
            .iter()
            .map(|c| {
                vec![
                    c.id.to_owned(),
                    c.label.to_owned(),
                    c.state.key().to_owned(),
                    c.detail.clone(),
                ]
            })
            .collect(),
        help: "The compare checks, one row each.",
    });
    let other = super::report(panel, a, None);
    r.tables.push(Table {
        title: "Side by side",
        columns: vec!["Fact", "This asset", "The other", "Same"],
        rows: summary(&own, &other)
            .into_iter()
            .map(|s| vec![s.label, s.a, s.b, if s.same { "yes".into() } else { "no".into() }])
            .collect(),
        help: "Each fact of the asset's panel for both sources.",
    });
    r
}

/// One row of the side-by-side summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The fact's label.
    pub label: String,
    /// Its value for the asset (empty: not there).
    pub a: String,
    /// Its value for the second source.
    pub b: String,
    /// Equal.
    pub same: bool,
}

/// The facts of two reports side by side, in the first's order then the second's own.
#[must_use]
pub fn summary(a: &Report, b: &Report) -> Vec<Row> {
    let mut out: Vec<Row> = a
        .facts
        .iter()
        .map(|f| {
            let other = b.fact_value(f.label).unwrap_or_default().to_owned();
            Row {
                label: f.label.to_owned(),
                same: other == f.value,
                a: f.value.clone(),
                b: other,
            }
        })
        .collect();
    for f in &b.facts {
        if a.fact_value(f.label).is_none() {
            out.push(Row {
                label: f.label.to_owned(),
                a: String::new(),
                b: f.value.clone(),
                same: false,
            });
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::indexing_slicing, clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;
    use crate::assetview::Origin;
    use crate::assetview::geometry::tests::{layout, mesh};

    #[test]
    fn compare_pairs_runs_the_panel_and_summarises() {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let mut pc = Source::from_bytes("m_lod0_data.res", Origin::GameCopy, mesh(16, &p, &[[0, 1, 2]], false));
        pc.layouts.push(("body".into(), layout(16)));
        let mut xb = Source::from_bytes("m_lod0_data.res", Origin::GameCopy, mesh(12, &p, &[[0, 1, 2]], true));
        xb.layouts.push(("body".into(), layout(12)));
        let r = report(&pc, None);
        assert_eq!(r.check("P13-PAIR").unwrap().state, State::NotRun);
        let r = report(&pc, Some(&xb));
        assert_eq!(r.check("P13-PAIR").unwrap().state, State::Pass);
        assert_eq!(r.check("P13-SUMMARY").unwrap().state, State::Pass, "{:?}", r.tables);
        assert_eq!(
            r.fact_value("It is"),
            Some("the Xbox 360 source (the conversion's input)")
        );
        let side = &r.tables[1];
        assert!(side.rows.iter().any(|row| row[0] == "Byte order" && row[3] == "no"));
        // a texture against a mesh: the wrong file, said
        let t = Source::from_bytes(
            "t.res",
            Origin::GameCopy,
            bc2_formats::itexture::encode(
                &bc2_formats::itexture::Picture {
                    w: 4,
                    h: 4,
                    rgb: vec![[1, 2, 3]; 16],
                },
                bc2_formats::itexture::Format::Dxt1,
                0,
                false,
            ),
        );
        let r = report(&pc, Some(&t));
        assert_eq!(r.check("P13-PAIR").unwrap().state, State::Fail);
    }
}
