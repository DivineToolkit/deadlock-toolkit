//! Every particle system of the installed game's two archives.
//!
//! cargo test -p s2-particle --release --all-features --test corpus -- --ignored --nocapture

use std::collections::BTreeMap;
use std::time::Instant;

use s2_particle::ParticleFile;
use s2_testkit::{Corpus, Filter, Report};

fn filter() -> Filter {
    Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None }
}

#[test]
#[ignore = "reads the installed game"]
fn every_particle_file_writes_back_byte_identical() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    let mut formats: BTreeMap<String, usize> = BTreeMap::new();
    let (mut functions, mut children, mut refs) = (0usize, 0usize, 0usize);
    let start = Instant::now();
    corpus.for_each(&filter(), |item| {
        let p = match ParticleFile::read(item.bytes) {
            Ok(p) => p,
            Err(e) => return report.fail("read", item.path, &e.to_string()),
        };
        let group = format!("{:?}/{}", p.kv3_version(), p.format());
        *formats.entry(group.clone()).or_default() += 1;
        let sys = p.system();
        functions += sys.all_functions().len();
        children += sys.children().len();
        refs += sys.references().len();
        match p.write() {
            Ok(out) if out == item.bytes => report.pass(&group),
            Ok(_) => report.fail(&group, item.path, "bytes differ"),
            Err(e) => report.fail(&group, item.path, &e.to_string()),
        }
    });
    println!(
        "{} files in {:.1} s; {functions} functions, {children} children, {refs} references",
        report.passed() + report.failed(),
        start.elapsed().as_secs_f64()
    );
    report.print();
    report.assert_all_pass();
}

/// Keys the game's files carry that the schema no longer has; the engine never looks them up.
#[cfg(feature = "schema")]
const STALE: &[(&str, &str)] = &[
    ("CParticleSystemDefinition", "m_nMinCPULevel"),
    ("CParticleSystemDefinition", "m_nMinGPULevel"),
    ("C_INIT_CreateSpiralSphere", "m_nControlPointNumber"),
    ("C_INIT_CreateSpiralSphere", "m_nDensity"),
    ("C_INIT_CreateSpiralSphere", "m_nOverrideCP"),
    ("C_INIT_CreateWithinSphereTransform", "m_flEndCPGrowthTime"),
    ("C_OP_MaxVelocity", "m_nOverrideCP"),
    ("C_OP_RenderSprites", "m_nSelfIllumPerParticle"),
];

#[cfg(feature = "schema")]
#[test]
#[ignore = "reads the installed game"]
fn every_class_and_field_the_game_uses_is_in_the_schema() {
    use std::collections::BTreeSet;

    let Some(corpus) = Corpus::open() else { return };
    let s = s2_particle::schema::schema();
    let mut classes: BTreeMap<String, usize> = BTreeMap::new();
    let mut pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut wrong_list: BTreeMap<String, usize> = BTreeMap::new();
    let mut root_keys: BTreeSet<String> = BTreeSet::new();
    corpus.for_each(&filter(), |item| {
        let Ok(p) = ParticleFile::read(item.bytes) else { return };
        let sys = p.system();
        for (k, _) in sys.members().filter(|(k, _)| *k != "_class") {
            root_keys.insert(k.to_owned());
            *pairs.entry((s2_particle::DEFINITION_CLASS.to_owned(), k.to_owned())).or_default() += 1;
        }
        for f in sys.all_functions() {
            *classes.entry(f.class().to_owned()).or_default() += 1;
            if s.class(f.class()).and_then(|c| c.list) != Some(f.list) {
                *wrong_list.entry(format!("{} in {}", f.class(), f.list)).or_default() += 1;
            }
            for (k, _) in f.fields() {
                *pairs.entry((f.class().to_owned(), k.to_owned())).or_default() += 1;
            }
        }
    });
    let unknown_classes: Vec<_> = classes.keys().filter(|c| s.class(c).is_none_or(|c| !c.is_function())).collect();
    let unknown_pairs: Vec<_> = pairs.keys().filter(|(c, f)| s.field(c, f).is_none()).map(|(c, f)| (c.as_str(), f.as_str())).collect();
    println!("{} classes, {} instances; {} (class, field) pairs", classes.len(), classes.values().sum::<usize>(), pairs.len());
    println!("{} root keys", root_keys.len());
    println!("pairs not in the schema: {:?}", unknown_pairs.iter().map(|p| (p, pairs[&(p.0.to_owned(), p.1.to_owned())])).collect::<Vec<_>>());
    assert!(unknown_classes.is_empty(), "classes not in the schema: {unknown_classes:?}");
    assert!(wrong_list.is_empty(), "classes in a list they do not derive from: {wrong_list:?}");
    assert_eq!(unknown_pairs, STALE, "the stale keys changed");
}
