//! The checks over every game material, with each material's shader and the textures it names.
//!
//! cargo test -p s2-material --features shader --test checks -- --ignored --nocapture
#![cfg(feature = "shader")]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use s2_material::checks::{check, Finding, TextureFacts};
use s2_material::shader::ShaderInfo;
use s2_material::Material;
use s2_testkit::{Corpus, Filter};
use s2_vpk::VpkArchive;

#[test]
#[ignore = "reads the installed game"]
fn checks_over_the_game() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vmat_c".into()], every_nth: 1, max_per_extension: None };
    let mut all: Vec<(String, Vec<u8>)> = Vec::new();
    corpus.for_each(&filter, |item| all.push((item.path.to_owned(), item.bytes.to_vec())));
    let install = corpus.install();
    let citadel = VpkArchive::open(install.citadel_dir().join("shaders_pc_dir.vpk")).unwrap();
    let core = VpkArchive::open(install.core_dir().join("shaders_pc_dir.vpk")).unwrap();
    let mut textures = common::Textures::open(&corpus);
    let mut shaders: BTreeMap<String, Option<ShaderInfo>> = BTreeMap::new();
    let mut classes: BTreeMap<&'static str, (usize, BTreeSet<String>)> = BTreeMap::new();
    let mut detail: BTreeMap<String, usize> = BTreeMap::new();
    let (mut checked, mut clean, mut no_shader) = (0usize, 0usize, 0usize);
    for (path, bytes) in &all {
        let m = Material::parse(bytes).unwrap();
        let shader = shaders.entry(m.shader().to_owned()).or_insert_with(|| ShaderInfo::load(&[&citadel, &core], m.shader()).ok());
        let Some(shader) = shader.as_ref() else {
            no_shader += 1;
            continue;
        };
        // Facts for every texture the material names, read first so the closure only looks them up.
        let facts: BTreeMap<String, Option<TextureFacts>> =
            m.textures().map(|(_, t)| (t.to_owned(), textures.get(t).map(|x| TextureFacts::new(x.format.map(str::to_owned), x.mips, x.standalone)))).collect();
        let findings = check(&m, shader, &|t| facts.get(t).cloned().flatten());
        checked += 1;
        clean += usize::from(findings.is_empty());
        let mut seen = BTreeSet::new();
        for f in &findings {
            let e = classes.entry(f.class()).or_default();
            e.0 += 1;
            if seen.insert(f.class()) {
                e.1.insert(path.clone());
            }
            let key = match f {
                Finding::Undeclared { name, .. } => format!("undeclared {} {name}", m.shader()),
                Finding::OutOfRange { name, value, min, max } => format!("range {} {name} {value:?} not in {min:?}..{max:?}", m.shader()),
                Finding::FeatureOutOfRange { name, value, .. } => format!("feature range {name}={value}"),
                Finding::Rule { message, .. } => format!("rule {}: {message}", m.shader()),
                Finding::MissingTexture { texture, .. } => format!("missing {texture}"),
                Finding::TextureFormat { slot, format, want, .. } => format!("format {} {slot}: {format}, want {want:?}", m.shader()),
                Finding::AlphaPacking { slot, meaning, mips, want, .. } => format!("alpha {} {slot} {meaning:?}: {mips:?}, want {want:?}", m.shader()),
                Finding::Expression { name, error, .. } => format!("expression {name}: {error}"),
                Finding::RenderAttributes { missing, unused } => format!("render attributes: {} missing, {unused:?} unused", missing.len()),
                other => format!("{other:?}"),
            };
            *detail.entry(key).or_default() += 1;
        }
    }
    println!("{checked} materials checked ({no_shader} without a loadable shader); {clean} with no finding");
    println!("\nfindings by class (count, materials):");
    for (c, (n, mats)) in &classes {
        println!("  {c}: {n} in {} materials", mats.len());
    }
    let mut by_class: BTreeMap<&str, Vec<(&String, &usize)>> = BTreeMap::new();
    for (k, n) in &detail {
        by_class.entry(k.split(' ').next().unwrap_or_default()).or_default().push((k, n));
    }
    for (c, mut v) in by_class {
        v.sort_by(|a, b| b.1.cmp(a.1));
        println!("\n{c}: {} kinds", v.len());
        for (k, n) in v.iter().take(if c == "undeclared" { 8 } else { 40 }) {
            println!("  {n:>6} {k}");
        }
    }
    assert_eq!(checked, 5_176);
    // The game's own files: no expression fails to decode, the attribute lists are in step, and values out of
    // range are the 17 known.
    assert!(!classes.contains_key("expression"));
    assert!(!classes.contains_key("render attributes"));
    assert_eq!(classes.get("value out of range").map(|c| c.0), Some(17));
    assert!(!classes.contains_key("feature out of range"));
    // The five references the game ships without their files (one named by two slots).
    let missing: BTreeSet<&String> = detail.keys().filter(|k| k.starts_with("missing ")).collect();
    assert_eq!(missing.len(), 5);
}
