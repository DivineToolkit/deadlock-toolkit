use std::cell::Cell;

use s2_kv3::{Compression, Document, Guid, Header, Node, Path, Seg, Typed, Val, Value as Kv, Version, WireType};
use s2_resource::{FourCC, ResourceBuf};
use s2_testkit::{Corpus, Filter};

use super::colors::STEPS;
use super::{Color, ColorValue, ValueError};
use crate::schema::Type;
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

/// The same colour field stored `n` times behind `n` members the engine never reads.
fn repeated(n: usize) -> ParticleFile {
    let color = || Node::new(WireType::Array, Val::Array(vec![Node::new(WireType::Int32, Val::Int(9)); 3]));
    let mut members = junk(n);
    members.extend((0..n).map(|_| ("m_ConstantColor".to_owned(), color())));
    file(members)
}

#[test]
fn a_repeated_colour_field_is_not_searched_for_each_copy() {
    let (small, large) = (looked_at(repeated(500), 500), looked_at(repeated(2000), 2000));
    println!("500 copies: {small} members looked at; 2000 copies: {large}");
    assert!(small > 0 && large < small * 6, "{small} to {large}");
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
