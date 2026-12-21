//! The checks over every game material, with each material's shader and the textures it names.
//!
//! cargo test -p s2-material --features shader --test checks -- --ignored --nocapture
#![cfg(feature = "shader")]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use s2_material::alpha::{plan, AlphaMode, DEFAULT_METAL};
use s2_material::checks::{check, Finding, Severity, TextureFacts};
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
    let mut severities: BTreeMap<String, usize> = BTreeMap::new();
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
            *severities.entry(format!("{:?} {}", f.severity(), f.class())).or_default() += 1;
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
                Finding::AlphaMips { slot, meaning, mips, want, .. } => format!("mips {} {slot} {meaning:?}: {mips:?}, want {want:?}", m.shader()),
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
    println!("\nby severity: {severities:#?}");
    assert_eq!(checked, 5_176);
    assert_eq!(classes.get("alpha packing").map(|c| c.0), Some(1));
    assert!(!classes.contains_key("alpha mips"));
    assert!(severities.keys().filter(|k| k.contains("feature rule")).all(|k| k.starts_with("Warning")));

    // A hero body made alpha-tested, as the plan asks, with the colour texture rebuilt by the caller.
    let haze = "models/heroes_staging/haze/materials/hazev2.vmat_c";
    let bytes = &all.iter().find(|(p, _)| p == haze).unwrap().1;
    let mut m = Material::parse(bytes).unwrap();
    let shader = ShaderInfo::load(&[&citadel, &core], m.shader()).unwrap();
    let mut facts: BTreeMap<String, Option<TextureFacts>> =
        m.textures().map(|(_, t)| (t.to_owned(), textures.get(t).map(|x| TextureFacts::new(x.format.map(str::to_owned), x.mips, x.standalone)))).collect();
    let metal = textures.get(DEFAULT_METAL).unwrap();
    facts.insert(DEFAULT_METAL.to_owned(), Some(TextureFacts::new(metal.format.map(str::to_owned), metal.mips, metal.standalone)));
    let before = check(&m, &shader, &|t| facts.get(t).cloned().flatten());
    let p = plan(&m, AlphaMode::AlphaTest).unwrap();
    p.apply(&mut m, Some(DEFAULT_METAL)).unwrap();
    let colour = p.color.texture.clone().unwrap();
    // With the old texture's RED2 as evidence the check sees metalness in alpha (the review's report).
    let stale = check(&m, &shader, &|t| facts.get(t).cloned().flatten());
    assert!(stale.iter().any(|f| matches!(f, Finding::AlphaPacking { texture, .. } if *texture == colour)));
    // With what the caller built: nothing new.
    facts.insert(colour.clone(), Some(TextureFacts::built(Some("BC7".into()), p.color.packing)));
    let after = check(&m, &shader, &|t| facts.get(t).cloned().flatten());
    println!("\n{haze}: before the plan {before:?}\nafter, rebuilt as planned: {after:?}");
    assert_eq!(before, after);
    // Built with Box mips (s2-texture today): a note.
    let mut boxed = p.color.packing;
    boxed.rgb_mip = s2_material::alpha::MipFilter::Box;
    boxed.alpha_mip = Some(s2_material::alpha::MipFilter::Box);
    facts.insert(colour.clone(), Some(TextureFacts::built(Some("BC7".into()), boxed)));
    let boxed = check(&m, &shader, &|t| facts.get(t).cloned().flatten());
    let new: Vec<&Finding> = boxed.iter().filter(|f| !before.contains(f)).collect();
    assert!(matches!(new[..], [f @ Finding::AlphaMips { .. }] if f.severity() == Severity::Note), "{new:?}");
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
