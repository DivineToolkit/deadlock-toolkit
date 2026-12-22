use std::cell::Cell;

use s2_kv3::{Compression, Document, Guid, Header, Node, Path, Seg, Typed, Val, Value as Kv, Version, WireType};
use s2_resource::{FourCC, ResourceBuf};
use s2_testkit::{Corpus, Filter};

use super::colors::STEPS;
use super::{Color, ColorValue, ValueError};
use crate::schema::Type;
use crate::validate::validate;
use crate::{Format, ParticleFile};

fn obj(members: Vec<(&str, Node)>) -> Node {
    Node::new(WireType::Object, Val::Object(members.into_iter().map(|(k, n)| (k.to_owned(), n)).collect()))
}

fn string(v: &str) -> Node {
    Node::new(WireType::String, Val::String(v.into()))
}

fn junk(n: usize) -> Vec<(String, Node)> {
    let mut members = vec![("_class".to_owned(), string("CParticleSystemDefinition"))];
    members.extend((0..n).map(|i| (format!("m_junk{i}"), Node::new(WireType::Int32, Val::Int(1)))));
    members
}

fn file(members: Vec<(String, Node)>) -> ParticleFile {
    let guid = Format::CURRENT.guid().unwrap_or(Guid::GENERIC);
    let header = Header { version: Version::V5, format: guid, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 };
    let data = Document::new(header, Node::new(WireType::Object, Val::Object(members))).encode().unwrap();
    let mut buf = ResourceBuf::new(1);
    buf.push(FourCC::DATA, data).unwrap();
    ParticleFile::read(&buf.encode()).unwrap()
}

/// `n` colours, one per function, behind `n` members the engine never reads.
fn crowded(n: usize) -> ParticleFile {
    let color = || Node::new(WireType::Array, Val::Array(vec![Node::new(WireType::Int32, Val::Int(9)); 3]));
    let functions = (0..n).map(|_| obj(vec![("_class", string("C_INIT_RandomColor")), ("m_ColorMin", color())]).value).collect();
    let mut members = junk(n);
    let list = Node::new(WireType::ArrayTyped, Val::Typed(Typed { elem: WireType::Object, flag: None, items: functions }));
    members.push(("m_Initializers".to_owned(), list));
    file(members)
}

/// Members looked at to reach the sites while every colour is set, the first listing left out.
fn looked_at(mut p: ParticleFile, n: usize) -> u64 {
    let sites = p.system().colors().unwrap();
    assert_eq!(sites.len(), n);
    STEPS.with(|s| s.set(0));
    for site in &sites {
        p.set_color(&site.path, ColorValue::Bytes(Color::rgb(1, 2, 3))).unwrap();
    }
    STEPS.with(Cell::get)
}

#[test]
fn reaching_a_site_does_not_search_its_object_again() {
    let (small, large) = (looked_at(crowded(500), 500), looked_at(crowded(2000), 2000));
    println!("500 sites: {small} members looked at; 2000 sites: {large}");
    assert!(small > 0 && large < small * 6, "{small} to {large}");
}

fn ints(v: [i64; 3]) -> Node {
    Node::new(WireType::Array, Val::Array(v.iter().map(|x| Node::new(WireType::Int32, Val::Int(*x))).collect()))
}

fn unit(x: f64) -> Node {
    Node::new(WireType::Array, Val::Array([x, 0.5, 1.0].iter().map(|x| Node::new(WireType::Double, Val::Double(*x))).collect()))
}

fn list(items: Vec<Node>) -> Node {
    if items.is_empty() {
        return Node::new(WireType::Array, Val::Array(items));
    }
    let items = items.into_iter().map(|n| n.value).collect();
    Node::new(WireType::ArrayTyped, Val::Typed(Typed { elem: WireType::Object, flag: None, items }))
}

fn class(name: &str, mut members: Vec<(&str, Node)>) -> Node {
    members.insert(0, ("_class", string(name)));
    obj(members)
}

/// A definition with these members.
fn system(members: Vec<(&str, Node)>) -> ParticleFile {
    let Val::Object(m) = class("CParticleSystemDefinition", members).value else { unreachable!() };
    file(m)
}

/// The colour field stored `n` times behind `n` members the engine never reads.
fn repeated(n: usize) -> ParticleFile {
    let mut members = junk(n);
    members.extend((0..n).map(|i| ("m_ConstantColor".to_owned(), ints([i as i64 % 256, 9, 9]))));
    file(members)
}

#[test]
fn a_repeated_colour_field_is_one_site() {
    let p = repeated(3);
    let sites = p.system().colors().unwrap();
    // The first copy is the one a lookup finds and `set_color` writes.
    assert_eq!(sites.iter().map(|s| s.value).collect::<Vec<_>>(), [ColorValue::Bytes(Color::rgb(0, 9, 9))]);
    let (small, large) = (looked_at(repeated(500), 1), looked_at(repeated(2000), 1));
    println!("500 copies: {small} members looked at; 2000 copies: {large}");
    assert!(small > 0 && large < small * 6, "{small} to {large}");
}

/// Texture layers that are sprite renderers, nested `depth` deep, each with its list of layers stored `copies` times.
fn nested(depth: usize, copies: usize) -> ParticleFile {
    let mut layer = class("C_OP_RenderSprites", vec![("m_vecColorScale", unit(0.25))]);
    for _ in 0..depth {
        let mut lists = vec![("m_vecTexturesInput", list(vec![layer]))];
        // One item, so the walk pairs it with the nest in the first copy.
        lists.extend((1..copies).map(|_| ("m_vecTexturesInput", list(vec![obj(vec![])]))));
        layer = class("C_OP_RenderSprites", lists);
    }
    system(vec![("m_nBehaviorVersion", Node::new(WireType::Int32, Val::Int(12))), ("m_Renderers", list(vec![layer]))])
}

/// One renderer with `n` layers, their list stored `n` times.
fn flat(n: usize) -> ParticleFile {
    let layers = (0..n).map(|_| obj(vec![("m_Gradient", obj(vec![]))])).collect();
    let mut lists = vec![("m_vecTexturesInput", list(layers))];
    lists.extend((1..n).map(|_| ("m_vecTexturesInput", list(vec![]))));
    system(vec![("m_Renderers", list(vec![class("C_OP_RenderSprites", lists)]))])
}

fn steps<T>(f: impl FnOnce() -> T) -> (T, u64) {
    STEPS.with(|s| s.set(0));
    let out = f();
    (out, STEPS.with(Cell::get))
}

#[test]
fn repeated_lists_are_walked_once() {
    let colors = |p: ParticleFile| steps(|| p.system().colors().unwrap()).1;
    let checks = |p: ParticleFile| steps(|| validate(&p, None)).1;
    let work = [
        ("colours, 7 and 14 deep", colors(nested(7, 2)), colors(nested(14, 2)), 3),
        ("validator, 7 and 14 deep", checks(nested(7, 2)), checks(nested(14, 2)), 3),
        ("colours, 50 and 200 copies", colors(flat(50)), colors(flat(200)), 6),
        ("validator, 50 and 200 copies", checks(flat(50)), checks(flat(200)), 6),
    ];
    for (what, small, large, _) in &work {
        println!("{what}: {small} and {large} members looked at");
    }
    for (what, small, large, most) in work {
        assert!(small > 0 && large < small * most, "{what}: {small} to {large}");
    }
    for depth in [7, 14] {
        assert_eq!(nested(depth, 2).system().colors().unwrap().len(), 1, "{depth} deep");
    }
}

/// An input stored twice in every pair of forms: one set of sites, and sets that agree with the full scan.
#[test]
fn a_repeated_input_sets_as_a_full_scan_sets_it() {
    let table = || obj(vec![("m_nType", string("PVEC_TYPE_LITERAL_COLOR")), ("m_LiteralColor", ints([6, 2, 3]))]);
    let stops = || Node::new(WireType::Array, Val::Array(vec![obj(vec![("m_Color", ints([7, 2, 3]))])]));
    let gradient = || obj(vec![("m_nType", string("PVEC_TYPE_FLOAT_INTERP_GRADIENT")), ("m_Gradient", obj(vec![("m_Stops", stops())]))]);
    let forms = [table(), gradient(), string("x"), unit(0.5)];
    for (a, first) in forms.iter().enumerate() {
        for (b, second) in forms.iter().enumerate() {
            let input = class("C_INIT_InitVec", vec![("m_InputValue", first.clone()), ("m_InputValue", second.clone())]);
            let mut new = system(vec![("m_Initializers", list(vec![input]))]);
            let mut old = new.clone();
            let sites = new.system().colors().unwrap();
            assert_eq!(sites.len(), usize::from(a != 2), "{a} then {b}: {sites:?}");
            for path in ["m_InputValue", "m_InputValue.m_LiteralColor", "m_InputValue.m_Gradient.m_Stops[0].m_Color"] {
                let path: Path = format!("m_Initializers[0].{path}").parse().unwrap();
                for value in [ColorValue::Bytes(Color::rgb(1, 1, 1)), ColorValue::Unit([0.1; 3])] {
                    assert_eq!(new.set_color(&path, value), set_color_by_scan(&mut old, &path, value), "{a} then {b}: {path}");
                }
            }
            assert_eq!(new.write().unwrap(), old.write().unwrap(), "{a} then {b}");
        }
    }
}

/// `set_color` as it was, scanning the whole file for every set: the reference for its output.
fn set_color_by_scan(p: &mut ParticleFile, path: &Path, value: ColorValue) -> Result<(), ValueError> {
    let site = p.system().colors()?.into_iter().find(|s| &s.path == path).ok_or_else(|| ValueError::NotAnObject(format!("{path} (not a colour)")))?;
    let kv = match (site.value, value) {
        (ColorValue::Bytes(old), ColorValue::Bytes(c)) if old == c => return Ok(()),
        (ColorValue::Bytes(old), ColorValue::Bytes(c)) => {
            let alpha = (old.alpha.is_some() || c.a() != 255).then_some(c.a());
            Kv::Array(c.rgb.iter().copied().chain(alpha).map(|x| Kv::Int(i64::from(x))).collect())
        }
        (ColorValue::Unit(old), ColorValue::Unit(v)) if old == v => return Ok(()),
        (ColorValue::Unit(_), ColorValue::Unit(v)) => Kv::Array(v.iter().map(|x| Kv::Double(*x)).collect()),
        _ => return Err(ValueError::WrongType { field: site.field, ty: Type::Color, wanted: "a colour of the stored kind" }),
    };
    let node = super::kv::build(&kv, p.kv3_version())?;
    if set_at(&mut p.document_mut().root.value, path.segs(), node) {
        Ok(())
    } else {
        Err(ValueError::NotAnObject(path.to_string()))
    }
}

fn set_at(v: &mut Val, segs: &[Seg], node: Node) -> bool {
    match (segs, v) {
        ([Seg::Key(k)], Val::Object(m)) => match m.iter_mut().find(|(mk, _)| mk == k) {
            Some((_, n)) => {
                *n = node;
                true
            }
            None => false,
        },
        ([Seg::Key(k), rest @ ..], Val::Object(m)) => m.iter_mut().find(|(mk, _)| mk == k).is_some_and(|(_, n)| set_at(&mut n.value, rest, node)),
        ([Seg::Index(i), rest @ ..], Val::Array(a)) => a.get_mut(*i).is_some_and(|n| set_at(&mut n.value, rest, node)),
        ([Seg::Index(i), rest @ ..], Val::Typed(t)) => t.items.get_mut(*i).is_some_and(|v| set_at(v, rest, node)),
        _ => false,
    }
}

/// A new colour for site `i`; alpha is kept, translucent or opaque by turns.
fn recoloured(old: ColorValue, i: usize, round: usize) -> ColorValue {
    let x = (i * 37 + round * 101) as u8;
    match old {
        ColorValue::Bytes(c) => {
            let alpha = [c.alpha, Some(x), Some(255), None][(i + round) % 4];
            ColorValue::Bytes(Color { rgb: [x, x.wrapping_add(85), x.wrapping_add(170)], alpha })
        }
        ColorValue::Unit(_) => ColorValue::Unit([f64::from(x) / 255.0, 0.5, 1.0]),
    }
}

#[test]
#[ignore = "reads the installed game"]
fn every_game_colour_sets_as_a_full_scan_sets_it() {
    let Some(corpus) = Corpus::open() else { return };
    let filter = Filter { extensions: vec!["vpcf_c".into()], every_nth: 1, max_per_extension: None };
    let (mut files, mut sets, mut refused) = (0usize, 0usize, 0usize);
    corpus.for_each(&filter, |item| {
        let Ok(mut old) = ParticleFile::read(item.bytes) else { return };
        if old.upgrade().is_err() {
            return;
        }
        let sites = old.system().colors().unwrap();
        if sites.is_empty() {
            return;
        }
        let mut new = old.clone();
        // Two rounds: the second sets over what the first stored.
        for round in 0..2 {
            for (i, s) in sites.iter().enumerate() {
                let value = recoloured(s.value, i, round);
                let want = set_color_by_scan(&mut old, &s.path, value);
                sets += 1;
                refused += usize::from(want.is_err());
                assert_eq!(new.set_color(&s.path, value), want, "{}: {}", item.path, s.path);
            }
            assert_eq!(new.write().unwrap(), old.write().unwrap(), "{}: round {round}", item.path);
        }
        assert_eq!(new.system().colors().unwrap(), old.system().colors().unwrap(), "{}", item.path);
        files += 1;
    });
    println!("{files} files, {sets} sets ({refused} refused): same results and bytes as a full scan");
    assert!(files > 0);
}
