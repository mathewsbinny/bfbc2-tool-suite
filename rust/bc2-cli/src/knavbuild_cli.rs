//! `bfbc2 knavbuild <level> [--out <path>] [--opfor <dir>] [--no-linker] [--strict-seams] [--compare]`:
//! CLI entry point for `k-navbuild` (the standalone end-to-end Kynapse `CMapBuilder` + `Linker` pipeline).

use std::path::PathBuf;
use std::process::ExitCode;

use bc2_navbuild::inputs::{self, Root};
use bc2_navbuild::pyjson::Value as NValue;
use bc2_navbuild::stage::Log;
use k_navbuild::KynapseConfig;

use crate::navshared::{hpdcheck, parityrow};
use crate::navtools::pycommon::find_opfor;
use crate::pystdio;

const USAGE: &str = "\
Usage: bfbc2 knavbuild <level> [--out <path>] [--opfor <dir>] [--no-linker] [--strict-seams] [--compare]

Builds <level> with k-navbuild (end-to-end Kynapse CMapBuilder 0x011460F0 + walkable Linker),
writes work\\navkit\\knavbuild\\<level>.hpd (or --out), runs hpdcheck, and with --compare prints
the DICE navparity metrics.
";

struct StdoutLog(std::time::Instant);

impl Log for StdoutLog {
    fn line(&mut self, text: &str) {
        pystdio::emit(&format!("  {text}\n"), "");
    }

    fn seconds(&self) -> f64 {
        self.0.elapsed().as_secs_f64()
    }
}

#[expect(clippy::cast_precision_loss, reason = "JSON numeric stats fit comfortably in f64")]
fn num_of(row: &[(String, NValue)], key: &str) -> f64 {
    row.iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, v)| match v {
            NValue::Float(f) => Some(*f),
            NValue::Int(i) => Some(*i as f64),
            _ => None,
        })
        .unwrap_or(0.0)
}

fn int_of(row: &[(String, NValue)], key: &str) -> i128 {
    row.iter()
        .find(|(k, _)| k == key)
        .and_then(|(_, v)| match v {
            NValue::Int(i) => Some(*i),
            _ => None,
        })
        .unwrap_or(0)
}

#[expect(clippy::too_many_lines, reason = "CLI entry point")]
pub fn main(args: &[String]) -> ExitCode {
    if args.is_empty() || args.iter().any(|a| matches!(a.as_str(), "--help" | "-h" | "/?")) {
        pystdio::emit(USAGE, "");
        return ExitCode::from(u8::from(args.is_empty()) * 2);
    }

    let mut level: Option<String> = None;
    let mut out_arg: Option<String> = None;
    let mut opfor_arg: Option<String> = None;
    let mut cfg = KynapseConfig::infantry(false);
    let mut compare = false;

    let mut i = 0;
    while i < args.len() {
        let Some(a) = args.get(i).map(String::as_str) else {
            break;
        };
        match a {
            "--out" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    pystdio::emit("", "knavbuild: --out requires a path\n");
                    return ExitCode::from(2);
                };
                out_arg = Some(v.clone());
            }
            "--opfor" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    pystdio::emit("", "knavbuild: --opfor requires a directory\n");
                    return ExitCode::from(2);
                };
                opfor_arg = Some(v.clone());
            }
            "--no-linker" => cfg.linker_stitch = false,
            "--strict-seams" => cfg.strict_area_seams = true,
            "--compare" => compare = true,
            other if other.starts_with('-') => {
                pystdio::emit("", &format!("knavbuild: unknown option {other:?}\n{USAGE}"));
                return ExitCode::from(2);
            }
            other => {
                if level.is_some() {
                    pystdio::emit("", &format!("knavbuild: unexpected argument {other:?}\n{USAGE}"));
                    return ExitCode::from(2);
                }
                level = Some(other.to_lowercase());
            }
        }
        i += 1;
    }

    let Some(lv) = level else {
        pystdio::emit("", &format!("knavbuild: missing <level>\n{USAGE}"));
        return ExitCode::from(2);
    };

    let root = match find_opfor(opfor_arg.as_deref(), "KNavBuildError") {
        Ok(r) => r,
        Err(e) => {
            pystdio::emit("", &format!("knavbuild: {e:?}\n"));
            return ExitCode::from(1);
        }
    };
    let r = match Root::new(&root) {
        Ok(r) => r,
        Err(e) => {
            pystdio::emit("", &format!("knavbuild: {e}\n"));
            return ExitCode::from(1);
        }
    };
    let inp = match inputs::regress_inputs(&r, &lv, &inputs::quiet_tool) {
        Ok(inp) => inp,
        Err(e) => {
            pystdio::emit("", &format!("knavbuild: {e}\n"));
            return ExitCode::from(1);
        }
    };

    let out_path = match out_arg {
        Some(p) => PathBuf::from(p),
        None => PathBuf::from(&root)
            .join("work")
            .join("navkit")
            .join("knavbuild")
            .join(format!("{lv}.hpd")),
    };

    let t0 = std::time::Instant::now();
    let mut lg = StdoutLog(t0);
    let report = match k_navbuild::build_level(&inp, &out_path, &cfg, inputs::local_clock(), &mut lg) {
        Ok(rep) => rep,
        Err(e) => {
            pystdio::emit("", &format!("knavbuild: build failed: {e}\n"));
            return ExitCode::from(1);
        }
    };

    let out_str = out_path.to_string_lossy();
    let problems = match hpdcheck::check(&out_str) {
        Ok(p) => p,
        Err(e) => {
            pystdio::emit("", &format!("knavbuild: hpdcheck failed: {e:?}\n"));
            return ExitCode::from(1);
        }
    };
    let mut bad = 0usize;
    for (name, errs) in hpdcheck::CHECKS.iter().zip(&problems) {
        if !errs.is_empty() {
            bad += errs.len();
            pystdio::emit(
                "",
                &format!(
                    "  hpdcheck {name}: {} problem(s) - {}\n",
                    errs.len(),
                    errs.first().map_or("", String::as_str)
                ),
            );
        }
    }
    pystdio::emit(
        &format!(
            "knavbuild {lv}: {} sectors, {} nodes, {} edges, {} bytes, {} structure problems ({:.1} s)\n",
            report.sectors,
            report.nodes,
            report.edges,
            report.bytes,
            bad,
            t0.elapsed().as_secs_f64()
        ),
        "",
    );

    if compare {
        match parityrow::row(&root, &lv, &out_str) {
            Ok(row) => {
                pystdio::emit(
                    &format!(
                        "  parity {lv}: ground {:.2}  extra {:.2}  paired {:.2}  connect {:.2}  over {:.2}  AI {:.1}  areas {} (detailed {})\n",
                        num_of(&row, "ground"),
                        num_of(&row, "extra_ground"),
                        num_of(&row, "nodes_paired"),
                        num_of(&row, "connectivity"),
                        num_of(&row, "over_connection"),
                        num_of(&row, "ai_coverage"),
                        int_of(&row, "areas_candidate"),
                        int_of(&row, "detailed_candidate"),
                    ),
                    "",
                );
            }
            Err(e) => {
                pystdio::emit("", &format!("  parity {lv}: skipped ({e:?})\n"));
            }
        }
    }

    ExitCode::from(u8::from(bad > 0))
}
