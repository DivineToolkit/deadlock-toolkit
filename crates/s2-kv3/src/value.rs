//! The plain view for callers that only read.

use crate::types::{Document, Node, Val, WireType};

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

    // Objects become maps in member order; blobs become bytes.
    impl Serialize for Value {
        fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            match self {
                Value::Null => s.serialize_unit(),
                Value::Bool(b) => s.serialize_bool(*b),
                Value::Int(i) => s.serialize_i64(*i),
                Value::UInt(u) => s.serialize_u64(*u),
                Value::Double(d) => s.serialize_f64(*d),
                Value::String(v) => s.serialize_str(v),
                Value::Blob(b) => s.serialize_bytes(b),
                Value::Array(items) => {
                    let mut seq = s.serialize_seq(Some(items.len()))?;
                    for v in items {
                        seq.serialize_element(v)?;
                    }
                    seq.end()
                }
                Value::Object(members) => {
                    let mut map = s.serialize_map(Some(members.len()))?;
                    for (k, v) in members {
                        map.serialize_entry(k, v)?;
                    }
                    map.end()
                }
            }
        }
    }

    struct ValueVisitor;

    impl<'de> Visitor<'de> for ValueVisitor {
        type Value = Value;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a KV3 value")
        }

        fn visit_unit<E>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }

        fn visit_none<E>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }

        fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
            Ok(Value::Bool(v))
        }

        fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
            Ok(Value::Int(v))
        }

        fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
            Ok(Value::UInt(v))
        }

        fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
            Ok(Value::Double(v))
        }

        fn visit_str<E>(self, v: &str) -> Result<Value, E> {
            Ok(Value::String(v.to_owned()))
        }

        fn visit_bytes<E>(self, v: &[u8]) -> Result<Value, E> {
            Ok(Value::Blob(v.to_vec()))
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
            let mut items = Vec::new();
            while let Some(v) = seq.next_element()? {
                items.push(v);
            }
            Ok(Value::Array(items))
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
            let mut members = Vec::new();
            while let Some((k, v)) = map.next_entry()? {
                members.push((k, v));
            }
            Ok(Value::Object(members))
        }
    }

    impl<'de> Deserialize<'de> for Value {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
            d.deserialize_any(ValueVisitor)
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
}
