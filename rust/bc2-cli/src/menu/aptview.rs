//! Round AV-P17: `bfbc2 aptview`, the asset viewer's "Menus & HUD (APT)" panel without a window: the same data
//! (`bc2_menu::aptview`) as a summary or as JSON, one movie or two compared.
//!
//!     bfbc2 aptview <movie> [--compare <movie>] [--exe <BFBC2Game.exe>] [--census <trace.json>]
//!                   [--lang <language> | --loc <language file>] [--frame <n>] [--opfor <folder>] [--json <out|->]
//!
//! Exit codes: 0 done, 1 an error (its message on stderr), 2 a usage error.

use std::process::ExitCode;

use bc2_menu::aptview::{Bindings, Context, Verdict, View, diff};

const USAGE: &str = "usage: bfbc2 aptview <movie> [--compare <movie>] [--exe <BFBC2Game.exe>] [--census <trace.json>]\n\
     \x20                    [--lang <language> | --loc <language file>] [--frame <n>] [--opfor <folder>] [--json <out|->]\n\
     \n\
     The asset viewer's Menus & HUD (APT) panel as text or JSON: the timeline, the display list of a frame, the\n\
     characters, the byte code and its functions (DefineFunction2 register counts and flags), what the movie asks\n\
     of the engine (extern reads, FSCommands, events) and its strings.\n\
     \n\
     <movie>      a menu .res, a .apt (its .const beside it), <bundle.fbrb>:<name>, pristine:<name> or a name\n\
     \x20            from the main menu bundle (Project OPFOR's)\n\
     --compare    a second movie: the differences of functions, engine names, labels and strings\n\
     --exe        BFBC2Game.exe: each engine name flagged registered or unbound on the PC\n\
     --census     XBM34-0's census (trace.json): names battlefield-opfor's host answers\n\
     --lang/--loc the localization keys' texts (a language of the game copy, or a language_*.bin)\n\
     --frame      the display list of this frame of the movie's timeline (JSON)\n\
     --json       write the panel's data as JSON to this file (- for the standard output)\n";

#[allow(clippy::print_stderr)]
fn fail(msg: &str) -> ExitCode {
    eprintln!("error: {msg}");
    ExitCode::from(1)
}

#[allow(clippy::print_stderr)]
fn usage(msg: &str) -> ExitCode {
    if !msg.is_empty() {
        eprintln!("error: {msg}");
    }
    eprint!("{USAGE}");
    ExitCode::from(2)
}

/// The summary lines of a movie.
fn summary(v: &View) -> Vec<String> {
    let mut out = vec![format!(
        "{}: {} {} x {}, {} frame(s), {} character(s), {} sprite timeline(s), {} ms per frame",
        v.label,
        v.platform,
        v.width,
        v.height,
        v.timelines.first().map_or(0, |t| t.frames.len()),
        v.characters.len(),
        v.timelines.len().saturating_sub(1),
        v.ms_per_frame
    )];
    let labels: Vec<String> = v
        .timelines
        .first()
        .into_iter()
        .flat_map(|t| t.frames.iter())
        .flat_map(|f| f.labels.iter().map(move |l| format!("{l} ({})", f.index)))
        .collect();
    if !labels.is_empty() {
        out.push(format!("  frame labels: {}", labels.join(", ")));
    }
    let n: usize = v.streams.iter().map(|s| s.instructions.len()).sum();
    out.push(format!(
        "  code: {} stream(s), {n} instruction(s), {} function(s) ({} DefineFunction2, {} read exchanged), {} constant(s), {} pool(s)",
        v.streams.len(),
        v.functions.len(),
        v.fn2_exchanged.1,
        v.fn2_exchanged.0,
        v.constants.len(),
        v.pools.len()
    ));
    for kind in ["extern", "extern_param", "extern_write", "fscommand", "event"] {
        let names: Vec<String> = v
            .engine
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| match e.binding.verdict {
                Verdict::NotChecked => e.name.clone(),
                Verdict::Registered => format!("{} (registered)", e.name),
                Verdict::NoGetterCase => format!("{} (no getter case)", e.name),
                Verdict::HostFed => format!("{} (host)", e.name),
                Verdict::Unbound => format!("{} (UNBOUND)", e.name),
            })
            .collect();
        if !names.is_empty() {
            out.push(format!("  {kind}: {}", names.join(", ")));
        }
    }
    let keys = v.strings.iter().filter(|s| s.loc_key).count();
    out.push(format!("  strings: {} ({keys} localization key(s))", v.strings.len()));
    for p in &v.platform_checks {
        out.push(format!(
            "  platform compare at {:#x}: \"{}\"{}{}",
            p.at,
            p.value,
            if p.reads_platform { ", reads platform" } else { "" },
            p.compare.as_ref().map_or(String::new(), |c| format!(", {c}"))
        ));
    }
    for n in &v.notes {
        out.push(format!("  {}: {}", n.level, n.text));
    }
    out
}

/// `bfbc2 aptview`.
#[allow(clippy::print_stdout, clippy::too_many_lines)]
pub fn main(args: &[String]) -> ExitCode {
    let mut movie = None;
    let mut opts: std::collections::HashMap<&str, String> = std::collections::HashMap::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--compare" | "--exe" | "--census" | "--lang" | "--loc" | "--frame" | "--opfor" | "--json" => {
                let Some(v) = it.next() else {
                    return usage(&format!("{a} needs a value"));
                };
                opts.insert(
                    match a.as_str() {
                        "--compare" => "compare",
                        "--exe" => "exe",
                        "--census" => "census",
                        "--lang" => "lang",
                        "--loc" => "loc",
                        "--frame" => "frame",
                        "--opfor" => "opfor",
                        _ => "json",
                    },
                    v.clone(),
                );
            }
            f if f.starts_with("--") => return usage(&format!("unknown option {f}")),
            m if movie.is_none() => movie = Some(m.to_owned()),
            m => return usage(&format!("one movie only ({m}): use --compare for a second")),
        }
    }
    let Some(movie) = movie else { return usage("") };
    let root = opts.get("opfor").map(String::as_str);
    let frame = match opts.get("frame").map(|f| f.parse::<usize>()) {
        None => None,
        Some(Ok(f)) => Some(f),
        Some(Err(_)) => return usage("--frame needs a frame number (from 0)"),
    };
    let mut bindings = None;
    if opts.contains_key("exe") || opts.contains_key("census") {
        let mut b = Bindings::default();
        if let Some(exe) = opts.get("exe") {
            let img = match super::open_exe(exe) {
                Ok(i) => i,
                Err(e) => return fail(&e.to_string()),
            };
            if let Err(e) = b.read_image(&img) {
                return fail(&e.to_string());
            }
        }
        if let Some(c) = opts.get("census")
            && let Err(e) = b.read_census(c)
        {
            return fail(&e.to_string());
        }
        bindings = Some(b);
    }
    let loc = match (opts.get("lang"), opts.get("loc")) {
        (None, None) => None,
        (lang, path) => {
            match bc2_menu::loc::load(lang.map_or("english", String::as_str), root, path.map(String::as_str)) {
                Ok(l) => Some(l),
                Err(e) => return fail(&e.to_string()),
            }
        }
    };
    let cx = Context {
        bindings: bindings.as_ref(),
        loc: loc.as_ref(),
    };
    let a = match View::load(&movie, root, &cx) {
        Ok(v) => v,
        Err(e) => return fail(&e.to_string()),
    };
    let b = match opts.get("compare").map(|m| View::load(m, root, &cx)) {
        None => None,
        Some(Ok(v)) => Some(v),
        Some(Err(e)) => return fail(&e.to_string()),
    };
    let mut lines = summary(&a);
    let mut doc = a.to_json(frame);
    if let Some(b) = &b {
        lines.extend(summary(b));
        let d = diff(&a, b);
        lines.push(format!("compare: {} difference(s)", d.len()));
        for (part, rows) in [
            ("header", &d.header),
            ("functions", &d.functions),
            ("engine", &d.engine),
            ("labels", &d.labels),
            ("strings", &d.strings),
        ] {
            for c in rows.iter().take(40) {
                lines.push(format!(
                    "  {part} {:?} {}: {} -> {}",
                    c.kind,
                    c.key,
                    c.a.as_deref().unwrap_or("-"),
                    c.b.as_deref().unwrap_or("-")
                ));
            }
            if rows.len() > 40 {
                lines.push(format!("  {part}: {} more", rows.len() - 40));
            }
        }
        doc = serde_json::json!({ "a": doc, "b": b.to_json(frame), "diff": d });
    }
    match opts.get("json").map(String::as_str) {
        Some("-") => {
            println!("{doc}");
            return ExitCode::SUCCESS;
        }
        Some(out) => {
            let text = doc.to_string();
            if let Err(e) = bc2_gamefs::atomic::write(std::path::Path::new(out), &[text.as_bytes()]) {
                return fail(&format!("{out}: {e}"));
            }
            lines.push(format!("-> {out}"));
        }
        None => {}
    }
    println!("{}", lines.join("\n"));
    ExitCode::SUCCESS
}
