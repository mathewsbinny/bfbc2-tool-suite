//! What a level's Dx9 database holds next to its Dx10 / Dx11 ones (round RQ-DX9's reading of DICE's data): per mesh,
//! each API's draws (program, input elements, textures, samplers, state, class); the Dx9 shaders' tokens written out
//! (`<out>/<mesh word>_<part>_{vs,ps}.cso`, for `fxc /dumpbin`); and over the whole Dx9 database, how its programs'
//! alpha test is carried (state bit 0x10 against `texkill`) and the sampler-state records' bytes.
//!
//! `cargo run -p bc2-render --example dx9_probe -- <opfor> <level> <out> [--patch <entry>] <mesh>...`
#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::format_collect,
    clippy::iter_over_hash_type,
    missing_docs
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use bc2_render::files::{Files, level_folders};
use bc2_render::material::{Db, TextureFiles, prepare};
use bc2_render::{dx9, dxbc};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (opfor, lv, out) = (PathBuf::from(&a[1]), a[2].clone(), PathBuf::from(&a[3]));
    std::fs::create_dir_all(&out).ok();
    let files = Files::new(&level_folders(&opfor, &lv));
    let mut dbs = Vec::new();
    for api in [9u32, 10, 11] {
        let n = format!("levels/{lv}/shaders/dx{api}_single.res");
        let db = Db::parse_api(&files.read(&n).expect("database"), api).expect("parses");
        println!(
            "dx{api}: {} entries, {} programs, {} vs, {} ps",
            db.entries.len(),
            db.programs.len(),
            db.vs.len(),
            db.ps.len()
        );
        dbs.push((api, db));
    }
    // the Dx9 database's alpha test, sampler records, constant table names
    let d9 = &dbs[0].1;
    let mut tested = [0usize; 4]; // [0x10 with texkill, 0x10 without, no 0x10 with texkill, a2c]
    let mut words: BTreeMap<u32, usize> = BTreeMap::new();
    for p in &d9.programs {
        let ps = &d9.ps[p.ps];
        let k = dx9::kills(&ps.code);
        let t = p.state.0 & 0x10 != 0;
        *words.entry(p.state.0).or_default() += 1;
        match (t, k) {
            (true, true) => tested[0] += 1,
            (true, false) => tested[1] += 1,
            (false, true) => tested[2] += 1,
            _ => {}
        }
        if p.state.0 & 0x20 != 0 {
            tested[3] += 1;
        }
    }
    println!(
        "dx9 alpha test: state 0x10 and texkill {}, 0x10 without texkill {}, texkill without 0x10 {}, a2c {}",
        tested[0], tested[1], tested[2], tested[3]
    );
    println!("dx9 state words: {} distinct", words.len());
    let mut recs: BTreeMap<String, usize> = BTreeMap::new();
    let mut lens: BTreeMap<usize, usize> = BTreeMap::new();
    for s in d9.ps.iter().chain(&d9.vs) {
        let b = d9.param(s.param);
        let n = b.get(0x1e).copied().map_or(0, usize::from);
        if n == 0 {
            continue;
        }
        let start = bc2_render::u32_at(b, 0x14) as usize;
        let end = bc2_render::u32_at(b, 0) as usize;
        *lens.entry((end.saturating_sub(start)) / n).or_default() += 1;
        for i in 0..n {
            let o = start + 60 * i;
            if let Some(r) = b.get(o..o + 60) {
                *recs.entry(hex(r)).or_default() += 1;
            }
        }
    }
    println!(
        "dx9 sampler records: {} distinct; bytes per record (block tail / n): {lens:?}",
        recs.len()
    );
    let mut rv: Vec<(&String, &usize)> = recs.iter().collect();
    rv.sort_by(|x, y| y.1.cmp(x.1));
    for (r, n) in rv.iter().take(12) {
        println!("  {n:6} {r}");
    }
    let d11 = &dbs[2].1;
    let mut recs11: BTreeMap<String, usize> = BTreeMap::new();
    for s in &d11.ps {
        for (reg, d) in d11.samplers(d11.param(s.param)) {
            *recs11.entry(format!("{reg:02} {}", hex(&d))).or_default() += 1;
        }
    }
    let mut rv: Vec<(&String, &usize)> = recs11.iter().collect();
    rv.sort_by(|x, y| y.1.cmp(x.1));
    println!("dx11 sampler records: {} distinct", recs11.len());
    for (r, n) in rv.iter().take(6) {
        println!("  {n:6} {r}");
    }
    // the Dx9 layouts of terrain entries (patches, strips) beside their Dx11 twins
    for (api, db) in [(9u32, &dbs[0].1), (11, &dbs[2].1)] {
        let mut lay: BTreeMap<String, (usize, String, String)> = BTreeMap::new();
        for (name, g) in &db.entries {
            let n = String::from_utf8_lossy(name).into_owned();
            if !n.starts_with("terrains/") {
                continue;
            }
            let kind = if n.contains("/patchmaskshaders/") {
                "patch"
            } else {
                "other"
            };
            for &k in db.groups.get(g).map_or(&[][..], Vec::as_slice) {
                let p = &db.programs[k];
                if p.key_byte(0x30) != 0 || p.key_byte(0x34) != 0 {
                    continue;
                }
                let e = db
                    .elements(&db.vs[p.vs].tail)
                    .iter()
                    .map(|e| format!("{}/{}:{}@{}s{}", e.usage, e.semantic, e.format, e.offset, e.slot))
                    .collect::<Vec<_>>()
                    .join(" ");
                let ent = lay
                    .entry(format!("{} {kind}", hex(&p.layout())))
                    .or_insert((0, e, n.clone()));
                ent.0 += 1;
            }
        }
        for (l, (c, e, n)) in &lay {
            println!("dx{api} terrain layout {l}: {c} programs, elements {e} (e.g. {n})");
        }
    }
    let mut cache = TextureFiles::new();
    let mut k = 1usize;
    let mut patch: Option<String> = None;
    while k < a.len() {
        if a[k] == "--patch" {
            patch = Some(a[k + 1].clone());
        }
        k += 1;
    }
    for m in a
        .iter()
        .skip(4)
        .filter(|s| !s.starts_with("--") && Some(*s) != patch.as_ref())
    {
        for (api, db) in &dbs {
            let p = prepare(&files, db, m, "Textures/Sky/Sky_Beach_Generic_RGBA16f", &mut cache);
            println!("== dx{api} {m}: {} draws; notes {:?}", p.draws.len(), p.notes);
            for d in &p.draws {
                println!(
                    "  {} prog {} class {} state {:?} stride {} kind {} form {}",
                    d.part,
                    d.program,
                    d.class,
                    d.state.map(|s| s.word),
                    d.stride,
                    d.kind,
                    db.programs[d.program].key_byte(0x57)
                );
                println!(
                    "    elements {:?}",
                    d.elements
                        .iter()
                        .map(|e| (e.usage, e.semantic, e.format, e.slot, e.offset))
                        .collect::<Vec<_>>()
                );
                println!(
                    "    textures {:?}",
                    d.textures
                        .iter()
                        .map(|(s, n)| {
                            let f = cache.get(n).cloned().flatten().map(|b| {
                                (
                                    bc2_render::u32_at(&b, 8),
                                    bc2_render::u32_at(&b, 12),
                                    bc2_render::u32_at(&b, 4),
                                )
                            });
                            format!("s{s} {n} fmt/flags/type {f:?}")
                        })
                        .collect::<Vec<_>>()
                );
                for (r, s) in &d.samplers {
                    println!("    sampler s{r} {}", hex(s));
                }
                let g: Vec<String> = d
                    .vs_reflect
                    .globals
                    .iter()
                    .map(|v| format!("{}@{}+{}", v.name, v.offset / 16, v.size / 16))
                    .collect();
                println!("    vs globals {g:?}");
                let g: Vec<String> = d
                    .ps_reflect
                    .globals
                    .iter()
                    .map(|v| format!("{}@{}+{}", v.name, v.offset / 16, v.size / 16))
                    .collect();
                println!("    ps globals {g:?} window {:?}", d.ps_window);
                let r: Vec<String> = d
                    .ps_reflect
                    .resources
                    .iter()
                    .filter(|r| r.kind == 2)
                    .map(|r| format!("{}@{}/{}", r.name, r.point, r.dim))
                    .collect();
                println!("    ps textures {r:?}");
                println!(
                    "    material {:?}",
                    d.material.iter().map(|(r, _)| *r).collect::<Vec<_>>()
                );
                if *api == 9 {
                    let word = m.rsplit('/').next().unwrap_or(m);
                    let stem = format!("{word}_{}", d.part).replace(['/', ' ', '|'], "_");
                    let lay = db.programs[d.program].layout();
                    for &k in db.entry_programs(&d.entry).unwrap_or_default() {
                        let p = &db.programs[k];
                        if p.layout() != lay {
                            continue;
                        }
                        println!(
                            "    variant prog {k} key {} vs flag {} ps flag {} ps {} samplers {:?}",
                            hex(&p.key),
                            db.vs[p.vs].flag,
                            db.ps[p.ps].flag,
                            p.ps,
                            db.samplers(db.param(db.ps[p.ps].param))
                                .iter()
                                .map(|(r, s)| format!("s{r}:{}", hex(s)))
                                .collect::<Vec<_>>()
                        );
                    }
                    std::fs::write(out.join(format!("{stem}_vs.cso")), d.vs.as_slice()).unwrap();
                    std::fs::write(out.join(format!("{stem}_ps.cso")), d.ps.as_slice()).unwrap();
                    let c: Vec<String> = dx9::constants(&d.vs)
                        .iter()
                        .map(|c| format!("{}:{}{}+{} c{}t{}", c.name, c.set, c.register, c.count, c.class, c.ty))
                        .collect();
                    println!("    vs ctab {c:?}");
                } else {
                    println!("    compiler {}", dxbc::compiler(&d.ps));
                    let word = m.rsplit('/').next().unwrap_or(m);
                    let stem = format!("{word}_{}", d.part).replace(['/', ' ', '|'], "_");
                    std::fs::write(out.join(format!("{stem}_dx{api}_ps.cso")), d.ps.as_slice()).unwrap();
                }
            }
        }
    }
    if let Some(e) = patch {
        for (api, db) in &dbs {
            let Some(progs) = db.entry_programs(&e) else {
                println!("dx{api}: {e} not found");
                continue;
            };
            println!("== dx{api} patch {e}: {} programs", progs.len());
            for &k in progs {
                let p = &db.programs[k];
                if p.key_byte(0x30) != 0 || p.key_byte(0x34) != 0 {
                    continue;
                }
                let vs = &db.vs[p.vs];
                println!(
                    "  prog {k} layout {} light {} state {:#x}",
                    hex(&p.layout()),
                    p.key_byte(0x38),
                    p.state.0
                );
                println!(
                    "    elements {:?}",
                    db.elements(&vs.tail)
                        .iter()
                        .map(|e| (e.usage, e.semantic, e.format, e.slot, e.offset))
                        .collect::<Vec<_>>()
                );
                if *api == 9 {
                    let c: Vec<String> = dx9::constants(&vs.code)
                        .iter()
                        .map(|c| format!("{}:{}{}+{}", c.name, c.set, c.register, c.count))
                        .collect();
                    println!("    vs ctab {c:?}");
                    let ps = &db.ps[p.ps];
                    let c: Vec<String> = dx9::constants(&ps.code)
                        .iter()
                        .map(|c| format!("{}:{}{}+{}", c.name, c.set, c.register, c.count))
                        .collect();
                    println!("    ps ctab {c:?}");
                    std::fs::write(out.join(format!("patch_{k}_vs.cso")), vs.code.as_slice()).unwrap();
                    std::fs::write(out.join(format!("patch_{k}_ps.cso")), ps.code.as_slice()).unwrap();
                    let vb = db.param(vs.param);
                    println!(
                        "    vs block constants {:?}",
                        bc2_formats::shaderdb::query::block_constants(vb, false)
                            .iter()
                            .map(|c| (String::from_utf8_lossy(c.name).into_owned(), c.register))
                            .collect::<Vec<_>>()
                    );
                    let b2 = db.param(p.block2);
                    println!(
                        "    block2 constants {:?} engine textures {:?}",
                        bc2_formats::shaderdb::query::block_constants(b2, false)
                            .iter()
                            .map(|c| (String::from_utf8_lossy(c.name).into_owned(), c.register))
                            .collect::<Vec<_>>(),
                        bc2_formats::shaderdb::query::block_engine_textures(b2, false)
                            .iter()
                            .map(|(n, s)| (String::from_utf8_lossy(n).into_owned(), *s))
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
    }
}
