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
    ("CParticleCollectionFloatInput", "m_bAbsoluteValue"),
    ("CParticleCollectionRendererFloatInput", "m_bAbsoluteValue"),
    ("CParticleFloatInput", "m_bAbsoluteValue"),
    ("CParticleSystemDefinition", "m_nMinCPULevel"),
    ("CParticleSystemDefinition", "m_nMinGPULevel"),
    ("CPerParticleFloatInput", "m_bAbsoluteValue"),
    ("C_INIT_CreateSpiralSphere", "m_nControlPointNumber"),
    ("C_INIT_CreateSpiralSphere", "m_nDensity"),
    ("C_INIT_CreateSpiralSphere", "m_nOverrideCP"),
    ("C_INIT_CreateWithinSphereTransform", "m_flEndCPGrowthTime"),
    ("C_OP_MaxVelocity", "m_nOverrideCP"),
    ("C_OP_RenderSprites", "m_nSelfIllumPerParticle"),
];

/// Stale keys of older formats that the format converters read and remove.
#[cfg(feature = "schema")]
const CONVERTED_AWAY: &[(&str, &str)] = &[
    ("C_INIT_CreateSpiralSphere", "m_nControlPointNumber"),
    ("C_INIT_CreateSpiralSphere", "m_nDensity"),
    ("C_INIT_CreateSpiralSphere", "m_nOverrideCP"),
    ("C_OP_MaxVelocity", "m_nOverrideCP"),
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
    let top: Vec<_> = STALE.iter().copied().filter(|(_, f)| *f != "m_bAbsoluteValue").collect();
    assert_eq!(unknown_pairs, top, "the stale keys changed");
}

#[cfg(feature = "schema")]
mod typed_gate {
    use std::collections::BTreeMap;

    use s2_kv3::{Node, NodeRef, Val, Version};
    use s2_particle::schema::Type;
    use s2_particle::typed::{FloatMap, FloatSource, ObjectRef, Value, VecInput};

    #[derive(Default)]
    pub struct Tally {
        pub forms: BTreeMap<String, usize>,
        pub failures: BTreeMap<String, (usize, String)>,
        pub stale: BTreeMap<(String, String), usize>,
        pub values: usize,
    }

    impl Tally {
        fn fail(&mut self, what: String, path: &str) {
            let e = self.failures.entry(what).or_insert((0, path.to_owned()));
            e.0 += 1;
        }
    }

    fn to_node(n: NodeRef<'_>) -> Node {
        Node { ty: n.ty, flag: n.flag, value: n.value.clone() }
    }

    fn type_name(ty: Type) -> String {
        match ty {
            Type::FloatInput(_) => "FloatInput".into(),
            Type::VecInput(_) => "VecInput".into(),
            Type::Enum(_) => "Enum".into(),
            Type::Resource(_) => format!("Resource {}", ty.resource_extension().unwrap_or("?")),
            Type::FixedString(_) => "FixedString".into(),
            t => format!("{t:?}"),
        }
    }

    fn form(v: &Value, n: NodeRef<'_>) -> String {
        let table = if matches!(n.value, Val::Object(_)) { "table" } else { "bare" };
        let e = |e: &s2_particle::typed::EnumValue| e.name.map_or_else(|| e.value.to_string(), str::to_owned);
        match v {
            Value::FloatInput(f) => {
                let src = match &f.source {
                    FloatSource::Literal(_) => "literal".to_owned(),
                    FloatSource::Random { .. } => "random".to_owned(),
                    FloatSource::ControlPoint { .. } => "control point".to_owned(),
                    FloatSource::Other(x) => e(x),
                    _ => "?".to_owned(),
                };
                let map = match &f.map {
                    FloatMap::Direct => String::new(),
                    FloatMap::Curve(_) => " + curve".to_owned(),
                    FloatMap::Other(x) => format!(" + {}", e(x)),
                    _ => " + ?".to_owned(),
                };
                format!("{table} {src}{map}")
            }
            Value::VecInput(x) => {
                let k = match x {
                    VecInput::Literal(_) => "literal".to_owned(),
                    VecInput::LiteralColor(_) => "literal colour".to_owned(),
                    VecInput::ControlPoint { .. } => "control point".to_owned(),
                    VecInput::Random { .. } => "random".to_owned(),
                    VecInput::Components(_) => "components".to_owned(),
                    VecInput::Gradient { .. } => "gradient".to_owned(),
                    VecInput::Other(x) => e(x),
                    _ => "?".to_owned(),
                };
                format!("{table} {k}")
            }
            Value::Transform(t) => format!("{table} {}", e(&t.kind)),
            Value::Model(m) => format!("{table} {}", e(&m.kind)),
            Value::Color(c) => format!("{} components", 3 + usize::from(c.alpha.is_some())),
            Value::Enum(x) if x.name.is_none() => "number without a name".to_owned(),
            Value::Enum(_) if n.as_str().is_some_and(|s| s.parse::<i64>().is_ok()) => "decimal string".to_owned(),
            Value::Curve(c) => format!("{} keys", if c.keys.is_empty() { "no" } else { "with" }),
            Value::Gradient(g) => format!("{} stops", if g.stops.is_empty() { "no" } else { "with" }),
            Value::Float(_) if s2_kv3::WireType::Double != n.ty && !matches!(n.ty, s2_kv3::WireType::DoubleZero | s2_kv3::WireType::DoubleOne) => {
                "stored as an integer".to_owned()
            }
            _ => String::new(),
        }
    }

    fn value(t: &mut Tally, ty: Type, n: NodeRef<'_>, version: Version, at: &str) {
        let name = type_name(ty);
        let v = match Value::read(ty, n) {
            Ok(v) => v,
            Err(e) => return t.fail(format!("{name}: read: {e}"), at),
        };
        t.values += 1;
        *t.forms.entry(format!("{name}: {}", form(&v, n))).or_default() += 1;
        let original = to_node(n);
        match v.to_node(ty, Some(&original), version) {
            Ok(back) if back == original => {}
            Ok(_) => t.fail(format!("{name}: written back differs"), at),
            Err(e) => t.fail(format!("{name}: write back: {e}"), at),
        }
        match v.to_node(ty, None, version).map(|fresh| Value::read(ty, NodeRef { ty: fresh.ty, flag: fresh.flag, value: &fresh.value })) {
            // NaN reads back as NaN; -0.0 is stored as the zero constant, as the game's saver does.
            Ok(Ok(again)) if again == v || format!("{again:?}") == format!("{v:?}") => {}
            Ok(Ok(_)) => t.fail(format!("{name}: a fresh node reads differently"), at),
            Ok(Err(e)) | Err(e) => t.fail(format!("{name}: fresh node: {e}"), at),
        }
    }

    pub fn object(t: &mut Tally, o: ObjectRef<'_>, version: Version, at: &str) {
        // The function lists are walked through `Function::typed`.
        let lists = o.class().name == s2_particle::DEFINITION_CLASS;
        for (k, n) in o.stored().filter(|(k, _)| !(lists && s2_particle::List::from_key(k).is_some())) {
            let f = match o.field(k) {
                Ok(f) => f,
                Err(_) => {
                    *t.stale.entry((o.class().name.to_owned(), k.to_owned())).or_default() += 1;
                    continue;
                }
            };
            let path = format!("{at} {}.{k}", o.class().name);
            match f.field.ty {
                Type::Class(_) => match o.object(k) {
                    Ok(inner) => object(t, inner, version, &path),
                    Err(e) => t.fail(format!("Class: {e}"), &path),
                },
                Type::Vec(inner) if matches!(*inner, Type::Class(_) | Type::Pointer(_)) => match o.objects(k) {
                    Ok(items) => items.into_iter().for_each(|i| object(t, i, version, &path)),
                    Err(e) => t.fail(format!("Vec: {e}"), &path),
                },
                Type::Vec(inner) => match n.value {
                    Val::Array(_) | Val::Typed(_) => n.items().for_each(|i| value(t, *inner, i, version, &path)),
                    _ => t.fail("Vec: not an array".to_owned(), &path),
                },
                Type::Pointer(_) | Type::Other(_) => *t.forms.entry(format!("{}: not modelled", type_name(f.field.ty))).or_default() += 1,
                ty => {
                    value(t, ty, n, version, &path);
                    // An input stored as a table: its members too.
                    if matches!(n.value, Val::Object(_)) && matches!(ty, Type::FloatInput(_) | Type::VecInput(_) | Type::TransformInput | Type::ModelInput) {
                        match o.object(k) {
                            Ok(inner) => object(t, inner, version, &path),
                            Err(e) => t.fail(format!("input table: {e}"), &path),
                        }
                    }
                }
            }
        }
    }
}

#[cfg(feature = "schema")]
#[test]
#[ignore = "reads the installed game"]
fn every_value_reads_and_writes_back_identical() {
    let Some(corpus) = Corpus::open() else { return };
    let mut t = typed_gate::Tally::default();
    let mut unknown_class = Report::default();
    corpus.for_each(&filter(), |item| {
        let Ok(mut p) = ParticleFile::read(item.bytes) else { return unknown_class.fail("read", item.path, "read") };
        // The typed view reads what the engine reads: the converted tree.
        if let Err(e) = p.upgrade() {
            return unknown_class.fail("upgrade", item.path, &e.to_string());
        }
        let version = p.kv3_version();
        let sys = p.system();
        match sys.typed() {
            Ok(o) => typed_gate::object(&mut t, o, version, item.path),
            Err(e) => return unknown_class.fail("definition", item.path, &e.to_string()),
        }
        for f in sys.all_functions() {
            match f.typed() {
                Ok(o) => typed_gate::object(&mut t, o, version, item.path),
                Err(e) => unknown_class.fail("function", item.path, &e.to_string()),
            }
        }
        unknown_class.pass("file");
    });
    println!("{} values read", t.values);
    for (k, v) in &t.forms {
        println!("{v:8} {k}");
    }
    println!("stale keys: {:?}", t.stale);
    for (k, (n, at)) in &t.failures {
        println!("FAIL {n:6} {k} (first: {at})");
    }
    unknown_class.assert_all_pass();
    assert!(t.failures.is_empty(), "{} kinds of failure", t.failures.len());
    // The converters read and remove four stale keys; the rest the engine never looks up.
    let stale: Vec<(&str, &str)> = t.stale.keys().map(|(c, f)| (c.as_str(), f.as_str())).collect();
    let kept: Vec<(&str, &str)> = STALE.iter().copied().filter(|p| !CONVERTED_AWAY.contains(p)).collect();
    assert_eq!(stale, kept);
}

/// Fields the game stores at their default anyway, as `(class, field)`: the compiler writes these renderer flags and
/// a few others even when they equal the default.
#[cfg(feature = "schema")]
fn defaults_tally(sys: s2_particle::System<'_>, out: &mut BTreeMap<String, [usize; 2]>, coverage: &mut [usize; 3], errors: &mut BTreeMap<String, usize>) {
    use s2_particle::schema::schema;
    use s2_particle::typed::{default_node, Effective, Value};

    let objects = sys.typed().into_iter().chain(sys.all_functions().into_iter().filter_map(|f| f.typed().ok()));
    for o in objects {
        for (k, n) in o.stored() {
            let Ok(f) = o.field(k) else { continue };
            let Some((d, source)) = default_node(f.owner, f.field) else { continue };
            let (Ok(stored), Ok(default)) = (Value::read(f.field.ty, n), Value::read(f.field.ty, s2_kv3::NodeRef { ty: d.ty, flag: d.flag, value: &d.value }))
            else {
                continue;
            };
            // The compiler keeps input tables even at their default (`SkipRemoveKeysInKV3AtFGDDefault`, custom default tests).
            use s2_particle::schema::Type as T;
            let input = matches!(f.field.ty, T::FloatInput(_) | T::VecInput(_) | T::TransformInput | T::ModelInput);
            let e = out.entry(format!("{source:?}{} {}.{}", if input { "/input" } else { "" }, f.owner.name, f.field.name)).or_default();
            e[0] += 1;
            if stored == default {
                e[1] += 1;
            }
        }
        let value_type = |ty| {
            !matches!(
                ty,
                s2_particle::schema::Type::Class(_)
                    | s2_particle::schema::Type::Vec(_)
                    | s2_particle::schema::Type::Pointer(_)
                    | s2_particle::schema::Type::Other(_)
            )
        };
        for (_, f) in schema().fields(o.class().name) {
            if value_type(f.ty) && o.field(f.name).is_ok_and(|r| r.node.is_none()) {
                match o.effective(f.name) {
                    Ok(Effective::Default(..)) => coverage[0] += 1,
                    Ok(Effective::Unknown) => {
                        coverage[1] += 1;
                        let owner = s2_particle::schema::schema().field(o.class().name, f.name).map_or("?", |(c, _)| c.name);
                        *errors.entry(format!("unknown default: {owner}")).or_default() += 1;
                    }
                    Ok(Effective::Stored(_)) => coverage[2] += 1,
                    Err(e) => {
                        coverage[2] += 1;
                        *errors.entry(format!("{}.{}: {e}", o.class().name, f.name)).or_default() += 1;
                    }
                }
            }
        }
    }
}

#[cfg(feature = "schema")]
#[test]
#[ignore = "reads the installed game"]
fn present_fields_differ_from_their_defaults() {
    let Some(corpus) = Corpus::open() else { return };
    let mut by_field: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    let mut coverage = [0usize; 3];
    let mut errors: BTreeMap<String, usize> = BTreeMap::new();
    corpus.for_each(&filter(), |item| {
        let Ok(mut p) = ParticleFile::read(item.bytes) else { return };
        if p.upgrade().is_err() {
            return;
        }
        defaults_tally(p.system(), &mut by_field, &mut coverage, &mut errors);
    });
    let mut listed: Vec<_> = errors.iter().collect();
    listed.sort_by(|a, b| b.1.cmp(a.1));
    for (k, n) in listed.iter().take(12) {
        println!("{n:8} {k}");
    }
    let mut per_source: BTreeMap<&str, [usize; 2]> = BTreeMap::new();
    for (k, [n, eq]) in &by_field {
        let s = per_source.entry(k.split(' ').next().unwrap_or("")).or_default();
        s[0] += n;
        s[1] += eq;
    }
    println!("present values with a known default, and how many equal it: {per_source:?}");
    println!("absent fields: {} with a known default, {} unknown, {} failed", coverage[0], coverage[1], coverage[2]);
    let mut at_default: Vec<_> = by_field.iter().filter(|(_, c)| c[1] > 0).collect();
    at_default.sort_by(|a, b| b.1[1].cmp(&a.1[1]));
    for (k, [n, eq]) in &at_default {
        println!("{eq:7} of {n:7} {k}");
    }
    assert_eq!(coverage[2], 0);
    let scalars_at_default: usize = per_source.iter().filter(|(k, _)| !k.contains("/input")).map(|(_, c)| c[1]).sum();
    assert_eq!(scalars_at_default, 0, "a value the crate calls the default is stored: the compiler would have left it out");
}
