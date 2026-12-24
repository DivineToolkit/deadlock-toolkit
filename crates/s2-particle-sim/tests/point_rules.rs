//! The control points `s2_particle` finds in a function against those this crate's own rules find: a point missing from
//! either list is one an edit or a preview gets wrong in silence.
//!
//! cargo test -p s2-particle-sim --release --test point_rules -- --ignored --nocapture

use std::collections::{BTreeMap, BTreeSet};

use s2_kv3::{Node, Val, WireType};
use s2_particle::schema::{schema, Class, Type};
use s2_particle::typed::{Part, Value};
use s2_particle::{List, ParticleFile};
use s2_particle_sim::Program;
use s2_testkit::{Corpus, Filter};

/// Uses only one side has, by class and field, with where the first one was.
type Differences = BTreeMap<String, String>;

/// Whether a use only `s2_particle` lists is one that changes nothing.
fn harmless(class: &str, field: &str) -> bool {
    // Inputs of a texture layer that is switched off, and a class that does nothing.
    field.starts_with("m_vecTexturesInput[") || class == "C_OP_ForceControlPointStub"
}

/// Adds what differs and returns how many uses were compared.
fn compare(file: &ParticleFile, at: &str, out: &mut Differences) -> usize {
    let program = Program::build(file).unwrap_or_else(|e| panic!("{at}: {e}"));
    let points = file.system().points().unwrap_or_else(|e| panic!("{at}: {e}"));
    let mut n = 0;
    for f in &program.report().functions {
        let path = f.path.to_string();
        let ours: BTreeSet<(String, usize)> = f.points.iter().map(|u| (u.field.clone(), u.point)).collect();
        let inside = |p: String| match p.strip_prefix(&path) {
            Some("") => Some(String::new()),
            Some(rest) => rest.strip_prefix('.').map(str::to_owned),
            None => None,
        };
        let theirs: BTreeSet<(String, usize)> = points.iter().filter_map(|u| Some((inside(u.path.to_string())?, usize::try_from(u.point).ok()?))).collect();
        n += theirs.len();
        // One side names an input by its field, the other by the number in it.
        let within = |a: &str, b: &str| a == b || a.strip_prefix(b).is_some_and(|r| r.starts_with('.'));
        let same = |a: &(String, usize), b: &(String, usize)| {
            let fixed = a.0.is_empty() && b.0 == "m_bLocalSpace";
            a.1 == b.1 && (fixed || within(&a.0, &b.0) || within(&b.0, &a.0))
        };
        for u in ours.iter().filter(|b| !theirs.iter().any(|a| same(a, b))) {
            out.entry(format!("missing in s2_particle: {} {}", f.class, u.0)).or_insert(format!("point {} in {at}", u.1));
        }
        for u in theirs.iter().filter(|a| !ours.iter().any(|b| same(a, b)) && !harmless(&f.class, &a.0)) {
            out.entry(format!("missing here: {} {}", f.class, u.0)).or_insert(format!("point {} in {at}", u.1));
        }
    }
    let ours: BTreeSet<(String, usize)> = program.report().points.iter().map(|u| (u.field.clone(), u.point)).collect();
    let own = points.iter().filter(|u| u.function().is_none() && u.configuration().is_none());
    let theirs: BTreeSet<(String, usize)> = own.filter_map(|u| Some((u.path.to_string(), usize::try_from(u.point).ok()?))).collect();
    for u in ours.symmetric_difference(&theirs) {
        out.entry(format!("definition {}", u.0)).or_insert(at.to_owned());
    }
    n + theirs.len()
}

#[test]
#[ignore = "reads the installed game"]
fn both_find_the_same_points_in_every_file() {
    let Some(corpus) = Corpus::open() else { return };
    let (mut out, mut files, mut uses) = (Differences::new(), 0, 0);
    corpus.for_each(&Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None }, |item| {
        let mut p = ParticleFile::read(item.bytes).unwrap_or_else(|e| panic!("{}: {e}", item.path));
        p.upgrade().unwrap_or_else(|e| panic!("{}: {e}", item.path));
        uses += compare(&p, item.path, &mut out);
        files += 1;
    });
    println!("{uses} uses in {files} files");
    assert!(uses > 50_000 && out.is_empty(), "{out:#?}");
}

fn object(m: Vec<(&str, Node)>) -> Node {
    Node::new(WireType::Object, Val::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()))
}

fn text(s: &str) -> Node {
    Node::new(WireType::String, Val::String(s.to_owned()))
}

fn int(v: i64) -> Node {
    Node::new(WireType::Int32, Val::Int(v))
}

fn flag(on: bool) -> Node {
    Node::new(if on { WireType::True } else { WireType::False }, Val::None)
}

fn number(v: f64) -> Node {
    Node::new(WireType::Double, Val::Double(v))
}

fn names(name: &str) -> Vec<&'static str> {
    schema().enum_named(name).map(|e| e.values.iter().map(|(n, _)| *n).collect()).unwrap_or_default()
}

/// Types no file of the game uses, which this crate does not run; `s2_particle` lists the points of these alone.
const UNUSED: [&str; 4] = ["PF_TYPE_SNAPSHOT_COUNT", "PF_TYPE_SNAPSHOT_CHANGED", "PF_TYPE_CONTROL_POINT_IS_SET", "PVEC_TYPE_CP_RELATIVE_RANDOM_DIR"];

/// An input of every type there is, each naming points of its own.
fn inputs(ty: Type) -> Vec<Node> {
    let float = |point: i64| object(vec![("m_nType", text("PF_TYPE_CONTROL_POINT_COMPONENT")), ("m_nControlPoint", int(point))]);
    let of = |types: &str, build: &dyn Fn(&str) -> Vec<(&'static str, Node)>| -> Vec<Node> {
        names(types).into_iter().filter(|t| !UNUSED.contains(t)).map(|t| object(build(t))).collect()
    };
    match ty {
        Type::FloatInput(_) => of("ParticleFloatType_t", &|t| vec![("m_nType", text(t)), ("m_nControlPoint", int(11))]),
        Type::VecInput(_) => of("ParticleVecType_t", &|t| {
            let points = [("m_nControlPoint", int(12)), ("m_nDeltaControlPoint", int(13)), ("m_FloatInterp", float(17))];
            let parts = [("m_FloatComponentX", float(14)), ("m_FloatComponentY", float(15)), ("m_FloatComponentZ", float(16))];
            [("m_nType", text(t))].into_iter().chain(points).chain(parts).collect()
        }),
        Type::TransformInput => {
            of("ParticleTransformType_t", &|t| vec![("m_nType", text(t)), ("m_nControlPoint", int(18)), ("m_nControlPointRangeMax", int(20))])
        }
        Type::ModelInput => of("ParticleModelType_t", &|t| vec![("m_nType", text(t)), ("m_nControlPoint", int(21))]),
        _ => Vec::new(),
    }
}

/// The class with nothing stored, with everything on or off, and each of those with one field changed; the fields every
/// function has change only when asked.
fn variants(class: &'static Class, shared: bool, with_inputs: bool) -> Vec<Vec<(&'static str, Node)>> {
    let fields: Vec<_> =
        schema().fields(class.name).into_iter().map(|(_, f)| f).filter(|f| !matches!(f.name, "m_bDisableOperator" | "m_nToolsState")).collect();
    let common: Vec<_> = schema().fields(class.list.map_or("", List::base)).into_iter().map(|(_, f)| f.name).collect();
    // A component is one of three, so 3 is a point and a count only.
    let part = |name: &str| name.contains("Field") || name.contains("Component");
    let all = |on: bool| -> Vec<(&'static str, Node)> {
        let value = |name: &str, ty: Type| match ty {
            Type::Bool => Some(flag(on)),
            Type::Float32 => Some(number(f64::from(u8::from(on)))),
            Type::Int32 => Some(int(if part(name) { 1 } else { 3 })),
            _ => None,
        };
        fields.iter().filter_map(|f| Some((f.name, value(f.name, f.ty)?))).collect()
    };
    let mut out = vec![Vec::new()];
    for on in [true, false] {
        let base = all(on);
        for f in fields.iter().filter(|f| shared || !common.contains(&f.name)) {
            let others = match f.ty {
                Type::Bool => vec![flag(!on)],
                Type::Float32 => vec![number(f64::from(u8::from(!on)))],
                // With no component nothing is read or set; only s2_particle lists the point then.
                Type::Int32 if part(f.name) => [0, 2].map(int).into(),
                Type::Int32 => [-1, 0, 1].map(int).into(),
                Type::Enum(e) => names(e).into_iter().map(text).collect(),
                ty if on && with_inputs => inputs(ty),
                _ => Vec::new(),
            };
            for other in others {
                let mut v: Vec<_> = base.iter().filter(|(k, _)| *k != f.name).cloned().collect();
                v.push((f.name, other));
                out.push(v);
            }
        }
        out.push(base);
    }
    out
}

/// Every variant of a class in a system of each version that runs it.
fn compare_class(class: &'static Class, list: List, first: bool, empty: &[(i32, ParticleFile)], out: &mut Differences) -> usize {
    let mut uses = 0;
    for (version, empty) in empty {
        if class.min_version.is_some_and(|m| *version < m) || class.max_version.is_some_and(|m| *version > m) {
            continue;
        }
        for (i, fields) in variants(class, first, *version == 12 || class.max_version.is_some()).into_iter().enumerate() {
            let mut p = empty.clone();
            let last = fields.last().map(|(k, _)| *k).unwrap_or_default();
            let node = object([("_class", text(class.name))].into_iter().chain(fields.iter().cloned()).collect());
            let part = Part::from_node(node).unwrap_or_else(|e| panic!("{e}"));
            p.insert_part(list, 0, &part).unwrap_or_else(|e| panic!("{} {last}: {e}", class.name));
            uses += compare(&p, &format!("version {version}, variant {i} ({last})"), out);
        }
    }
    uses
}

#[test]
fn both_find_the_same_points_in_every_class() {
    let empty = [2, 12].map(|version| {
        let mut p = ParticleFile::new().unwrap();
        p.definition_mut().unwrap().set("m_nBehaviorVersion", &Value::Int(version.into())).unwrap();
        (version, p)
    });
    let mut seen = BTreeSet::new();
    // Classes others are built on are never in a file.
    let real = schema().classes.iter().filter(|c| c.is_function() && c.name.starts_with("C_") && !c.name.ends_with("Base"));
    let classes: Vec<_> = real.filter_map(|c| c.list.map(|l| (c, l, seen.insert(l)))).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let (mut out, mut uses) = (Differences::new(), 0);
        while let Some((class, list, first)) = classes.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            uses += compare_class(class, *list, *first, &empty, &mut out);
        }
        (out, uses)
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let done: Vec<_> = std::thread::scope(|s| {
        let all: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        all.into_iter().map(|t| t.join().unwrap_or_else(|_| panic!("a comparison panicked"))).collect()
    });
    let uses: usize = done.iter().map(|(_, n)| n).sum();
    let out: Differences = done.into_iter().flat_map(|(o, _)| o).collect();
    println!("{uses} uses");
    assert!(uses > 20_000 && out.is_empty(), "{out:#?}");
}

/// Both lists above could be empty together.
#[test]
fn a_known_function_has_its_points() {
    let mut p = ParticleFile::new().unwrap();
    let part = Part::from_node(object(vec![("_class", text("C_OP_PositionLock"))])).unwrap();
    p.insert_part(List::Operators, 0, &part).unwrap();
    assert_eq!(compare(&p, "one", &mut Differences::new()), 1);
}
