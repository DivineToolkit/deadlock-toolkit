//! The plain view for callers that only read.

use crate::types::{Document, Node, Val, WireType};

/// The plain view of a node; a non-negative integer read from JSON is `UInt`, a negative one `Int`.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Double(f64),
    String(String),
    Blob(Vec<u8>),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// Member lookup on an object; the first member with that name.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Value::Int(i) => Some(i as f64),
            Value::UInt(u) => Some(u as f64),
            Value::Double(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Value::Int(i) => Some(i),
            Value::UInt(u) => i64::try_from(u).ok(),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Value::Bool(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match *self {
            Value::UInt(u) => Some(u),
            Value::Int(i) => u64::try_from(i).ok(),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    /// The members of an object, in stored order.
    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(m) => Some(m),
            _ => None,
        }
    }
}

pub(crate) fn of(ty: WireType, v: &Val) -> Value {
    use WireType as T;
    match v {
        Val::None => match ty {
            T::True => Value::Bool(true),
            T::False => Value::Bool(false),
            T::Int64Zero => Value::Int(0),
            T::Int64One => Value::Int(1),
            T::UInt32Zero => Value::UInt(0),
            T::UInt32One => Value::UInt(1),
            T::DoubleZero => Value::Double(0.0),
            T::DoubleOne => Value::Double(1.0),
            _ => Value::Null,
        },
        Val::Bool(b) => Value::Bool(*b != 0),
        Val::Int(i) => Value::Int(*i),
        Val::UInt(u) => Value::UInt(*u),
        Val::Float(f) => Value::Double(f64::from(*f)),
        Val::Double(d) => Value::Double(*d),
        Val::String(s) => Value::String(s.clone()),
        Val::Blob(b) => Value::Blob(b.clone()),
        Val::Array(items) => Value::Array(items.iter().map(Node::to_value).collect()),
        Val::Typed(t) => Value::Array(t.items.iter().map(|v| of(t.elem, v)).collect()),
        Val::Object(m) => Value::Object(m.iter().map(|(k, n)| (k.clone(), n.to_value())).collect()),
    }
}

impl Node {
    pub fn to_value(&self) -> Value {
        of(self.ty, &self.value)
    }
}

impl Document {
    pub fn to_value(&self) -> Value {
        self.root.to_value()
    }
}

#[cfg(feature = "serde")]
mod serde_impl {
    use std::fmt;

    use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
    use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};

    use super::Value;

    const BLOB: &str = "$blob";
    const F64: &str = "$f64";
    const OBJ: &str = "$obj";

    fn is_tag(key: &str) -> bool {
        matches!(key, BLOB | F64 | OBJ)
    }

    fn hex(bytes: &[u8]) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        bytes.iter().flat_map(|b| [DIGITS[usize::from(b >> 4)], DIGITS[usize::from(b & 15)]]).map(char::from).collect()
    }

    fn unhex(text: &str) -> Option<Vec<u8>> {
        let digit = |c: u8| char::from(c).to_digit(16).map(|d| d as u8);
        if !text.len().is_multiple_of(2) {
            return None;
        }
        text.as_bytes().chunks(2).map(|p| Some(digit(p[0])? << 4 | digit(p[1])?)).collect()
    }

    // Blobs, non-finite doubles and objects that look like a tag are written as one-key maps.
    impl Serialize for Value {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            match self {
                Value::Null => s.serialize_unit(),
                Value::Bool(b) => s.serialize_bool(*b),
                Value::Int(i) => s.serialize_i64(*i),
                Value::UInt(u) => s.serialize_u64(*u),
                Value::Double(d) if d.is_finite() => s.serialize_f64(*d),
                Value::Double(d) => {
                    let text = if d.is_nan() {
                        "nan"
                    } else if *d > 0.0 {
                        "inf"
                    } else {
                        "-inf"
                    };
                    let mut map = s.serialize_map(Some(1))?;
                    map.serialize_entry(F64, text)?;
                    map.end()
                }
                Value::String(v) => s.serialize_str(v),
                Value::Blob(b) => {
                    let mut map = s.serialize_map(Some(1))?;
                    map.serialize_entry(BLOB, &hex(b))?;
                    map.end()
                }
                Value::Array(items) => {
                    let mut seq = s.serialize_seq(Some(items.len()))?;
                    for v in items {
                        seq.serialize_element(v)?;
                    }
                    seq.end()
                }
                Value::Object(members) if members.len() == 1 && is_tag(&members[0].0) => {
                    let mut map = s.serialize_map(Some(1))?;
                    map.serialize_entry(OBJ, &Plain(members))?;
                    map.end()
                }
                Value::Object(members) => Plain(members).serialize(s),
            }
        }
    }

    /// An object's members as a plain map.
    struct Plain<'a>(&'a [(String, Value)]);

    impl Serialize for Plain<'_> {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            let mut map = s.serialize_map(Some(self.0.len()))?;
            for (k, v) in self.0 {
                map.serialize_entry(k, v)?;
            }
            map.end()
        }
    }

    /// The document as read, every map still a plain object; tags are resolved afterwards.
    struct Raw(Value);

    struct RawVisitor;

    impl<'de> Visitor<'de> for RawVisitor {
        type Value = Raw;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a KV3 value")
        }

        fn visit_unit<E>(self) -> Result<Raw, E> {
            Ok(Raw(Value::Null))
        }

        fn visit_none<E>(self) -> Result<Raw, E> {
            Ok(Raw(Value::Null))
        }

        fn visit_bool<E>(self, v: bool) -> Result<Raw, E> {
            Ok(Raw(Value::Bool(v)))
        }

        fn visit_i64<E>(self, v: i64) -> Result<Raw, E> {
            Ok(Raw(Value::Int(v)))
        }

        fn visit_u64<E>(self, v: u64) -> Result<Raw, E> {
            Ok(Raw(Value::UInt(v)))
        }

        fn visit_f64<E>(self, v: f64) -> Result<Raw, E> {
            Ok(Raw(Value::Double(v)))
        }

        fn visit_str<E>(self, v: &str) -> Result<Raw, E> {
            Ok(Raw(Value::String(v.to_owned())))
        }

        fn visit_bytes<E>(self, v: &[u8]) -> Result<Raw, E> {
            Ok(Raw(Value::Blob(v.to_vec())))
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Raw, A::Error> {
            let mut items = Vec::new();
            while let Some(Raw(v)) = seq.next_element()? {
                items.push(v);
            }
            Ok(Raw(Value::Array(items)))
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Raw, A::Error> {
            let mut members = Vec::new();
            while let Some((k, Raw(v))) = map.next_entry()? {
                members.push((k, v));
            }
            Ok(Raw(Value::Object(members)))
        }
    }

    impl<'de> Deserialize<'de> for Raw {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Raw, D::Error> {
            d.deserialize_any(RawVisitor)
        }
    }

    /// Turns one-key tag maps into blobs, non-finite doubles and escaped objects.
    fn resolve<E: serde::de::Error>(v: Value) -> Result<Value, E> {
        Ok(match v {
            Value::Array(items) => Value::Array(items.into_iter().map(resolve).collect::<Result<_, E>>()?),
            Value::Object(mut members) if members.len() == 1 && is_tag(&members[0].0) => {
                let (key, value) = members.remove(0);
                match (key.as_str(), value) {
                    (BLOB, Value::String(text)) => Value::Blob(unhex(&text).ok_or_else(|| E::custom("`$blob` is not an even run of hex digits"))?),
                    (F64, Value::String(text)) => Value::Double(match text.as_str() {
                        "nan" => f64::NAN,
                        "inf" => f64::INFINITY,
                        "-inf" => f64::NEG_INFINITY,
                        _ => return Err(E::custom("`$f64` must be \"nan\", \"inf\" or \"-inf\"")),
                    }),
                    (OBJ, Value::Object(inner)) => Value::Object(inner.into_iter().map(|(k, v)| Ok((k, resolve(v)?))).collect::<Result<_, E>>()?),
                    (BLOB, _) => return Err(E::custom("`$blob` needs a hex string")),
                    (F64, _) => return Err(E::custom("`$f64` needs a string")),
                    _ => return Err(E::custom("`$obj` needs an object")),
                }
            }
            Value::Object(members) => Value::Object(members.into_iter().map(|(k, v)| Ok((k, resolve(v)?))).collect::<Result<_, E>>()?),
            other => other,
        })
    }

    impl<'de> Deserialize<'de> for Value {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
            let Raw(v) = Raw::deserialize(d)?;
            resolve(v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Flag, Typed};

    #[test]
    fn constants_and_typed_arrays_fold() {
        let root = Node::new(
            WireType::Object,
            Val::Object(vec![
                ("a".into(), Node::new(WireType::Int64One, Val::None)),
                ("b".into(), Node::new(WireType::UInt32Zero, Val::None)),
                ("c".into(), Node::new(WireType::Float, Val::Float(0.5))),
                ("d".into(), Node::new(WireType::True, Val::None)),
                (
                    "e".into(),
                    Node::new(WireType::ArrayTypedAux, Val::Typed(Typed { elem: WireType::Int32, flag: None, items: vec![Val::Int(-3), Val::Int(7)] })),
                ),
                ("f".into(), Node { ty: WireType::String, flag: Some(Flag::Resource), value: Val::String("x.vmat".into()) }),
                ("g".into(), Node::new(WireType::Bool, Val::Bool(2))),
            ]),
        );
        let v = root.to_value();
        assert_eq!(v.get("a"), Some(&Value::Int(1)));
        assert_eq!(v.get("b"), Some(&Value::UInt(0)));
        assert_eq!(v.get("c").and_then(Value::as_f64), Some(0.5));
        assert_eq!(v.get("d"), Some(&Value::Bool(true)));
        assert_eq!(v.get("e"), Some(&Value::Array(vec![Value::Int(-3), Value::Int(7)])));
        assert_eq!(v.get("f").and_then(Value::as_str), Some("x.vmat"));
        assert_eq!(v.get("g"), Some(&Value::Bool(true)));
        assert_eq!(v.get("zz"), None);
    }

    #[test]
    fn plain_accessors_match_their_variant() {
        let v = Value::Object(vec![
            ("b".into(), Value::Bool(true)),
            ("u".into(), Value::UInt(7)),
            ("i".into(), Value::Int(-2)),
            ("a".into(), Value::Array(vec![Value::Int(1)])),
        ]);
        assert_eq!(v.get("b").and_then(Value::as_bool), Some(true));
        assert_eq!(v.get("u").and_then(Value::as_u64), Some(7));
        assert_eq!(v.get("i").and_then(Value::as_u64), None);
        assert_eq!(Value::Int(5).as_u64(), Some(5));
        assert_eq!(Value::Double(5.0).as_u64(), None);
        assert_eq!(v.get("a").and_then(Value::as_array), Some(&[Value::Int(1)][..]));
        assert_eq!(v.as_object().map(|m| m.len()), Some(4));
        assert_eq!((Value::Int(1).as_bool(), Value::Null.as_array(), Value::Bool(false).as_object()), (None, None, None));
    }

    #[cfg(feature = "serde")]
    #[test]
    fn serde_keeps_member_order() {
        let v = Value::Object(vec![
            ("z".into(), Value::Int(-1)),
            ("a".into(), Value::Array(vec![Value::Double(1.5), Value::Null, Value::Bool(false), Value::UInt(u64::MAX)])),
        ]);
        let text = serde_json::to_string(&v).unwrap();
        assert_eq!(text, r#"{"z":-1,"a":[1.5,null,false,18446744073709551615]}"#);
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), v);
    }

    /// Same value, comparing floats by bits so NaN equals itself and -0.0 differs from 0.0.
    #[cfg(feature = "serde")]
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Double(x), Value::Double(y)) => x.to_bits() == y.to_bits(),
            (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b)),
            (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().zip(y).all(|((k, a), (l, b))| k == l && same(a, b)),
            _ => a == b,
        }
    }

    #[cfg(feature = "serde")]
    fn json_round_trip(v: &Value) -> Value {
        serde_json::from_str(&serde_json::to_string(v).unwrap()).unwrap()
    }

    #[cfg(feature = "serde")]
    #[test]
    fn json_keeps_blobs_and_non_finite_doubles() {
        let v = Value::Object(vec![
            ("blob".into(), Value::Blob(vec![0, 1, 0xab, 0xff])),
            ("empty".into(), Value::Blob(Vec::new())),
            ("nan".into(), Value::Double(f64::NAN)),
            ("inf".into(), Value::Double(f64::INFINITY)),
            ("ninf".into(), Value::Double(f64::NEG_INFINITY)),
            ("nz".into(), Value::Double(-0.0)),
            ("min".into(), Value::Int(i64::MIN)),
            ("max".into(), Value::UInt(u64::MAX)),
            (
                "nested".into(),
                Value::Array(vec![Value::Array(vec![Value::Blob(vec![9]), Value::Double(f64::NAN)]), Value::Object(vec![("k".into(), Value::Null)])]),
            ),
            ("f".into(), Value::Double(0.1)),
        ]);
        let back = json_round_trip(&v);
        assert!(same(&back, &v), "{back:?}");
    }

    #[cfg(feature = "serde")]
    #[test]
    fn json_uses_tagged_forms() {
        let text = |v: Value| serde_json::to_string(&v).unwrap();
        assert_eq!(text(Value::Blob(vec![0, 0xab, 0xff])), r#"{"$blob":"00abff"}"#);
        assert_eq!(text(Value::Blob(Vec::new())), r#"{"$blob":""}"#);
        assert_eq!(text(Value::Double(f64::NAN)), r#"{"$f64":"nan"}"#);
        assert_eq!(text(Value::Double(f64::INFINITY)), r#"{"$f64":"inf"}"#);
        assert_eq!(text(Value::Double(f64::NEG_INFINITY)), r#"{"$f64":"-inf"}"#);
        assert_eq!(text(Value::Double(1.5)), "1.5");
        assert_eq!(text(Value::Double(-0.0)), "-0.0");
        // Hex is read in either case.
        assert_eq!(serde_json::from_str::<Value>(r#"{"$blob":"AB0f"}"#).unwrap(), Value::Blob(vec![0xab, 0x0f]));
        // A non-negative integer read from JSON is a UInt.
        assert_eq!(serde_json::from_str::<Value>("5").unwrap(), Value::UInt(5));
        assert_eq!(serde_json::from_str::<Value>("-5").unwrap(), Value::Int(-5));
    }

    #[cfg(feature = "serde")]
    #[test]
    fn an_object_that_looks_like_a_tag_round_trips() {
        let tagged = |k: &str, v: Value| Value::Object(vec![(k.to_owned(), v)]);
        let cases = [
            tagged("$blob", Value::String("00ff".into())),
            tagged("$blob", Value::Int(-3)),
            tagged("$f64", Value::String("nan".into())),
            tagged("$obj", Value::Object(vec![("a".into(), Value::Null)])),
            tagged("$obj", tagged("$blob", Value::String("zz".into()))),
            tagged("$obj", Value::Null),
            Value::Array(vec![tagged("$blob", Value::Blob(vec![1])), tagged("$f64", Value::Double(f64::NAN))]),
            // Two members are never mistaken for a tag.
            Value::Object(vec![("$blob".into(), Value::String("00".into())), ("x".into(), Value::Int(-1))]),
            Value::Object(vec![("$f64".into(), Value::String("inf".into())), ("$obj".into(), Value::Null)]),
        ];
        for v in cases {
            let back = json_round_trip(&v);
            assert!(same(&back, &v), "{v:?} came back as {back:?}");
        }
        assert_eq!(serde_json::to_string(&tagged("$blob", Value::String("00ff".into()))).unwrap(), r#"{"$obj":{"$blob":"00ff"}}"#);
    }

    #[cfg(feature = "serde")]
    #[test]
    fn a_malformed_tag_is_an_error() {
        for text in [
            r#"{"$blob":"abc"}"#,
            r#"{"$blob":"zz"}"#,
            r#"{"$blob":5}"#,
            r#"{"$blob":null}"#,
            r#"{"$blob":"é"}"#,
            r#"{"$f64":"NaN"}"#,
            r#"{"$f64":"infinity"}"#,
            r#"{"$f64":1}"#,
            r#"{"$obj":5}"#,
            r#"{"$obj":[1]}"#,
            r#"[{"$blob":"1"}]"#,
        ] {
            assert!(serde_json::from_str::<Value>(text).is_err(), "{text}");
        }
    }
}
