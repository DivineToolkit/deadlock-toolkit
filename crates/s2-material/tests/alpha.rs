//! The alpha rules against the game: what each colour texture's alpha means, how the compiler packed it, and
//! whether the plan reproduces the params game materials with alpha test or translucency carry.
//!
//! cargo test -p s2-material --test alpha -- --ignored --nocapture

mod common;

use std::collections::BTreeMap;

use s2_material::alpha::{color_alpha, defaults, plan, AlphaMeaning, AlphaMode, Edit};
use s2_material::{Kind, Material, Value};
use s2_testkit::{Corpus, Filter, Report};

// Per param: materials carrying it, and how many carry each value.
type Carried = BTreeMap<&'static str, (usize, BTreeMap<String, usize>)>;

#[test]
#[ignore = "reads the installed game"]
fn alpha_rules_match_the_game() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vmat_c".into()], every_nth: 1, max_per_extension: None };
    let mut all: Vec<(String, Vec<u8>)> = Vec::new();
    corpus.for_each(&filter, |item| all.push((item.path.to_owned(), item.bytes.to_vec())));
    let mut textures = common::Textures::open(&corpus);
    let parsed: Vec<(&String, Material<'_>)> = all.iter().map(|(p, b)| (p, Material::parse(b).unwrap())).collect();

    let mut hero_shaders: BTreeMap<String, usize> = BTreeMap::new();
    let mut meanings: BTreeMap<String, usize> = BTreeMap::new();
    let mut packing = Report::default();
    let mut metal: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    // shader, mode -> (materials, param -> (carried, value -> count))
    let mut carried: BTreeMap<(&'static str, AlphaMode), (usize, Carried)> = BTreeMap::new();
    let mut idempotent = Report::default();
    let mut applied = Report::default();
    let mut blockers: BTreeMap<String, usize> = BTreeMap::new();
    // Which meanings each colour texture serves: a texture shared across meanings was compiled once.
    let mut serves: BTreeMap<&str, Vec<AlphaMeaning>> = BTreeMap::new();
    for (_, m) in &parsed {
        if let Some(c) = color_alpha(m) {
            if let Some(t) = c.texture {
                let v = serves.entry(t).or_default();
                if !v.contains(&c.meaning) {
                    v.push(c.meaning);
                }
            }
        }
    }
    for (path, m) in &parsed {
        if path.starts_with("models/heroes") {
            *hero_shaders.entry(m.shader().to_owned()).or_default() += 1;
        }
        let Some(c) = color_alpha(m) else { continue };
        let g = format!("{} {:?}", c.shader, c.meaning);
        *meanings.entry(g.clone()).or_default() += 1;
        // The colour texture's mip filters against the packing for this meaning.
        if let (Some(t), Some(p)) = (c.texture, c.packing) {
            match textures.get(t) {
                None => packing.pass(&format!("{g} (texture not shipped)")),
                Some(tex) if tex.standalone => packing.pass(&format!("{g} (standalone texture)")),
                Some(tex) if tex.mips == p.mips() => packing.pass(&g),
                Some(_) if serves.get(t).is_some_and(|v| v.len() > 1) => packing.pass(&format!("{g} (texture shared with materials of another meaning)")),
                Some(tex) => packing.fail(&g, path, &format!("{t}: mips {:?}, want {:?}", tex.mips, p.mips())),
            }
        }
        if let AlphaMeaning::Translucency(mode) = c.meaning {
            let e = metal.entry(format!("{} {mode:?}", c.shader)).or_default();
            e.0 += 1;
            e.1 += usize::from(m.get(Kind::Texture, "g_tMetalness").is_some());
            // The plan's params on game materials of that kind.
            let p = plan(m, mode).unwrap();
            let entry = carried.entry((c.shader, mode)).or_default();
            entry.0 += 1;
            for &(name, _) in defaults(c.shader, mode) {
                let x = entry.1.entry(name).or_default();
                if let Some(Value::Float(v)) = m.get(Kind::Float, name) {
                    x.0 += 1;
                    *x.1.entry(format!("{v}")).or_default() += 1;
                }
            }
            // On a material already in the mode the plan only adds the defaults it lacks, and clears a feature
            // the shader's rules say needs the other mode.
            let defaults_only = p.edits.iter().all(|e| matches!(e, Edit::DefaultFloat { .. }));
            let clears = p.edits.iter().all(|e| matches!(e, Edit::DefaultFloat { .. } | Edit::ClearFeature { .. }));
            if defaults_only && p.metalness.is_none() && p.blockers.is_empty() {
                idempotent.pass(&format!("{} {mode:?}", c.shader));
            } else if defaults_only && p.metalness.is_none() {
                idempotent.pass(&format!("{} {mode:?} (game file already breaks a rule: {})", c.shader, p.blockers.join(", ")));
            } else if clears && p.metalness.is_none() && p.blockers.is_empty() {
                let what: Vec<String> = p.edits.iter().filter_map(|e| if let Edit::ClearFeature { name } = e { Some(name.clone()) } else { None }).collect();
                idempotent.pass(&format!("{} {mode:?} (clears {})", c.shader, what.join(", ")));
            } else {
                idempotent.fail(&format!("{} {mode:?}", c.shader), path, &format!("{:?}", p.edits));
            }
        }
        // Opaque hero pbr materials: both plans apply and give the meaning they promise.
        if c.meaning == AlphaMeaning::Metalness && path.starts_with("models/heroes") {
            for mode in [AlphaMode::AlphaTest, AlphaMode::Translucent] {
                let p = plan(m, mode).unwrap();
                if !p.blockers.is_empty() {
                    *blockers.entry(format!("{mode:?} {:?}", p.blockers)).or_default() += 1;
                    continue;
                }
                let mut e = m.clone();
                let r = p.apply(&mut e, Some("materials/test/metal.vtex")).and_then(|_| e.to_bytes());
                let ok = r.ok().and_then(|out| {
                    let back = Material::parse(&out).ok()?;
                    let c = color_alpha(&back)?;
                    Some(c.meaning == AlphaMeaning::Translucency(mode) && back.get(Kind::Texture, "g_tMetalness").is_some())
                });
                if ok == Some(true) {
                    applied.pass(&format!("{mode:?}"));
                } else {
                    applied.fail(&format!("{mode:?}"), path, "the plan did not give the mode");
                }
            }
        }
    }
    println!("hero materials by shader: {hero_shaders:?}");
    println!("colour alpha meanings: {meanings:#?}");
    println!("\n## colour texture mip filters = the packing of its meaning\n");
    packing.print();
    println!("\nalpha-test / translucent materials with g_tMetalness: {metal:?}");
    println!("\nplan params carried by game materials of each kind:");
    for ((shader, mode), (n, params)) in &carried {
        for (name, (k, values)) in params {
            let mut top: Vec<_> = values.iter().collect();
            top.sort_by(|a, b| b.1.cmp(a.1));
            println!("  {shader} {mode:?}: {name} in {k} of {n}, most common {:?}", top.first());
        }
    }
    println!("\n## plan on a material already in the mode: only missing defaults\n");
    idempotent.print();
    println!("\n## plan applied to every opaque hero pbr material\n");
    applied.print();
    println!("blocked: {blockers:?}");

    packing.assert_all_pass();
    idempotent.assert_all_pass();
    applied.assert_all_pass();
    // The plan's defaults are what most game materials of that kind carry, with the value they carry most.
    for ((shader, mode), (n, params)) in &carried {
        for (name, (k, values)) in params {
            assert!(*k as f64 >= 0.85 * *n as f64, "{shader} {mode:?} {name}: {k} of {n}");
            let top = values.iter().max_by_key(|(_, c)| **c).map(|(v, _)| v.clone());
            let want = defaults(shader, *mode).iter().find(|(x, _)| x == name).map(|(_, v)| format!("{v}"));
            assert_eq!(top, want, "{shader} {mode:?} {name}");
        }
    }
    assert_eq!(meanings.get("pbr.vfx Metalness"), Some(&2237));
    assert_eq!(meanings.get("pbr.vfx Translucency(AlphaTest)"), Some(&348));
    assert_eq!(meanings.get("pbr.vfx Translucency(Translucent)"), Some(&664));
}
