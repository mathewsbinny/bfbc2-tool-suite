//! `bfbc2 assetview`: the asset viewer's panels without the window (round AV-CORE, [`bc2_convert::assetview`]) - the
//! same checks the map editor's asset browser shows, as text or JSON, for one asset or a batch audit (AUD-CV2).
//!
//! ```text
//! bfbc2 assetview <asset> [--panel <p>[,<p>...] | --panel all] [--against <asset>] [--json] [--out <file>]
//!                 [--layouts <shader database>] [--against-layouts <shader database>] [--opfor <folder>]
//! bfbc2 assetview panels
//! ```
//!
//! `<asset>` is a file (a modder's own, a converted one, an Xbox 360 source) or a name in the game copy's bundles
//! (`Objects/Props/Crate/Crate_Mesh`, `.../Crate_Mesh_lod0_data.res`, a texture's `.res` name). `--panel` takes
//! `geometry`, `textures`, `compare`, `P1`..`P16` or `AV-P1`..; without it, every panel of the asset's kind runs.
//! `--against` is the second source of the compare checks (DICE's PC twin, the Xbox source, the stock asset a mod
//! replaces). A loose mesh file's vertex layouts come from `--layouts`, its level's shader database file.
//!
//! Exit codes: 0 every check holds; 1 a check failed or an asset did not read; 2 usage or an asset not found.
#![allow(clippy::format_push_string, reason = "text built line by line")]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bc2_convert::assetview::{self, AssetKind, PanelId, Report, Source, State, load};
use bc2_convert::meshview::Index;

const USAGE: &str = "usage: bfbc2 assetview <asset> [--panel <p>[,<p>...]|all] [--against <asset>] [--json] \
                     [--out <file>]\n                       [--layouts <shader database>] [--against-layouts \
                     <shader database>] [--opfor <folder>]\n       bfbc2 assetview panels\n\
                     <asset>: a file, or an asset name in the game copy. Panels: geometry (P1), textures (P2), \
                     compare (P13), apt (P17: a menu movie, see `bfbc2 aptview`); P3-P12, P14-P16 are planned.\n";

fn out(text: &str) {
    use std::io::Write as _;
    let _ = std::io::stdout().write_all(text.as_bytes());
}

fn usage(msg: &str) -> ExitCode {
    eprint!("assetview: {msg}\n{USAGE}");
    ExitCode::from(2)
}

#[derive(Default)]
struct Args {
    asset: Option<String>,
    panels: Option<String>,
    against: Option<String>,
    layouts: Option<PathBuf>,
    against_layouts: Option<PathBuf>,
    opfor: Option<String>,
    out: Option<PathBuf>,
    json: bool,
}

fn parse(argv: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = argv.iter();
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} needs a value"));
        match x.as_str() {
            "--json" => a.json = true,
            "--panel" | "--panels" => a.panels = Some(val(x)?),
            "--against" => a.against = Some(val(x)?),
            "--layouts" => a.layouts = Some(PathBuf::from(val(x)?)),
            "--against-layouts" => a.against_layouts = Some(PathBuf::from(val(x)?)),
            "--opfor" => a.opfor = Some(val(x)?),
            "--out" | "-o" => a.out = Some(PathBuf::from(val(x)?)),
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s => {
                if a.asset.is_some() {
                    return Err(format!("one asset at a time ({s} is a second)"));
                }
                a.asset = Some(s.to_owned());
            }
        }
    }
    Ok(a)
}

/// The game copy's index, read once (only when an asset is named, not a file).
struct Game {
    opfor: Option<String>,
    ix: Option<Result<Index, String>>,
}

impl Game {
    fn index(&mut self) -> Result<&Index, String> {
        if self.ix.is_none() {
            let starts: Vec<PathBuf> = [std::env::current_dir().ok(), std::env::current_exe().ok()]
                .into_iter()
                .flatten()
                .collect();
            let starts: Vec<&Path> = starts.iter().map(PathBuf::as_path).collect();
            let got =
                bc2_gamefs::game::find_opfor(self.opfor.as_deref(), true, bc2_gamefs::game::Beside::Above(&starts))
                    .map_err(|e| e.to_string())
                    .and_then(|root| Index::load(&root.to_string_lossy(), &mut |_| {}).map_err(|e| e.to_string()));
            self.ix = Some(got);
        }
        match &self.ix {
            Some(Ok(ix)) => Ok(ix),
            Some(Err(e)) => Err(e.clone()),
            None => Err("no index".into()),
        }
    }

    fn source(&mut self, name: &str, layouts: Option<&Path>) -> Result<Source, String> {
        let p = Path::new(name);
        if p.is_file() {
            return load::from_file(p, layouts);
        }
        if layouts.is_some() {
            eprintln!("assetview: note: --layouts is for files; {name} is read from the game copy");
        }
        load::from_index(self.index()?, name)
    }
}

fn panels(spec: Option<&str>, kind: AssetKind) -> Result<Vec<PanelId>, String> {
    match spec {
        None => Ok(assetview::panels_for(kind)),
        Some(s) if s.eq_ignore_ascii_case("all") => Ok(PanelId::ALL.to_vec()),
        Some(s) => s
            .split(',')
            .filter(|p| !p.trim().is_empty())
            .map(|p| PanelId::parse(p).ok_or_else(|| format!("no panel {p:?} (geometry, textures, compare, P1-P16)")))
            .collect(),
    }
}

fn text(src: &Source, against: Option<&Source>, reports: &[Report]) -> String {
    let mut s = format!("{}\n  {} - {}\n", src.name, src.kind.label(), src.platform.label());
    if let Some(a) = against {
        s.push_str(&format!(
            "  against {} ({}, {})\n",
            a.name,
            a.kind.label(),
            a.platform.label()
        ));
    }
    for n in src.notes.iter().chain(against.map_or(&[][..], |a| a.notes.as_slice())) {
        s.push_str(&format!("  note: {n}\n"));
    }
    for r in reports {
        let [pass, fail, warn, info, not_run] = r.counts();
        s.push_str(&format!(
            "\n{} {}: {pass} pass, {fail} fail, {warn} warn, {info} info, {not_run} not run\n",
            r.panel.code(),
            r.panel.title()
        ));
        if let Some(e) = &r.error {
            s.push_str(&format!("  error: {e}\n"));
        }
        for f in &r.facts {
            s.push_str(&format!("  {:<28} {}\n", f.label, f.value));
        }
        for c in &r.checks {
            let mark = match c.state {
                State::Pass => "ok  ",
                State::Fail => "FAIL",
                State::Warn => "warn",
                State::Info => "info",
                State::NotRun => "--  ",
            };
            s.push_str(&format!("  [{mark}] {} {}: {}\n", c.id, c.label, c.detail));
        }
    }
    s
}

/// Whether `--panel` names the Menus & HUD (APT) panel (round AV-P17; P17 is not one of AUD-CV1's P1-P16).
fn is_apt_panel(p: &str) -> bool {
    matches!(p.trim().to_lowercase().as_str(), "apt" | "p17" | "av-p17")
}

/// `--panel apt`: the APT panel's own data, which `bfbc2 aptview` writes (a movie is a file, `bundle.fbrb:name`, ...).
#[cfg(feature = "menu")]
fn apt_panel(movie: &str, a: &Args) -> ExitCode {
    let mut args = vec![movie.to_owned()];
    if let Some(o) = &a.against {
        args.extend(["--compare".to_owned(), o.clone()]);
    }
    if let Some(o) = &a.opfor {
        args.extend(["--opfor".to_owned(), o.clone()]);
    }
    if a.json {
        let to = a
            .out
            .as_ref()
            .map_or_else(|| "-".to_owned(), |f| f.to_string_lossy().into_owned());
        args.extend(["--json".to_owned(), to]);
    }
    crate::menu::aptview::main(&args)
}

#[cfg(not(feature = "menu"))]
fn apt_panel(_movie: &str, _a: &Args) -> ExitCode {
    eprintln!("bfbc2 assetview: --panel apt requires the `menu` feature");
    ExitCode::FAILURE
}

/// `bfbc2 assetview ...`.
pub fn main(argv: &[String]) -> ExitCode {
    if argv.first().is_some_and(|a| a == "panels") {
        let mut s = String::new();
        for p in PanelId::ALL {
            s.push_str(&format!(
                "{:<4} {:<12} {:<30} {}  {}\n",
                p.code(),
                p.key(),
                p.title(),
                if p.built() { "built  " } else { "planned" },
                p.task()
            ));
        }
        s.push_str("\nby kind:\n");
        for k in AssetKind::ALL {
            let ps: Vec<String> = assetview::panels_for(k).iter().map(|p| p.key().to_owned()).collect();
            s.push_str(&format!("  {:<8} {}\n", k.key(), ps.join(", ")));
        }
        out(&s);
        return ExitCode::SUCCESS;
    }
    let a = match parse(argv) {
        Ok(a) => a,
        Err(e) => return usage(&e),
    };
    let Some(name) = a.asset.clone() else {
        return usage("which asset?");
    };
    if a.panels.as_deref().is_some_and(is_apt_panel) {
        return apt_panel(&name, &a);
    }
    let mut game = Game {
        opfor: a.opfor.clone(),
        ix: None,
    };
    let src = match game.source(&name, a.layouts.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("assetview: {e}");
            return ExitCode::from(2);
        }
    };
    let against = match a
        .against
        .as_deref()
        .map(|n| game.source(n, a.against_layouts.as_deref()))
    {
        None => None,
        Some(Ok(s)) => Some(s),
        Some(Err(e)) => {
            eprintln!("assetview: --against: {e}");
            return ExitCode::from(2);
        }
    };
    let list = match panels(a.panels.as_deref(), src.kind) {
        Ok(l) => l,
        Err(e) => return usage(&e),
    };
    let reports: Vec<Report> = list
        .iter()
        .map(|&p| assetview::report(p, &src, against.as_ref()))
        .collect();
    let body = if a.json {
        let doc = assetview::document(&src, against.as_ref(), &reports);
        serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n"
    } else {
        text(&src, against.as_ref(), &reports)
    };
    match &a.out {
        Some(f) => {
            if let Err(e) = std::fs::write(f, &body) {
                eprintln!("assetview: {}: {e}", f.display());
                return ExitCode::from(1);
            }
        }
        None => out(&body),
    }
    if reports.iter().all(Report::ok) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn arguments_and_panels() {
        let a = parse(&["x.res".into(), "--panel".into(), "p1,textures".into(), "--json".into()]).unwrap();
        assert_eq!(a.asset.as_deref(), Some("x.res"));
        assert!(a.json);
        assert_eq!(
            panels(a.panels.as_deref(), AssetKind::Mesh).unwrap(),
            vec![PanelId::Geometry, PanelId::Textures]
        );
        assert!(parse(&["--panel".into()]).is_err());
        assert!(parse(&["a".into(), "b".into()]).is_err());
        assert!(panels(Some("nope"), AssetKind::Mesh).is_err());
        assert_eq!(panels(Some("all"), AssetKind::Mesh).unwrap().len(), 16);
        assert!(is_apt_panel("apt") && is_apt_panel(" AV-P17 ") && is_apt_panel("p17"));
        assert!(!is_apt_panel("p16") && !is_apt_panel("textures"));
    }
}
