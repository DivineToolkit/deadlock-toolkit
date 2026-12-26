//! Every shader the game's materials name, read from the shader VPKs; every material param checked against it.
//!
//! cargo test -p s2-material --features shader --test shaders -- --ignored --nocapture
#![cfg(feature = "shader")]

use std::collections::{BTreeMap, BTreeSet};

use s2_material::shader::{Lanes, ShaderInfo};
use s2_material::{Kind, Material, Value};
use s2_testkit::{Corpus, Filter, Report};
use s2_vpk::VpkArchive;

#[test]
#[ignore = "reads the installed game"]
fn every_shader_loads_and_every_param_is_accounted_for() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vmat_c".into()], every_nth: 1, max_per_extension: None };
    let mut mats: Vec<(String, Vec<u8>)> = Vec::new();
    corpus.for_each(&filter, |item| mats.push((item.path.to_owned(), item.bytes.to_vec())));
    let install = corpus.install();
    let citadel = VpkArchive::open(install.citadel_dir().join("shaders_pc_dir.vpk")).unwrap();
    let core = VpkArchive::open(install.core_dir().join("shaders_pc_dir.vpk")).unwrap();
    let vpks = [&citadel, &core];

    let parsed: Vec<(&String, Material<'_>)> = mats.iter().map(|(p, b)| (p, Material::parse(b).unwrap())).collect();
    let names: BTreeSet<String> = parsed.iter().map(|(_, m)| m.shader().to_owned()).collect();
    let mut loaded: BTreeMap<String, ShaderInfo> = BTreeMap::new();
    let mut load = Report::default();
    for n in &names {
        match ShaderInfo::load(&vpks, n) {
            Ok(s) => {
                load.pass("shader");
                loaded.insert(n.clone(), s);
            }
            Err(e) => load.fail("shader", n, &e.to_string()),
        }
    }
    println!("{} shader names, {} load\n", names.len(), loaded.len());
    load.print();

    // Shaders in both archives: whether the two copies agree.
    let both: Vec<&String> = loaded.keys().filter(|n| ShaderInfo::load(&[&core], n).is_ok() && ShaderInfo::load(&[&citadel], n).is_ok()).collect();
    let differ = both.iter().filter(|n| ShaderInfo::load(&[&core], n).ok() != ShaderInfo::load(&[&citadel], n).ok()).count();
    println!("{} shaders are in both archives; {differ} differ (the citadel copy is used)", both.len());

    // Types and what their descriptions carry.
    let mut types: BTreeMap<u32, (usize, BTreeSet<&'static str>, BTreeSet<String>)> = BTreeMap::new();
    let mut only_in_programs = 0usize;
    for s in loaded.values() {
        let in_features: BTreeSet<String> = s.variables.iter().filter(|v| v.program == "features").map(|v| v.name.to_ascii_lowercase()).collect();
        let mut seen = BTreeSet::new();
        for v in &s.variables {
            if v.program != "features" && !in_features.contains(&v.name.to_ascii_lowercase()) && seen.insert(v.name.to_ascii_lowercase()) {
                only_in_programs += 1;
            }
            let t = types.entry(v.ty).or_default();
            t.0 += 1;
            t.1.insert(match (&v.default, &v.texture) {
                (_, Some(_)) => "texture",
                (Some(Lanes::Float(_)), _) => "float lanes",
                (Some(Lanes::Int(_)), _) => "int lanes",
                (None, None) => "no default",
            });
            if t.2.len() < 4 {
                t.2.insert(v.name.clone());
            }
        }
    }
    println!("\nvariable types (m_type: descriptions, what they carry, examples):");
    for (ty, (n, carry, ex)) in &types {
        println!("  {ty:>3}: {n:>6} {carry:?} {ex:?}");
    }
    println!("variables a program declares and the features file does not: {only_in_programs}");

    // The kinds of rules there are, and which ask for a value of their own.
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for r in loaded.values().flat_map(|s| s.rules.iter().chain(s.program_rules.iter().map(|(_, r)| r))) {
        *kinds.entry(&r.rule).or_default() += 1;
        assert_eq!(r.features.len(), r.values.len());
    }
    println!("\nrules: {kinds:?}");
    assert!(kinds.keys().all(|k| ["VFX_RULE_ALLOW_NUM", "VFX_RULE_REQUIRES", "VFX_RULE_CHILD_OF"].contains(k)));
    for s in loaded.values() {
        for r in s.rules.iter().filter(|r| r.values.iter().any(Option::is_some)) {
            println!("  {} {} {:?} {:?} {:?}", s.name, r.rule, r.features, r.values, r.extra);
        }
    }
    let counted = loaded.values().filter(|s| s.modes.iter().any(|m| s.combo_ids(&m.name, &[]).is_some())).count();
    println!("{counted} shaders whose programs go by the features alone");

    // Every param of every material: declared, or counted.
    let mut check = Report::default();
    let mut undeclared: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut pbr_kinds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut feature_out_of_range = 0;
    let mut clamped: BTreeMap<String, usize> = BTreeMap::new();
    let (mut declared, mut total) = (0usize, 0usize);
    for (path, m) in &parsed {
        let Some(s) = loaded.get(m.shader()) else {
            check.fail("material", path, "its shader does not load");
            continue;
        };
        for kind in Kind::ALL.into_iter().filter(|k| k.is_param()) {
            for p in m.params(kind) {
                total += 1;
                if s.declares(p.name) {
                    declared += 1;
                } else {
                    *undeclared.entry((m.shader().to_owned(), p.name.to_owned())).or_default() += 1;
                    if m.shader() == "pbr.vfx" {
                        let k = if p.name.starts_with("F_") { "feature".to_owned() } else { kind.to_string() };
                        pbr_kinds.entry(k).or_default().insert(p.name.to_owned());
                    }
                }
                if let (Some(f), Value::Int(v)) = (s.feature(p.name), p.value) {
                    feature_out_of_range += usize::from(i64::from(v) < f.min as i64 || i64::from(v) > f.max as i64);
                }
                let lanes = match p.value {
                    Value::Float(f) => vec![f],
                    Value::Vector(v) => v.to_vec(),
                    _ => continue,
                };
                if let Some(var) = s.variables_named(p.name).find(|v| v.is_material_input()) {
                    if let (Some(Lanes::Float(lo)), Some(Lanes::Float(hi))) = (var.min, var.max) {
                        if lanes.iter().enumerate().any(|(i, x)| *x < lo[i] || *x > hi[i]) {
                            *clamped.entry(format!("{} {}", m.shader(), p.name)).or_default() += 1;
                        }
                    }
                }
            }
        }
        check.pass("material");
    }
    let mut by_shader: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for ((shader, _), n) in &undeclared {
        let e = by_shader.entry(shader).or_default();
        e.0 += 1;
        e.1 += n;
    }
    println!("\n{total} params; {declared} declared by their shader; {} undeclared ({} distinct shader+name)", total - declared, undeclared.len());
    println!("undeclared by shader (names, uses): {by_shader:?}");
    let mut top: Vec<_> = undeclared.iter().filter(|((s, _), _)| s == "pbr.vfx").collect();
    top.sort_by(|a, b| b.1.cmp(a.1));
    println!("pbr undeclared, most used: {:?}", top.iter().take(12).map(|((_, n), c)| format!("{n} {c}")).collect::<Vec<_>>());
    for (k, n) in &pbr_kinds {
        println!("pbr undeclared {k}: {} {n:?}", n.len());
    }
    println!("feature values outside the feature's range: {feature_out_of_range}");
    println!("values outside their variable's range: {} {clamped:?}", clamped.values().sum::<usize>());

    // pbr: the colour texture's packings and who gets which.
    if let Some(pbr) = loaded.get("pbr.vfx") {
        println!("\npbr g_tColor packings:");
        for v in pbr.variables_named("g_tColor") {
            let t = v.texture.as_ref().unwrap();
            let ch: Vec<String> = t.channels.iter().map(|c| format!("{:02x?} {:?} {} cs{}", c.desc, c.inputs, c.mip, c.output_color_space)).collect();
            println!("  {} format {} {ch:?}", v.program, t.output_format);
        }
        for f in ["F_ALPHA_TEST", "F_TRANSLUCENT", "F_ADDITIVE_BLEND"] {
            println!("  {f}: {:?}", pbr.feature(f));
        }
        for r in pbr.rules.iter().filter(|r| r.features.iter().any(|f| f == "F_ALPHA_TEST" || f == "F_TRANSLUCENT")) {
            println!("  rule {} {:?} {:?} {:?}", r.rule, r.features, r.extra, r.message);
        }
        for n in ["g_flAlphaTestReference1", "g_flOpacityScale1", "g_tMetalness", "g_flMetalness1", "TextureTranslucency1", "TextureMetalness1"] {
            for v in pbr.variables_named(n).filter(|v| v.program == "features") {
                println!("  {n}: type {} default {:?} min {:?} max {:?} group {:?}", v.ty, v.default, v.min, v.max, v.ui_group);
            }
        }
        let mut classes: BTreeMap<(i32, i32), usize> = BTreeMap::new();
        for (_, m) in parsed.iter().filter(|(_, m)| m.shader() == "pbr.vfx" && m.get(Kind::Texture, "g_tColor").is_some()) {
            let f = |n| match m.get(Kind::Int, n) {
                Some(Value::Int(v)) => v,
                _ => 0,
            };
            *classes.entry((f("F_ALPHA_TEST"), f("F_TRANSLUCENT"))).or_default() += 1;
        }
        println!("  pbr materials with g_tColor by (F_ALPHA_TEST, F_TRANSLUCENT): {classes:?}");
        assert_eq!(classes.get(&(0, 0)), Some(&2237));
    }
    load.assert_rate_at_least("shader", 0.0);
    assert_eq!(loaded.len(), 184, "184 of the 185 names resolve");
    let unresolved: Vec<&String> = names.iter().filter(|n| !loaded.contains_key(*n)).collect();
    assert_eq!(unresolved, ["compute_arealight_umbra_depth_cs.vmat"]);
    // Every param is either declared or counted above; only the one material of the unresolved name is left out.
    assert_eq!(check.failed(), 1);
    // set_shader takes every game name but the .vmat one; the checked variant also needs it to resolve.
    let mut m = parsed[0].1.clone();
    let refused: Vec<&String> = names.iter().filter(|n| m.set_shader(n).is_err()).collect();
    assert_eq!(refused, ["compute_arealight_umbra_depth_cs.vmat"]);
    assert!(m.set_shader_checked(&vpks, "pbr.vfx").is_ok_and(|s| s.name == "pbr.vfx"));
    assert!(m.set_shader_checked(&vpks, "nosuch.vfx").is_err());
    assert_eq!(m.shader(), "pbr.vfx");
}

/// What renderers of the game's effects turn on, with the numbers read off the compiled programs by hand.
#[test]
#[ignore = "reads the installed game"]
fn the_sprites_shader_counts_its_programs_as_the_engine_does() {
    let Some(corpus) = Corpus::open() else { return };
    let install = corpus.install();
    let packs = [install.citadel_dir(), install.core_dir()].map(|d| VpkArchive::open(d.join("shaders_pc_dir.vpk")).unwrap());
    let s = ShaderInfo::load(&packs.each_ref(), "spritecard.vfx").unwrap();
    let ids = |set: &[(&str, u64)]| s.combo_ids("Forward", set).map(|i| [i.features, i.vs, i.ps]).unwrap();
    let [trail, normal, layers, motion] = ["F_DRAW_AS_TRAIL", "F_NORMAL_MAP", "F_TEXTURE_LAYERS", "F_MOTION_VECTORS"];
    let [harmonics, refract] = ["F_SPHERICAL_HARMONIC_LIGHTING", "F_REFRACT"];
    assert_eq!(ids(&[]), [0, 0, 0]);
    assert_eq!(ids(&[(layers, 1)]), [8, 128, 256]);
    assert_eq!(ids(&[(trail, 1), (layers, 2)]), [17, 260, 516]);
    assert_eq!(ids(&[(normal, 1), (layers, 1)]), [10, 136, 264]);
    assert_eq!(ids(&[("F_DISABLE_DEPTHTEST", 1)]), [160, 0, 0]);
    assert_eq!(ids(&[("F_MOD2X", 1)]), [320, 0, 0]);
    assert_eq!(ids(&[(motion, 1)]), [4, 16, 32]);
    assert_eq!(ids(&[(refract, 1), ("F_HSV_SHIFT", 1)]), [1280 + 2560, 64, 16 + 64]);
    assert_eq!(ids(&[(refract, 1), (normal, 1)]), ids(&[(normal, 1)]), "a map of normals turns the refraction off");
    // The lighting with harmonics asks for no further textures.
    assert_eq!(ids(&[(harmonics, 1), (refract, 1), (trail, 1)]), [40, 32, 128]);
    assert_eq!(ids(&[(harmonics, 1), (layers, 1)]), ids(&[(layers, 1)]));
    // The programs have rules of their own: the depth in front is written without the refraction.
    let front = s.combo_ids("FrontDepth", &[(refract, 1), (layers, 1)]).map(|i| [i.features, i.vs, i.ps]);
    assert_eq!(front, Some([1288, 130, 258]));
}
