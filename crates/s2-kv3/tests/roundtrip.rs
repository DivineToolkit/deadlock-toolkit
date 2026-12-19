//! Documents built in code, covering every type code, flag and array kind, in both versions and
//! all three compressions.

use s2_kv3::{decode, Compression, Document, EncodeOptions, Flag, Guid, Header, Node, Typed, Val, Version, WireType};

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
