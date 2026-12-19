//! Subtree, member, blob and leaf-walk edits.

#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_kv3::{decode, Compression, Document, EditError, Flag, Guid, Header, Node, Path, Typed, Val, Value, Version, WireType, MAX_DEPTH};

fn p(s: &str) -> Path {
    s.parse().unwrap()
}

fn n(ty: WireType, value: Val) -> Node {
    Node::new(ty, value)
}

fn typed(ty: WireType, elem: WireType, items: Vec<Val>) -> Node {
    n(ty, Val::Typed(Typed { elem, flag: None, items }))
}

fn header(version: Version) -> Header {
    Header { version, format: Guid::GENERIC, compression: Compression::Lz4 { frame_size: 16384 }, dict_id: 0 }
}

fn sample(version: Version) -> Document {
    use WireType as T;
    let packed = if version == Version::V5 { T::ArrayTypedAux } else { T::ArrayTypedByteLength };
    let op = |r: f32| Val::Object(vec![("m_flRadius".into(), n(T::Float, Val::Float(r))), ("m_nCount".into(), n(T::Int16, Val::Int(4)))]);
    let root = n(
        T::Object,
        Val::Object(vec![
            ("m_Operators".into(), typed(T::ArrayTypedByteLength, T::Object, vec![op(1.0), op(2.0)])),
            ("m_Color".into(), typed(packed, T::Int32, vec![Val::Int(255), Val::Int(128), Val::Int(0)])),
            ("m_Weights".into(), typed(packed, T::Double, vec![Val::Double(0.5), Val::Double(2.5)])),
            ("m_flScale".into(), n(T::DoubleOne, Val::None)),
            ("m_bOn".into(), n(T::True, Val::None)),
            ("m_bOff".into(), n(T::False, Val::None)),
            ("m_bRaw".into(), n(T::Bool, Val::Bool(1))),
            ("m_Flags".into(), typed(T::ArrayTypedByteLength, T::True, vec![Val::None, Val::None, Val::None])),
            ("m_Mixed".into(), typed(T::ArrayTypedByteLength, T::Bool, vec![Val::Bool(1), Val::Bool(0)])),
            ("m_Data".into(), n(T::Blob, Val::Blob(vec![1, 2, 3]))),
            ("m_Blobs".into(), typed(T::ArrayTypedByteLength, T::Blob, vec![Val::Blob(vec![9]), Val::Blob(vec![8, 8])])),
            ("m_Mat".into(), Node { ty: T::String, flag: Some(Flag::Resource), value: Val::String("a.vmat".into()) }),
            ("m_Sub".into(), Node { ty: T::Object, flag: Some(Flag::Subclass), value: Val::Object(vec![("m_nId".into(), n(T::Int32, Val::Int(7)))]) }),
            ("m_Children".into(), n(T::Array, Val::Array(vec![n(T::Int32, Val::Int(9)), n(T::String, Val::String("c".into()))]))),
            ("m_Nothing".into(), n(T::Null, Val::None)),
        ]),
    );
    Document::new(header(version), root)
}

fn encodes_back(d: &Document) {
    let back = decode(&d.encode().unwrap()).unwrap();
    assert_eq!(back.root, d.root);
    assert_eq!(back.header, d.header);
}

#[test]
fn set_bool_recodes_like_the_saver() {
    let mut d = sample(Version::V5);
    d.set_bool(&p("m_bOn"), false).unwrap();
    assert_eq!(d.get(&p("m_bOn")).unwrap().ty, WireType::False);
    d.set_bool(&p("m_bOff"), true).unwrap();
    assert_eq!((d.get(&p("m_bOff")).unwrap().ty, d.get(&p("m_bOff")).unwrap().value), (WireType::True, &Val::None));
    // A stored bool byte on a lone node becomes the constant the saver writes.
    d.set_bool(&p("m_bRaw"), false).unwrap();
    assert_eq!(d.get(&p("m_bRaw")).unwrap().ty, WireType::False);
    assert_eq!(d.get(&p("m_bOn")).unwrap().as_bool(), Some(false));
    assert_eq!(d.get(&p("m_bOff")).unwrap().as_bool(), Some(true));
    assert_eq!(d.get(&p("m_Mixed[0]")).unwrap().as_bool(), Some(true));
    assert_eq!(d.get(&p("m_Mixed[1]")).unwrap().as_bool(), Some(false));
    assert_eq!(d.get(&p("m_Children[0]")).unwrap().as_bool(), None);
    encodes_back(&d);
}

#[test]
fn set_bool_on_array_items_follows_the_uniform_rule() {
    let mut d = sample(Version::V5);
    // All true stays the constant element type; one different item makes it a stored bool array.
    d.set_bool(&p("m_Flags[1]"), true).unwrap();
    assert_eq!(d.get(&p("m_Flags")).unwrap().value, &Val::Typed(Typed { elem: WireType::True, flag: None, items: vec![Val::None; 3] }));
    d.set_bool(&p("m_Flags[1]"), false).unwrap();
    assert_eq!(
        d.get(&p("m_Flags")).unwrap().value,
        &Val::Typed(Typed { elem: WireType::Bool, flag: None, items: vec![Val::Bool(1), Val::Bool(0), Val::Bool(1)] })
    );
    d.set_bool(&p("m_Flags[1]"), true).unwrap();
    assert_eq!(d.get(&p("m_Flags")).unwrap().value, &Val::Typed(Typed { elem: WireType::True, flag: None, items: vec![Val::None; 3] }));
    d.set_bool(&p("m_Mixed[1]"), true).unwrap();
    assert_eq!(d.get(&p("m_Mixed")).unwrap().to_value(), Value::Array(vec![Value::Bool(true), Value::Bool(true)]));
    encodes_back(&d);
}

#[test]
fn set_bool_refuses_everything_else() {
    let mut d = sample(Version::V5);
    let before = d.clone();
    for path in ["m_Children[0]", "m_Mat", "m_Nothing", "m_Color[0]", "m_Sub", "m_Color"] {
        assert!(matches!(d.set_bool(&p(path), true), Err(EditError::NotABool { .. })), "{path}");
    }
    assert!(matches!(d.set_bool(&p("m_Missing"), true), Err(EditError::NotFound { .. })));
    assert!(matches!(d.set_bool(&p("m_Flags[9]"), true), Err(EditError::NotFound { .. })));
    assert_eq!(d, before);
}

#[test]
fn accessors_read_without_converting_the_tree() {
    let d = sample(Version::V5);
    let get = |s: &str| d.get(&p(s)).unwrap();
    assert_eq!(get("m_Operators[0].m_nCount").as_u64(), Some(4));
    assert_eq!(get("m_Color[0]").as_u64(), Some(255));
    assert_eq!(get("m_Weights[0]").as_u64(), None);
    assert_eq!(get("m_Data").as_blob(), Some(&[1u8, 2, 3][..]));
    assert_eq!(get("m_Blobs[1]").as_blob(), Some(&[8u8, 8][..]));
    assert_eq!(get("m_Mat").as_blob(), None);
    assert_eq!(get("m_Operators").len(), 2);
    assert_eq!(get("m_Operators[0]").len(), 2);
    assert_eq!(get("m_Mat").len(), 0);
    assert!(get("m_Mat").is_empty());
    let neg = Document::new(header(Version::V5), n(WireType::Int32, Val::Int(-1)));
    assert_eq!((neg.get(&Path::root()).unwrap().as_u64(), neg.get(&Path::root()).unwrap().as_i64()), (None, Some(-1)));
}

#[test]
fn set_blob_replaces_bytes_only_on_blobs() {
    let mut d = sample(Version::V5);
    d.set_blob(&p("m_Data"), &[7; 5]).unwrap();
    assert_eq!(d.get(&p("m_Data")).unwrap().as_blob(), Some(&[7u8; 5][..]));
    d.set_blob(&p("m_Blobs[0]"), &[]).unwrap();
    assert_eq!(d.get(&p("m_Blobs[0]")).unwrap().as_blob(), Some(&[][..]));
    assert!(matches!(d.set_blob(&p("m_Mat"), &[1]), Err(EditError::NotABlob { .. })));
    assert!(matches!(d.set_blob(&p("m_Nope"), &[1]), Err(EditError::NotFound { .. })));
    encodes_back(&d);
}

#[test]
fn members_are_listed_inserted_and_removed_by_key() {
    let mut d = sample(Version::V5);
    let keys: Vec<_> = d.get(&Path::root()).unwrap().members().map(|(k, _)| k.to_owned()).collect();
    assert_eq!(keys[..3], ["m_Operators", "m_Color", "m_Weights"]);
    assert_eq!(keys.len(), 15);
    let (_, sub) = d.get(&Path::root()).unwrap().members().find(|(k, _)| *k == "m_Sub").unwrap();
    assert_eq!((sub.flag, sub.len()), (Some(Flag::Subclass), 1));
    assert_eq!(d.get(&p("m_Children")).unwrap().members().count(), 0);

    d.insert_member(&p("m_Sub"), "m_nExtra", n(WireType::Int16, Val::Int(3))).unwrap();
    assert_eq!(d.get(&p("m_Sub")).unwrap().members().map(|(k, _)| k).collect::<Vec<_>>(), ["m_nId", "m_nExtra"]);
    assert_eq!(d.get(&p("m_Sub")).unwrap().flag, Some(Flag::Subclass));
    // Into an object that is an item of a typed array.
    d.insert_member(&p("m_Operators[1]"), "m_Tag", n(WireType::String, Val::String("t".into()))).unwrap();
    assert_eq!(d.get(&p("m_Operators[1].m_Tag")).unwrap().as_str(), Some("t"));
    encodes_back(&d);

    let removed = d.remove_member(&p("m_Sub"), "m_nId").unwrap();
    assert_eq!((removed.ty, removed.value), (WireType::Int32, Val::Int(7)));
    assert_eq!(d.get(&p("m_Sub")).unwrap().members().map(|(k, _)| k).collect::<Vec<_>>(), ["m_nExtra"]);
    let root_removed = d.remove_member(&Path::root(), "m_Nothing").unwrap();
    assert_eq!(root_removed.ty, WireType::Null);
    assert!(d.get(&p("m_Nothing")).is_none());
    encodes_back(&d);
}

#[test]
fn member_edits_report_what_is_wrong() {
    let mut d = sample(Version::V4);
    let before = d.clone();
    let int = || n(WireType::Int32, Val::Int(1));
    assert!(matches!(d.insert_member(&p("m_Sub"), "m_nId", int()), Err(EditError::MemberExists { .. })));
    assert!(matches!(d.insert_member(&p("m_Children"), "k", int()), Err(EditError::NotAnObject { .. })));
    assert!(matches!(d.insert_member(&p("m_Missing"), "k", int()), Err(EditError::NotFound { .. })));
    assert!(matches!(d.remove_member(&p("m_Sub"), "nope"), Err(EditError::NotFound { .. })));
    assert!(matches!(d.remove_member(&p("m_Children"), "k"), Err(EditError::NotAnObject { .. })));
    assert!(matches!(d.insert_member(&p("m_Sub"), "k", n(WireType::UInt32One, Val::None)), Err(EditError::NotInVersion { .. })));
    let deep = (0..MAX_DEPTH).fold(n(WireType::Int32, Val::Int(1)), |inner, _| n(WireType::Array, Val::Array(vec![inner])));
    assert!(matches!(d.insert_member(&p("m_Sub"), "k", deep), Err(EditError::TooDeep { .. })));
    assert_eq!(d, before);
    // A bad value is for encode to say.
    d.insert_member(&p("m_Sub"), "m\0", int()).unwrap();
    assert!(d.encode().is_err());
}

#[test]
fn push_appends_to_both_array_kinds() {
    let mut d = sample(Version::V5);
    d.push(&p("m_Children"), n(WireType::Null, Val::None)).unwrap();
    assert_eq!(d.get(&p("m_Children")).unwrap().len(), 3);
    assert_eq!(d.get(&p("m_Children[2]")).unwrap().ty, WireType::Null);
    d.push(&p("m_Color"), n(WireType::Int32, Val::Int(5))).unwrap();
    assert_eq!(d.get(&p("m_Color[3]")).unwrap().as_i64(), Some(5));
    d.push(&p("m_Operators"), n(WireType::Object, Val::Object(vec![("m_flRadius".into(), n(WireType::Float, Val::Float(3.0)))]))).unwrap();
    assert_eq!(d.get(&p("m_Operators")).unwrap().len(), 3);
    assert!(matches!(d.push(&p("m_Mat"), n(WireType::Null, Val::None)), Err(EditError::NotAnArray { .. })));
    assert!(matches!(d.push(&p("m_Missing"), n(WireType::Null, Val::None)), Err(EditError::NotFound { .. })));
    let items: Vec<_> = d.get(&p("m_Children")).unwrap().items().map(|r| r.ty).collect();
    assert_eq!(items, [WireType::Int32, WireType::String, WireType::Null]);
    let typed_items: Vec<_> = d.get(&p("m_Color")).unwrap().items().map(|r| r.as_i64().unwrap()).collect();
    assert_eq!(typed_items, [255, 128, 0, 5]);
    assert_eq!(d.get(&p("m_Mat")).unwrap().items().count(), 0);
    encodes_back(&d);
}

#[test]
fn set_value_shapes_the_subtree_after_the_node_it_replaces() {
    let mut d = sample(Version::V5);
    // A number keeps its field type; an integral double stays an integer.
    d.set_value(&p("m_Operators[0].m_nCount"), &Value::Double(3.0)).unwrap();
    assert_eq!((d.get(&p("m_Operators[0].m_nCount")).unwrap().ty, d.get(&p("m_Operators[0].m_nCount")).unwrap().as_i64()), (WireType::Int16, Some(3)));
    let before = d.clone();
    let err = d.set_value(&p("m_Operators[0].m_nCount"), &Value::Double(2.5));
    assert!(matches!(&err, Err(EditError::Lossy { path, .. }) if *path == p("m_Operators[0].m_nCount")), "{err:?}");
    assert_eq!(d, before);
    // A whole object: members keep their types, the flag stays, new members get the saver's layout.
    let sub = Value::Object(vec![("m_nId".into(), Value::Double(12.0)), ("m_New".into(), Value::UInt(1))]);
    d.set_value(&p("m_Sub"), &sub).unwrap();
    assert_eq!(d.get(&p("m_Sub")).unwrap().flag, Some(Flag::Subclass));
    assert_eq!(d.get(&p("m_Sub.m_nId")).unwrap().ty, WireType::Int32);
    assert_eq!(d.get(&p("m_Sub.m_New")).unwrap().ty, WireType::UInt32One);
    // An array of objects keeps the typed kind and grows with the last item's shape.
    let op = |r: f64| Value::Object(vec![("m_flRadius".into(), Value::Double(r)), ("m_nCount".into(), Value::Int(1))]);
    d.set_value(&p("m_Operators"), &Value::Array(vec![op(1.0), op(2.0), op(3.0)])).unwrap();
    assert_eq!(d.get(&p("m_Operators")).unwrap().ty, WireType::ArrayTypedByteLength);
    assert_eq!(d.get(&p("m_Operators[2].m_flRadius")).unwrap().ty, WireType::Float);
    // Typed numeric arrays keep their element type and kind.
    d.set_value(&p("m_Weights"), &Value::Array(vec![Value::Int(1), Value::Double(0.25), Value::UInt(3)])).unwrap();
    assert_eq!(d.get(&p("m_Weights")).unwrap().ty, WireType::ArrayTypedAux);
    assert_eq!(d.get(&p("m_Weights")).unwrap().to_value(), Value::Array(vec![Value::Double(1.0), Value::Double(0.25), Value::Double(3.0)]));
    // A different kind of value takes the saver's layout.
    d.set_value(&p("m_Mat"), &Value::Int(5)).unwrap();
    assert_eq!((d.get(&p("m_Mat")).unwrap().ty, d.get(&p("m_Mat")).unwrap().flag), (WireType::Int32, None));
    d.set_value(&p("m_Nothing"), &Value::Blob(vec![1, 2])).unwrap();
    assert_eq!(d.get(&p("m_Nothing")).unwrap().as_blob(), Some(&[1u8, 2][..]));
    encodes_back(&d);
}

#[test]
fn set_value_on_typed_items_and_the_root() {
    let mut d = sample(Version::V5);
    d.set_value(&p("m_Color[1]"), &Value::Double(7.0)).unwrap();
    assert_eq!(d.get(&p("m_Color[1]")).unwrap().as_i64(), Some(7));
    d.set_value(&p("m_Color[1]"), &Value::Int(1 << 40)).unwrap();
    assert_eq!(d.get(&p("m_Color[0]")).unwrap().ty, WireType::Int64);
    assert!(matches!(d.set_value(&p("m_Color[1]"), &Value::Double(0.5)), Err(EditError::Lossy { .. })));
    assert!(matches!(d.set_value(&p("m_Color[1]"), &Value::String("x".into())), Err(EditError::ElementType { .. })));
    d.set_value(&p("m_Flags[0]"), &Value::Bool(false)).unwrap();
    assert_eq!(d.get(&p("m_Flags[0]")).unwrap().as_bool(), Some(false));
    d.set_value(&p("m_Blobs[1]"), &Value::Blob(vec![4])).unwrap();
    assert_eq!(d.get(&p("m_Blobs[1]")).unwrap().as_blob(), Some(&[4u8][..]));
    d.set_value(&p("m_Operators[1]"), &Value::Object(vec![("m_flRadius".into(), Value::Double(9.5))])).unwrap();
    assert_eq!(d.get(&p("m_Operators[1].m_flRadius")).unwrap().ty, WireType::Float);
    assert!(matches!(d.set_value(&p("m_Operators[1]"), &Value::Int(1)), Err(EditError::ElementType { .. })));
    assert!(matches!(d.set_value(&p("m_Missing"), &Value::Null), Err(EditError::NotFound { .. })));
    encodes_back(&d);
    // The root is a node too.
    let whole = d.to_value();
    let mut e = sample(Version::V5);
    e.set_value(&Path::root(), &whole).unwrap();
    assert_eq!(e.to_value(), whole);
    assert_eq!(e.root.ty, WireType::Object);
}

#[test]
fn set_value_respects_the_depth_limit() {
    let mut d = sample(Version::V5);
    let nest = |k: usize| (0..k).fold(Value::Int(1), |v, _| Value::Array(vec![v]));
    assert!(d.set_value(&p("m_Nothing"), &nest(MAX_DEPTH - 1)).is_ok());
    let before = d.clone();
    assert!(matches!(d.set_value(&p("m_Nothing"), &nest(MAX_DEPTH)), Err(EditError::TooDeep { .. })));
    assert_eq!(d, before);
    let deep = nest(100_000);
    assert!(matches!(d.set_value(&Path::root(), &deep), Err(EditError::TooDeep { .. })));
    std::mem::forget(deep);
}

fn scalars(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Array(items) => items.iter().for_each(|i| scalars(i, out)),
        Value::Object(m) => m.iter().for_each(|(_, i)| scalars(i, out)),
        other => out.push(other.clone()),
    }
}

#[test]
fn leaves_visit_the_scalars_of_the_plain_view_in_order() {
    for version in [Version::V4, Version::V5] {
        let d = sample(version);
        let mut want = Vec::new();
        scalars(&d.to_value(), &mut want);
        let got: Vec<_> = d.leaves().collect();
        assert_eq!(got.iter().map(|(_, r)| r.to_value()).collect::<Vec<_>>(), want);
        for (path, r) in &got {
            assert_eq!(d.get(path).unwrap().to_value(), r.to_value(), "{path}");
        }
        assert_eq!(got[0].0, p("m_Operators[0].m_flRadius"));
        assert_eq!(got[1].0, p("m_Operators[0].m_nCount"));
        assert!(got.iter().any(|(path, r)| *path == p("m_Color[2]") && r.ty == WireType::Int32));
        assert!(!got.iter().any(|(path, _)| *path == p("m_Children")));
    }
}

#[test]
fn leaves_can_start_at_a_subtree() {
    let d = sample(Version::V5);
    let under: Vec<_> = d.leaves_at(&p("m_Operators[1]")).unwrap().map(|(path, r)| (path.to_string(), r.as_f64())).collect();
    assert_eq!(under, [("m_Operators[1].m_flRadius".to_owned(), Some(2.0)), ("m_Operators[1].m_nCount".to_owned(), Some(4.0))]);
    let single: Vec<_> = d.leaves_at(&p("m_Color[1]")).unwrap().collect();
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].0, p("m_Color[1]"));
    assert_eq!(d.leaves_at(&p("m_Color")).unwrap().count(), 3);
    assert_eq!(d.leaves_at(&Path::root()).unwrap().count(), d.leaves().count());
    assert!(matches!(d.leaves_at(&p("m_Missing")), Err(EditError::NotFound { .. })));
}

#[test]
fn leaves_skip_empty_containers_and_stop_at_the_depth_limit() {
    let root = n(
        WireType::Object,
        Val::Object(vec![
            ("a".into(), n(WireType::Array, Val::Array(vec![]))),
            ("b".into(), n(WireType::Object, Val::Object(vec![]))),
            ("c".into(), n(WireType::Int32, Val::Int(1))),
        ]),
    );
    let d = Document::new(header(Version::V5), root);
    assert_eq!(d.leaves().map(|(path, _)| path.to_string()).collect::<Vec<_>>(), ["c"]);
    // A hand-built tree past MAX_DEPTH is not walked into; it cannot be encoded anyway.
    let deep = (0..MAX_DEPTH + 40).fold(n(WireType::Int32, Val::Int(1)), |inner, _| n(WireType::Array, Val::Array(vec![inner])));
    let d = Document::new(header(Version::V5), deep);
    assert_eq!(d.leaves().count(), 0);
    assert!(d.encode().is_err());
    let ok = (0..MAX_DEPTH).fold(n(WireType::Int32, Val::Int(1)), |inner, _| n(WireType::Array, Val::Array(vec![inner])));
    let d = Document::new(header(Version::V5), ok);
    let leaves: Vec<_> = d.leaves().collect();
    assert_eq!(leaves.len(), 1);
    assert_eq!(leaves[0].0.segs().len(), MAX_DEPTH);
    std::mem::forget(d);
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn all_paths(d: &Document) -> Vec<Path> {
    fn walk(path: Path, r: s2_kv3::NodeRef<'_>, out: &mut Vec<Path>) {
        out.push(path.clone());
        for (k, c) in r.members() {
            walk(path.clone().key(k), c, out);
        }
        for (i, c) in r.items().enumerate() {
            walk(path.clone().index(i), c, out);
        }
    }
    let mut out = Vec::new();
    walk(Path::root(), d.get(&Path::root()).unwrap(), &mut out);
    out
}

fn random_value(rng: &mut Rng, depth: usize) -> Value {
    match rng.below(if depth > 2 { 9 } else { 11 }) {
        0 => Value::Null,
        1 => Value::Bool(rng.below(2) == 0),
        2 => Value::Int(rng.next() as i64 >> rng.below(60)),
        3 => Value::UInt(rng.next() >> rng.below(60)),
        4 => Value::Double([0.0, 1.0, -0.0, 0.5, 1e300, f64::NAN, f64::INFINITY, 3.0][rng.below(8)]),
        5 => Value::String(format!("s{}", rng.below(5))),
        6 => Value::Blob((0..rng.below(4)).map(|i| i as u8).collect()),
        7 => Value::Int(i64::from(rng.below(300) as i32 - 100)),
        8 => Value::Double(rng.below(100) as f64),
        9 => Value::Array((0..rng.below(4)).map(|_| random_value(rng, depth + 1)).collect()),
        _ => Value::Object((0..rng.below(3)).map(|i| (format!("k{i}"), random_value(rng, depth + 1))).collect()),
    }
}

fn random_node(rng: &mut Rng, version: Version) -> Node {
    match rng.below(8) {
        0 => n(WireType::UInt32One, Val::None),
        1 => typed(WireType::ArrayTypedAux, WireType::Int32, vec![Val::Int(1)]),
        2 => n(WireType::Int16, Val::Int(rng.below(1000) as i64)),
        _ => Node::from_value(&random_value(rng, 0), version).unwrap(),
    }
}

fn is_bool(t: WireType) -> bool {
    matches!(t, WireType::True | WireType::False | WireType::Bool)
}

fn is_number(t: WireType) -> bool {
    use WireType as T;
    matches!(
        t,
        T::Int8
            | T::Int16
            | T::Int32
            | T::Int64
            | T::UInt8
            | T::UInt16
            | T::UInt32
            | T::UInt64
            | T::Float
            | T::Double
            | T::Int64Zero
            | T::Int64One
            | T::DoubleZero
            | T::DoubleOne
            | T::UInt32Zero
            | T::UInt32One
    )
}

fn is_array(t: WireType) -> bool {
    t == WireType::Array || t.is_typed_array()
}

/// A random path, mostly one whose node suits the edit.
fn pick(d: &Document, rng: &mut Rng, suits: fn(WireType) -> bool) -> Path {
    let paths = all_paths(d);
    let fitting: Vec<_> = paths.iter().filter(|p| d.get(p).is_some_and(|r| suits(r.ty))).collect();
    if fitting.is_empty() || rng.below(6) == 0 {
        return paths[rng.below(paths.len())].clone();
    }
    fitting[rng.below(fitting.len())].clone()
}

fn apply(d: &mut Document, rng: &mut Rng, version: Version) {
    let any = |_| true;
    let _ = match rng.below(13) {
        0 => d.set_bool(&pick(d, rng, is_bool), rng.below(2) == 0),
        1 => d.set_value(&pick(d, rng, any), &random_value(rng, 0)),
        2 => d.set_blob(&pick(d, rng, |t| t == WireType::Blob), &[1, 2, 3][..rng.below(4)]),
        3 => d.insert_member(&pick(d, rng, |t| t == WireType::Object), ["m_nId", "k0", "k1", "m_Tag"][rng.below(4)], random_node(rng, version)),
        4 => {
            let path = pick(d, rng, |t| t == WireType::Object);
            let keys: Vec<_> = d.get(&path).map(|r| r.members().map(|(k, _)| k.to_owned()).collect()).unwrap_or_default();
            let key = if keys.is_empty() || rng.below(5) == 0 { "none".to_owned() } else { keys[rng.below(keys.len())].clone() };
            d.remove_member(&path, &key).map(drop)
        }
        5 => d.push(&pick(d, rng, is_array), random_node(rng, version)),
        6 => d.insert(&pick(d, rng, is_array), rng.below(3), random_node(rng, version)),
        7 => d.remove(&pick(d, rng, is_array), rng.below(3)).map(drop),
        8 => d.set_number(&pick(d, rng, is_number), (rng.below(400) as i64 - 50).into()),
        9 => d.set_number(&pick(d, rng, is_number), [0.5, 1.0, 1e300, f64::NAN][rng.below(4)].into()),
        10 => d.set_str(&pick(d, rng, |t| t == WireType::String), "x"),
        11 => {
            d.normalize();
            Ok(())
        }
        _ => {
            let path = pick(d, rng, any);
            d.set_value(&path, &d.get(&path).map(|r| r.to_value()).unwrap_or(Value::Null))
        }
    };
}

#[test]
fn any_sequence_of_edits_encodes_or_says_why_not() {
    let mut encoded = 0;
    for version in [Version::V4, Version::V5] {
        for seed in 1..=150u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut d = sample(version);
            for _ in 0..30 {
                apply(&mut d, &mut rng, version);
                match d.encode() {
                    Ok(bytes) => {
                        let back = decode(&bytes).unwrap();
                        assert_eq!((back.root, back.header), (d.root.clone(), d.header), "{version:?} seed {seed}");
                        encoded += 1;
                    }
                    Err(_) => d.normalize(),
                }
                let mut want = Vec::new();
                scalars(&d.to_value(), &mut want);
                let got: Vec<_> = d.leaves().map(|(_, r)| r.to_value()).collect();
                assert_eq!(format!("{got:?}"), format!("{want:?}"), "{version:?} seed {seed}");
            }
        }
    }
    assert!(encoded > 3000, "{encoded}");
}
