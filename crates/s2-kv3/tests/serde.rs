//! The plain view through JSON and back onto a template document.

#![cfg(feature = "serde")]
#![expect(clippy::unwrap_used, reason = "setup failures should fail the test")]

use s2_kv3::{Compression, Document, Flag, Guid, Header, Node, Typed, Val, Value, Version, WireType};

fn n(ty: WireType, value: Val) -> Node {
    Node::new(ty, value)
}

fn json(v: &Value) -> Value {
    serde_json::from_str(&serde_json::to_string(v).unwrap()).unwrap()
}

fn sample(version: Version) -> Document {
    use WireType as T;
    let packed = if version == Version::V5 { T::ArrayTypedAux } else { T::ArrayTypedByteLength };
    let root = n(
        T::Object,
        Val::Object(vec![
            ("m_Data".into(), n(T::Blob, Val::Blob(vec![0, 7, 255, 16]))),
            ("m_flScale".into(), n(T::DoubleOne, Val::None)),
            ("m_flNan".into(), n(T::Double, Val::Double(f64::NAN))),
            ("m_flInf".into(), n(T::Double, Val::Double(f64::NEG_INFINITY))),
            (
                "m_Weights".into(),
                n(packed, Val::Typed(Typed { elem: T::Double, flag: None, items: vec![Val::Double(0.5), Val::Double(1.0), Val::Double(2.0)] })),
            ),
            ("m_Ints".into(), n(T::ArrayTypedByteLength, Val::Typed(Typed { elem: T::Int32, flag: None, items: vec![Val::Int(3), Val::Int(-4)] }))),
            ("m_nCount".into(), n(T::Int16, Val::Int(12))),
            ("m_nBig".into(), n(T::UInt64, Val::UInt(u64::MAX))),
            ("m_Mat".into(), Node { ty: T::String, flag: Some(Flag::Resource), value: Val::String("a.vmat".into()) }),
            ("m_Sub".into(), Node { ty: T::Object, flag: Some(Flag::Subclass), value: Val::Object(vec![("m_bOn".into(), n(T::True, Val::None))]) }),
        ]),
    );
    Document::new(Header { version, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 }, root)
}

#[test]
fn a_document_survives_json_when_shaped_after_itself() {
    for version in [Version::V4, Version::V5] {
        let doc = sample(version);
        let back = Document::from_value_like(&json(&doc.to_value()), &doc).unwrap();
        assert_eq!(back, doc, "{version:?}");
        assert_eq!(s2_kv3::decode(&back.encode().unwrap()).unwrap().root, doc.root);
    }
}

#[test]
fn blobs_and_non_finite_doubles_come_back_from_json_as_they_were() {
    let doc = sample(Version::V5);
    let v = json(&doc.to_value());
    assert_eq!(v.get("m_Data"), Some(&Value::Blob(vec![0, 7, 255, 16])));
    assert!(matches!(v.get("m_flNan"), Some(Value::Double(d)) if d.is_nan()));
}
