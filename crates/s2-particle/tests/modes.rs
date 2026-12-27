//! Every input table of the installed game's particle systems, counted by type and map.
//!
//! cargo test -p s2-particle --release --all-features --test modes -- --ignored --nocapture
#![cfg(feature = "schema")]

use std::collections::BTreeMap;

use s2_kv3::{NodeRef, Val, Version};
use s2_particle::schema::Type;
use s2_particle::typed::{FloatMap, FloatSource, ObjectRef, Value, VecInput};
use s2_particle::ParticleFile;
use s2_testkit::{Corpus, Filter, Report};

type Counts = BTreeMap<String, usize>;

/// The variant's name, without what it holds.
fn variant(v: &impl std::fmt::Debug) -> String {
    format!("{v:?}").split([' ', '(', '{']).next().unwrap_or_default().to_owned()
}

fn member<'a>(n: NodeRef<'a>, key: &str) -> Option<NodeRef<'a>> {
    n.members().find(|(k, _)| *k == key).map(|(_, v)| v)
}

fn input_type(prefix: &str) -> Option<Type> {
    Some(match prefix {
        "PF" => Type::FloatInput("CParticleFloatInput"),
        "PVEC" => Type::VecInput("CParticleVecInput"),
        "PT" => Type::TransformInput,
        "PM" => Type::ModelInput,
        _ => return None,
    })
}

/// The one mode the files use that reads as `Other`.
const UNTYPED: &str = r#"float Other EnumValue { value: 28, name: Some("PF_TYPE_PARTICLE_ROPE_SEGMENT") }"#;

/// Build 6965: every table that names its type, then the bare values and tables without one.
const EXPECTED: &[(&str, usize)] = &[
    ("float CollectionAge", 9459),
    ("float ControlPoint", 8566),
    ("float ControlPointChangeAge", 14),
    ("float ControlPointDistance", 4),
    ("float ControlPointSpeed", 5),
    ("float EndcapAge", 157),
    ("float Invalid", 84),
    ("float Literal", 230989),
    ("float Noise", 650),
    (UNTYPED, 2),
    ("float ParticleAge", 105),
    ("float ParticleAgeNormalized", 15463),
    ("float ParticleFloat", 980),
    ("float ParticleInitialFloat", 24),
    ("float ParticleNumber", 1392),
    ("float ParticleNumberNormalized", 4427),
    ("float ParticleSpeed", 14),
    ("float ParticleVectorComponent", 15),
    ("float Random", 29087),
    ("float RandomBiased", 3552),
    ("float RopeSegmentNormalized", 4),
    ("map Curve", 23606),
    ("map Direct", 239173),
    ("map Mod", 6),
    ("map Mult", 13345),
    ("map Notched", 143),
    ("map Remap", 3800),
    ("map RemapBiased", 17),
    ("map Round", 5),
    ("map absent", 24898),
    ("vector Components", 1546),
    ("vector ControlPoint", 610),
    ("vector ControlPointDelta", 5),
    ("vector ControlPointRelativeDir", 76),
    ("vector ControlPointRelativePosition", 43),
    ("vector Gradient", 2770),
    ("vector InterpClamped", 1),
    ("vector InterpOpen", 1),
    ("vector Literal", 23961),
    ("vector LiteralColor", 3939),
    ("vector ParticleInitialVector", 85),
    ("vector ParticleVector", 330),
    ("vector ParticleVelocity", 17),
    ("vector Random", 36),
    ("vector RandomOffset", 321),
    ("transform PT_TYPE_INVALID", 1949),
    ("transform PT_TYPE_NAMED_VALUE", 1),
    ("transform PT_TYPE_CONTROL_POINT", 915),
    ("transform PT_TYPE_CONTROL_POINT_RANGE", 4),
    ("model PM_TYPE_CONTROL_POINT", 238),
    ("float bare", 25183),
    ("vector bare", 7403),
    ("transform bare", 77),
    ("float without a type", 15),
    ("transform without a type", 7274),
    ("model without a type", 1262),
];

#[derive(Default)]
struct Tally {
    /// `float`, `map`, `vector`, `transform` and `model` counts.
    counts: Counts,
    failures: Counts,
}

impl Tally {
    fn add(&mut self, what: String) {
        *self.counts.entry(what).or_default() += 1;
    }

    /// Reads a table that names its input type, and checks it is written back unchanged.
    fn table(&mut self, n: NodeRef<'_>, ty: Type, version: Version) {
        let v = match Value::read(ty, n) {
            Ok(v) => v,
            Err(e) => return *self.failures.entry(format!("{ty:?}: {e}")).or_default() += 1,
        };
        let stored = s2_kv3::Node { ty: n.ty, flag: n.flag, value: n.value.clone() };
        if v.to_node(ty, Some(&stored), version).as_ref() != Ok(&stored) {
            *self.failures.entry(format!("{ty:?}: written back differs")).or_default() += 1;
        }
        match v {
            Value::FloatInput(f) => {
                let source = match &f.source {
                    FloatSource::Other(e) => format!("Other {e:?}"),
                    s => variant(s),
                };
                self.add(format!("float {source}"));
                let map = match &f.map {
                    FloatMap::Direct if member(n, "m_nMapType").is_none() => "absent".to_owned(),
                    FloatMap::Other(e) => format!("Other {e:?}"),
                    m => variant(m),
                };
                self.add(format!("map {map}"));
            }
            Value::VecInput(v) => {
                let kind = match &v {
                    VecInput::Other(e) => format!("Other {e:?}"),
                    v => variant(v),
                };
                self.add(format!("vector {kind}"));
            }
            Value::Transform(t) => self.add(format!("transform {}", t.kind.name.unwrap_or("?"))),
            Value::Model(m) => self.add(format!("model {}", m.kind.name.unwrap_or("?"))),
            _ => {}
        }
    }

    /// The inputs a schema field names that have no type to read: bare values, and tables without `m_nType`.
    fn fields(&mut self, o: ObjectRef<'_>) {
        for (k, n) in o.stored() {
            let lists = o.class().name == s2_particle::DEFINITION_CLASS && s2_particle::List::from_key(k).is_some();
            let Ok(f) = o.field(k) else { continue };
            let kind = match f.field.ty {
                _ if lists => continue,
                Type::Class(_) => {
                    if let Ok(inner) = o.object(k) {
                        self.fields(inner);
                    }
                    continue;
                }
                Type::Vec(_) => {
                    o.objects(k).unwrap_or_default().into_iter().for_each(|i| self.fields(i));
                    continue;
                }
                Type::FloatInput(_) => "float",
                Type::VecInput(_) => "vector",
                Type::TransformInput => "transform",
                Type::ModelInput => "model",
                _ => continue,
            };
            if !matches!(n.value, Val::Object(_)) {
                self.add(format!("{kind} bare"));
                continue;
            }
            if member(n, "m_nType").is_none() {
                self.add(format!("{kind} without a type"));
            }
            if let Ok(inner) = o.object(k) {
                self.fields(inner);
            }
        }
    }

    fn walk(&mut self, n: NodeRef<'_>, version: Version) {
        let prefix = member(n, "m_nType").and_then(|t| match t.value {
            Val::String(s) => s.split_once("_TYPE_"),
            _ => None,
        });
        if let Some(ty) = prefix.and_then(|(p, _)| input_type(p)) {
            self.table(n, ty, version);
        }
        n.members().for_each(|(_, child)| self.walk(child, version));
        n.items().for_each(|child| self.walk(child, version));
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_input_table_of_the_game_is_typed() {
    let Some(corpus) = Corpus::open() else { return };
    let mut t = Tally::default();
    let mut files = Report::default();
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    corpus.for_each(&filter, |item| {
        let Ok(mut p) = ParticleFile::read(item.bytes) else { return files.fail("read", item.path, "read") };
        if let Err(e) = p.upgrade() {
            return files.fail("upgrade", item.path, &e.to_string());
        }
        let version = p.kv3_version();
        let root = &p.document().root;
        t.walk(NodeRef { ty: root.ty, flag: root.flag, value: &root.value }, version);
        let sys = p.system();
        let functions = sys.all_functions().into_iter().filter_map(|f| f.typed().ok());
        sys.typed().into_iter().chain(functions).for_each(|o| t.fields(o));
        files.pass("file");
    });
    files.print();
    for (k, n) in &t.counts {
        println!("{n:8} {k}");
    }
    files.assert_all_pass();
    assert_eq!(t.failures, Counts::new());
    assert!(!t.counts.keys().any(|k| k.contains("Other") && k != UNTYPED), "a mode the game uses is not typed");
    assert_eq!(t.counts, EXPECTED.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect::<Counts>());
}
