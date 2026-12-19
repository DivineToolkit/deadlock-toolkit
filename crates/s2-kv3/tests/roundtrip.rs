//! Documents built in code, covering every type code, flag and array kind, in both versions and
//! all three compressions.

use s2_kv3::{decode, Compression, Document, EncodeOptions, Flag, Guid, Header, Node, Typed, Val, Value, Version, WireType, MAX_DEPTH};

fn header(version: Version, compression: Compression) -> Header {
    Header { version, format: Guid::GENERIC, compression, dict_id: 0 }
}

const COMPRESSIONS: [Compression; 3] = [Compression::None, Compression::Lz4 { frame_size: 16384 }, Compression::Zstd];

fn n(ty: WireType, value: Val) -> Node {
    Node::new(ty, value)
}

fn typed(ty: WireType, elem: WireType, items: Vec<Val>) -> Node {
    n(ty, Val::Typed(Typed { elem, flag: None, items }))
}

/// Every scalar code, every array kind, flags, blobs, nesting and the empty string.
fn sample(version: Version, compression: Compression) -> Document {
    use WireType as T;
    let mut m = vec![
        ("null".to_string(), n(T::Null, Val::None)),
        ("bool".into(), n(T::Bool, Val::Bool(1))),
        ("i64".into(), n(T::Int64, Val::Int(-1 << 40))),
        ("u64".into(), n(T::UInt64, Val::UInt(1 << 50))),
        ("f64".into(), n(T::Double, Val::Double(-2.5))),
        ("str".into(), n(T::String, Val::String("hello".into()))),
        ("empty".into(), n(T::String, Val::String(String::new()))),
        ("res".into(), Node { ty: T::String, flag: Some(Flag::Resource), value: Val::String("materials/a.vmat".into()) }),
        ("i32".into(), n(T::Int32, Val::Int(-70000))),
        ("u32".into(), n(T::UInt32, Val::UInt(70000))),
        ("t".into(), n(T::True, Val::None)),
        ("f".into(), n(T::False, Val::None)),
        ("i0".into(), n(T::Int64Zero, Val::None)),
        ("i1".into(), n(T::Int64One, Val::None)),
        ("d0".into(), n(T::DoubleZero, Val::None)),
        ("d1".into(), n(T::DoubleOne, Val::None)),
        ("f32".into(), n(T::Float, Val::Float(0.25))),
        ("i16".into(), n(T::Int16, Val::Int(-300))),
        ("u16".into(), n(T::UInt16, Val::UInt(60000))),
        ("i8".into(), n(T::Int8, Val::Int(-5))),
        ("u8".into(), n(T::UInt8, Val::UInt(250))),
        ("blob".into(), n(T::Blob, Val::Blob((0..40000u32).map(|i| (i % 251) as u8).collect()))),
        ("blob2".into(), n(T::Blob, Val::Blob(vec![7; 20]))),
        ("plain".into(), n(T::Array, Val::Array(vec![n(T::Int32, Val::Int(5)), n(T::String, Val::String("x".into())), n(T::Array, Val::Array(Vec::new()))]))),
        ("t24".into(), typed(T::ArrayTypedByteLength, T::Double, vec![Val::Double(1.5), Val::Double(-3.0)])),
        ("t10".into(), typed(T::ArrayTyped, T::Int32, (0..300).map(Val::Int).collect())),
        (
            "strs".into(),
            n(
                T::ArrayTypedByteLength,
                Val::Typed(Typed { elem: T::String, flag: Some(Flag::SoundEvent), items: vec![Val::String("a".into()), Val::String("b".into())] }),
            ),
        ),
        ("objs".into(), typed(T::ArrayTypedByteLength, T::Object, vec![Val::Object(vec![("k".into(), n(T::Int64One, Val::None))]), Val::Object(Vec::new())])),
        (
            "nested".into(),
            typed(T::ArrayTypedByteLength, T::ArrayTypedByteLength, vec![Val::Typed(Typed { elem: T::False, flag: None, items: vec![Val::None; 3] })]),
        ),
        (
            "sub".into(),
            Node { ty: T::Object, flag: Some(Flag::Subclass), value: Val::Object(vec![("_class".into(), n(T::String, Val::String("C_OP".into())))]) },
        ),
    ];
    if version == Version::V5 {
        m.push(("u0".into(), n(T::UInt32Zero, Val::None)));
        m.push(("u1".into(), n(T::UInt32One, Val::None)));
        m.push(("t25".into(), typed(T::ArrayTypedAux, T::Float, vec![Val::Float(1.0), Val::Float(2.0), Val::Float(3.0)])));
        m.push(("t25big".into(), typed(T::ArrayTypedAux, T::UInt8, (0..40).map(Val::UInt).collect())));
    }
    Document::new(header(version, compression), n(T::Object, Val::Object(m)))
}

#[test]
fn encode_decode_encode_is_stable() {
    for version in [Version::V4, Version::V5] {
        for compression in COMPRESSIONS {
            let doc = sample(version, compression);
            let bytes = doc.encode().unwrap();
            let back = decode(&bytes).unwrap();
            assert_eq!(back.header, doc.header, "{version:?} {compression:?}");
            assert_eq!(back.root, doc.root, "{version:?} {compression:?}");
            assert_eq!(back.encode().unwrap(), bytes, "{version:?} {compression:?}");
            assert_eq!(back.to_value(), doc.to_value());
        }
    }
}

#[test]
fn every_string_flag_round_trips() {
    for version in [Version::V4, Version::V5] {
        for compression in COMPRESSIONS {
            let flagged = |flag, s: &str| Node { ty: WireType::String, flag: Some(flag), value: Val::String(s.into()) };
            let root = n(
                WireType::Object,
                Val::Object(vec![
                    ("name".into(), flagged(Flag::ResourceName, "models/a.vmdl")),
                    ("panel".into(), flagged(Flag::Panorama, "file://{resources}/a.xml")),
                    ("entity".into(), flagged(Flag::EntityName, "door_1")),
                    ("text".into(), flagged(Flag::Localize, "#Citadel_Hero")),
                ]),
            );
            let doc = Document::new(header(version, compression), root);
            let bytes = doc.encode().unwrap();
            let back = decode(&bytes).unwrap();
            assert_eq!(back.root, doc.root, "{version:?} {compression:?}");
            assert_eq!(back.encode().unwrap(), bytes, "{version:?} {compression:?}");
        }
    }
}

#[test]
fn strings_are_interned_in_first_use_order() {
    let doc = sample(Version::V5, Compression::None);
    let back = decode(&doc.encode().unwrap()).unwrap();
    let first: Vec<&str> = back.strings.iter().take(6).collect();
    assert_eq!(first, ["null", "bool", "i64", "u64", "f64", "str"]);
    assert!(back.strings.iter().any(|s| s == "hello"));
    assert!(back.strings.iter().all(|s| !s.is_empty()));
}

#[test]
fn version_and_compression_can_be_changed() {
    let doc = sample(Version::V4, Compression::Lz4 { frame_size: 16384 });
    let o = EncodeOptions { version: Some(Version::V5), compression: Some(Compression::Zstd) };
    let back = decode(&doc.encode_with(o).unwrap()).unwrap();
    assert_eq!((back.header.version, back.header.compression), (Version::V5, Compression::Zstd));
    assert_eq!(back.root, doc.root);
    let v5 = sample(Version::V5, Compression::None);
    let err = v5.encode_with(EncodeOptions { version: Some(Version::V4), compression: None }).unwrap_err();
    assert!(matches!(err, s2_kv3::Error::NotInVersion { version: 4, .. }), "{err}");
}

#[test]
fn from_value_is_stable() {
    let doc = sample(Version::V5, Compression::Lz4 { frame_size: 16384 });
    let built = Document::new(doc.header, Node::from_value(&doc.to_value(), Version::V5).unwrap());
    let back = decode(&built.encode().unwrap()).unwrap();
    assert_eq!(back.to_value(), doc.to_value());
    assert_eq!(back.root, built.root);
}

/// Equality that compares doubles by bits, so NaN and the sign of zero count.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Double(x), Value::Double(y)) => x.to_bits() == y.to_bits(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().zip(y).all(|((k, p), (l, q))| k == l && same(p, q)),
        _ => a == b,
    }
}

/// Builds, encodes, decodes and returns the node and the decoded value.
#[expect(clippy::unwrap_used, reason = "test helper")]
fn through(v: &Value, version: Version, compression: Compression) -> (Node, Value) {
    let node = Node::from_value(v, version).unwrap();
    let doc = Document::new(header(version, compression), node.clone());
    let back = decode(&doc.encode().unwrap()).unwrap();
    assert_eq!(back.root, node);
    (node, back.to_value())
}

fn check(v: &Value) {
    for version in [Version::V4, Version::V5] {
        for compression in [Compression::None, Compression::Lz4 { frame_size: 16384 }] {
            let (_, back) = through(v, version, compression);
            assert!(same(&back, v), "{version:?} {compression:?}: {back:?} != {v:?}");
        }
    }
}

#[test]
fn from_value_scalar_edges_round_trip() {
    let ints = [0, 1, -1, i64::from(i32::MIN), i64::from(i32::MAX), i64::from(i32::MAX) + 1, i64::MIN, i64::MAX];
    let uints = [0, 1, u64::from(u32::MAX), u64::from(u32::MAX) + 1, u64::MAX];
    let doubles = [0.0, 1.0, 0.5, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MIN_POSITIVE, f64::MAX];
    let mut all = vec![Value::Null, Value::Bool(true), Value::Bool(false)];
    all.extend(ints.map(Value::Int));
    all.extend(uints.map(Value::UInt));
    all.extend(doubles.map(Value::Double));
    for v in &all {
        check(v);
        // Alone, and as the member of an object and the items of an array.
        check(&Value::Object(vec![("k".into(), v.clone())]));
        check(&Value::Array(vec![v.clone(), v.clone()]));
    }
    check(&Value::Array(all.clone()));
    check(&Value::Array(all.iter().filter(|v| matches!(v, Value::Int(_))).cloned().collect()));
    check(&Value::Array(all.iter().filter(|v| matches!(v, Value::UInt(_))).cloned().collect()));
    check(&Value::Array(all.iter().filter(|v| matches!(v, Value::Double(_))).cloned().collect()));
}

#[test]
fn from_value_negative_zero_and_nan() {
    // A scalar -0.0 takes the zero constant and comes back as +0.0; inside a typed array it keeps its sign.
    let (n, back) = through(&Value::Double(-0.0), Version::V5, Compression::None);
    assert_eq!(n.ty, WireType::DoubleZero);
    assert!(same(&back, &Value::Double(0.0)));
    let (n, back) = through(&Value::Double(f64::NAN), Version::V5, Compression::None);
    assert_eq!(n.ty, WireType::Double);
    assert!(matches!(back, Value::Double(d) if d.is_nan()));
    let arr = Value::Array(vec![Value::Double(-0.0), Value::Double(0.0)]);
    assert!(same(&through(&arr, Version::V5, Compression::None).1, &arr));
}

#[test]
fn from_value_arrays_at_the_255_256_boundary() {
    type Make = fn(usize) -> Value;
    let kinds: [(&str, Make, bool); 6] = [
        ("int", |i| Value::Int(i as i64 - 100), true),
        ("uint", |i| Value::UInt(i as u64), true),
        ("double", |i| Value::Double(i as f64 + 0.25), true),
        ("string", |i| Value::String(format!("s{i}é")), false),
        ("object", |i| Value::Object(vec![("k".into(), Value::Int(i as i64))]), false),
        ("blob", |i| Value::Blob(vec![i as u8; 3]), false),
    ];
    for (name, make, numeric) in kinds {
        for len in [1, 2, 254, 255, 256, 257] {
            let arr = Value::Array((0..len).map(make).collect());
            for version in [Version::V4, Version::V5] {
                let (node, back) = through(&arr, version, Compression::Lz4 { frame_size: 16384 });
                let want = if len > 255 {
                    WireType::ArrayTyped
                } else if numeric && version == Version::V5 {
                    WireType::ArrayTypedAux
                } else {
                    WireType::ArrayTypedByteLength
                };
                assert_eq!(node.ty, want, "{name} {len} {version:?}");
                assert!(same(&back, &arr), "{name} {len} {version:?}");
            }
        }
    }
}

#[test]
fn from_value_arrays_of_bools_and_mixes() {
    let t = Value::Bool(true);
    let f = Value::Bool(false);
    for items in [vec![t.clone(); 5], vec![f.clone(); 5], vec![t.clone(), f.clone(), t.clone()], vec![Value::Null; 3]] {
        check(&Value::Array(items));
    }
    let big_bools: Vec<Value> = (0..300).map(|i| Value::Bool(i % 3 == 0)).collect();
    check(&Value::Array(big_bools));
    // Not uniform: plain arrays, whatever the size.
    check(&Value::Array(vec![Value::Int(1), Value::UInt(1), Value::Double(1.0), Value::String("x".into()), Value::Null]));
    check(&Value::Array((0..300).map(|i| if i % 2 == 0 { Value::Int(i) } else { Value::Double(0.5) }).collect()));
    // The width follows the widest item.
    check(&Value::Array(vec![Value::Int(1), Value::Int(i64::from(i32::MAX) + 1), Value::Int(-1)]));
    check(&Value::Array(vec![Value::UInt(1), Value::UInt(u64::from(u32::MAX) + 1)]));
}

#[test]
fn from_value_empty_nested_and_unicode() {
    let one = Value::Array(vec![Value::Int(1), Value::Int(2)]);
    let words = Value::Array(vec![Value::String("naïve ñ 日本語 🦀".into()), Value::String(String::new())]);
    check(&Value::Array(Vec::new()));
    check(&Value::Object(Vec::new()));
    check(&Value::Array(vec![Value::Array(Vec::new()), Value::Array(Vec::new())]));
    check(&Value::Array(vec![Value::Array(Vec::new()), one.clone()]));
    check(&Value::Array(vec![one.clone(), one.clone()]));
    check(&Value::Array(vec![one.clone(), words.clone()]));
    check(&Value::Array(vec![words.clone(), words.clone()]));
    check(&Value::Array(vec![Value::Array(vec![one.clone(), one.clone()]), Value::Array(vec![one.clone()])]));
    check(&Value::Array(vec![Value::Array((0..300).map(Value::Int).collect()), Value::Array(vec![Value::Int(1)])]));
    check(&Value::Array(vec![Value::Array(vec![Value::Array(Vec::new())]), Value::Array(Vec::new())]));
    check(&Value::Array(vec![Value::Object(vec![("é".into(), words.clone())]), Value::Object(Vec::new())]));
    check(&Value::Object(vec![
        ("naïve".into(), Value::String("日本語".into())),
        ("a".into(), one),
        ("b".into(), Value::Object(vec![("c".into(), Value::Array(vec![words]))])),
        ("".into(), Value::Null),
    ]));
}

#[test]
fn from_value_accepts_the_deepest_encodable_nesting() {
    let nest = |n: usize| (0..n).fold(Value::Int(7), |v, _| Value::Array(vec![v]));
    let objs = |n: usize| (0..n).fold(Value::Int(7), |v, _| Value::Object(vec![("k".into(), v)]));
    let strs = |n: usize| (0..n).fold(Value::String("s".into()), |v, _| Value::Array(vec![v]));
    // Run on a small stack like the reader's own depth test.
    std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            for v in [nest(MAX_DEPTH), objs(MAX_DEPTH), strs(MAX_DEPTH)] {
                check(&v);
            }
            for v in [nest(MAX_DEPTH + 1), objs(MAX_DEPTH + 1), strs(MAX_DEPTH + 1)] {
                assert!(matches!(Node::from_value(&v, Version::V5), Err(s2_kv3::Error::TooDeep(_))));
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn plain_view_round_trips_through_the_template() {
    for version in [Version::V4, Version::V5] {
        let doc = decode(&sample(version, Compression::None).encode().unwrap()).unwrap();
        assert_eq!(Document::from_value_like(&doc.to_value(), &doc).unwrap(), doc, "{version:?}");
    }
}
